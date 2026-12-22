//! Dedicated-thread native Win32 (`WS_EX_NOREDIRECTIONBITMAP`) + `wgpu` + DirectComposition
//! live runtime for Neux Dock.
//!
//! Shares a single [`neux_glass_wgpu::GpuContext`] across all active monitor dock windows,
//! interactive Liquid Glass popups, live DWM hover preview flyouts, opt-in Alt+Tab switcher,
//! and Genie minimize warp overlays. Uses DirectComposition `PreMultiplied` alpha on
//! zero-redirection-bitmap HWNDs (zero black GDI backing box, unclipped 2-layer drop shadows,
//! magnified icons, and floating tooltips), with DirectWrite text rasterization and Apple
//! SF-Symbol vector icons.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use neux_glass_wgpu::{
    glass_mode, render_frame_to_png, set_window_exclude_from_capture, CaptureOutcome, CaptureRect,
    DCompSurfaceHost, DesktopCapture, GenieFrame, GenieRenderer, GlassExtendedParams,
    GlassRenderer, GpuContext, SnapshotOptions, UiDrawBatch, UiQuad, UiRenderer,
};

use crate::apps::{AppClickAction, AppTracker};
use crate::audio;
use crate::dnd::{DockDropEvent, DockDropRegistration, DockDropSink, DropZone};
use crate::genie::GenieAnimator;
use crate::icons::{self, IconCache};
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
    capture_window_preview_bgra, compute_flyout_layout, fit_thumbnail_rect,
    is_cursor_in_preview_corridor, HoverHysteresis, PreviewFlyout, PreviewFlyoutLayout, PreviewHit,
    PreviewRect, PreviewWindowInfo,
};
use crate::sf_icons::{SfIconKind, SfIconRasterizer};
use crate::shell::{self, MonitorDescriptor, TaskbarShellGuard};
use crate::switcher::{SwitcherAction, SwitcherHit, WindowSwitcher};
use crate::text::{FontPreference, FontWeight, TextAlign, TextRasterizer, TextStyle};
use crate::themes;
use crate::widgets::{
    extract_ambient_palette, AmbientPalette, WeatherCondition, WidgetAction, WidgetCommand,
    WidgetRegistry,
};
use crate::win32_window::{
    current_thread_id, get_cursor_pos_px, post_thread_wake, pump_events, wait_for_events,
    NativeEvent, NativeMouseButton, NativeWindow,
};
use crate::{DockCallbacks, DockConfig, DockEdge, DockLiveData};

const POPUP_SHADOW_PAD_LOGICAL: f32 = 18.0;
const MEDIA_ART_TEX_NAMESPACE: u64 = 0x4D45_4441_0000_0000;
const PREVIEW_THUMB_TEX_NAMESPACE: u64 = 0x5052_5657_0000_0000;
const PREVIEW_REFRESH_INTERVAL_MS: u64 = 500;
const AUTO_HIDE_EDGE_TRIGGER_PX: i32 = 4;
const AUTO_HIDE_LEAVE_DELAY_MS: u64 = 350;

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

fn apply_capture_affinity(hwnd: isize, hide_from_capture: bool) {
    let exclude = hide_from_capture
        && std::env::var("NEUX_DOCK_ALLOW_CAPTURE").as_deref() != Ok("1");
    if let Err(e) = set_window_exclude_from_capture(hwnd, exclude) {
        diag_log(&format!("WDA affinity(exclude={exclude}) failed for hwnd={hwnd}: {e}"));
    }
}

/// Handle to the lazily-spawned Neux Dock runtime thread.
pub struct DockRuntime {
    running: Arc<AtomicBool>,
    config: Arc<RwLock<DockConfig>>,
    config_dirty: Arc<AtomicBool>,
    spotlight_toggle: Arc<AtomicBool>,
    live_data: Arc<Mutex<Vec<DockLiveData>>>,
    thread_id: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl DockRuntime {
    /// Start the Neux Dock runtime on a dedicated UI/render thread with the provided
    /// configuration and host callbacks.
    pub fn start(config: DockConfig, callbacks: DockCallbacks) -> Result<Self, String> {
        shell::install_panic_restore_hook();
        let running = Arc::new(AtomicBool::new(true));
        let shared_config = Arc::new(RwLock::new(config));
        let config_dirty = Arc::new(AtomicBool::new(true));
        let spotlight_toggle = Arc::new(AtomicBool::new(false));
        let live_data = Arc::new(Mutex::new(Vec::new()));
        let thread_id = Arc::new(AtomicU32::new(0));

        let thread_running = Arc::clone(&running);
        let thread_config = Arc::clone(&shared_config);
        let thread_config_dirty = Arc::clone(&config_dirty);
        let thread_spotlight_toggle = Arc::clone(&spotlight_toggle);
        let thread_live_data = Arc::clone(&live_data);
        let thread_tid = Arc::clone(&thread_id);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(1);

        let thread = std::thread::Builder::new()
            .name("neux-dock-runtime".to_string())
            .spawn(move || {
                run_dock_thread(
                    thread_running,
                    thread_config,
                    thread_config_dirty,
                    thread_spotlight_toggle,
                    thread_live_data,
                    thread_tid,
                    callbacks,
                    ready_tx,
                );
            })
            .map_err(|e| format!("failed to spawn neux-dock-runtime thread: {e}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(_tid)) => {}
            Ok(Err(e)) => {
                running.store(false, Ordering::SeqCst);
                let _ = thread.join();
                return Err(e);
            }
            Err(e) => {
                running.store(false, Ordering::SeqCst);
                let _ = thread.join();
                return Err(format!("neux-dock-runtime startup timed out: {e}"));
            }
        }

        Ok(Self {
            running,
            config: shared_config,
            config_dirty,
            spotlight_toggle,
            live_data,
            thread_id,
            thread: Some(thread),
        })
    }

    /// Toggle Spotlight Search popup from a global shortcut (e.g. `Ctrl+Space`).
    pub fn toggle_spotlight(&self) {
        self.spotlight_toggle.store(true, Ordering::SeqCst);
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
    }

    /// Push updated Dock settings into the running Dock runtime.
    pub fn update_config(&self, config: DockConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = config;
        }
        self.config_dirty.store(true, Ordering::SeqCst);
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
    }

    /// Push live host data (media, weather, shelf, calendar, audio devices, notifications,
    /// system telemetry) into the running Dock runtime without blocking the caller.
    pub fn update_live_data(&self, data: DockLiveData) {
        if let Ok(mut q) = self.live_data.lock() {
            if q.len() >= 16 {
                q.remove(0);
            }
            q.push(data);
        }
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
    }

    /// Read a snapshot of the active Dock configuration.
    pub fn current_config(&self) -> DockConfig {
        self.config
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Cleanly stop the Dock runtime, restore Windows taskbar & work areas, and release GPU resources.
    pub fn shutdown(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    /// Returns `true` while the Dock runtime is active.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
}

impl Drop for DockRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_dock_thread(
    running: Arc<AtomicBool>,
    shared_config: Arc<RwLock<DockConfig>>,
    config_dirty: Arc<AtomicBool>,
    spotlight_toggle: Arc<AtomicBool>,
    live_data: Arc<Mutex<Vec<DockLiveData>>>,
    thread_id: Arc<AtomicU32>,
    callbacks: DockCallbacks,
    ready_tx: mpsc::SyncSender<Result<u32, String>>,
) {
    let tid = current_thread_id();
    thread_id.store(tid, Ordering::SeqCst);
    let _ = ready_tx.send(Ok(tid));

    let initial_cfg = shared_config
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let mut app = DockApp::new(
        Arc::clone(&running),
        shared_config,
        config_dirty,
        spotlight_toggle,
        live_data,
        initial_cfg,
        callbacks,
    );

    app.reload_config_if_dirty();

    while running.load(Ordering::SeqCst) {
        for ev in pump_events() {
            app.handle_native_event(ev);
        }
        app.reload_config_if_dirty();
        app.drain_live_data();
        if app.config.enabled && !app.surfaces.is_empty() {
            app.sync_secondary_windows();
            app.tick_and_render_all();
        }
        let delay_ms = app.next_frame_delay().as_millis().clamp(1, 250) as u32;
        wait_for_events(delay_ms);
    }

    app.teardown_all();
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

fn compute_strip_geometry(mon: &MonitorDescriptor, cfg: &DockConfig) -> StripGeometry {
    let scale = mon.scale_factor.max(1.0);
    let mon_w_log = mon.bounds.width().max(320) as f32 / scale;
    let mon_h_log = mon.bounds.height().max(240) as f32 / scale;
    let max_scale = if cfg.hover_magnification {
        cfg.magnification_scale.clamp(1.0, 2.0)
    } else {
        1.0
    };
    // Generous strip depth (+185 logical px for unified in-dock PrintWindow hover previews)
    // so magnified icons, 2-layer drop shadow, hover tooltips, and preview cards never clip.
    let thickness_log = (cfg.bar_size.clamp(36.0, 96.0) * max_scale
        + cfg.floating_margin.clamp(0.0, 48.0)
        + 96.0
        + 185.0)
        .min(match cfg.edge {
            DockEdge::Bottom | DockEdge::Top => mon_h_log * 0.45,
            DockEdge::Left | DockEdge::Right => mon_w_log * 0.45,
        });

    match cfg.edge {
        DockEdge::Bottom => {
            let h_px = (thickness_log * scale).round().max(80.0) as i32;
            let y_px = mon.bounds.bottom - h_px;
            StripGeometry {
                x_px: mon.bounds.left,
                y_px,
                width_px: mon.bounds.width().max(1) as u32,
                height_px: h_px.max(1) as u32,
                origin_logical: [0.0, (y_px - mon.bounds.top) as f32 / scale],
            }
        }
        DockEdge::Top => {
            let h_px = (thickness_log * scale).round().max(80.0) as i32;
            StripGeometry {
                x_px: mon.bounds.left,
                y_px: mon.bounds.top,
                width_px: mon.bounds.width().max(1) as u32,
                height_px: h_px.max(1) as u32,
                origin_logical: [0.0, 0.0],
            }
        }
        DockEdge::Left => {
            let w_px = (thickness_log * scale).round().max(80.0) as i32;
            StripGeometry {
                x_px: mon.bounds.left,
                y_px: mon.bounds.top,
                width_px: w_px.max(1) as u32,
                height_px: mon.bounds.height().max(1) as u32,
                origin_logical: [0.0, 0.0],
            }
        }
        DockEdge::Right => {
            let w_px = (thickness_log * scale).round().max(80.0) as i32;
            let x_px = mon.bounds.right - w_px;
            StripGeometry {
                x_px,
                y_px: mon.bounds.top,
                width_px: w_px.max(1) as u32,
                height_px: mon.bounds.height().max(1) as u32,
                origin_logical: [(x_px - mon.bounds.left) as f32 / scale, 0.0],
            }
        }
    }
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
    last_layout: DockLayoutResult,
    fullscreen_hidden: bool,
    was_fully_hidden: bool,
    needs_redraw: bool,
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
    x_px: i32,
    y_px: i32,
    width_px: u32,
    height_px: u32,
    logical_size: [f32; 2],
    opened_at: Instant,
    open_anim: f32,
    open_vel: f32,
    cursor_local_logical: Option<[f32; 2]>,
}

/// Live floating, draggable DirectComposition Liquid Glass window hosting the
/// detached horizontal Media + Synced Lyrics player (`460px` wide).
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
    open_anim: f32,
    open_vel: f32,
    cursor_local_logical: Option<[f32; 2]>,
    dragging: bool,
    drag_moved: bool,
    drag_start_cursor_px: (i32, i32),
    drag_start_win_px: (i32, i32),
}

/// Active in-dock `PrintWindow` hover preview rendered directly inside the unified tall Dock window.
struct ActiveInDockPreview {
    app_id: String,
    monitor_hwnd: isize,
    anchor_rect: PreviewRect,
    layout: PreviewFlyoutLayout,
    /// Captured `PrintWindow` thumbnails keyed by source HWND: `(tex_id, w, h, bgra, needs_upload)`.
    thumbs: HashMap<isize, (u64, u32, u32, Vec<u8>, bool)>,
    last_refresh: Instant,
}

/// Live DirectComposition Liquid Glass window hosting the opt-in Alt+Tab Window Switcher.
struct SwitcherWindowSurface {
    _window: NativeWindow,
    hwnd: isize,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    glass: GlassRenderer,
    ui: UiRenderer,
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
    popup_window: Option<PopupWindowSurface>,
    detached_media: Option<DetachedMediaSurface>,
    detached_media_open: bool,
    detached_media_pos_px: Option<(i32, i32)>,
    popup_anchor_monitor: Option<MonitorDescriptor>,
    popup_anchor_ctx: Option<(PopupRect, PopupRect)>,
    popup_dragging_left: bool,
    widget_drag: Option<(isize, String, [f32; 2], bool)>,
    current_workspace_index: usize,
    active_preview: Option<ActiveInDockPreview>,
    preview_hover_target: Option<(String, isize, RectF)>,
    preview_hysteresis: HoverHysteresis,
    switcher_window: Option<SwitcherWindowSurface>,
    genie_window: Option<GenieWindowSurface>,
    pending_genie_capture: Option<(u32, u32, Vec<u8>)>,
    shell_guard: TaskbarShellGuard,
    default_file_manager: os_actions::DefaultFileManager,
    app_tracker: AppTracker,
    icon_cache: IconCache,
    ios_icons: IosIconCache,
    widgets: WidgetRegistry,
    media_album_art: Option<(u64, u32, u32, Vec<u8>)>,
    media_ambient_palette: AmbientPalette,
    weather_condition: WeatherCondition,
    popups: PopupHost,
    switcher: WindowSwitcher,
    genie: GenieAnimator,
    bounces: BounceTracker,
    start_menu_indexed: bool,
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

impl DockApp {
    fn new(
        running: Arc<AtomicBool>,
        shared_config: Arc<RwLock<DockConfig>>,
        config_dirty_flag: Arc<AtomicBool>,
        spotlight_toggle_flag: Arc<AtomicBool>,
        live_data_queue: Arc<Mutex<Vec<DockLiveData>>>,
        initial_cfg: DockConfig,
        callbacks: DockCallbacks,
    ) -> Self {
        diag_log_reset();
        diag_log("START");
        shell::install_panic_restore_hook();
        crate::tray_host::ensure_started();
        let default_file_manager = os_actions::detect_default_file_manager();
        let mut app_tracker = AppTracker::new(initial_cfg.pinned_apps.clone());
        if initial_cfg.widgets.file_shelf {
            app_tracker.set_absorbed_app_id(Some(default_file_manager.process_stem.clone()));
        }
        let _ = app_tracker.install_win_event_hooks();
        let _ = app_tracker.refresh();

        let mut text_rasterizer = TextRasterizer::new().ok();
        if let Some(tr) = text_rasterizer.as_mut() {
            let pref = FontPreference::from_setting(&initial_cfg.font_family);
            tr.set_font_preference(pref);
        }
        let icon_rasterizer = SfIconRasterizer::new().ok();

        let genie_enabled = initial_cfg.genie_minimize;

        Self {
            _running: running,
            shared_config,
            config_dirty_flag,
            spotlight_toggle_flag,
            live_data_queue,
            config: initial_cfg,
            callbacks,
            gpu: None,
            text_rasterizer,
            icon_rasterizer,
            surfaces: HashMap::new(),
            popup_window: None,
            detached_media: None,
            detached_media_open: false,
            detached_media_pos_px: None,
            popup_anchor_monitor: None,
            popup_anchor_ctx: None,
            popup_dragging_left: false,
            widget_drag: None,
            current_workspace_index: 0,
            active_preview: None,
            preview_hover_target: None,
            preview_hysteresis: HoverHysteresis::new(220, 300),
            switcher_window: None,
            genie_window: None,
            pending_genie_capture: None,
            shell_guard: TaskbarShellGuard::new(),
            default_file_manager,
            app_tracker,
            icon_cache: IconCache::new(128),
            ios_icons: IosIconCache::new(),
            widgets: WidgetRegistry::with_defaults(),
            media_album_art: None,
            media_ambient_palette: AmbientPalette::neutral_glass(),
            weather_condition: WeatherCondition::PartlyCloudy,
            popups: PopupHost::new(),
            switcher: WindowSwitcher::new(),
            genie: GenieAnimator::new(genie_enabled),
            bounces: BounceTracker::default(),
            start_menu_indexed: false,
            file_index_started: false,
            file_index_in_flight: false,
            last_file_index_at: Instant::now(),
            file_index_rx: None,
            fallback_search_rx: None,
            wifi_scan_rx: None,
            bt_scan_rx: None,
            hotspot_state_rx: None,
            power_plan_rx: None,
            recent_clipboard_items: Vec::new(),
            fallback_last_query: String::new(),
            fallback_last_spawn: Instant::now() - Duration::from_secs(1),
            start_time: Instant::now(),
            last_frame: Instant::now(),
            last_periodic: Instant::now() - Duration::from_secs(2),
            last_snap_poll: Instant::now() - Duration::from_secs(1),
            needs_rebuild_windows: true,
            pending_snapshot: false,
            last_scroll_active: false,
            last_slide_active: false,
            last_widgets_dirty: false,
            popup_dirty: true,
            last_dock_photo_gif_key: 0,
            last_popup_photo_gif_key: 0,
        }
    }

    fn teardown_all(&mut self) {
        self.preview_hysteresis.reset();
        self.active_preview = None;
        self.preview_hover_target = None;
        self.switcher.cancel();
        self.switcher_window = None;
        self.genie_window = None;
        self.popups.close_at(Instant::now());
        self.popup_window = None;
        self.detached_media_open = false;
        self.detached_media = None;
        for ms in self.surfaces.values_mut() {
            ms.capture.suspend();
            ms.glass.release_transient_textures();
            ms.ui.clear_textures();
        }
        self.surfaces.clear();
        if let Some(gpu) = &self.gpu {
            gpu.trim();
        }
        self.gpu = None;
        self.shell_guard.restore_windows_taskbar();
    }

    fn ensure_gpu(&mut self) -> Option<Arc<GpuContext>> {
        if self.gpu.is_none() {
            match GpuContext::new() {
                Ok(ctx) => self.gpu = Some(Arc::new(ctx)),
                Err(e) => {
                    eprintln!("neux-dock GpuContext init failed: {e}");
                    return None;
                }
            }
        }
        self.gpu.clone()
    }

    fn apply_indexed_start_menu_apps(&mut self, apps: Vec<crate::popups::launchpad::LaunchpadApp>) {
        let state = self.popups.state_mut();
        state.launchpad.dock_pinned_paths = self.config.pinned_apps.clone();
        state.launchpad.folders = self.config.launchpad_folders.clone();
        if let Some(saved_paths) = &self.config.launchpad_pinned {
            let mut resolved = Vec::with_capacity(saved_paths.len());
            for path in saved_paths {
                if let Some(found) = apps.iter().find(|a| a.path.eq_ignore_ascii_case(path)) {
                    resolved.push(found.clone());
                } else {
                    let name = std::path::Path::new(path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App")
                        .to_string();
                    resolved.push(crate::popups::launchpad::LaunchpadApp::new(
                        name,
                        path.clone(),
                    ));
                }
            }
            state.launchpad.pinned_apps = resolved;
        } else if state.launchpad.pinned_apps.is_empty() {
            state.launchpad.pinned_apps = apps.iter().take(18).cloned().collect();
        }
        state.spotlight.indexed_apps = apps
            .iter()
            .map(|a| SpotlightItem::app(a.name.clone(), a.path.clone()))
            .collect();
        state.launchpad.all_apps = apps;
    }

    fn ensure_start_menu_indexed(&mut self) {
        if self.start_menu_indexed {
            let lp = &mut self.popups.state_mut().launchpad;
            lp.dock_pinned_paths = self.config.pinned_apps.clone();
            lp.folders = self.config.launchpad_folders.clone();
            return;
        }
        self.start_menu_indexed = true;
        let apps = crate::popups::launchpad::index_start_menu_apps();
        self.apply_indexed_start_menu_apps(apps);
    }

    fn trigger_file_index_refresh(&mut self) {
        if self.file_index_in_flight {
            return;
        }
        self.file_index_started = true;
        self.file_index_in_flight = true;
        let (tx, rx) = mpsc::channel();
        self.file_index_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("neux-file-index".to_string())
            .spawn(move || {
                let items = crate::popups::spotlight::index_user_files_and_folders();
                let _ = tx.send(items);
            });
    }

    fn ensure_file_index_started(&mut self) {
        if self.file_index_started {
            return;
        }
        self.trigger_file_index_refresh();
    }

    fn handle_global_spotlight_toggle(&mut self) {
        if !self.spotlight_toggle_flag.swap(false, Ordering::SeqCst) {
            return;
        }
        if !self.config.enabled {
            return;
        }
        let cursor = get_cursor_pos_px().unwrap_or((0, 0));
        let target_mon = self
            .surfaces
            .values()
            .find(|s| s.monitor.bounds.contains_point(cursor.0, cursor.1))
            .or_else(|| self.surfaces.values().find(|s| s.monitor.is_primary))
            .or_else(|| self.surfaces.values().next())
            .map(|s| s.monitor.clone());
        let Some(mon) = target_mon else {
            return;
        };
        let scale = mon.scale_factor.max(1.0);
        let mon_rect = PopupRect::new(
            0.0,
            0.0,
            mon.bounds.width().max(320) as f32 / scale,
            mon.bounds.height().max(240) as f32 / scale,
        );
        let anchor = PopupRect::new(mon_rect.width * 0.5 - 24.0, 0.0, 48.0, 48.0);
        self.ensure_start_menu_indexed();
        self.ensure_file_index_started();
        self.sync_spotlight_running_windows();
        self.fallback_last_query.clear();
        self.popup_anchor_monitor = Some(mon);
        let _ = self.popups.toggle(
            PopupKind::Spotlight,
            self.config.edge,
            anchor,
            mon_rect,
            Instant::now(),
        );
        if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
            self.popups.state_mut().spotlight.recompute_results();
        }
    }

    fn sync_spotlight_running_windows(&mut self) {
        let mut wins = Vec::new();
        for grp in self.app_tracker.groups() {
            for w in &grp.windows {
                let title = if w.title.trim().is_empty() {
                    grp.display_name.clone()
                } else {
                    w.title.clone()
                };
                wins.push(crate::popups::spotlight::SpotlightRunningWindow::new(
                    w.hwnd,
                    title,
                    grp.display_name.clone(),
                ));
            }
        }
        let recent_files = collect_recent_files(8);
        let sp = &mut self.popups.state_mut().spotlight;
        sp.running_windows = wins;
        sp.clipboard_items = self.recent_clipboard_items.clone();
        sp.recent_files = recent_files;
    }

    fn poll_spotlight_indexers(&mut self) {
        self.handle_global_spotlight_toggle();
        if self.config.widgets.spotlight {
            if !self.file_index_started {
                self.ensure_file_index_started();
            } else if !self.file_index_in_flight
                && self.last_file_index_at.elapsed() >= Duration::from_secs(600)
            {
                self.trigger_file_index_refresh();
            }
        }
        if let Some(rx) = &self.file_index_rx {
            if let Ok(items) = rx.try_recv() {
                let count = items.len();
                let sp = &mut self.popups.state_mut().spotlight;
                sp.indexed_files = items;
                if !sp.query.trim().is_empty() {
                    sp.recompute_results();
                }
                self.file_index_rx = None;
                self.file_index_in_flight = false;
                self.last_file_index_at = Instant::now();
                self.popup_dirty = true;
                diag_log(&format!("SPOTLIGHT indexed {count} user files/folders"));
            }
        }
        if let Some(rx) = &self.fallback_search_rx {
            if let Ok((q, items)) = rx.try_recv() {
                self.popups.state_mut().spotlight.set_fallback_results(q, items);
                self.fallback_search_rx = None;
                self.popup_dirty = true;
            }
        }
        if let Some(rx) = &self.wifi_scan_rx {
            if let Ok(scan) = rx.try_recv() {
                let cc = &mut self.popups.state_mut().control_center;
                if let Some(ssid) = scan.connected_ssid {
                    cc.wifi_ssid = ssid;
                } else if cc.wifi_enabled {
                    cc.wifi_ssid = "Not Connected".to_string();
                }
                cc.wifi_networks = scan.networks;
                cc.wifi_needs_location_permission = scan.location_permission_required;
                cc.wifi_scanning = false;
                cc.wifi_status_message = None;
                self.wifi_scan_rx = None;
                self.popup_dirty = true;
                if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                    if let Some(prev) = self.popups.state().placement {
                        let size = self.popups.state().control_center.preferred_size();
                        self.popups.state_mut().placement = Some(
                            crate::popups::PopupPlacement::compute(
                                prev.edge,
                                prev.anchor,
                                prev.monitor,
                                size,
                                crate::popups::DEFAULT_POPUP_GAP,
                                crate::popups::DEFAULT_MONITOR_MARGIN,
                            ),
                        );
                    }
                }
            }
        }
        if let Some(rx) = &self.bt_scan_rx {
            if let Ok(devs) = rx.try_recv() {
                let cc = &mut self.popups.state_mut().control_center;
                cc.bluetooth_devices = devs;
                cc.bluetooth_scanning = false;
                self.bt_scan_rx = None;
                self.popup_dirty = true;
                if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                    if let Some(prev) = self.popups.state().placement {
                        let size = self.popups.state().control_center.preferred_size();
                        self.popups.state_mut().placement = Some(
                            crate::popups::PopupPlacement::compute(
                                prev.edge,
                                prev.anchor,
                                prev.monitor,
                                size,
                                crate::popups::DEFAULT_POPUP_GAP,
                                crate::popups::DEFAULT_MONITOR_MARGIN,
                            ),
                        );
                    }
                }
            }
        }
        if let Some(rx) = &self.hotspot_state_rx {
            if let Ok(on) = rx.try_recv() {
                self.popups.state_mut().control_center.hotspot_enabled = on;
                self.hotspot_state_rx = None;
                self.popup_dirty = true;
            }
        }
        if let Some(rx) = &self.power_plan_rx {
            if let Ok(plan) = rx.try_recv() {
                self.popups.state_mut().control_center.power_plan = plan;
                self.power_plan_rx = None;
                self.popup_dirty = true;
            }
        }
        if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
            let needs_fb = self.popups.state().spotlight.needs_fallback_search();
            let q = self.popups.state().spotlight.query.trim().to_string();
            if needs_fb
                && !q.eq_ignore_ascii_case(&self.fallback_last_query)
                && self.fallback_last_spawn.elapsed() >= Duration::from_millis(180)
            {
                self.fallback_last_query = q.clone();
                self.fallback_last_spawn = Instant::now();
                let (tx, rx) = mpsc::channel();
                self.fallback_search_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-spotlight-fb".to_string())
                    .spawn(move || {
                        let found = crate::popups::spotlight::search_fallback_drives(&q, 6, 120);
                        let _ = tx.send((q, found));
                    });
            }
        }
    }

    fn drain_live_data(&mut self) {
        let updates: Vec<DockLiveData> = if let Ok(mut q) = self.live_data_queue.lock() {
            if q.is_empty() {
                return;
            }
            std::mem::take(&mut *q)
        } else {
            return;
        };

        self.popup_dirty = true;
        for ms in self.surfaces.values_mut() {
            ms.needs_redraw = true;
        }

        for data in updates {
            self.widgets.apply_live_data(&data);

            if let Some(m) = &data.media {
                let progress = if m.duration_ms > 0 {
                    (m.position_ms as f32 / m.duration_ms as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.media.active = !m.title.trim().is_empty();
                    cc.media.title = m.title.clone();
                    cc.media.artist = m.artist.clone();
                    cc.media.playing = m.playing;
                    cc.media.progress = progress;
                }
                if let Some((w, h, rgba)) = &m.album_art_rgba {
                    if *w > 0 && *h > 0 && rgba.len() >= (*w as usize) * (*h as usize) * 4 {
                        self.media_ambient_palette = extract_ambient_palette(rgba, *w, *h);
                        let bgra = rgba_to_premul_bgra(rgba);
                        let tex_id = MEDIA_ART_TEX_NAMESPACE
                            | (hash_bytes_u64(&bgra) & 0x0000_0000_FFFF_FFFF);
                        self.media_album_art = Some((tex_id, *w, *h, bgra));
                    }
                } else if m.title.is_empty() {
                    self.media_album_art = None;
                    self.media_ambient_palette = AmbientPalette::neutral_glass();
                }
            }

            if let Some(w) = &data.weather {
                self.weather_condition = w.condition;
            }

            if let Some(events) = data.calendar_events {
                let accent = themes::parse_hex_rgba(&self.config.glass.accent_hex, 1.0);
                self.popups.state_mut().calendar.events = events
                    .into_iter()
                    .filter_map(|ev| {
                        let (y, m, d) = ev.date_ymd;
                        let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
                        Some(CalendarEvent {
                            id: ev.id,
                            title: ev.title,
                            date,
                            start_time: ev.start_time,
                            end_time: ev.end_time,
                            location: ev.location,
                            color_rgba: accent,
                        })
                    })
                    .collect();
            }

            if let Some(devices) = data.audio_devices {
                self.popups.state_mut().control_center.audio_outputs = devices
                    .into_iter()
                    .map(|d| AudioOutputDevice {
                        id: d.id,
                        name: d.name,
                        detail: None,
                        is_default: d.is_default,
                    })
                    .collect();
            }

            if let Some(notifs) = data.notifications {
                self.popups.state_mut().notifications.items = notifs
                    .into_iter()
                    .map(|n| NotificationItem {
                        id: n.id,
                        app_name: n.app_name,
                        title: n.title,
                        body: n.body,
                        timestamp_label: n.timestamp_label,
                        unread: true,
                    })
                    .collect();
            }

            if let Some(stats) = data.sys_stats {
                let cc = &mut self.popups.state_mut().control_center;
                cc.telemetry.cpu_percent = stats.cpu_pct;
                cc.telemetry.ram_used_gb = stats.ram_used_gb;
                cc.telemetry.ram_total_gb = stats.ram_total_gb;
                cc.telemetry.net_down_mbps = stats.net_down_mbps;
                cc.telemetry.net_up_mbps = stats.net_up_mbps;
                cc.telemetry.battery_percent = stats.battery_percent;
                cc.telemetry.on_ac_power = stats.on_ac_power;
            }

            if let Some(vol) = data.master_volume {
                self.popups.state_mut().control_center.master_volume = vol.clamp(0.0, 1.0);
            }
            if let Some(muted) = data.master_muted {
                self.popups.state_mut().control_center.master_muted = muted;
            }
            if let Some(clips) = data.clipboard_items {
                self.recent_clipboard_items = clips;
                self.popups.state_mut().spotlight.clipboard_items =
                    self.recent_clipboard_items.clone();
            }
            if let Some(entries) = data.settings_entries {
                let sp = &mut self.popups.state_mut().spotlight;
                sp.settings_entries = entries;
                if !sp.query.trim().is_empty() {
                    sp.recompute_results();
                }
            }
            if let Some(dnd) = data.dnd_enabled {
                self.popups.state_mut().control_center.dnd_enabled = dnd;
            }
            if let Some(profile_str) = data.scenario_profile {
                self.popups.state_mut().control_center.scenario_profile =
                    crate::popups::ScenarioProfile::from_str_lossy(&profile_str);
            }
            if let Some(name) = data.user_profile_name {
                let clean = name.trim().to_string();
                self.popups.state_mut().launchpad.user_display_name =
                    if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(avatar) = data.user_profile_avatar {
                let clean = avatar.trim().to_string();
                self.popups.state_mut().launchpad.user_avatar_path =
                    if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(path) = data.photo_gif_path {
                let clean = path.trim().to_string();
                let _ = self.widgets.dispatch_action(
                    "photo_gif",
                    &WidgetAction::Custom {
                        name: "set_media_path".to_string(),
                        payload: clean,
                    },
                );
            }
        }
    }

    fn apply_shell_policy(&mut self, monitors: &[MonitorDescriptor]) {
        if self.config.enabled && self.config.hide_windows_taskbar {
            if !self.shell_guard.is_taskbar_hidden() {
                self.shell_guard.hide_windows_taskbar();
            }
            self.shell_guard.apply_work_area_reservation(
                monitors,
                self.config.edge,
                self.config.bar_size,
                self.config.floating_margin,
                self.config.auto_hide,
            );
        } else if self.shell_guard.is_taskbar_hidden()
            || !self.shell_guard.saved_work_areas().is_empty()
        {
            self.shell_guard.restore_windows_taskbar();
        }
    }

    fn rebuild_monitor_windows(&mut self) {
        self.needs_rebuild_windows = false;
        self.surfaces.clear();
        self.popup_window = None;
        self.preview_hysteresis.reset();
        self.active_preview = None;
        self.preview_hover_target = None;
        self.switcher.cancel();
        self.switcher_window = None;
        self.genie_window = None;

        if !self.config.enabled {
            self.apply_shell_policy(&[]);
            if let Some(gpu) = &self.gpu {
                gpu.trim();
            }
            return;
        }

        let Some(gpu) = self.ensure_gpu() else {
            return;
        };

        let all_monitors = shell::enumerate_monitors();
        let target_monitors =
            shell::filter_monitors_for_mode(&all_monitors, self.config.monitors, (0, 0));

        self.apply_shell_policy(&target_monitors);

        for mon in target_monitors {
            let strip = compute_strip_geometry(&mon, &self.config);
            let window = match NativeWindow::create(
                "Neux Dock",
                strip.x_px,
                strip.y_px,
                strip.width_px,
                strip.height_px,
                true,
                true,
            ) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("neux-dock NativeWindow::create failed for {}: {e}", mon.name);
                    continue;
                }
            };

            let hwnd = window.hwnd();

            let surface_host = match unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) } {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("neux-dock create_dcomp_surface_for_hwnd failed: {e}");
                    continue;
                }
            };
            apply_capture_affinity(hwnd, self.config.hide_from_capture);
            let surface_cfg = match surface_host.configure(&gpu, strip.width_px, strip.height_px) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("neux-dock configure surface failed: {e}");
                    continue;
                }
            };
            diag_log(&format!(
                "SURFACE mon={} alpha_mode={:?} dcomp={}",
                mon.name,
                surface_cfg.alpha_mode,
                surface_host.uses_direct_composition()
            ));

            let capture = DesktopCapture::new(
                (mon.bounds.left, mon.bounds.top),
                (
                    mon.bounds.width().max(1) as u32,
                    mon.bounds.height().max(1) as u32,
                ),
            );
            let glass = GlassRenderer::new(&gpu, surface_cfg.format);
            let ui = UiRenderer::new(&gpu, surface_cfg.format);

            let drop_sink = DockDropSink::new(|_pt| (DropZone::AppsSection, 0));
            let drop_reg = DockDropRegistration::register(hwnd, Arc::clone(&drop_sink)).ok();

            window.show_no_activate();
            let empty_layout = DockLayoutResult {
                edge: self.config.edge,
                tray_rect: RectF::default(),
                corner_radius: 18.0,
                items: Vec::new(),
                dividers: Vec::new(),
                tooltip: None,
                insertion_marker: None,
            };
            self.surfaces.insert(
                hwnd,
                MonitorSurface {
                    monitor: mon,
                    strip,
                    window,
                    hwnd,
                    surface_host,
                    surface_cfg,
                    capture,
                    glass,
                    ui,
                    drop_sink,
                    _drop_reg: drop_reg,
                    cursor_local_logical: None,
                    prev_cursor_local: None,
                    cursor_velocity: [0.0, 0.0],
                    hide_progress: if self.config.auto_hide { 1.0 } else { 0.0 },
                    auto_hide_revealed: !self.config.auto_hide,
                    auto_hide_leave_since: None,
                    last_layout: empty_layout,
                    fullscreen_hidden: false,
                    was_fully_hidden: false,
                    needs_redraw: true,
                },
            );
        }
    }

    fn reload_config_if_dirty(&mut self) {
        if !self.config_dirty_flag.swap(false, Ordering::SeqCst) && !self.needs_rebuild_windows {
            return;
        }
        let next = self
            .shared_config
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        let topology_changed = next.enabled != self.config.enabled
            || next.edge != self.config.edge
            || next.monitors != self.config.monitors
            || (next.bar_size - self.config.bar_size).abs() > 0.5
            || (next.floating_margin - self.config.floating_margin).abs() > 0.5;

        let shell_changed = next.hide_windows_taskbar != self.config.hide_windows_taskbar
            || next.auto_hide != self.config.auto_hide;
        let capture_changed = next.hide_from_capture != self.config.hide_from_capture;

        self.app_tracker.set_pinned_apps(next.pinned_apps.clone());
        {
            let lp = &mut self.popups.state_mut().launchpad;
            lp.dock_pinned_paths = next.pinned_apps.clone();
            lp.folders = next.launchpad_folders.clone();
        }
        self.app_tracker.set_absorbed_app_id(if next.widgets.file_shelf {
            Some(self.default_file_manager.process_stem.clone())
        } else {
            None
        });
        self.genie.set_enabled(next.genie_minimize);
        if !next.alt_tab_switcher && self.switcher.is_visible() {
            self.switcher.cancel();
            self.switcher_window = None;
        }
        let font_pref = FontPreference::from_setting(&next.font_family);
        if let Some(tr) = self.text_rasterizer.as_mut() {
            if tr.set_font_preference(font_pref) {
                for ms in self.surfaces.values_mut() {
                    ms.ui.clear_textures();
                }
                if let Some(pw) = self.popup_window.as_mut() {
                    pw.ui.clear_textures();
                }
                if let Some(dm) = self.detached_media.as_mut() {
                    dm.ui.clear_textures();
                }
                if let Some(sw) = self.switcher_window.as_mut() {
                    sw.ui.clear_textures();
                }
            }
        }
        self.config = next;
        self.popup_dirty = true;
        for ms in self.surfaces.values_mut() {
            ms.needs_redraw = true;
        }

        if topology_changed || self.needs_rebuild_windows {
            self.rebuild_monitor_windows();
        } else {
            if shell_changed {
                let mons: Vec<MonitorDescriptor> =
                    self.surfaces.values().map(|s| s.monitor.clone()).collect();
                self.apply_shell_policy(&mons);
                for ms in self.surfaces.values_mut() {
                    if !self.config.auto_hide {
                        ms.auto_hide_revealed = true;
                        ms.auto_hide_leave_since = None;
                    }
                }
            }
            if capture_changed {
                let hide = self.config.hide_from_capture;
                for ms in self.surfaces.values() {
                    apply_capture_affinity(ms.hwnd, hide);
                }
                if let Some(pw) = &self.popup_window {
                    apply_capture_affinity(pw.hwnd, hide);
                }
                if let Some(dm) = &self.detached_media {
                    apply_capture_affinity(dm.hwnd, hide);
                }
                if let Some(sw) = &self.switcher_window {
                    apply_capture_affinity(sw.hwnd, hide);
                }
                if let Some(gw) = &self.genie_window {
                    apply_capture_affinity(gw._hwnd, hide);
                }
            }
        }
    }

    fn build_dock_items(&self) -> Vec<DockItemInput> {
        let mut items = Vec::with_capacity(24);
        let slot = (self.config.bar_size - 12.0).clamp(28.0, 80.0);

        // Section 0: Launchpad + Spotlight
        items.push(DockItemInput {
            id: "sys:launchpad".to_string(),
            label: "Launchpad".to_string(),
            kind: DockItemKind::Launchpad,
            base_main_span: slot,
            magnifiable: true,
        });
        if self.config.widgets.spotlight {
            items.push(DockItemInput {
                id: "sys:spotlight".to_string(),
                label: "Spotlight".to_string(),
                kind: DockItemKind::Spotlight,
                base_main_span: slot,
                magnifiable: true,
            });
        }

        // Section 1: Pinned + Running Apps
        for grp in self.app_tracker.groups() {
            items.push(DockItemInput {
                id: format!("app:{}", grp.app_id),
                label: grp.display_name.clone(),
                kind: DockItemKind::App {
                    app_id: grp.app_id.clone(),
                    pinned: grp.pinned,
                    running: grp.is_running(),
                    focused: grp.is_focused,
                    window_count: grp.window_count(),
                },
                base_main_span: slot,
                magnifiable: true,
            });
        }

        // Section 2: Active Modular Widgets — sorted by user widget_order, with Photo/GIF Dock bar ratio
        let mut visible_widgets: Vec<&dyn crate::widgets::DockWidget> =
            self.widgets.visible_widgets(&self.config.widgets);
        if !self.config.widget_order.is_empty() {
            let order = &self.config.widget_order;
            visible_widgets.sort_by_key(|w| {
                order
                    .iter()
                    .position(|id| id == w.id())
                    .unwrap_or(usize::MAX)
            });
        }
        let photo_aspect_ratio = self
            .widgets
            .photo_gif_frame()
            .map(|(_, pw, ph, _)| (pw.max(1) as f32 / ph.max(1) as f32).clamp(0.85, 2.2))
            .unwrap_or(1.0);
        for w in visible_widgets {
            let kind = match w.id() {
                "media" => DockItemKind::MediaPill,
                "shelf" => DockItemKind::FileShelf,
                other => DockItemKind::Widget {
                    widget_id: other.to_string(),
                },
            };
            let span = if w.id() == "photo_gif" {
                let mult = match self.config.widgets.photo_gif_aspect.as_str() {
                    "square" => 1.0,
                    "wide43" => 1.35,
                    "wide169" => 1.78,
                    _ => photo_aspect_ratio,
                };
                (slot * mult).round().max(slot)
            } else {
                slot
            };
            items.push(DockItemInput {
                id: format!("widget:{}", w.id()),
                label: w.label().to_string(),
                kind,
                base_main_span: span,
                magnifiable: true,
            });
        }

        // Section 3: Control Center + Calendar/Clock (uniform macOS squircle icons)
        items.push(DockItemInput {
            id: "sys:control_center".to_string(),
            label: "Control Center".to_string(),
            kind: DockItemKind::ControlCenter,
            base_main_span: slot,
            magnifiable: true,
        });
        let clock_str = chrono::Local::now().format("%b %d").to_string();
        items.push(DockItemInput {
            id: "sys:clock".to_string(),
            label: clock_str,
            kind: DockItemKind::Clock,
            base_main_span: slot,
            magnifiable: true,
        });

        // Locked 3-zone ordering: Left (Launchpad/Spotlight) | Center (Apps) | Right (Widgets/Control Center/Clock).
        // Within each zone, user drag order is preserved and newly opened apps always append inside the Center zone.
        sort_dock_items_by_zone(&mut items, &self.config.item_order);

        items
    }

    fn process_drop_events(&mut self) {
        let mut all_events = Vec::new();
        for ms in self.surfaces.values() {
            all_events.extend(ms.drop_sink.drain_events());
        }
        if all_events.is_empty() {
            return;
        }
        let mut pinned_changed = false;
        for ev in all_events {
            match ev {
                DockDropEvent::PinItems {
                    paths,
                    insertion_index,
                } => {
                    let mut idx = insertion_index.min(self.config.pinned_apps.len());
                    for p in paths {
                        let s = p.to_string_lossy().to_string();
                        if !self.config.pinned_apps.contains(&s) {
                            self.config.pinned_apps.insert(idx, s);
                            idx += 1;
                            pinned_changed = true;
                        }
                    }
                }
                DockDropEvent::ReorderPinned {
                    from_index,
                    to_index,
                } => {
                    if crate::dnd::reorder_vec(&mut self.config.pinned_apps, from_index, to_index) {
                        pinned_changed = true;
                    }
                }
                DockDropEvent::AddToShelf { paths } => {
                    let _ = self
                        .widgets
                        .dispatch_action("shelf", &WidgetAction::DropFiles(paths));
                }
            }
        }
        if pinned_changed {
            self.app_tracker
                .set_pinned_apps(self.config.pinned_apps.clone());
            if let Ok(mut guard) = self.shared_config.write() {
                guard.pinned_apps = self.config.pinned_apps.clone();
            }
            if let Some(cb) = &self.callbacks.on_config_changed {
                cb(self.config.clone());
            }
        }
    }

    fn poll_snapshot_trigger(&mut self) {
        if self.last_snap_poll.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.last_snap_poll = Instant::now();
        let trigger = snapshot_trigger_path();
        if trigger.exists() {
            let _ = std::fs::remove_file(&trigger);
            self.pending_snapshot = true;
        }
    }

    fn sync_secondary_windows(&mut self) {
        let Some(gpu) = self.gpu.clone() else {
            return;
        };

        // 1. Live Interactive Popup window
        if let (Some(kind), Some(placement)) = (
            self.popups.active_kind().cloned(),
            self.popups.placement(),
        ) {
            let mon = self
                .popup_anchor_monitor
                .clone()
                .or_else(|| self.surfaces.values().next().map(|s| s.monitor.clone()));
            let same_kind = self.popup_window.as_ref().is_some_and(|pw| pw.kind == kind);
            let needs_resize = self.popup_window.as_ref().is_some_and(|pw| {
                (pw.logical_size[0] - placement.rect.width).abs() > 1.0
                    || (pw.logical_size[1] - placement.rect.height).abs() > 1.0
            });
            if same_kind && needs_resize {
                if let (Some(pw), Some(mon)) = (self.popup_window.as_mut(), mon.as_ref()) {
                    let scale = mon.scale_factor.max(1.0);
                    let pad = POPUP_SHADOW_PAD_LOGICAL;
                    let win_w = ((placement.rect.width + pad * 2.0) * scale).round().max(64.0) as u32;
                    let win_h = ((placement.rect.height + pad * 2.0) * scale).round().max(64.0) as u32;
                    let win_x = mon.bounds.left + ((placement.rect.x - pad) * scale).round() as i32;
                    let win_y = mon.bounds.top + ((placement.rect.y - pad) * scale).round() as i32;
                    pw._window.set_bounds(win_x, win_y, win_w, win_h);
                    if let Ok(surface_cfg) = pw.surface_host.configure(&gpu, win_w, win_h) {
                        pw.surface_cfg = surface_cfg;
                        pw.x_px = win_x;
                        pw.y_px = win_y;
                        pw.width_px = win_w;
                        pw.height_px = win_h;
                        pw.logical_size = [placement.rect.width, placement.rect.height];
                        self.popup_dirty = true;
                    }
                }
            }
            let needs_create = !same_kind;
            if needs_create {
                self.popup_dirty = true;
                if let Some(prev_pw) = self.popup_window.take() {
                    if prev_pw.kind != kind {
                        diag_log(&format!("POPUP close kind={:?}", prev_pw.kind));
                    }
                }
                if let Some(mon) = mon {
                    let scale = mon.scale_factor.max(1.0);
                    let pad = POPUP_SHADOW_PAD_LOGICAL;
                    let win_w = ((placement.rect.width + pad * 2.0) * scale).round().max(64.0) as u32;
                    let win_h = ((placement.rect.height + pad * 2.0) * scale).round().max(64.0) as u32;
                    let win_x = mon.bounds.left + ((placement.rect.x - pad) * scale).round() as i32;
                    let win_y = mon.bounds.top + ((placement.rect.y - pad) * scale).round() as i32;

                    if let Ok(window) = NativeWindow::create(
                        "Neux Dock Popup",
                        win_x,
                        win_y,
                        win_w,
                        win_h,
                        false,
                        false,
                    ) {
                        let hwnd = window.hwnd();
                        if let Ok(surface_host) =
                            unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                        {
                            apply_capture_affinity(hwnd, self.config.hide_from_capture);
                            if let Ok(surface_cfg) = surface_host.configure(&gpu, win_w, win_h) {
                                diag_log(&format!(
                                    "POPUP open kind={:?} size={:.0}x{:.0} alpha_mode={:?}",
                                    kind,
                                    placement.rect.width,
                                    placement.rect.height,
                                    surface_cfg.alpha_mode
                                ));
                                let glass = GlassRenderer::new(&gpu, surface_cfg.format);
                                let ui = UiRenderer::new(&gpu, surface_cfg.format);
                                window.focus();
                                self.popup_window = Some(PopupWindowSurface {
                                    _window: window,
                                    hwnd,
                                    surface_host,
                                    surface_cfg,
                                    glass,
                                    ui,
                                    kind,
                                    monitor: mon,
                                    x_px: win_x,
                                    y_px: win_y,
                                    width_px: win_w,
                                    height_px: win_h,
                                    logical_size: [placement.rect.width, placement.rect.height],
                                    opened_at: Instant::now(),
                                    open_anim: if same_kind { 1.0 } else { 0.0 },
                                    open_vel: 0.0,
                                    cursor_local_logical: None,
                                });
                            }
                        }
                    }
                }
            }
        } else if let Some(prev_pw) = self.popup_window.take() {
            diag_log(&format!("POPUP close kind={:?}", prev_pw.kind));
            self.popups.trim_vram_if_needed(Some(gpu.as_ref()));
        }

        // 1b. Floating Detachable Media + Lyrics Player window (460px horizontal Lucent player)
        if self.detached_media_open {
            if let Some(model) = self.widgets.build_popup("media") {
                let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
                let layout = build_detached_media_layout(&model, &popup_theme, None);
                let desired_size = layout.draw_list.size;
                let needs_create = match &self.detached_media {
                    Some(dm) => {
                        (dm.logical_size[0] - desired_size[0]).abs() > 1.0
                            || (dm.logical_size[1] - desired_size[1]).abs() > 1.0
                    }
                    None => true,
                };
                if needs_create {
                    let prev_open_anim = self
                        .detached_media
                        .as_ref()
                        .map(|dm| dm.open_anim)
                        .unwrap_or(0.0);
                    let prev_pos = self
                        .detached_media
                        .as_ref()
                        .map(|dm| (dm.x_px, dm.y_px))
                        .or(self.detached_media_pos_px);
                    self.detached_media = None;

                    let mon = self
                        .popup_anchor_monitor
                        .clone()
                        .or_else(|| self.surfaces.values().next().map(|s| s.monitor.clone()));
                    if let Some(mon) = mon {
                        let scale = mon.scale_factor.max(1.0);
                        let pad = POPUP_SHADOW_PAD_LOGICAL;
                        let win_w = ((desired_size[0] + pad * 2.0) * scale)
                            .round()
                            .max(64.0) as u32;
                        let win_h = ((desired_size[1] + pad * 2.0) * scale)
                            .round()
                            .max(64.0) as u32;
                        let (win_x, win_y) = prev_pos.unwrap_or_else(|| {
                            let cx = mon.bounds.left + (mon.bounds.width() - win_w as i32) / 2;
                            let dock_clearance =
                                ((self.config.bar_size + self.config.floating_margin + 36.0)
                                    * scale)
                                    .round() as i32;
                            let cy = (mon.bounds.bottom - win_h as i32 - dock_clearance)
                                .max(mon.bounds.top + 24);
                            (cx, cy)
                        });
                        if let Ok(window) = NativeWindow::create(
                            "Neux Floating Media",
                            win_x,
                            win_y,
                            win_w,
                            win_h,
                            true,
                            false,
                        ) {
                            let hwnd = window.hwnd();
                            if let Ok(surface_host) =
                                unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                            {
                                apply_capture_affinity(hwnd, self.config.hide_from_capture);
                                if let Ok(surface_cfg) = surface_host.configure(&gpu, win_w, win_h)
                                {
                                    diag_log(&format!(
                                        "DETACHED_MEDIA open size={:.0}x{:.0} pos=({win_x},{win_y})",
                                        desired_size[0], desired_size[1]
                                    ));
                                    let glass = GlassRenderer::new(&gpu, surface_cfg.format);
                                    let ui = UiRenderer::new(&gpu, surface_cfg.format);
                                    self.detached_media_pos_px = Some((win_x, win_y));
                                    self.detached_media = Some(DetachedMediaSurface {
                                        window,
                                        hwnd,
                                        surface_host,
                                        surface_cfg,
                                        glass,
                                        ui,
                                        monitor: mon,
                                        x_px: win_x,
                                        y_px: win_y,
                                        width_px: win_w,
                                        height_px: win_h,
                                        logical_size: desired_size,
                                        open_anim: prev_open_anim,
                                        open_vel: 0.0,
                                        cursor_local_logical: None,
                                        dragging: false,
                                        drag_moved: false,
                                        drag_start_cursor_px: (0, 0),
                                        drag_start_win_px: (win_x, win_y),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else if self.detached_media.take().is_some() {
            diag_log("DETACHED_MEDIA close");
        }

        // 2. Unified In-Dock PrintWindow Hover Preview (rendered inside the tall Dock window)
        let now = Instant::now();
        let global_cursor = get_cursor_pos_px();
        if self.config.hover_live_previews && !self.popups.is_open() {
            let cursor_in_preview = self.active_preview.as_ref().is_some_and(|ap| {
                let Some(ms) = self.surfaces.get(&ap.monitor_hwnd) else {
                    return false;
                };
                let Some((gx, gy)) = global_cursor else {
                    return false;
                };
                let scale = ms.monitor.scale_factor.max(1.0);
                let mon_cx = (gx - ms.monitor.bounds.left) as f32 / scale;
                let mon_cy = (gy - ms.monitor.bounds.top) as f32 / scale;
                is_cursor_in_preview_corridor(
                    [mon_cx, mon_cy],
                    ap.anchor_rect,
                    ap.layout.flyout_rect,
                    self.config.edge,
                )
            });

            if let Some((app_id, _, _)) = &self.preview_hover_target {
                self.preview_hysteresis.on_hover_icon(app_id.clone(), now);
            } else if cursor_in_preview {
                self.preview_hysteresis.on_hover_flyout();
            } else {
                self.preview_hysteresis.on_leave(now);
            }

            if let Some(active_app_id) = self.preview_hysteresis.tick(now).map(|s| s.to_string()) {
                let needs_create = self
                    .active_preview
                    .as_ref()
                    .map(|ap| ap.app_id != active_app_id)
                    .unwrap_or(true);
                let needs_refresh = self
                    .active_preview
                    .as_ref()
                    .is_some_and(|ap| {
                        ap.last_refresh.elapsed() >= Duration::from_millis(PREVIEW_REFRESH_INTERVAL_MS)
                    });

                if needs_create {
                    self.active_preview = None;
                    if let Some(grp) = self
                        .app_tracker
                        .groups()
                        .iter()
                        .find(|g| g.app_id == active_app_id && !g.windows.is_empty())
                    {
                        if let Some((_, mon_hwnd, anchor_r)) = self.preview_hover_target.clone() {
                            if let Some(ms) = self.surfaces.get(&mon_hwnd) {
                                let scale = ms.monitor.scale_factor.max(1.0);
                                // Clamp flyout strictly inside the tall Dock window's logical bounds!
                                let strip_bounds = PreviewRect::new(
                                    ms.strip.origin_logical[0],
                                    ms.strip.origin_logical[1],
                                    ms.strip.width_px as f32 / scale,
                                    ms.strip.height_px as f32 / scale,
                                );
                                let anchor = PreviewRect::new(
                                    anchor_r.x, anchor_r.y, anchor_r.w, anchor_r.h,
                                );
                                let win_infos: Vec<PreviewWindowInfo> = grp
                                    .windows
                                    .iter()
                                    .map(|w| PreviewWindowInfo {
                                        hwnd: w.hwnd,
                                        title: w.title.clone(),
                                        minimized: w.is_minimized,
                                        aspect_ratio: query_window_aspect_ratio(w.hwnd),
                                    })
                                    .collect();
                                let layout = compute_flyout_layout(
                                    anchor,
                                    strip_bounds,
                                    self.config.edge,
                                    &win_infos,
                                );
                                if layout.flyout_rect.w > 1.0 && layout.flyout_rect.h > 1.0 {
                                    let mut thumbs = HashMap::new();
                                    for card in &layout.cards {
                                        if !card.minimized && card.hwnd != 0 {
                                            if let Some((tw, th, bgra)) =
                                                capture_window_preview_bgra(card.hwnd, 420, 260)
                                            {
                                                let tex_id = PREVIEW_THUMB_TEX_NAMESPACE
                                                    | ((card.hwnd as u64) & 0xFFFF_FFFF);
                                                thumbs.insert(card.hwnd, (tex_id, tw, th, bgra, true));
                                            }
                                        }
                                    }
                                    diag_log(&format!(
                                        "PREVIEW app={} cards={} thumbs={}",
                                        active_app_id,
                                        layout.cards.len(),
                                        thumbs.len()
                                    ));
                                    self.active_preview = Some(ActiveInDockPreview {
                                        app_id: active_app_id,
                                        monitor_hwnd: mon_hwnd,
                                        anchor_rect: anchor,
                                        layout,
                                        thumbs,
                                        last_refresh: now,
                                    });
                                }
                            }
                        }
                    }
                } else if needs_refresh {
                    if let Some(ap) = self.active_preview.as_mut() {
                        ap.last_refresh = now;
                        for card in &ap.layout.cards {
                            if !card.minimized && card.hwnd != 0 {
                                if let Some((tw, th, bgra)) =
                                    capture_window_preview_bgra(card.hwnd, 420, 260)
                                {
                                    let tex_id = PREVIEW_THUMB_TEX_NAMESPACE
                                        | ((card.hwnd as u64) & 0xFFFF_FFFF);
                                    ap.thumbs.insert(card.hwnd, (tex_id, tw, th, bgra, true));
                                }
                            }
                        }
                    }
                }
            } else if self.active_preview.is_some() {
                self.active_preview = None;
            }
        } else if self.active_preview.is_some() {
            self.preview_hysteresis.reset();
            self.active_preview = None;
        }

        // 3. Opt-in Alt+Tab Switcher overlay window
        if self.config.alt_tab_switcher && self.switcher.is_visible() {
            if self.switcher_window.is_none() {
                if let Some(mon) = self.surfaces.values().next().map(|s| s.monitor.clone()) {
                    let scale = mon.scale_factor.max(1.0);
                    let panel = self.switcher.layout().panel_rect;
                    if panel.w > 1.0 && panel.h > 1.0 {
                        let wx = mon.bounds.left + (panel.x * scale).round() as i32;
                        let wy = mon.bounds.top + (panel.y * scale).round() as i32;
                        let ww = (panel.w * scale).round().max(120.0) as u32;
                        let wh = (panel.h * scale).round().max(100.0) as u32;
                        if let Ok(window) = NativeWindow::create(
                            "Neux Dock Switcher",
                            wx,
                            wy,
                            ww,
                            wh,
                            false,
                            false,
                        ) {
                            let hwnd = window.hwnd();
                            if let Ok(surface_host) =
                                unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                            {
                                apply_capture_affinity(hwnd, self.config.hide_from_capture);
                                if let Ok(surface_cfg) = surface_host.configure(&gpu, ww, wh) {
                                    let glass = GlassRenderer::new(&gpu, surface_cfg.format);
                                    let ui = UiRenderer::new(&gpu, surface_cfg.format);
                                    window.focus();
                                    self.switcher.sync_dwm_thumbnails(hwnd, scale);
                                    self.switcher_window = Some(SwitcherWindowSurface {
                                        _window: window,
                                        hwnd,
                                        surface_host,
                                        surface_cfg,
                                        glass,
                                        ui,
                                        scale,
                                        width_px: ww,
                                        height_px: wh,
                                        cursor_local_logical: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else if self.switcher_window.is_some() {
            self.switcher_window = None;
        }

        // 4. Genie minimize/restore warp overlay window
        if self.config.genie_minimize && self.genie.is_animating() {
            if self.genie_window.is_none() {
                if let Some(mon) = self.surfaces.values().next().map(|s| s.monitor.clone()) {
                    let ww = mon.bounds.width().max(320) as u32;
                    let wh = mon.bounds.height().max(240) as u32;
                    if let Ok(window) = NativeWindow::create(
                        "Neux Dock Genie",
                        mon.bounds.left,
                        mon.bounds.top,
                        ww,
                        wh,
                        true,
                        true,
                    ) {
                        let hwnd = window.hwnd();
                        if let Ok(surface_host) =
                            unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                        {
                            apply_capture_affinity(hwnd, self.config.hide_from_capture);
                            if let Ok(surface_cfg) = surface_host.configure(&gpu, ww, wh) {
                                let mut genie_renderer =
                                    GenieRenderer::new(&gpu, surface_cfg.format);
                                if let Some((cw, ch, px)) = self.pending_genie_capture.take() {
                                    genie_renderer.upload_window_bgra(&gpu, cw, ch, &px);
                                } else {
                                    let sample_w = 160u32;
                                    let sample_h = 100u32;
                                    let mut px = vec![0u8; (sample_w * sample_h * 4) as usize];
                                    for chunk in px.chunks_exact_mut(4) {
                                        chunk[0] = 220;
                                        chunk[1] = 210;
                                        chunk[2] = 205;
                                        chunk[3] = 200;
                                    }
                                    genie_renderer.upload_window_bgra(&gpu, sample_w, sample_h, &px);
                                }
                                window.show_no_activate();
                                self.genie_window = Some(GenieWindowSurface {
                                    _window: window,
                                    _hwnd: hwnd,
                                    surface_host,
                                    surface_cfg,
                                    genie_renderer,
                                    width_px: ww,
                                    height_px: wh,
                                });
                            }
                        }
                    }
                }
            }
        } else if self.genie_window.is_some() {
            self.genie_window = None;
        }
    }

    fn tick_and_render_all(&mut self) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_frame = now;

        self.drain_live_data();
        self.poll_spotlight_indexers();
        self.poll_snapshot_trigger();

        // Periodic 1Hz maintenance: re-hide Windows taskbar if Explorer popped it up, check fullscreen.
        let periodic_tick = self.last_periodic.elapsed() >= Duration::from_secs(1);
        if periodic_tick {
            self.last_periodic = now;
            self.popup_dirty = true;
            self.shell_guard.enforce_windows_taskbar_hidden();
            let mut excluded_hwnds: Vec<isize> = self.surfaces.values().map(|s| s.hwnd).collect();
            if let Some(pw) = &self.popup_window {
                excluded_hwnds.push(pw.hwnd);
            }
            if let Some(dm) = &self.detached_media {
                excluded_hwnds.push(dm.hwnd);
            }
            if let Some(sw) = &self.switcher_window {
                excluded_hwnds.push(sw.hwnd);
            }
            for ms in self.surfaces.values_mut() {
                let prev_fs = ms.fullscreen_hidden;
                ms.fullscreen_hidden = shell::is_monitor_fullscreen(&ms.monitor, &excluded_hwnds);
                if prev_fs != ms.fullscreen_hidden || !ms.was_fully_hidden {
                    ms.needs_redraw = true;
                }
            }
            if let Some(gpu) = &self.gpu {
                self.popups.trim_vram_if_needed(Some(gpu.as_ref()));
            }
        }

        if self.app_tracker.is_dirty() {
            let _ = self.app_tracker.refresh();
            for ms in self.surfaces.values_mut() {
                ms.needs_redraw = true;
            }
        }
        self.process_drop_events();
        let _ = self.bounces.step(dt);
        let genie_frames = self.genie.step(dt);
        let all_hidden = !self.surfaces.is_empty()
            && self.surfaces.values().all(|s| s.was_fully_hidden)
            && self.popup_window.is_none();
        self.last_widgets_dirty = if all_hidden {
            false
        } else {
            self.widgets.tick_all(&self.config.widgets, dt)
        };
        if self.popups.active_kind().is_some() {
            self.last_scroll_active = self.popups.step_scroll(dt);
            self.last_slide_active = self.popups.step_anim(dt);
        } else {
            self.last_scroll_active = false;
            self.last_slide_active = false;
        }

        let Some(gpu) = self.gpu.clone() else {
            return;
        };

        let global_cursor_px = get_cursor_pos_px();
        let any_edge_wake = all_hidden
            && self.config.auto_hide
            && global_cursor_px.is_some_and(|(gx, gy)| {
                self.surfaces.values().any(|s| {
                    !s.fullscreen_hidden && {
                        let b = &s.monitor.bounds;
                        match self.config.edge {
                            DockEdge::Bottom => {
                                gx >= b.left
                                    && gx < b.right
                                    && gy >= b.bottom - AUTO_HIDE_EDGE_TRIGGER_PX
                                    && gy <= b.bottom
                            }
                            DockEdge::Top => {
                                gx >= b.left
                                    && gx < b.right
                                    && gy >= b.top
                                    && gy <= b.top + AUTO_HIDE_EDGE_TRIGGER_PX
                            }
                            DockEdge::Left => {
                                gy >= b.top
                                    && gy < b.bottom
                                    && gx >= b.left
                                    && gx <= b.left + AUTO_HIDE_EDGE_TRIGGER_PX
                            }
                            DockEdge::Right => {
                                gy >= b.top
                                    && gy < b.bottom
                                    && gx >= b.right - AUTO_HIDE_EDGE_TRIGGER_PX
                                    && gx <= b.right
                            }
                        }
                    }
                })
            });
        // Zero-allocation fast path when every dock surface is hidden (fullscreen or auto-hidden)
        // and no popup/switcher/genie/edge-wake is active.
        if all_hidden
            && !any_edge_wake
            && self.detached_media.is_none()
            && self.switcher_window.is_none()
            && genie_frames.is_empty()
            && !self.pending_snapshot
        {
            return;
        }

        let items = self.build_dock_items();
        let palette = themes::palette_for(self.config.glass.theme);
        let contrast = themes::contrast_tokens(self.config.glass.theme);
        let accent = themes::parse_hex_rgba(&self.config.glass.accent_hex, 0.92);
        let accent_bgra = [
            (accent[2] * 255.0).round() as u8,
            (accent[1] * 255.0).round() as u8,
            (accent[0] * 255.0).round() as u8,
            255u8,
        ];
        let fg_text = contrast.text_primary;
        let fg_icon = contrast.icon_primary;
        let elapsed_secs = self.start_time.elapsed().as_secs_f32();

        // Track currently hovered running app across all monitors for unified in-dock preview
        let mut next_preview_hover: Option<(String, isize, RectF)> = None;
        let mut snapshot_dock_done = false;
        let any_popup_or_switcher_open =
            self.popup_window.is_some() || self.switcher_window.is_some();

        for ms in self.surfaces.values_mut() {
            let mon_scale = ms.monitor.scale_factor.max(1.0);
            let ox = ms.strip.origin_logical[0];
            let oy = ms.strip.origin_logical[1];

            // Check if global cursor is over this monitor's open in-dock preview card or corridor
            let cursor_in_active_preview = self
                .active_preview
                .as_ref()
                .filter(|ap| ap.monitor_hwnd == ms.hwnd)
                .is_some_and(|ap| {
                    global_cursor_px.is_some_and(|(gx, gy)| {
                        let mon_cx = (gx - ms.monitor.bounds.left) as f32 / mon_scale;
                        let mon_cy = (gy - ms.monitor.bounds.top) as f32 / mon_scale;
                        is_cursor_in_preview_corridor(
                            [mon_cx, mon_cy],
                            ap.anchor_rect,
                            ap.layout.flyout_rect,
                            self.config.edge,
                        )
                    })
                });

            // Lucent / macOS Auto-Hide via global GetCursorPos edge polling (4px trigger zone)
            // + 350ms leave grace delay so hidden docks always wake on edge touch.
            if self.config.auto_hide && !ms.fullscreen_hidden && self.config.enabled {
                let mon_b = &ms.monitor.bounds;
                let on_edge = global_cursor_px.is_some_and(|(gx, gy)| match self.config.edge {
                    DockEdge::Bottom => {
                        gx >= mon_b.left
                            && gx < mon_b.right
                            && gy >= mon_b.bottom - AUTO_HIDE_EDGE_TRIGGER_PX
                            && gy <= mon_b.bottom
                    }
                    DockEdge::Top => {
                        gx >= mon_b.left
                            && gx < mon_b.right
                            && gy >= mon_b.top
                            && gy <= mon_b.top + AUTO_HIDE_EDGE_TRIGGER_PX
                    }
                    DockEdge::Left => {
                        gy >= mon_b.top
                            && gy < mon_b.bottom
                            && gx >= mon_b.left
                            && gx <= mon_b.left + AUTO_HIDE_EDGE_TRIGGER_PX
                    }
                    DockEdge::Right => {
                        gy >= mon_b.top
                            && gy < mon_b.bottom
                            && gx >= mon_b.right - AUTO_HIDE_EDGE_TRIGGER_PX
                            && gx <= mon_b.right
                    }
                });
                let in_dock_zone = ms.auto_hide_revealed
                    && (cursor_in_active_preview
                        || global_cursor_px.is_some_and(|(gx, gy)| {
                            let lx = (gx - ms.strip.x_px) as f32 / mon_scale;
                            let ly = (gy - ms.strip.y_px) as f32 / mon_scale;
                            let tr = ms.last_layout.tray_rect;
                            lx >= (tr.x - ox - 16.0)
                                && lx <= (tr.right() - ox + 16.0)
                                && ly >= (tr.y - oy - 24.0)
                                && ly <= (tr.bottom() - oy + 20.0)
                        }));

                if on_edge || in_dock_zone || any_popup_or_switcher_open {
                    if !ms.auto_hide_revealed {
                        diag_log("AUTO_HIDE reveal");
                    }
                    ms.auto_hide_revealed = true;
                    ms.auto_hide_leave_since = None;
                } else if ms.auto_hide_revealed {
                    let since = *ms.auto_hide_leave_since.get_or_insert(now);
                    if now.duration_since(since) >= Duration::from_millis(AUTO_HIDE_LEAVE_DELAY_MS) {
                        ms.auto_hide_revealed = false;
                        ms.auto_hide_leave_since = None;
                        ms.window.set_click_through(true);
                        diag_log("AUTO_HIDE hide");
                    }
                }
            } else {
                ms.auto_hide_revealed = !ms.fullscreen_hidden && self.config.enabled;
                ms.auto_hide_leave_since = None;
            }

            // Smooth auto-hide slide interpolation
            let target_hide = if ms.fullscreen_hidden || !self.config.enabled {
                1.0
            } else if self.config.auto_hide && !ms.auto_hide_revealed {
                1.0
            } else {
                0.0
            };
            let lerp_rate = (dt * 14.0).min(1.0);
            ms.hide_progress += (target_hide - ms.hide_progress) * lerp_rate;
            if (target_hide - ms.hide_progress).abs() < 0.002 {
                ms.hide_progress = target_hide;
            }

            // Zero-waste suspension when fully auto-hidden or fullscreen-hidden:
            // suspend DXGI Desktop Duplication, trim VRAM once, and skip layout + wgpu present.
            if ms.hide_progress >= 0.998 && target_hide >= 0.998 {
                ms.cursor_local_logical = None;
                ms.prev_cursor_local = None;
                if ms.was_fully_hidden {
                    continue;
                }
                ms.was_fully_hidden = true;
                ms.capture.suspend();
                ms.glass.release_transient_textures();
                gpu.trim();
            } else {
                ms.was_fully_hidden = false;
            }

            // Synchronize cursor_local_logical from global GetCursorPos so magnification, hover,
            // and clicks work immediately even on the first frame after WS_EX_TRANSPARENT clears.
            if !ms.fullscreen_hidden && ms.hide_progress < 0.99 {
                if let Some((gx, gy)) = global_cursor_px {
                    let lx = (gx - ms.strip.x_px) as f32 / mon_scale;
                    let ly = (gy - ms.strip.y_px) as f32 / mon_scale;
                    let strip_w_log = ms.strip.width_px as f32 / mon_scale;
                    let strip_h_log = ms.strip.height_px as f32 / mon_scale;
                    let tr = ms.last_layout.tray_rect;
                    let over_last_capsule = tr.w > 1.0
                        && lx >= (tr.x - ox - 10.0)
                        && lx <= (tr.right() - ox + 10.0)
                        && ly >= (tr.y - oy - 26.0)
                        && ly <= (tr.bottom() - oy + 10.0);
                    if (over_last_capsule || cursor_in_active_preview)
                        && lx >= 0.0
                        && lx <= strip_w_log
                        && ly >= 0.0
                        && ly <= strip_h_log
                    {
                        ms.cursor_local_logical = Some([lx, ly]);
                    } else {
                        ms.cursor_local_logical = None;
                    }
                }
            } else {
                ms.cursor_local_logical = None;
            }

            // Cursor velocity for liquid glass droplet lean
            if let (Some(cur), Some(prev)) = (ms.cursor_local_logical, ms.prev_cursor_local) {
                let vx = ((cur[0] - prev[0]) / dt).clamp(-1200.0, 1200.0);
                let vy = ((cur[1] - prev[1]) / dt).clamp(-1200.0, 1200.0);
                ms.cursor_velocity = [
                    ms.cursor_velocity[0] * 0.7 + vx * 0.3,
                    ms.cursor_velocity[1] * 0.7 + vy * 0.3,
                ];
            } else {
                ms.cursor_velocity = [ms.cursor_velocity[0] * 0.85, ms.cursor_velocity[1] * 0.85];
            }
            ms.prev_cursor_local = ms.cursor_local_logical;

            let mon_w_log = ms.monitor.bounds.width().max(320) as f32 / mon_scale;
            let mon_h_log = ms.monitor.bounds.height().max(240) as f32 / mon_scale;

            let cursor_mon_log = ms.cursor_local_logical.map(|[cx, cy]| [cx + ox, cy + oy]);

            let drag_idx = ms.drop_sink.hover_snapshot().insertion_index;
            let layout_params = DockLayoutParams {
                edge: self.config.edge,
                monitor_size_logical: [mon_w_log, mon_h_log],
                bar_size_logical: self.config.bar_size,
                floating_margin_logical: self.config.floating_margin,
                hide_progress: ms.hide_progress,
                hover_magnification: self.config.hover_magnification,
                magnification_scale: self.config.magnification_scale,
                cursor_logical: cursor_mon_log,
                drag_insertion_index: drag_idx,
            };

            let dock_layout =
                layout::compute_dock_layout(&layout_params, &items, Some(&self.bounces));
            ms.last_layout = dock_layout.clone();

            // Check if a running app is hovered for unified in-dock PrintWindow preview
            for item in &dock_layout.items {
                if item.hovered {
                    if let DockItemKind::App {
                        app_id,
                        running: true,
                        ..
                    } = &item.kind
                    {
                        next_preview_hover = Some((app_id.clone(), ms.hwnd, item.visual_rect));
                    }
                }
            }

            let local_tray = RectF::new(
                dock_layout.tray_rect.x - ox,
                dock_layout.tray_rect.y - oy,
                dock_layout.tray_rect.w,
                dock_layout.tray_rect.h,
            );

            // Lucent v3 dynamic WS_EX_TRANSPARENT click-through:
            // Interactive ONLY when cursor is over the visible dock capsule OR the open hover
            // preview card / corridor; clicks pass straight through everywhere else!
            let cursor_over_interactive = if ms.fullscreen_hidden || ms.hide_progress >= 0.99 {
                false
            } else {
                let mut min_x = local_tray.x - 6.0;
                let mut min_y = local_tray.y - 6.0;
                let mut max_x = local_tray.right() + 6.0;
                let mut max_y = local_tray.bottom() + 6.0;
                match self.config.edge {
                    DockEdge::Bottom => min_y -= 26.0,
                    DockEdge::Top => max_y += 26.0,
                    DockEdge::Left => max_x += 26.0,
                    DockEdge::Right => min_x -= 26.0,
                }
                let over_capsule = global_cursor_px.is_some_and(|(gx, gy)| {
                    let lx = (gx - ms.strip.x_px) as f32 / mon_scale;
                    let ly = (gy - ms.strip.y_px) as f32 / mon_scale;
                    lx >= min_x && lx <= max_x && ly >= min_y && ly <= max_y
                });
                over_capsule || cursor_in_active_preview
            };
            ms.window.set_click_through(!cursor_over_interactive);

            // Suspend DesktopCapture & trim VRAM whenever hidden, fullscreen, retracted, or matte.
            let should_suspend_capture = ms.fullscreen_hidden
                || !self.config.enabled
                || ms.hide_progress >= 0.99
                || palette.is_matte;

            let mut backdrop_updated = false;
            if should_suspend_capture {
                if !ms.capture.is_suspended() {
                    ms.capture.suspend();
                    ms.glass.release_transient_textures();
                    gpu.trim();
                }
            } else {
                if ms.capture.is_suspended() {
                    ms.capture.resume();
                }
                let cap_rect = CaptureRect::new(
                    ms.strip.x_px,
                    ms.strip.y_px,
                    ms.strip.width_px,
                    ms.strip.height_px,
                );
                if let Ok(CaptureOutcome::Updated) = ms.capture.capture_region(cap_rect) {
                    let (cw, ch) = ms.capture.captured_size();
                    ms.glass
                        .upload_backdrop_bgra(&gpu, cw, ch, ms.capture.pixels_bgra());
                    backdrop_updated = true;
                }
            }

            if ms.fullscreen_hidden || ms.hide_progress >= 0.99 {
                continue;
            }

            let dock_dynamic = backdrop_updated
                || ms.needs_redraw
                || ms.cursor_local_logical.is_some()
                || ms.cursor_velocity[0].abs() > 0.5
                || ms.cursor_velocity[1].abs() > 0.5
                || (ms.hide_progress > 0.002 && ms.hide_progress < 0.998)
                || !self.bounces.is_idle()
                || self.last_widgets_dirty
                || self.widget_drag.is_some()
                || self.active_preview.is_some()
                || self.pending_snapshot;
            if !dock_dynamic {
                continue;
            }
            ms.needs_redraw = false;

            let res_px = [ms.strip.width_px as f32, ms.strip.height_px as f32];
            let mut glass_params = themes::build_glass_params(
                &self.config.glass,
                res_px,
                [local_tray.x * mon_scale, local_tray.y * mon_scale],
                [local_tray.w * mon_scale, local_tray.h * mon_scale],
                dock_layout.corner_radius * mon_scale,
            );
            glass_params.time = elapsed_secs;
            glass_params.cursor_pos = ms
                .cursor_local_logical
                .map(|[cx, cy]| [cx * mon_scale, cy * mon_scale])
                .unwrap_or([-1000.0, -1000.0]);

            let extra = GlassExtendedParams {
                cursor_velocity: [
                    ms.cursor_velocity[0] * mon_scale,
                    ms.cursor_velocity[1] * mon_scale,
                ],
                mode: if palette.is_matte {
                    glass_mode::SOLID_MATTE
                } else {
                    glass_mode::LIQUID
                },
                ambient_strength: 0.14,
                sheen_strength: palette.sheen,
                ..GlassExtendedParams::default()
            };

            // Layer 0: Base solid quads (dividers, system squircle tiles, widget chrome)
            let mut base_solid_quads: Vec<UiQuad> = Vec::with_capacity(48);
            // Layer 1: Textured icons & DirectWrite text
            let mut icon_text_batches: Vec<UiDrawBatch> = Vec::with_capacity(32);
            // Layer 2: Overlay solid quads (running dots, drag insertion marker)
            let mut overlay_solid_quads: Vec<UiQuad> = Vec::with_capacity(16);

            let div_col = contrast.separator;
            for d in &dock_layout.dividers {
                base_solid_quads.push(UiQuad::solid(
                    [(d.rect.x - ox) * mon_scale, (d.rect.y - oy) * mon_scale],
                    [
                        (d.rect.w * mon_scale).max(1.0),
                        (d.rect.h * mon_scale).max(1.0),
                    ],
                    div_col,
                    0.5,
                ));
            }

            for item in &dock_layout.items {
                let vx = (item.visual_rect.x - ox) * mon_scale;
                let vy = (item.visual_rect.y - oy) * mon_scale;
                let vw = item.visual_rect.w * mon_scale;
                let vh = item.visual_rect.h * mon_scale;

                match &item.kind {
                    DockItemKind::App { app_id, .. } => {
                        // Hybrid Apple Tahoe craft: native transparent icons without per-frame cloning
                        let tex_id = hash_str_u64(app_id);
                        if !ms.ui.has_texture(tex_id) {
                            let icon = if let Some(cached) = self.icon_cache.get(app_id) {
                                Some(cached)
                            } else if let Some(grp) =
                                self.app_tracker.groups().iter().find(|g| g.app_id == *app_id)
                            {
                                let first_hwnd = grp.windows.first().map(|w| w.hwnd);
                                let extracted = icons::extract_app_icon_64(&grp.exe_path, first_hwnd)
                                    .unwrap_or_else(|| icons::generate_fallback_icon(64, accent_bgra));
                                self.icon_cache.insert(app_id.clone(), extracted.clone());
                                Some(extracted)
                            } else {
                                None
                            };
                            if let Some(icon) = icon {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    tex_id,
                                    icon.width,
                                    icon.height,
                                    &icon.pixels,
                                );
                            }
                        }
                        if ms.ui.has_texture(tex_id) {
                            let q = UiQuad::textured(
                                [vx, vy],
                                [vw, vh],
                                [0.0, 0.0],
                                [1.0, 1.0],
                                0.0,
                            );
                            icon_text_batches.push(UiDrawBatch::textured(tex_id, vec![q]));
                        }
                    }
                    DockItemKind::Launchpad => {
                        if let Some(bmp) = self.ios_icons.get(IosIconKind::Launchpad) {
                            if !ms.ui.has_texture(bmp.tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    bmp.tex_id,
                                    bmp.width,
                                    bmp.height,
                                    &bmp.pixels_bgra,
                                );
                            }
                            let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                            icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                        }
                    }
                    DockItemKind::Spotlight => {
                        if let Some(bmp) = self.ios_icons.get(IosIconKind::Spotlight) {
                            if !ms.ui.has_texture(bmp.tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    bmp.tex_id,
                                    bmp.width,
                                    bmp.height,
                                    &bmp.pixels_bgra,
                                );
                            }
                            let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                            icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                        }
                    }
                    DockItemKind::ControlCenter => {
                        if let Some(bmp) = self.ios_icons.get(IosIconKind::ControlCenter) {
                            if !ms.ui.has_texture(bmp.tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    bmp.tex_id,
                                    bmp.width,
                                    bmp.height,
                                    &bmp.pixels_bgra,
                                );
                            }
                            let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                            icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                        }
                    }
                    DockItemKind::Clock => {
                        // Authentic macOS Sequoia Calendar squircle icon (white body + crimson month header + bold day)
                        let pad_in = (vw * 0.07).max(2.0);
                        let ix = vx + pad_in;
                        let iy = vy + pad_in;
                        let isz = (vw.min(vh) - pad_in * 2.0).max(20.0);
                        let sq_rad = (isz * 0.22).clamp(6.0, 16.0);
                        let header_h = (isz * 0.30).round();
                        base_solid_quads.push(UiQuad::solid(
                            [ix, iy],
                            [isz, isz],
                            [0.97, 0.97, 0.98, 0.98],
                            sq_rad,
                        ));
                        base_solid_quads.push(UiQuad::solid(
                            [ix, iy],
                            [isz, header_h],
                            [0.92, 0.24, 0.22, 1.0],
                            sq_rad * 0.65,
                        ));
                        let now = chrono::Local::now();
                        let mon_str = now.format("%b").to_string().to_uppercase();
                        let day_str = now.format("%d").to_string();
                        let mon_style = TextStyle::new((isz * 0.19).clamp(7.5, 13.0))
                            .weight(FontWeight::Bold)
                            .align(TextAlign::Center)
                            .color([1.0, 1.0, 1.0, 0.98])
                            .max_size(isz, header_h)
                            .ellipsis(false);
                        push_rasterized_text(
                            &gpu,
                            &mut ms.ui,
                            self.text_rasterizer.as_mut(),
                            &mon_str,
                            &mon_style,
                            [ix, iy + 0.5, isz, header_h],
                            TextAlign::Center,
                            &mut icon_text_batches,
                        );
                        let day_h = (isz - header_h).max(12.0);
                        let day_style = TextStyle::new((isz * 0.44).clamp(13.0, 28.0))
                            .weight(FontWeight::Bold)
                            .align(TextAlign::Center)
                            .color([0.11, 0.12, 0.14, 0.98])
                            .max_size(isz, day_h)
                            .tabular(true)
                            .ellipsis(false);
                        push_rasterized_text(
                            &gpu,
                            &mut ms.ui,
                            self.text_rasterizer.as_mut(),
                            &day_str,
                            &day_style,
                            [ix, iy + header_h - 1.0, isz, day_h],
                            TextAlign::Center,
                            &mut icon_text_batches,
                        );
                    }
                    DockItemKind::MediaPill
                    | DockItemKind::FileShelf
                    | DockItemKind::Widget { .. } => {
                        let wid = match &item.kind {
                            DockItemKind::MediaPill => "media",
                            DockItemKind::FileShelf => "shelf",
                            DockItemKind::Widget { widget_id } => widget_id.as_str(),
                            _ => "",
                        };
                        if wid == "media" {
                            if let Some((tex_id, aw, ah, bgra)) = &self.media_album_art {
                                if !ms.ui.has_texture(*tex_id) {
                                    ms.ui.upload_texture_bgra(&gpu, *tex_id, *aw, *ah, bgra);
                                }
                                let pad_in = (vw * 0.07).max(2.0);
                                let isz = (vw.min(vh) - pad_in * 2.0).max(20.0);
                                let q = UiQuad::textured(
                                    [vx + pad_in, vy + pad_in],
                                    [isz, isz],
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    (isz * 0.22).clamp(6.0, 16.0),
                                );
                                icon_text_batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
                            } else if let Some(bmp) = self.ios_icons.get(IosIconKind::Media) {
                                if !ms.ui.has_texture(bmp.tex_id) {
                                    ms.ui.upload_texture_bgra(
                                        &gpu,
                                        bmp.tex_id,
                                        bmp.width,
                                        bmp.height,
                                        &bmp.pixels_bgra,
                                    );
                                }
                                let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                                icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                            }
                        } else if wid == "photo_gif" {
                            if let Some((frame_key, pw, ph, bgra)) = self.widgets.photo_gif_frame() {
                                const DOCK_PHOTO_SLOT: u64 = crate::widgets::PHOTO_GIF_TEX_NAMESPACE;
                                if self.last_dock_photo_gif_key != frame_key || !ms.ui.has_texture(DOCK_PHOTO_SLOT) {
                                    ms.ui.upload_texture_bgra(&gpu, DOCK_PHOTO_SLOT, pw, ph, bgra);
                                    self.last_dock_photo_gif_key = frame_key;
                                }
                                let pad_in = (vh * 0.06).max(2.0);
                                let tw = (vw - pad_in * 2.0).max(20.0);
                                let th = (vh - pad_in * 2.0).max(20.0);
                                // Center-crop (aspect-cover) UV so Photo/GIF never stretches on the Dock bar
                                let img_aspect = (pw.max(1) as f32) / (ph.max(1) as f32);
                                let tile_aspect = tw / th;
                                let (uv_min, uv_max) = if img_aspect > tile_aspect {
                                    let keep = (tile_aspect / img_aspect).clamp(0.1, 1.0);
                                    let u0 = (1.0 - keep) * 0.5;
                                    ([u0, 0.0], [1.0 - u0, 1.0])
                                } else {
                                    let keep = (img_aspect / tile_aspect).clamp(0.1, 1.0);
                                    let v0 = (1.0 - keep) * 0.5;
                                    ([0.0, v0], [1.0, 1.0 - v0])
                                };
                                let q = UiQuad::textured(
                                    [vx + pad_in, vy + pad_in],
                                    [tw, th],
                                    uv_min,
                                    uv_max,
                                    (th * 0.22).clamp(6.0, 14.0),
                                );
                                icon_text_batches.push(UiDrawBatch::textured(DOCK_PHOTO_SLOT, vec![q]));
                            } else if let Some(bmp) = self.ios_icons.get(IosIconKind::AskNeux) {
                                if !ms.ui.has_texture(bmp.tex_id) {
                                    ms.ui.upload_texture_bgra(
                                        &gpu,
                                        bmp.tex_id,
                                        bmp.width,
                                        bmp.height,
                                        &bmp.pixels_bgra,
                                    );
                                }
                                let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                                icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                            }
                        } else {
                            let ios_kind = match wid {
                                "shelf" => IosIconKind::Shelf,
                                "weather" => ios_icon_for_weather(self.weather_condition),
                                "sys_pulse" => IosIconKind::SysPulse,
                                "clipboard" => IosIconKind::Clipboard,
                                "prayer" => IosIconKind::Prayer,
                                "games" => IosIconKind::Games,
                                "workspaces" | "workspace" => IosIconKind::Workspaces,
                                "tray_apps" => IosIconKind::ControlCenter,
                                "developer" => IosIconKind::Dev,
                                "revenue" => IosIconKind::Revenue,
                                "social" => IosIconKind::Social,
                                "automations" => IosIconKind::Automations,
                                _ => IosIconKind::AskNeux,
                            };
                            if let Some(bmp) = self.ios_icons.get(ios_kind) {
                                if !ms.ui.has_texture(bmp.tex_id) {
                                    ms.ui.upload_texture_bgra(
                                        &gpu,
                                        bmp.tex_id,
                                        bmp.width,
                                        bmp.height,
                                        &bmp.pixels_bgra,
                                    );
                                }
                                let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                                icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                            }
                        }
                    }
                }

                if let Some(dot) = &item.running_dot {
                    let dot_col = if dot.focused {
                        accent
                    } else {
                        contrast.indicator_dot
                    };
                    overlay_solid_quads.push(
                        UiQuad::circle(
                            [
                                (dot.center[0] - ox) * mon_scale,
                                (dot.center[1] - oy) * mon_scale,
                            ],
                            (dot.radius * 2.0 * mon_scale).max(3.5),
                            dot_col,
                        )
                        .with_glow(dot.glow_strength),
                    );
                } else if matches!(item.kind, DockItemKind::FileShelf)
                    && self.app_tracker.is_absorbed_running()
                {
                    let dot_r = 2.4 * mon_scale;
                    overlay_solid_quads.push(UiQuad::circle(
                        [vx + vw * 0.5, vy + vh + 3.5 * mon_scale],
                        dot_r * 2.0,
                        contrast.indicator_dot,
                    ));
                }
            }

            if let Some(ins) = &dock_layout.insertion_marker {
                overlay_solid_quads.push(
                    UiQuad::solid(
                        [(ins.x - ox) * mon_scale, (ins.y - oy) * mon_scale],
                        [
                            (ins.w * mon_scale).max(2.0),
                            (ins.h * mon_scale).max(2.0),
                        ],
                        accent,
                        2.0 * mon_scale,
                    )
                    .with_glow(0.75),
                );
            }

            // Floating hover tooltips above dock items are intentionally disabled for a clean bar.

            // Layer 4: Unified In-Dock Liquid Glass PrintWindow Hover Preview Card
            let mut preview_solid_quads: Vec<UiQuad> = Vec::new();
            let mut preview_batches: Vec<UiDrawBatch> = Vec::new();
            if let Some(ap) = self
                .active_preview
                .as_mut()
                .filter(|ap| ap.monitor_hwnd == ms.hwnd)
            {
                let fr = ap.layout.flyout_rect;
                let fx = (fr.x - ox) * mon_scale;
                let fy = (fr.y - oy) * mon_scale;
                let fw = fr.w * mon_scale;
                let fh = fr.h * mon_scale;
                let rad = 16.0 * mon_scale;

                // Soft 2-layer elevation shadow behind the floating preview card
                preview_solid_quads.push(UiQuad::solid(
                    [fx - 4.0 * mon_scale, fy + 6.0 * mon_scale],
                    [fw + 8.0 * mon_scale, fh + 8.0 * mon_scale],
                    [0.0, 0.0, 0.0, 0.24],
                    rad + 4.0 * mon_scale,
                ));
                preview_solid_quads.push(UiQuad::solid(
                    [fx - 1.0 * mon_scale, fy + 2.0 * mon_scale],
                    [fw + 2.0 * mon_scale, fh + 2.0 * mon_scale],
                    [0.0, 0.0, 0.0, 0.30],
                    rad + 1.0 * mon_scale,
                ));

                // Frosted Liquid Glass flyout container with top specular rim
                let container_bg = [
                    palette.tint[0] * 0.55 + 0.06,
                    palette.tint[1] * 0.55 + 0.07,
                    palette.tint[2] * 0.55 + 0.10,
                    0.90,
                ];
                preview_solid_quads.push(
                    UiQuad::solid([fx, fy], [fw, fh], container_bg, rad)
                        .with_glossy_sheen()
                        .with_border(1.0 * mon_scale, [1.0, 1.0, 1.0, 0.24]),
                );

                let hovered_hit = cursor_mon_log
                    .and_then(|[mx, my]| crate::preview::hit_test(&ap.layout, mx, my));
                let cached_app_icon = self.icon_cache.get(&ap.app_id);

                for (idx, card) in ap.layout.cards.iter().enumerate() {
                    let cx = (card.card_rect.x - ox) * mon_scale;
                    let cy = (card.card_rect.y - oy) * mon_scale;
                    let cw = card.card_rect.w * mon_scale;
                    let ch = card.card_rect.h * mon_scale;
                    let card_hovered = matches!(
                        hovered_hit,
                        Some(PreviewHit::Card(i) | PreviewHit::Close(i)) if i == idx
                    );
                    let close_hovered = matches!(hovered_hit, Some(PreviewHit::Close(i)) if i == idx);

                    preview_solid_quads.push(
                        UiQuad::solid(
                            [cx, cy],
                            [cw, ch],
                            if card_hovered {
                                [1.0, 1.0, 1.0, 0.14]
                            } else {
                                [1.0, 1.0, 1.0, 0.07]
                            },
                            10.0 * mon_scale,
                        )
                        .with_border(
                            1.0 * mon_scale,
                            if card_hovered {
                                [1.0, 1.0, 1.0, 0.34]
                            } else {
                                [1.0, 1.0, 1.0, 0.16]
                            },
                        ),
                    );

                    // Thumbnail area: crisp PrintWindow capture or minimized 128px app icon placeholder
                    let rx = (card.thumb_rect.x - ox) * mon_scale;
                    let ry = (card.thumb_rect.y - oy) * mon_scale;
                    let rw = card.thumb_rect.w * mon_scale;
                    let rh = card.thumb_rect.h * mon_scale;

                    if let Some((tex_id, tw, th, bgra, needs_upload)) = ap.thumbs.get_mut(&card.hwnd)
                    {
                        if *needs_upload || !ms.ui.has_texture(*tex_id) {
                            ms.ui.upload_texture_bgra(&gpu, *tex_id, *tw, *th, bgra);
                            *needs_upload = false;
                        }
                        let fitted = fit_thumbnail_rect(
                            PreviewRect::new(rx, ry, rw, rh),
                            *tw as f32,
                            *th as f32,
                        );
                        preview_batches.push(UiDrawBatch::textured(
                            *tex_id,
                            vec![UiQuad::textured(
                                [fitted.x, fitted.y],
                                [fitted.w, fitted.h],
                                [0.0, 0.0],
                                [1.0, 1.0],
                                7.0 * mon_scale,
                            )],
                        ));
                    } else {
                        preview_solid_quads.push(
                            UiQuad::solid(
                                [rx, ry],
                                [rw, rh],
                                [0.06, 0.08, 0.12, 0.38],
                                8.0 * mon_scale,
                            )
                            .with_border(1.0 * mon_scale, [1.0, 1.0, 1.0, 0.12]),
                        );
                        if let Some(icon) = &cached_app_icon {
                            let tex_id = hash_str_u64(&ap.app_id);
                            if !ms.ui.has_texture(tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    tex_id,
                                    icon.width,
                                    icon.height,
                                    &icon.pixels,
                                );
                            }
                            let icon_sz = (rw.min(rh) * 0.44).clamp(28.0, 56.0 * mon_scale);
                            let ix = rx + (rw - icon_sz) * 0.5;
                            let iy = ry + (rh - icon_sz) * 0.40;
                            preview_batches.push(UiDrawBatch::textured(
                                tex_id,
                                vec![UiQuad::textured(
                                    [ix, iy],
                                    [icon_sz, icon_sz],
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    8.0 * mon_scale,
                                )],
                            ));
                        }
                        let status_label = if card.minimized {
                            "Minimized"
                        } else {
                            "Window"
                        };
                        let min_style = TextStyle::new(10.5 * mon_scale)
                            .weight(FontWeight::Medium)
                            .align(TextAlign::Center)
                            .color([fg_text[0], fg_text[1], fg_text[2], 0.72])
                            .max_size((rw - 8.0).max(20.0), 18.0 * mon_scale);
                        push_rasterized_text(
                            &gpu,
                            &mut ms.ui,
                            self.text_rasterizer.as_mut(),
                            status_label,
                            &min_style,
                            [
                                rx + 4.0,
                                ry + rh - 22.0 * mon_scale,
                                (rw - 8.0).max(20.0),
                                18.0 * mon_scale,
                            ],
                            TextAlign::Center,
                            &mut preview_batches,
                        );
                    }

                    // Close X button (red highlight on hover)
                    let clx = (card.close_rect.x - ox) * mon_scale;
                    let cly = (card.close_rect.y - oy) * mon_scale;
                    let clw = card.close_rect.w * mon_scale;
                    let clh = card.close_rect.h * mon_scale;
                    preview_solid_quads.push(UiQuad::solid(
                        [clx, cly],
                        [clw, clh],
                        if close_hovered {
                            [0.95, 0.28, 0.28, 0.94]
                        } else {
                            [1.0, 0.34, 0.34, 0.26]
                        },
                        clw * 0.5,
                    ));
                    push_sf_icon_centered(
                        &gpu,
                        &mut ms.ui,
                        self.icon_rasterizer.as_mut(),
                        SfIconKind::CloseX,
                        (clw * 0.6).round().clamp(12.0, 24.0) as u32,
                        if close_hovered {
                            [1.0, 1.0, 1.0, 1.0]
                        } else {
                            fg_icon
                        },
                        [clx, cly, clw, clh],
                        &mut preview_batches,
                    );

                    // Window title
                    let tx = (card.title_rect.x - ox) * mon_scale;
                    let ty = (card.title_rect.y - oy) * mon_scale;
                    let tw = (card.title_rect.w * mon_scale).max(20.0);
                    let th = (card.title_rect.h * mon_scale).max(14.0);
                    let title_style = TextStyle::new(11.5 * mon_scale)
                        .weight(FontWeight::Medium)
                        .align(TextAlign::Left)
                        .color(fg_text)
                        .max_size(tw, th)
                        .ellipsis(true);
                    push_rasterized_text(
                        &gpu,
                        &mut ms.ui,
                        self.text_rasterizer.as_mut(),
                        &card.title,
                        &title_style,
                        [tx, ty, tw, th],
                        TextAlign::Left,
                        &mut preview_batches,
                    );
                }
            }

            // Assemble ordered z-layers
            let mut batches: Vec<UiDrawBatch> =
                Vec::with_capacity(icon_text_batches.len() + preview_batches.len() + 6);
            if !base_solid_quads.is_empty() {
                batches.push(UiDrawBatch::solid(base_solid_quads));
            }
            batches.extend(icon_text_batches);
            if !overlay_solid_quads.is_empty() {
                batches.push(UiDrawBatch::solid(overlay_solid_quads));
            }
            if !preview_solid_quads.is_empty() {
                batches.push(UiDrawBatch::solid(preview_solid_quads));
            }
            batches.extend(preview_batches);

            // Internal Visual QA snapshot capture if requested
            if self.pending_snapshot && !snapshot_dock_done {
                snapshot_dock_done = true;
                let out_path = snapshot_dock_png_path();
                let _ = render_frame_to_png(
                    &gpu,
                    &out_path,
                    ms.strip.width_px,
                    ms.strip.height_px,
                    &mut ms.glass,
                    &glass_params,
                    &extra,
                    &mut ms.ui,
                    &batches,
                    SnapshotOptions::over_color([24, 30, 44, 255]),
                );
            }

            let frame = match ms.surface_host.surface().get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(f)
                | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
                wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                    ms.surface_host
                        .surface()
                        .configure(gpu.device(), &ms.surface_cfg);
                    ms.surface_host.commit();
                    continue;
                }
                _ => continue,
            };
            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());

            let mut encoder = gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("neux_dock_frame_encoder"),
                });
            ms.glass
                .render_extended(&gpu, &mut encoder, &view, &glass_params, &extra);
            ms.ui
                .render_batches(&gpu, &mut encoder, &view, res_px, &batches);
            gpu.queue().submit(std::iter::once(encoder.finish()));
            gpu.queue().present(frame);
        }

        self.preview_hover_target = next_preview_hover;

        // Render secondary windows (Popup, Floating Detached Media, Alt+Tab Switcher, Genie Warp)
        self.render_popup_window(&gpu, dt, elapsed_secs, palette.sheen);
        self.render_detached_media_window(&gpu, dt, elapsed_secs, palette.sheen);
        self.render_switcher_window(&gpu, elapsed_secs, palette.sheen, accent, fg_text);
        self.render_genie_window(&gpu, &genie_frames);

        if self.pending_snapshot {
            self.pending_snapshot = false;
        }
    }

    fn render_popup_window(
        &mut self,
        gpu: &GpuContext,
        dt: f32,
        elapsed_secs: f32,
        sheen: f32,
    ) {
        let Some(pw) = self.popup_window.as_mut() else {
            return;
        };

        // Silky macOS Sequoia underdamped spring for popup open (scale + slide + fade)
        let mut open_spring_active = false;
        if (1.0 - pw.open_anim).abs() > 0.002 || pw.open_vel.abs() > 0.01 {
            open_spring_active = true;
            let mut rem = dt.clamp(0.0, 0.05);
            while rem > 0.0 {
                let step = rem.min(0.004);
                let accel = 320.0 * (1.0 - pw.open_anim) - 25.0 * pw.open_vel;
                pw.open_vel += accel * step;
                pw.open_anim += pw.open_vel * step;
                rem -= step;
            }
        } else {
            pw.open_anim = 1.0;
            pw.open_vel = 0.0;
        }
        let popup_active_anim = open_spring_active
            || self.last_scroll_active
            || self.last_slide_active
            || self.popup_dragging_left
            || self.last_widgets_dirty;
        if !self.popup_dirty && !popup_active_anim && !self.pending_snapshot {
            return;
        }
        self.popup_dirty = false;
        let open_t = pw.open_anim;
        let open_alpha = open_t.clamp(0.0, 1.0);
        let anim_scale = (0.90 + 0.10 * open_t).clamp(0.85, 1.04);
        let slide_dir = if pw.kind == PopupKind::Spotlight {
            -1.0
        } else {
            1.0
        };
        let scale = pw.monitor.scale_factor.max(1.0);
        let slide_y_px = (1.0 - open_t) * 16.0 * scale * slide_dir;
        let pad_px = POPUP_SHADOW_PAD_LOGICAL * scale;
        let res_px = [pw.width_px as f32, pw.height_px as f32];
        let panel_w_px = pw.logical_size[0] * scale;
        let panel_h_px = pw.logical_size[1] * scale;
        let pivot_x = pad_px + panel_w_px * 0.5;
        let pivot_y = if slide_dir > 0.0 {
            pad_px + panel_h_px
        } else {
            pad_px
        };

        let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
        let cursor_popup_local = pw
            .cursor_local_logical
            .map(|[cx, cy]| [cx - POPUP_SHADOW_PAD_LOGICAL, cy - POPUP_SHADOW_PAD_LOGICAL])
            .or_else(|| self.popups.hover_pos());
        let (draw_list, hero_icon, album_art_rect, photo_gif_rect) = match self.popups.active_kind().cloned() {
            Some(PopupKind::Widget(wid)) => {
                if let Some(model) = self.widgets.build_popup(&wid) {
                    let scroll = self.popups.state().widget_scroll;
                    let layout = build_widget_bento_layout_scrolled(
                        &model,
                        &popup_theme,
                        cursor_popup_local,
                        scroll,
                    );
                    self.popups.state_mut().widget_max_scroll = layout.max_scroll;
                    (
                        Some(layout.draw_list),
                        layout.hero_icon,
                        layout.use_media_album_art_rect,
                        layout.photo_gif_rect,
                    )
                } else {
                    (self.popups.build_draw_list(&popup_theme), None, None, None)
                }
            }
            _ => (self.popups.build_draw_list(&popup_theme), None, None, None),
        };
        let Some(dl) = draw_list else {
            return;
        };

        // True Translucent Smoked Obsidian Glass via SOLID_MATTE (ZERO duplicate DXGI capture!)
        let is_media_popup =
            matches!(self.popups.active_kind(), Some(PopupKind::Widget(wid)) if wid == "media");
        let anim_rect_w = panel_w_px * anim_scale;
        let anim_rect_h = panel_h_px * anim_scale;
        let anim_rect_x = pivot_x + (pad_px - pivot_x) * anim_scale;
        let anim_rect_y = pivot_y + (pad_px - pivot_y) * anim_scale + slide_y_px;
        let mut glass_params = themes::build_glass_params(
            &self.config.glass,
            res_px,
            [anim_rect_x, anim_rect_y],
            [anim_rect_w, anim_rect_h],
            popup_theme.corner_radius * scale * anim_scale,
        );
        glass_params.tint_rgba = [0.11, 0.12, 0.14, 0.78];
        glass_params.time = elapsed_secs;
        glass_params.opacity = 0.78 * open_alpha;
        glass_params.rim_intensity = glass_params.rim_intensity.max(0.38);
        let extra = if is_media_popup {
            let pal = self.media_ambient_palette;
            GlassExtendedParams {
                mode: glass_mode::SOLID_MATTE,
                ambient_strength: 0.24,
                ambient_stop0: pal.primary,
                ambient_stop1: pal.secondary,
                ambient_stop2: pal.accent,
                sheen_strength: sheen.max(0.35),
                ..GlassExtendedParams::default()
            }
        } else {
            GlassExtendedParams {
                mode: glass_mode::SOLID_MATTE,
                ambient_strength: 0.10,
                sheen_strength: sheen.max(0.35),
                ..GlassExtendedParams::default()
            }
        };

        // Scale and offset all PopupDrawList quads by (pad_px, pad_px)
        let mut solid_quads: Vec<UiQuad> = Vec::with_capacity(dl.quads.len() + 1);
        // Razor-thin 1px outer rim around the translucent obsidian popup shell
        solid_quads.push(
            UiQuad::solid(
                [pad_px, pad_px],
                [panel_w_px, panel_h_px],
                [0.0, 0.0, 0.0, 0.0],
                popup_theme.corner_radius * scale,
            )
            .with_border(1.0 * scale, [1.0, 1.0, 1.0, 0.14 * pw.open_anim]),
        );
        for (idx, q) in dl.quads.iter().enumerate() {
            // Skip the outermost solid surface quad (index 0) so the frosted Liquid Glass
            // shader renders the translucent panel, top specular rim, and 2-layer shadow cleanly.
            if idx == 0 {
                continue;
            }
            let mut sq = *q;
            sq.pos = [q.pos[0] * scale + pad_px, q.pos[1] * scale + pad_px];
            sq.size = [q.size[0] * scale, q.size[1] * scale];
            sq.corner_radius *= scale;
            sq.border_width *= scale;
            sq.color[3] *= pw.open_anim;
            sq.border_color[3] *= pw.open_anim;
            solid_quads.push(sq);
        }

        let mut batches: Vec<UiDrawBatch> =
            Vec::with_capacity(dl.texts.len() + dl.icons.len() + dl.app_icons.len() + 4);
        if !solid_quads.is_empty() {
            batches.push(UiDrawBatch::solid(solid_quads));
        }

        // Render bespoke Bento hero iOS icon (weather live condition, sys_pulse, shelf, etc.)
        if let Some((rect, ios_kind)) = hero_icon {
            let resolved_kind = match self.popups.active_kind() {
                Some(PopupKind::Widget(wid)) if wid == "weather" => {
                    ios_icon_for_weather(self.weather_condition)
                }
                _ => ios_kind,
            };
            if let Some(bmp) = self.ios_icons.get(resolved_kind) {
                if !pw.ui.has_texture(bmp.tex_id) {
                    pw.ui.upload_texture_bgra(
                        gpu,
                        bmp.tex_id,
                        bmp.width,
                        bmp.height,
                        &bmp.pixels_bgra,
                    );
                }
                let rx = rect.x * scale + pad_px;
                let ry = rect.y * scale + pad_px;
                let rw = (rect.width * scale).max(16.0);
                let rh = (rect.height * scale).max(16.0);
                let mut q = UiQuad::textured([rx, ry], [rw, rh], [0.0, 0.0], [1.0, 1.0], 0.0);
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
            }
        }

        // Render live SMTC album art (or fallback iOS Media icon) for the Media Bento popup
        if let Some(rect) = album_art_rect {
            let rx = rect.x * scale + pad_px;
            let ry = rect.y * scale + pad_px;
            let rw = (rect.width * scale).max(20.0);
            let rh = (rect.height * scale).max(20.0);
            if let Some((tex_id, aw, ah, bgra)) = &self.media_album_art {
                if !pw.ui.has_texture(*tex_id) {
                    pw.ui.upload_texture_bgra(gpu, *tex_id, *aw, *ah, bgra);
                }
                let mut q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    12.0 * scale,
                );
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
            } else if let Some(bmp) = self.ios_icons.get(IosIconKind::Media) {
                if !pw.ui.has_texture(bmp.tex_id) {
                    pw.ui.upload_texture_bgra(
                        gpu,
                        bmp.tex_id,
                        bmp.width,
                        bmp.height,
                        &bmp.pixels_bgra,
                    );
                }
                let mut q = UiQuad::textured([rx, ry], [rw, rh], [0.0, 0.0], [1.0, 1.0], 0.0);
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
            }
        }

        if let Some(rect) = photo_gif_rect {
            if let Some((frame_key, pw_img, ph_img, bgra)) = self.widgets.photo_gif_frame() {
                const POPUP_PHOTO_SLOT: u64 = crate::widgets::PHOTO_GIF_TEX_NAMESPACE;
                if self.last_popup_photo_gif_key != frame_key || !pw.ui.has_texture(POPUP_PHOTO_SLOT) {
                    pw.ui.upload_texture_bgra(gpu, POPUP_PHOTO_SLOT, pw_img, ph_img, bgra);
                    self.last_popup_photo_gif_key = frame_key;
                }
                // Preserve natural aspect ratio (centered aspect-fit) so photos and GIFs never stretch.
                let box_w = (rect.width * scale).max(24.0);
                let box_h = (rect.height * scale).max(24.0);
                let img_aspect = (pw_img.max(1) as f32) / (ph_img.max(1) as f32);
                let box_aspect = box_w / box_h;
                let (rw, rh) = if img_aspect > box_aspect {
                    (box_w, (box_w / img_aspect).max(16.0))
                } else {
                    ((box_h * img_aspect).max(16.0), box_h)
                };
                let rx = rect.x * scale + pad_px + (box_w - rw) * 0.5;
                let ry = rect.y * scale + pad_px + (box_h - rh) * 0.5;
                let mut q = UiQuad::textured([rx, ry], [rw, rh], [0.0, 0.0], [1.0, 1.0], 12.0 * scale);
                q.color[3] = open_alpha;
                batches.push(UiDrawBatch::textured(POPUP_PHOTO_SLOT, vec![q]));
            }
        }

        // Render extracted 64px Windows app icons (Launchpad 6x3 grid & All Apps rows)
        if !dl.app_icons.is_empty() {
            let accent = themes::parse_hex_rgba(&self.config.glass.accent_hex, 0.95);
            let accent_bgra = [
                (accent[2] * 255.0).round() as u8,
                (accent[1] * 255.0).round() as u8,
                (accent[0] * 255.0).round() as u8,
                255u8,
            ];
            for app_icon in &dl.app_icons {
                let tex_id = hash_str_u64(&app_icon.app_key);
                let icon = if let Some(cached) = self.icon_cache.get(&app_icon.app_key) {
                    cached
                } else {
                    let extracted = icons::extract_app_icon_64(&app_icon.exe_path, None)
                        .unwrap_or_else(|| icons::generate_fallback_icon(64, accent_bgra));
                    self.icon_cache
                        .insert(app_icon.app_key.clone(), extracted.clone());
                    extracted
                };
                if !pw.ui.has_texture(tex_id) {
                    pw.ui.upload_texture_bgra(
                        gpu,
                        tex_id,
                        icon.width,
                        icon.height,
                        &icon.pixels,
                    );
                }
                let rx = app_icon.rect.x * scale + pad_px;
                let ry = app_icon.rect.y * scale + pad_px;
                let rw = (app_icon.rect.width * scale).max(8.0);
                let rh = (app_icon.rect.height * scale).max(8.0);
                let mut q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    app_icon.corner_radius * scale,
                );
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(tex_id, vec![q]));
            }
        }

        // Render crisp SF-Symbol vector icons at unmodulated color (100% LRU cache hit during open spring!)
        let icon_text_start = batches.len();
        for icon in &dl.icons {
            let rx = icon.rect.x * scale + pad_px;
            let ry = icon.rect.y * scale + pad_px;
            let rw = (icon.rect.width * scale).max(12.0);
            let rh = (icon.rect.height * scale).max(12.0);
            let icon_px = rw.min(rh).round().clamp(12.0, 64.0) as u32;
            push_sf_icon_centered(
                gpu,
                &mut pw.ui,
                self.icon_rasterizer.as_mut(),
                icon.kind,
                icon_px,
                icon.color,
                [rx, ry, rw, rh],
                &mut batches,
            );
        }

        // Rasterize every TextDrawItem at unmodulated color (eliminates per-frame DirectWrite cache thrash!)
        for item in &dl.texts {
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rx = item.rect.x * scale + pad_px;
            let ry = item.rect.y * scale + pad_px;
            let rw = (item.rect.width * scale).max(16.0);
            let rh = (item.rect.height * scale).max(14.0);
            let style = TextStyle::new(item.font_size * scale)
                .weight(weight)
                .align(align)
                .color(item.color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            push_rasterized_text(
                gpu,
                &mut pw.ui,
                self.text_rasterizer.as_mut(),
                &item.text,
                &style,
                [rx, ry, rw, rh],
                align,
                &mut batches,
            );
        }
        // Composite live SMTC album art over Control Center's Mini Media Player art slot
        // (drawn after dl.icons so it cleanly covers the fallback music-note placeholder,
        // and inside batches[icon_text_start..] so open_alpha & spring transforms apply once).
        if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
            if let (Some(art_rect), Some((tex_id, aw, ah, bgra))) = (
                self.popups.state().control_center.media_art_rect(),
                &self.media_album_art,
            ) {
                if !pw.ui.has_texture(*tex_id) {
                    pw.ui.upload_texture_bgra(gpu, *tex_id, *aw, *ah, bgra);
                }
                let rx = art_rect.x * scale + pad_px;
                let ry = art_rect.y * scale + pad_px;
                let rw = (art_rect.width * scale).max(16.0);
                let rh = (art_rect.height * scale).max(16.0);
                let q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    8.0 * scale,
                );
                batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
            }
        }
        // Render floating overlay layer (Launchpad context menu, quick-folder tooltips) strictly on top
        if !dl.overlay_quads.is_empty() {
            let mut ov_quads = Vec::with_capacity(dl.overlay_quads.len());
            for q in &dl.overlay_quads {
                let mut sq = *q;
                sq.pos[0] = q.pos[0] * scale + pad_px;
                sq.pos[1] = q.pos[1] * scale + pad_px;
                sq.size[0] = q.size[0] * scale;
                sq.size[1] = q.size[1] * scale;
                sq.corner_radius = q.corner_radius * scale;
                sq.border_width = q.border_width * scale;
                ov_quads.push(sq);
            }
            batches.push(UiDrawBatch::solid(ov_quads));
        }
        for item in &dl.overlay_texts {
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rx = item.rect.x * scale + pad_px;
            let ry = item.rect.y * scale + pad_px;
            let rw = (item.rect.width * scale).max(16.0);
            let rh = (item.rect.height * scale).max(14.0);
            let style = TextStyle::new(item.font_size * scale)
                .weight(weight)
                .align(align)
                .color(item.color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            push_rasterized_text(
                gpu,
                &mut pw.ui,
                self.text_rasterizer.as_mut(),
                &item.text,
                &style,
                [rx, ry, rw, rh],
                align,
                &mut batches,
            );
        }

        // Modulate icon & text quad alpha on GPU instead of mutating rasterizer cache key
        if open_alpha < 0.999 {
            for batch in &mut batches[icon_text_start..] {
                for q in &mut batch.quads {
                    q.color[3] *= open_alpha;
                }
            }
        }

        // Apply unified macOS Sequoia spring scale + slide transform to every UI quad
        if (anim_scale - 1.0).abs() > 0.0005 || slide_y_px.abs() > 0.05 {
            for batch in &mut batches {
                for q in &mut batch.quads {
                    q.pos[0] = pivot_x + (q.pos[0] - pivot_x) * anim_scale;
                    q.pos[1] = pivot_y + (q.pos[1] - pivot_y) * anim_scale + slide_y_px;
                    q.size[0] *= anim_scale;
                    q.size[1] *= anim_scale;
                    q.corner_radius *= anim_scale;
                    q.color[3] = q.color[3].clamp(0.0, 1.0);
                    q.border_color[3] = q.border_color[3].clamp(0.0, 1.0);
                }
            }
        }

        if self.pending_snapshot {
            let out_path = snapshot_popup_png_path();
            let _ = render_frame_to_png(
                gpu,
                &out_path,
                pw.width_px,
                pw.height_px,
                &mut pw.glass,
                &glass_params,
                &extra,
                &mut pw.ui,
                &batches,
                SnapshotOptions::over_color([24, 30, 44, 255]),
            );
        }

        let frame = match pw.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                pw.surface_host
                    .surface()
                    .configure(gpu.device(), &pw.surface_cfg);
                pw.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_popup_encoder"),
            });
        pw.glass
            .render_extended(gpu, &mut encoder, &view, &glass_params, &extra);
        pw.ui
            .render_batches(gpu, &mut encoder, &view, res_px, &batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }

    fn render_detached_media_window(
        &mut self,
        gpu: &GpuContext,
        dt: f32,
        elapsed_secs: f32,
        sheen: f32,
    ) {
        let Some(dm) = self.detached_media.as_mut() else {
            return;
        };

        // Keep dragging ultra-responsive even if cursor outruns WM_MOUSEMOVE
        if dm.dragging {
            if let Some((gx, gy)) = get_cursor_pos_px() {
                let nx = dm.drag_start_win_px.0 + (gx - dm.drag_start_cursor_px.0);
                let ny = dm.drag_start_win_px.1 + (gy - dm.drag_start_cursor_px.1);
                if (nx - dm.x_px).abs() > 1 || (ny - dm.y_px).abs() > 1 {
                    dm.drag_moved = true;
                    dm.x_px = nx;
                    dm.y_px = ny;
                    dm.window.set_position(nx, ny);
                    self.detached_media_pos_px = Some((nx, ny));
                }
            }
        }

        if (1.0 - dm.open_anim).abs() > 0.002 || dm.open_vel.abs() > 0.01 {
            let mut rem = dt.clamp(0.0, 0.05);
            while rem > 0.0 {
                let step = rem.min(0.004);
                let accel = 320.0 * (1.0 - dm.open_anim) - 25.0 * dm.open_vel;
                dm.open_vel += accel * step;
                dm.open_anim += dm.open_vel * step;
                rem -= step;
            }
        } else {
            dm.open_anim = 1.0;
            dm.open_vel = 0.0;
        }

        let Some(model) = self.widgets.build_popup("media") else {
            return;
        };
        let scale = dm.monitor.scale_factor.max(1.0);
        let pad_px = POPUP_SHADOW_PAD_LOGICAL * scale;
        let res_px = [dm.width_px as f32, dm.height_px as f32];
        let panel_w_px = dm.logical_size[0] * scale;
        let panel_h_px = dm.logical_size[1] * scale;

        let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
        let cursor_popup_local = dm
            .cursor_local_logical
            .map(|[cx, cy]| [cx - POPUP_SHADOW_PAD_LOGICAL, cy - POPUP_SHADOW_PAD_LOGICAL]);
        let layout = build_detached_media_layout(&model, &popup_theme, cursor_popup_local);
        let dl = &layout.draw_list;

        let mut glass_params = themes::build_glass_params(
            &self.config.glass,
            res_px,
            [pad_px, pad_px],
            [panel_w_px, panel_h_px],
            popup_theme.corner_radius * scale,
        );
        glass_params.tint_rgba = [0.11, 0.12, 0.14, 0.78];
        glass_params.time = elapsed_secs;
        glass_params.opacity = 0.78 * dm.open_anim;
        glass_params.rim_intensity = glass_params.rim_intensity.max(0.38);

        let pal = self.media_ambient_palette;
        let extra = GlassExtendedParams {
            mode: glass_mode::SOLID_MATTE,
            ambient_strength: 0.24,
            ambient_stop0: pal.primary,
            ambient_stop1: pal.secondary,
            ambient_stop2: pal.accent,
            sheen_strength: sheen.max(0.35),
            ..GlassExtendedParams::default()
        };

        let mut solid_quads: Vec<UiQuad> = Vec::with_capacity(dl.quads.len() + 1);
        solid_quads.push(
            UiQuad::solid(
                [pad_px, pad_px],
                [panel_w_px, panel_h_px],
                [0.0, 0.0, 0.0, 0.0],
                popup_theme.corner_radius * scale,
            )
            .with_border(1.0 * scale, [1.0, 1.0, 1.0, 0.14 * dm.open_anim]),
        );
        for (idx, q) in dl.quads.iter().enumerate() {
            if idx == 0 {
                continue;
            }
            let mut sq = *q;
            sq.pos = [q.pos[0] * scale + pad_px, q.pos[1] * scale + pad_px];
            sq.size = [q.size[0] * scale, q.size[1] * scale];
            sq.corner_radius *= scale;
            sq.border_width *= scale;
            sq.color[3] *= dm.open_anim;
            sq.border_color[3] *= dm.open_anim;
            solid_quads.push(sq);
        }

        let mut batches: Vec<UiDrawBatch> =
            Vec::with_capacity(dl.texts.len() + dl.icons.len() + 4);
        if !solid_quads.is_empty() {
            batches.push(UiDrawBatch::solid(solid_quads));
        }

        // Live SMTC album art (or crisp SF fallback)
        if let Some(rect) = layout.use_media_album_art_rect {
            let rx = rect.x * scale + pad_px;
            let ry = rect.y * scale + pad_px;
            let rw = (rect.width * scale).max(20.0);
            let rh = (rect.height * scale).max(20.0);
            if let Some((tex_id, aw, ah, bgra)) = &self.media_album_art {
                if !dm.ui.has_texture(*tex_id) {
                    dm.ui.upload_texture_bgra(gpu, *tex_id, *aw, *ah, bgra);
                }
                let mut q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    14.0 * scale,
                );
                q.color[3] = dm.open_anim;
                batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
            } else {
                let icon_px = (rw.min(rh) * 0.44).round().clamp(16.0, 36.0) as u32;
                push_sf_icon_centered(
                    gpu,
                    &mut dm.ui,
                    self.icon_rasterizer.as_mut(),
                    SfIconKind::MediaMusic,
                    icon_px,
                    [0.92, 0.94, 0.98, 0.85 * dm.open_anim],
                    [rx, ry, rw, rh],
                    &mut batches,
                );
            }
        }

        // Borderless vector transport + dock-back glyphs
        for icon in &dl.icons {
            let mut color = icon.color;
            color[3] *= dm.open_anim;
            let rx = icon.rect.x * scale + pad_px;
            let ry = icon.rect.y * scale + pad_px;
            let rw = (icon.rect.width * scale).max(12.0);
            let rh = (icon.rect.height * scale).max(12.0);
            let icon_px = rw.min(rh).round().clamp(12.0, 64.0) as u32;
            push_sf_icon_centered(
                gpu,
                &mut dm.ui,
                self.icon_rasterizer.as_mut(),
                icon.kind,
                icon_px,
                color,
                [rx, ry, rw, rh],
                &mut batches,
            );
        }

        // DirectWrite title, artist, scrubber time labels, and live synced lyrics
        for item in &dl.texts {
            let mut color = item.color;
            color[3] *= dm.open_anim;
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rx = item.rect.x * scale + pad_px;
            let ry = item.rect.y * scale + pad_px;
            let rw = (item.rect.width * scale).max(16.0);
            let rh = (item.rect.height * scale).max(14.0);
            let style = TextStyle::new(item.font_size * scale)
                .weight(weight)
                .align(align)
                .color(color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            push_rasterized_text(
                gpu,
                &mut dm.ui,
                self.text_rasterizer.as_mut(),
                &item.text,
                &style,
                [rx, ry, rw, rh],
                align,
                &mut batches,
            );
        }

        let frame = match dm.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                dm.surface_host
                    .surface()
                    .configure(gpu.device(), &dm.surface_cfg);
                dm.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_detached_media_encoder"),
            });
        dm.glass
            .render_extended(gpu, &mut encoder, &view, &glass_params, &extra);
        dm.ui
            .render_batches(gpu, &mut encoder, &view, res_px, &batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_switcher_window(
        &mut self,
        gpu: &GpuContext,
        elapsed_secs: f32,
        sheen: f32,
        accent: [f32; 4],
        fg_text: [f32; 4],
    ) {
        let Some(sw) = self.switcher_window.as_mut() else {
            return;
        };
        let scale = sw.scale;
        let res_px = [sw.width_px as f32, sw.height_px as f32];

        let mut glass_params = themes::build_glass_params(
            &self.config.glass,
            res_px,
            [0.0, 0.0],
            res_px,
            22.0 * scale,
        );
        glass_params.time = elapsed_secs;
        glass_params.opacity = glass_params.opacity.max(0.86);
        let extra = GlassExtendedParams {
            mode: glass_mode::SOLID_MATTE,
            sheen_strength: sheen.max(0.55),
            ..GlassExtendedParams::default()
        };

        let layout = self.switcher.layout().clone();
        let selected = self.switcher.selected_index();
        let ox = layout.panel_rect.x;
        let oy = layout.panel_rect.y;
        let mut quads = Vec::new();
        let mut text_batches = Vec::new();

        for tile in &layout.tiles {
            let tx = (tile.tile_rect.x - ox) * scale;
            let ty = (tile.tile_rect.y - oy) * scale;
            let tw = tile.tile_rect.w * scale;
            let th = tile.tile_rect.h * scale;
            let is_sel = tile.index == selected;
            let border_w = if is_sel {
                tile.selection_ring_px * scale
            } else {
                1.0 * scale
            };
            let border_col = if is_sel {
                accent
            } else {
                [1.0, 1.0, 1.0, 0.16]
            };
            quads.push(
                UiQuad::solid(
                    [tx, ty],
                    [tw, th],
                    if is_sel {
                        [1.0, 1.0, 1.0, 0.14]
                    } else {
                        [1.0, 1.0, 1.0, 0.07]
                    },
                    12.0 * scale,
                )
                .with_border(border_w, border_col),
            );

            if let Some(item) = self.switcher.items().get(tile.index) {
                let lx = (tile.label_rect.x - ox) * scale;
                let ly = (tile.label_rect.y - oy) * scale;
                let lw = (tile.label_rect.w * scale).max(24.0);
                let lh = (tile.label_rect.h * scale).max(14.0);
                let style = TextStyle::new(12.0 * scale)
                    .weight(if is_sel {
                        FontWeight::SemiBold
                    } else {
                        FontWeight::Medium
                    })
                    .align(TextAlign::Center)
                    .color(fg_text)
                    .max_size(lw, lh);
                push_rasterized_text(
                    gpu,
                    &mut sw.ui,
                    self.text_rasterizer.as_mut(),
                    &item.title,
                    &style,
                    [lx, ly, lw, lh],
                    TextAlign::Center,
                    &mut text_batches,
                );
            }
        }

        let mut batches = Vec::with_capacity(text_batches.len() + 1);
        if !quads.is_empty() {
            batches.push(UiDrawBatch::solid(quads));
        }
        batches.extend(text_batches);

        let frame = match sw.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                sw.surface_host
                    .surface()
                    .configure(gpu.device(), &sw.surface_cfg);
                sw.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_switcher_encoder"),
            });
        sw.glass
            .render_extended(gpu, &mut encoder, &view, &glass_params, &extra);
        sw.ui
            .render_batches(gpu, &mut encoder, &view, res_px, &batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }

    fn render_genie_window(&mut self, gpu: &GpuContext, frames: &[(isize, GenieFrame)]) {
        let Some(gw) = self.genie_window.as_mut() else {
            return;
        };
        let Some((_, first_frame)) = frames.first() else {
            return;
        };
        let frame = match gw.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                gw.surface_host
                    .surface()
                    .configure(gpu.device(), &gw.surface_cfg);
                gw.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_genie_encoder"),
            });
        gw.genie_renderer.render(
            gpu,
            &mut encoder,
            &view,
            first_frame,
            [gw.width_px as f32, gw.height_px as f32],
        );
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }

    fn handle_click(&mut self, hwnd: isize, button: NativeMouseButton) {
        // Check Floating Detached Media Player clicks (Prev / Play / Next / Seek / Dock-Back)
        if let Some(dm) = &self.detached_media {
            if dm.hwnd == hwnd {
                if button == NativeMouseButton::Left {
                    let scale = dm.monitor.scale_factor.max(1.0);
                    let local_cursor = dm.cursor_local_logical.or_else(|| {
                        get_cursor_pos_px().map(|(gx, gy)| {
                            [(gx - dm.x_px) as f32 / scale, (gy - dm.y_px) as f32 / scale]
                        })
                    });
                    if let Some([cx, cy]) = local_cursor {
                        let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                        let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                        if let Some(model) = self.widgets.build_popup("media") {
                            let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
                            let layout = build_detached_media_layout(
                                &model,
                                &popup_theme,
                                Some([lx, ly]),
                            );
                            if let Some(action) = hit_test_widget_bento(&layout, lx, ly) {
                                diag_log(&format!("DETACHED_MEDIA action={action:?}"));
                                if matches!(
                                    &action,
                                    WidgetAction::Trigger(s)
                                        if s == "toggle_detach" || s == "detach"
                                ) {
                                    self.toggle_detached_media();
                                } else {
                                    let cmd = self.widgets.dispatch_action("media", &action);
                                    self.execute_widget_command(cmd, None);
                                }
                            }
                        }
                    }
                }
                return;
            }
        }

        // Check Popup window clicks (with GetCursorPos fallback so first-frame clicks never miss)
        let popup_click_ctx = self.popup_window.as_ref().and_then(|pw| {
            if pw.hwnd != hwnd {
                return None;
            }
            let scale = pw.monitor.scale_factor.max(1.0);
            let local_cursor = pw.cursor_local_logical.or_else(|| {
                get_cursor_pos_px().map(|(gx, gy)| {
                    [(gx - pw.x_px) as f32 / scale, (gy - pw.y_px) as f32 / scale]
                })
            });
            Some((
                scale,
                local_cursor,
                pw.x_px,
                pw.y_px,
                pw.logical_size,
                pw.monitor.clone(),
            ))
        });
        if let Some((scale, local_cursor, pw_x_px, pw_y_px, pw_logical_size, pw_monitor)) =
            popup_click_ctx
        {
                if button == NativeMouseButton::Right {
                    if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
                        if let Some([cx, cy]) = local_cursor {
                            let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                            let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                            let action = self
                                .popups
                                .state_mut()
                                .spotlight
                                .handle_right_click(lx, ly);
                            self.execute_popup_action(action);
                        }
                        return;
                    }
                    if self.popups.active_kind() == Some(&PopupKind::Launchpad) {
                        if let Some([cx, cy]) = local_cursor {
                            let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                            let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                            self.popups.state_mut().launchpad.dock_pinned_paths =
                                self.config.pinned_apps.clone();
                            let action = self
                                .popups
                                .state_mut()
                                .launchpad
                                .handle_right_click(lx, ly);
                            self.execute_popup_action(action);
                        }
                        return;
                    }
                    if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                        if let Some([cx, cy]) = local_cursor {
                            let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                            let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                            let tray_hit = self
                                .popups
                                .state()
                                .control_center
                                .hit_test_tray_app(lx, ly)
                                .cloned();
                            if let Some(app) = tray_hit {
                                // Try real native Windows System Tray right-click menu first!
                                // Grant foreground permission and dismiss Control Center BEFORE
                                // posting the native click so DestroyWindow cannot steal focus
                                // and cancel the tray app's TrackPopupMenu.
                                if crate::tray_apps::can_send_tray_icon_click(
                                    app.tray_hwnd,
                                    app.callback_msg,
                                ) {
                                    crate::tray_apps::prepare_tray_icon_foreground(
                                        app.tray_hwnd,
                                        app.pid,
                                    );
                                    self.popups.close_at(Instant::now());
                                    self.popup_window = None;
                                    if crate::tray_apps::send_tray_icon_click(
                                        app.tray_hwnd,
                                        app.pid,
                                        app.uid,
                                        app.callback_msg,
                                        app.version,
                                        true,
                                    ) {
                                        return;
                                    }
                                }
                                let mon = pw_monitor.clone();
                                let mon_rect = PopupRect::new(
                                    0.0,
                                    0.0,
                                    mon.bounds.width().max(320) as f32 / scale,
                                    mon.bounds.height().max(240) as f32 / scale,
                                );
                                let anchor_x = ((pw_x_px - mon.bounds.left) as f32 / scale) + cx;
                                let anchor_y = ((pw_y_px - mon.bounds.top) as f32 / scale) + cy;
                                let anchor = PopupRect::new(anchor_x - 14.0, anchor_y - 14.0, 28.0, 28.0);
                                self.popups.state_mut().context_menu.open_for_target(
                                    crate::popups::ContextMenuTarget::TrayApp {
                                        pid: app.pid,
                                        name: app.name,
                                        exe_path: app.exe_path,
                                    },
                                );
                                self.popup_anchor_monitor = Some(mon);
                                let _ = self.popups.open_at(
                                    PopupKind::ContextMenu,
                                    self.config.edge,
                                    anchor,
                                    mon_rect,
                                    Instant::now(),
                                );
                            }
                        }
                    }
                    return;
                }
                if button == NativeMouseButton::Left {
                    if let Some([cx, cy]) = local_cursor {
                        let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                        let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                        if lx < 0.0
                            || ly < 0.0
                            || lx > pw_logical_size[0]
                            || ly > pw_logical_size[1]
                        {
                            self.popups.close_at(Instant::now());
                        } else if let Some(PopupKind::Widget(wid)) = self.popups.active_kind().cloned()
                        {
                            if let Some(model) = self.widgets.build_popup(&wid) {
                                let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
                                let scroll = self.popups.state().widget_scroll;
                                let layout = build_widget_bento_layout_scrolled(
                                    &model,
                                    &popup_theme,
                                    Some([lx, ly]),
                                    scroll,
                                );
                                self.popups.state_mut().widget_max_scroll = layout.max_scroll;
                                if let Some(action) = hit_test_widget_bento(&layout, lx, ly) {
                                    diag_log(&format!(
                                        "WIDGET_ACTION widget={wid} action={action:?}"
                                    ));
                                    if wid == "media"
                                        && matches!(
                                            &action,
                                            WidgetAction::Trigger(s)
                                                if s == "toggle_detach" || s == "detach"
                                        )
                                    {
                                        self.toggle_detached_media();
                                        return;
                                    }
                                    if wid == "photo_gif"
                                        && matches!(
                                            &action,
                                            WidgetAction::Trigger(s) if s == "choose_photo_gif"
                                        )
                                    {
                                        if let Some(path) = os_actions::pick_image_or_gif_file() {
                                            let _ = self.widgets.dispatch_action(
                                                "photo_gif",
                                                &WidgetAction::Custom {
                                                    name: "set_media_path".to_string(),
                                                    payload: path,
                                                },
                                            );
                                        }
                                        return;
                                    }
                                    let cmd = self.widgets.dispatch_action(&wid, &action);
                                    self.execute_widget_command(cmd, None);
                                    if self.popups.active_kind()
                                        == Some(&PopupKind::Widget(wid.clone()))
                                    {
                                        if let Some(updated_model) = self.widgets.build_popup(&wid)
                                        {
                                            let updated_layout = build_widget_bento_layout(
                                                &updated_model,
                                                &popup_theme,
                                                Some([lx, ly]),
                                            );
                                            let new_size = updated_layout.draw_list.size;
                                            let cur_size = self.popups.state().widget_size;
                                            if (new_size[0] - cur_size[0]).abs() > 1.0
                                                || (new_size[1] - cur_size[1]).abs() > 1.0
                                            {
                                                self.popups.state_mut().widget_size = new_size;
                                                if let Some((anchor, mon_rect)) =
                                                    self.popup_anchor_ctx
                                                {
                                                    self.popups.open_at(
                                                        PopupKind::Widget(wid),
                                                        self.config.edge,
                                                        anchor,
                                                        mon_rect,
                                                        Instant::now(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            let action = self.popups.handle_pointer_down(lx, ly, Instant::now());
                            self.execute_popup_action(action);
                        }
                    }
                }
                return;
        }

        // Check Alt+Tab Switcher clicks
        if let Some(sw) = &self.switcher_window {
            if sw.hwnd == hwnd {
                if button == NativeMouseButton::Left {
                    if let Some([cx, cy]) = sw.cursor_local_logical {
                        let panel = self.switcher.layout().panel_rect;
                        let sx = panel.x + cx;
                        let sy = panel.y + cy;
                        if let Some(hit) = crate::switcher::hit_test(
                            self.switcher.layout(),
                            sx,
                            sy,
                            self.switcher.hovered_index(),
                        ) {
                            let action = match hit {
                                SwitcherHit::Tile(idx) => {
                                    if let Some(item) = self.switcher.items().get(idx) {
                                        let hwnd = item.hwnd;
                                        self.switcher.reset();
                                        SwitcherAction::CommitSwitch(hwnd)
                                    } else {
                                        SwitcherAction::None
                                    }
                                }
                                SwitcherHit::Close(idx) => self.switcher.close_item(idx),
                            };
                            self.execute_switcher_action(action);
                        }
                    }
                }
                return;
            }
        }

        // Main Dock monitor bar (and unified in-dock hover preview) click
        let Some(ms) = self.surfaces.get(&hwnd) else {
            return;
        };
        let mon_scale = ms.monitor.scale_factor.max(1.0);
        let local_cursor = ms.cursor_local_logical.or_else(|| {
            get_cursor_pos_px().map(|(gx, gy)| {
                [
                    (gx - ms.strip.x_px) as f32 / mon_scale,
                    (gy - ms.strip.y_px) as f32 / mon_scale,
                ]
            })
        });
        let Some([cx, cy]) = local_cursor else {
            return;
        };
        let mon_x = cx + ms.strip.origin_logical[0];
        let mon_y = cy + ms.strip.origin_logical[1];

        // 1. Check unified in-dock PrintWindow preview card clicks first
        if button == NativeMouseButton::Left {
            if let Some(ap) = self
                .active_preview
                .as_ref()
                .filter(|ap| ap.monitor_hwnd == hwnd)
            {
                if let Some(hit) = crate::preview::hit_test(&ap.layout, mon_x, mon_y) {
                    match hit {
                        PreviewHit::Card(idx) => {
                            if let Some(card) = ap.layout.cards.get(idx) {
                                let target_hwnd = card.hwnd;
                                diag_log(&format!("CLICK item=preview_card:{}", ap.app_id));
                                PreviewFlyout::focus_window(target_hwnd);
                                self.active_preview = None;
                                self.preview_hysteresis.reset();
                            }
                        }
                        PreviewHit::Close(idx) => {
                            if let Some(card) = ap.layout.cards.get(idx) {
                                let target_hwnd = card.hwnd;
                                diag_log(&format!("CLICK item=preview_close:{}", ap.app_id));
                                PreviewFlyout::close_window(target_hwnd);
                                self.active_preview = None;
                                self.preview_hysteresis.reset();
                            }
                        }
                    }
                    return;
                }
            }
        }

        // 2. Check Dock capsule items
        let Some(hit) = layout::hit_test(&ms.last_layout, mon_x, mon_y).cloned() else {
            return;
        };

        let mon = ms.monitor.clone();
        let mon_rect = PopupRect::new(
            0.0,
            0.0,
            mon.bounds.width().max(320) as f32 / mon_scale,
            mon.bounds.height().max(240) as f32 / mon_scale,
        );
        let anchor = PopupRect::new(
            hit.visual_rect.x,
            hit.visual_rect.y,
            hit.visual_rect.w,
            hit.visual_rect.h,
        );

        match button {
            NativeMouseButton::Left => {
                diag_log(&format!("CLICK item={}", hit.id));
                self.active_preview = None;
                self.preview_hysteresis.reset();
                match &hit.kind {
                    DockItemKind::Launchpad => {
                        self.bounces.trigger_hop(&hit.id);
                        self.ensure_start_menu_indexed();
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::Launchpad,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                    }
                    DockItemKind::Spotlight => {
                        self.bounces.trigger_hop(&hit.id);
                        self.ensure_start_menu_indexed();
                        self.ensure_file_index_started();
                        self.sync_spotlight_running_windows();
                        self.fallback_last_query.clear();
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::Spotlight,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                        if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
                            self.popups.state_mut().spotlight.recompute_results();
                        }
                    }
                    DockItemKind::ControlCenter => {
                        self.bounces.trigger_hop(&hit.id);
                        let (wifi_on, bt_on) = os_actions::query_radio_states();
                        let night_light = os_actions::query_night_light_enabled();
                        let airplane = os_actions::query_airplane_mode_enabled();
                        let cc = &mut self.popups.state_mut().control_center;
                        cc.page = crate::popups::ControlCenterPage::Main;
                        cc.wifi_password_ssid = None;
                        cc.wifi_password_input.clear();
                        if let Some(w) = wifi_on {
                            cc.wifi_enabled = w;
                        }
                        if let Some(b) = bt_on {
                            cc.bluetooth_enabled = b;
                        }
                        cc.night_light_enabled = night_light;
                        cc.airplane_mode_enabled = airplane;
                        if let Some(b_pct) = os_actions::get_display_brightness() {
                            cc.brightness = b_pct as f32 / 100.0;
                        }
                        if let Ok((vol, muted)) = audio::get_master_volume() {
                            cc.master_volume = vol.clamp(0.0, 1.0);
                            cc.master_muted = muted;
                        }
                        if let Ok((mic_muted, mic_level)) = audio::get_mic_state() {
                            cc.mic_muted = mic_muted;
                            cc.mic_level = mic_level.clamp(0.0, 1.0);
                        }
                        if let Ok(outputs) = audio::list_audio_output_devices() {
                            cc.audio_outputs = outputs
                                .into_iter()
                                .map(|d| crate::popups::AudioOutputDevice {
                                    id: d.id,
                                    name: d.name,
                                    detail: d.detail,
                                    is_default: d.is_default,
                                })
                                .collect();
                        }
                        if let Ok(inputs) = audio::list_audio_input_devices() {
                            cc.audio_inputs = inputs
                                .into_iter()
                                .map(|d| crate::popups::AudioOutputDevice {
                                    id: d.id,
                                    name: d.name,
                                    detail: d.detail,
                                    is_default: d.is_default,
                                })
                                .collect();
                        }
                        if let Ok(sessions) = audio::list_app_audio_sessions() {
                            cc.app_sessions = sessions
                                .into_iter()
                                .filter(|s| s.is_active)
                                .take(4)
                                .map(|s| crate::popups::AppAudioRow {
                                    pid: s.pid,
                                    name: s.display_name,
                                    exe_path: s.exe_path,
                                    volume: s.volume.clamp(0.0, 1.0),
                                    muted: s.muted,
                                })
                                .collect();
                        }
                        cc.tray_apps = crate::tray_apps::list_running_tray_apps();
                        // Refresh Wi-Fi SSID & Hotspot state asynchronously without blocking popup open
                        let (wtx, wrx) = mpsc::channel();
                        self.wifi_scan_rx = Some(wrx);
                        let _ = std::thread::Builder::new()
                            .name("neux-wifi-scan".to_string())
                            .spawn(move || {
                                let _ = wtx.send(os_actions::list_wifi_networks());
                            });
                        let (htx, hrx) = mpsc::channel();
                        self.hotspot_state_rx = Some(hrx);
                        let _ = std::thread::Builder::new()
                            .name("neux-hotspot-query".to_string())
                            .spawn(move || {
                                let _ = htx.send(os_actions::query_hotspot_enabled());
                            });
                        let (ptx, prx) = mpsc::channel();
                        self.power_plan_rx = Some(prx);
                        let _ = std::thread::Builder::new()
                            .name("neux-power-plan-query".to_string())
                            .spawn(move || {
                                let _ = ptx.send(os_actions::query_power_plan());
                            });
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::ControlCenter,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                    }
                    DockItemKind::Clock => {
                        self.bounces.trigger_hop(&hit.id);
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::Calendar,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                    }
                    DockItemKind::App { app_id, .. } => {
                        if let Some(action) = self.app_tracker.activate_group(app_id) {
                            match action {
                                AppClickAction::Launch(_) => {
                                    if self.config.launch_bounce {
                                        self.bounces.trigger(&hit.id);
                                    }
                                }
                                AppClickAction::Minimize(_) => {
                                    // Clean downward dip on Dock icon (no conflicting fullscreen Genie overlay)
                                    self.bounces.trigger_dip(&hit.id);
                                }
                                AppClickAction::Focus(_) | AppClickAction::CycleTo(_) => {
                                    self.bounces.trigger_hop(&hit.id);
                                }
                            }
                        }
                    }
                    DockItemKind::FileShelf => {
                        // Focus/minimize running default file manager if absorbed, otherwise launch it
                        if let Some(action) = self.app_tracker.activate_absorbed() {
                            if matches!(action, AppClickAction::Minimize(_)) {
                                self.bounces.trigger_dip(&hit.id);
                            } else {
                                self.bounces.trigger_hop(&hit.id);
                            }
                        } else {
                            self.bounces.trigger_hop(&hit.id);
                            launch_shell_target(&self.default_file_manager.exe_path, None);
                        }
                    }
                    DockItemKind::MediaPill | DockItemKind::Widget { .. } => {
                        self.bounces.trigger_hop(&hit.id);
                        let wid = match &hit.kind {
                            DockItemKind::MediaPill => "media",
                            DockItemKind::Widget { widget_id } => widget_id.as_str(),
                            _ => "",
                        };
                        let cmd = self.widgets.dispatch_action(wid, &WidgetAction::Click);
                        self.execute_widget_command(cmd, Some((mon, anchor, mon_rect)));
                    }
                }
            }
            NativeMouseButton::Middle => match &hit.kind {
                DockItemKind::App { app_id, .. } => {
                    if let Some(grp) = self
                        .app_tracker
                        .groups()
                        .iter()
                        .find(|g| g.app_id == *app_id)
                    {
                        if let Some(win) = grp.windows.first() {
                            let _ = audio::toggle_pid_mute(win.pid);
                        }
                    }
                }
                DockItemKind::ControlCenter => {
                    if let Ok(res) = audio::toggle_master_mute() {
                        let cc = &mut self.popups.state_mut().control_center;
                        cc.master_volume = res.volume.clamp(0.0, 1.0);
                        cc.master_muted = res.muted;
                        if let Some(cb) = &self.callbacks.on_volume_changed {
                            cb(res.volume, res.muted);
                        }
                    }
                }
                _ => {}
            },
            NativeMouseButton::Right => {
                // Lucent-style Liquid Glass right-click context menu
                let ctx_menu = &mut self.popups.state_mut().context_menu;
                match &hit.kind {
                    DockItemKind::App {
                        app_id,
                        pinned,
                        running,
                        ..
                    } => {
                        let grp = self
                            .app_tracker
                            .groups()
                            .iter()
                            .find(|g| g.app_id == *app_id);
                        let exe_path = grp.map(|g| g.exe_path.clone()).unwrap_or_default();
                        let hwnd = grp.and_then(|g| g.windows.first().map(|w| w.hwnd));
                        let pid = grp.and_then(|g| g.windows.first().map(|w| w.pid));
                        ctx_menu.open_for_target(crate::popups::ContextMenuTarget::App {
                            app_id: app_id.clone(),
                            exe_path,
                            pinned: *pinned,
                            running: *running,
                            hwnd,
                            pid,
                        });
                    }
                    DockItemKind::Widget { widget_id } if widget_id == "photo_gif" => {
                        ctx_menu.open_for_target(
                            crate::popups::ContextMenuTarget::PhotoGifWidget {
                                current_aspect: self.config.widgets.photo_gif_aspect.clone(),
                            },
                        );
                    }
                    _ => {
                        ctx_menu.open_for_dock_bar(self.config.auto_hide);
                    }
                }
                self.popup_anchor_monitor = Some(mon);
                let _ = self.popups.open_at(
                    PopupKind::ContextMenu,
                    self.config.edge,
                    anchor,
                    mon_rect,
                    Instant::now(),
                );
            }
        }
    }

    fn handle_scroll(&mut self, hwnd: isize, delta_y: f32) {
        if delta_y.abs() < f32::EPSILON {
            return;
        }
        if let Some(pw) = &self.popup_window {
            if pw.hwnd == hwnd {
                self.popups.handle_scroll(delta_y);
                return;
            }
        }
        let Some(ms) = self.surfaces.get(&hwnd) else {
            return;
        };
        let Some([cx, cy]) = ms.cursor_local_logical else {
            return;
        };
        let mon_x = cx + ms.strip.origin_logical[0];
        let mon_y = cy + ms.strip.origin_logical[1];
        let Some(hit) = layout::hit_test(&ms.last_layout, mon_x, mon_y).cloned() else {
            return;
        };

        match &hit.kind {
            DockItemKind::App { app_id, .. } if self.config.per_app_scroll_volume => {
                if let Some(grp) = self
                    .app_tracker
                    .groups()
                    .iter()
                    .find(|g| g.app_id == *app_id)
                {
                    if let Some(win) = grp.windows.first() {
                        let _ = audio::adjust_pid_volume_scroll(win.pid, delta_y, 0.05);
                    }
                }
            }
            DockItemKind::ControlCenter => {
                if let Ok(res) = audio::adjust_master_volume_scroll(delta_y, 0.05) {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.master_volume = res.volume.clamp(0.0, 1.0);
                    cc.master_muted = res.muted;
                    if let Some(cb) = &self.callbacks.on_volume_changed {
                        cb(res.volume, res.muted);
                    }
                }
            }
            DockItemKind::Widget { widget_id } => {
                let cmd = self
                    .widgets
                    .dispatch_action(widget_id, &WidgetAction::Scroll(delta_y));
                self.execute_widget_command(cmd, None);
            }
            _ => {}
        }
    }

    fn handle_keyboard_input(&mut self, hwnd: isize, key: PopupKey) {
        if let Some(pw) = &self.popup_window {
            if pw.hwnd == hwnd {
                let action = self.popups.handle_key(key, Instant::now());
                self.execute_popup_action(action);
                return;
            }
        }
        if let Some(sw) = &self.switcher_window {
            if sw.hwnd == hwnd {
                match key {
                    PopupKey::Escape => {
                        let action = self.switcher.cancel();
                        self.execute_switcher_action(action);
                    }
                    PopupKey::Enter => {
                        let action = self.switcher.release_alt(Instant::now());
                        self.execute_switcher_action(action);
                    }
                    PopupKey::Tab | PopupKey::Right => {
                        self.switcher.step_tab(false);
                    }
                    PopupKey::Left => {
                        self.switcher.step_tab(true);
                    }
                    _ => {}
                }
            }
        }
    }

    fn execute_switcher_action(&mut self, action: SwitcherAction) {
        match action {
            SwitcherAction::CommitSwitch(hwnd) | SwitcherAction::QuickSwitch(hwnd) => {
                crate::switcher::activate_window(hwnd);
                self.switcher_window = None;
            }
            SwitcherAction::CloseWindow(hwnd) => {
                crate::switcher::close_window(hwnd);
                if !self.switcher.is_visible() {
                    self.switcher_window = None;
                }
            }
            SwitcherAction::Cancelled => {
                self.switcher_window = None;
            }
            _ => {}
        }
    }

    fn execute_popup_action(&mut self, action: PopupAction) {
        match action {
            PopupAction::None => {}
            PopupAction::ClosePopup => {
                diag_log("POPUP_ACTION ClosePopup");
                self.popups.close_at(Instant::now());
            }
            PopupAction::LaunchApp { path, args } => {
                diag_log(&format!("POPUP_ACTION LaunchApp path={path}"));
                launch_shell_target(&path, args.as_deref());
            }
            PopupAction::OpenPath(path) => {
                diag_log(&format!("POPUP_ACTION OpenPath path={path}"));
                launch_shell_target(&path, None);
            }
            PopupAction::OpenUrl(url) => {
                diag_log(&format!("POPUP_ACTION OpenUrl url={url}"));
                launch_shell_target(&url, None);
            }
            PopupAction::OpenSettings => {
                diag_log("POPUP_ACTION OpenSettings");
                if let Some(cb) = &self.callbacks.on_open_settings {
                    cb();
                }
            }
            PopupAction::OpenSettingsAt { section } => {
                diag_log(&format!("POPUP_ACTION OpenSettingsAt section={section}"));
                if let Some(cb) = &self.callbacks.on_open_settings_at {
                    cb(section);
                } else if let Some(cb) = &self.callbacks.on_open_settings {
                    cb();
                }
            }
            PopupAction::PowerCommand(power) => {
                diag_log(&format!("POPUP_ACTION PowerCommand power={power:?}"));
                execute_power_action(power);
            }
            PopupAction::SetMasterVolume(vol) => {
                if let Ok(applied) = audio::set_master_volume(vol) {
                    let muted = audio::get_master_volume().map(|(_, m)| m).unwrap_or(false);
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.master_volume = applied.clamp(0.0, 1.0);
                    cc.master_muted = muted;
                    if let Some(cb) = &self.callbacks.on_volume_changed {
                        cb(applied, muted);
                    }
                }
            }
            PopupAction::ToggleMasterMute => {
                diag_log("POPUP_ACTION ToggleMasterMute");
                if let Ok(res) = audio::toggle_master_mute() {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.master_volume = res.volume.clamp(0.0, 1.0);
                    cc.master_muted = res.muted;
                    if let Some(cb) = &self.callbacks.on_volume_changed {
                        cb(res.volume, res.muted);
                    }
                }
            }
            PopupAction::SetAppVolume { pid, volume } => {
                let _ = audio::set_pid_volume(pid, volume);
            }
            PopupAction::ToggleAppMute(pid) => {
                diag_log(&format!("POPUP_ACTION ToggleAppMute pid={pid}"));
                let _ = audio::toggle_pid_mute(pid);
            }
            PopupAction::DismissNotification(id) => {
                diag_log(&format!("POPUP_ACTION DismissNotification id={id}"));
                self.popups
                    .state_mut()
                    .notifications
                    .items
                    .retain(|n| n.id != id);
            }
            PopupAction::ClearAllNotifications => {
                diag_log("POPUP_ACTION ClearAllNotifications");
                self.popups.state_mut().notifications.items.clear();
            }
            PopupAction::ActivateTrayApp {
                pid,
                exe_path,
                tray_hwnd,
                uid,
                callback_msg,
                version,
            } => {
                diag_log(&format!(
                    "POPUP_ACTION ActivateTrayApp pid={pid} tray_hwnd={tray_hwnd} ver={version} exe={exe_path}"
                ));
                if crate::tray_apps::can_send_tray_icon_click(tray_hwnd, callback_msg) {
                    crate::tray_apps::prepare_tray_icon_foreground(tray_hwnd, pid);
                    self.popups.close_at(Instant::now());
                    self.popup_window = None;
                    if crate::tray_apps::send_tray_icon_click(
                        tray_hwnd,
                        pid,
                        uid,
                        callback_msg,
                        version,
                        false,
                    ) {
                        return;
                    }
                }
                let _ = crate::tray_apps::activate_tray_app(pid, &exe_path);
            }
            PopupAction::OpenWindowsTray => {
                diag_log("POPUP_ACTION OpenWindowsTray");
                let _ = crate::tray_apps::open_native_windows_tray_overflow();
            }
            PopupAction::EndTask { pid, exe_path } => {
                diag_log(&format!(
                    "POPUP_ACTION EndTask pid={pid:?} exe={exe_path}"
                ));
                if os_actions::end_task_process(pid, &exe_path) {
                    let _ = self.app_tracker.refresh();
                }
            }
            PopupAction::OpenFileLocation(exe_path) => {
                diag_log(&format!("POPUP_ACTION OpenFileLocation path={exe_path}"));
                let _ = os_actions::open_file_location(&exe_path);
            }
            PopupAction::RunAsAdmin(exe_path) => {
                diag_log(&format!("POPUP_ACTION RunAsAdmin path={exe_path}"));
                let _ = os_actions::run_as_administrator(&exe_path);
            }
            PopupAction::SetPhotoGifAspect(aspect) => {
                diag_log(&format!("POPUP_ACTION SetPhotoGifAspect aspect={aspect}"));
                self.config.widgets.photo_gif_aspect = aspect;
                if let Ok(mut guard) = self.shared_config.write() {
                    guard.widgets.photo_gif_aspect = self.config.widgets.photo_gif_aspect.clone();
                }
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::ChoosePhotoGif => {
                if let Some(path) = os_actions::pick_image_or_gif_file() {
                    let _ = self.widgets.dispatch_action(
                        "photo_gif",
                        &WidgetAction::Custom {
                            name: "set_media_path".to_string(),
                            payload: path,
                        },
                    );
                }
            }
            PopupAction::ClearPhotoGif => {
                let _ = self
                    .widgets
                    .dispatch_action("photo_gif", &WidgetAction::Trigger("clear_photo_gif".into()));
            }
            PopupAction::WidgetAction { widget_id, command } => {
                diag_log(&format!(
                    "POPUP_ACTION WidgetAction widget={widget_id} command={command}"
                ));
                if widget_id == "photo_gif" && command == "choose_photo_gif" {
                    if let Some(path) = os_actions::pick_image_or_gif_file() {
                        let _ = self.widgets.dispatch_action(
                            "photo_gif",
                            &WidgetAction::Custom {
                                name: "set_media_path".to_string(),
                                payload: path,
                            },
                        );
                    }
                } else {
                    let cmd = self
                        .widgets
                        .dispatch_action(&widget_id, &WidgetAction::Trigger(command));
                    self.execute_widget_command(cmd, None);
                }
            }
            PopupAction::PinApp(exe_path) => {
                if !exe_path.is_empty() && !self.config.pinned_apps.contains(&exe_path) {
                    self.config.pinned_apps.push(exe_path);
                    self.app_tracker
                        .set_pinned_apps(self.config.pinned_apps.clone());
                    if let Some(cb) = &self.callbacks.on_config_changed {
                        cb(self.config.clone());
                    }
                }
            }
            PopupAction::UnpinApp(app_id) => {
                self.config
                    .pinned_apps
                    .retain(|p| !crate::apps::normalize_app_id(p).eq_ignore_ascii_case(&app_id));
                self.app_tracker
                    .set_pinned_apps(self.config.pinned_apps.clone());
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::ToggleMinimizeWindow(hwnd) => {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
                    if IsIconic(HWND(hwnd as *mut core::ffi::c_void)).as_bool() {
                        let _ = crate::apps::focus_window(hwnd);
                    } else {
                        let _ = crate::apps::minimize_window(hwnd);
                    }
                }
            }
            PopupAction::FocusWindow(hwnd) => {
                let _ = crate::apps::focus_window(hwnd);
            }
            PopupAction::CloseAppWindow(hwnd) => {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    let _ = PostMessageW(
                        HWND(hwnd as *mut core::ffi::c_void),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            PopupAction::ToggleAutoHide => {
                self.config.auto_hide = !self.config.auto_hide;
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::ReloadDock => {
                self.needs_rebuild_windows = true;
            }
            PopupAction::QuitApp => {
                if let Some(cb) = &self.callbacks.on_quit_app {
                    cb();
                }
            }
            PopupAction::SelectAudioOutput(id) => {
                if let Err(e) = audio::set_default_audio_output(&id) {
                    diag_log(&format!("AUDIO_OUTPUT switch failed id={id}: {e}"));
                } else {
                    diag_log(&format!("AUDIO_OUTPUT switched id={id}"));
                }
            }
            PopupAction::SelectAudioInput(id) => {
                if let Err(e) = audio::set_default_audio_input(&id) {
                    diag_log(&format!("AUDIO_INPUT switch failed id={id}: {e}"));
                } else {
                    diag_log(&format!("AUDIO_INPUT switched id={id}"));
                }
            }
            PopupAction::OpenWindowsSettings(uri) => {
                diag_log(&format!("POPUP_ACTION OpenWindowsSettings uri={uri}"));
                os_actions::open_ms_settings(&uri);
            }
            PopupAction::RefreshWifiNetworks => {
                let (tx, rx) = mpsc::channel();
                self.wifi_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-wifi-scan".to_string())
                    .spawn(move || {
                        let _ = tx.send(os_actions::list_wifi_networks());
                    });
            }
            PopupAction::ConnectWifi { ssid, password } => {
                diag_log(&format!(
                    "POPUP_ACTION ConnectWifi ssid={ssid} has_pw={}",
                    password.is_some()
                ));
                os_actions::connect_wifi_network_async(ssid, password);
                // Re-scan after a short delay so the UI reflects the new connection
                let (tx, rx) = mpsc::channel();
                self.wifi_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-wifi-rescan".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1800));
                        let _ = tx.send(os_actions::list_wifi_networks());
                    });
            }
            PopupAction::DisconnectWifi => {
                diag_log("POPUP_ACTION DisconnectWifi");
                os_actions::disconnect_wifi_async();
                let (tx, rx) = mpsc::channel();
                self.wifi_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-wifi-rescan".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1200));
                        let _ = tx.send(os_actions::list_wifi_networks());
                    });
            }
            PopupAction::RefreshBluetoothDevices => {
                let (tx, rx) = mpsc::channel();
                self.bt_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-bt-scan".to_string())
                    .spawn(move || {
                        let _ = tx.send(os_actions::list_bluetooth_devices());
                    });
            }
            PopupAction::ToggleBluetoothDevice { id, connect } => {
                diag_log(&format!(
                    "POPUP_ACTION ToggleBluetoothDevice connect={connect}"
                ));
                os_actions::toggle_bluetooth_device_async(id, connect);
                let (tx, rx) = mpsc::channel();
                self.bt_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-bt-rescan".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1500));
                        let _ = tx.send(os_actions::list_bluetooth_devices());
                    });
            }
            PopupAction::ToggleNightLight(on) => {
                os_actions::set_night_light_async(on);
                diag_log(&format!("POPUP_ACTION ToggleNightLight on={on}"));
            }
            PopupAction::ToggleAirplaneMode(on) => {
                os_actions::set_airplane_mode_async(on);
                diag_log(&format!("POPUP_ACTION ToggleAirplaneMode on={on}"));
            }
            PopupAction::ToggleHotspot(on) => {
                os_actions::set_hotspot_async(on);
                diag_log(&format!("POPUP_ACTION ToggleHotspot on={on}"));
            }
            PopupAction::CopyToClipboard(text) => match os_actions::copy_text_to_clipboard(&text) {
                Ok(()) => diag_log(&format!("POPUP_ACTION CopyToClipboard len={}", text.len())),
                Err(e) => diag_log(&format!("POPUP_ACTION CopyToClipboard failed: {e}")),
            },
            PopupAction::ShowFileProperties(path) => {
                show_file_properties(&path);
            }
            PopupAction::SaveLaunchpadPins(paths) => {
                self.config.launchpad_pinned = Some(paths);
                if let Ok(mut guard) = self.shared_config.write() {
                    guard.launchpad_pinned = self.config.launchpad_pinned.clone();
                }
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::TogglePinToDockByPath(path) => {
                if !path.is_empty() {
                    let target_id = crate::apps::normalize_app_id(&path);
                    let existed = self.config.pinned_apps.iter().any(|p| {
                        p.eq_ignore_ascii_case(&path)
                            || crate::apps::normalize_app_id(p).eq_ignore_ascii_case(&target_id)
                    });
                    if existed {
                        self.config.pinned_apps.retain(|p| {
                            !p.eq_ignore_ascii_case(&path)
                                && !crate::apps::normalize_app_id(p)
                                    .eq_ignore_ascii_case(&target_id)
                        });
                    } else {
                        self.config.pinned_apps.push(path);
                    }
                    self.app_tracker
                        .set_pinned_apps(self.config.pinned_apps.clone());
                    self.popups.state_mut().launchpad.dock_pinned_paths =
                        self.config.pinned_apps.clone();
                    if let Ok(mut guard) = self.shared_config.write() {
                        guard.pinned_apps = self.config.pinned_apps.clone();
                    }
                    if let Some(cb) = &self.callbacks.on_config_changed {
                        cb(self.config.clone());
                    }
                }
            }
            PopupAction::RefreshLaunchpadIndex => {
                let apps = crate::popups::launchpad::index_start_menu_apps();
                self.apply_indexed_start_menu_apps(apps);
                self.trigger_file_index_refresh();
                diag_log("LAUNCHPAD refreshed Start Menu + Spotlight file index");
            }
            PopupAction::ToggleCaffeine(on) => {
                os_actions::set_caffeine(on);
                diag_log(&format!("POPUP_ACTION ToggleCaffeine on={on}"));
            }
            PopupAction::ToggleWifi(on) => {
                os_actions::set_radio_enabled_async(os_actions::RadioTarget::Wifi, on);
                diag_log(&format!("POPUP_ACTION ToggleWifi on={on} (WinRT Radio)"));
            }
            PopupAction::ToggleBluetooth(on) => {
                os_actions::set_radio_enabled_async(os_actions::RadioTarget::Bluetooth, on);
                diag_log(&format!(
                    "POPUP_ACTION ToggleBluetooth on={on} (WinRT Radio)"
                ));
            }
            PopupAction::ToggleDnd(on) => {
                diag_log(&format!("POPUP_ACTION ToggleDnd on={on} (two-way Neux DND)"));
                self.popups.state_mut().control_center.dnd_enabled = on;
                if let Some(cb) = &self.callbacks.on_dnd_changed {
                    cb(on);
                }
            }
            PopupAction::MediaControl(cmd) => {
                diag_log(&format!("POPUP_ACTION MediaControl cmd={cmd:?}"));
                os_actions::send_media_control(cmd);
            }
            PopupAction::ToggleMicMute => {
                diag_log("POPUP_ACTION ToggleMicMute");
                if let Ok(muted) = audio::toggle_mic_mute() {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.mic_muted = muted;
                    if muted {
                        cc.mic_level = 0.0;
                    }
                }
            }
            PopupAction::SetPowerPlan(plan) => {
                diag_log(&format!("POPUP_ACTION SetPowerPlan plan={plan:?}"));
                self.popups.state_mut().control_center.power_plan = plan;
                os_actions::set_power_plan_async(plan);
            }
            PopupAction::SetScenarioProfile(profile) => {
                let key = profile.as_str().to_string();
                diag_log(&format!("POPUP_ACTION SetScenarioProfile profile={key}"));
                self.popups.state_mut().control_center.scenario_profile = profile;
                if let Some(cb) = &self.callbacks.on_scenario_profile_changed {
                    cb(key);
                }
            }
            PopupAction::EmptyRecycleBin => {
                diag_log("POPUP_ACTION EmptyRecycleBin");
                os_actions::empty_recycle_bin_async();
            }
            PopupAction::SaveLaunchpadFolders(folders) => {
                diag_log(&format!(
                    "POPUP_ACTION SaveLaunchpadFolders count={}",
                    folders.len()
                ));
                self.config.launchpad_folders = folders;
                if let Ok(mut guard) = self.shared_config.write() {
                    guard.launchpad_folders = self.config.launchpad_folders.clone();
                }
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::SetBrightness(val) => {
                let pct = (val.clamp(0.0, 1.0) * 100.0).round() as u8;
                os_actions::set_display_brightness_async(pct);
                diag_log(&format!("POPUP_ACTION SetBrightness pct={pct}"));
            }
            PopupAction::SelectCalendarDate { year, month, day } => {
                diag_log(&format!(
                    "POPUP_ACTION SelectCalendarDate {year:04}-{month:02}-{day:02}"
                ));
            }
        }
    }

    fn toggle_detached_media(&mut self) {
        self.detached_media_open = !self.detached_media_open;
        diag_log(&format!(
            "DETACHED_MEDIA toggle open={}",
            self.detached_media_open
        ));
        if self.detached_media_open {
            if matches!(
                self.popups.active_kind(),
                Some(PopupKind::Widget(wid)) if wid == "media"
            ) {
                self.popups.close_at(Instant::now());
            }
        } else {
            self.detached_media = None;
        }
    }

    fn execute_widget_command(
        &mut self,
        cmd: WidgetCommand,
        anchor_ctx: Option<(MonitorDescriptor, PopupRect, PopupRect)>,
    ) {
        match cmd {
            WidgetCommand::None => {}
            WidgetCommand::Redraw => {
                diag_log("WIDGET_CMD Redraw");
            }
            WidgetCommand::OpenAskNeux => {
                diag_log("WIDGET_CMD OpenAskNeux");
                if let Some(cb) = &self.callbacks.on_open_ask_neux {
                    cb();
                }
            }
            WidgetCommand::OpenPopup(widget_id) => {
                if let Some((mon, anchor, mon_rect)) = anchor_ctx {
                    if let Some(model) = self.widgets.build_popup(widget_id) {
                        let layout = build_widget_bento_layout(
                            &model,
                            &PopupTheme::from_glass_config(&self.config.glass),
                            None,
                        );
                        self.popups.state_mut().widget_size = layout.draw_list.size;
                    }
                    self.popup_anchor_monitor = Some(mon);
                    self.popup_anchor_ctx = Some((anchor, mon_rect));
                    diag_log(&format!(
                        "WIDGET_CMD OpenPopup widget={widget_id} size={:.0}x{:.0}",
                        self.popups.state().widget_size[0],
                        self.popups.state().widget_size[1]
                    ));
                    let _ = self.popups.toggle(
                        PopupKind::Widget(widget_id.to_string()),
                        self.config.edge,
                        anchor,
                        mon_rect,
                        Instant::now(),
                    );
                }
            }
            WidgetCommand::ClosePopup => {
                diag_log("WIDGET_CMD ClosePopup");
                self.popups.close_at(Instant::now());
            }
            WidgetCommand::OpenPath(path) => {
                let s = path.to_string_lossy().to_string();
                diag_log(&format!("WIDGET_CMD OpenPath path={s}"));
                launch_shell_target(&s, None);
            }
            WidgetCommand::OpenUrl(url) => {
                diag_log(&format!("WIDGET_CMD OpenUrl url={url}"));
                launch_shell_target(&url, None);
            }
            WidgetCommand::LaunchExecutable { path, args } => {
                let s = path.to_string_lossy().to_string();
                let arg_str = if args.is_empty() {
                    None
                } else {
                    Some(args.join(" "))
                };
                diag_log(&format!(
                    "WIDGET_CMD LaunchExecutable path={s} args={args:?}"
                ));
                launch_shell_target(&s, arg_str.as_deref());
            }
            WidgetCommand::CopyToClipboard(text) | WidgetCommand::PasteText(text) => {
                match os_actions::copy_text_to_clipboard(&text) {
                    Ok(()) => diag_log(&format!(
                        "WIDGET_CMD CopyToClipboard len={}",
                        text.len()
                    )),
                    Err(e) => diag_log(&format!("WIDGET_CMD CopyToClipboard failed: {e}")),
                }
            }
            WidgetCommand::SwitchWorkspace(idx) => {
                let delta = idx as i32 - self.current_workspace_index as i32;
                if delta != 0 {
                    os_actions::switch_virtual_desktop(delta);
                }
                self.current_workspace_index = idx;
                diag_log(&format!(
                    "WIDGET_CMD SwitchWorkspace idx={idx} delta={delta}"
                ));
            }
            WidgetCommand::CreateWorkspace => {
                os_actions::create_virtual_desktop();
                self.current_workspace_index += 1;
                diag_log(&format!(
                    "WIDGET_CMD CreateWorkspace idx={}",
                    self.current_workspace_index
                ));
            }
            WidgetCommand::MediaControl(media_cmd) => {
                diag_log(&format!("WIDGET_CMD MediaControl cmd={media_cmd:?}"));
                os_actions::send_media_control(media_cmd);
            }
            WidgetCommand::DetachLyricsPlayer => {
                diag_log("WIDGET_CMD DetachLyricsPlayer");
                self.toggle_detached_media();
            }
            WidgetCommand::RunAutomation(rule_id) => {
                diag_log(&format!("WIDGET_CMD RunAutomation rule={rule_id}"));
            }
            WidgetCommand::ClearRam => {
                let trimmed = os_actions::clear_ram_working_sets();
                diag_log(&format!("WIDGET_CMD ClearRam trimmed={trimmed}"));
            }
            WidgetCommand::Batch(cmds) => {
                for c in cmds {
                    self.execute_widget_command(c, anchor_ctx.clone());
                }
            }
        }
    }

    fn next_frame_delay(&self) -> Duration {
        if !self.config.enabled || self.surfaces.is_empty() {
            return Duration::from_millis(250);
        }
        let any_dock_hover_moving = self.surfaces.values().any(|s| {
            s.cursor_local_logical.is_some()
                && (s.cursor_velocity[0].abs() > 0.5 || s.cursor_velocity[1].abs() > 0.5)
        });
        let any_dock_hover_settled = self
            .surfaces
            .values()
            .any(|s| s.cursor_local_logical.is_some());
        let popup_animating = self.popup_window.as_ref().is_some_and(|pw| {
            pw.open_anim < 0.995 || pw.open_vel.abs() > 0.01 || self.popup_dragging_left
        });
        let detached_animating = self.detached_media.as_ref().is_some_and(|dm| {
            dm.dragging || dm.open_anim < 0.995 || dm.open_vel.abs() > 0.01
        });
        let any_anim = !self.bounces.is_idle()
            || self.genie.is_animating()
            || self.last_scroll_active
            || self.last_slide_active
            || self.widget_drag.is_some()
            || self.active_preview.is_some()
            || self.switcher_window.is_some()
            || self
                .surfaces
                .values()
                .any(|s| s.hide_progress > 0.002 && s.hide_progress < 0.998);

        if any_dock_hover_moving || popup_animating || detached_animating || any_anim {
            Duration::from_millis(8) // ~120 FPS responsive hover / spring animation
        } else if any_dock_hover_settled || self.last_widgets_dirty {
            Duration::from_millis(33) // ~30 FPS for stationary hover / animated GIFs
        } else if self.surfaces.values().all(|s| s.fullscreen_hidden) {
            Duration::from_millis(250) // 0% GPU while fullscreen
        } else if self.surfaces.values().all(|s| s.was_fully_hidden) {
            Duration::from_millis(100) // 10 Hz edge-poll while auto-hidden (~0% CPU, 0% GPU)
        } else {
            Duration::from_millis(250) // 4 Hz idle (wakes instantly on any Win32 input/event)
        }
    }
    fn handle_native_event(&mut self, event: NativeEvent) {
        self.popup_dirty = true;
        for ms in self.surfaces.values_mut() {
            ms.needs_redraw = true;
        }
        match event {
            NativeEvent::CursorMoved { hwnd, x_px, y_px } => {
                if let Some(dm) = self.detached_media.as_mut() {
                    if dm.hwnd == hwnd {
                        let scale = dm.monitor.scale_factor.max(1.0);
                        dm.cursor_local_logical = Some([x_px / scale, y_px / scale]);
                        if dm.dragging {
                            if let Some((gx, gy)) = get_cursor_pos_px() {
                                let nx = dm.drag_start_win_px.0 + (gx - dm.drag_start_cursor_px.0);
                                let ny = dm.drag_start_win_px.1 + (gy - dm.drag_start_cursor_px.1);
                                if (nx - dm.x_px).abs() > 1 || (ny - dm.y_px).abs() > 1 {
                                    dm.drag_moved = true;
                                    dm.x_px = nx;
                                    dm.y_px = ny;
                                    dm.window.set_position(nx, ny);
                                    self.detached_media_pos_px = Some((nx, ny));
                                }
                            }
                        }
                        return;
                    }
                }
                if let Some(pw) = self.popup_window.as_mut() {
                    if pw.hwnd == hwnd {
                        let scale = pw.monitor.scale_factor.max(1.0);
                        let cx = x_px / scale;
                        let cy = y_px / scale;
                        pw.cursor_local_logical = Some([cx, cy]);
                        let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                        let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                        self.popups.handle_pointer_move(lx, ly);
                        if self.popup_dragging_left
                            && self.popups.active_kind() == Some(&PopupKind::ControlCenter)
                        {
                            if let Some(action) =
                                self.popups.state_mut().control_center.update_slider_drag(lx)
                            {
                                self.execute_popup_action(action);
                            }
                        }
                        return;
                    }
                }
                if let Some(sw) = self.switcher_window.as_mut() {
                    if sw.hwnd == hwnd {
                        let scale = sw.scale.max(1.0);
                        sw.cursor_local_logical = Some([x_px / scale, y_px / scale]);
                        return;
                    }
                }
                if let Some(ms) = self.surfaces.get_mut(&hwnd) {
                    let scale = ms.monitor.scale_factor.max(1.0);
                    let lx = x_px / scale;
                    let ly = y_px / scale;
                    ms.cursor_local_logical = Some([lx, ly]);
                    let mon_x = lx + ms.strip.origin_logical[0];
                    let mon_y = ly + ms.strip.origin_logical[1];
                    if let Some((drag_hwnd, ref drag_wid, start_pos, ref mut moved)) =
                        self.widget_drag
                    {
                        if drag_hwnd == hwnd {
                            let dist = ((mon_x - start_pos[0]).powi(2)
                                + (mon_y - start_pos[1]).powi(2))
                            .sqrt();
                            if dist >= 10.0 {
                                *moved = true;
                            }
                            if *moved {
                                let layout = &ms.last_layout;
                                if let Some(target_item) =
                                    layout.items.iter().find(|it| it.base_rect.contains(mon_x, mon_y))
                                {
                                    let tw = target_item.id.as_str();
                                    if tw != drag_wid.as_str()
                                        && dock_zone_for_id(drag_wid.as_str())
                                            == dock_zone_for_id(tw)
                                    {
                                        if self.config.item_order.is_empty() {
                                            self.config.item_order = layout
                                                .items
                                                .iter()
                                                .map(|it| it.id.clone())
                                                .collect();
                                        }
                                        for id in [drag_wid.as_str(), tw] {
                                            if !self.config.item_order.iter().any(|s| s == id) {
                                                self.config.item_order.push(id.to_string());
                                            }
                                        }
                                        if let (Some(a), Some(b)) = (
                                            self.config
                                                .item_order
                                                .iter()
                                                .position(|s| s == drag_wid),
                                            self.config.item_order.iter().position(|s| s == tw),
                                        ) {
                                            self.config.item_order.swap(a, b);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            NativeEvent::CursorLeft { hwnd } => {
                if let Some(dm) = self.detached_media.as_mut() {
                    if dm.hwnd == hwnd {
                        if !dm.dragging {
                            dm.cursor_local_logical = None;
                        }
                        return;
                    }
                }
                if let Some(pw) = self.popup_window.as_mut() {
                    if pw.hwnd == hwnd {
                        pw.cursor_local_logical = None;
                        self.popup_dragging_left = false;
                        self.popups.state_mut().control_center.end_slider_drag();
                        return;
                    }
                }
                if let Some(sw) = self.switcher_window.as_mut() {
                    if sw.hwnd == hwnd {
                        sw.cursor_local_logical = None;
                        return;
                    }
                }
                if let Some(ms) = self.surfaces.get_mut(&hwnd) {
                    ms.cursor_local_logical = None;
                }
            }
            NativeEvent::FocusLost { hwnd } => {
                if let Some(pw) = &self.popup_window {
                    if pw.hwnd == hwnd && pw.opened_at.elapsed() >= Duration::from_millis(180) {
                        self.popup_dragging_left = false;
                        self.popups.state_mut().control_center.end_slider_drag();
                        self.popups.close_at(Instant::now());
                    }
                }
            }
            NativeEvent::MouseDown { hwnd, button } => {
                if button == NativeMouseButton::Left {
                    if let Some(dm) = self.detached_media.as_mut() {
                        if dm.hwnd == hwnd {
                            let scale = dm.monitor.scale_factor.max(1.0);
                            let local_cursor = dm.cursor_local_logical.or_else(|| {
                                get_cursor_pos_px().map(|(gx, gy)| {
                                    [
                                        (gx - dm.x_px) as f32 / scale,
                                        (gy - dm.y_px) as f32 / scale,
                                    ]
                                })
                            });
                            let hit_interactive = local_cursor.is_some_and(|[cx, cy]| {
                                let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                                let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                                if let Some(model) = self.widgets.build_popup("media") {
                                    let popup_theme =
                                        PopupTheme::from_glass_config(&self.config.glass);
                                    let layout = build_detached_media_layout(
                                        &model,
                                        &popup_theme,
                                        Some([lx, ly]),
                                    );
                                    hit_test_widget_bento(&layout, lx, ly).is_some()
                                } else {
                                    false
                                }
                            });
                            if !hit_interactive {
                                dm.dragging = true;
                                dm.drag_moved = false;
                                dm.drag_start_cursor_px =
                                    get_cursor_pos_px().unwrap_or((dm.x_px, dm.y_px));
                                dm.drag_start_win_px = (dm.x_px, dm.y_px);
                            }
                            return;
                        }
                    }
                    if let Some(ms) = self.surfaces.get(&hwnd) {
                        let scale = ms.monitor.scale_factor.max(1.0);
                        let local = ms.cursor_local_logical.or_else(|| {
                            get_cursor_pos_px().map(|(gx, gy)| {
                                [
                                    (gx - ms.strip.x_px) as f32 / scale,
                                    (gy - ms.strip.y_px) as f32 / scale,
                                ]
                            })
                        });
                        if let Some([cx, cy]) = local {
                            let layout = &ms.last_layout;
                            let mon_x = cx + ms.strip.origin_logical[0];
                            let mon_y = cy + ms.strip.origin_logical[1];
                            if let Some(hit) = layout
                                .items
                                .iter()
                                .find(|it| it.visual_rect.contains(mon_x, mon_y) || it.base_rect.contains(mon_x, mon_y))
                            {
                                self.widget_drag =
                                    Some((hwnd, hit.id.clone(), [mon_x, mon_y], false));
                            }
                        }
                    }
                    if let Some(pw) = &self.popup_window {
                        if pw.hwnd == hwnd {
                            self.popup_dragging_left = true;
                            let scale = pw.monitor.scale_factor.max(1.0);
                            let local_cursor = pw.cursor_local_logical.or_else(|| {
                                get_cursor_pos_px().map(|(gx, gy)| {
                                    [
                                        (gx - pw.x_px) as f32 / scale,
                                        (gy - pw.y_px) as f32 / scale,
                                    ]
                                })
                            });
                            if let Some([cx, cy]) = local_cursor {
                                let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                                let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                                if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                                    if let Some(action) = self
                                        .popups
                                        .state_mut()
                                        .control_center
                                        .begin_slider_drag(lx, ly)
                                    {
                                        self.execute_popup_action(action);
                                    }
                                } else if self.popups.active_kind() == Some(&PopupKind::Launchpad) {
                                    self.popups.state_mut().launchpad.begin_drag(lx, ly);
                                }
                            }
                        }
                    }
                }
            }
            NativeEvent::MouseUp { hwnd, button } => {
                if button == NativeMouseButton::Left {
                    if let Some(dm) = self.detached_media.as_mut() {
                        if dm.hwnd == hwnd && dm.dragging {
                            let moved = dm.drag_moved;
                            dm.dragging = false;
                            dm.drag_moved = false;
                            if moved {
                                return;
                            }
                        }
                    }
                    if let Some((drag_hwnd, _, _, moved)) = self.widget_drag.take() {
                        if drag_hwnd == hwnd && moved {
                            if let Ok(mut guard) = self.shared_config.write() {
                                guard.item_order = self.config.item_order.clone();
                            }
                            if let Some(cb) = &self.callbacks.on_config_changed {
                                cb(self.config.clone());
                            }
                            return;
                        }
                    }
                    self.popup_dragging_left = false;
                    if self.popup_window.as_ref().is_some_and(|pw| pw.hwnd == hwnd) {
                        if self.popups.state_mut().control_center.end_slider_drag() {
                            return;
                        }
                        if self.popups.active_kind() == Some(&PopupKind::Launchpad) {
                            if let Some(action) = self.popups.state_mut().launchpad.end_drag() {
                                self.execute_popup_action(action);
                                return;
                            }
                        }
                    }
                }
                self.handle_click(hwnd, button);
            }
            NativeEvent::MouseWheel { hwnd, delta_lines } => {
                self.handle_scroll(hwnd, delta_lines);
            }
            NativeEvent::Key { hwnd, key } => {
                self.handle_keyboard_input(hwnd, key);
            }
            NativeEvent::Paint { .. } => {}
        }
    }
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

fn rgba_to_premul_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3] as u16;
        dst[0] = ((src[2] as u16 * a + 127) / 255) as u8;
        dst[1] = ((src[1] as u16 * a + 127) / 255) as u8;
        dst[2] = ((src[0] as u16 * a + 127) / 255) as u8;
        dst[3] = src[3];
    }
    out
}

fn hash_str_u64(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn hash_bytes_u64(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    for chunk in bytes.chunks(64).take(64) {
        chunk.hash(&mut h);
    }
    h.finish()
}

fn snapshot_trigger_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-snap.trigger")
}

fn snapshot_dock_png_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-snap.png")
}

fn snapshot_popup_png_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-popup.png")
}

#[cfg(windows)]
fn query_window_aspect_ratio(hwnd: isize) -> f32 {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    if hwnd == 0 {
        return 16.0 / 9.0;
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(HWND(hwnd as *mut core::ffi::c_void), &mut rc) }.is_ok() {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w > 32.0 && h > 32.0 {
            return (w / h).clamp(0.55, 2.4);
        }
    }
    16.0 / 9.0
}

#[cfg(not(windows))]
fn query_window_aspect_ratio(_hwnd: isize) -> f32 {
    16.0 / 9.0
}

#[cfg(windows)]
#[allow(dead_code)]
fn query_window_rect_logical(hwnd: isize, mon: &MonitorDescriptor) -> Option<[f32; 4]> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    if hwnd == 0 {
        return None;
    }
    let mut rc = RECT::default();
    unsafe { GetWindowRect(HWND(hwnd as *mut core::ffi::c_void), &mut rc).ok()? };
    let s = mon.scale_factor.max(1.0);
    Some([
        (rc.left - mon.bounds.left) as f32 / s,
        (rc.top - mon.bounds.top) as f32 / s,
        (rc.right - rc.left).max(1) as f32 / s,
        (rc.bottom - rc.top).max(1) as f32 / s,
    ])
}

#[cfg(not(windows))]
fn query_window_rect_logical(_hwnd: isize, _mon: &MonitorDescriptor) -> Option<[f32; 4]> {
    None
}

#[cfg(windows)]
fn launch_shell_target(target: &str, args: Option<&str>) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let params_buf: Option<Vec<u16>> = args.map(|a| a.encode_utf16().chain(std::iter::once(0)).collect());
    let params_ptr = params_buf
        .as_ref()
        .map(|b| PCWSTR(b.as_ptr()))
        .unwrap_or(PCWSTR::null());

    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            params_ptr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(not(windows))]
fn launch_shell_target(_target: &str, _args: Option<&str>) {}

#[cfg(windows)]
fn show_file_properties(target: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    if target.trim().is_empty() {
        return;
    }
    let verb: Vec<u16> = "properties\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOW.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

#[cfg(not(windows))]
fn show_file_properties(_target: &str) {}

#[cfg(windows)]
fn execute_power_action(action: PowerAction) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    match action {
        PowerAction::Lock => {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["user32.dll,LockWorkStation"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        PowerAction::Sleep => {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        PowerAction::Restart => {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/r", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        PowerAction::Shutdown => {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/s", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
}

#[cfg(not(windows))]
fn execute_power_action(_action: PowerAction) {}

/// Collect up to `limit` recently opened files from Windows' `%APPDATA%\Microsoft\Windows\Recent`
/// folder (sorted newest-first) for Spotlight quick access.
fn collect_recent_files(limit: usize) -> Vec<SpotlightItem> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Vec::new();
    };
    let recent_dir = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Recent");
    let Ok(entries) = std::fs::read_dir(&recent_dir) else {
        return Vec::new();
    };
    let mut dated: Vec<(std::time::SystemTime, String, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let title = stem.trim();
        if title.is_empty() {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        dated.push((modified, title.to_string(), path.to_string_lossy().to_string()));
    }
    dated.sort_by(|a, b| b.0.cmp(&a.0));
    dated
        .into_iter()
        .take(limit)
        .map(|(_, title, path)| SpotlightItem::file(title, path))
        .collect()
}

/// Locked 3-zone Dock partition:
/// - `0`: Left system icons (`sys:launchpad`, `sys:spotlight`)
/// - `1`: Center applications (`app:*`)
/// - `2`: Right widgets, Control Center, and Clock (`widget:*`, `sys:control_center`, `sys:clock`)
fn dock_zone_for_id(id: &str) -> u8 {
    if matches!(id, "sys:launchpad" | "sys:spotlight") {
        0
    } else if id.starts_with("app:") {
        1
    } else {
        2
    }
}

/// Apply saved `item_order` strictly within each of the 3 locked Dock zones so newly opened
/// apps always land at the end of the center Apps zone instead of jumping past widgets/clock.
fn sort_dock_items_by_zone(items: &mut [DockItemInput], item_order: &[String]) {
    if item_order.is_empty() {
        items.sort_by_key(|it| dock_zone_for_id(&it.id));
        return;
    }
    items.sort_by_key(|it| {
        let zone = dock_zone_for_id(&it.id);
        let pos = item_order
            .iter()
            .position(|id| id == &it.id)
            .unwrap_or(usize::MAX);
        (zone, pos)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_item(id: &str, kind: DockItemKind) -> DockItemInput {
        DockItemInput {
            id: id.to_string(),
            label: id.to_string(),
            kind,
            base_main_span: 44.0,
            magnifiable: true,
        }
    }

    fn mk_app(id: &str) -> DockItemInput {
        mk_item(
            id,
            DockItemKind::App {
                app_id: id.trim_start_matches("app:").to_string(),
                pinned: false,
                running: true,
                focused: false,
                window_count: 1,
            },
        )
    }

    #[test]
    fn new_apps_stay_in_center_zone_when_item_order_is_customized() {
        let mut items = vec![
            mk_item("sys:launchpad", DockItemKind::Launchpad),
            mk_item("sys:spotlight", DockItemKind::Spotlight),
            mk_app("app:chrome"),
            mk_app("app:vscode"),
            mk_app("app:notepad"), // newly opened, not in item_order
            mk_item("widget:media", DockItemKind::MediaPill),
            mk_item("sys:control_center", DockItemKind::ControlCenter),
            mk_item("sys:clock", DockItemKind::Clock),
        ];

        // Custom order: swapped Spotlight/Launchpad, swapped vscode/chrome, swapped clock/media
        let saved_order: Vec<String> = vec![
            "sys:spotlight",
            "sys:launchpad",
            "app:vscode",
            "app:chrome",
            "sys:clock",
            "widget:media",
            "sys:control_center",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        sort_dock_items_by_zone(&mut items, &saved_order);
        let ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "sys:spotlight",
                "sys:launchpad",
                "app:vscode",
                "app:chrome",
                "app:notepad",
                "sys:clock",
                "widget:media",
                "sys:control_center",
            ]
        );
    }

    #[test]
    fn legacy_mixed_item_order_is_normalized_into_three_zones() {
        let mut items = vec![
            mk_item("sys:launchpad", DockItemKind::Launchpad),
            mk_app("app:chrome"),
            mk_item("widget:media", DockItemKind::MediaPill),
            mk_item("sys:clock", DockItemKind::Clock),
        ];
        // Legacy order had widget before app and clock before launchpad
        let legacy: Vec<String> = vec!["sys:clock", "widget:media", "app:chrome", "sys:launchpad"]
            .into_iter()
            .map(String::from)
            .collect();

        sort_dock_items_by_zone(&mut items, &legacy);
        let ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["sys:launchpad", "app:chrome", "sys:clock", "widget:media"]
        );
    }
}
