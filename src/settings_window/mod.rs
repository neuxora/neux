//! Native Settings window (654x584 logical px, Nusa-style `WS_POPUP | WS_MINIMIZEBOX`,
//! `WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW`).
//!
//! Re-entrancy rule: this window owns its state in its own thread_local (`WIN`, always borrowed with
//! `try_borrow_mut`) and never touches the overlay's `APP`. It talks to the overlay only through
//! `SettingsStore` + `AppEvent::SettingsChanged`.

pub mod controls;
pub mod sections;

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry,
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ScreenToClient, ValidateRect, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsWindow, KillTimer, LoadCursorW,
    LoadIconW, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, CS_HREDRAW,
    CS_VREDRAW, IDC_ARROW, IDI_APPLICATION, SWP_NOACTIVATE, SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, WM_CHAR, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSW,
    WS_EX_APPWINDOW, WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_POPUP,
};

use crate::platform::autostart;
use crate::platform::events::{AppEvent, EventBus};
use crate::platform::monitors::{enumerate_monitors, MonitorInfo};
use crate::render::motion::{Motion, MotionPreset};
use crate::render::tokens::settings_d4 as D4;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;
use crate::services::dpapi;
use crate::services::store::SettingsStore;
use controls::{
    clamp_scroll, edit_text, mask, popup_rect, preview_shell, reorder, row_index_at,
    slider_value_to_x, slider_x_to_value, Fmts, Painter, Rect,
};
use sections::{Action, Ctl, Hit, Row, RowLayout, Section, SECTIONS};

/// Posted to the overlay HWND to request the Settings window (handled via the `Deferred` pattern).
pub const WM_APP_OPEN_SETTINGS: u32 = 0x8000 + 3;

const WM_MOUSELEAVE: u32 = 0x02A3;
const SLIDER_APPLY_INTERVAL: Duration = Duration::from_millis(60);
const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
const DWMWA_WINDOW_CORNER_PREFERENCE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
const DWMWA_BORDER_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(34);
const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
/// Animation frame timer (springs: toggle knobs, segmented capsule, sidebar highlight, preview).
const TIMER_ANIM: usize = 1;
const ANIM_FRAME_MS: u32 = 16;

// iPadOS / macOS Tahoe Dark Liquid Glass palette for the Settings window.
const CANVAS_BG: Rgba = Rgba::hex(0x0D0D0F, 1.0);
const CARD_BG: Rgba = Rgba::hex(0x1C1C1E, 1.0);
const CARD_BORDER: Rgba = Rgba::hex(0xFFFFFF, 0.08);
const CARD_DIVIDER: Rgba = Rgba::hex(0xFFFFFF, 0.08);
const GROUP_HEADER_COL: Rgba = Rgba::hex(0x8E8E93, 1.0);
const SIDEBAR_DIVIDER: Rgba = Rgba::hex(0xFFFFFF, 0.11);
const SIDEBAR_GLASS_BG: Rgba = Rgba::hex(0x161618, 0.78);
const SIDEBAR_OPAQUE_BG: Rgba = Rgba::hex(0x161618, 1.0);
const SIDEBAR_SEL_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.14);
const SIDEBAR_SEL_RIM: Rgba = Rgba::hex(0xFFFFFF, 0.16);
const BADGE_SIZE: f32 = 22.0;

/// Post-v1 hook: a GitHub Releases updater plugs in here. v1 performs no network I/O.
pub fn check_for_updates() -> String {
    format!(
        "XarrIsland v{} - update checks arrive after v1.",
        env!("CARGO_PKG_VERSION")
    )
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
    brush: ID2D1SolidColorBrush,
    fmts: Fmts,
    w_px: u32,
    h_px: u32,
}

fn make_format(
    f: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat, String> {
    make_format_family(f, crate::render::tokens::typography::FONT_FAMILY, size, weight, align)
}

fn make_format_family(
    f: &IDWriteFactory,
    family: &str,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat, String> {
    let family = HSTRING::from(family);
    let locale = HSTRING::from("en-us");
    unsafe {
        let fmt = f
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
}

/// True when the installed font collection has `name` (Segoe Fluent Icons is Windows 11 only).
fn family_exists(f: &IDWriteFactory, name: &str) -> bool {
    unsafe {
        let mut coll: Option<IDWriteFontCollection> = None;
        if f.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else { return false };
        let wide = HSTRING::from(name);
        let (mut idx, mut exists) = (0u32, BOOL(0));
        coll.FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists).is_ok() && exists.as_bool()
    }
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

impl Gfx {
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

            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?;
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            let icon_fluent = family_exists(&dw, crate::render::icons::FONT_FLUENT);
            let icon_family = if icon_fluent {
                crate::render::icons::FONT_FLUENT
            } else {
                crate::render::icons::FONT_MDL2
            };
            let fmts = Fmts {
                badge_icon: make_format_family(&dw, icon_family, 12.0, normal, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                icon_fluent,
                label: make_format(&dw, L::FONT_BODY, normal, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                label_right: make_format(&dw, L::FONT_BODY, normal, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                label_center: make_format(&dw, L::FONT_BODY, normal, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                small: make_format(&dw, L::FONT_SMALL, normal, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                small_right: make_format(&dw, L::FONT_SMALL, normal, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                group_header: make_format(&dw, 11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                title: make_format(&dw, L::FONT_TITLE, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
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
                fmts,
                w_px: w,
                h_px: h,
            })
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
    lay: Vec<RowLayout>,
    content_h: f32,
    scroll: f32,
    scale: f32,
    hover: Option<Hit>,
    hover_side: Option<usize>,
    hover_close: bool,
    hover_min: bool,
    drag: Drag,
    page_tmp: Vec<String>,
    open_dd: Option<usize>,
    focus: Option<usize>,
    text_buf: String,
    key_focus: bool,
    key_buf: String,
    key_saved: bool,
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
    /// True when Windows 11 DWM Transient/Acrylic system backdrop is active.
    backdrop_active: bool,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    static HWND_RAW: Cell<isize> = const { Cell::new(0) };
}

fn close_rect() -> Rect {
    Rect::new(
        L::WIN_W - 12.0 - L::CLOSE_BTN,
        (L::TITLEBAR_H - L::CLOSE_BTN) * 0.5,
        L::CLOSE_BTN,
        L::CLOSE_BTN,
    )
}

fn min_rect() -> Rect {
    let c = close_rect();
    Rect::new(c.x - 4.0 - L::CLOSE_BTN, c.y, L::CLOSE_BTN, L::CLOSE_BTN)
}

fn sidebar_item_rect(i: usize) -> Rect {
    Rect::new(
        L::SIDEBAR_PAD,
        L::TITLEBAR_H + 10.0 + i as f32 * L::SIDEBAR_ITEM_H,
        L::SIDEBAR_W - 2.0 * L::SIDEBAR_PAD,
        L::SIDEBAR_ITEM_H,
    )
}

fn monitor_title(idx: usize, m: &MonitorInfo) -> String {
    if m.is_primary {
        format!("Display {} ({}x{}, Primary)", idx + 1, m.width, m.height)
    } else {
        format!("Display {} ({}x{})", idx + 1, m.width, m.height)
    }
}

fn flag_at(root: &Value, path: &str) -> bool {
    sections::json_at(root, path).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn valid_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

impl Win {
    fn set_section(&mut self, s: Section) {
        self.commit_text();
        self.section = s;
        self.rows = sections::rows(s);
        let (lay, h) = sections::layout_rows(&self.rows);
        self.lay = lay;
        self.content_h = h;
        self.scroll = 0.0;
        self.open_dd = None;
        self.focus = None;
        self.key_focus = false;
        self.key_buf.clear();
        self.status.clear();
        self.hover = None;
        match s {
            Section::Display => self.monitors = enumerate_monitors(),
            Section::AskXarr => self.key_saved = dpapi::has_key_at(&dpapi::ai_key_path()),
            _ => {}
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, BOOL(0));
        }
    }

    fn reload_json(&mut self) {
        self.json = serde_json::to_value(self.store.get()).unwrap_or(Value::Null);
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
            Ctl::Monitor => self.monitors.iter().enumerate().map(|(k, m)| monitor_title(k, m)).collect(),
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
            if let Ctl::Text(path, _) = self.rows[i].ctl {
                let new = std::mem::take(&mut self.text_buf);
                let old = self.cur(path).and_then(|v| v.as_str()).unwrap_or("").to_string();
                if new != old {
                    if path.ends_with("accentColor") && !valid_hex_color(&new) {
                        self.status = "Accent color must look like #RRGGBB".to_string();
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
        if let Ctl::Text(path, _) = self.rows[i].ctl {
            self.text_buf = self.cur(path).and_then(|v| v.as_str()).unwrap_or("").to_string();
            self.focus = Some(i);
        }
    }

    fn save_key(&mut self) {
        let typed = std::mem::take(&mut self.key_buf);
        if typed.trim().is_empty() {
            self.status = "Paste a key first".to_string();
            return;
        }
        // DPAPI only: the key never touches settings.json.
        match dpapi::save_ai_key(&typed) {
            Ok(_) => self.status = "API key saved".to_string(),
            Err(e) => self.status = e,
        }
        self.key_saved = dpapi::has_key_at(&dpapi::ai_key_path());
        self.key_focus = false;
    }

    fn remove_key(&mut self) {
        self.key_buf.clear();
        match dpapi::save_ai_key("") {
            Ok(_) => self.status = "API key removed".to_string(),
            Err(e) => self.status = e,
        }
        self.key_saved = dpapi::has_key_at(&dpapi::ai_key_path());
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
            self.status = "At least one page must stay visible".to_string();
            return;
        }
        self.apply_patch(sections::pages_patch(&order, &hidden));
    }

    // ---- hit testing ----

    fn hit_at(&self, lx: f32, ly: f32) -> Option<Hit> {
        if lx < L::SIDEBAR_W || ly < L::TITLEBAR_H {
            return None;
        }
        let cy = ly - L::TITLEBAR_H + self.scroll;
        let n = |i: usize| self.opts_len(i);
        sections::hit_test(
            &self.rows,
            &self.lay,
            &n,
            self.open_dd,
            lx,
            cy,
            self.scroll + sections::view_height(),
        )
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
        match self.drag {
            Drag::Slider(i) => {
                self.apply_slider(i, lx, false);
                self.invalidate();
                return;
            }
            Drag::Page { cur } => {
                if let Some(pi) = self.pages_row_index() {
                    let list = sections::control_rect(&Ctl::Pages, 0, self.lay[pi]);
                    let cy = ly - L::TITLEBAR_H + self.scroll;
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
        let side = (0..SECTIONS.len()).find(|&i| sidebar_item_rect(i).contains(lx, ly));
        let hc = close_rect().contains(lx, ly);
        let hm = min_rect().contains(lx, ly);
        if hover != self.hover || side != self.hover_side || hc != self.hover_close || hm != self.hover_min {
            self.hover = hover;
            self.hover_side = side;
            self.hover_close = hc;
            self.hover_min = hm;
            self.invalidate();
        }
    }

    fn pages_row_index(&self) -> Option<usize> {
        self.rows.iter().position(|r| matches!(r.ctl, Ctl::Pages))
    }

    /// Returns true when the window should capture the mouse.
    fn on_lbutton_down(&mut self, lx: f32, ly: f32) -> bool {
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
        if let Some(i) = (0..SECTIONS.len()).find(|&i| sidebar_item_rect(i).contains(lx, ly)) {
            self.set_section(SECTIONS[i]);
            return false;
        }
        let hit = self.hit_at(lx, ly);

        // An open dropdown consumes the click (select an option or just close).
        if let Some(open) = self.open_dd.take() {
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
            }
            Some(Hit::Text(i)) => self.focus_text(i),
            Some(Hit::KeyField(_)) => {
                self.focus = None;
                self.key_focus = true;
            }
            Some(Hit::KeySave) => self.save_key(),
            Some(Hit::KeyRemove) => self.remove_key(),
            Some(Hit::Button(i)) => {
                if let Ctl::Button(_, Action::CheckUpdates) = self.rows[i].ctl {
                    self.status = check_for_updates();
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
        let next = self.scroll - (delta as f32 / 120.0) * 48.0;
        self.scroll = clamp_scroll(next, self.content_h, sections::view_height());
        self.invalidate();
    }

    fn on_char(&mut self, ch: u32) {
        if self.key_focus {
            if edit_text(&mut self.key_buf, ch, 256) {
                self.invalidate();
            }
        } else if self.focus.is_some() && edit_text(&mut self.text_buf, ch, 512) {
            self.invalidate();
        }
    }

    fn on_key(&mut self, vk: u16) {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        if vk == VK_ESCAPE.0 {
            if self.open_dd.take().is_some() {
            } else if self.focus.take().is_some() {
                self.text_buf.clear();
            } else if self.key_focus {
                self.key_focus = false;
                self.key_buf.clear();
            } else {
                self.close_requested = true;
            }
        } else if vk == VK_RETURN.0 {
            if self.key_focus {
                self.save_key();
            } else {
                self.commit_text();
            }
        } else if ctrl && vk == b'V' as u16 {
            if let Some(text) = clipboard_text() {
                let one_line: String = text.chars().filter(|c| !c.is_control()).collect();
                if self.key_focus {
                    self.key_buf.push_str(one_line.trim());
                    self.key_buf.truncate(256);
                } else if self.focus.is_some() {
                    self.text_buf.push_str(&one_line);
                }
            }
        }
        self.invalidate();
    }

    // ---- rendering ----

    /// Refresh every spring (once per frame) and cache the values the painters read.
    fn step_anim(&mut self) {
        let flag = |s: &Self, p: &str| s.cur(p).and_then(|v| v.as_bool()).unwrap_or(false);
        let (reduced, fast) = (flag(self, "/appearance/reducedMotion"), flag(self, "/appearance/fastAnimation"));
        self.motion.configure(reduced, fast);
        let dt = self.last_frame.elapsed().as_secs_f32();
        self.last_frame = Instant::now();
        self.motion.step(dt);

        let sec = format!("{:?}", self.section);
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
    }

    fn render(&mut self) {
        self.step_anim();
        let p = Painter {
            ctx: &self.gfx.ctx,
            factory: &self.gfx.factory,
            brush: &self.gfx.brush,
            f: &self.gfx.fmts,
        };
        let clear_col = if self.backdrop_active {
            Rgba::new(0.0, 0.0, 0.0, 0.0)
        } else {
            CANVAS_BG
        };
        unsafe {
            p.ctx.BeginDraw();
            p.ctx.Clear(Some(&clear_col.to_d2d()));
        }

        // iPadOS / macOS Tahoe Split View: translucent dark glass sidebar on the left,
        // deep dark inset-grouped canvas on the right, separated by a 1 px specular divider.
        let side_bg = if self.backdrop_active {
            SIDEBAR_GLASS_BG
        } else {
            SIDEBAR_OPAQUE_BG
        };
        p.fill_rr(Rect::new(0.0, 0.0, L::SIDEBAR_W, L::WIN_H), 0.0, side_bg);
        p.fill_rr(
            Rect::new(L::SIDEBAR_W, 0.0, L::WIN_W - L::SIDEBAR_W, L::WIN_H),
            0.0,
            CANVAS_BG,
        );
        p.line(L::SIDEBAR_W, 0.0, L::SIDEBAR_W, L::WIN_H, SIDEBAR_DIVIDER, 1.0);

        // Titlebar (sidebar title on left, status + window buttons on right).
        p.text(
            "Settings",
            Rect::new(L::SIDEBAR_PAD + 8.0, 0.0, L::SIDEBAR_W - L::SIDEBAR_PAD - 12.0, L::TITLEBAR_H),
            &p.f.label,
            L::TEXT,
        );
        if !self.status.is_empty() {
            let mn = min_rect();
            p.text(
                &self.status,
                Rect::new(L::SIDEBAR_W + L::PAD, 0.0, mn.x - L::SIDEBAR_W - L::PAD - 10.0, L::TITLEBAR_H),
                &p.f.small_right,
                L::TEXT_DIM,
            );
        }
        let (cr, mr) = (close_rect(), min_rect());
        if self.hover_close {
            p.fill_rr(cr, cr.h * 0.5, L::CLOSE_HOVER);
        }
        if self.hover_min {
            p.fill_rr(mr, mr.h * 0.5, Rgba::hex(0xFFFFFF, 0.10));
        }
        let (cx, cy) = (cr.x + cr.w * 0.5, cr.y + cr.h * 0.5);
        p.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, L::TEXT, 1.5);
        p.line(cx - 4.5, cy + 4.5, cx + 4.5, cy - 4.5, L::TEXT, 1.5);
        let (mx, my) = (mr.x + mr.w * 0.5, mr.y + mr.h * 0.5);
        p.line(mx - 4.5, my, mx + 4.5, my, L::TEXT, 1.5);

        // Smooth rounded glass selection highlight capsule sliding between sidebar items.
        let top = sidebar_item_rect(0);
        let sel_rect = Rect::new(top.x, top.y + self.side_pos * L::SIDEBAR_ITEM_H, top.w, top.h);
        p.fill_rr(sel_rect, 9.0, SIDEBAR_SEL_FILL);
        p.stroke_rr(sel_rect, 9.0, SIDEBAR_SEL_RIM, 1.0);

        for (i, s) in SECTIONS.iter().enumerate() {
            let r = sidebar_item_rect(i);
            if *s != self.section && self.hover_side == Some(i) {
                p.fill_rr(r, 9.0, Rgba::hex(0xFFFFFF, 0.07));
            }
            // 22x22 px iOS colored squircle badge (radius 6 px) with crisp white icon.
            let badge = Rect::new(
                r.x + 8.0,
                r.y + (r.h - BADGE_SIZE) * 0.5,
                BADGE_SIZE,
                BADGE_SIZE,
            );
            p.ios_badge(badge, s.badge_color(), s.icon());
            let col = if *s == self.section {
                Rgba::hex(0xFFFFFF, 1.0)
            } else {
                Rgba::hex(0xC7C7CC, 1.0)
            };
            p.text(s.title(), Rect::new(r.x + 38.0, r.y, r.w - 42.0, r.h), &p.f.label, col);
        }

        // Scrolling content
        let view = Rect::new(L::SIDEBAR_W + 1.0, L::TITLEBAR_H, L::WIN_W - L::SIDEBAR_W - 1.0, sections::view_height());
        unsafe {
            p.ctx.PushAxisAlignedClip(&view.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            p.ctx.SetTransform(&Matrix3x2::translation(0.0, L::TITLEBAR_H - self.scroll));
        }
        self.draw_content(&p);
        unsafe {
            p.ctx.SetTransform(&Matrix3x2::identity());
            p.ctx.PopAxisAlignedClip();
        }

        // Scrollbar
        let vh = sections::view_height();
        if self.content_h > vh {
            let track_h = vh - 16.0;
            let thumb_h = (vh / self.content_h * track_h).max(28.0);
            let max_scroll = self.content_h - vh;
            let ty = L::TITLEBAR_H + 8.0 + (self.scroll / max_scroll) * (track_h - thumb_h);
            p.fill_rr(
                Rect::new(L::WIN_W - L::SCROLLBAR_W - 4.0, ty, L::SCROLLBAR_W, thumb_h),
                L::SCROLLBAR_W * 0.5,
                Rgba::hex(0xFFFFFF, 0.24),
            );
        }

        unsafe {
            let _ = p.ctx.EndDraw(None, None);
            let _ = self.gfx.swap.Present(0, DXGI_PRESENT(0));
            let _ = self.gfx.dcomp.Commit();
            // Keep frames coming only while a spring is moving (idle = 0 % CPU).
            if self.motion.is_animating() {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, ANIM_FRAME_MS, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
        }
    }

    /// Enhanced Live Liquid Glass Preview Card: vibrant abstract gradient wallpaper backdrop
    /// behind the morphing Notch / Pill squircle shell so toggling `Glass` and dragging `Glass tint`
    /// visually demonstrates frosted glass transparency and the specular rim live.
    fn draw_shape_preview(&self, p: &Painter, area: Rect) {
        let rr = D2D1_ROUNDED_RECT {
            rect: area.to_d2d(),
            radiusX: sections::CARD_RADIUS,
            radiusY: sections::CARD_RADIUS,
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

            // Base vibrant diagonal gradient wallpaper (indigo -> violet -> magenta -> coral).
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0x1E1B4B, 1.0).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.38, color: Rgba::hex(0x6D28D9, 1.0).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.72, color: Rgba::hex(0xDB2777, 1.0).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0xF97316, 1.0).to_d2d() },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: area.x, y: area.y },
                    endPoint: D2D_POINT_2F { x: area.right(), y: area.bottom() },
                };
                if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &grad);
                }
            } else {
                p.fill_rr(area, sections::CARD_RADIUS, D4::PREVIEW_BACKDROP);
            }

            // Overlapping radial light orbs so glass transparency shows rich color refraction.
            let orb1_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0x22D3EE, 0.72).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0x22D3EE, 0.0).to_d2d() },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &orb1_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: area.x + area.w * 0.24, y: area.y + area.h * 0.25 },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: area.w * 0.38,
                    radiusY: area.h * 0.85,
                };
                if let Ok(rad) = p.ctx.CreateRadialGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &rad);
                }
            }
            let orb2_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0x38BDF8, 0.55).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0x38BDF8, 0.0).to_d2d() },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &orb2_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: area.x + area.w * 0.76, y: area.y + area.h * 0.72 },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: area.w * 0.36,
                    radiusY: area.h * 0.80,
                };
                if let Ok(rad) = p.ctx.CreateRadialGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &rad);
                }
            }
        }

        // Live Notch / Pill island shell floating over the gradient wallpaper.
        let glass = flag_at(&self.json, "/appearance/glass");
        let tint_pct = self.cur("/appearance/glassTint").and_then(|v| v.as_f64()).unwrap_or(85.0) as f32;
        let tint = (tint_pct / 100.0).clamp(0.0, 1.0);
        let cx = area.x + area.w * 0.5;
        let (rect, radii, ears) = preview_shell(self.preview_t, cx, area.y, 168.0, 28.0, 12.0);

        // Soft drop shadow when Pill floats above the wallpaper.
        if self.preview_t > 0.1 {
            let shadow = (rect.0, rect.1 + 3.0, rect.2, rect.3 + 4.0);
            p.squircle(shadow, radii, ears, Rgba::hex(0x000000, 0.32 * self.preview_t));
        }

        if glass {
            let fill_alpha = (tint * 0.84 + 0.10).clamp(0.10, 0.94);
            p.squircle(rect, radii, ears, Rgba::hex(0x0A0A0D, fill_alpha));
            // Subtle frosted white sheen scales inversely with tint darkness.
            let frost = (0.14 * (1.0 - tint * 0.65)).clamp(0.03, 0.14);
            p.squircle(rect, radii, ears, Rgba::hex(0xFFFFFF, frost));
            // Crisp Liquid Glass specular rim.
            p.stroke_squircle(rect, radii, ears, Rgba::hex(0xFFFFFF, 0.34), 1.0);
        } else {
            p.squircle(rect, radii, ears, Rgba::hex(0x000000, 1.0));
            p.stroke_squircle(rect, radii, ears, Rgba::hex(0xFFFFFF, 0.10), 0.75);
        }

        // Mini island contents: clock + active status dot + tiny waveform bars.
        let cy = (rect.1 + rect.3) * 0.5;
        p.text("9:41", Rect::new(rect.0 + 13.0, rect.1, 48.0, rect.3 - rect.1), &p.f.small, L::TEXT);
        p.fill_circle(rect.2 - 30.0, cy, 3.0, D4::TOGGLE_ON);
        for (idx, h) in [6.0f32, 10.0, 7.0].iter().enumerate() {
            let bx = rect.2 - 20.0 + idx as f32 * 4.0;
            p.fill_rr(Rect::new(bx, cy - h * 0.5, 2.0, *h), 1.0, Rgba::hex(0xFFFFFF, 0.78));
        }

        // Bottom-left caption badge over subtle dark scrim for WCAG contrast over wallpaper.
        let shape_name = if self.preview_t > 0.5 { "Pill" } else { "Notch" };
        let caption = if glass {
            format!("{shape_name} \u{00B7} Liquid Glass {}%", tint_pct.round() as i32)
        } else {
            format!("{shape_name} \u{00B7} Solid Obsidian")
        };
        let pill_badge = Rect::new(area.x + 12.0, area.bottom() - 26.0, 172.0, 18.0);
        p.fill_rr(pill_badge, 9.0, Rgba::hex(0x000000, 0.42));
        p.text(
            &caption,
            Rect::new(pill_badge.x + 8.0, pill_badge.y, pill_badge.w - 16.0, pill_badge.h),
            &p.f.small,
            Rgba::hex(0xFFFFFF, 0.92),
        );

        if clipped {
            unsafe { p.ctx.PopLayer() };
        }
        p.stroke_rr(area, sections::CARD_RADIUS, Rgba::hex(0xFFFFFF, 0.14), 1.0);
    }

    fn draw_content(&self, p: &Painter) {
        let l = sections::inner_left();
        let r = sections::inner_right();
        let cl = sections::card_inner_left();
        let cr = sections::card_inner_right();
        p.text(
            self.section.title(),
            Rect::new(l, 8.0, r - l, 28.0),
            &p.f.title,
            L::TEXT,
        );

        // Pass 1: iOS Inset Grouped List cards, uppercase group headers, and inset dividers.
        let cards = sections::layout_cards(&self.rows, &self.lay);
        for card in &cards {
            if let Some(hdr) = card.header {
                p.text(
                    hdr,
                    Rect::new(card.rect.x + sections::CARD_PAD_X, card.header_y, card.rect.w - sections::CARD_PAD_X, 15.0),
                    &p.f.group_header,
                    GROUP_HEADER_COL,
                );
            }
            p.fill_rr(card.rect, sections::CARD_RADIUS, CARD_BG);
            p.stroke_rr(card.rect, sections::CARD_RADIUS, CARD_BORDER, 1.0);
            // Inset horizontal dividers between rows inside the card (never below the last row).
            for row_idx in card.start_row..card.end_row.saturating_sub(1) {
                let div_y = self.lay[row_idx].y + self.lay[row_idx].h;
                p.line(card.rect.x + sections::CARD_PAD_X, div_y, card.rect.right(), div_y, CARD_DIVIDER, 1.0);
            }
        }

        // Pass 2: row labels and interactive controls.
        for (i, row) in self.rows.iter().enumerate() {
            let lay = self.lay[i];
            let n = self.opts_len(i);
            let rect = sections::control_rect(&row.ctl, n, lay);
            let hover = self.hover;
            let label_w = (rect.x - cl - 12.0).max(80.0);
            let label_rect = Rect::new(cl, lay.y, label_w, lay.h);
            match row.ctl {
                Ctl::Info => {
                    p.text(row.label, Rect::new(l + sections::CARD_PAD_X, lay.y, r - l - sections::CARD_PAD_X, lay.h), &p.f.small, GROUP_HEADER_COL);
                    continue;
                }
                Ctl::Version => {
                    let v = format!("XarrIsland v{}", env!("CARGO_PKG_VERSION"));
                    p.text(&v, Rect::new(cl, lay.y, cr - cl, lay.h), &p.f.label, L::TEXT);
                    continue;
                }
                Ctl::ShapePreview => {
                    self.draw_shape_preview(p, Rect::new(l, lay.y, r - l, lay.h));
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
                            sections::page_label(id),
                            !hidden.contains(id),
                            self.page_anim.get(k).copied().unwrap_or(1.0),
                            hov,
                            dragging,
                            sections::page_toggle_rect(pr),
                        );
                        if k + 1 < order.len() {
                            p.line(pr.x + 38.0, pr.bottom(), pr.right(), pr.bottom(), CARD_DIVIDER, 1.0);
                        }
                    }
                    continue;
                }
                Ctl::ApiKey => {
                    p.text(row.label, Rect::new(cl, lay.y + 4.0, 220.0, 32.0), &p.f.label, L::TEXT);
                    let (txt, col) = if self.key_saved { ("Saved", L::OK) } else { ("Not set", GROUP_HEADER_COL) };
                    p.text(txt, Rect::new(cr - 120.0, lay.y + 4.0, 120.0, 32.0), &p.f.label_right, col);
                    let (field, save, remove) = sections::key_rects(lay);
                    let shown = mask(&self.key_buf);
                    p.text_field(field, &shown, "Paste your Gemini API key", self.key_focus);
                    let hs = matches!(hover, Some(Hit::KeySave));
                    let hr = matches!(hover, Some(Hit::KeyRemove));
                    p.button(save, "Save", hs, true, false);
                    p.button(remove, "Remove", hr, false, true);
                    continue;
                }
                _ => {}
            }
            p.text(row.label, label_rect, &p.f.label, L::TEXT);
            match row.ctl {
                Ctl::Toggle(path) => {
                    let t = self.anim.get(i).copied().unwrap_or_else(|| flag_at(&self.json, path) as u8 as f32);
                    p.toggle(rect, t, matches!(hover, Some(Hit::Toggle(h)) if h == i));
                }
                Ctl::Slider { path, min, max, step, suffix } => {
                    let v = self.cur(path).and_then(|v| v.as_f64()).unwrap_or(min as f64) as f32;
                    let t = (slider_value_to_x(v, min, max, 0.0, 1.0)).clamp(0.0, 1.0);
                    let label = sections::format_slider(v as f64, step, suffix);
                    let hov = matches!(hover, Some(Hit::Slider(h)) if h == i) || self.drag == Drag::Slider(i);
                    p.slider(rect, t, &label, hov);
                }
                Ctl::Seg(..) => {
                    let labels = self.option_labels(i);
                    let hs = match hover {
                        Some(Hit::Seg(h, o)) if h == i => Some(o),
                        _ => None,
                    };
                    let pos = self.anim.get(i).copied().unwrap_or(0.0);
                    p.segmented(rect, &labels, self.selected_option(i), pos, hs);
                }
                Ctl::Drop(..) | Ctl::Monitor => {
                    let labels = self.option_labels(i);
                    let text = match self.selected_option(i) {
                        Some(k) => labels[k].clone(),
                        None => match row.ctl {
                            Ctl::Monitor => "Choose a display".to_string(),
                            Ctl::Drop(path, _) => self
                                .cur(path)
                                .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                                .unwrap_or_default(),
                            _ => String::new(),
                        },
                    };
                    let dim = matches!(row.ctl, Ctl::Monitor)
                        && self.cur("/display/monitorMode").and_then(|v| v.as_str()) != Some("specific");
                    let hov = matches!(hover, Some(Hit::Drop(h)) if h == i);
                    p.dropdown(rect, &text, self.open_dd == Some(i), hov, dim);
                }
                Ctl::Text(path, ph) => {
                    let focused = self.focus == Some(i);
                    let txt = if focused {
                        self.text_buf.clone()
                    } else {
                        self.cur(path).and_then(|v| v.as_str()).unwrap_or("").to_string()
                    };
                    p.text_field(rect, &txt, ph, focused);
                }
                Ctl::Button(label, _) => {
                    p.button(rect, label, matches!(hover, Some(Hit::Button(h)) if h == i), false, false);
                }
                _ => {}
            }
        }

        // Open dropdown popup is drawn last so it overlays rows below.
        if let Some(i) = self.open_dd {
            let n = self.opts_len(i);
            let btn = sections::control_rect(&self.rows[i].ctl, n, self.lay[i]);
            let popup = popup_rect(btn, n, self.scroll + sections::view_height());
            let hov = match self.hover {
                Some(Hit::DropOpt(h, o)) if h == i => Some(o),
                _ => None,
            };
            p.popup(popup, &self.option_labels(i), self.selected_option(i), hov);
        }
    }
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

/// Open the Settings window, or focus it if it is already open (single instance).
/// Must be called outside any `APP` borrow (see `Deferred` in main.rs).
pub fn open(store: Arc<SettingsStore>, bus: EventBus) -> Result<(), String> {
    let existing = HWND_RAW.with(|c| c.get());
    if existing != 0 {
        let hwnd = HWND(existing as *mut core::ffi::c_void);
        if unsafe { IsWindow(hwnd) }.as_bool() {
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
        let class_name = w!("XarrIslandSettingsWindow");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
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
            w!("XarrIsland Settings"),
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
        let gfx = match Gfx::new(hwnd, w_px as u32, h_px as u32, scale) {
            Ok(g) => g,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };

        let section = SECTIONS[0];
        let rows = sections::rows(section);
        let (lay, content_h) = sections::layout_rows(&rows);
        let json = serde_json::to_value(store.get()).unwrap_or(Value::Null);
        let win = Win {
            hwnd,
            gfx,
            store,
            bus,
            json,
            monitors: enumerate_monitors(),
            section,
            rows,
            lay,
            content_h,
            scroll: 0.0,
            scale,
            hover: None,
            hover_side: None,
            hover_close: false,
            hover_min: false,
            drag: Drag::None,
            page_tmp: Vec::new(),
            open_dd: None,
            focus: None,
            text_buf: String::new(),
            key_focus: false,
            key_buf: String::new(),
            key_saved: dpapi::has_key_at(&dpapi::ai_key_path()),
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
            backdrop_active,
        };
        WIN.with(|c| *c.borrow_mut() = Some(win));
        HWND_RAW.with(|c| c.set(hwnd.0 as isize));

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        let _ = InvalidateRect(hwnd, None, BOOL(0));
    }
    Ok(())
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        // Not borrowed here: DestroyWindow is only ever called after the handler borrow is released.
        WIN.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(w) = b.as_mut() {
                    w.commit_text();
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

    WIN.with(|cell| {
        // Win32 calls made while we are borrowed (SetWindowPos, SetCapture, ...) re-enter here.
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
                let in_title = ly >= 0.0 && ly < L::TITLEBAR_H;
                let on_btn = close_rect().contains(lx, ly) || min_rect().contains(lx, ly);
                // HTCAPTION = 2 (drag by title bar), HTCLIENT = 1.
                result = Some(LRESULT(if in_title && !on_btn { 2 } else { 1 }));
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
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_xy(lparam);
                capture = w.on_lbutton_down(x as f32 / s, y as f32 / s);
                close = w.close_requested;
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
                result = Some(LRESULT(0));
            }
            WM_KILLFOCUS => {
                w.commit_text();
                w.invalidate();
            }
            WM_TIMER if wparam.0 == TIMER_ANIM => {
                w.invalidate();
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
        assert!(min_rect().right() < close_rect().x);
        assert!(close_rect().right() <= L::WIN_W);
    }
}
