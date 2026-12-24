//! Native first-run onboarding window (`560x440` logical px).
//!
//! Renders a standalone Direct2D + DirectWrite + DirectComposition window with a gradient hero
//! header, three steps (Welcome, Quick setup, Done), and `Back` / `Next` / `Skip` / `Finish`
//! actions. Quick setup applies settings (`general.launchAtStartup`, `dock.enabled`,
//! `general.language`, `today.notifications`) immediately through `SettingsStore` and notifies the
//! overlay via `AppEvent::SettingsChanged`. Finishing or skipping persists
//! `general.onboardingDone = true`; the window can be reopened from Settings → About.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use serde_json::json;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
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
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_WRAP,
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
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsWindow, KillTimer, LoadCursorW,
    RegisterClassW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, ICON_BIG, ICON_SMALL, IDC_ARROW, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WM_SETICON, WM_TIMER, WNDCLASSW,
    WS_EX_APPWINDOW, WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_POPUP,
};

use crate::platform::autostart;
use crate::platform::events::{AppEvent, EventBus};
use crate::platform::notifications::{
    NotificationService, ACCESS_ALLOWED, ACCESS_DENIED, ACCESS_UNKNOWN,
};
use crate::render::fonts::{self, ResolvedFonts};
use crate::render::tokens::settings_d4 as D4;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;
use crate::services::i18n::{self, Language, Strings};
use crate::services::store::{SettingsState, SettingsStore};
use crate::settings_window::controls::{Fmts, Painter, Rect, SettingsPalette};

pub const WIN_W: f32 = 560.0;
pub const WIN_H: f32 = 440.0;
pub const HERO_H: f32 = 96.0;

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_POLL: usize = 1;
const POLL_MS: u32 = 400;
const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
const DWMWA_WINDOW_CORNER_PREFERENCE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
const DWMWA_BORDER_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(34);
const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);

// ---------------------------------------------------------------------------------------------
// Pure step navigation, layout, and hit-testing (unit-tested)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    QuickSetup,
    Done,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Welcome, Step::QuickSetup, Step::Done];

    pub fn index(self) -> usize {
        match self {
            Step::Welcome => 0,
            Step::QuickSetup => 1,
            Step::Done => 2,
        }
    }

    pub fn from_index(idx: usize) -> Option<Self> {
        Self::ALL.get(idx).copied()
    }

    pub fn next(self) -> Option<Self> {
        match self {
            Step::Welcome => Some(Step::QuickSetup),
            Step::QuickSetup => Some(Step::Done),
            Step::Done => None,
        }
    }

    pub fn back(self) -> Option<Self> {
        match self {
            Step::Welcome => None,
            Step::QuickSetup => Some(Step::Welcome),
            Step::Done => Some(Step::QuickSetup),
        }
    }

    pub fn is_last(self) -> bool {
        self == Step::Done
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavAction {
    Back,
    Next,
    Skip,
    Finish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavOutcome {
    Goto(Step),
    Close { mark_done: bool },
    NoOp,
}

/// Pure close rule for window-manager close requests (`WM_CLOSE` from taskbar Close / Alt+F4):
/// closing the window behaves like Skip/X and persists `onboardingDone` so it does not reappear.
fn close_marks_done_on(msg: u32) -> bool {
    msg == WM_CLOSE
}

/// Pure onboarding navigation: Back/Next move between steps, Skip/Finish close the window and
/// mark onboarding as done.
pub fn navigate(step: Step, action: NavAction) -> NavOutcome {
    match action {
        NavAction::Back => match step.back() {
            Some(prev) => NavOutcome::Goto(prev),
            None => NavOutcome::NoOp,
        },
        NavAction::Next => match step.next() {
            Some(next) => NavOutcome::Goto(next),
            None => NavOutcome::Close { mark_done: true },
        },
        NavAction::Skip | NavAction::Finish => NavOutcome::Close { mark_done: true },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingHit {
    Close,
    Skip,
    Back,
    Next,
    Finish,
    OpenSettings,
    ToggleLaunchAtStartup,
    ToggleDock,
    LanguageEn,
    LanguageId,
    NotificationAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationStatus {
    Off,
    On,
    Allowed,
    Denied,
}

/// Notification row status derived from `today.notifications` plus the live listener access.
pub fn notification_status(settings: &SettingsState, access: Option<u8>) -> NotificationStatus {
    if !settings.today.notifications {
        return NotificationStatus::Off;
    }
    match access {
        Some(ACCESS_ALLOWED) => NotificationStatus::Allowed,
        Some(ACCESS_DENIED) => NotificationStatus::Denied,
        Some(ACCESS_UNKNOWN) | None | Some(_) => NotificationStatus::On,
    }
}

pub fn close_btn_rect() -> Rect {
    Rect::new(14.0, 12.0, 12.0, 12.0)
}

fn close_hit_rect() -> Rect {
    Rect::new(8.0, 6.0, 24.0, 24.0)
}

pub fn skip_btn_rect() -> Rect {
    Rect::new(24.0, WIN_H - 56.0, 78.0, 34.0)
}

pub fn open_settings_btn_rect() -> Rect {
    Rect::new(110.0, WIN_H - 56.0, 148.0, 34.0)
}

pub fn back_btn_rect() -> Rect {
    Rect::new(344.0, WIN_H - 56.0, 88.0, 34.0)
}

pub fn next_btn_rect() -> Rect {
    Rect::new(440.0, WIN_H - 56.0, 96.0, 34.0)
}

pub fn finish_btn_rect() -> Rect {
    next_btn_rect()
}

pub const SETUP_CARD_X: f32 = 24.0;
pub const SETUP_CARD_Y: f32 = 160.0;
pub const SETUP_CARD_W: f32 = 512.0;
pub const SETUP_ROW_H: f32 = 46.0;
pub const SETUP_ROWS: usize = 4;

pub fn setup_card_rect() -> Rect {
    Rect::new(
        SETUP_CARD_X,
        SETUP_CARD_Y,
        SETUP_CARD_W,
        SETUP_ROW_H * SETUP_ROWS as f32,
    )
}

pub fn setup_row_rect(i: usize) -> Rect {
    Rect::new(
        SETUP_CARD_X,
        SETUP_CARD_Y + i as f32 * SETUP_ROW_H,
        SETUP_CARD_W,
        SETUP_ROW_H,
    )
}

pub fn setup_toggle_rect(i: usize) -> Rect {
    let row = setup_row_rect(i);
    Rect::new(
        row.right() - 16.0 - L::TOGGLE_W,
        row.y + (row.h - L::TOGGLE_H) * 0.5,
        L::TOGGLE_W,
        L::TOGGLE_H,
    )
}

pub fn language_area() -> Rect {
    let row = setup_row_rect(2);
    Rect::new(
        row.right() - 16.0 - 224.0,
        row.y + (row.h - 28.0) * 0.5,
        224.0,
        28.0,
    )
}

pub fn language_seg_rects() -> [Rect; 2] {
    let area = language_area();
    let half = area.w * 0.5;
    [
        Rect::new(area.x, area.y, half, area.h),
        Rect::new(area.x + half, area.y, half, area.h),
    ]
}

pub fn notif_btn_rect() -> Rect {
    let row = setup_row_rect(3);
    Rect::new(
        row.right() - 16.0 - 132.0,
        row.y + (row.h - 28.0) * 0.5,
        132.0,
        28.0,
    )
}

pub fn notif_status_rect() -> Rect {
    let row = setup_row_rect(3);
    let btn = notif_btn_rect();
    Rect::new(btn.x - 132.0, row.y, 124.0, row.h)
}

pub fn hit_test(step: Step, lx: f32, ly: f32) -> Option<OnboardingHit> {
    if close_hit_rect().contains(lx, ly) {
        return Some(OnboardingHit::Close);
    }
    if skip_btn_rect().contains(lx, ly) {
        return Some(OnboardingHit::Skip);
    }
    match step {
        Step::Welcome => {
            if next_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::Next);
            }
        }
        Step::QuickSetup => {
            if back_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::Back);
            }
            if next_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::Next);
            }
            if setup_row_rect(0).contains(lx, ly) {
                return Some(OnboardingHit::ToggleLaunchAtStartup);
            }
            if setup_row_rect(1).contains(lx, ly) {
                return Some(OnboardingHit::ToggleDock);
            }
            let [en, id] = language_seg_rects();
            if en.contains(lx, ly) {
                return Some(OnboardingHit::LanguageEn);
            }
            if id.contains(lx, ly) {
                return Some(OnboardingHit::LanguageId);
            }
            if notif_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::NotificationAction);
            }
        }
        Step::Done => {
            if open_settings_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::OpenSettings);
            }
            if back_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::Back);
            }
            if finish_btn_rect().contains(lx, ly) {
                return Some(OnboardingHit::Finish);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Graphics & Window State
// ---------------------------------------------------------------------------------------------

struct OnboardingGfx {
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
    hero_title: IDWriteTextFormat,
    hero_sub: IDWriteTextFormat,
    body: IDWriteTextFormat,
    small_wrap: IDWriteTextFormat,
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

fn wrapped_format(
    fonts: &ResolvedFonts,
    dw: &IDWriteFactory,
    size: f32,
    weight: u16,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat, String> {
    let fmt = fonts.create_text_format(dw, size, weight, align)?;
    unsafe {
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    }
    Ok(fmt)
}

impl OnboardingGfx {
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
                .CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )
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
            let hero_title =
                fonts.create_text_format(&dw, 19.0, 700, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let hero_sub =
                fonts.create_text_format(&dw, 12.0, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let body = wrapped_format(&fonts, &dw, 13.5, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let small_wrap = wrapped_format(&fonts, &dw, 11.5, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?;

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
                hero_title,
                hero_sub,
                body,
                small_wrap,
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

struct OnboardingWin {
    hwnd: HWND,
    gfx: OnboardingGfx,
    store: Arc<SettingsStore>,
    bus: EventBus,
    notif: Option<Arc<NotificationService>>,
    step: Step,
    scale: f32,
    hover: Option<OnboardingHit>,
    tracking: bool,
    is_light_mode: bool,
    backdrop_active: bool,
    close_requested: bool,
    pending_open_settings: bool,
    pending_windows_notifications: bool,
}

thread_local! {
    static WIN: RefCell<Option<OnboardingWin>> = const { RefCell::new(None) };
    static HWND_RAW: Cell<isize> = const { Cell::new(0) };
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

impl OnboardingWin {
    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, BOOL(0));
        }
    }

    fn update_window_title(&self) {
        let lang = i18n::active_language(&self.store);
        let title = i18n::strings(lang).onboarding_window_title;
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr()));
        }
    }

    fn set_language(&mut self, lang: Language) {
        if i18n::active_language(&self.store) == lang {
            return;
        }
        let _ = self
            .store
            .update_patch(json!({ "general": { "language": lang.code() } }));
        self.update_window_title();
        self.bus.emit(AppEvent::SettingsChanged);
        self.invalidate();
    }

    fn close_with(&mut self, mark_done: bool) {
        if mark_done {
            let _ = self
                .store
                .update_patch(json!({ "general": { "onboardingDone": true } }));
            self.bus.emit(AppEvent::SettingsChanged);
        }
        self.close_requested = true;
    }

    fn apply_nav(&mut self, action: NavAction) {
        match navigate(self.step, action) {
            NavOutcome::Goto(next) => {
                self.step = next;
                self.hover = None;
                self.invalidate();
            }
            NavOutcome::Close { mark_done } => self.close_with(mark_done),
            NavOutcome::NoOp => {}
        }
    }

    fn on_click(&mut self, lx: f32, ly: f32) {
        let Some(hit) = hit_test(self.step, lx, ly) else {
            return;
        };
        match hit {
            OnboardingHit::Close => self.close_with(true),
            OnboardingHit::Skip => self.apply_nav(NavAction::Skip),
            OnboardingHit::Back => self.apply_nav(NavAction::Back),
            OnboardingHit::Next => self.apply_nav(NavAction::Next),
            OnboardingHit::Finish => self.apply_nav(NavAction::Finish),
            OnboardingHit::OpenSettings => {
                self.pending_open_settings = true;
                self.close_with(true);
            }
            OnboardingHit::ToggleLaunchAtStartup => {
                let next = !self.store.get().general.launch_at_startup;
                match autostart::set_enabled(next) {
                    Ok(()) => {
                        let _ = self
                            .store
                            .update_patch(json!({ "general": { "launchAtStartup": next } }));
                        self.bus.emit(AppEvent::SettingsChanged);
                        self.invalidate();
                    }
                    Err(e) => {
                        crate::services::log::error(
                            "onboarding",
                            format!("Failed to update launch at startup: {e}"),
                        );
                    }
                }
            }
            OnboardingHit::ToggleDock => {
                let next = !self.store.get().dock.enabled;
                let _ = self
                    .store
                    .update_patch(json!({ "dock": { "enabled": next } }));
                self.bus.emit(AppEvent::SettingsChanged);
                self.invalidate();
            }
            OnboardingHit::LanguageEn => self.set_language(Language::En),
            OnboardingHit::LanguageId => self.set_language(Language::Id),
            OnboardingHit::NotificationAction => {
                let cur = self.store.get();
                if !cur.today.notifications {
                    let _ = self
                        .store
                        .update_patch(json!({ "today": { "notifications": true } }));
                    // Triggers ServiceRegistry sync → NotificationService::start() →
                    // UserNotificationListener::RequestAccessAsync() in the existing flow.
                    self.bus.emit(AppEvent::SettingsChanged);
                    self.invalidate();
                } else {
                    self.pending_windows_notifications = true;
                }
            }
        }
    }

    fn render(&self) {
        let cur = self.store.get();
        let lang = i18n::language_from_settings(&cur);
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
        p.fill_rr(Rect::new(0.0, 0.0, WIN_W, WIN_H), 0.0, canvas_bg);

        self.draw_hero(&p, t);

        match self.step {
            Step::Welcome => self.render_welcome(&p, t, pal),
            Step::QuickSetup => self.render_setup(&p, &cur, t, pal),
            Step::Done => self.render_done(&p, &cur, lang, t, pal),
        }
        self.render_footer(&p, t);

        unsafe {
            let _ = p.ctx.EndDraw(None, None);
            #[cfg(test)]
            crate::render::snapshot::grab(&p.ctx);
            let _ = self.gfx.swap.Present(0, DXGI_PRESENT(0));
            let _ = self.gfx.dcomp.Commit();
        }
    }

    fn draw_hero(&self, p: &Painter, t: &Strings) {
        let area = Rect::new(0.0, 0.0, WIN_W, HERO_H);
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: Rgba::hex(0x0F172A, 1.0).to_d2d(),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.45,
                    color: Rgba::hex(0x312E81, 1.0).to_d2d(),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: Rgba::hex(0x1D4ED8, 1.0).to_d2d(),
                },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    endPoint: D2D_POINT_2F {
                        x: area.w,
                        y: area.h,
                    },
                };
                if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &grad);
                }
            }
            let orb_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: Rgba::hex(0x38BDF8, 0.45).to_d2d(),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: Rgba::hex(0x38BDF8, 0.0).to_d2d(),
                },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &orb_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F {
                        x: area.w * 0.82,
                        y: area.h * 0.25,
                    },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: 180.0,
                    radiusY: 90.0,
                };
                if let Ok(rad) = p.ctx.CreateRadialGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &rad);
                }
            }
        }

        let cr = close_btn_rect();
        let (cx, cy) = (cr.x + cr.w * 0.5, cr.y + cr.h * 0.5);
        p.fill_circle(cx, cy, 6.0, D4::TRAFFIC_CLOSE);
        p.stroke_rr(cr, 6.0, Rgba::hex(0x000000, 0.24), 0.75);
        if self.hover == Some(OnboardingHit::Close) {
            let g = Rgba::hex(0x4D0000, 0.85);
            p.line(cx - 2.5, cy - 2.5, cx + 2.5, cy + 2.5, g, 1.3);
            p.line(cx - 2.5, cy + 2.5, cx + 2.5, cy - 2.5, g, 1.3);
        }

        let logo_r = Rect::new(32.0, 26.0, 42.0, 42.0);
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

        let (title, sub) = match self.step {
            Step::Welcome => (t.onboarding_step_welcome, t.onboarding_step_welcome_sub),
            Step::QuickSetup => (t.onboarding_step_setup, t.onboarding_step_setup_sub),
            Step::Done => (t.onboarding_step_done, t.onboarding_step_done_sub),
        };
        p.text(
            title,
            Rect::new(88.0, 22.0, WIN_W - 110.0, 28.0),
            &self.gfx.hero_title,
            Rgba::hex(0xFFFFFF, 0.98),
        );
        p.text(
            sub,
            Rect::new(88.0, 50.0, WIN_W - 110.0, 20.0),
            &self.gfx.hero_sub,
            Rgba::hex(0xFFFFFF, 0.82),
        );

        let start_x = WIN_W - 28.0 - 80.0;
        let y = HERO_H - 18.0;
        let active_idx = self.step.index();
        for i in 0..Step::ALL.len() {
            let active = Step::from_index(i).map(Step::index) == Some(active_idx);
            let w = if active { 24.0 } else { 16.0 };
            let x = start_x + i as f32 * 28.0 + (28.0 - w) * 0.5;
            p.fill_rr(
                Rect::new(x, y, w, 4.0),
                2.0,
                Rgba::hex(0xFFFFFF, if active { 0.95 } else { 0.35 }),
            );
        }

        p.line(
            0.0,
            HERO_H - 0.5,
            WIN_W,
            HERO_H - 0.5,
            Rgba::hex(0xFFFFFF, 0.14),
            1.0,
        );
    }

    fn render_welcome(&self, p: &Painter, t: &Strings, pal: SettingsPalette) {
        p.text(
            t.onboarding_welcome_title,
            Rect::new(28.0, 116.0, WIN_W - 56.0, 28.0),
            &p.f.title,
            pal.text_primary,
        );
        p.text(
            t.onboarding_welcome_body,
            Rect::new(28.0, 148.0, WIN_W - 56.0, 44.0),
            &self.gfx.body,
            pal.text_secondary,
        );

        let card_fill = if self.backdrop_active {
            pal.card_glass_bg
        } else {
            pal.card_bg
        };
        let cards = [
            (
                28.0,
                Rgba::hex(0x0A84FF, 1.0),
                t.onboarding_feature_island_title,
                t.onboarding_feature_island_body,
            ),
            (
                288.0,
                Rgba::hex(0x5E5CE6, 1.0),
                t.onboarding_feature_dock_title,
                t.onboarding_feature_dock_body,
            ),
        ];
        for (x, accent, title, body) in cards {
            let card = Rect::new(x, 206.0, 244.0, 132.0);
            p.fill_rr(card, 14.0, card_fill);
            p.stroke_rr(card, 14.0, pal.card_border, 1.0);
            let badge = Rect::new(card.x + 16.0, card.y + 16.0, 30.0, 30.0);
            p.fill_rr(badge, 9.0, accent);
            p.fill_circle(
                badge.x + badge.w * 0.5,
                badge.y + badge.h * 0.5,
                5.0,
                Rgba::hex(0xFFFFFF, 0.92),
            );
            p.text(
                title,
                Rect::new(card.x + 56.0, card.y + 16.0, card.w - 72.0, 30.0),
                &p.f.label_bold,
                pal.text_primary,
            );
            p.text(
                body,
                Rect::new(card.x + 16.0, card.y + 58.0, card.w - 32.0, 62.0),
                &self.gfx.small_wrap,
                pal.text_secondary,
            );
        }
    }

    fn render_setup(
        &self,
        p: &Painter,
        cur: &SettingsState,
        t: &Strings,
        pal: SettingsPalette,
    ) {
        p.text(
            t.onboarding_setup_title,
            Rect::new(28.0, 112.0, WIN_W - 56.0, 26.0),
            &p.f.title,
            pal.text_primary,
        );
        p.text(
            t.onboarding_setup_body,
            Rect::new(28.0, 140.0, WIN_W - 56.0, 18.0),
            &p.f.small,
            pal.text_dim,
        );

        let card = setup_card_rect();
        let card_fill = if self.backdrop_active {
            pal.card_glass_bg
        } else {
            pal.card_bg
        };
        p.fill_rr(card, 16.0, card_fill);
        p.stroke_rr(card, 16.0, pal.card_border, 1.0);

        let labels = [
            t.onboarding_row_launch_at_startup,
            t.onboarding_row_dock,
            t.onboarding_row_language,
            t.onboarding_row_notifications,
        ];
        for (i, label) in labels.iter().enumerate() {
            let row = setup_row_rect(i);
            let hovered = matches!(
                (i, self.hover),
                (0, Some(OnboardingHit::ToggleLaunchAtStartup))
                    | (1, Some(OnboardingHit::ToggleDock))
                    | (
                        2,
                        Some(OnboardingHit::LanguageEn | OnboardingHit::LanguageId)
                    )
                    | (3, Some(OnboardingHit::NotificationAction))
            );
            if hovered {
                p.fill_rr(
                    Rect::new(row.x + 6.0, row.y + 2.0, row.w - 12.0, row.h - 4.0),
                    10.0,
                    pal.sidebar_hover,
                );
            }
            let label_w = match i {
                2 => language_area().x - row.x - 24.0,
                3 => notif_status_rect().x - row.x - 24.0,
                _ => 280.0,
            };
            p.text(
                label,
                Rect::new(row.x + 16.0, row.y, label_w, row.h),
                &p.f.label,
                pal.text_primary,
            );
            if i + 1 < SETUP_ROWS {
                p.line(
                    row.x + 16.0,
                    row.bottom() - 0.5,
                    row.right() - 16.0,
                    row.bottom() - 0.5,
                    pal.card_divider,
                    1.0,
                );
            }
        }

        p.toggle(
            setup_toggle_rect(0),
            if cur.general.launch_at_startup { 1.0 } else { 0.0 },
            self.hover == Some(OnboardingHit::ToggleLaunchAtStartup),
        );
        p.toggle(
            setup_toggle_rect(1),
            if cur.dock.enabled { 1.0 } else { 0.0 },
            self.hover == Some(OnboardingHit::ToggleDock),
        );

        let lang = i18n::language_from_settings(cur);
        let lang_labels = [
            Language::En.label().to_string(),
            Language::Id.label().to_string(),
        ];
        let sel = match lang {
            Language::En => 0,
            Language::Id => 1,
        };
        let hover_seg = match self.hover {
            Some(OnboardingHit::LanguageEn) => Some(0),
            Some(OnboardingHit::LanguageId) => Some(1),
            _ => None,
        };
        p.segmented(language_area(), &lang_labels, Some(sel), sel as f32, hover_seg);

        let access = self.notif.as_ref().map(|n| n.access());
        let status = notification_status(cur, access);
        let (status_text, status_col) = match status {
            NotificationStatus::Off => (t.onboarding_notif_status_off, pal.text_dim),
            NotificationStatus::On => (t.onboarding_notif_status_on, pal.text_secondary),
            NotificationStatus::Allowed => (t.onboarding_notif_status_allowed, D4::TOGGLE_ON),
            NotificationStatus::Denied => (t.onboarding_notif_status_denied, L::DANGER),
        };
        p.text(
            status_text,
            notif_status_rect(),
            &p.f.small_right,
            status_col,
        );
        let btn_label = if status == NotificationStatus::Off {
            t.onboarding_notif_enable
        } else {
            t.onboarding_notif_open_settings
        };
        p.button(
            notif_btn_rect(),
            btn_label,
            self.hover == Some(OnboardingHit::NotificationAction),
            false,
            false,
        );
    }

    fn render_done(
        &self,
        p: &Painter,
        cur: &SettingsState,
        lang: Language,
        t: &Strings,
        pal: SettingsPalette,
    ) {
        p.text(
            t.onboarding_done_title,
            Rect::new(28.0, 116.0, WIN_W - 56.0, 28.0),
            &p.f.title,
            pal.text_primary,
        );
        p.text(
            t.onboarding_done_body,
            Rect::new(28.0, 148.0, WIN_W - 56.0, 40.0),
            &self.gfx.body,
            pal.text_secondary,
        );

        let card = Rect::new(28.0, 196.0, WIN_W - 56.0, 128.0);
        let card_fill = if self.backdrop_active {
            pal.card_glass_bg
        } else {
            pal.card_bg
        };
        p.fill_rr(card, 16.0, card_fill);
        p.stroke_rr(card, 16.0, pal.card_border, 1.0);

        let on = t.onboarding_value_on;
        let off = t.onboarding_value_off;
        let rows = [
            (
                t.onboarding_summary_launch,
                if cur.general.launch_at_startup { on } else { off },
            ),
            (
                t.onboarding_summary_dock,
                if cur.dock.enabled { on } else { off },
            ),
            (t.onboarding_summary_language, lang.label()),
            (
                t.onboarding_summary_notifications,
                if cur.today.notifications { on } else { off },
            ),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let y = card.y + 14.0 + i as f32 * 26.0;
            p.text(
                label,
                Rect::new(card.x + 16.0, y, 300.0, 20.0),
                &p.f.label,
                pal.text_secondary,
            );
            p.text(
                value,
                Rect::new(card.right() - 216.0, y, 200.0, 20.0),
                &p.f.label_right,
                pal.text_primary,
            );
        }
    }

    fn render_footer(&self, p: &Painter, t: &Strings) {
        p.button(
            skip_btn_rect(),
            t.onboarding_skip,
            self.hover == Some(OnboardingHit::Skip),
            false,
            false,
        );
        if self.step.is_last() {
            p.button(
                open_settings_btn_rect(),
                t.onboarding_open_settings,
                self.hover == Some(OnboardingHit::OpenSettings),
                false,
                false,
            );
        }
        if self.step != Step::Welcome {
            p.button(
                back_btn_rect(),
                t.onboarding_back,
                self.hover == Some(OnboardingHit::Back),
                false,
                false,
            );
        }
        let (rect, label, hit) = if self.step.is_last() {
            (finish_btn_rect(), t.onboarding_finish, OnboardingHit::Finish)
        } else {
            (next_btn_rect(), t.onboarding_next, OnboardingHit::Next)
        };
        p.button(rect, label, self.hover == Some(hit), true, false);
    }
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Open the onboarding window (Welcome step), or focus it if already open.
/// Pass `notif` from the overlay to show the live Windows notification listener status; Settings
/// passes `None`. Must be called outside any `APP` / `WIN` borrow.
pub fn open(
    store: Arc<SettingsStore>,
    bus: EventBus,
    notif: Option<Arc<NotificationService>>,
) -> Result<(), String> {
    let existing = HWND_RAW.with(|c| c.get());
    if existing != 0 {
        let hwnd = HWND(existing as *mut core::ffi::c_void);
        if unsafe { IsWindow(hwnd) }.as_bool() {
            WIN.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(w) = b.as_mut() {
                        w.invalidate();
                    }
                }
            });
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
        let class_name = w!("NeuxOnboardingWindow");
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
        let (w_px, h_px) = (
            (WIN_W * scale).round() as i32,
            (WIN_H * scale).round() as i32,
        );
        let work = mi.rcWork;
        let x = work.left + ((work.right - work.left) - w_px).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px).max(0) / 2;

        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            class_name,
            w!("Neux"),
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
        .map_err(|e| format!("Onboarding CreateWindowExW failed: {e}"))?;

        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_SMALL as usize),
            LPARAM(icon_small.0 as isize),
        );
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(icon_big.0 as isize),
        );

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
        let (w_px, h_px) = (
            (WIN_W * scale).round() as i32,
            (WIN_H * scale).round() as i32,
        );
        let x = work.left + ((work.right - work.left) - w_px).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px).max(0) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, w_px, h_px, SWP_NOZORDER | SWP_NOACTIVATE);

        let gfx = match OnboardingGfx::new(hwnd, w_px as u32, h_px as u32, scale) {
            Ok(g) => g,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };

        let win = OnboardingWin {
            hwnd,
            gfx,
            store,
            bus,
            notif,
            step: Step::Welcome,
            scale,
            hover: None,
            tracking: false,
            is_light_mode,
            backdrop_active,
            close_requested: false,
            pending_open_settings: false,
            pending_windows_notifications: false,
        };
        win.update_window_title();
        WIN.with(|c| *c.borrow_mut() = Some(win));
        HWND_RAW.with(|c| c.set(hwnd.0 as isize));

        let _ = SetTimer(hwnd, TIMER_POLL, POLL_MS, None);
        if cfg!(not(test)) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        let _ = InvalidateRect(hwnd, None, BOOL(0));
    }
    Ok(())
}

/// Draw every step once, calling `each(name)` after each one.
#[cfg(test)]
pub(crate) fn render_steps_for_test(mut each: impl FnMut(&str)) {
    for (step, name) in [
        (Step::Welcome, "welcome"),
        (Step::QuickSetup, "setup"),
        (Step::Done, "done"),
    ] {
        WIN.with(|c| {
            let mut win = c.borrow_mut();
            let w = win.as_mut().expect("onboarding window is open");
            w.step = step;
            w.render();
        });
        each(name);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        let _ = KillTimer(hwnd, TIMER_POLL);
        WIN.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(w) = b.as_mut() {
                    w.gfx.trim_on_close();
                }
                *b = None;
            }
        });
        HWND_RAW.with(|c| c.set(0));
        return LRESULT(0);
    }

    let mut result: Option<LRESULT> = None;
    let mut close = false;
    let mut open_settings: Option<(Arc<SettingsStore>, EventBus)> = None;
    let mut open_windows_notifications = false;

    WIN.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(w) = borrow.as_mut() else {
            return;
        };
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
                let on_close = hit_test(w.step, lx, ly) == Some(OnboardingHit::Close);
                result = Some(LRESULT(if ly >= 0.0 && ly < HERO_H && !on_close {
                    2
                } else {
                    1
                }));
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
                let next = hit_test(w.step, x as f32 / s, y as f32 / s);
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
                if w.pending_open_settings {
                    w.pending_open_settings = false;
                    open_settings = Some((Arc::clone(&w.store), w.bus.clone()));
                }
                if w.pending_windows_notifications {
                    w.pending_windows_notifications = false;
                    open_windows_notifications = true;
                }
                result = Some(LRESULT(0));
            }
            WM_KEYDOWN => {
                if wparam.0 as u16 == VK_ESCAPE.0 {
                    w.close_with(true);
                    close = true;
                }
                result = Some(LRESULT(0));
            }
            WM_CLOSE => {
                w.close_with(close_marks_done_on(msg));
                close = true;
                result = Some(LRESULT(0));
            }
            WM_TIMER if wparam.0 == TIMER_POLL => {
                if w.step == Step::QuickSetup {
                    w.invalidate();
                }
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
                    (WIN_W * ns).round() as u32,
                    (WIN_H * ns).round() as u32,
                    ns,
                );
                w.scale = ns;
                w.invalidate();
                result = Some(LRESULT(0));
            }
            _ => {}
        }
    });

    if let Some((store, bus)) = open_settings {
        let _ = crate::settings_window::open(store, bus);
    }
    if open_windows_notifications {
        let target = windows::core::HSTRING::from("ms-settings:privacy-notifications");
        unsafe {
            ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL);
        }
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
    fn step_navigation_next_back_skip_finish() {
        assert_eq!(Step::ALL.len(), 3);
        assert_eq!(Step::Welcome.index(), 0);
        assert_eq!(Step::QuickSetup.index(), 1);
        assert_eq!(Step::Done.index(), 2);
        assert_eq!(Step::from_index(0), Some(Step::Welcome));
        assert_eq!(Step::from_index(2), Some(Step::Done));
        assert_eq!(Step::from_index(3), None);
        assert!(!Step::Welcome.is_last());
        assert!(Step::Done.is_last());

        assert_eq!(Step::Welcome.next(), Some(Step::QuickSetup));
        assert_eq!(Step::QuickSetup.next(), Some(Step::Done));
        assert_eq!(Step::Done.next(), None);
        assert_eq!(Step::Welcome.back(), None);
        assert_eq!(Step::QuickSetup.back(), Some(Step::Welcome));
        assert_eq!(Step::Done.back(), Some(Step::QuickSetup));

        assert_eq!(
            navigate(Step::Welcome, NavAction::Next),
            NavOutcome::Goto(Step::QuickSetup)
        );
        assert_eq!(
            navigate(Step::QuickSetup, NavAction::Next),
            NavOutcome::Goto(Step::Done)
        );
        assert_eq!(
            navigate(Step::Done, NavAction::Next),
            NavOutcome::Close { mark_done: true }
        );
        assert_eq!(
            navigate(Step::Welcome, NavAction::Back),
            NavOutcome::NoOp
        );
        assert_eq!(
            navigate(Step::QuickSetup, NavAction::Back),
            NavOutcome::Goto(Step::Welcome)
        );
        assert_eq!(
            navigate(Step::Done, NavAction::Back),
            NavOutcome::Goto(Step::QuickSetup)
        );
        for step in Step::ALL {
            assert_eq!(
                navigate(step, NavAction::Skip),
                NavOutcome::Close { mark_done: true }
            );
            assert_eq!(
                navigate(step, NavAction::Finish),
                NavOutcome::Close { mark_done: true }
            );
        }
    }

    #[test]
    fn layout_rects_stay_inside_window_and_do_not_overlap() {
        let skip = skip_btn_rect();
        let open = open_settings_btn_rect();
        let back = back_btn_rect();
        let next = next_btn_rect();
        assert!(skip.right() < open.x);
        assert!(open.right() < back.x);
        assert!(back.right() < next.x);
        assert!(next.right() <= WIN_W);
        assert!(next.bottom() <= WIN_H);
        assert_eq!(finish_btn_rect(), next_btn_rect());

        let card = setup_card_rect();
        assert!(card.bottom() < skip.y);
        for i in 0..SETUP_ROWS {
            let row = setup_row_rect(i);
            assert!(row.bottom() <= card.bottom() + 0.01);
            assert!(row.right() <= WIN_W);
        }
        let [en, id] = language_seg_rects();
        assert!(en.right() <= id.x + 0.01);
        assert!(id.right() <= setup_row_rect(2).right());
        assert!(notif_btn_rect().right() <= setup_row_rect(3).right());
        assert!(notif_status_rect().right() < notif_btn_rect().x);
    }

    #[test]
    fn hit_test_buttons_per_step() {
        let center = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let close = center(close_btn_rect());
        let skip = center(skip_btn_rect());
        let next = center(next_btn_rect());
        let back = center(back_btn_rect());
        let open = center(open_settings_btn_rect());

        // Welcome: close, skip, next only.
        assert_eq!(
            hit_test(Step::Welcome, close.0, close.1),
            Some(OnboardingHit::Close)
        );
        assert_eq!(
            hit_test(Step::Welcome, skip.0, skip.1),
            Some(OnboardingHit::Skip)
        );
        assert_eq!(
            hit_test(Step::Welcome, next.0, next.1),
            Some(OnboardingHit::Next)
        );
        assert_eq!(hit_test(Step::Welcome, back.0, back.1), None);
        assert_eq!(hit_test(Step::Welcome, open.0, open.1), None);

        // Quick setup: navigation + interactive controls.
        assert_eq!(
            hit_test(Step::QuickSetup, close.0, close.1),
            Some(OnboardingHit::Close)
        );
        assert_eq!(
            hit_test(Step::QuickSetup, skip.0, skip.1),
            Some(OnboardingHit::Skip)
        );
        assert_eq!(
            hit_test(Step::QuickSetup, back.0, back.1),
            Some(OnboardingHit::Back)
        );
        assert_eq!(
            hit_test(Step::QuickSetup, next.0, next.1),
            Some(OnboardingHit::Next)
        );
        let row0 = center(setup_row_rect(0));
        let row1 = center(setup_row_rect(1));
        assert_eq!(
            hit_test(Step::QuickSetup, row0.0, row0.1),
            Some(OnboardingHit::ToggleLaunchAtStartup)
        );
        assert_eq!(
            hit_test(Step::QuickSetup, row1.0, row1.1),
            Some(OnboardingHit::ToggleDock)
        );
        let [en, id] = language_seg_rects();
        assert_eq!(
            hit_test(Step::QuickSetup, en.x + 10.0, en.y + 10.0),
            Some(OnboardingHit::LanguageEn)
        );
        assert_eq!(
            hit_test(Step::QuickSetup, id.x + 10.0, id.y + 10.0),
            Some(OnboardingHit::LanguageId)
        );
        let notif = center(notif_btn_rect());
        assert_eq!(
            hit_test(Step::QuickSetup, notif.0, notif.1),
            Some(OnboardingHit::NotificationAction)
        );
        // Setup controls are not active on other steps.
        assert_eq!(hit_test(Step::Welcome, row0.0, row0.1), None);
        assert_eq!(hit_test(Step::Done, row0.0, row0.1), None);

        // Done: open settings, back, finish, skip.
        assert_eq!(
            hit_test(Step::Done, open.0, open.1),
            Some(OnboardingHit::OpenSettings)
        );
        assert_eq!(
            hit_test(Step::Done, back.0, back.1),
            Some(OnboardingHit::Back)
        );
        assert_eq!(
            hit_test(Step::Done, next.0, next.1),
            Some(OnboardingHit::Finish)
        );
        assert_eq!(
            hit_test(Step::Done, skip.0, skip.1),
            Some(OnboardingHit::Skip)
        );
        assert_eq!(
            hit_test(Step::Done, close.0, close.1),
            Some(OnboardingHit::Close)
        );
    }

    #[test]
    fn window_close_message_marks_onboarding_done() {
        assert!(close_marks_done_on(WM_CLOSE));
        assert!(!close_marks_done_on(WM_DESTROY));
        assert!(!close_marks_done_on(WM_PAINT));
        assert!(!close_marks_done_on(WM_KEYDOWN));
    }

    #[test]
    fn notification_status_reflects_setting_and_access() {
        let mut s = SettingsState::default();
        assert_eq!(
            notification_status(&s, Some(ACCESS_ALLOWED)),
            NotificationStatus::Allowed
        );
        assert_eq!(
            notification_status(&s, Some(ACCESS_DENIED)),
            NotificationStatus::Denied
        );
        assert_eq!(
            notification_status(&s, Some(ACCESS_UNKNOWN)),
            NotificationStatus::On
        );
        assert_eq!(notification_status(&s, None), NotificationStatus::On);

        s.today.notifications = false;
        assert_eq!(
            notification_status(&s, Some(ACCESS_ALLOWED)),
            NotificationStatus::Off
        );
    }
}
