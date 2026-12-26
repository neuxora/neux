//! Dedicated-thread native Win32 (`WS_EX_NOREDIRECTIONBITMAP`) + `wgpu` + DirectComposition
//! live runtime for Neux Dock.
//!
//! Shares a single [`neux_glass_wgpu::GpuContext`] across all active monitor dock windows,
//! interactive Liquid Glass popups, live DWM hover preview flyouts, opt-in Alt+Tab switcher,
//! and Genie minimize warp overlays. Uses DirectComposition `PreMultiplied` alpha on
//! zero-redirection-bitmap HWNDs (zero black GDI backing box, unclipped 2-layer drop shadows,
//! magnified icons, and floating tooltips), with DirectWrite text rasterization and Apple
//! SF-Symbol vector icons.

mod actions;
mod alt_tab_input;
mod dock_items;
mod frame;
mod input;
mod lifecycle;
mod menu_bar;
mod overlays;
mod popups;
mod preview_panel;
mod widgets;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use neux_glass_wgpu::{
    render_frame_to_png, set_window_exclude_from_capture, CaptureOutcome, CaptureRect,
    DCompSurfaceHost, DesktopCapture, GenieFrame, GenieRenderer, GlassExtendedParams,
    GlassRenderer, GpuContext, SnapshotOptions, UiDrawBatch, UiQuad, UiRenderer,
};

use crate::apps::{AppClickAction, AppTracker, ForegroundApp, PidExeCache};
use crate::audio;
use crate::dnd::{DockDropEvent, DockDropRegistration, DockDropSink, DropZone};
use crate::genie::GenieAnimator;
use crate::icons::{self, IconCache, IconLoader, IconRgba};
use crate::ios_icons::{IosIconCache, IosIconKind};
use crate::layout::{
    self, BounceTracker, DockItemInput, DockItemKind, DockLayoutParams, DockLayoutResult, RectF,
};
use crate::os_actions;
use crate::popups::{
    build_detached_media_layout, build_widget_bento_layout,
    build_widget_bento_layout_scrolled, hit_test_widget_bento,
    AudioOutputDevice, CalendarEvent, NotificationItem, PopupAction, PopupHost, PopupKey,
    PopupKind, PopupTheme, PowerAction, Rect as PopupRect, SpotlightItem,
    TextAlign as PopupTextAlign, TextWeight as PopupTextWeight,
};
use crate::preview::{
    capture_window_preview_bgra, compute_flyout_layout,
    is_cursor_in_preview_corridor, DesktopBackdrop, HoverHysteresis, PreviewFlyout, PreviewFlyoutLayout, PreviewHit,
    PreviewRect, PreviewWindowInfo,
};
use crate::sf_icons::{SfIconKind, SfIconRasterizer};
use crate::shell::{self, MonitorDescriptor, ScreenRect, TaskbarShellGuard};
use crate::switcher::{SwitcherAction, SwitcherHit, WindowSwitcher};
use crate::text::{FontPreference, FontWeight, TextAlign, TextRasterizer, TextStyle};
use crate::themes;
use crate::widgets::{
    extract_ambient_palette, AmbientPalette, WeatherCondition, WidgetAction, WidgetCommand,
    WidgetRegistry,
};
use crate::win32_window::{
    current_thread_id, get_cursor_pos_px, left_button_state, post_thread_wake, pump_events,
    wait_for_events, NativeEvent, NativeMouseButton, NativeWindow,
};
use preview_panel::ActiveInDockPreview;
use crate::{DockCallbacks, DockConfig, DockEdge, DockLiveData};

pub use lifecycle::DockRuntime;

const POPUP_SHADOW_PAD_LOGICAL: f32 = 18.0;

/// Advance the spring every popup opens with. Returns whether it is still moving.
fn step_open_spring(anim: &mut f32, vel: &mut f32, dt: f32) -> bool {
    if (1.0 - *anim).abs() <= 0.002 && vel.abs() <= 0.01 {
        *anim = 1.0;
        *vel = 0.0;
        return false;
    }
    let mut rem = dt.clamp(0.0, 0.05);
    while rem > 0.0 {
        let step = rem.min(0.004);
        *vel += (320.0 * (1.0 - *anim) - 25.0 * *vel) * step;
        *anim += *vel * step;
        rem -= step;
    }
    true
}

fn diag_log_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-diag.log")
}

fn diag_log_reset() {
    let _ = std::fs::write(diag_log_path(), b"");
}

fn diag_log(msg: &str) {
    use std::io::Write;
    let ts = chrono::Local::now().format("%H:%M:%S%.3f");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(diag_log_path())
    {
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

fn excluded_from_capture(hide_from_capture: bool) -> bool {
    hide_from_capture && std::env::var("NEUX_DOCK_ALLOW_CAPTURE").as_deref() != Ok("1")
}

fn apply_capture_affinity(hwnd: isize, hide_from_capture: bool) {
    let exclude = excluded_from_capture(hide_from_capture);
    if let Err(e) = set_window_exclude_from_capture(hwnd, exclude) {
        diag_log(&format!("WDA affinity(exclude={exclude}) failed for hwnd={hwnd}: {e}"));
    }
}

/// Physical window strip geometry along one monitor edge.
#[derive(Debug, Clone, Copy)]
struct StripGeometry {
    x_px: i32,
    y_px: i32,
    width_px: u32,
    height_px: u32,
    origin_logical: [f32; 2],
}

struct MonitorSurface {
    monitor: MonitorDescriptor,
    strip: StripGeometry,
    window: NativeWindow,
    hwnd: isize,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    capture: DesktopCapture,
    glass: GlassRenderer,
    ui: UiRenderer,
    drop_sink: Arc<DockDropSink>,
    _drop_reg: Option<DockDropRegistration>,
    cursor_local_logical: Option<[f32; 2]>,
    prev_cursor_local: Option<[f32; 2]>,
    cursor_velocity: [f32; 2],
    hide_progress: f32,
    auto_hide_revealed: bool,
    auto_hide_leave_since: Option<Instant>,
    edge_dwell: Option<frame::EdgeDwell>,
    last_layout: DockLayoutResult,
    fullscreen_hidden: bool,
    was_fully_hidden: bool,
    needs_redraw: bool,
    /// Ink in use over the live backdrop behind the bar.
    over_light: Option<bool>,
}

/// Live DirectComposition Liquid Glass window hosting the active Popup panel.
/// Uses frosted `SOLID_MATTE` on `PreMultiplied` `DxgiFromVisual` with zero duplicate DXGI capture.
struct PopupWindowSurface {
    _window: NativeWindow,
    hwnd: isize,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    glass: GlassRenderer,
    ui: UiRenderer,
    kind: PopupKind,
    monitor: MonitorDescriptor,
    /// Desktop behind the popup; `None` on themes whose popups are matte.
    backdrop: Option<DesktopBackdrop>,
    /// The backdrop is bright, so lens glass carries dark ink.
    over_light: bool,
    x_px: i32,
    y_px: i32,
    width_px: u32,
    height_px: u32,
    logical_size: [f32; 2],
    opened_at: Instant,
    open_anim: f32,
    open_vel: f32,
    cursor_local_logical: Option<[f32; 2]>,
    /// What was last presented, replayed while the popup fades out.
    last_frame: Option<PopupFrame>,
}

struct PopupFrame {
    glass: neux_glass_wgpu::GlassParams,
    extra: neux_glass_wgpu::GlassExtendedParams,
    /// Further glass panels, each with the index of the batch it lies under
    panels: Vec<(usize, neux_glass_wgpu::GlassParams, neux_glass_wgpu::GlassExtendedParams)>,
    batches: Vec<UiDrawBatch>,
    pivot: [f32; 2],
}

/// Live floating, draggable DirectComposition Liquid Glass window hosting the
/// detached horizontal Media + Synced Lyrics player.
struct DetachedMediaSurface {
    window: NativeWindow,
    hwnd: isize,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    glass: GlassRenderer,
    ui: UiRenderer,
    monitor: MonitorDescriptor,
    x_px: i32,
    y_px: i32,
    width_px: u32,
    height_px: u32,
    logical_size: [f32; 2],
    /// What is behind the window now, and where and when it was captured.
    backdrop: Option<DesktopBackdrop>,
    backdrop_pos: (i32, i32),
    backdrop_at: Instant,
    over_light: bool,
    open_anim: f32,
    open_vel: f32,
    cursor_local_logical: Option<[f32; 2]>,
    dragging: bool,
    drag_moved: bool,
    drag_start_cursor_px: (i32, i32),
    drag_start_win_px: (i32, i32),
}

/// Live DirectComposition Liquid Glass window hosting the opt-in Alt+Tab Window Switcher.
struct SwitcherWindowSurface {
    _window: NativeWindow,
    hwnd: isize,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    glass: GlassRenderer,
    ui: UiRenderer,
    over_light: bool,
    scale: f32,
    width_px: u32,
    height_px: u32,
    cursor_local_logical: Option<[f32; 2]>,
}

/// Full-monitor click-through DirectComposition overlay hosting active Genie warp animations.
struct GenieWindowSurface {
    _window: NativeWindow,
    _hwnd: isize,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    genie_renderer: GenieRenderer,
    width_px: u32,
    height_px: u32,
}

/// Where a popup opens: the edge it hangs from and the item it belongs to, in logical pixels of
/// its monitor.
#[derive(Clone)]
struct PopupAt {
    edge: DockEdge,
    mon: MonitorDescriptor,
    anchor: PopupRect,
}

impl PopupAt {
    fn mon_rect(&self) -> PopupRect {
        let scale = self.mon.scale_factor.max(1.0);
        PopupRect::new(
            0.0,
            0.0,
            self.mon.bounds.width().max(320) as f32 / scale,
            self.mon.bounds.height().max(240) as f32 / scale,
        )
    }
}

struct DockApp {
    _running: Arc<AtomicBool>,
    shared_config: Arc<RwLock<DockConfig>>,
    config_dirty_flag: Arc<AtomicBool>,
    spotlight_toggle_flag: Arc<AtomicBool>,
    live_data_queue: Arc<Mutex<Vec<DockLiveData>>>,
    config: DockConfig,
    callbacks: DockCallbacks,
    gpu: Option<Arc<GpuContext>>,
    text_rasterizer: Option<TextRasterizer>,
    icon_rasterizer: Option<SfIconRasterizer>,
    surfaces: HashMap<isize, MonitorSurface>,
    menu_bars: menu_bar::MenuBars,
    popup_window: Option<PopupWindowSurface>,
    /// A dismissed popup finishing its fade-out.
    closing_popup: Option<(PopupWindowSurface, Instant)>,
    detached_media: Option<DetachedMediaSurface>,
    detached_media_open: bool,
    detached_media_pos_px: Option<(i32, i32)>,
    popup_anchor_monitor: Option<MonitorDescriptor>,
    popup_anchor_ctx: Option<(PopupRect, PopupRect)>,
    popup_dragging_left: bool,
    /// The tray icon clicked last. The panel stays open for a moment, for a double click.
    tray_click: Option<(String, Instant)>,
    widget_drag: Option<(isize, String, [f32; 2], bool)>,
    current_workspace_index: usize,
    active_preview: Option<ActiveInDockPreview>,
    preview_drawn_on: Option<isize>,
    preview_hover_target: Option<(String, isize, RectF)>,
    preview_hysteresis: HoverHysteresis,
    switcher_window: Option<SwitcherWindowSurface>,
    genie_window: Option<GenieWindowSurface>,
    pending_genie_capture: Option<(u32, u32, Vec<u8>)>,
    shell_guard: TaskbarShellGuard,
    default_file_manager: os_actions::DefaultFileManager,
    app_tracker: AppTracker,
    icon_cache: IconCache,
    /// Icons of Launchpad. All of them while it is open, the first page of them otherwise.
    launchpad_icons: HashMap<String, IconRgba>,
    icon_loader: Option<IconLoader>,
    /// Launchpad or Spotlight shows a gap where an icon is still loading.
    icons_wait: bool,
    ios_icons: IosIconCache,
    widgets: WidgetRegistry,
    media_album_art: Option<(u64, u32, u32, Vec<u8>)>,
    media_art_hash: Option<u64>,
    media_ambient_palette: AmbientPalette,
    weather_condition: WeatherCondition,
    popups: PopupHost,
    switcher: WindowSwitcher,
    switcher_monitor: Option<MonitorDescriptor>,
    switcher_shown_at: Instant,
    switcher_pid_cache: PidExeCache,
    /// Foreground history, most recent first (`EnumWindows` order puts always-on-top first).
    window_mru: Vec<isize>,
    genie: GenieAnimator,
    bounces: BounceTracker,
    start_menu_indexed: bool,
    app_index_rx: Option<mpsc::Receiver<Vec<crate::popups::launchpad::LaunchpadApp>>>,
    file_index_started: bool,
    file_index_in_flight: bool,
    last_file_index_at: Instant,
    file_index_rx: Option<mpsc::Receiver<Vec<SpotlightItem>>>,
    fallback_search_rx: Option<mpsc::Receiver<(String, Vec<SpotlightItem>)>>,
    wifi_scan_rx: Option<mpsc::Receiver<os_actions::WifiScanResult>>,
    bt_scan_rx: Option<mpsc::Receiver<Vec<os_actions::BluetoothDeviceInfo>>>,
    hotspot_state_rx: Option<mpsc::Receiver<bool>>,
    power_plan_rx: Option<mpsc::Receiver<os_actions::PowerPlanKind>>,
    recent_clipboard_items: Vec<String>,
    fallback_last_query: String,
    fallback_last_spawn: Instant,
    start_time: Instant,
    last_frame: Instant,
    last_periodic: Instant,
    last_snap_poll: Instant,
    needs_rebuild_windows: bool,
    pending_snapshot: bool,
    last_scroll_active: bool,
    last_slide_active: bool,
    last_widgets_dirty: bool,
    popup_dirty: bool,
    last_dock_photo_gif_key: u64,
    last_popup_photo_gif_key: u64,
}

#[allow(clippy::too_many_arguments)]
fn push_rasterized_text(
    gpu: &GpuContext,
    ui: &mut UiRenderer,
    rasterizer: Option<&mut TextRasterizer>,
    text: &str,
    style: &TextStyle,
    rect_px: [f32; 4],
    align: TextAlign,
    batches: &mut Vec<UiDrawBatch>,
) {
    let Some(rast) = rasterizer else {
        return;
    };
    let Some(bmp) = rast.rasterize(text, style) else {
        return;
    };
    if bmp.width == 0 || bmp.height == 0 {
        return;
    }
    if !ui.has_texture(bmp.tex_id) {
        ui.upload_texture_bgra(gpu, bmp.tex_id, bmp.width, bmp.height, &bmp.pixels_bgra);
    }
    let bw = bmp.width as f32;
    let bh = bmp.height as f32;
    let x = match align {
        TextAlign::Left => rect_px[0],
        TextAlign::Center => rect_px[0] + (rect_px[2] - bw) * 0.5,
        TextAlign::Right => rect_px[0] + rect_px[2] - bw,
    };
    let y = rect_px[1] + (rect_px[3] - bh) * 0.5;
    let quad = UiQuad::textured([x.round(), y.round()], [bw, bh], [0.0, 0.0], [1.0, 1.0], 0.0);
    batches.push(UiDrawBatch::textured(bmp.tex_id, vec![quad]));
}

#[allow(clippy::too_many_arguments)]
fn push_sf_icon_centered(
    gpu: &GpuContext,
    ui: &mut UiRenderer,
    rasterizer: Option<&mut SfIconRasterizer>,
    kind: SfIconKind,
    size_px: u32,
    color_rgba: [f32; 4],
    bounds_px: [f32; 4],
    batches: &mut Vec<UiDrawBatch>,
) {
    let Some(rast) = rasterizer else {
        return;
    };
    let Some(bmp) = rast.rasterize_f32(kind, size_px, color_rgba) else {
        return;
    };
    if !ui.has_texture(bmp.tex_id) {
        ui.upload_texture_bgra(gpu, bmp.tex_id, bmp.width, bmp.height, &bmp.pixels_bgra);
    }
    let bw = bmp.width as f32;
    let bh = bmp.height as f32;
    let x = bounds_px[0] + (bounds_px[2] - bw) * 0.5;
    let y = bounds_px[1] + (bounds_px[3] - bh) * 0.5;
    let quad = UiQuad::textured([x.round(), y.round()], [bw, bh], [0.0, 0.0], [1.0, 1.0], 0.0);
    batches.push(UiDrawBatch::textured(bmp.tex_id, vec![quad]));
}

fn ios_icon_for_weather(cond: WeatherCondition) -> IosIconKind {
    match cond {
        WeatherCondition::Clear => IosIconKind::WeatherSun,
        WeatherCondition::PartlyCloudy => IosIconKind::WeatherPartly,
        WeatherCondition::Cloudy | WeatherCondition::Fog => IosIconKind::WeatherCloud,
        WeatherCondition::Rain => IosIconKind::WeatherRain,
        WeatherCondition::Storm => IosIconKind::WeatherStorm,
        WeatherCondition::Snow => IosIconKind::WeatherSnow,
    }
}

fn hash_str_u64(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}
