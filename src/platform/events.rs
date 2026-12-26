use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use crate::platform::clipboard::ClipboardItem;
use crate::platform::media::MediaState;
use crate::platform::notifications::NotificationItem;
use crate::platform::ocr::SmartOcrResult;
use crate::platform::shelf::ShelfItem;
use crate::platform::system_hud::{BatteryStatus, HudEventPayload, PopupEventPayload};
use crate::services::activities::{CliCommand, PageTarget};
use crate::services::lrclib::LyricsResult;

/// Win32 message posted to the overlay HWND whenever background threads emit events.
pub const WM_APP_WAKE: u32 = 0x8000 + 1;
/// Win32 message used by `Shell_NotifyIconW` for tray icon mouse/context-menu events.
pub const WM_APP_TRAY: u32 = 0x8000 + 2;

/// Shared atomic runtime state for the native overlay window.
pub struct OverlayRuntimeState {
    /// Raw Win32 HWND stored as `isize` (0 when not yet created).
    pub hwnd: AtomicIsize,
    /// Current notch mode (`0..=6`, matching Nusa 1.3.4 state machine).
    pub mode: AtomicU8,
    /// True when auto-hidden due to a fullscreen application.
    pub fullscreen_hidden: AtomicBool,
    /// True when the overlay is expanded (`mode == 6`).
    pub expanded: AtomicBool,
    /// True when a text input inside the overlay has keyboard focus.
    pub input_focused: AtomicBool,
}

impl Default for OverlayRuntimeState {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayRuntimeState {
    pub fn new() -> Self {
        Self {
            hwnd: AtomicIsize::new(0),
            mode: AtomicU8::new(1),
            fullscreen_hidden: AtomicBool::new(false),
            expanded: AtomicBool::new(false),
            input_focused: AtomicBool::new(false),
        }
    }

    pub fn set_hwnd(&self, raw: isize) {
        self.hwnd.store(raw, Ordering::Release);
    }

    pub fn get_hwnd(&self) -> isize {
        self.hwnd.load(Ordering::Acquire)
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.load(Ordering::Relaxed)
    }

    pub fn set_expanded(&self, expanded: bool) {
        self.expanded.store(expanded, Ordering::Relaxed);
    }

    pub fn is_input_focused(&self) -> bool {
        self.input_focused.load(Ordering::Relaxed)
    }
}

/// Commands dispatched from the Win32 system tray context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    ToggleMinimal,
    SetNotchStyle(String),
    ToggleGlass,
    ToggleMascot,
    SetNotchSize(String),
    SetMonitorPrimary,
    SetMonitorFollowCursor,
    SetMonitorSpecific(String),
    ToggleAutostart,
    ToggleExpand,
    RestoreWindowsTaskbar,
    OpenSettings,
    Exit,
}

/// Live preview triggers emitted from Settings to demonstrate Neux features on the overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    VolumeHud,
    BluetoothCard,
    ChargingCard,
    DownloadActivity,
    Notification,
    FocusSummary,
    ColorPicker,
    QuickMirror,
    CaffeineToggle,
    PrayerCard,
}

/// Typed application events pushed from background threads to the Win32 render/message loop.
#[derive(Debug, Clone)]
pub enum AppEvent {
    MediaChanged(MediaState),
    FullscreenChanged { fullscreen: bool, reason: String },
    Hud(HudEventPayload),
    Popup(PopupEventPayload),
    BatteryChanged(BatteryStatus),
    ClipboardUpdated(Vec<ClipboardItem>),
    /// Smart clipboard currency lookup finished (`id` matches the pill that asked).
    ClipConverted { id: u64, result: Result<String, String> },
    /// G2: a bitmap (no text) landed on the clipboard; the UI thread reads the pixels itself.
    ClipboardImage,
    ShelfUpdated(Vec<ShelfItem>),
    NotificationsUpdated(Vec<NotificationItem>),
    OcrResult(SmartOcrResult),
    PageNav { direction: String },
    /// Navigate directly to a named island page (Local API / CLI).
    PageNavTo { name: String },
    /// Start a countdown timer (Local API / CLI).
    StartTimer { label: Option<String>, seconds: u64 },
    /// Save a quick note (Dock Spotlight).
    AddNote(String),
    /// Open Settings at a specific section (Local API / CLI).
    OpenSettingsAtSection(String),
    HotkeyAskXarr,
    HotkeySmartOcr,
    SettingsChanged,
    MonitorsChanged,
    TrayAction(TrayCommand),
    LyricsUpdated { track_key: String, request_id: u64, lyrics: LyricsResult },
    /// Calendar events fetched from the configured iCal URL.
    CalendarUpdated(Vec<crate::services::ical::IcalEvent>),
    /// Background data (agenda, weather, notification access) changed: re-render.
    DataRefreshed,
    /// Ask Neux background job finished (`id` matches the request the UI issued).
    AskReply { id: u64, result: Result<String, String> },
    /// Ask Neux streamed reply delta (`id` matches the request the UI issued).
    AskChunk { id: u64, delta: String },
    /// Live system telemetry snapshot (CPU / RAM / Network).
    SysPulseUpdated(crate::services::sys_pulse::SystemPulse),
    /// F4 music pulse: output level (0..1) and onset flag, <= 30 Hz while metering.
    AudioLevel { level: f32, onset: bool },
    /// F1: apps currently using the microphone / webcam (None = idle).
    PrivacyChanged { mic: Option<String>, cam: Option<String> },
    /// F1: category of the foreground app changed.
    ForegroundChanged(crate::platform::foreground::AppCategory),
    /// G3: download activity from the Downloads folder watcher.
    Activity(crate::services::activities::ActivityMsg),
    /// Settings window preview button pressed: show a live preview on the overlay.
    Preview(PreviewKind),
    /// Emergency restore of the native Windows taskbar & work area (Ctrl+Alt+Shift+R or tray).
    DockEmergencyRestore,
    /// Global `Ctrl+Space` shortcut to toggle Spotlight Search.
    ToggleDockSpotlight,
    /// Newer GitHub Release discovered by startup/periodic updater check.
    UpdateAvailable(crate::services::updater::ReleaseInfo),
    RequestExit,
}

/// Accept a lyrics fetch result only when it belongs to the latest request and track.
pub fn lyrics_update_is_current(
    request_id: u64,
    current_seq: u64,
    track_key: &str,
    current_key: &str,
) -> bool {
    request_id == current_seq && track_key == current_key
}

impl AppEvent {
    /// Map a parsed CLI command to the event handled by the UI loop.
    pub fn from_command(cmd: CliCommand) -> Self {
        match cmd {
            CliCommand::Activity(m) => AppEvent::Activity(m),
            CliCommand::Notify { title, body } => AppEvent::Popup(PopupEventPayload {
                kind: "notify".to_string(),
                title,
                subtitle: body,
                level: None,
                state: "info".to_string(),
            }),
            CliCommand::Timer { seconds, label } => AppEvent::StartTimer { label, seconds },
            CliCommand::Page(PageTarget::Next) => {
                AppEvent::PageNav { direction: "next".to_string() }
            }
            CliCommand::Page(PageTarget::Prev) => {
                AppEvent::PageNav { direction: "prev".to_string() }
            }
            CliCommand::Page(PageTarget::Named(name)) => AppEvent::PageNavTo { name },
            CliCommand::Settings { section } => AppEvent::OpenSettingsAtSection(section),
        }
    }
}

struct EventBusInner {
    queue: Mutex<VecDeque<AppEvent>>,
    hwnd: AtomicIsize,
}

/// Lightweight, lock-brief event bus that wakes the Win32 UI thread via `PostMessageW(WM_APP_WAKE)`.
#[derive(Clone)]
pub struct EventBus {
    inner: Arc<EventBusInner>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(EventBusInner {
                queue: Mutex::new(VecDeque::with_capacity(32)),
                hwnd: AtomicIsize::new(0),
            }),
        }
    }

    pub fn attach_hwnd(&self, raw_hwnd: isize) {
        self.inner.hwnd.store(raw_hwnd, Ordering::Release);
    }

    pub fn hwnd(&self) -> isize {
        self.inner.hwnd.load(Ordering::Acquire)
    }

    pub fn emit(&self, event: AppEvent) {
        if let Ok(mut q) = self.inner.queue.lock() {
            if q.len() >= 256 {
                q.pop_front();
            }
            q.push_back(event);
        }
        self.wake_ui();
    }

    pub fn wake_ui(&self) {
        #[cfg(windows)]
        {
            let raw = self.inner.hwnd.load(Ordering::Acquire);
            if raw != 0 {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                unsafe {
                    let _ = PostMessageW(
                        HWND(raw as *mut core::ffi::c_void),
                        WM_APP_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
    }

    pub fn drain(&self) -> Vec<AppEvent> {
        if let Ok(mut q) = self.inner.queue.lock() {
            q.drain(..).collect()
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_bus_fifo_drain() {
        let bus = EventBus::new();
        bus.emit(AppEvent::SettingsChanged);
        bus.emit(AppEvent::HotkeyAskXarr);
        let events = bus.drain();
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], AppEvent::SettingsChanged));
        assert!(matches!(events[1], AppEvent::HotkeyAskXarr));
        assert!(bus.drain().is_empty());
    }

    #[test]
    fn commands_map_to_app_events() {
        use crate::services::activities::{ActState, ActivityMsg};

        let activity = ActivityMsg {
            id: "job".into(),
            label: "Build".into(),
            value: Some(40),
            state: ActState::Running,
            clear: false,
            action: None,
        };
        assert!(matches!(
            AppEvent::from_command(CliCommand::Activity(activity.clone())),
            AppEvent::Activity(m) if m == activity
        ));
        match AppEvent::from_command(CliCommand::Notify {
            title: "Hi".into(),
            body: "there".into(),
        }) {
            AppEvent::Popup(p) => {
                assert_eq!(p.kind, "notify");
                assert_eq!(p.title, "Hi");
                assert_eq!(p.subtitle, "there");
                assert_eq!(p.level, None);
                assert_eq!(p.state, "info");
            }
            other => panic!("expected popup, got {other:?}"),
        }
        assert!(matches!(
            AppEvent::from_command(CliCommand::Timer {
                seconds: 300,
                label: Some("Tea".into()),
            }),
            AppEvent::StartTimer { label: Some(l), seconds: 300 } if l == "Tea"
        ));
        assert!(matches!(
            AppEvent::from_command(CliCommand::Page(PageTarget::Next)),
            AppEvent::PageNav { direction } if direction == "next"
        ));
        assert!(matches!(
            AppEvent::from_command(CliCommand::Page(PageTarget::Prev)),
            AppEvent::PageNav { direction } if direction == "prev"
        ));
        assert!(matches!(
            AppEvent::from_command(CliCommand::Page(PageTarget::Named("music".into()))),
            AppEvent::PageNavTo { name } if name == "music"
        ));
        assert!(matches!(
            AppEvent::from_command(CliCommand::Settings { section: "Notch".into() }),
            AppEvent::OpenSettingsAtSection(s) if s == "Notch"
        ));
    }

    #[test]
    fn ask_chunk_event_carries_id_and_delta() {
        let bus = EventBus::new();
        bus.emit(AppEvent::AskChunk { id: 7, delta: "Hel".into() });
        let events = bus.drain();
        assert!(matches!(&events[0], AppEvent::AskChunk { id: 7, delta } if delta == "Hel"));
    }

    #[test]
    fn stale_lyrics_request_is_rejected() {
        assert!(lyrics_update_is_current(3, 3, "track-a", "track-a"));
        assert!(!lyrics_update_is_current(2, 3, "track-a", "track-a"));
        assert!(!lyrics_update_is_current(3, 3, "track-b", "track-a"));
        assert!(!lyrics_update_is_current(3, 4, "track-a", "track-a"));
    }
}
