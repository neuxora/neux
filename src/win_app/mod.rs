mod cli;
mod dock;
mod dragdrop;
mod events;
mod hotkeys;
mod input;
mod lifecycle;
mod quick;
mod render;
mod state;
mod tray;

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use chrono::Local;
use windows::core::{implement, w};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINTL, WPARAM,
};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, IDataObject, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
    RevokeDragDrop, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_VOLUME_MUTE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, GetWindowLongPtrW, IsWindow, IsWindowVisible, KillTimer, LoadCursorW, PeekMessageW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, IDC_ARROW, MSG,
    PM_REMOVE, SW_HIDE, SW_SHOWNOACTIVATE, WM_CAPTURECHANGED, WM_CHAR, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_HOTKEY, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_QUERYENDSESSION, WM_QUIT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::platform::autostart;
use crate::platform::clipboard::{ClipboardItem, ClipboardService};
use crate::platform::shelf::{
    drop_has_payload, extract_drop_payload, DropPayload, ShelfItem, ShelfStore,
};
use crate::platform::events::{
    lyrics_update_is_current, AppEvent, EventBus, OverlayRuntimeState, TrayCommand, WM_APP_TRAY,
    WM_APP_WAKE,
};
use crate::platform::fullscreen::spawn_fullscreen_watcher;
use crate::platform::input_hook::spawn_input_hook;
use crate::platform::media::{extrapolate_position, ArtCache, MediaController, MediaState};
use crate::platform::monitors::{
    enumerate_monitors, reposition_overlay_window, MonitorController,
};
use crate::platform::notifications::{NotificationItem, NotificationService};
use crate::render::pages::{prayer as prayer_page, today as today_page, widgets as widgets_page};
use crate::services::agenda::{bucket_week, week_lines, AgendaStore};
use crate::services::prayer_runtime::{PrayerRuntime, Reminder, ReminderKind, PRAYER_NAMES};
use crate::services::widgets::{next_widget, WeatherStore};
use crate::platform::system_hud::{
    query_battery_status, spawn_system_hud_watchers, BatteryStatus, HudEventPayload,
    PopupEventPayload,
};
use crate::platform::tray::{
    add_tray_icon, register_taskbar_created_message, remove_tray_icon, show_tray_context_menu,
};
use crate::render::compositor::{windows_transparency_enabled, NativeCompositor, PillRect};
use crate::render::spring::{rubber_band_kick, NotchSprings, SpringPreset};
use crate::render::pages::peek;
use crate::render::pages::PageAction;
use crate::render::pages::runtime::{PageEffect, PagesRuntime};
use crate::render::quick::ask::{self as askui, AskEffect, AskUi};
use crate::render::quick::clip_pill::{self, ClipAction, ClipPill};
use crate::render::quick::shot_pill::{self, ShotAction, ShotImage, ShotPill};
use crate::render::quick::ocr_toast::{self, OcrToast, ToastAction, ToastKind};
use crate::render::text_input::{classify_key, KeyAction};
use crate::services::ask as ask_svc;
use crate::render::tokens::{
    FLOATING_TOP_OFFSET, PILL_COMPACT_IDLE, PILL_COMPACT_LYRICS, PILL_COMPACT_MEDIA,
    PILL_EXPANDED, PILL_HUD, PILL_MASCOT_IDLE, PILL_MINIMAL, PILL_POPUP, PILL_REMINDER,
};
use crate::render::ui_compact::{draw_compact_pill, CompactViewModel};
use crate::render::tokens::shelf_layout::DRAG_THRESHOLD;
use crate::render::ui_expanded::{
    draw_expanded_notch, exceeds_drag_threshold, seek_ms_from_x, ExpandedHitTargets,
    ExpandedViewModel, LyricWindowLine, MirrorOverlayView, OutgoingPage,
};
use crate::render::compositor::LayerFx;
use crate::render::motion::{page_dir, page_step, Motion, MotionPreset};
use crate::services::lrclib::{
    current_lyric_index_offset, lead_ms, normalize_track_key, search_lyrics, LyricsMatchOptions,
    LyricsResult,
};
use crate::services::romanize::display_pair;
use crate::services::store::{SettingsState, SettingsStore};
use crate::services::ServiceRegistry;

#[allow(unused_imports)]
pub use cli::{send_activity, send_cli_command};
pub use lifecycle::run;

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_DOCK_DND: u32 = 0x8000 + 5;
const WM_APP_DOCK_SCENARIO: u32 = 0x8000 + 6;
const HOTKEY_CUSTOM_SPOTLIGHT: i32 = 0x4E44;
const TIMER_ANIM: usize = 1;
const TIMER_CLOCK: usize = 2;
const TIMER_HOVER_OPEN: usize = 3;
const TIMER_HOVER_CLOSE: usize = 4;
const TIMER_HUD_DISMISS: usize = 5;
const TIMER_POPUP_DISMISS: usize = 6;
const TIMER_DOCK_HOLD: usize = 7;
const TIMER_GESTURE_HOLD: usize = 8;

/// F7 press state (logical px).
struct GesturePress {
    x0: f32,
    y0: f32,
    t0: Instant,
    moved_max: f32,
    hold_fired: bool,
    dx: f32,
}

const CLOCK_TICK_MS: u32 = 1000;
const HOVER_OPEN_DELAY_MS: u32 = 80;
/// With island gestures on, hover-open waits slightly longer so a press (swipe / hold) can start first.
const HOVER_OPEN_DELAY_GESTURE_MS: u32 = 150;
const HOVER_CLOSE_DELAY_MS: u32 = 340;
const HUD_DISMISS_MS: u32 = 1400;
const POPUP_DISMISS_MS: u32 = 2800;

struct AppState {
    hwnd: HWND,
    taskbar_created_msg: u32,
    compositor: NativeCompositor,
    springs: NotchSprings,
    settings_store: Arc<SettingsStore>,
    settings: SettingsState,
    bus: EventBus,
    overlay_state: Arc<OverlayRuntimeState>,
    monitor_ctrl: Arc<MonitorController>,
    media_ctrl: Arc<MediaController>,
    service_registry: Arc<ServiceRegistry>,
    tokio_rt: tokio::runtime::Runtime,
    media: MediaState,
    /// When `media` was last received from SMTC (basis for position extrapolation).
    media_snapshot_at: Instant,
    /// Scrub preview position while dragging the seek bar.
    seek_drag_ms: Option<u64>,
    battery: BatteryStatus,
    active_hud: Option<HudEventPayload>,
    active_popup: Option<PopupEventPayload>,
    lyrics: Option<LyricsResult>,
    lyrics_track_key: String,
    lyrics_request_seq: u64,
    active_page_idx: usize,
    mode: u8,
    pointer_inside: bool,
    tracking_leave: bool,
    hover_logical: Option<(f32, f32)>,
    expanded_hits: ExpandedHitTargets,
    anim_timer_active: bool,
    /// The Notch is hidden, or on its way out.
    island_hidden: bool,
    start_time: Instant,
    last_frame: Instant,
    last_render_end: Instant,
    clock_text: String,
    date_text: String,
    header_date: String,
    win_transparency: bool,
    shelf: Arc<ShelfStore>,
    clipboard: Arc<ClipboardService>,
    shelf_items: Vec<ShelfItem>,
    clip_items: Vec<ClipboardItem>,
    /// 0 = Shelf, 1 = Clipboard.
    shelf_tab: u8,
    /// Inbound OLE drag hovering the overlay.
    drop_active: bool,
    /// (page idx, was expanded) to restore if the drag leaves without dropping.
    drop_restore: Option<(usize, bool)>,
    /// Our own outbound DoDragDrop is running (ignore self-drops).
    dragging_out: bool,
    /// Pressed shelf card: (item id, press x, press y) in logical px.
    shelf_press: Option<(String, f32, f32)>,
    /// F7: left press on the compact island being classified (swipe / hold / tap).
    gesture: Option<GesturePress>,
    /// Pages 3-5 runtime (focus timer, tasks, water, calendar, reminder peeks, text input).
    pages: PagesRuntime,
    /// Text-input focus change to apply once the `APP` borrow is released.
    pending_focus: Option<FocusReq>,
    /// Live Activities (F2) pushed through WM_COPYDATA.
    activities: crate::services::activities::Activities,
    // ---- C2: Today / Widgets Hub / Prayer runtime state ----
    notif_svc: Arc<NotificationService>,
    /// Transient expressive mascot reaction (Sparkle / Surprised) + expiry timestamp.
    mascot_reaction: Option<(crate::render::ui_compact::MascotReaction, Instant)>,
    /// Raw (unredacted) Windows notifications; privacy is applied at render time.
    notifications: Vec<NotificationItem>,
    notifs_initialized: bool,
    agenda: Arc<AgendaStore>,
    weather: Arc<WeatherStore>,
    prayer_rt: PrayerRuntime,
    /// F5: current day-tint (alpha = mix fraction), refreshed on the 1 s tick.
    day_tint_col: crate::render::tokens::Rgba,
    /// Quick tools: Ask Xarr panel, Smart OCR toast, OCR capture in flight.
    ask: Option<AskUi>,
    ocr_toast: Option<OcrToast>,
    /// Smart clipboard suggestion pill (4 s), its id counter, and a URL to open after the borrow.
    clip_pill: Option<ClipPill>,
    /// G2 screenshot pill (same tier as `clip_pill`; the newer one wins).
    shot_pill: Option<ShotPill>,
    shot_gate: shot_pill::FreshGate,
    clip_seq: u64,
    pending_url: Option<String>,
    ocr_running: bool,
    /// Keyed springs for D1 motion (page slide, indicator, play morph, hover bump).
    motion: Motion,
    /// Page sliding out during a page switch: (index, direction).
    page_out: Option<(usize, i32)>,
    // ---- D3 ----
    /// Control hover / press / selection springs of the expanded pages (drawn through `&`).
    ctl_motion: std::cell::RefCell<Motion>,
    /// Where the left button went down (press scale on round controls).
    press_logical: Option<(f32, f32)>,
    /// Current synced lyric line (restarts the slide-up when it changes).
    lyric_key: String,
    /// (track title, anim time it started) so the title marquee restarts per track.
    marquee_key: (String, f32),
    /// First visible item of the current page's list (wheel scroll).
    list_scroll: usize,
    // ---- D5 ----
    /// Pointer is currently resting over the page indicator row.
    indicator_hot: bool,
    /// Page indicator has expanded into the hover-hold icon dock.
    dock_open: bool,
    /// F6: compact layout key of the previous frame (`u8::MAX` while expanded).
    layout_key: u8,
    // ---- D6 ----
    /// Expanded Music mute button toggle state.
    music_muted: bool,
    // ---- E1 ----
    /// Quick Notes store + UI selection/input state.
    notes_store: crate::services::notes::NotesStore,
    notes_selected: usize,
    notes_input: crate::render::text_input::TextBuffer,
    notes_focused: bool,
    /// Live system telemetry sampler & latest snapshot.
    sys_pulse_sampler: crate::services::sys_pulse::SysPulseSampler,
    sys_pulse: crate::services::sys_pulse::SystemPulse,
    /// F8: mascot is happy until this instant (Pomodoro phase done / water goal first reached).
    /// F4: last output level and the Condvar gate for the metering thread.
    audio_level: f32,
    audio_pulse_gate: Arc<crate::platform::audio_pulse::AudioPulseGate>,
    happy_until: Option<Instant>,
    /// F8: whether today's water goal was already met at the last tick (None = not sampled yet).
    water_goal_met: Option<bool>,
    /// F1: apps using the microphone / camera, foreground category, Code-focus timing, last nudge.
    context_gate: Arc<crate::platform::privacy::ContextGate>,
    call_duck: crate::platform::call::CallDuck,
    /// Notifications held back during the current Discord call.
    call_held: u32,
    /// Start of the call that the Notch panel shows; `None` without a call or a panel.
    call_since: Option<Instant>,
    /// When "You're still muted" appeared.
    call_warned: Option<Instant>,
    /// Mute button and slider of the panel, as last drawn.
    call_hits: (crate::render::ui_expanded::HitRect, crate::render::ui_expanded::HitRect),
    /// Music level under the pointer while the slider is dragged.
    call_drag: Option<u32>,
    privacy_mic: Option<String>,
    privacy_cam: Option<String>,
    fg_category: crate::platform::foreground::AppCategory,
    code_since: Option<Instant>,
    last_nudge: Option<Instant>,
    /// G5: popups/notifications muted during the current Focus phase.
    focus_summary: crate::services::focus::FocusSummary,
    /// Inline Audio Output switcher state on Music page.
    audio_picker_open: bool,
    audio_devices: Vec<crate::platform::audio_devices::AudioOutputDevice>,
    // ---- Milestone I ----
    /// Caffeine keep-awake controller (restores normal sleep on Drop).
    caffeine: crate::platform::caffeine::CaffeineController,
    /// Quick Mirror live webcam capture session and cached latest D2D bitmap.
    webcam_mirror: Option<crate::platform::webcam::WebcamMirror>,
    mirror_bmp: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    mirror_frame_size: Option<(u32, u32)>,
    mirror_frame_seq: u64,
    /// AirDrop-style ephemeral LAN QR File Share session.
    qr_share: Option<crate::services::qr_share::ShareSession>,
    /// Interactive live screen Color Eyedropper mode (hover anywhere, Left-Click to copy, Esc/Right-Click to cancel).
    eyedropper_active: bool,
    eyedropper_arm_released: bool,
    /// Lazily-started macOS Liquid Glass Dock runtime (None when `settings.dock.enabled == false`).
    dock: Option<neux_dock::DockRuntime>,
    /// Cached decoded RGBA album art `(art_hash, (width, height, rgba8))` for Neux Dock.
    dock_art_cache: Option<(String, (u32, u32, Vec<u8>))>,
    /// 1 Hz clock tick counter for periodic polling (e.g. Windows Light/Dark theme).
    clock_ticks: u64,
    /// Last observed Windows `AppsUseLightTheme` value (`Some(true)` = Light, `Some(false)` = Dark).
    last_win_light_theme: Option<bool>,
    /// Whether the desktop behind the glass Notch is light, once it has been looked at.
    glass_over_light: Option<bool>,
    /// True when Dock Control Center DND / Focus is active (suppresses Notch alerts).
    dock_dnd_active: bool,
    /// Last applied smart scenario profile (`"normal" | "work" | "gaming"`).
    applied_scenario: String,
    /// Previous scenario profile saved when Auto Gaming Mode activates in fullscreen.
    auto_gaming_prev_profile: Option<String>,
    /// Saved `notch_alerts` before Gaming profile muted it.
    pre_gaming_notch_alerts: Option<bool>,
    /// Saved `dock.auto_hide` before Gaming profile hid the Dock.
    pre_gaming_dock_auto_hide: Option<bool>,
    /// Currently registered custom Spotlight hotkey setting (`"ctrl_space" | "alt_space" | "ctrl_alt_l"`).
    registered_spotlight_hotkey: String,
}

fn pill_center(p: &PillRect) -> (f32, f32) {
    (p.left + p.width * 0.5, p.top + p.height * 0.5)
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

/// Window that had the foreground before input focus mode (restored on leaving it).
static PREV_FOREGROUND: AtomicIsize = AtomicIsize::new(0);

/// Input focus mode change: these Win32 calls send messages synchronously, so they run
/// after the `APP` borrow ends.
#[derive(Clone, Copy)]
enum FocusReq {
    Enter,
    /// `true` = hand the foreground back to the previous window.
    Leave(bool),
}

fn apply_focus_req(hwnd: HWND, req: FocusReq) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let noact = WS_EX_NOACTIVATE.0 as isize;
        match req {
            FocusReq::Enter => {
                let prev = GetForegroundWindow();
                if prev != hwnd {
                    PREV_FOREGROUND.store(prev.0 as isize, Ordering::Relaxed);
                }
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !noact);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(hwnd);
            }
            FocusReq::Leave(restore) => {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | noact);
                let prev = HWND(PREV_FOREGROUND.swap(0, Ordering::Relaxed) as *mut core::ffi::c_void);
                if restore && !prev.0.is_null() && IsWindow(prev).as_bool() {
                    let _ = SetForegroundWindow(prev);
                }
            }
        }
    }
}

/// Work deferred until the `APP` borrow is released (these re-enter `wnd_proc`).
enum Deferred {
    Open(Arc<ShelfStore>, String),
    Drag(Arc<ShelfStore>, String),
    Settings(Arc<SettingsStore>, EventBus),
    OpenUrl(String),
}

/// Run `f` on the app state if it is not currently borrowed.
fn with_app<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP.with(|c| c.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}
