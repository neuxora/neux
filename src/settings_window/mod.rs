//! Native Settings window (780x600 logical px, iPadOS 26 / macOS Tahoe Dark Liquid Glass,
//! `WS_POPUP | WS_MINIMIZEBOX`, `WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW`).
//!
//! Re-entrancy rule: this window owns its state in its own thread_local (`WIN`, always borrowed with
//! `try_borrow_mut`) and never touches the overlay's `APP`. It talks to the overlay only through
//! `SettingsStore` + `AppEvent::SettingsChanged`.

pub mod controls;
pub mod hero_preview;
pub mod sections;

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry,
    ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES1,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, GetSysColor, InvalidateRect, MonitorFromPoint, ScreenToClient, ValidateRect,
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsWindow, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, CS_HREDRAW, CS_VREDRAW, ICON_BIG, ICON_SMALL, IDC_ARROW,
    SPI_GETHIGHCONTRAST, SWP_NOACTIVATE, SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_CHAR, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST,
    WM_PAINT, WM_SETFOCUS, WM_SETICON, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW,
    WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_POPUP,
};

use crate::platform::autostart;
use crate::platform::events::{AppEvent, EventBus, PreviewKind};
use crate::platform::monitors::{enumerate_monitors, MonitorInfo};
use crate::render::fonts::{self, ResolvedFonts};
use crate::render::icon_anim::SymbolEffect;
use crate::render::icons::Icon;
use crate::render::motion::{Motion, MotionPreset};
use crate::render::tokens::settings_d4 as D4;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;
use crate::services::backup;
use crate::services::dpapi;
use crate::services::i18n::{self, Language, Strings};
use crate::services::store::SettingsStore;
use crate::services::updater::{self, ReleaseInfo, UpdateStatus};
use controls::{
    clamp_scroll, edit_text, mask, popup_rect, reorder, row_index_at, slider_value_to_x,
    slider_x_to_value, Fmts, Painter, Rect, SettingsMeasureCache, SettingsPalette, SettingsTextCache,
};
use sections::{
    Action, Ctl, Hit, KeyAct, KeyTarget, NavKey, PreviewMode, Row, RowLayout, Section, SECTIONS,
};

/// Posted to the overlay HWND to request the Settings window (handled via the `Deferred` pattern).
pub const WM_APP_OPEN_SETTINGS: u32 = 0x8000 + 3;
/// Posted to the Settings HWND when a background GitHub Releases check/download finishes.
const WM_APP_UPDATE_STATE: u32 = 0x8000 + 4;
/// Posted to the Settings HWND to switch to a section (WPARAM = index into `SECTIONS`).
const WM_APP_SET_SECTION: u32 = 0x8000 + 5;
/// Section requested by Spotlight settings search, consumed the next time Settings opens.
static PENDING_SECTION: Mutex<Option<Section>> = Mutex::new(None);

const WM_MOUSELEAVE: u32 = 0x02A3;
const SLIDER_APPLY_INTERVAL: Duration = Duration::from_millis(60);
const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
const DWMWA_WINDOW_CORNER_PREFERENCE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
const DWMWA_BORDER_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(34);
const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
/// Animation frame timer (springs, smooth inertia scroll, icon effects, preview).
const TIMER_ANIM: usize = 1;
const ANIM_FRAME_MS: u32 = 8;
/// Duration of one-shot SF Symbols-style icon animations (sidebar badges & search bar).
const ICON_ANIM_DUR_SECS: f32 = 0.55;
/// Duration of dropdown checkmark `DrawOn` reveal.
const POPUP_CHECK_ANIM_DUR_SECS: f32 = 0.35;

const BADGE_SIZE: f32 = 22.0;
const SIDEBAR_ITEM_H: f32 = 36.0;
const SIDEBAR_LIST_TOP: f32 = 134.0;

/// Read HKCU `AppsUseLightTheme` (`Some(true)` = Light, `Some(false)` = Dark).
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

/// Pure resolver for Settings Light Mode: active when `followWindowsTheme && win_light == Some(true)`
/// OR when Notch theme is `"frost"`.
pub(crate) fn resolve_light_mode(json: &Value, win_light: Option<bool>) -> bool {
    let follow_light = flag_at(json, "/general/followWindowsTheme") && win_light == Some(true);
    let frost_theme = sections::json_at(json, "/appearance/themeId")
        .and_then(|v| v.as_str())
        == Some("frost");
    follow_light || frost_theme
}

/// Pure conversion of a Win32 `COLORREF` (`0x00BBGGRR`) to [`Rgba`].
pub(crate) fn colorref_to_rgba(colorref: u32) -> Rgba {
    Rgba::new(
        (colorref & 0xFF) as f32 / 255.0,
        ((colorref >> 8) & 0xFF) as f32 / 255.0,
        ((colorref >> 16) & 0xFF) as f32 / 255.0,
        1.0,
    )
}

/// Resolved Windows High Contrast colors used by the Settings window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HighContrastPalette {
    pub active: bool,
    pub highlight: Rgba,
    pub highlight_text: Rgba,
    pub window: Rgba,
    pub window_text: Rgba,
}

impl HighContrastPalette {
    pub(crate) const fn inactive() -> Self {
        Self {
            active: false,
            highlight: L::ACCENT,
            highlight_text: Rgba::hex(0xFFFFFF, 1.0),
            window: Rgba::hex(0x0D0D0F, 1.0),
            window_text: Rgba::hex(0xFFFFFF, 1.0),
        }
    }

    pub(crate) fn focus_ring(&self) -> Rgba {
        if self.active {
            self.highlight
        } else {
            L::ACCENT
        }
    }

    pub(crate) fn focus_ring_contrast(&self) -> Option<Rgba> {
        self.active.then_some(self.window_text)
    }
}

/// Pure helper building the High Contrast palette from Windows system colors.
pub(crate) fn high_contrast_palette(
    active: bool,
    highlight: u32,
    highlight_text: u32,
    window: u32,
    window_text: u32,
) -> HighContrastPalette {
    if !active {
        return HighContrastPalette::inactive();
    }
    HighContrastPalette {
        active: true,
        highlight: colorref_to_rgba(highlight),
        highlight_text: colorref_to_rgba(highlight_text),
        window: colorref_to_rgba(window),
        window_text: colorref_to_rgba(window_text),
    }
}

/// Pure mapping of the normal Settings palette onto Windows system colors when High Contrast is on.
pub(crate) fn apply_high_contrast_palette(
    base: SettingsPalette,
    hc: &HighContrastPalette,
) -> SettingsPalette {
    if !hc.active {
        return base;
    }
    let border = hc.window_text;
    SettingsPalette {
        is_light: crate::render::tokens::relative_luminance(hc.window) > 0.5,
        canvas_bg: hc.window,
        canvas_glass_bg: hc.window,
        sidebar_bg: hc.window,
        sidebar_glass_bg: hc.window,
        sidebar_sel_fill: hc.highlight,
        sidebar_sel_rim: hc.highlight_text,
        sidebar_hover: hc.highlight.with_alpha(0.35),
        sidebar_fade_glass: hc.window,
        card_bg: hc.window,
        card_glass_bg: hc.window,
        card_divider: border.with_alpha(0.65),
        card_border: border,
        text_primary: hc.window_text,
        text_secondary: hc.window_text,
        text_dim: hc.window_text,
        text_faint: hc.window_text,
        toggle_off: border.with_alpha(0.55),
        ctl_bg: hc.window,
        ctl_hover: hc.highlight.with_alpha(0.30),
        ctl_border: border,
        seg_thumb: hc.highlight,
        seg_thumb_rim: hc.highlight_text,
        popup_bg: hc.window,
        popup_border: border,
    }
}

fn high_contrast_active() -> bool {
    unsafe {
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let ok = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        ok && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
    }
}

fn system_high_contrast_palette() -> HighContrastPalette {
    let active = high_contrast_active();
    let (highlight, highlight_text, window, window_text) = unsafe {
        (
            GetSysColor(COLOR_HIGHLIGHT),
            GetSysColor(COLOR_HIGHLIGHTTEXT),
            GetSysColor(COLOR_WINDOW),
            GetSysColor(COLOR_WINDOWTEXT),
        )
    };
    high_contrast_palette(active, highlight, highlight_text, window, window_text)
}

/// Pure formatting helper for the running version status (performs no network I/O).
#[allow(dead_code)]
pub fn check_for_updates() -> String {
    check_for_updates_in(Language::En)
}

pub fn check_for_updates_in(lang: Language) -> String {
    i18n::format(
        i18n::strings(lang).checking_updates,
        &[&env!("CARGO_PKG_VERSION")],
    )
}

#[derive(Clone, Debug)]
enum UpdateUiState {
    Idle,
    Checking,
    UpToDate(String),
    Available(ReleaseInfo),
    Downloading(String),
    Installing(String),
    Error(String),
}

/// Brief header status shown after firing an inline Settings feature preview.
#[allow(dead_code)]
pub const PREVIEW_SENT_STATUS: &str = "Preview sent to Neux";

/// Emit a typed feature preview event to the overlay and return the header status text.
#[allow(dead_code)]
pub fn dispatch_preview(bus: &EventBus, kind: PreviewKind) -> String {
    dispatch_preview_in(Language::En, bus, kind)
}

pub fn dispatch_preview_in(lang: Language, bus: &EventBus, kind: PreviewKind) -> String {
    bus.emit(AppEvent::Preview(kind));
    i18n::strings(lang).preview_sent.to_string()
}

// ---------------------------------------------------------------------------------------------
// Graphics
// ---------------------------------------------------------------------------------------------

struct Gfx {
    _d3d: ID3D11Device,
    swap: IDXGISwapChain1,
    ctx: ID2D1DeviceContext,
    target: Option<ID2D1Bitmap1>,
    dcomp: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    factory: ID2D1Factory1,
    dw: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    stroke: ID2D1StrokeStyle,
    text_cache: RefCell<SettingsTextCache>,
    measure_cache: RefCell<SettingsMeasureCache>,
    fonts: ResolvedFonts,
    fmts: Fmts,
    logo: Option<ID2D1Bitmap>,
    w_px: u32,
    h_px: u32,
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

fn build_fmts(fonts: &ResolvedFonts, dw: &IDWriteFactory) -> Result<Fmts, String> {
    Ok(Fmts {
        label: fonts.create_text_format(dw, L::FONT_BODY, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?,
        label_bold: fonts.create_text_format(dw, L::FONT_BODY, 600, DWRITE_TEXT_ALIGNMENT_LEADING)?,
        label_right: fonts.create_text_format(dw, L::FONT_BODY, 400, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
        label_center: fonts.create_text_format(dw, L::FONT_BODY, 500, DWRITE_TEXT_ALIGNMENT_CENTER)?,
        small: fonts.create_text_format(dw, L::FONT_SMALL, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?,
        small_right: fonts.create_text_format(dw, L::FONT_SMALL, 400, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
        small_center: fonts.create_text_format(dw, 10.5, 500, DWRITE_TEXT_ALIGNMENT_CENTER)?,
        group_header: fonts.create_text_format(dw, 11.5, 600, DWRITE_TEXT_ALIGNMENT_LEADING)?,
        title: fonts.create_text_format(dw, L::FONT_TITLE, 700, DWRITE_TEXT_ALIGNMENT_LEADING)?,
    })
}

impl Gfx {
    fn new(
        hwnd: HWND,
        w_px: u32,
        h_px: u32,
        scale: f32,
        font_pref: fonts::FontPreference,
    ) -> Result<Self, String> {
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
            let factory: IDXGIFactory2 = adapter.GetParent().map_err(|e| format!("GetParent: {e}"))?;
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

            let d2d_factory: windows::Win32::Graphics::Direct2D::ID2D1Factory1 =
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
                    &D2D1_STROKE_STYLE_PROPERTIES1 {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                        transformType: windows::Win32::Graphics::Direct2D::D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                    },
                    None,
                )
                .map_err(|e| format!("CreateStrokeStyle: {e}"))?
                .cast::<ID2D1StrokeStyle>()
                .map_err(|e| format!("cast stroke: {e}"))?;

            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?;
            let fonts = fonts::load_app_fonts_with_pref(&dw, font_pref);
            let fmts = build_fmts(&fonts, &dw)?;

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
                dw,
                brush,
                stroke,
                text_cache: RefCell::new(SettingsTextCache::new()),
                measure_cache: RefCell::new(SettingsMeasureCache::new()),
                fonts,
                fmts,
                logo,
                w_px: w,
                h_px: h,
            })
        }
    }

    fn set_font_preference(&mut self, pref: fonts::FontPreference) -> bool {
        if self.fonts.set_preference(&self.dw, pref) {
            if let Ok(fmts) = build_fmts(&self.fonts, &self.dw) {
                self.fmts = fmts;
                self.text_cache.borrow_mut().clear();
                self.measure_cache.borrow_mut().clear();
                return true;
            }
        }
        false
    }

    fn measure_text(&self, s: &str, fmt: &IDWriteTextFormat) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let fmt_key = fmt as *const IDWriteTextFormat as usize;
        let hash = controls::measure_key(fmt_key, s);
        if let Some(bucket) = self.measure_cache.borrow().map.get(&hash) {
            if let Some(e) = bucket.iter().find(|e| e.matches(fmt_key, s)) {
                return e.width;
            }
        }
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.dw.CreateTextLayout(&wide, fmt, 1000.0, 100.0) else {
                return s.chars().count() as f32 * 7.5;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            let width = if layout.GetMetrics(&mut metrics).is_ok() {
                metrics.widthIncludingTrailingWhitespace
            } else {
                s.chars().count() as f32 * 7.5
            };
            let mut cache = self.measure_cache.borrow_mut();
            if cache.len >= 512 && !cache.map.contains_key(&hash) {
                cache.clear();
            }
            cache.map.entry(hash).or_default().push(controls::CachedSettingsMeasure {
                fmt: fmt_key,
                text: s.to_string(),
                width,
            });
            cache.len += 1;
            width
        }
    }

    fn trim_on_close(&mut self) {
        unsafe {
            self.ctx.SetTarget(None);
            self.target = None;
            let _ = self.dcomp.Commit();
            if let Ok(dxgi3) = self._d3d.cast::<IDXGIDevice3>() {
                dxgi3.Trim();
            }
        }
    }

    fn resize(&mut self, w_px: u32, h_px: u32, scale: f32) -> Result<(), String> {
        let (w, h) = (w_px.max(1), h_px.max(1));
        unsafe {
            self.ctx.SetTarget(None);
            self.target = None;
            self.swap
                .ResizeBuffers(0, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0))
                .map_err(|e| format!("ResizeBuffers: {e}"))?;
            let t = create_target_bitmap(&self.ctx, &self.swap, scale)?;
            self.ctx.SetTarget(&t);
            self.ctx.SetDpi(96.0 * scale, 96.0 * scale);
            self.target = Some(t);
            self.w_px = w;
            self.h_px = h;
            let _ = self.dcomp.Commit();
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Window state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Slider(usize),
    Page { cur: usize },
}

struct Win {
    hwnd: HWND,
    gfx: Gfx,
    store: Arc<SettingsStore>,
    bus: EventBus,
    json: Value,
    monitors: Vec<MonitorInfo>,
    section: Section,
    rows: Vec<Row>,
    search_sections: Vec<Section>,
    lay: Vec<RowLayout>,
    content_h: f32,
    scroll: f32,
    scroll_target: f32,
    side_scroll: f32,
    side_scroll_target: f32,
    scroll_animating: bool,
    cursor_x: f32,
    scale: f32,
    hover: Option<Hit>,
    hover_side: Option<usize>,
    hover_close: bool,
    hover_min: bool,
    hover_search: bool,
    hover_search_clear: bool,
    hover_identity: bool,
    drag: Drag,
    page_tmp: Vec<String>,
    open_dd: Option<usize>,
    focus: Option<usize>,
    /// Keyboard-focused row index in the active list (`None` = no focus ring).
    kbd_focus: Option<usize>,
    /// Sub-focus index inside a `Ctl::Pages` row.
    kbd_page: usize,
    text_buf: String,
    search_focus: bool,
    search_query: String,
    key_focus: bool,
    key_buf: String,
    key_target: KeyTarget,
    key_saved: bool,
    openai_key_saved: bool,
    status: String,
    last_slider_apply: Instant,
    tracking: bool,
    close_requested: bool,
    /// Keyed springs (design-spec §7): toggle knobs, segmented capsule, sidebar highlight, preview.
    motion: Motion,
    last_frame: Instant,
    /// Per-row spring value: toggle 0..1 / segmented fractional index (refreshed each frame).
    anim: Vec<f32>,
    /// Per-page-row visibility toggle spring (Pages section).
    page_anim: Vec<f32>,
    /// Sidebar highlight position as a fractional section index.
    side_pos: f32,
    /// Shape preview morph: 0 = Notch, 1 = Pill.
    preview_t: f32,
    /// Active compact state shown inside the Appearance Live Liquid Glass Preview Card.
    preview_mode: PreviewMode,
    /// Spring-interpolated shell width & height for the live preview island.
    preview_w: f32,
    preview_h: f32,
    /// Per-section sidebar icon animation start timestamp (cleared after `ICON_ANIM_DUR_SECS`).
    side_anim_at: [Option<Instant>; SECTIONS.len()],
    /// Cached normalized progress `0.0..=1.0` for each active sidebar icon animation.
    side_anim_t: [Option<f32>; SECTIONS.len()],
    /// Search bar icon `Bounce` start timestamp when search gains focus.
    search_anim_at: Option<Instant>,
    /// Cached normalized progress `0.0..=1.0` for search icon animation.
    search_anim_t: Option<f32>,
    /// Dropdown popover `Icon::Check` `DrawOn` start timestamp.
    popup_anim_at: Option<Instant>,
    /// Cached normalized progress `0.0..=1.0` for dropdown checkmark animation.
    popup_anim_t: Option<f32>,
    /// Cached `/appearance/reducedMotion` flag refreshed every frame.
    reduced_motion: bool,
    /// True when Windows 11 DWM Transient/Acrylic system backdrop is active.
    backdrop_active: bool,
    /// Shared non-blocking auto-updater state updated from background threads.
    update_state: Arc<Mutex<UpdateUiState>>,
    /// Deferred Win32 `GetOpenFileNameW` target JSON path (executed outside `WIN` borrow).
    pending_browse: Option<&'static str>,
    /// Deferred Win32 `GetSaveFileNameW` / `GetOpenFileNameW` file action (settings JSON, theme JSON, or diagnostics).
    pending_json_action: Option<Action>,
    /// Per-section selected mode index inside the sticky Live Hero Preview switcher.
    hero_modes: [usize; SECTIONS.len()],
    /// Spring-interpolated fractional index for the active sticky hero switcher capsule.
    hero_mode_pos: f32,
    /// Hovered segment index inside the sticky Live Hero Preview switcher.
    hover_hero: Option<usize>,
    /// Timestamp when Settings window opened (drives live hero mascot preview animation).
    opened_at: Instant,
    /// True when Settings window is rendering in Light Mode (`SettingsPalette::light()`).
    is_light_mode: bool,
    /// Cached Windows `AppsUseLightTheme` value.
    win_light_theme: Option<bool>,
    /// Resolved Windows High Contrast system colors (refreshed on open / `WM_SETTINGCHANGE`).
    hc_palette: HighContrastPalette,
    /// True when the user triggered a manual Check Updates click (opens Update Popup on hit).
    manual_update_check: bool,
    /// Deferred Update Popup open request (executed outside `WIN` borrow).
    pending_update_popup: Option<ReleaseInfo>,
    /// Deferred onboarding window open request (executed outside `WIN` borrow).
    pending_onboarding: bool,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    static HWND_RAW: Cell<isize> = const { Cell::new(0) };
}

/// Floating Inset Liquid Glass Sidebar panel (inset 10 px from left, top, and bottom).
fn floating_sidebar_rect() -> Rect {
    Rect::new(
        L::SIDEBAR_INSET,
        L::SIDEBAR_INSET,
        L::SIDEBAR_W - 14.0,
        L::WIN_H - 2.0 * L::SIDEBAR_INSET,
    )
}

/// macOS / iPadOS circular 12 px Close traffic-light button at top-left inside the floating sidebar.
fn close_rect() -> Rect {
    Rect::new(20.0, 20.0, L::CLOSE_BTN, L::CLOSE_BTN)
}

/// macOS / iPadOS circular 12 px Minimize traffic-light button next to Close.
fn min_rect() -> Rect {
    Rect::new(40.0, 20.0, L::CLOSE_BTN, L::CLOSE_BTN)
}

/// Pill-shaped iOS Search Bar inside the floating sidebar directly below the traffic lights.
fn search_rect() -> Rect {
    let sb = floating_sidebar_rect();
    Rect::new(sb.x + 10.0, 38.0, sb.w - 20.0, 30.0)
}

/// Clear `×` hit rect inside the right side of the search capsule.
fn search_clear_rect() -> Rect {
    let r = search_rect();
    Rect::new(r.right() - 25.0, r.y + 4.0, 22.0, 22.0)
}

/// Apple-ID-style Neux Identity Header Card directly below the search bar.
fn identity_card_rect() -> Rect {
    let sb = floating_sidebar_rect();
    Rect::new(sb.x + 10.0, 76.0, sb.w - 20.0, 48.0)
}

/// Scrollable viewport for sidebar category items below the identity card.
fn sidebar_list_rect() -> Rect {
    let sb = floating_sidebar_rect();
    Rect::new(sb.x, SIDEBAR_LIST_TOP, sb.w, sb.bottom() - SIDEBAR_LIST_TOP - 8.0)
}

fn sidebar_content_h() -> f32 {
    SECTIONS.len() as f32 * SIDEBAR_ITEM_H + 8.0
}

fn sidebar_item_rect(i: usize, side_scroll: f32) -> Rect {
    let sb = floating_sidebar_rect();
    Rect::new(
        sb.x + 8.0,
        SIDEBAR_LIST_TOP + i as f32 * SIDEBAR_ITEM_H - side_scroll,
        sb.w - 16.0,
        SIDEBAR_ITEM_H,
    )
}

#[allow(dead_code)]
fn monitor_title(idx: usize, m: &MonitorInfo) -> String {
    monitor_title_in(idx, m, Language::En)
}

fn monitor_title_in(idx: usize, m: &MonitorInfo, lang: Language) -> String {
    let s = i18n::strings(lang);
    if m.is_primary {
        i18n::format(s.display_primary, &[&(idx + 1), &m.width, &m.height])
    } else {
        i18n::format(s.display, &[&(idx + 1), &m.width, &m.height])
    }
}

fn flag_at(root: &Value, path: &str) -> bool {
    sections::json_at(root, path).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn valid_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Map a sidebar icon to its signature SF Symbols-style [`SymbolEffect`].
/// `progress` is normalized `0.0..=1.0` over [`ICON_ANIM_DUR_SECS`].
pub(crate) fn sidebar_icon_effect(icon: Icon, progress: f32) -> SymbolEffect {
    match icon {
        Icon::Settings | Icon::Sun | Icon::Brightness | Icon::Globe => SymbolEffect::Rotate,
        Icon::Bell | Icon::Timer => SymbolEffect::Wiggle,
        Icon::Volume | Icon::MusicNote | Icon::Wifi => SymbolEffect::VariableWave,
        Icon::CheckboxChecked => SymbolEffect::DrawOn(progress),
        _ => SymbolEffect::Bounce,
    }
}

/// Evaluate a one-shot animation's normalized progress in `0.0..=1.0`, returning `None`
/// once `elapsed >= duration` so the animation stops cleanly and returns to 0% CPU.
pub(crate) fn anim_progress(elapsed: f32, duration: f32) -> Option<f32> {
    if !elapsed.is_finite() || duration <= 0.0 || elapsed >= duration {
        None
    } else {
        Some((elapsed / duration).clamp(0.0, 1.0))
    }
}

/// Exponentially damp `current` toward `target` over `dt` seconds for 60-120fps inertia scroll.
/// Returns `(next_value, still_animating)`.
pub(crate) fn step_smooth_scroll(
    current: f32,
    target: f32,
    dt: f32,
    reduced_motion: bool,
) -> (f32, bool) {
    let diff = target - current;
    if reduced_motion || diff.abs() < 0.25 {
        return (target, false);
    }
    let dt = dt.clamp(0.001, 0.05);
    let alpha = 1.0 - (-14.0 * dt).exp();
    let next = current + diff * alpha;
    if (target - next).abs() < 0.25 {
        (target, false)
    } else {
        (next, true)
    }
}

impl Win {
    fn lang(&self) -> Language {
        i18n::language_from_json(&self.json)
    }

    fn s(&self) -> &'static Strings {
        i18n::strings(self.lang())
    }

    fn is_searching(&self) -> bool {
        !self.search_query.trim().is_empty()
    }

    fn ensure_section_visible_in_sidebar(&mut self, s: Section) {
        let Some(idx) = SECTIONS.iter().position(|x| *x == s) else { return };
        let list = sidebar_list_rect();
        let item_top = idx as f32 * SIDEBAR_ITEM_H;
        let item_bot = item_top + SIDEBAR_ITEM_H;
        let mut target = self.side_scroll_target;
        if item_top < target {
            target = item_top;
        } else if item_bot > target + list.h {
            target = (item_bot - list.h).max(0.0);
        }
        self.side_scroll_target = clamp_scroll(target, sidebar_content_h(), list.h);
        if self.reduced_motion {
            self.side_scroll = self.side_scroll_target;
        } else if (self.side_scroll_target - self.side_scroll).abs() >= 0.25 {
            self.scroll_animating = true;
            self.start_anim_timer();
        }
    }

    fn start_anim_timer(&self) {
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_ANIM, ANIM_FRAME_MS, None);
        }
    }

    fn trigger_side_anim(&mut self, idx: usize) {
        if let Some(slot) = self.side_anim_at.get_mut(idx) {
            *slot = Some(Instant::now());
            self.start_anim_timer();
        }
    }

    fn has_active_icon_anims(&self) -> bool {
        self.side_anim_at.iter().any(Option::is_some)
            || self.search_anim_at.is_some()
            || self.popup_anim_at.is_some()
    }

    fn set_section(&mut self, s: Section) {
        self.commit_text();
        self.search_query.clear();
        self.search_focus = false;
        self.search_sections.clear();
        self.section = s;
        self.rows = sections::rows_in(s, self.lang());
        let (lay, h) = sections::layout_rows(&self.rows);
        self.lay = lay;
        self.content_h = h;
        self.scroll = 0.0;
        self.scroll_target = 0.0;
        self.open_dd = None;
        self.popup_anim_at = None;
        self.focus = None;
        self.kbd_focus = None;
        self.kbd_page = 0;
        self.key_focus = false;
        self.key_buf.clear();
        self.key_target = KeyTarget::Gemini;
        self.status.clear();
        self.hover = None;
        self.ensure_section_visible_in_sidebar(s);
        if let Some(idx) = SECTIONS.iter().position(|x| *x == s) {
            self.trigger_side_anim(idx);
        }
        match s {
            Section::General => self.monitors = enumerate_monitors(),
            Section::Widgets => self.refresh_key_saved(),
            Section::About => {
                if let Some(info) = updater::cached_available_release() {
                    if let Ok(mut guard) = self.update_state.lock() {
                        if matches!(*guard, UpdateUiState::Idle | UpdateUiState::UpToDate(_)) {
                            *guard = UpdateUiState::Available(info);
                        }
                    }
                }
                self.sync_update_state();
            }
            _ => {}
        }
        self.invalidate();
    }

    fn current_update_state(&self) -> UpdateUiState {
        self.update_state
            .lock()
            .map(|g| g.clone())
            .unwrap_or(UpdateUiState::Idle)
    }

    fn sync_update_state(&mut self) {
        let lang = self.lang();
        let s = i18n::strings(lang);
        match self.current_update_state() {
            UpdateUiState::Idle => {}
            UpdateUiState::Checking => {
                self.status = check_for_updates_in(lang);
            }
            UpdateUiState::UpToDate(cur) => {
                self.manual_update_check = false;
                self.status = i18n::format(s.up_to_date, &[&cur]);
            }
            UpdateUiState::Available(info) => {
                let badge = if info.prerelease { " (Beta)" } else { "" };
                self.status = i18n::format(s.update_available, &[&info.version, &badge]);
                if self.manual_update_check {
                    self.manual_update_check = false;
                    self.pending_update_popup = Some(info);
                }
            }
            UpdateUiState::Downloading(ver) => {
                self.status = i18n::format(s.downloading_version, &[&ver]);
            }
            UpdateUiState::Installing(ver) => {
                self.status = i18n::format(s.installing_version, &[&ver]);
                self.close_requested = true;
                self.bus.emit(AppEvent::RequestExit);
            }
            UpdateUiState::Error(err) => {
                self.manual_update_check = false;
                self.status = format!("{}: {err}", s.update_failed);
            }
        }
    }

    fn start_update_check(&mut self) {
        if matches!(
            self.current_update_state(),
            UpdateUiState::Checking | UpdateUiState::Downloading(_) | UpdateUiState::Installing(_)
        ) {
            return;
        }
        if let Ok(mut guard) = self.update_state.lock() {
            *guard = UpdateUiState::Checking;
        }
        self.manual_update_check = true;
        self.status = check_for_updates_in(self.lang());
        let channel = updater::UpdateChannel::from_setting(&self.store.get().updates.channel);
        let state = Arc::clone(&self.update_state);
        let raw_hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let next = match updater::check_latest_release_for_channel(channel) {
                Ok(UpdateStatus::UpToDate { current }) => UpdateUiState::UpToDate(current),
                Ok(UpdateStatus::Available(info)) => UpdateUiState::Available(info),
                Err(e) => UpdateUiState::Error(e),
            };
            if let Ok(mut guard) = state.lock() {
                *guard = next;
            }
            if raw_hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        HWND(raw_hwnd as *mut core::ffi::c_void),
                        WM_APP_UPDATE_STATE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
    }

    fn start_update_install(&mut self) {
        if matches!(
            self.current_update_state(),
            UpdateUiState::Checking | UpdateUiState::Downloading(_) | UpdateUiState::Installing(_)
        ) {
            return;
        }
        let available = match self.current_update_state() {
            UpdateUiState::Available(info) => Some(info),
            _ => updater::cached_available_release(),
        };
        let Some(info) = available else {
            self.start_update_check();
            return;
        };
        if let Ok(mut guard) = self.update_state.lock() {
            *guard = UpdateUiState::Downloading(info.version.clone());
        }
        self.status = i18n::format(self.s().downloading_version, &[&info.version]);
        let state = Arc::clone(&self.update_state);
        let bus = self.bus.clone();
        let raw_hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let ver = info.version.clone();
            match updater::download_and_apply_update(&info) {
                Ok(()) => {
                    if let Ok(mut guard) = state.lock() {
                        *guard = UpdateUiState::Installing(ver);
                    }
                    if raw_hwnd != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(raw_hwnd as *mut core::ffi::c_void),
                                WM_APP_UPDATE_STATE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    bus.emit(AppEvent::RequestExit);
                }
                Err(e) => {
                    if let Ok(mut guard) = state.lock() {
                        *guard = UpdateUiState::Error(e);
                    }
                    if raw_hwnd != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(raw_hwnd as *mut core::ffi::c_void),
                                WM_APP_UPDATE_STATE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
        });
    }

    fn rebuild_rows(&mut self) {
        let lang = self.lang();
        if self.is_searching() {
            let (rows, secs) = sections::search_rows_in(&self.search_query, lang);
            let (lay, h) = sections::layout_rows(&rows);
            self.rows = rows;
            self.search_sections = secs;
            self.lay = lay;
            self.content_h = h;
            if self.rows.iter().any(|r| matches!(r.ctl, Ctl::Monitor)) {
                self.monitors = enumerate_monitors();
            }
            if self.rows.iter().any(|r| matches!(r.ctl, Ctl::ApiKey(_))) {
                self.refresh_key_saved();
            }
        } else {
            self.search_sections.clear();
            self.rows = sections::rows_in(self.section, lang);
            let (lay, h) = sections::layout_rows(&self.rows);
            self.lay = lay;
            self.content_h = h;
        }
        self.invalidate();
    }

    fn refresh_search(&mut self) {
        self.commit_text();
        self.open_dd = None;
        self.focus = None;
        self.kbd_focus = None;
        self.kbd_page = 0;
        self.key_focus = false;
        self.hover = None;
        self.scroll = 0.0;
        self.scroll_target = 0.0;
        self.rebuild_rows();
    }

    fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_focus = false;
        self.refresh_search();
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, BOOL(0));
        }
    }

    fn reload_json(&mut self) {
        let prev_lang = self.lang();
        self.json = serde_json::to_value(self.store.get()).unwrap_or(Value::Null);
        self.sync_window_theme();
        let font_id = self
            .cur("/appearance/fontFamily")
            .and_then(|v| v.as_str())
            .unwrap_or("geist");
        let _ = self
            .gfx
            .set_font_preference(fonts::FontPreference::from_setting(font_id));
        let next_lang = self.lang();
        if next_lang != prev_lang {
            set_window_title(self.hwnd, i18n::strings(next_lang).window_settings_title);
            self.open_dd = None;
            self.rebuild_rows();
        }
    }

    fn refresh_high_contrast(&mut self) {
        let next = system_high_contrast_palette();
        if next != self.hc_palette {
            self.hc_palette = next;
            self.invalidate();
        }
    }

    fn sync_window_theme(&mut self) {
        self.win_light_theme = windows_apps_use_light_theme();
        let next_light = resolve_light_mode(&self.json, self.win_light_theme);
        if next_light != self.is_light_mode {
            self.is_light_mode = next_light;
            unsafe {
                let dark_mode: i32 = if next_light { 0 } else { 1 };
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark_mode as *const i32 as *const core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                );
                let border_col: u32 = if next_light { 0x00D1D1D6 } else { 0x002E2E32 };
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_BORDER_COLOR,
                    &border_col as *const u32 as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
    }

    fn apply_patch(&mut self, patch: Value) {
        match self.store.update_patch(patch) {
            Ok(_) => {
                self.reload_json();
                self.bus.emit(AppEvent::SettingsChanged);
            }
            Err(e) => self.status = e,
        }
    }

    fn apply(&mut self, path: &str, val: Value) {
        let patch = sections::build_patch(&self.json, path, val.clone());
        self.apply_patch(patch);
        if path == "/general/launchAtStartup" {
            if let Some(b) = val.as_bool() {
                let _ = autostart::set_enabled(b);
            }
        } else if path == "/updates/channel" {
            updater::cache_available_release(None);
            if let Ok(mut guard) = self.update_state.lock() {
                *guard = UpdateUiState::Idle;
            }
            self.start_update_check();
        }
    }

    fn run_button_action(&mut self, action: Action) {
        match action {
            Action::CheckUpdates => self.start_update_check(),
            Action::InstallUpdate => self.start_update_install(),
            Action::Preview(kind) => {
                self.status = dispatch_preview_in(self.lang(), &self.bus, kind)
            }
            Action::ResetWidgetOrder => {
                self.apply("/dock/widget_order", Value::Array(Vec::new()));
                self.apply("/dock/item_order", Value::Array(Vec::new()));
                self.status = self.s().dock_order_reset.to_string();
            }
            Action::ResetLyricsOffset => {
                self.apply("/music/lyricsOffsetMs", Value::from(0));
            }
            Action::BackupData => self.pending_json_action = Some(Action::BackupData),
            Action::RestoreBackup => self.pending_json_action = Some(Action::RestoreBackup),
            Action::ExportTheme => self.pending_json_action = Some(Action::ExportTheme),
            Action::ImportTheme => self.pending_json_action = Some(Action::ImportTheme),
            Action::ExportDiagnostics => {
                self.pending_json_action = Some(Action::ExportDiagnostics)
            }
            Action::ShowOnboarding => self.pending_onboarding = true,
        }
    }

    fn cur(&self, path: &str) -> Option<&Value> {
        sections::json_at(&self.json, path)
    }

    fn opts_len(&self, i: usize) -> usize {
        match self.rows[i].ctl {
            Ctl::Seg(_, o) | Ctl::Drop(_, o) => o.len(),
            Ctl::Monitor => self.monitors.len(),
            _ => 0,
        }
    }

    fn option_labels(&self, i: usize) -> Vec<String> {
        match self.rows[i].ctl {
            Ctl::Seg(_, o) | Ctl::Drop(_, o) => o.iter().map(|(l, _)| (*l).to_string()).collect(),
            Ctl::Monitor => self
                .monitors
                .iter()
                .enumerate()
                .map(|(k, m)| monitor_title_in(k, m, self.lang()))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn selected_option(&self, i: usize) -> Option<usize> {
        match self.rows[i].ctl {
            Ctl::Seg(p, o) | Ctl::Drop(p, o) => {
                let cur = self.cur(p)?;
                o.iter().position(|(_, v)| sections::opt_matches(cur, v))
            }
            Ctl::Monitor => {
                if self.cur("/display/monitorMode").and_then(|v| v.as_str()) != Some("specific") {
                    return None;
                }
                let id = self.cur("/display/specificMonitorId")?.as_str()?.to_string();
                self.monitors.iter().position(|m| m.id == id)
            }
            _ => None,
        }
    }

    fn pick_option(&mut self, i: usize, o: usize) {
        match self.rows[i].ctl {
            Ctl::Seg(p, opts) | Ctl::Drop(p, opts) => {
                let Some((_, v)) = opts.get(o) else { return };
                if p == "/display/monitorMode" {
                    let patch = match *v {
                        "specific" => {
                            let id = self
                                .monitors
                                .iter()
                                .find(|m| m.is_primary)
                                .or(self.monitors.first())
                                .map(|m| m.id.clone());
                            let keep = self.cur("/display/specificMonitorId").cloned().unwrap_or(Value::Null);
                            let id_val = if keep.is_string() { keep } else { id.map(Value::from).unwrap_or(Value::Null) };
                            json!({"display": {"monitorMode": "specific", "specificMonitorId": id_val}})
                        }
                        "primary" => json!({"display": {"monitorMode": "primary", "specificMonitorId": null}}),
                        other => json!({"display": {"monitorMode": other}}),
                    };
                    self.apply_patch(patch);
                } else {
                    let val = sections::coerce(self.cur(p), v);
                    self.apply(p, val);
                }
            }
            Ctl::Monitor => {
                if let Some(m) = self.monitors.get(o) {
                    let patch = json!({"display": {"monitorMode": "specific", "specificMonitorId": m.id}});
                    self.apply_patch(patch);
                }
            }
            _ => {}
        }
    }

    // ---- text editing ----

    fn commit_text(&mut self) {
        if let Some(i) = self.focus.take() {
            let path = match self.rows[i].ctl {
                Ctl::Text(path, _) | Ctl::FilePath(path, _) => Some(path),
                _ => None,
            };
            if let Some(path) = path {
                let new = std::mem::take(&mut self.text_buf);
                let old = self.cur(path).and_then(|v| v.as_str()).unwrap_or("").to_string();
                if new != old {
                    if (path.ends_with("accentColor") || path.ends_with("accent_hex"))
                        && !valid_hex_color(&new)
                    {
                        self.status = self.s().accent_color_invalid.to_string();
                    } else if path == "/dock/glass/custom_start_icon" {
                        let val = if new.trim().is_empty() {
                            Value::Null
                        } else {
                            Value::String(new)
                        };
                        self.apply(path, val);
                    } else {
                        self.apply(path, Value::String(new));
                    }
                }
            }
        }
        self.key_focus = false;
    }

    fn focus_text(&mut self, i: usize) {
        if self.focus == Some(i) {
            return;
        }
        self.commit_text();
        if let Ctl::Text(path, _) | Ctl::FilePath(path, _) = self.rows[i].ctl {
            self.text_buf = self.cur(path).and_then(|v| v.as_str()).unwrap_or("").to_string();
            self.focus = Some(i);
        }
    }

    fn refresh_key_saved(&mut self) {
        self.key_saved = dpapi::has_key_at(&dpapi::ai_key_path());
        self.openai_key_saved = dpapi::has_key_at(&dpapi::openai_key_path());
    }

    fn save_key(&mut self, target: KeyTarget) {
        if self.key_target != target {
            self.status = self.s().click_key_field_first.to_string();
            return;
        }
        let typed = std::mem::take(&mut self.key_buf);
        if typed.trim().is_empty() {
            self.status = self.s().paste_key_first.to_string();
            return;
        }
        // DPAPI only: the key never touches settings.json.
        let res = match target {
            KeyTarget::Gemini => dpapi::save_ai_key(&typed),
            KeyTarget::OpenAi => dpapi::save_openai_key(&typed),
        };
        match res {
            Ok(_) => self.status = self.s().api_key_saved.to_string(),
            Err(e) => self.status = e,
        }
        self.refresh_key_saved();
        self.key_focus = false;
    }

    fn remove_key(&mut self, target: KeyTarget) {
        if self.key_target == target {
            self.key_buf.clear();
        }
        let res = match target {
            KeyTarget::Gemini => dpapi::save_ai_key(""),
            KeyTarget::OpenAi => dpapi::save_openai_key(""),
        };
        match res {
            Ok(_) => self.status = self.s().api_key_removed.to_string(),
            Err(e) => self.status = e,
        }
        self.refresh_key_saved();
        self.key_focus = false;
    }

    // ---- pages ----

    fn pages_order(&self) -> Vec<String> {
        if matches!(self.drag, Drag::Page { .. }) {
            return self.page_tmp.clone();
        }
        self.string_list("/pages/order")
    }

    fn string_list(&self, path: &str) -> Vec<String> {
        self.cur(path)
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    fn toggle_page(&mut self, idx: usize) {
        let order = self.string_list("/pages/order");
        let mut hidden = self.string_list("/pages/hidden");
        let Some(id) = order.get(idx).cloned() else { return };
        if let Some(pos) = hidden.iter().position(|h| *h == id) {
            hidden.remove(pos);
        } else if hidden.len() + 1 < order.len() {
            hidden.push(id);
        } else {
            self.status = self.s().at_least_one_page_visible.to_string();
            return;
        }
        self.apply_patch(sections::pages_patch(&order, &hidden));
    }

    // ---- hit testing ----

    fn dropdown_label(&self, i: usize) -> String {
        let labels = self.option_labels(i);
        match self.selected_option(i) {
            Some(k) => labels[k].clone(),
            None => match self.rows[i].ctl {
                Ctl::Monitor => self.s().choose_display.to_string(),
                Ctl::Drop(path, _) => self
                    .cur(path)
                    .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                    .unwrap_or_default(),
                _ => String::new(),
            },
        }
    }

    fn dropdown_pill_w(&self, i: usize) -> f32 {
        let label = self.dropdown_label(i);
        let tw = self.gfx.measure_text(&label, &self.gfx.fmts.label);
        sections::dropdown_pill_width(tw)
    }

    /// Full width of row `i`'s segmented control fitted to its widest localized label.
    fn seg_control_w(&self, i: usize) -> f32 {
        let Ctl::Seg(_, opts) = self.rows[i].ctl else {
            return 0.0;
        };
        let max_label_w = opts
            .iter()
            .map(|(l, _)| self.gfx.measure_text(l, &self.gfx.fmts.label_center))
            .fold(0.0_f32, f32::max);
        sections::seg_width_for_labels(opts.len(), max_label_w)
    }

    fn hit_at(&self, lx: f32, ly: f32) -> Option<Hit> {
        let searching = self.is_searching();
        if lx < L::SIDEBAR_W || ly < sections::scroll_view_top(searching) {
            return None;
        }
        let cy = ly - sections::content_top_offset(searching) + self.scroll;
        let n = |i: usize| self.opts_len(i);
        let dw = |i: usize| self.dropdown_pill_w(i);
        let sw = |i: usize| self.seg_control_w(i);
        sections::hit_test_with_widths(
            &self.rows,
            &self.lay,
            &n,
            &dw,
            &sw,
            self.open_dd,
            lx,
            cy,
            self.scroll + sections::scroll_view_height(searching),
        )
    }

    /// When searching, clicking the non-control area of a matched row jumps cleanly to its section.
    fn search_row_section_at(&self, lx: f32, ly: f32) -> Option<Section> {
        if !self.is_searching() || lx < sections::inner_left() || lx > sections::inner_right() || ly < L::HEADER_H {
            return None;
        }
        let cy = ly - sections::content_top_offset(true) + self.scroll;
        for (i, l) in self.lay.iter().enumerate() {
            if cy >= l.y && cy < l.y + l.h {
                return self.search_sections.get(i).copied();
            }
        }
        None
    }

    fn slider_value(&self, i: usize, lx: f32) -> Option<(&'static str, f32)> {
        if let Ctl::Slider { path, min, max, step, .. } = self.rows[i].ctl {
            let r = sections::control_rect(&self.rows[i].ctl, 0, self.lay[i]);
            return Some((path, slider_x_to_value(lx, r.x, r.w, min, max, step)));
        }
        None
    }

    fn apply_slider(&mut self, i: usize, lx: f32, force: bool) {
        let Some((path, v)) = self.slider_value(i, lx) else { return };
        let cur = self.cur(path).and_then(|c| c.as_f64()).unwrap_or(f64::NAN);
        if (cur - v as f64).abs() < 1e-6 {
            return;
        }
        if !force && self.last_slider_apply.elapsed() < SLIDER_APPLY_INTERVAL {
            return;
        }
        self.last_slider_apply = Instant::now();
        let val = sections::number_like(self.cur(path), v as f64);
        self.apply(path, val);
    }

    // ---- input ----

    fn on_mouse_move(&mut self, lx: f32, ly: f32) {
        self.cursor_x = lx;
        match self.drag {
            Drag::Slider(i) => {
                self.apply_slider(i, lx, false);
                self.invalidate();
                return;
            }
            Drag::Page { cur } => {
                if let Some(pi) = self.pages_row_index() {
                    let list = sections::control_rect(&Ctl::Pages, 0, self.lay[pi]);
                    let cy = ly - sections::content_top_offset(self.is_searching()) + self.scroll;
                    if let Some(idx) = row_index_at(cy, list.y, L::PAGE_ROW_H, sections::PAGE_COUNT, true) {
                        if idx != cur {
                            reorder(&mut self.page_tmp, cur, idx);
                            self.drag = Drag::Page { cur: idx };
                        }
                    }
                }
                self.invalidate();
                return;
            }
            Drag::None => {}
        }
        let hover = self.hit_at(lx, ly);
        let list_vp = sidebar_list_rect();
        let side = if list_vp.contains(lx, ly) {
            (0..SECTIONS.len()).find(|&i| sidebar_item_rect(i, self.side_scroll).contains(lx, ly))
        } else {
            None
        };
        let hc = close_rect().contains(lx, ly);
        let hm = min_rect().contains(lx, ly);
        let hs = search_rect().contains(lx, ly);
        let hsc = !self.search_query.is_empty() && search_clear_rect().contains(lx, ly);
        let hi = identity_card_rect().contains(lx, ly);
        let hh = if self.is_searching() {
            None
        } else {
            hero_preview::hit_test_switcher(self.section, lx, ly)
        };
        if hover != self.hover
            || side != self.hover_side
            || hc != self.hover_close
            || hm != self.hover_min
            || hs != self.hover_search
            || hsc != self.hover_search_clear
            || hi != self.hover_identity
            || hh != self.hover_hero
        {
            let prev_side = self.hover_side;
            self.hover = hover;
            self.hover_side = side;
            self.hover_close = hc;
            self.hover_min = hm;
            self.hover_search = hs;
            self.hover_search_clear = hsc;
            self.hover_identity = hi;
            self.hover_hero = hh;
            if side != prev_side {
                if let Some(i) = side {
                    self.trigger_side_anim(i);
                }
            }
            self.invalidate();
        }
    }

    fn pages_row_index(&self) -> Option<usize> {
        self.rows.iter().position(|r| matches!(r.ctl, Ctl::Pages))
    }

    /// Returns true when the window should capture the mouse.
    fn on_lbutton_down(&mut self, lx: f32, ly: f32) -> bool {
        self.kbd_focus = None;
        self.kbd_page = 0;
        if close_rect().contains(lx, ly) {
            self.close_requested = true;
            return false;
        }
        if min_rect().contains(lx, ly) {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            }
            return false;
        }
        if !self.search_query.is_empty() && search_clear_rect().contains(lx, ly) {
            self.clear_search();
            return false;
        }
        if search_rect().contains(lx, ly) {
            self.commit_text();
            self.open_dd = None;
            self.popup_anim_at = None;
            if !self.search_focus {
                self.search_anim_at = Some(Instant::now());
                self.start_anim_timer();
            }
            self.search_focus = true;
            self.invalidate();
            return false;
        }
        if identity_card_rect().contains(lx, ly) {
            self.set_section(Section::About);
            return false;
        }
        if sidebar_list_rect().contains(lx, ly) {
            if let Some(i) = (0..SECTIONS.len()).find(|&i| sidebar_item_rect(i, self.side_scroll).contains(lx, ly)) {
                self.set_section(SECTIONS[i]);
                return false;
            }
        }
        self.search_focus = false;

        // Interactive switcher inside the sticky top Live Hero Preview card.
        if !self.is_searching() {
            if let Some(seg) = hero_preview::hit_test_switcher(self.section, lx, ly) {
                self.commit_text();
                self.open_dd = None;
                self.popup_anim_at = None;
                let sec_idx = SECTIONS.iter().position(|s| *s == self.section).unwrap_or(0);
                self.hero_modes[sec_idx] = seg;
                match self.section {
                    Section::General => {
                        let prof = match seg {
                            1 => "work",
                            2 => "gaming",
                            _ => "normal",
                        };
                        self.apply("/general/scenarioProfile", Value::String(prof.to_string()));
                    }
                    Section::Notch => {
                        if let Some(mode) = PreviewMode::from_index(seg) {
                            self.preview_mode = mode;
                        }
                    }
                    Section::About => {
                        self.start_update_check();
                    }
                    _ => {}
                }
                self.start_anim_timer();
                self.invalidate();
                return false;
            }
        }

        let hit = self.hit_at(lx, ly);

        // An open dropdown consumes the click (select an option or just close).
        if let Some(open) = self.open_dd.take() {
            self.popup_anim_at = None;
            self.invalidate();
            match hit {
                Some(Hit::DropOpt(i, o)) => self.pick_option(i, o),
                Some(Hit::Drop(i)) if i == open => {}
                _ => {}
            }
            if !matches!(hit, Some(Hit::Drop(i)) if i != open) {
                return false;
            }
        }

        // Moving focus away from a text field commits it.
        let keep_focus = matches!(hit, Some(Hit::Text(i)) if Some(i) == self.focus)
            || matches!(hit, Some(Hit::KeyField(_)));
        if !keep_focus {
            self.commit_text();
        }

        if hit.is_none() {
            if let Some(sec) = self.search_row_section_at(lx, ly) {
                self.set_section(sec);
                return false;
            }
        }

        let mut capture = false;
        match hit {
            Some(Hit::Toggle(i)) => {
                if let Ctl::Toggle(p) = self.rows[i].ctl {
                    let next = !self.cur(p).and_then(|v| v.as_bool()).unwrap_or(false);
                    self.apply(p, Value::Bool(next));
                }
            }
            Some(Hit::Slider(i)) => {
                self.drag = Drag::Slider(i);
                self.apply_slider(i, lx, true);
                capture = true;
            }
            Some(Hit::Seg(i, o)) => self.pick_option(i, o),
            Some(Hit::Drop(i)) => {
                if matches!(self.rows[i].ctl, Ctl::Monitor) {
                    self.monitors = enumerate_monitors();
                }
                self.open_dd = Some(i);
                self.popup_anim_at = Some(Instant::now());
                self.start_anim_timer();
            }
            Some(Hit::Text(i)) => self.focus_text(i),
            Some(Hit::Browse(i)) => {
                if let Ctl::FilePath(path, _) = self.rows[i].ctl {
                    self.pending_browse = Some(path);
                }
            }
            Some(Hit::KeyField(i)) => {
                self.focus = None;
                let target = match self.rows[i].ctl {
                    Ctl::ApiKey(k) => k,
                    _ => KeyTarget::Gemini,
                };
                if !self.key_focus || self.key_target != target {
                    self.key_buf.clear();
                }
                self.key_target = target;
                self.key_focus = true;
            }
            Some(Hit::KeySave(target)) => self.save_key(target),
            Some(Hit::KeyRemove(target)) => self.remove_key(target),
            Some(Hit::Button(i)) => {
                if let Ctl::Button(_, action) = self.rows[i].ctl {
                    self.run_button_action(action);
                }
            }
            Some(Hit::ThemeSwatch(i, idx)) => {
                if let (Ctl::ThemeGrid(path), Some(swatch)) =
                    (self.rows[i].ctl, sections::DOCK_THEMES.get(idx))
                {
                    self.apply(path, Value::String(swatch.id.to_string()));
                }
            }
            Some(Hit::PageRow(p)) => {
                self.page_tmp = self.string_list("/pages/order");
                self.drag = Drag::Page { cur: p };
                capture = true;
            }
            Some(Hit::PageToggle(p)) => self.toggle_page(p),
            Some(Hit::DropOpt(..)) | None => {}
        }
        self.invalidate();
        capture
    }

    fn on_lbutton_up(&mut self, lx: f32) {
        match self.drag {
            Drag::Slider(i) => self.apply_slider(i, lx, true),
            Drag::Page { .. } => {
                let order = self.page_tmp.clone();
                if order != self.string_list("/pages/order") {
                    let hidden = self.string_list("/pages/hidden");
                    self.apply_patch(sections::pages_patch(&order, &hidden));
                }
            }
            Drag::None => {}
        }
        self.drag = Drag::None;
        self.invalidate();
    }

    fn on_wheel(&mut self, delta: i16) {
        self.open_dd = None;
        self.popup_anim_at = None;
        if self.cursor_x < L::SIDEBAR_W {
            let next = self.side_scroll_target - (delta as f32 / 120.0) * 44.0;
            self.side_scroll_target = clamp_scroll(next, sidebar_content_h(), sidebar_list_rect().h);
            if self.reduced_motion {
                self.side_scroll = self.side_scroll_target;
            } else {
                self.scroll_animating = true;
                self.start_anim_timer();
            }
        } else {
            let next = self.scroll_target - (delta as f32 / 120.0) * 64.0;
            self.scroll_target = clamp_scroll(next, self.content_h, sections::scroll_view_height(self.is_searching()));
            if self.reduced_motion {
                self.scroll = self.scroll_target;
            } else {
                self.scroll_animating = true;
                self.start_anim_timer();
            }
        }
        self.invalidate();
    }

    fn on_char(&mut self, ch: u32) {
        if self.search_focus {
            if edit_text(&mut self.search_query, ch, 64) {
                self.refresh_search();
            }
        } else if self.key_focus {
            if edit_text(&mut self.key_buf, ch, 256) {
                self.invalidate();
            }
        } else if self.focus.is_some() && edit_text(&mut self.text_buf, ch, 512) {
            self.invalidate();
        }
    }

    fn on_key(&mut self, vk: u16) {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let text_editing = self.search_focus || self.key_focus || self.focus.is_some();

        if vk == VK_ESCAPE.0 {
            if self.open_dd.take().is_some() {
                self.popup_anim_at = None;
            } else if self.search_focus || self.is_searching() {
                self.clear_search();
            } else if self.focus.take().is_some() {
                self.text_buf.clear();
            } else if self.key_focus {
                self.key_focus = false;
                self.key_buf.clear();
            } else {
                self.close_requested = true;
            }
        } else if vk == VK_TAB.0 {
            self.move_kbd_focus(!shift);
        } else if text_editing {
            if vk == VK_RETURN.0 {
                if self.search_focus {
                    if let Some(&sec) = self.search_sections.first() {
                        self.set_section(sec);
                    } else {
                        self.search_focus = false;
                    }
                } else if self.key_focus {
                    self.save_key(self.key_target);
                } else {
                    self.commit_text();
                }
            } else if ctrl && vk == b'V' as u16 {
                if let Some(text) = clipboard_text() {
                    let one_line: String = text.chars().filter(|c| !c.is_control()).collect();
                    if self.search_focus {
                        self.search_query.push_str(one_line.trim());
                        self.search_query.truncate(64);
                        self.refresh_search();
                        return;
                    } else if self.key_focus {
                        self.key_buf.push_str(one_line.trim());
                        self.key_buf.truncate(256);
                    } else if self.focus.is_some() {
                        self.text_buf.push_str(&one_line);
                    }
                }
            }
        } else if let Some(open) = self.open_dd {
            if vk == VK_UP.0 || vk == VK_LEFT.0 {
                self.step_option(open, -1);
            } else if vk == VK_DOWN.0 || vk == VK_RIGHT.0 {
                self.step_option(open, 1);
            } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                self.open_dd = None;
                self.popup_anim_at = None;
            }
        } else if vk == VK_UP.0 {
            self.move_kbd_focus(false);
        } else if vk == VK_DOWN.0 {
            self.move_kbd_focus(true);
        } else if vk == VK_LEFT.0 {
            self.activate_focused(NavKey::Left);
        } else if vk == VK_RIGHT.0 {
            self.activate_focused(NavKey::Right);
        } else if vk == VK_RETURN.0 {
            if self.kbd_focus.is_some() {
                self.activate_focused(NavKey::Enter);
            } else {
                self.commit_text();
            }
        } else if vk == VK_SPACE.0 {
            if self.kbd_focus.is_some() {
                self.activate_focused(NavKey::Space);
            }
        }
        self.invalidate();
    }

    fn move_kbd_focus(&mut self, forward: bool) {
        let anchor = self.kbd_focus.or(self.focus).or_else(|| {
            if self.key_focus {
                self.rows
                    .iter()
                    .position(|r| matches!(r.ctl, Ctl::ApiKey(t) if t == self.key_target))
            } else {
                None
            }
        });
        self.commit_text();
        self.search_focus = false;
        self.open_dd = None;
        self.popup_anim_at = None;
        let next = sections::next_focusable(&self.rows, anchor, forward);
        if next != self.kbd_focus {
            self.kbd_page = 0;
        }
        self.kbd_focus = next;
        self.ensure_kbd_focus_visible();
        self.invalidate();
    }

    fn ensure_kbd_focus_visible(&mut self) {
        let Some(i) = self.kbd_focus else { return };
        let Some(lay) = self.lay.get(i).copied() else { return };
        let Some(ctl) = self.rows.get(i).map(|r| r.ctl) else { return };
        let searching = self.is_searching();
        let view_top =
            sections::scroll_view_top(searching) - sections::content_top_offset(searching);
        let view_h = sections::scroll_view_height(searching);
        let (row_top, row_bottom) = match ctl {
            Ctl::Pages => {
                let list = sections::control_rect(&Ctl::Pages, 0, lay);
                let k = self.kbd_page.min(sections::PAGE_COUNT.saturating_sub(1));
                let pr = sections::page_row_rect(list, k);
                (pr.y, pr.bottom())
            }
            _ => (lay.y, lay.y + lay.h),
        };
        let target = sections::scroll_to_reveal(
            self.scroll_target,
            row_top,
            row_bottom,
            view_top,
            view_h,
            self.content_h,
            8.0,
        );
        if (target - self.scroll_target).abs() > 0.5 {
            self.scroll_target = target;
            if self.reduced_motion {
                self.scroll = target;
                self.scroll_animating = false;
            } else {
                self.scroll_animating = true;
                self.start_anim_timer();
            }
        }
    }

    fn activate_focused(&mut self, key: NavKey) {
        let Some(i) = self.kbd_focus else { return };
        let Some(ctl) = self.rows.get(i).map(|r| r.ctl) else { return };
        match sections::activation_for(&ctl, key) {
            KeyAct::None => {}
            KeyAct::Toggle => {
                if let Ctl::Toggle(p) = ctl {
                    let next = !self.cur(p).and_then(|v| v.as_bool()).unwrap_or(false);
                    self.apply(p, Value::Bool(next));
                }
            }
            KeyAct::Button(action) => self.run_button_action(action),
            KeyAct::Step(delta) => self.step_option(i, delta),
            KeyAct::OpenDropdown => {
                if matches!(ctl, Ctl::Monitor) {
                    self.monitors = enumerate_monitors();
                }
                self.open_dd = Some(i);
                self.popup_anim_at = Some(Instant::now());
                self.start_anim_timer();
            }
            KeyAct::FocusText => self.focus_text(i),
            KeyAct::FocusKey(target) => {
                self.commit_text();
                self.focus = None;
                if !self.key_focus || self.key_target != target {
                    self.key_buf.clear();
                }
                self.key_target = target;
                self.key_focus = true;
            }
            KeyAct::BrowseFile => {
                if let Ctl::FilePath(path, _) = ctl {
                    self.pending_browse = Some(path);
                }
            }
            KeyAct::AdjustSlider(delta) => self.step_slider(i, delta),
            KeyAct::CycleTheme(delta) => self.step_theme(i, delta),
            KeyAct::PageMove(delta) => self.move_page_cursor(delta),
            KeyAct::PageToggle => {
                let page = self.kbd_page.min(sections::PAGE_COUNT.saturating_sub(1));
                self.toggle_page(page);
            }
        }
        self.invalidate();
    }

    fn step_option(&mut self, i: usize, delta: i32) {
        let n = self.opts_len(i);
        if n == 0 {
            return;
        }
        let next = match self.selected_option(i) {
            Some(cur) => (cur as i32 + delta).rem_euclid(n as i32) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    n - 1
                }
            }
        };
        self.pick_option(i, next);
    }

    fn step_slider(&mut self, i: usize, delta: i32) {
        let Some(Ctl::Slider { path, min, max, step, .. }) =
            self.rows.get(i).map(|r| r.ctl)
        else {
            return;
        };
        let cur = self
            .cur(path)
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite())
            .unwrap_or(min as f64) as f32;
        let step = if step > 0.0 { step } else { 1.0 };
        let next = (cur + delta as f32 * step).clamp(min, max);
        let val = sections::number_like(self.cur(path), next as f64);
        self.apply(path, val);
    }

    fn step_theme(&mut self, i: usize, delta: i32) {
        let Some(Ctl::ThemeGrid(path)) = self.rows.get(i).map(|r| r.ctl) else {
            return;
        };
        let n = sections::DOCK_THEMES.len();
        if n == 0 {
            return;
        }
        let active_id = self
            .cur(path)
            .and_then(|v| v.as_str())
            .unwrap_or("tahoe_clear");
        let cur = sections::DOCK_THEMES
            .iter()
            .position(|s| s.id == active_id)
            .unwrap_or(0) as i32;
        let next = (cur + delta).rem_euclid(n as i32) as usize;
        self.apply(
            path,
            Value::String(sections::DOCK_THEMES[next].id.to_string()),
        );
    }

    fn move_page_cursor(&mut self, delta: i32) {
        let n = sections::PAGE_COUNT;
        if n == 0 {
            return;
        }
        let cur = self.kbd_page.min(n - 1) as i32;
        self.kbd_page = (cur + delta).rem_euclid(n as i32) as usize;
        self.ensure_kbd_focus_visible();
    }

    fn focus_ring_geometry(&self, i: usize) -> Option<(Rect, f32)> {
        let row = self.rows.get(i)?;
        if !sections::is_focusable(&row.ctl) {
            return None;
        }
        let lay = *self.lay.get(i)?;
        match row.ctl {
            Ctl::Pages => {
                let list = sections::control_rect(&Ctl::Pages, 0, lay);
                let k = self.kbd_page.min(sections::PAGE_COUNT.saturating_sub(1));
                let pr = sections::page_row_rect(list, k);
                Some((
                    Rect::new(pr.x + 2.0, pr.y + 1.0, pr.w - 4.0, pr.h - 2.0),
                    10.0,
                ))
            }
            Ctl::ThemeGrid(path) => {
                let area = sections::control_rect(&Ctl::ThemeGrid(path), 0, lay);
                let active_id = self
                    .cur(path)
                    .and_then(|v| v.as_str())
                    .unwrap_or("tahoe_clear");
                let idx = sections::DOCK_THEMES
                    .iter()
                    .position(|s| s.id == active_id)
                    .unwrap_or(0);
                let rects = controls::theme_swatch_rects(area, sections::DOCK_THEMES.len());
                rects.get(idx).map(|r| {
                    (
                        Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0),
                        12.0,
                    )
                })
            }
            _ => {
                let x = sections::inner_left() + 4.0;
                let w = (sections::inner_right() - sections::inner_left() - 8.0).max(8.0);
                let h = (lay.h - 4.0).max(8.0);
                Some((Rect::new(x, lay.y + 2.0, w, h), 12.0))
            }
        }
    }

    fn draw_focus_ring(&self, p: &Painter, r: Rect, radius: f32) {
        if self.hc_palette.active {
            if let Some(contrast) = self.hc_palette.focus_ring_contrast() {
                p.stroke_rr(r, radius, contrast, 4.0);
            }
            p.stroke_rr(r, radius, self.hc_palette.focus_ring(), 2.0);
        } else {
            p.stroke_rr(r, radius, L::ACCENT, 2.0);
        }
    }

    // ---- rendering ----

    /// Refresh every spring (once per frame) and cache the values the painters read.
    fn step_anim(&mut self) {
        let flag = |s: &Self, p: &str| s.cur(p).and_then(|v| v.as_bool()).unwrap_or(false);
        let (reduced, fast) = (flag(self, "/appearance/reducedMotion"), flag(self, "/appearance/fastAnimation"));
        self.reduced_motion = reduced;
        self.motion.configure(reduced, fast);
        let dt = self.last_frame.elapsed().as_secs_f32();
        self.last_frame = Instant::now();
        self.motion.step(dt);

        // Smooth inertia scrolling for right pane and sidebar.
        let (next_scroll, main_scrolling) =
            step_smooth_scroll(self.scroll, self.scroll_target, dt, reduced);
        let (next_side, side_scrolling) =
            step_smooth_scroll(self.side_scroll, self.side_scroll_target, dt, reduced);
        self.scroll = next_scroll;
        self.side_scroll = next_side;
        self.scroll_animating = main_scrolling || side_scrolling;

        let sec = if self.is_searching() {
            format!("search:{}", self.search_query)
        } else {
            format!("{:?}", self.section)
        };
        let mut anim = vec![0.0; self.rows.len()];
        for (i, a) in anim.iter_mut().enumerate() {
            let (target, preset) = match self.rows[i].ctl {
                Ctl::Toggle(p) => (flag_at(&self.json, p) as u8 as f32, MotionPreset::Press),
                Ctl::Seg(..) => (self.selected_option(i).unwrap_or(0) as f32, MotionPreset::Content),
                _ => continue,
            };
            *a = self.motion.spring(&format!("{sec}:{i}"), target, preset);
        }
        self.anim = anim;

        let hidden = self.string_list("/pages/hidden");
        self.page_anim = self
            .pages_order()
            .iter()
            .map(|id| {
                let on = !hidden.contains(id) as u8 as f32;
                self.motion.spring(&format!("pg:{id}"), on, MotionPreset::Press)
            })
            .collect();

        let idx = SECTIONS.iter().position(|s| *s == self.section).unwrap_or(0);
        self.side_pos = self.motion.spring("side", idx as f32, MotionPreset::Page);
        let pill = self.cur("/appearance/notchStyle").and_then(|v| v.as_str()) == Some("floating");
        self.preview_t = self.motion.spring("shape", pill as u8 as f32, MotionPreset::Content);
        let (pw, ph) = self.preview_mode.shell_size();
        self.preview_w = self.motion.spring("preview_w", pw, MotionPreset::Content);
        self.preview_h = self.motion.spring("preview_h", ph, MotionPreset::Content);
        let active_hero = self.active_hero_mode_idx();
        self.hero_mode_pos = self.motion.spring(
            &format!("hero_sw:{:?}", self.section),
            active_hero as f32,
            MotionPreset::Content,
        );

        for i in 0..SECTIONS.len() {
            self.side_anim_t[i] = match self.side_anim_at[i] {
                Some(started) => match anim_progress(started.elapsed().as_secs_f32(), ICON_ANIM_DUR_SECS) {
                    Some(t) => Some(t),
                    None => {
                        self.side_anim_at[i] = None;
                        None
                    }
                },
                None => None,
            };
        }
        self.search_anim_t = match self.search_anim_at {
            Some(started) => match anim_progress(started.elapsed().as_secs_f32(), ICON_ANIM_DUR_SECS) {
                Some(t) => Some(t),
                None => {
                    self.search_anim_at = None;
                    None
                }
            },
            None => None,
        };
        self.popup_anim_t = match self.popup_anim_at {
            Some(started) => match anim_progress(started.elapsed().as_secs_f32(), POPUP_CHECK_ANIM_DUR_SECS) {
                Some(t) => Some(t),
                None => {
                    self.popup_anim_at = None;
                    None
                }
            },
            None => None,
        };
    }

    fn active_hero_mode_idx(&self) -> usize {
        let idx = SECTIONS.iter().position(|s| *s == self.section).unwrap_or(0);
        match self.section {
            Section::General => match self.cur("/general/scenarioProfile").and_then(|v| v.as_str()) {
                Some("work") => 1,
                Some("gaming") => 2,
                _ => 0,
            },
            Section::Notch => self.preview_mode.index(),
            _ => self.hero_modes[idx],
        }
    }

    /// Draw a rounded rectangle with a crisp 135-deg diagonal Liquid Glass specular rim.
    fn stroke_diagonal_rim(&self, p: &Painter, r: Rect, radius: f32, width: f32) {
        if self.hc_palette.active {
            p.stroke_rr(r, radius, self.hc_palette.window_text, width);
            return;
        }
        if p.pal.is_light {
            p.stroke_rr(r, radius, Rgba::hex(0x000000, 0.10), width);
            return;
        }
        let half = width * 0.5;
        let rr = D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: r.x + half,
                top: r.y + half,
                right: r.right() - half,
                bottom: r.bottom() - half,
            },
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0xFFFFFF, 0.28).to_d2d() },
            D2D1_GRADIENT_STOP { position: 0.5, color: Rgba::hex(0xFFFFFF, 0.06).to_d2d() },
            D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0xD2EBFF, 0.16).to_d2d() },
        ];
        unsafe {
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: r.x, y: r.y },
                    endPoint: D2D_POINT_2F { x: r.right(), y: r.bottom() },
                };
                if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                    p.ctx.DrawRoundedRectangle(&rr, &grad, width, None);
                    return;
                }
            }
        }
        p.stroke_rr(r, radius, Rgba::hex(0xFFFFFF, 0.18), width);
    }

    /// Draw a top-heavy 1 px specular border around an iOS Inset Grouped List card.
    fn stroke_card_specular(&self, p: &Painter, r: Rect, radius: f32) {
        if self.hc_palette.active {
            p.stroke_rr(r, radius, self.hc_palette.window_text, 1.0);
            return;
        }
        if p.pal.is_light {
            p.stroke_rr(r, radius, p.pal.card_border, 1.0);
            return;
        }
        let half = 0.5;
        let rr = D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: r.x + half,
                top: r.y + half,
                right: r.right() - half,
                bottom: r.bottom() - half,
            },
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0xFFFFFF, 0.13).to_d2d() },
            D2D1_GRADIENT_STOP { position: 0.35, color: Rgba::hex(0xFFFFFF, 0.07).to_d2d() },
            D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0xFFFFFF, 0.04).to_d2d() },
        ];
        unsafe {
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: r.x, y: r.y },
                    endPoint: D2D_POINT_2F { x: r.x, y: r.bottom() },
                };
                if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                    p.ctx.DrawRoundedRectangle(&rr, &grad, 1.0, None);
                    return;
                }
            }
        }
        p.stroke_rr(r, radius, Rgba::hex(0xFFFFFF, 0.07), 1.0);
    }

    /// Floating Inset Liquid Glass Sidebar (macOS Tahoe / iPadOS 26 style):
    /// rounded glass panel inset 10 px from left/top/bottom, traffic lights, search bar,
    /// Apple-ID-style Neux identity card, and scrollable category list.
    fn draw_floating_sidebar(&self, p: &Painter) {
        let sb = floating_sidebar_rect();
        let rad = L::SIDEBAR_RADIUS;
        let lang = self.lang();
        let t = i18n::strings(lang);

        // Subtle outer drop shadow behind the floating glass sidebar.
        if !self.hc_palette.active {
            p.fill_rr(
                Rect::new(sb.x - 1.0, sb.y + 3.0, sb.w + 2.0, sb.h + 2.0),
                rad + 1.0,
                Rgba::hex(0x000000, 0.24),
            );
        }

        // Translucent Liquid Glass base fill over live DWM Acrylic.
        let fill = if self.backdrop_active && !self.hc_palette.active {
            p.pal.sidebar_glass_bg
        } else {
            p.pal.sidebar_bg
        };
        p.fill_rr(sb, rad, fill);

        // Top inner glass gloss gradient clipped to the floating sidebar shape.
        if !self.hc_palette.active {
            let rr = D2D1_ROUNDED_RECT {
                rect: sb.to_d2d(),
                radiusX: rad,
                radiusY: rad,
            };
            unsafe {
                if let Ok(clip_geom) = p.factory.CreateRoundedRectangleGeometry(&rr) {
                    let geom: ID2D1Geometry = clip_geom.into();
                    let params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: sb.to_d2d(),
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

                    let gloss_stops = [
                        D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0xFFFFFF, 0.12).to_d2d() },
                        D2D1_GRADIENT_STOP { position: 0.45, color: Rgba::hex(0xFFFFFF, 0.025).to_d2d() },
                        D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0xFFFFFF, 0.0).to_d2d() },
                    ];
                    if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                        p.ctx,
                        &gloss_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x: sb.x, y: sb.y },
                            endPoint: D2D_POINT_2F { x: sb.x, y: sb.y + 180.0 },
                        };
                        if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                            p.ctx.FillRectangle(&Rect::new(sb.x, sb.y, sb.w, 180.0).to_d2d(), &grad);
                        }
                    }
                    p.ctx.PopLayer();
                }
            }
        }

        // Crisp 135-deg diagonal specular rim around the floating sidebar.
        self.stroke_diagonal_rim(p, sb, rad, 1.0);

        // macOS / iPadOS Traffic-Light Window Controls (top-left inside floating sidebar).
        let (cr, mr) = (close_rect(), min_rect());
        let (cx, cy) = (cr.x + cr.w * 0.5, cr.y + cr.h * 0.5);
        let (mx, my) = (mr.x + mr.w * 0.5, mr.y + mr.h * 0.5);
        p.fill_circle(cx, cy, 6.0, D4::TRAFFIC_CLOSE);
        p.fill_circle(mx, my, 6.0, D4::TRAFFIC_MIN);
        let traffic_rim = if self.hc_palette.active {
            self.hc_palette.window_text
        } else {
            Rgba::hex(0x000000, 0.22)
        };
        p.stroke_rr(cr, 6.0, traffic_rim, 0.75);
        p.stroke_rr(mr, 6.0, traffic_rim, 0.75);
        if self.hover_close || self.hover_min {
            let close_glyph = Rgba::hex(0x4D0000, 0.82);
            p.line(cx - 2.6, cy - 2.6, cx + 2.6, cy + 2.6, close_glyph, 1.35);
            p.line(cx - 2.6, cy + 2.6, cx + 2.6, cy - 2.6, close_glyph, 1.35);
            let min_glyph = Rgba::hex(0x664200, 0.82);
            p.line(mx - 3.0, my, mx + 3.0, my, min_glyph, 1.35);
        }

        // iOS Search Bar capsule directly below the traffic lights.
        let sr = search_rect();
        let sr_rad = sr.h * 0.5;
        let sr_bg = if self.search_focus || self.hover_search {
            p.pal.ctl_hover
        } else {
            p.pal.ctl_bg
        };
        let sr_border = if self.search_focus {
            if self.hc_palette.active {
                self.hc_palette.highlight
            } else {
                L::ACCENT.with_alpha(0.65)
            }
        } else {
            p.pal.ctl_border
        };
        let sr_border_w = if self.search_focus && self.hc_palette.active {
            2.0
        } else {
            1.0
        };
        p.fill_rr(sr, sr_rad, sr_bg);
        p.stroke_rr(sr, sr_rad, sr_border, sr_border_w);
        let (search_effect, search_t) = match self.search_anim_t {
            Some(t) => (SymbolEffect::Bounce, t),
            None => (SymbolEffect::None, 0.0),
        };
        p.icon_animated(
            Icon::Search,
            (sr.x + 15.0, sr.y + sr.h * 0.5),
            12.5,
            if self.search_focus { p.pal.text_primary } else { p.pal.text_dim },
            1.0,
            search_effect,
            search_t,
            self.reduced_motion,
        );
        let text_right_pad = if self.search_query.is_empty() { 10.0 } else { 26.0 };
        let sr_text_r = Rect::new(sr.x + 28.0, sr.y, sr.w - 28.0 - text_right_pad, sr.h);
        if self.search_query.is_empty() && !self.search_focus {
            p.text(t.search_placeholder, sr_text_r, &p.f.small, p.pal.text_faint);
        } else if self.search_focus {
            let shown = format!("{}|", self.search_query);
            p.text(&shown, sr_text_r, &p.f.small, p.pal.text_primary);
        } else {
            p.text(&self.search_query, sr_text_r, &p.f.small, p.pal.text_primary);
        }
        if !self.search_query.is_empty() {
            let clr = search_clear_rect();
            let (ccx, ccy) = (clr.x + clr.w * 0.5, clr.y + clr.h * 0.5);
            let bg_col = if self.hover_search_clear { p.pal.ctl_hover } else { p.pal.ctl_bg };
            p.fill_circle(ccx, ccy, 7.5, bg_col);
            p.line(ccx - 2.6, ccy - 2.6, ccx + 2.6, ccy + 2.6, p.pal.text_primary, 1.3);
            p.line(ccx - 2.6, ccy + 2.6, ccx + 2.6, ccy - 2.6, p.pal.text_primary, 1.3);
        }

        // Apple-ID-style Neux Identity Header Card directly below the search bar.
        let id_r = identity_card_rect();
        let id_active = !self.is_searching() && self.section == Section::About;
        let id_bg = if id_active {
            p.pal.sidebar_sel_fill
        } else if self.hover_identity {
            p.pal.ctl_hover
        } else {
            p.pal.ctl_bg
        };
        let id_border = if id_active {
            p.pal.sidebar_sel_rim
        } else {
            p.pal.ctl_border
        };
        p.fill_rr(id_r, 12.0, id_bg);
        p.stroke_rr(id_r, 12.0, id_border, 1.0);

        // Real Neux logo (WIC-decoded `neux-icon.png`) on the left of the identity card.
        let badge_r = Rect::new(id_r.x + 8.0, id_r.y + 8.0, 32.0, 32.0);
        if let Some(bmp) = self.gfx.logo.as_ref() {
            unsafe {
                p.ctx.DrawBitmap(
                    bmp,
                    Some(&badge_r.to_d2d()),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
        } else {
            let badge_bounds = (badge_r.x, badge_r.y, badge_r.right(), badge_r.bottom());
            p.squircle(badge_bounds, [9.0; 4], 0.0, Rgba::hex(0x1D2848, 1.0));
            p.stroke_squircle(badge_bounds, [9.0; 4], 0.0, Rgba::hex(0xFFFFFF, 0.22), 0.75);
        }
        if self.hc_palette.active {
            p.stroke_rr(badge_r, 9.0, self.hc_palette.window_text, 1.0);
        }

        // Identity text: custom profile name (or "Neux") + muted version caption.
        let display_name = self
            .cur("/general/profileName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Neux");
        let id_text_col = if self.hc_palette.active && id_active {
            self.hc_palette.highlight_text
        } else {
            p.pal.text_primary
        };
        let id_sub_col = if self.hc_palette.active && id_active {
            self.hc_palette.highlight_text
        } else {
            p.pal.text_dim
        };
        p.text(
            display_name,
            Rect::new(id_r.x + 48.0, id_r.y + 7.0, id_r.w - 54.0, 18.0),
            &p.f.label_bold,
            id_text_col,
        );
        let subtitle = i18n::format(t.version_byline, &[&env!("CARGO_PKG_VERSION")]);
        p.text(
            &subtitle,
            Rect::new(id_r.x + 48.0, id_r.y + 24.0, id_r.w - 54.0, 16.0),
            &p.f.small,
            id_sub_col,
        );

        // Scrollable Sidebar Categories list below the identity card.
        let list_vp = sidebar_list_rect();
        unsafe {
            p.ctx.PushAxisAlignedClip(&list_vp.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        // Spring-sliding translucent glass selection capsule with ultra-subtle hairline.
        if !self.is_searching() {
            let top = sidebar_item_rect(0, self.side_scroll);
            let sel_rect = Rect::new(top.x, top.y + self.side_pos * SIDEBAR_ITEM_H, top.w, top.h);
            p.fill_rr(sel_rect, 10.0, p.pal.sidebar_sel_fill);
            p.stroke_rr(sel_rect, 10.0, p.pal.sidebar_sel_rim, 1.0);
        }

        for (i, sec) in SECTIONS.iter().enumerate() {
            let r = sidebar_item_rect(i, self.side_scroll);
            if r.bottom() < list_vp.y || r.y > list_vp.bottom() {
                continue;
            }
            let selected = !self.is_searching() && *sec == self.section;
            if !selected && self.hover_side == Some(i) {
                p.fill_rr(r, 10.0, p.pal.sidebar_hover);
            }
            let badge = Rect::new(
                r.x + 8.0,
                r.y + (r.h - BADGE_SIZE) * 0.5,
                BADGE_SIZE,
                BADGE_SIZE,
            );
            let ic = sec.icon();
            let (effect, anim_t) = match self.side_anim_t[i] {
                Some(progress) => (sidebar_icon_effect(ic, progress), progress),
                None => (SymbolEffect::None, 0.0),
            };
            p.ios_badge_animated(badge, sec.badge_color(), ic, effect, anim_t, self.reduced_motion);
            if self.hc_palette.active {
                p.stroke_rr(badge, 6.5, self.hc_palette.window_text, 1.0);
            }
            let col = if selected {
                if self.hc_palette.active {
                    self.hc_palette.highlight_text
                } else {
                    p.pal.text_primary
                }
            } else {
                p.pal.text_secondary
            };
            p.text(
                sec.title_in(lang),
                Rect::new(r.x + 38.0, r.y, r.w - 42.0, r.h),
                if selected { &p.f.label_bold } else { &p.f.label },
                col,
            );
        }

        // Subtle 18 px bottom fade mask inside the floating sidebar when categories overflow.
        let sb_content_h = sidebar_content_h();
        if sb_content_h > list_vp.h && self.side_scroll + list_vp.h < sb_content_h - 1.0 {
            let fade_h = 18.0;
            let fade_col = if self.backdrop_active && !self.hc_palette.active {
                p.pal.sidebar_fade_glass
            } else {
                p.pal.sidebar_bg
            };
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: fade_col.with_alpha(0.0).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: fade_col.to_d2d() },
            ];
            unsafe {
                if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                    p.ctx,
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let y0 = list_vp.bottom() - fade_h;
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: list_vp.x, y: y0 },
                        endPoint: D2D_POINT_2F { x: list_vp.x, y: list_vp.bottom() },
                    };
                    if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                        p.ctx.FillRectangle(
                            &Rect::new(list_vp.x + 2.0, y0, list_vp.w - 4.0, fade_h).to_d2d(),
                            &grad,
                        );
                    }
                }
            }
        }

        unsafe {
            p.ctx.PopAxisAlignedClip();
        }
    }

    /// Sticky right-pane header (HEADER_H = 60) with Large Bold 26 px Page Title.
    fn draw_sticky_header(&self, p: &Painter) {
        let hx = L::SIDEBAR_W;
        let hw = L::WIN_W - L::SIDEBAR_W;
        let fade_top = sections::scroll_view_top(self.is_searching());

        if self.scroll > 1.0 {
            let fade_h = 14.0;
            let base = if self.backdrop_active {
                p.pal.canvas_glass_bg
            } else {
                p.pal.canvas_bg
            };
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: base.to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: base.with_alpha(0.0).to_d2d() },
            ];
            unsafe {
                if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                    p.ctx,
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: hx, y: fade_top },
                        endPoint: D2D_POINT_2F { x: hx, y: fade_top + fade_h },
                    };
                    if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                        p.ctx.FillRectangle(&Rect::new(hx, fade_top, hw, fade_h).to_d2d(), &grad);
                    }
                }
            }
        }

        // Large Bold iOS Page Title (26 px Bold).
        let lang = self.lang();
        let title = if self.is_searching() {
            i18n::strings(lang).search_title
        } else {
            self.section.title_in(lang)
        };
        let l = sections::inner_left();
        let r = sections::inner_right();
        p.text(title, Rect::new(l, 14.0, r - l, 36.0), &p.f.title, p.pal.text_primary);

        if !self.status.is_empty() {
            p.text(
                &self.status,
                Rect::new(l + 180.0, 18.0, r - l - 180.0, 28.0),
                &p.f.small_right,
                p.pal.text_dim,
            );
        }
    }

    fn render(&mut self) {
        self.step_anim();
        let base_pal = if self.is_light_mode {
            SettingsPalette::light()
        } else {
            SettingsPalette::dark()
        };
        let pal = apply_high_contrast_palette(base_pal, &self.hc_palette);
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
        let backdrop = self.backdrop_active && !self.hc_palette.active;
        let clear_col = if backdrop {
            Rgba::new(0.0, 0.0, 0.0, 0.0)
        } else {
            pal.canvas_bg
        };
        unsafe {
            p.ctx.BeginDraw();
            p.ctx.Clear(Some(&clear_col.to_d2d()));
        }

        // Full-window translucent canvas over live DWM Acrylic.
        let canvas_bg = if backdrop {
            pal.canvas_glass_bg
        } else {
            pal.canvas_bg
        };
        p.fill_rr(Rect::new(0.0, 0.0, L::WIN_W, L::WIN_H), 0.0, canvas_bg);
        if backdrop {
            let top_rim = if pal.is_light { Rgba::hex(0x000000, 0.08) } else { Rgba::hex(0xFFFFFF, 0.16) };
            p.line(0.0, 0.5, L::WIN_W, 0.5, top_rim, 1.0);
        }

        // Left: Floating Inset Liquid Glass Sidebar.
        self.draw_floating_sidebar(&p);

        // Right: Scrolling Inset Grouped List content clipped cleanly below the sticky hero card.
        let searching = self.is_searching();
        let scroll_top = sections::scroll_view_top(searching);
        let view = Rect::new(L::SIDEBAR_W, scroll_top, L::WIN_W - L::SIDEBAR_W, L::WIN_H - scroll_top);
        unsafe {
            p.ctx.PushAxisAlignedClip(&view.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            p.ctx.SetTransform(&Matrix3x2::translation(
                0.0,
                sections::content_top_offset(searching) - self.scroll,
            ));
        }
        self.draw_content(&p);
        unsafe {
            p.ctx.SetTransform(&Matrix3x2::identity());
            p.ctx.PopAxisAlignedClip();
        }

        // Sticky Live Hero Preview Card pinned above the scrolled list on all 7 tabs.
        if !searching {
            let hero_ctx = hero_preview::HeroCtx {
                json: &self.json,
                mode_idx: self.active_hero_mode_idx(),
                mode_pos: self.hero_mode_pos,
                hover_seg: self.hover_hero,
                notch_t: self.preview_t,
                notch_w: self.preview_w,
                notch_h: self.preview_h,
                monitors_count: self.monitors.len(),
                win_light: self.win_light_theme,
                logo: self.gfx.logo.as_ref(),
                update_status_label: &self.status,
                anim_secs: if self.reduced_motion {
                    0.0
                } else {
                    self.opened_at.elapsed().as_secs_f32()
                },
            };
            hero_preview::draw_hero_card(&p, sections::hero_rect(), self.section, &hero_ctx);
        }

        // Sticky translucent right-pane header drawn over scrolled cards.
        self.draw_sticky_header(&p);

        let mascot_hero_anim = !searching
            && !self.reduced_motion
            && self.section == Section::Notch
            && (self.preview_mode == PreviewMode::Mascot
                || (self.preview_mode == PreviewMode::Idle
                    && sections::json_at(&self.json, "/general/mascotIdle")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true)));

        unsafe {
            let _ = p.ctx.EndDraw(None, None);
            #[cfg(test)]
            crate::render::snapshot::grab(&p.ctx);
            let _ = self.gfx.swap.Present(0, DXGI_PRESENT(0));
            let _ = self.gfx.dcomp.Commit();
            // Keep frames coming only while a spring, smooth scroll, icon effect, or live mascot hero preview is active (idle = 0 % CPU).
            if self.motion.is_animating()
                || self.has_active_icon_anims()
                || self.scroll_animating
                || mascot_hero_anim
            {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, ANIM_FRAME_MS, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
        }
    }

    fn draw_content(&self, p: &Painter) {
        let l = sections::inner_left();
        let r = sections::inner_right();
        let cl = sections::card_inner_left();
        let cr = sections::card_inner_right();
        let lang = self.lang();
        let t = i18n::strings(lang);

        if self.is_searching() && self.rows.is_empty() {
            let msg = i18n::format(t.no_results, &[&self.search_query.trim()]);
            p.text(&msg, Rect::new(l, L::HEADER_H + 24.0, r - l, 28.0), &p.f.label_center, p.pal.text_dim);
            return;
        }

        // Pass 1: iOS Inset Grouped List cards, uppercase group headers, and inset dividers.
        let cards = sections::layout_cards(&self.rows, &self.lay);
        for card in &cards {
            if let Some(hdr) = card.header {
                let upper = hdr.to_ascii_uppercase();
                p.text(
                    &upper,
                    Rect::new(card.rect.x + sections::CARD_PAD_X, card.header_y, card.rect.w - sections::CARD_PAD_X, 16.0),
                    &p.f.group_header,
                    p.pal.text_dim,
                );
            }
            let card_fill = if self.backdrop_active && !self.hc_palette.active {
                p.pal.card_glass_bg
            } else {
                p.pal.card_bg
            };
            p.fill_rr(card.rect, sections::CARD_RADIUS, card_fill);
            self.stroke_card_specular(p, card.rect, sections::CARD_RADIUS);
            // Inset horizontal dividers between rows inside the card (never below the last row).
            for row_idx in card.start_row..card.end_row.saturating_sub(1) {
                let div_y = self.lay[row_idx].y + self.lay[row_idx].h;
                let indent = if self.rows[row_idx].badge.is_some() {
                    sections::CARD_PAD_X + 36.0
                } else {
                    sections::CARD_PAD_X
                };
                p.line(card.rect.x + indent, div_y, card.rect.right(), div_y, p.pal.card_divider, 1.0);
            }
        }

        // Pass 2: row labels and interactive controls.
        for (i, row) in self.rows.iter().enumerate() {
            let lay = self.lay[i];
            let n = self.opts_len(i);
            let rect = match row.ctl {
                Ctl::Drop(..) | Ctl::Monitor => sections::dropdown_rect(lay, self.dropdown_pill_w(i)),
                Ctl::Seg(..) => sections::control_rect_with_seg_w(&row.ctl, n, lay, Some(self.seg_control_w(i))),
                _ => sections::control_rect(&row.ctl, n, lay),
            };
            let hover = self.hover;
            let label_w = (rect.x - cl - 12.0).max(40.0);
            let label_rect = Rect::new(cl, lay.y, label_w, lay.h);
            match row.ctl {
                Ctl::Info => {
                    let max_w = r - l - sections::CARD_PAD_X;
                    let lines = wrap_text(|s| self.gfx.measure_text(s, &p.f.small), row.label, max_w);
                    let total_h = lines.len() as f32 * sections::INFO_LINE_H;
                    let start_y = lay.y + ((lay.h - total_h) * 0.5).max(0.0);
                    for (line_idx, line) in lines.iter().enumerate() {
                        p.text(
                            line,
                            Rect::new(
                                l + sections::CARD_PAD_X,
                                start_y + line_idx as f32 * sections::INFO_LINE_H,
                                max_w,
                                sections::INFO_LINE_H,
                            ),
                            &p.f.small,
                            p.pal.text_dim,
                        );
                    }
                    continue;
                }
                Ctl::Version => {
                    let v = i18n::format(t.version_byline, &[&env!("CARGO_PKG_VERSION")]);
                    p.text(&v, Rect::new(cl, lay.y, cr - cl, lay.h), &p.f.label, p.pal.text_primary);
                    continue;
                }
                Ctl::ThemeGrid(path) => {
                    let active_id = self.cur(path).and_then(|v| v.as_str()).unwrap_or("tahoe_clear");
                    let rects = controls::theme_swatch_rects(rect, sections::DOCK_THEMES.len());
                    for (idx, (swatch, sr)) in sections::DOCK_THEMES.iter().zip(rects.into_iter()).enumerate() {
                        let selected = swatch.id == active_id;
                        let hov = matches!(hover, Some(Hit::ThemeSwatch(h, s)) if h == i && s == idx);
                        p.theme_swatch(
                            sr,
                            swatch.label_in(lang),
                            swatch.bg_hex,
                            swatch.accent_hex,
                            swatch.light_surface,
                            selected,
                            hov,
                        );
                        if self.hc_palette.active && selected {
                            p.stroke_rr(sr, 11.0, self.hc_palette.window_text, 4.0);
                            p.stroke_rr(sr, 11.0, self.hc_palette.highlight, 2.0);
                        }
                    }
                    continue;
                }
                Ctl::Pages => {
                    let order = self.pages_order();
                    let hidden = self.string_list("/pages/hidden");
                    for (k, id) in order.iter().enumerate() {
                        let pr = sections::page_row_rect(rect, k);
                        let dragging = matches!(self.drag, Drag::Page { cur } if cur == k);
                        let hov = matches!(hover, Some(Hit::PageRow(h)) if h == k);
                        p.page_row(
                            pr,
                            sections::page_label_in(id, lang),
                            !hidden.contains(id),
                            self.page_anim.get(k).copied().unwrap_or(1.0),
                            hov,
                            dragging,
                            sections::page_toggle_rect(pr),
                        );
                        if self.hc_palette.active {
                            p.stroke_rr(
                                sections::page_toggle_rect(pr),
                                L::TOGGLE_H * 0.5,
                                self.hc_palette.window_text,
                                1.5,
                            );
                        }
                        if k + 1 < order.len() {
                            p.line(pr.x + 38.0, pr.bottom(), pr.right(), pr.bottom(), p.pal.card_divider, 1.0);
                        }
                    }
                    continue;
                }
                Ctl::ApiKey(kind) => {
                    let (placeholder, saved) = match kind {
                        KeyTarget::Gemini => (t.paste_gemini_key, self.key_saved),
                        KeyTarget::OpenAi => (t.paste_openai_key, self.openai_key_saved),
                    };
                    p.text(row.label, Rect::new(cl, lay.y + 4.0, 220.0, 32.0), &p.f.label, p.pal.text_primary);
                    let saved_col = if self.hc_palette.active { p.pal.text_primary } else { L::OK };
                    let (txt, col) = if saved { (t.saved, saved_col) } else { (t.not_set, p.pal.text_dim) };
                    p.text(txt, Rect::new(cr - 120.0, lay.y + 4.0, 120.0, 32.0), &p.f.label_right, col);
                    let (field, save, remove) = sections::key_rects(lay);
                    let focused = self.key_focus && self.key_target == kind;
                    let shown = if focused { mask(&self.key_buf) } else { String::new() };
                    p.text_field(field, &shown, placeholder, focused);
                    if self.hc_palette.active && focused {
                        p.stroke_rr(field, field.h * 0.5, self.hc_palette.window_text, 4.0);
                        p.stroke_rr(field, field.h * 0.5, self.hc_palette.highlight, 2.0);
                    }
                    let hs = matches!(hover, Some(Hit::KeySave(_)));
                    let hr = matches!(hover, Some(Hit::KeyRemove(_)));
                    p.button(save, t.save, hs, !self.hc_palette.active, false);
                    p.button(remove, t.remove, hr, false, !self.hc_palette.active);
                    continue;
                }
                _ => {}
            }
            if let Some((badge_ic, badge_col)) = row.badge {
                let bsz = 26.0;
                let br = Rect::new(cl, lay.y + (lay.h - bsz) * 0.5, bsz, bsz);
                let hov_btn = matches!(hover, Some(Hit::Button(h)) if h == i);
                let (eff, et) = if hov_btn {
                    (sidebar_icon_effect(badge_ic, 0.5), 0.14)
                } else {
                    (SymbolEffect::None, 0.0)
                };
                p.ios_badge_animated(br, badge_col, badge_ic, eff, et, self.reduced_motion);
                let text_x = cl + bsz + 10.0;
                let badged_label_w = (rect.x - text_x - 12.0).max(80.0);
                p.text(row.label, Rect::new(text_x, lay.y, badged_label_w, lay.h), &p.f.label, p.pal.text_primary);
            } else {
                p.text(row.label, label_rect, &p.f.label, p.pal.text_primary);
            }
            match row.ctl {
                Ctl::Toggle(path) => {
                    let t = self.anim.get(i).copied().unwrap_or_else(|| flag_at(&self.json, path) as u8 as f32);
                    p.toggle(rect, t, matches!(hover, Some(Hit::Toggle(h)) if h == i));
                    if self.hc_palette.active {
                        p.stroke_rr(rect, L::TOGGLE_H * 0.5, self.hc_palette.window_text, 1.5);
                    }
                }
                Ctl::Slider { path, min, max, step, suffix } => {
                    let v = self.cur(path).and_then(|v| v.as_f64()).unwrap_or(min as f64) as f32;
                    let t = (slider_value_to_x(v, min, max, 0.0, 1.0)).clamp(0.0, 1.0);
                    let label = sections::format_slider(v as f64, step, suffix);
                    let hov = matches!(hover, Some(Hit::Slider(h)) if h == i) || self.drag == Drag::Slider(i);
                    p.slider(rect, t, &label, hov);
                    if self.hc_palette.active {
                        let kx = rect.x + t * rect.w;
                        let end = (kx - L::SLIDER_KNOB_R).max(rect.x);
                        let cy = rect.y + rect.h * 0.5;
                        p.line(rect.x, cy, end, cy, self.hc_palette.highlight, L::SLIDER_TRACK_H);
                    }
                }
                Ctl::Seg(..) => {
                    let labels = self.option_labels(i);
                    let hs = match hover {
                        Some(Hit::Seg(h, o)) if h == i => Some(o),
                        _ => None,
                    };
                    let pos = self.anim.get(i).copied().unwrap_or(0.0);
                    let sel = self.selected_option(i);
                    p.segmented(rect, &labels, sel, pos, hs);
                    if self.hc_palette.active {
                        if let Some(sel) = sel {
                            let segs = controls::seg_rects(rect, labels.len());
                            if let Some(sr) = segs.get(sel) {
                                let inset = Rect::new(sr.x + 2.0, sr.y + 2.0, sr.w - 4.0, sr.h - 4.0);
                                p.text(
                                    &labels[sel],
                                    inset,
                                    &p.f.label_center,
                                    self.hc_palette.highlight_text,
                                );
                            }
                        }
                    }
                }
                Ctl::Drop(..) | Ctl::Monitor => {
                    let text = self.dropdown_label(i);
                    let dim = matches!(row.ctl, Ctl::Monitor)
                        && self.cur("/display/monitorMode").and_then(|v| v.as_str()) != Some("specific");
                    let hov = matches!(hover, Some(Hit::Drop(h)) if h == i);
                    let open = self.open_dd == Some(i);
                    p.dropdown(rect, &text, open, hov, dim);
                    if self.hc_palette.active && open {
                        p.text(
                            &text,
                            Rect::new(rect.x + 10.0, rect.y, (rect.w - 32.0).max(0.0), rect.h),
                            &p.f.label_right,
                            self.hc_palette.window_text,
                        );
                        p.icon(
                            Icon::ChevronDown,
                            (rect.right() - 13.0, rect.y + rect.h * 0.5),
                            10.5,
                            self.hc_palette.window_text,
                            1.0,
                        );
                        p.stroke_rr(rect, rect.h * 0.5, self.hc_palette.window_text, 4.0);
                        p.stroke_rr(rect, rect.h * 0.5, self.hc_palette.highlight, 2.0);
                    }
                }
                Ctl::Text(path, ph) => {
                    let focused = self.focus == Some(i);
                    let txt = if focused {
                        self.text_buf.clone()
                    } else {
                        self.cur(path).and_then(|v| v.as_str()).unwrap_or("").to_string()
                    };
                    p.text_field(rect, &txt, ph, focused);
                    if self.hc_palette.active && focused {
                        p.stroke_rr(rect, rect.h * 0.5, self.hc_palette.window_text, 4.0);
                        p.stroke_rr(rect, rect.h * 0.5, self.hc_palette.highlight, 2.0);
                    }
                }
                Ctl::FilePath(path, ph) => {
                    let (field, btn) = sections::file_path_rects(lay);
                    let focused = self.focus == Some(i);
                    let txt = if focused {
                        self.text_buf.clone()
                    } else {
                        let raw = self.cur(path).and_then(|v| v.as_str()).unwrap_or("");
                        if raw.len() > 26 {
                            std::path::Path::new(raw)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|n| format!("...\\{n}"))
                                .unwrap_or_else(|| raw.to_string())
                        } else {
                            raw.to_string()
                        }
                    };
                    p.text_field(field, &txt, ph, focused);
                    if self.hc_palette.active && focused {
                        p.stroke_rr(field, field.h * 0.5, self.hc_palette.window_text, 4.0);
                        p.stroke_rr(field, field.h * 0.5, self.hc_palette.highlight, 2.0);
                    }
                    let hov_btn = matches!(hover, Some(Hit::Browse(h)) if h == i);
                    p.button(btn, t.browse, hov_btn, false, false);
                }
                Ctl::Button(label, action) => {
                    let hov = matches!(hover, Some(Hit::Button(h)) if h == i);
                    match action {
                        Action::CheckUpdates => {
                            let checking = matches!(self.current_update_state(), UpdateUiState::Checking);
                            let txt = if checking { t.checking } else { label };
                            p.button(rect, txt, hov, false, false);
                        }
                        Action::InstallUpdate => {
                            let (txt, primary) = match self.current_update_state() {
                                UpdateUiState::Available(info) => (i18n::format(t.install_version, &[&info.version]), true),
                                UpdateUiState::Downloading(_) => (t.downloading.to_string(), true),
                                UpdateUiState::Installing(_) => (t.installing.to_string(), true),
                                _ => (label.to_string(), false),
                            };
                            p.button(rect, &txt, hov, primary && !self.hc_palette.active, false);
                        }
                        Action::Preview(_)
                        | Action::ResetWidgetOrder
                        | Action::ResetLyricsOffset
                        | Action::BackupData
                        | Action::RestoreBackup
                        | Action::ExportTheme
                        | Action::ImportTheme
                        | Action::ExportDiagnostics
                        | Action::ShowOnboarding => {
                            p.button(rect, label, hov, false, false);
                        }
                    }
                }
                Ctl::KeyValue(val) => {
                    p.text(val, rect, &p.f.small_right, p.pal.text_dim);
                }
                _ => {}
            }
        }

        if let Some(i) = self.kbd_focus {
            if let Some((ring, radius)) = self.focus_ring_geometry(i) {
                self.draw_focus_ring(p, ring, radius);
            }
        }

        // Open dropdown popup is drawn last so it overlays rows below.
        if let Some(i) = self.open_dd {
            let n = self.opts_len(i);
            let btn = sections::dropdown_rect(self.lay[i], self.dropdown_pill_w(i));
            let popup = popup_rect(btn, n, self.scroll + sections::scroll_view_height(self.is_searching()));
            let hov = match self.hover {
                Some(Hit::DropOpt(h, o)) if h == i => Some(o),
                _ => None,
            };
            let check_progress = self.popup_anim_t.unwrap_or(1.0);
            let sel = self.selected_option(i);
            p.popup(
                popup,
                &self.option_labels(i),
                sel,
                hov,
                check_progress,
                self.reduced_motion,
            );
            if self.hc_palette.active {
                if let Some(sel) = sel {
                    let r = Rect::new(
                        popup.x + 4.0,
                        popup.y + 4.0 + sel as f32 * L::DROP_OPT_H,
                        popup.w - 8.0,
                        L::DROP_OPT_H,
                    );
                    p.stroke_rr(r, 9.0, self.hc_palette.window_text, 4.0);
                    p.stroke_rr(r, 9.0, self.hc_palette.highlight, 2.0);
                }
            }
        }
    }
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: *mut core::ffi::c_void,
    h_instance: *mut core::ffi::c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const core::ffi::c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut core::ffi::c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    fn GetSaveFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

/// Native Win32 file picker for PNG / JPG / GIF assets using `GetOpenFileNameW`.
pub(crate) fn pick_image_file(owner: HWND, lang: Language) -> Option<String> {
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let s = i18n::strings(lang);
    let filter: Vec<u16> = format!(
        "{}\0*.png;*.jpg;*.jpeg;*.gif\0{}\0*.*\0\0",
        s.filter_images_gif, s.filter_all_files
    )
    .encode_utf16()
    .collect();
    let title: Vec<u16> = format!("{}\0", s.dialog_choose_image).encode_utf16().collect();
    let mut file_buf = vec![0u16; 4096];

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner.0,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path = String::from_utf16_lossy(&file_buf[..end]);
    if path.trim().is_empty() {
        None
    } else {
        Some(path)
    }
}

fn pick_file_save_as(
    owner: HWND,
    title_text: &str,
    default_name: &str,
    filter_label: &str,
    filter_pattern: &str,
    default_ext: &str,
    all_files_label: &str,
) -> Option<String> {
    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let filter: Vec<u16> = format!(
        "{filter_label} ({filter_pattern})\0{filter_pattern}\0{all_files_label}\0*.*\0\0"
    )
    .encode_utf16()
    .collect();
    let title: Vec<u16> = format!("{title_text}\0").encode_utf16().collect();
    let def_ext: Vec<u16> = format!("{default_ext}\0").encode_utf16().collect();
    let mut file_buf = vec![0u16; 4096];
    for (dst, src) in file_buf.iter_mut().zip(default_name.encode_utf16()) {
        *dst = src;
    }

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner.0,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext.as_ptr(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path = String::from_utf16_lossy(&file_buf[..end]);
    (!path.trim().is_empty()).then_some(path)
}

fn pick_json_save_file_as(
    owner: HWND,
    title_text: &str,
    default_name: &str,
    lang: Language,
) -> Option<String> {
    let s = i18n::strings(lang);
    pick_file_save_as(
        owner,
        title_text,
        default_name,
        s.filter_json_files,
        "*.json",
        "json",
        s.filter_all_files,
    )
}

/// Native Win32 save dialog for a full Neux backup archive (`GetSaveFileNameW`).
pub(crate) fn pick_backup_save_file(owner: HWND, lang: Language) -> Option<String> {
    let s = i18n::strings(lang);
    let default_name = format!(
        "neux-backup-{}.zip",
        chrono::Local::now().format("%Y-%m-%d")
    );
    pick_file_save_as(
        owner,
        s.dialog_backup_save,
        &default_name,
        s.filter_neux_backup,
        "*.zip",
        "zip",
        s.filter_all_files,
    )
}

/// Native Win32 save dialog for exporting a portable Dock theme JSON (`GetSaveFileNameW`).
pub(crate) fn pick_theme_save_file(owner: HWND, lang: Language) -> Option<String> {
    let s = i18n::strings(lang);
    pick_json_save_file_as(owner, s.dialog_theme_export, "neux-theme.json", lang)
}

/// Native Win32 save dialog for exporting diagnostics text (`GetSaveFileNameW`).
pub(crate) fn pick_diagnostics_save_file(owner: HWND, lang: Language) -> Option<String> {
    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let s = i18n::strings(lang);
    let filter: Vec<u16> = format!(
        "{}\0*.txt\0{}\0*.*\0\0",
        s.filter_text_files, s.filter_all_files
    )
    .encode_utf16()
    .collect();
    let title: Vec<u16> = format!("{}\0", s.dialog_diagnostics_export).encode_utf16().collect();
    let def_ext: Vec<u16> = "txt\0".encode_utf16().collect();
    let default_name = format!(
        "neux-diagnostics-{}.txt",
        chrono::Local::now().format("%Y-%m-%d")
    );
    let mut file_buf = vec![0u16; 4096];
    for (dst, src) in file_buf.iter_mut().zip(default_name.encode_utf16()) {
        *dst = src;
    }

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner.0,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext.as_ptr(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path = String::from_utf16_lossy(&file_buf[..end]);
    (!path.trim().is_empty()).then_some(path)
}

fn pick_file_open_as(
    owner: HWND,
    title_text: &str,
    filter_label: &str,
    filter_pattern: &str,
    all_files_label: &str,
) -> Option<String> {
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let filter: Vec<u16> = format!(
        "{filter_label} ({filter_pattern})\0{filter_pattern}\0{all_files_label}\0*.*\0\0"
    )
    .encode_utf16()
    .collect();
    let title: Vec<u16> = format!("{title_text}\0").encode_utf16().collect();
    let mut file_buf = vec![0u16; 4096];

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner.0,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path = String::from_utf16_lossy(&file_buf[..end]);
    (!path.trim().is_empty()).then_some(path)
}

fn pick_json_open_file_as(owner: HWND, title_text: &str, lang: Language) -> Option<String> {
    let s = i18n::strings(lang);
    pick_file_open_as(owner, title_text, s.filter_json_files, "*.json", s.filter_all_files)
}

/// Native Win32 open dialog for a full Neux backup archive (`GetOpenFileNameW`).
pub(crate) fn pick_backup_open_file(owner: HWND, lang: Language) -> Option<String> {
    let s = i18n::strings(lang);
    pick_file_open_as(
        owner,
        s.dialog_backup_restore,
        s.filter_neux_backup,
        "*.zip",
        s.filter_all_files,
    )
}

/// Native Win32 open dialog for importing a portable Dock theme JSON (`GetOpenFileNameW`).
pub(crate) fn pick_theme_open_file(owner: HWND, lang: Language) -> Option<String> {
    let s = i18n::strings(lang);
    pick_json_open_file_as(owner, s.dialog_theme_import, lang)
}

/// Serialize the active Dock glass optics to `dest` as a portable `neux-theme` JSON file.
fn export_theme_to_path(store: &SettingsStore, dest: &std::path::Path) -> Result<(), String> {
    let state = store.get();
    let glass = &state.dock.glass;
    let theme = neux_dock::themes::ThemeFile::from_glass(
        glass,
        Some(neux_dock::themes::palette_for(glass.theme).name),
    );
    crate::services::store::write_json_atomic(dest, &theme)
}

/// Read, validate, and apply a portable `neux-theme` JSON file to `dock.glass` only.
fn import_theme_from_path(
    store: &SettingsStore,
    src: &std::path::Path,
) -> Result<neux_dock::themes::ThemeFile, String> {
    let raw = std::fs::read_to_string(src)
        .map_err(|e| format!("read theme file failed: {e}"))?;
    let theme = neux_dock::themes::parse_theme_file(&raw)?;
    store.apply_theme(&theme)?;
    Ok(theme)
}

fn clipboard_text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let result = (|| {
            IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).ok()?;
            let handle: HANDLE = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 4096 && *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

// ---------------------------------------------------------------------------------------------
// Window lifecycle
// ---------------------------------------------------------------------------------------------

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn set_window_title(hwnd: HWND, title: &str) {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

/// Greedy word-wrap using a real text-width measurement callback.
fn wrap_text(measure: impl Fn(&str) -> f32, text: &str, max_w: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let candidate = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && measure(&candidate) > max_w {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = candidate;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Request that the next Settings open (or the already-open window) switches to `section`.
pub fn set_pending_section(section: &str) {
    if let Some(sec) = Section::from_title(section) {
        if let Ok(mut guard) = PENDING_SECTION.lock() {
            *guard = Some(sec);
        }
    }
}

/// Open the Settings window, or focus it if it is already open (single instance).
/// Must be called outside any `APP` borrow (see `Deferred` in main.rs).
pub fn open(store: Arc<SettingsStore>, bus: EventBus) -> Result<(), String> {
    let pending_section = PENDING_SECTION.lock().ok().and_then(|mut g| g.take());
    let existing = HWND_RAW.with(|c| c.get());
    if existing != 0 {
        let hwnd = HWND(existing as *mut core::ffi::c_void);
        if unsafe { IsWindow(hwnd) }.as_bool() {
            if let Some(sec) = pending_section {
                let idx = SECTIONS.iter().position(|s| *s == sec).unwrap_or(0);
                unsafe {
                    let _ = SendMessageW(hwnd, WM_APP_SET_SECTION, WPARAM(idx), LPARAM(0));
                }
            }
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return Ok(());
        }
        HWND_RAW.with(|c| c.set(0));
    }

    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("NeuxSettingsWindow");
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
        RegisterClassW(&wc); // returns 0 if already registered; harmless.

        // Target the monitor under the cursor.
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
        let (w_px, h_px) = ((L::WIN_W * scale).round() as i32, (L::WIN_H * scale).round() as i32);
        let work = mi.rcWork;
        let x = work.left + ((work.right - work.left) - w_px).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px).max(0) / 2;

        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            class_name,
            w!("Neux Settings"),
            WS_POPUP | WS_MINIMIZEBOX,
            x,
            y,
            w_px,
            h_px,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("Settings CreateWindowExW failed: {e}"))?;

        let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon_small.0 as isize));
        let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(icon_big.0 as isize));
        set_window_title(
            hwnd,
            i18n::strings(i18n::active_language(&store)).window_settings_title,
        );

        // Windows 11 dark mode, rounded corners (DWMWCP_ROUND = 2), specular border, and
        // dark translucent Transient/Acrylic backdrop (DWMSBT_TRANSIENTWINDOW = 3);
        // ignored gracefully on Windows 10 where `backdrop_active` falls back to opaque dark.
        let dark_mode: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_mode as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let pref: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let border_col: u32 = 0x002E2E32;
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
        let backdrop_type: i32 = 3; // DWMSBT_TRANSIENTWINDOW (Acrylic)
        let backdrop_active = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop_type as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        )
        .is_ok();

        // Use the DPI Windows actually assigned the window (may differ if spanning monitors).
        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = dpi as f32 / 96.0;
        let (w_px, h_px) = ((L::WIN_W * scale).round() as i32, (L::WIN_H * scale).round() as i32);
        let x = work.left + ((work.right - work.left) - w_px).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px).max(0) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, w_px, h_px, SWP_NOZORDER | SWP_NOACTIVATE);
        let initial_font_pref =
            fonts::FontPreference::from_setting(&store.get().appearance.font_family);
        let gfx = match Gfx::new(hwnd, w_px as u32, h_px as u32, scale, initial_font_pref) {
            Ok(g) => g,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };

        let json = serde_json::to_value(store.get()).unwrap_or(Value::Null);
        let lang = i18n::language_from_json(&json);
        let section = pending_section.unwrap_or(SECTIONS[0]);
        let rows = sections::rows_in(section, lang);
        let (lay, content_h) = sections::layout_rows(&rows);
        let win_light_theme = windows_apps_use_light_theme();
        let is_light_mode = resolve_light_mode(&json, win_light_theme);
        let dark_mode: i32 = if is_light_mode { 0 } else { 1 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_mode as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let border_col: u32 = if is_light_mode { 0x00D1D1D6 } else { 0x002E2E32 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_col as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let reduced_motion = flag_at(&json, "/appearance/reducedMotion");
        let hc_palette = system_high_contrast_palette();
        let win = Win {
            hwnd,
            gfx,
            store,
            bus,
            json,
            monitors: enumerate_monitors(),
            section,
            rows,
            search_sections: Vec::new(),
            lay,
            content_h,
            scroll: 0.0,
            scroll_target: 0.0,
            side_scroll: 0.0,
            side_scroll_target: 0.0,
            scroll_animating: false,
            cursor_x: L::SIDEBAR_W,
            scale,
            hover: None,
            hover_side: None,
            hover_close: false,
            hover_min: false,
            hover_search: false,
            hover_search_clear: false,
            hover_identity: false,
            drag: Drag::None,
            page_tmp: Vec::new(),
            open_dd: None,
            focus: None,
            kbd_focus: None,
            kbd_page: 0,
            text_buf: String::new(),
            search_focus: false,
            search_query: String::new(),
            key_focus: false,
            key_buf: String::new(),
            key_target: KeyTarget::Gemini,
            key_saved: dpapi::has_key_at(&dpapi::ai_key_path()),
            openai_key_saved: dpapi::has_key_at(&dpapi::openai_key_path()),
            status: String::new(),
            last_slider_apply: Instant::now(),
            tracking: false,
            close_requested: false,
            motion: Motion::new(),
            last_frame: Instant::now(),
            anim: Vec::new(),
            page_anim: Vec::new(),
            side_pos: 0.0,
            preview_t: 0.0,
            preview_mode: PreviewMode::Idle,
            preview_w: PreviewMode::Idle.shell_size().0,
            preview_h: PreviewMode::Idle.shell_size().1,
            side_anim_at: [None; SECTIONS.len()],
            side_anim_t: [None; SECTIONS.len()],
            search_anim_at: None,
            search_anim_t: None,
            popup_anim_at: None,
            popup_anim_t: None,
            reduced_motion,
            backdrop_active,
            update_state: Arc::new(Mutex::new(
                updater::cached_available_release()
                    .map(UpdateUiState::Available)
                    .unwrap_or(UpdateUiState::Idle),
            )),
            pending_browse: None,
            pending_json_action: None,
            hero_modes: [0; SECTIONS.len()],
            hero_mode_pos: 0.0,
            hover_hero: None,
            opened_at: Instant::now(),
            is_light_mode,
            win_light_theme,
            hc_palette,
            manual_update_check: false,
            pending_update_popup: None,
            pending_onboarding: false,
        };
        WIN.with(|c| *c.borrow_mut() = Some(win));
        HWND_RAW.with(|c| c.set(hwnd.0 as isize));

        if cfg!(not(test)) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
        let _ = InvalidateRect(hwnd, None, BOOL(0));
    }
    Ok(())
}

/// Draw every section once with settled animations, calling `each(title)` after each one.
#[cfg(test)]
pub(crate) fn render_sections_for_test(mut each: impl FnMut(&str)) {
    for section in SECTIONS {
        WIN.with(|c| {
            let mut win = c.borrow_mut();
            let w = win.as_mut().expect("settings window is open");
            w.set_section(section);
            for _ in 0..3 {
                w.render();
                std::thread::sleep(Duration::from_millis(120));
            }
            w.render();
        });
        each(section.title());
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        let _ = KillTimer(hwnd, TIMER_ANIM);
        // Not borrowed here: DestroyWindow is only ever called after the handler borrow is released.
        WIN.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(w) = b.as_mut() {
                    w.commit_text();
                    w.gfx.trim_on_close();
                }
                *b = None;
            }
        });
        HWND_RAW.with(|c| c.set(0));
        return LRESULT(0);
    }

    let mut result: Option<LRESULT> = None;
    let mut capture = false;
    let mut release = false;
    let mut close = false;
    let mut browse_path: Option<&'static str> = None;
    let mut json_action: Option<Action> = None;
    let mut popup_req: Option<(ReleaseInfo, Arc<SettingsStore>, EventBus)> = None;
    let mut onboarding_req: Option<(Arc<SettingsStore>, EventBus)> = None;
    let mut active_lang = Language::En;

    WIN.with(|cell| {
        // Win32 calls made while we are borrowed (SetWindowPos, SetCapture, ...) re-enter here.
        let Ok(mut borrow) = cell.try_borrow_mut() else { return };
        let Some(w) = borrow.as_mut() else { return };
        let s = w.scale;
        active_lang = w.lang();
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
                let on_btn = close_rect().contains(lx, ly) || min_rect().contains(lx, ly);
                let in_right_header = lx >= L::SIDEBAR_W && ly >= 0.0 && ly < L::HEADER_H;
                let in_sidebar_top = lx < L::SIDEBAR_W && ly >= 0.0 && ly < 36.0;
                // HTCAPTION = 2 (drag by top bar), HTCLIENT = 1.
                result = Some(LRESULT(if (in_right_header || in_sidebar_top) && !on_btn { 2 } else { 1 }));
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
                w.on_mouse_move(x as f32 / s, y as f32 / s);
                result = Some(LRESULT(0));
            }
            WM_MOUSELEAVE => {
                w.tracking = false;
                w.hover = None;
                w.hover_side = None;
                w.hover_close = false;
                w.hover_min = false;
                w.hover_search = false;
                w.hover_search_clear = false;
                w.hover_identity = false;
                w.hover_hero = None;
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_xy(lparam);
                capture = w.on_lbutton_down(x as f32 / s, y as f32 / s);
                close = w.close_requested;
                browse_path = w.pending_browse.take();
                json_action = w.pending_json_action.take();
                if w.pending_onboarding {
                    w.pending_onboarding = false;
                    onboarding_req = Some((Arc::clone(&w.store), w.bus.clone()));
                }
                result = Some(LRESULT(0));
            }
            WM_LBUTTONUP => {
                let (x, _) = lparam_xy(lparam);
                if w.drag != Drag::None {
                    release = true;
                }
                w.on_lbutton_up(x as f32 / s);
                result = Some(LRESULT(0));
            }
            WM_MOUSEWHEEL => {
                w.on_wheel(((wparam.0 >> 16) & 0xFFFF) as u16 as i16);
                result = Some(LRESULT(0));
            }
            WM_CHAR => {
                w.on_char(wparam.0 as u32);
                result = Some(LRESULT(0));
            }
            WM_KEYDOWN => {
                w.on_key(wparam.0 as u16);
                close = w.close_requested;
                browse_path = w.pending_browse.take();
                json_action = w.pending_json_action.take();
                if w.pending_onboarding {
                    w.pending_onboarding = false;
                    onboarding_req = Some((Arc::clone(&w.store), w.bus.clone()));
                }
                result = Some(LRESULT(0));
            }
            WM_KILLFOCUS => {
                w.commit_text();
                w.invalidate();
            }
            WM_SETFOCUS => {
                w.refresh_high_contrast();
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_SETTINGCHANGE => {
                w.refresh_high_contrast();
                w.sync_window_theme();
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_TIMER if wparam.0 == TIMER_ANIM => {
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_APP_UPDATE_STATE => {
                w.sync_update_state();
                if let Some(info) = w.pending_update_popup.take() {
                    popup_req = Some((info, Arc::clone(&w.store), w.bus.clone()));
                }
                close = w.close_requested;
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_APP_SET_SECTION => {
                if let Some(&sec) = SECTIONS.get(wparam.0) {
                    w.set_section(sec);
                }
                result = Some(LRESULT(0));
            }
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xFFFF) as u32;
                let ns = dpi.max(96) as f32 / 96.0;
                let rc = unsafe { *(lparam.0 as *const RECT) };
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
                    (L::WIN_W * ns).round() as u32,
                    (L::WIN_H * ns).round() as u32,
                    ns,
                );
                w.scale = ns;
                w.invalidate();
                result = Some(LRESULT(0));
            }
            _ => {}
        }
    });

    if release {
        let _ = ReleaseCapture();
    }
    if capture {
        SetCapture(hwnd);
    }
    if let Some(path) = browse_path {
        if let Some(chosen) = pick_image_file(hwnd, active_lang) {
            WIN.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(w) = borrow.as_mut() {
                        w.apply(path, Value::String(chosen));
                        w.invalidate();
                    }
                }
            });
        }
    }
    if let Some(act) = json_action {
        match act {
            Action::BackupData => {
                if let Some(dest) = pick_backup_save_file(hwnd, active_lang) {
                    WIN.with(|cell| {
                        if let Ok(mut borrow) = cell.try_borrow_mut() {
                            if let Some(w) = borrow.as_mut() {
                                let t = i18n::strings(w.lang());
                                let base = crate::services::store::app_data_dir();
                                match backup::create_backup_zip_at(
                                    std::path::Path::new(&dest),
                                    &base,
                                    &w.store.get(),
                                ) {
                                    Ok(summary) => {
                                        crate::services::log::info(
                                            "backup",
                                            format!(
                                                "Backup saved ({} data files, {} bytes)",
                                                summary.data_files, summary.total_bytes
                                            ),
                                        );
                                        w.status = t.backup_saved.to_string();
                                    }
                                    Err(e) => {
                                        crate::services::log::error(
                                            "backup",
                                            format!("Backup failed: {e}"),
                                        );
                                        w.status = format!("{}: {e}", t.backup_failed);
                                    }
                                }
                                w.invalidate();
                            }
                        }
                    });
                }
            }
            Action::RestoreBackup => {
                if let Some(src) = pick_backup_open_file(hwnd, active_lang) {
                    WIN.with(|cell| {
                        if let Ok(mut borrow) = cell.try_borrow_mut() {
                            if let Some(w) = borrow.as_mut() {
                                let t = i18n::strings(w.lang());
                                match backup::restore_backup_zip(
                                    std::path::Path::new(&src),
                                    &w.store,
                                ) {
                                    Ok(summary) => {
                                        w.reload_json();
                                        w.bus.emit(AppEvent::SettingsChanged);
                                        crate::services::log::info(
                                            "backup",
                                            format!(
                                                "Backup restored ({} data files, {} bytes)",
                                                summary.data_files, summary.total_bytes
                                            ),
                                        );
                                        w.status = i18n::strings(w.lang())
                                            .backup_restored_restart
                                            .to_string();
                                    }
                                    Err(e) => {
                                        crate::services::log::error(
                                            "backup",
                                            format!("Restore failed: {e}"),
                                        );
                                        w.status = format!("{}: {e}", t.restore_failed);
                                    }
                                }
                                w.invalidate();
                            }
                        }
                    });
                }
            }
            Action::ExportTheme => {
                if let Some(dest) = pick_theme_save_file(hwnd, active_lang) {
                    WIN.with(|cell| {
                        if let Ok(mut borrow) = cell.try_borrow_mut() {
                            if let Some(w) = borrow.as_mut() {
                                let t = i18n::strings(w.lang());
                                match export_theme_to_path(&w.store, std::path::Path::new(&dest)) {
                                    Ok(()) => w.status = t.theme_exported.to_string(),
                                    Err(e) => w.status = format!("{}: {e}", t.export_failed),
                                }
                                w.invalidate();
                            }
                        }
                    });
                }
            }
            Action::ImportTheme => {
                if let Some(src) = pick_theme_open_file(hwnd, active_lang) {
                    WIN.with(|cell| {
                        if let Ok(mut borrow) = cell.try_borrow_mut() {
                            if let Some(w) = borrow.as_mut() {
                                let t = i18n::strings(w.lang());
                                match import_theme_from_path(&w.store, std::path::Path::new(&src)) {
                                    Ok(_) => {
                                        w.reload_json();
                                        w.bus.emit(AppEvent::SettingsChanged);
                                        w.status = i18n::strings(w.lang()).theme_imported.to_string();
                                    }
                                    Err(e) => w.status = format!("{}: {e}", t.import_failed),
                                }
                                w.invalidate();
                            }
                        }
                    });
                }
            }
            Action::ExportDiagnostics => {
                if let Some(dest) = pick_diagnostics_save_file(hwnd, active_lang) {
                    WIN.with(|cell| {
                        if let Ok(mut borrow) = cell.try_borrow_mut() {
                            if let Some(w) = borrow.as_mut() {
                                let t = i18n::strings(w.lang());
                                match crate::services::log::export_diagnostics(
                                    std::path::Path::new(&dest),
                                    &w.store.get(),
                                ) {
                                    Ok(()) => {
                                        crate::services::log::info(
                                            "diagnostics",
                                            "Diagnostics exported",
                                        );
                                        w.status = t.diagnostics_exported.to_string();
                                    }
                                    Err(e) => {
                                        crate::services::log::error(
                                            "diagnostics",
                                            format!("Diagnostics export failed: {e}"),
                                        );
                                        w.status = format!("{}: {e}", t.export_failed);
                                    }
                                }
                                w.invalidate();
                            }
                        }
                    });
                }
            }
            _ => {}
        }
    }
    if let Some((info, store, bus)) = popup_req {
        crate::update_popup::open_or_focus(info, store, bus);
    }
    if let Some((store, bus)) = onboarding_req {
        let _ = crate::onboarding::open(store, bus, None);
    }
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
    use sections::PREVIEW_MODES;

    #[test]
    fn hex_color_validation() {
        assert!(valid_hex_color("#60a5fa"));
        assert!(!valid_hex_color("60a5fa"));
        assert!(!valid_hex_color("#60a5f"));
        assert!(!valid_hex_color("#zzzzzz"));
    }

    #[test]
    fn update_hook_has_no_network_and_mentions_version() {
        assert!(check_for_updates().contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn titlebar_buttons_do_not_overlap() {
        let sb = floating_sidebar_rect();
        assert!(close_rect().x >= sb.x);
        assert!(close_rect().right() < min_rect().x);
        assert!(min_rect().right() < sb.right());
        assert!(close_rect().bottom() < search_rect().y);
        assert!(search_rect().bottom() < identity_card_rect().y);
        assert!(identity_card_rect().bottom() < sidebar_list_rect().y);
    }

    #[test]
    fn sidebar_icon_effects_match_signature_mapping() {
        for ic in [Icon::Settings, Icon::Sun, Icon::Brightness, Icon::Globe] {
            assert_eq!(sidebar_icon_effect(ic, 0.5), SymbolEffect::Rotate);
        }
        for ic in [Icon::Bell, Icon::Timer] {
            assert_eq!(sidebar_icon_effect(ic, 0.5), SymbolEffect::Wiggle);
        }
        for ic in [Icon::Volume, Icon::MusicNote, Icon::Wifi] {
            assert_eq!(sidebar_icon_effect(ic, 0.5), SymbolEffect::VariableWave);
        }
        assert_eq!(
            sidebar_icon_effect(Icon::CheckboxChecked, 0.42),
            SymbolEffect::DrawOn(0.42)
        );
        for ic in [
            Icon::Copy,
            Icon::Sparkle,
            Icon::Scan,
            Icon::Folder,
            Icon::WaterDrop,
            Icon::Cloud,
            Icon::Grid,
            Icon::Moon,
            Icon::Search,
            Icon::Document,
        ] {
            assert_eq!(sidebar_icon_effect(ic, 0.5), SymbolEffect::Bounce);
        }
        // Every section in SECTIONS produces a non-None signature effect.
        for s in SECTIONS {
            assert_ne!(sidebar_icon_effect(s.icon(), 0.25), SymbolEffect::None);
        }
    }

    #[test]
    fn anim_progress_clamps_and_terminates_cleanly() {
        assert_eq!(anim_progress(0.0, 0.55), Some(0.0));
        let mid = anim_progress(0.275, 0.55).unwrap();
        assert!((mid - 0.5).abs() < 1e-4);
        assert_eq!(anim_progress(0.55, 0.55), None);
        assert_eq!(anim_progress(1.0, 0.55), None);
        assert_eq!(anim_progress(f32::NAN, 0.55), None);
        assert_eq!(anim_progress(0.1, 0.0), None);
    }

    #[test]
    fn dispatch_preview_emits_event_and_returns_status() {
        let bus = EventBus::new();
        let all = [
            PreviewKind::VolumeHud,
            PreviewKind::BluetoothCard,
            PreviewKind::ChargingCard,
            PreviewKind::DownloadActivity,
            PreviewKind::Notification,
            PreviewKind::FocusSummary,
            PreviewKind::ColorPicker,
            PreviewKind::QuickMirror,
            PreviewKind::CaffeineToggle,
        ];
        for kind in all {
            let status = dispatch_preview(&bus, kind);
            assert_eq!(status, PREVIEW_SENT_STATUS);
        }
        let drained = bus.drain();
        assert_eq!(drained.len(), all.len());
        for (ev, expected) in drained.into_iter().zip(all.into_iter()) {
            assert!(matches!(ev, AppEvent::Preview(k) if k == expected));
        }
    }

    #[test]
    fn preview_modes_have_distinct_labels_and_valid_shells() {
        let labels: Vec<&str> = PREVIEW_MODES.iter().map(|m| m.label()).collect();
        assert_eq!(labels, ["Idle", "Mascot", "Music", "HUD", "Popup", "Activity"]);
        for mode in PREVIEW_MODES {
            let (w, h) = mode.shell_size();
            assert!(w >= 150.0 && w <= 260.0, "shell width out of range for {mode:?}: {w}");
            assert!(h >= 24.0 && h <= 44.0, "shell height out of range for {mode:?}: {h}");
        }
    }

    #[test]
    fn smooth_scroll_converges_and_respects_reduced_motion() {
        // Reduced motion snaps immediately in one frame.
        assert_eq!(step_smooth_scroll(0.0, 120.0, 0.016, true), (120.0, false));
        // Normal inertia glides smoothly toward target and converges within ~0.6s.
        let mut cur = 0.0f32;
        let target = 200.0f32;
        let mut animating = true;
        let mut frames = 0;
        while animating && frames < 120 {
            let (next, still) = step_smooth_scroll(cur, target, 1.0 / 120.0, false);
            assert!(next > cur && next <= target);
            cur = next;
            animating = still;
            frames += 1;
        }
        assert!(!animating, "smooth scroll should settle cleanly");
        assert_eq!(cur, target);
        assert!(frames > 10, "smooth scroll should take multiple frames to glide");
    }

    #[test]
    fn resolve_light_mode_follows_windows_theme_and_frost() {
        let dark_default = json!({
            "general": { "followWindowsTheme": false },
            "appearance": { "themeId": "obsidian" }
        });
        assert!(!resolve_light_mode(&dark_default, Some(true)));
        assert!(!resolve_light_mode(&dark_default, Some(false)));

        let follow_win = json!({
            "general": { "followWindowsTheme": true },
            "appearance": { "themeId": "obsidian" }
        });
        assert!(resolve_light_mode(&follow_win, Some(true)));
        assert!(!resolve_light_mode(&follow_win, Some(false)));

        let frost_theme = json!({
            "general": { "followWindowsTheme": false },
            "appearance": { "themeId": "frost" }
        });
        assert!(resolve_light_mode(&frost_theme, Some(false)));
    }

    #[test]
    fn high_contrast_palette_uses_system_colors_and_contrast_ring() {
        // Win32 COLORREF is 0x00BBGGRR: 0x00FF0000 is pure blue, 0x000000FF is pure red.
        let blue = colorref_to_rgba(0x00FF0000);
        assert_eq!((blue.r, blue.g, blue.b, blue.a), (0.0, 0.0, 1.0, 1.0));
        let red = colorref_to_rgba(0x000000FF);
        assert_eq!((red.r, red.g, red.b, red.a), (1.0, 0.0, 0.0, 1.0));

        let off = high_contrast_palette(false, 0x00FF0000, 0x00FFFFFF, 0x00000000, 0x00FFFFFF);
        assert!(!off.active);
        assert_eq!(off.focus_ring(), L::ACCENT);
        assert_eq!(off.focus_ring_contrast(), None);

        let hc = high_contrast_palette(true, 0x00FF0000, 0x00FFFFFF, 0x00000000, 0x00FFFFFF);
        assert!(hc.active);
        assert_eq!(hc.highlight, Rgba::hex(0x0000FF, 1.0));
        assert_eq!(hc.highlight_text, Rgba::hex(0xFFFFFF, 1.0));
        assert_eq!(hc.window, Rgba::hex(0x000000, 1.0));
        assert_eq!(hc.window_text, Rgba::hex(0xFFFFFF, 1.0));
        assert_eq!(hc.focus_ring(), hc.highlight);
        assert_eq!(hc.focus_ring_contrast(), Some(hc.window_text));

        let base = SettingsPalette::dark();
        let pal = apply_high_contrast_palette(base, &hc);
        assert_eq!(pal.canvas_bg, hc.window);
        assert_eq!(pal.canvas_glass_bg, hc.window);
        assert_eq!(pal.sidebar_bg, hc.window);
        assert_eq!(pal.card_bg, hc.window);
        assert_eq!(pal.popup_bg, hc.window);
        assert_eq!(pal.text_primary, hc.window_text);
        assert_eq!(pal.text_secondary, hc.window_text);
        assert_eq!(pal.text_dim, hc.window_text);
        assert_eq!(pal.ctl_border, hc.window_text);
        assert_eq!(pal.card_border, hc.window_text);
        assert_eq!(pal.popup_border, hc.window_text);
        assert_eq!(pal.sidebar_sel_fill, hc.highlight);
        assert_eq!(pal.sidebar_sel_rim, hc.highlight_text);
        assert_eq!(pal.seg_thumb, hc.highlight);
        assert_eq!(pal.seg_thumb_rim, hc.highlight_text);
        assert!(!pal.is_light);

        // A light system window color flips the palette's light-surface flag.
        let light_hc = high_contrast_palette(true, 0x000000FF, 0x00FFFFFF, 0x00FFFFFF, 0x00000000);
        let light_pal = apply_high_contrast_palette(base, &light_hc);
        assert!(light_pal.is_light);
        assert_eq!(light_pal.canvas_bg, Rgba::hex(0xFFFFFF, 1.0));
        assert_eq!(light_pal.text_primary, Rgba::hex(0x000000, 1.0));

        // Inactive helper leaves the normal palette untouched.
        assert_eq!(apply_high_contrast_palette(base, &off), base);
    }

    #[test]
    fn theme_export_import_file_roundtrip_updates_only_dock_glass() {
        let dir = std::env::temp_dir();
        let export_path = dir.join(format!("neux_theme_export_{}.json", std::process::id()));
        let src_store_path = dir.join(format!("neux_theme_src_store_{}.json", std::process::id()));
        let dst_store_path = dir.join(format!("neux_theme_dst_store_{}.json", std::process::id()));
        for p in [&export_path, &src_store_path, &dst_store_path] {
            let _ = std::fs::remove_file(p);
        }

        let src_store = SettingsStore::open_at(src_store_path.clone());
        src_store
            .update_patch(json!({
                "dock": {
                    "glass": {
                        "theme": "sakura_glass",
                        "frost": 0.22,
                        "refraction": 0.44,
                        "clarity": 0.66,
                        "rim_intensity": 0.33,
                        "vibrancy": 0.77,
                        "opacity": 0.88,
                        "accent_hex": "#f472b6",
                        "custom_start_icon": "C:\\icons\\start.png",
                        "custom_app_icons": {"notepad": "C:\\icons\\notepad.png"}
                    }
                }
            }))
            .unwrap();

        export_theme_to_path(&src_store, &export_path).unwrap();
        let raw = std::fs::read_to_string(&export_path).unwrap();
        let value: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["format"], "neux-theme");
        assert_eq!(value["version"], 1);
        assert_eq!(value["theme"], "sakura_glass");
        assert_eq!(value["accent_hex"], "#F472B6");
        assert!(value.get("custom_start_icon").is_none());
        assert!(value.get("custom_app_icons").is_none());

        let dst_store = SettingsStore::open_at(dst_store_path.clone());
        dst_store
            .update_patch(json!({
                "general": {"minimal": false},
                "dock": {
                    "enabled": true,
                    "glass": {
                        "custom_start_icon": "D:\\keep\\start.png",
                        "custom_app_icons": {"calc": "D:\\keep\\calc.png"}
                    }
                }
            }))
            .unwrap();

        let imported = import_theme_from_path(&dst_store, &export_path).unwrap();
        assert_eq!(imported.theme, neux_dock::DockThemePreset::SakuraGlass);
        let state = dst_store.get();
        assert_eq!(state.dock.glass.theme, neux_dock::DockThemePreset::SakuraGlass);
        assert_eq!(state.dock.glass.frost, 0.22);
        assert_eq!(state.dock.glass.refraction, 0.44);
        assert_eq!(state.dock.glass.clarity, 0.66);
        assert_eq!(state.dock.glass.rim_intensity, 0.33);
        assert_eq!(state.dock.glass.vibrancy, 0.77);
        assert_eq!(state.dock.glass.opacity, 0.88);
        assert_eq!(state.dock.glass.accent_hex, "#F472B6");
        assert_eq!(
            state.dock.glass.custom_start_icon.as_deref(),
            Some("D:\\keep\\start.png")
        );
        assert_eq!(
            state
                .dock
                .glass
                .custom_app_icons
                .get("calc")
                .map(String::as_str),
            Some("D:\\keep\\calc.png")
        );
        assert!(state.dock.enabled);
        assert!(!state.general.minimal);
        assert_eq!(SettingsStore::open_at(dst_store_path.clone()).get(), state);

        for p in [&export_path, &src_store_path, &dst_store_path] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn import_theme_rejects_invalid_file_without_changing_store() {
        let dir = std::env::temp_dir();
        let bad_path = dir.join(format!("neux_theme_bad_{}.json", std::process::id()));
        let store_path = dir.join(format!("neux_theme_bad_store_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&bad_path);
        let _ = std::fs::remove_file(&store_path);
        std::fs::write(
            &bad_path,
            json!({
                "format": "neux-theme",
                "version": 1,
                "theme": "nope",
                "frost": 0.5,
                "refraction": 0.5,
                "clarity": 0.5,
                "rim_intensity": 0.5,
                "vibrancy": 0.5,
                "opacity": 0.5,
                "accent_hex": "#5AC8FA"
            })
            .to_string(),
        )
        .unwrap();
        let store = SettingsStore::open_at(store_path.clone());
        let before = store.get();
        let err = import_theme_from_path(&store, &bad_path).unwrap_err();
        assert!(err.contains("unknown theme preset `nope`"), "{err}");
        assert_eq!(store.get(), before);
        let _ = std::fs::remove_file(&bad_path);
        let _ = std::fs::remove_file(&store_path);
    }

    #[test]
    fn import_theme_reports_missing_file() {
        let dir = std::env::temp_dir();
        let missing = dir.join(format!("neux_theme_missing_{}.json", std::process::id()));
        let store_path = dir.join(format!("neux_theme_missing_store_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&missing);
        let _ = std::fs::remove_file(&store_path);
        let store = SettingsStore::open_at(store_path.clone());
        let err = import_theme_from_path(&store, &missing).unwrap_err();
        assert!(err.contains("read theme file failed"), "{err}");
        let _ = std::fs::remove_file(&store_path);
    }

    #[test]
    fn localized_update_preview_and_monitor_helpers_follow_language() {
        let en = check_for_updates_in(Language::En);
        let id = check_for_updates_in(Language::Id);
        assert!(en.contains(env!("CARGO_PKG_VERSION")));
        assert!(id.contains(env!("CARGO_PKG_VERSION")));
        assert!(en.contains("checking GitHub Releases"));
        assert!(id.contains("memeriksa GitHub Releases"));

        let bus = EventBus::new();
        assert_eq!(
            dispatch_preview_in(Language::Id, &bus, PreviewKind::VolumeHud),
            "Pratinjau dikirim ke Neux"
        );
        assert_eq!(
            dispatch_preview_in(Language::En, &bus, PreviewKind::VolumeHud),
            PREVIEW_SENT_STATUS
        );
        assert_eq!(bus.drain().len(), 2);

        let m = MonitorInfo {
            id: "m1".to_string(),
            name: "Primary".to_string(),
            friendly_name: "Primary".to_string(),
            is_primary: true,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            dpi: 96,
            dpi_scale: 1.0,
            logical_width: 1920.0,
            auto_scale: 1.0,
        };
        assert_eq!(monitor_title_in(0, &m, Language::En), "Display 1 (1920x1080, Primary)");
        assert_eq!(monitor_title_in(0, &m, Language::Id), "Layar 1 (1920x1080, Utama)");
    }
}
