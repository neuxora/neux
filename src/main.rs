#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod platform;
pub mod render;
pub mod services;
#[cfg(windows)]
mod settings_window;
#[cfg(windows)]
mod update_popup;

#[cfg(windows)]
fn main() {
    // One-shot CLI clients (`activity`, `notify`, `timer`, `page`, `settings`): parse before any GUI init.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(parsed) = services::activities::parse_cli_command(&args) {
        let code = match parsed.and_then(win_app::send_cli_command) {
            Ok(()) => 0,
            Err(e) => {
                use std::io::Write;
                let _ = writeln!(std::io::stderr(), "neux: {e}");
                services::log::error("cli", format!("neux: {e}"));
                1
            }
        };
        std::process::exit(code);
    }
    if let Err(e) = win_app::run() {
        services::log::error("main", format!("Neux error: {e}"));
    }
}

#[cfg(not(windows))]
fn main() {
    services::log::warn("main", "Neux native engine targets Windows.");
}

#[cfg(windows)]
mod win_app {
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
        GetMessageW, GetWindowLongPtrW, IsWindow, KillTimer, LoadCursorW, PeekMessageW,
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
        AppEvent, EventBus, OverlayRuntimeState, TrayCommand, WM_APP_TRAY, WM_APP_WAKE,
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
        ExpandedViewModel, MirrorOverlayView, OutgoingPage,
    };
    use crate::render::compositor::LayerFx;
    use crate::render::motion::{page_dir, page_step, Motion, MotionPreset};
    use crate::services::lrclib::{current_lyric_index, lead_ms, search_lyrics, LyricsResult};
    use crate::services::store::{SettingsState, SettingsStore};
    use crate::services::ServiceRegistry;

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
        active_page_idx: usize,
        mode: u8,
        pointer_inside: bool,
        tracking_leave: bool,
        hover_logical: Option<(f32, f32)>,
        expanded_hits: ExpandedHitTargets,
        anim_timer_active: bool,
        start_time: Instant,
        last_frame: Instant,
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
        /// F4: last loopback level and the Condvar gate for the capture thread.
        audio_level: f32,
        audio_pulse_gate: Arc<crate::platform::audio_pulse::AudioPulseGate>,
        happy_until: Option<Instant>,
        /// F8: whether today's water goal was already met at the last tick (None = not sampled yet).
        water_goal_met: Option<bool>,
        /// F1: apps using the microphone / camera, foreground category, Code-focus timing, last nudge.
        context_gate: Arc<crate::platform::privacy::ContextGate>,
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

    /// OLE drop target: files (CF_HDROP) and text/URLs (CF_UNICODETEXT) land on the Shelf.
    #[implement(IDropTarget)]
    struct OverlayDropTarget {
        accepting: Cell<bool>,
    }

    impl IDropTarget_Impl for OverlayDropTarget_Impl {
        fn DragEnter(
            &self,
            pdataobj: Option<&IDataObject>,
            _key: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            let has = pdataobj.is_some_and(drop_has_payload);
            let ok = has
                && with_app(|app| {
                    if app.dragging_out {
                        return false;
                    }
                    app.begin_drop_hover();
                    true
                })
                .unwrap_or(false);
            self.accepting.set(ok);
            unsafe { *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
            Ok(())
        }

        fn DragOver(
            &self,
            _key: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            let e = if self.accepting.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            unsafe { *pdweffect = e };
            Ok(())
        }

        fn DragLeave(&self) -> windows::core::Result<()> {
            if self.accepting.replace(false) {
                with_app(|app| app.end_drop_hover());
            }
            Ok(())
        }

        fn Drop(
            &self,
            pdataobj: Option<&IDataObject>,
            _key: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            let accepted = self.accepting.replace(false);
            let payload = if accepted {
                pdataobj.map(extract_drop_payload).unwrap_or_default()
            } else {
                DropPayload::default()
            };
            if accepted {
                with_app(|app| app.finish_drop(payload));
            }
            unsafe { *pdweffect = if accepted { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
            Ok(())
        }
    }

    fn set_dragging_out(v: bool) {
        with_app(|a| {
            a.dragging_out = v;
            if !v {
                a.render_frame();
            }
        });
    }

    impl AppState {
        fn visible_pages(&self) -> Vec<String> {
            let pages: Vec<String> = self
                .settings
                .pages
                .order
                .iter()
                .filter(|p| !self.settings.pages.hidden.contains(p))
                .cloned()
                .collect();
            if pages.is_empty() {
                vec!["music".to_string()]
            } else {
                pages
            }
        }

        /// Playback position: scrub preview while dragging, else SMTC snapshot extrapolated.
        fn live_position_ms(&self) -> u64 {
            if let Some(p) = self.seek_drag_ms {
                return p;
            }
            extrapolate_position(
                self.media.position_ms,
                self.media.duration_ms,
                self.media.playing,
                self.media_snapshot_at.elapsed().as_millis() as u64,
            )
        }

        fn current_lyric_index(&self) -> Option<usize> {
            if !self.settings.music.show_lyrics || !self.media.has_session {
                return None;
            }
            let res = self.lyrics.as_ref()?;
            current_lyric_index(
                &res.synced,
                self.live_position_ms(),
                lead_ms(self.settings.music.lyrics_earlier),
            )
        }

        fn current_lyric_line(&self) -> Option<&str> {
            let i = self.current_lyric_index()?;
            Some(self.lyrics.as_ref()?.synced[i].text.as_str())
        }

        fn has_synced_lyrics(&self) -> bool {
            self.lyrics.as_ref().is_some_and(|r| !r.synced.is_empty())
        }

        /// `(current non-empty lyric, next non-empty lyric)` for compact lyric mode.
        fn compact_lyric_pair(&self) -> (Option<&str>, Option<&str>) {
            if !self.settings.music.show_lyrics || !self.media.has_session {
                return (None, None);
            }
            let Some(res) = self.lyrics.as_ref() else {
                return (None, None);
            };
            if res.synced.is_empty() {
                return (None, None);
            }
            let cur_idx = self.current_lyric_index();
            let cur = cur_idx
                .and_then(|i| res.synced.get(i))
                .map(|l| l.text.trim())
                .filter(|s| !s.is_empty());
            let start_next = cur_idx.map_or(0, |i| i + 1);
            let next = res.synced[start_next..]
                .iter()
                .map(|l| l.text.trim())
                .find(|s| !s.is_empty());
            (cur, next)
        }

        /// Target width for compact lyric mode and whether it comes from a real line (vs gap).
        fn compact_lyric_target_width(&self) -> (f32, bool) {
            use crate::render::tokens::{lyric_mode_width, TextStyle, LYRIC_W_MIN};
            use crate::render::ui_compact::COMPACT_LYRIC_CHROME_W;

            if self.settings.music.show_lyrics && self.has_synced_lyrics() {
                let (cur, _) = self.compact_lyric_pair();
                match cur {
                    Some(c) => {
                        let wc = self.compositor.measure_text(c, TextStyle::Compact, false);
                        (lyric_mode_width(wc, COMPACT_LYRIC_CHROME_W), true)
                    }
                    None => (LYRIC_W_MIN, false),
                }
            } else {
                let wt = self
                    .compositor
                    .measure_text(&self.media.title, TextStyle::Compact, false);
                (lyric_mode_width(wt, COMPACT_LYRIC_CHROME_W), true)
            }
        }

        /// Previous / current / next synced lines for the expanded music page.
        fn lyric_window(&self) -> [Option<&str>; 3] {
            let (Some(i), Some(res)) = (self.current_lyric_index(), self.lyrics.as_ref()) else {
                return [None; 3];
            };
            let get = |j: Option<usize>| {
                j.and_then(|j| res.synced.get(j))
                    .map(|l| l.text.as_str())
                    .filter(|t| !t.is_empty())
            };
            [get(i.checked_sub(1)), get(Some(i)), get(Some(i + 1))]
        }

        fn on_music_page(&self) -> bool {
            self.visible_pages()
                .get(self.active_page_idx)
                .is_some_and(|p| p == "music")
        }

        fn on_shelf_page(&self) -> bool {
            self.visible_pages()
                .get(self.active_page_idx)
                .is_some_and(|p| p == "shelf")
        }

        /// Active tab, forced to Shelf when clipboard history is disabled.
        fn effective_shelf_tab(&self) -> u8 {
            if self.settings.shelf.clipboard_enabled {
                self.shelf_tab
            } else {
                0
            }
        }

        /// OLE DragEnter: auto-expand, jump to the shelf page, show the drop zone.
        fn begin_drop_hover(&mut self) {
            self.drop_active = true;
            self.drop_restore = Some((self.active_page_idx, self.overlay_state.is_expanded()));
            self.shelf_tab = 0;
            if let Some(i) = self.visible_pages().iter().position(|p| p == "shelf") {
                self.active_page_idx = i;
            }
            self.pointer_inside = true;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOVER_CLOSE);
            }
            self.set_expanded(true);
            self.render_frame();
        }

        /// OLE DragLeave: revert page / expansion.
        fn end_drop_hover(&mut self) {
            self.drop_active = false;
            if let Some((idx, was_expanded)) = self.drop_restore.take() {
                self.active_page_idx = idx;
                if !was_expanded {
                    self.set_expanded(false);
                }
            }
            self.pointer_inside = false;
            self.render_frame();
        }

        /// OLE Drop: shelve files or text/URL; stay expanded on the shelf page.
        fn finish_drop(&mut self, payload: DropPayload) {
            self.drop_active = false;
            self.drop_restore = None;
            if !payload.files.is_empty() {
                let _ = self.shelf.add_files(&self.bus, payload.files);
            } else if let Some(t) = payload.text {
                let _ = self.shelf.add_text(&self.bus, t, None);
            }
            self.pointer_inside = true;
            self.render_frame();
        }

        /// Press on a shelf card (not its remove/share buttons): arm click / drag; caller must SetCapture.
        fn begin_shelf_press(&mut self, lx: f32, ly: f32) -> bool {
            if !self.overlay_state.is_expanded()
                || self.webcam_mirror.is_some()
                || self.qr_share.is_some()
                || self.expanded_hits.shelf_remove.iter().any(|(_, r)| r.contains(lx, ly))
                || self.expanded_hits.shelf_share.iter().any(|(_, r)| r.contains(lx, ly))
            {
                return false;
            }
            let hit = self.expanded_hits.shelf_cards.iter().find(|(_, r)| r.contains(lx, ly)).map(|&(i, _)| i);
            let Some(item) = hit.and_then(|i| self.shelf_items.get(i)) else {
                return false;
            };
            self.shelf_press = Some((item.id.clone(), lx, ly));
            true
        }

        /// Tabs, Clear, remove (x), clipboard pin / copy. Returns true if consumed.
        fn handle_shelf_click(&mut self, lx: f32, ly: f32) -> bool {
            let h = &self.expanded_hits;
            if h.tab_shelf.contains(lx, ly) && self.on_shelf_page() {
                self.shelf_tab = 0;
                self.list_scroll = 0;
            } else if h.tab_clipboard.contains(lx, ly) && self.settings.shelf.clipboard_enabled && self.on_shelf_page() {
                self.shelf_tab = 1;
                self.list_scroll = 0;
            } else if h.clear_btn.contains(lx, ly) && self.on_shelf_page() {
                if self.effective_shelf_tab() == 1 {
                    let _ = self.clipboard.clear(&self.bus, true);
                } else {
                    let _ = self.shelf.clear(&self.bus);
                }
            } else if h.shelf_qr_btn.contains(lx, ly) && self.on_shelf_page() {
                self.handle_shortcut_action("qr_latest");
                return true;
            } else if let Some(&(i, _)) = h.shelf_remove.iter().find(|(_, r)| r.contains(lx, ly)) {
                if let Some(it) = self.shelf_items.get(i) {
                    let _ = self.shelf.remove(&self.bus, &it.id);
                }
            } else if let Some(&(i, _)) = h.shelf_share.iter().find(|(_, r)| r.contains(lx, ly)) {
                if let Some(it) = self.shelf_items.get(i).cloned() {
                    if it.kind == "file" && !it.path.is_empty() {
                        self.stop_mirror();
                        self.stop_qr_share();
                        match self.tokio_rt.block_on(
                            crate::services::qr_share::LocalShareServer::start_file_share(&it.path),
                        ) {
                            Ok(session) => {
                                self.qr_share = Some(session);
                                self.sync_target_springs();
                            }
                            Err(err) => {
                                self.show_transient_popup(
                                    PopupEventPayload {
                                        kind: "wifi".to_string(),
                                        title: "QR Share failed".to_string(),
                                        subtitle: err,
                                        level: None,
                                        state: "disconnected".to_string(),
                                    },
                                    2800,
                                );
                            }
                        }
                    }
                }
            } else if let Some(&(i, _)) = h.clip_pins.iter().find(|(_, r)| r.contains(lx, ly)) {
                if let Some(it) = self.clip_items.get(i) {
                    let _ = self.clipboard.pin(&self.bus, &it.id, !it.pinned);
                }
            } else if let Some(&(i, _)) = h.clip_rows.iter().find(|(_, r)| r.contains(lx, ly)) {
                if let Some(it) = self.clip_items.get(i) {
                    let _ = self.clipboard.copy(&it.id);
                }
            } else {
                return false;
            }
            self.render_frame();
            true
        }

        // ---- C2: Today / Widgets Hub / Prayer ----

        fn on_page(&self, id: &str) -> bool {
            self.visible_pages()
                .get(self.active_page_idx)
                .is_some_and(|p| p == id)
        }

        /// Views for the C2 page at `idx` only (others are None).
        fn c2_views(
            &self,
            idx: usize,
        ) -> (
            Option<today_page::TodayView>,
            Option<widgets_page::WidgetsView>,
            Option<prayer_page::PrayerView>,
        ) {
            let now_local = Local::now();
            let now = now_local.naive_local();
            let today = now.date();
            let pages = self.visible_pages();
            let on = |id: &str| pages.get(idx).is_some_and(|p| p == id);
            let today_view = on("today").then(|| {
                today_page::build_view(
                    &self.notifications,
                    &self.settings.today,
                    self.notif_svc.access(),
                    self.agenda.items(&self.pages.todo),
                    today,
                )
            });
            let widgets_view = on("widgets").then(|| {
                let week = week_lines(&bucket_week(self.agenda.items(&self.pages.todo), today), today, 5);
                let weather = self.weather.get();
                let ctx = widgets_page::WidgetCtx {
                    now,
                    now_utc: now_local.with_timezone(&chrono::Utc),
                    settings: &self.settings.widgets,
                    next_prayer: self.prayer_rt.next(now),
                    sunrise: self.prayer_rt.day.sunrise.format("%H:%M").to_string(),
                    week: &week,
                    battery: &self.battery,
                    weather: weather.as_ref(),
                    water_ml: (
                        self.pages.water.log.intake_ml,
                        crate::services::water::goal_ml(&self.settings.water),
                    ),
                    focus: (self.pages.focus.stats.minutes(), self.pages.focus.stats.sessions),
                    sys_pulse: &self.sys_pulse,
                };
                widgets_page::build_view(&ctx)
            });
            let prayer_view = on("prayer").then(|| {
                prayer_page::build_view(
                    &self.settings.prayer,
                    &self.prayer_rt.day,
                    &self.prayer_rt.next(now),
                    now,
                )
            });
            (today_view, widgets_view, prayer_view)
        }

        /// 1 Hz: prayer reminders / midnight recompute + background data refresh.
        fn tick_c2(&mut self) {
            let now = Local::now().naive_local();
            let prayer_page_visible = !self.settings.pages.hidden.iter().any(|p| p == "prayer");
            for r in self.prayer_rt.tick(&self.settings.prayer, now) {
                if self.effective_notch_alerts() && prayer_page_visible {
                    self.fire_prayer_reminder(r);
                }
            }
            {
                use chrono::Timelike;
                let m = |t: chrono::NaiveDateTime| (t.hour() * 60 + t.minute()) as i32;
                let d = &self.prayer_rt.day;
                let anchors = if self.settings.prayer.enabled {
                    [m(d.times[0]), m(d.sunrise), m(d.times[1]), m(d.times[3]), m(d.times[4])]
                } else {
                    crate::services::day_tint::FALLBACK
                };
                let mins = (now.hour() * 60 + now.minute()) as f32 + now.second() as f32 / 60.0;
                self.day_tint_col = crate::services::day_tint::day_tint(mins, anchors);
            }
            self.agenda
                .refresh_if_due(&self.tokio_rt, &self.bus, &self.settings.todo.calendar_ics_url);
            let w = &self.settings.widgets;
            let dock_weather = self.settings.dock.enabled && self.settings.dock.widgets.weather;
            if w.left == "weather" || w.right == "weather" || dock_weather {
                self.weather.refresh_if_due(
                    &self.tokio_rt,
                    &self.bus,
                    self.settings.prayer.lat,
                    self.settings.prayer.lon,
                );
            }
        }

        /// Early / at-time reminder as a Celestial Prayer Time Card, plus optional SMTC auto-pause & chime.
        fn fire_prayer_reminder(&mut self, r: Reminder) {
            let s = &self.settings.prayer;
            let name = PRAYER_NAMES[r.idx];
            let hhmm = self.prayer_rt.day.times[r.idx].format("%H:%M").to_string();
            let payload = match r.kind {
                ReminderKind::Early => Some(crate::platform::system_hud::prayer_card_payload(name, &hhmm, true)),
                ReminderKind::AtTime => {
                    if s.pause_media && self.media.playing {
                        self.media_ctrl.pause_detached();
                    }
                    if s.reminder {
                        if s.sound {
                            self.chime();
                        }
                        Some(crate::platform::system_hud::prayer_card_payload(name, &hhmm, false))
                    } else {
                        None
                    }
                }
            };
            if let Some(p) = payload {
                self.bus.emit(AppEvent::Popup(p));
            }
        }

        /// Today "Clear" and Widgets slot cycling. No Win32 calls: safe under the APP borrow.
        fn handle_c2_click(&mut self, lx: f32, ly: f32) -> bool {
            let slot = self
                .expanded_hits
                .widgets
                .slots
                .iter()
                .position(|r| r.contains(lx, ly))
                .filter(|_| self.on_page("widgets"));
            if self.expanded_hits.today.clear.contains(lx, ly) && self.on_page("today") {
                let _ = self.notif_svc.clear(&self.bus);
            } else if let Some(i) = slot {
                let w = &self.settings.widgets;
                let (key, cur, other) = if i == 0 {
                    ("left", &w.left, &w.right)
                } else {
                    ("right", &w.right, &w.left)
                };
                let next = next_widget(cur, other);
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "widgets": { (key): next } }));
                self.settings = self.settings_store.get();
            } else {
                return false;
            }
            self.render_frame();
            true
        }

        fn is_classic(&self) -> bool {
            !self
                .settings
                .appearance
                .notch_style
                .eq_ignore_ascii_case("floating")
        }

        fn desired_top_offset(&self) -> f32 {
            if self.is_classic() {
                0.0
            } else {
                FLOATING_TOP_OFFSET
            }
        }

        /// Single source of truth for whether synced lyrics are active (both expanded Music 2-col
        /// split and compact notch lyrics), gated on active playback so the user's toggle is kept.
        fn music_lyrics_active(&self) -> bool {
            self.settings.music.compact_lyrics
                && self.media.has_session
                && self.media.playing
                && !self.media.title.is_empty()
        }

        fn compute_target_mode_and_pill(&self) -> (u8, crate::render::tokens::PillGeometry) {
            let classic = self.is_classic();
            let (mode, pill) = if self.overlay_state.is_expanded() {
                let (w, h) = if self.ask.is_some() {
                    (PILL_EXPANDED.width, crate::render::tokens::ASK_PANEL_H)
                } else if self.webcam_mirror.is_some() || self.qr_share.is_some() {
                    (PILL_EXPANDED.width, 212.0)
                } else {
                    let pages = self.visible_pages();
                    let id = pages
                        .get(self.active_page_idx)
                        .map(|s| s.as_str())
                        .unwrap_or("music");
                    let h = crate::render::tokens::page_height(id);
                    let w = if id == "music" && self.music_lyrics_active() {
                        crate::render::tokens::PILL_EXPANDED_LYRICS_W
                    } else {
                        PILL_EXPANDED.width
                    };
                    (w, h)
                };
                (
                    6,
                    crate::render::tokens::PillGeometry {
                        width: w,
                        height: h,
                        ..PILL_EXPANDED
                    },
                )
            } else if self.active_hud.is_some() {
                (5, PILL_HUD)
            } else if let Some(p) = &self.active_popup {
                if crate::platform::system_hud::is_prayer_card(p) {
                    (
                        5,
                        crate::render::tokens::PillGeometry {
                            width: 280.0,
                            height: 72.0,
                            corner_radius: 22.0,
                        },
                    )
                } else {
                    let card = crate::platform::system_hud::is_bluetooth_card(p)
                        || crate::platform::system_hud::is_charging_card(p);
                    (5, if card { crate::render::tokens::PILL_POPUP_CARD } else { PILL_POPUP })
                }
            } else if self.ocr_toast.is_some() {
                (4, crate::render::tokens::ask_layout::PILL_OCR_TOAST)
            } else if !self.pages.peeks.is_empty() {
                (4, PILL_REMINDER)
            } else if self.clip_pill.is_some() || self.shot_pill.is_some() {
                (4, PILL_REMINDER)
            } else if self.activities.primary(self.settings.general.live_activities).is_some() {
                (3, crate::render::tokens::PILL_ACTIVITY)
            } else if self.media.has_session && self.media.playing && !self.media.title.is_empty() {
                if self.settings.music.compact_lyrics {
                    let (w, _) = self.compact_lyric_target_width();
                    (
                        0,
                        crate::render::tokens::PillGeometry {
                            width: w,
                            ..PILL_COMPACT_LYRICS
                        },
                    )
                } else {
                    (1, PILL_COMPACT_MEDIA)
                }
            } else if self.settings.general.mascot_idle {
                (1, PILL_MASCOT_IDLE)
            } else if self.settings.general.minimal {
                (2, PILL_MINIMAL)
            } else {
                (1, PILL_COMPACT_IDLE)
            };
            (
                mode,
                pill.for_style(classic)
                    .with_radius_scale(self.settings.appearance.corner_radius_scale),
            )
        }

        /// F6: which compact layout is showing (`u8::MAX` while expanded). Mirrors the priority
        /// chain of `compute_target_mode_and_pill`.
        fn compact_layout_key(&self) -> u8 {
            if self.overlay_state.is_expanded() {
                u8::MAX
            } else if self.active_hud.is_some() {
                0
            } else if self.active_popup.is_some() {
                1
            } else if self.ocr_toast.is_some() {
                2
            } else if !self.pages.peeks.is_empty() {
                3
            } else if self.clip_pill.is_some() {
                4
            } else if self.shot_pill.is_some() {
                10
            } else if self.activities.primary(self.settings.general.live_activities).is_some() {
                5
            } else if self.media.has_session && self.media.playing && !self.media.title.is_empty() {
                6 + self.settings.music.compact_lyrics as u8
            } else if self.settings.general.mascot_idle {
                11
            } else if self.settings.general.minimal {
                8
            } else {
                9
            }
        }

        fn trigger_mascot_reaction(
            &mut self,
            reaction: crate::render::ui_compact::MascotReaction,
            secs: f32,
        ) {
            self.mascot_reaction = Some((reaction, Instant::now() + std::time::Duration::from_secs_f32(secs)));
            self.ensure_anim_timer();
        }

        fn active_mascot_reaction(&mut self) -> Option<(crate::render::ui_compact::MascotReaction, f32)> {
            let (kind, until) = self.mascot_reaction?;
            let now = Instant::now();
            if now >= until {
                self.mascot_reaction = None;
                return None;
            }
            let rem = until.duration_since(now).as_secs_f32();
            Some((kind, (rem / 0.35).clamp(0.0, 1.0)))
        }

        /// Normalized cursor gaze `(-1..=1, -1..=1)` toward the pointer when within 300 logical px.
        fn compute_mascot_gaze(&self, pill: &PillRect) -> (f32, f32) {
            use windows::Win32::Foundation::{POINT, RECT};
            use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
            let mut pt = POINT::default();
            let mut wr = RECT::default();
            unsafe {
                if GetCursorPos(&mut pt).is_err() || GetWindowRect(self.hwnd, &mut wr).is_err() {
                    return (0.0, 0.0);
                }
            }
            let scale = self.compositor.effective_scale.max(0.5);
            let lx = (pt.x - wr.left) as f32 / scale;
            let ly = (pt.y - wr.top) as f32 / scale;
            let cx = pill.left + pill.width * 0.5;
            let cy = pill.top + pill.height * 0.5;
            let dx = lx - cx;
            let dy = ly - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > 300.0 {
                return (0.0, 0.0);
            }
            let weight = (1.0 - (dist / 300.0)).clamp(0.0, 1.0);
            let gx = (dx / 120.0).clamp(-1.0, 1.0) * weight;
            let gy = (dy / 90.0).clamp(-1.0, 1.0) * weight;
            (gx, gy)
        }

        fn sync_target_springs(&mut self) {
            let prev_mode = self.mode;
            let (next_mode, target_pill) = self.compute_target_mode_and_pill();
            let preset = SpringPreset::for_transition(prev_mode, next_mode);
            self.mode = next_mode;
            self.overlay_state
                .mode
                .store(next_mode, std::sync::atomic::Ordering::Relaxed);
            self.springs.transition_to(
                target_pill,
                next_mode == 6,
                self.desired_top_offset(),
                preset,
            );
            self.ensure_anim_timer();
        }

        fn set_expanded(&mut self, expanded: bool) {
            if self.overlay_state.is_expanded() == expanded {
                return;
            }
            self.overlay_state.set_expanded(expanded);
            if expanded {
                self.clip_pill = None;
                self.shot_pill = None;
            }
            if !expanded {
                self.ask = None;
                self.audio_picker_open = false;
                self.stop_mirror();
                self.stop_qr_share();
                self.reset_indicator_dock();
                self.end_input(true);
            }
            self.sync_target_springs();
        }

        fn stop_mirror(&mut self) {
            if let Some(mut m) = self.webcam_mirror.take() {
                m.stop();
            }
            self.mirror_bmp = None;
            self.mirror_frame_size = None;
            self.mirror_frame_seq = 0;
        }

        fn stop_qr_share(&mut self) {
            if let Some(mut s) = self.qr_share.take() {
                s.stop();
            }
        }

        fn show_transient_popup(&mut self, p: PopupEventPayload, dismiss_ms: u32) {
            self.active_popup = Some(p);
            self.active_hud = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HUD_DISMISS);
                let _ = SetTimer(self.hwnd, TIMER_POPUP_DISMISS, dismiss_ms, None);
            }
            self.sync_target_springs();
        }

        fn handle_preview_event(&mut self, kind: crate::platform::events::PreviewKind) {
            use crate::platform::events::PreviewKind;
            use crate::render::pages::{Peek, PeekSource};
            use crate::services::activities::{ActState, ActivityMsg};

            match kind {
                PreviewKind::VolumeHud => {
                    self.set_expanded(false);
                    self.active_popup = None;
                    self.active_hud = Some(HudEventPayload {
                        kind: "volume".to_string(),
                        value: 0.72,
                        muted: Some(false),
                        active: None,
                        label: Some("72%".to_string()),
                        at_bound: None,
                    });
                    self.springs.hud_level.set_target(0.72, SpringPreset::Hud);
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_POPUP_DISMISS);
                        let _ = SetTimer(self.hwnd, TIMER_HUD_DISMISS, 1800, None);
                    }
                    self.sync_target_springs();
                }
                PreviewKind::BluetoothCard => {
                    self.set_expanded(false);
                    self.show_transient_popup(
                        PopupEventPayload {
                            kind: "bluetooth".to_string(),
                            title: "AirPods Pro".to_string(),
                            subtitle: "Connected".to_string(),
                            level: Some(85),
                            state: "connected".to_string(),
                        },
                        3000,
                    );
                }
                PreviewKind::ChargingCard => {
                    self.set_expanded(false);
                    let payload = crate::platform::system_hud::preview_charging_card(82);
                    self.show_transient_popup(payload, 3000);
                }
                PreviewKind::DownloadActivity => {
                    self.set_expanded(false);
                    self.active_hud = None;
                    self.active_popup = None;
                    self.activities.apply(
                        ActivityMsg {
                            id: "dl:neux-preview.zip".to_string(),
                            label: "neux-preview.zip".to_string(),
                            value: Some(64),
                            state: ActState::Running,
                            clear: false,
                            action: None,
                        },
                        Instant::now(),
                    );
                    let bus = self.bus.clone();
                    self.tokio_rt.spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        bus.emit(AppEvent::Activity(ActivityMsg {
                            id: "dl:neux-preview.zip".to_string(),
                            label: "neux-preview.zip".to_string(),
                            value: Some(100),
                            state: ActState::Done,
                            clear: false,
                            action: None,
                        }));
                    });
                    self.sync_target_springs();
                }
                PreviewKind::Notification => {
                    self.set_expanded(false);
                    self.show_transient_popup(
                        PopupEventPayload {
                            kind: "notification".to_string(),
                            title: "Messages".to_string(),
                            subtitle: "Neux Liquid Glass looks awesome".to_string(),
                            level: None,
                            state: "Messages".to_string(),
                        },
                        3200,
                    );
                }
                PreviewKind::FocusSummary => {
                    self.set_expanded(false);
                    self.active_hud = None;
                    self.active_popup = None;
                    self.pages.peeks.push_back(Peek {
                        source: PeekSource::FocusSummary,
                        title: "Focus done \u{00B7} 3 notifications".to_string(),
                        subtitle: "Tap Show to review".to_string(),
                        shown_at: None,
                        url: None,
                    });
                    self.sync_target_springs();
                }
                PreviewKind::ColorPicker => {
                    self.set_expanded(false);
                    self.active_hud = None;
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_POPUP_DISMISS);
                    }
                    self.eyedropper_active = true;
                    self.eyedropper_arm_released = false;
                    if let Some(sample) = crate::platform::color_picker::sample_cursor_color() {
                        self.active_popup = Some(PopupEventPayload {
                            kind: "color".to_string(),
                            title: sample.hex.clone(),
                            subtitle: "Click to pick \u{00B7} Esc".to_string(),
                            level: None,
                            state: sample.hex,
                        });
                    }
                    self.sync_target_springs();
                    self.ensure_anim_timer();
                }
                PreviewKind::QuickMirror => {
                    if self.webcam_mirror.is_some() {
                        self.stop_mirror();
                        self.set_expanded(false);
                    } else {
                        self.ask = None;
                        self.stop_qr_share();
                        match crate::platform::webcam::WebcamMirror::start() {
                            Ok(mirror) => {
                                self.webcam_mirror = Some(mirror);
                                self.set_expanded(true);
                                self.sync_target_springs();
                                self.ensure_anim_timer();
                            }
                            Err(err) => {
                                self.show_transient_popup(
                                    PopupEventPayload {
                                        kind: "privacy".to_string(),
                                        title: "Quick Mirror".to_string(),
                                        subtitle: err,
                                        level: None,
                                        state: "cam".to_string(),
                                    },
                                    2800,
                                );
                            }
                        }
                    }
                }
                PreviewKind::CaffeineToggle => {
                    let on = self.caffeine.toggle();
                    self.set_expanded(false);
                    self.show_transient_popup(
                        PopupEventPayload {
                            kind: "caffeine".to_string(),
                            title: if on { "Caffeine On" } else { "Caffeine Off" }.to_string(),
                            subtitle: if on {
                                "Screen stays awake"
                            } else {
                                "Normal sleep restored"
                            }
                            .to_string(),
                            level: None,
                            state: if on { "caffeine_on" } else { "caffeine_off" }.to_string(),
                        },
                        2400,
                    );
                }
                PreviewKind::PrayerCard => {
                    let next = self.prayer_rt.next(Local::now().naive_local());
                    let hhmm = next.at.format("%H:%M").to_string();
                    self.set_expanded(false);
                    self.chime();
                    self.show_transient_popup(
                        crate::platform::system_hud::prayer_card_payload(
                            PRAYER_NAMES[next.idx],
                            &hhmm,
                            false,
                        ),
                        6000,
                    );
                }
            }
        }

        // ---- Quick tools: Ask Xarr + Smart OCR ----

        fn reset_indicator_dock(&mut self) {
            self.indicator_hot = false;
            self.dock_open = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_DOCK_HOLD);
            }
        }

        fn update_indicator_hover(&mut self) {
            let enabled = self.overlay_state.is_expanded()
                && self.ask.is_none()
                && self.settings.appearance.page_icons
                && self.visible_pages().len() >= 2;
            let hot = enabled
                && self
                    .hover_logical
                    .is_some_and(|(x, y)| self.expanded_hits.indicator.contains(x, y));
            if hot && !self.indicator_hot {
                self.indicator_hot = true;
                unsafe {
                    let _ = SetTimer(
                        self.hwnd,
                        TIMER_DOCK_HOLD,
                        crate::render::tokens::indicator_layout::HOLD_MS,
                        None,
                    );
                }
                self.ensure_anim_timer();
            } else if !hot && self.indicator_hot {
                self.reset_indicator_dock();
                self.ensure_anim_timer();
            }
        }

        /// Hover must not auto-expand the island over a reminder peek or the OCR toast.
        fn hover_open_allowed(&self) -> bool {
            self.pages.peeks.is_empty()
                && self.ocr_toast.is_none()
                && self.clip_pill.is_none()
                && self.shot_pill.is_none()
        }

        /// G2: a bitmap (no text) hit the clipboard -> screenshot pill. Reads the DIB on the UI
        /// thread (OpenClipboard does not pump messages); skips when muted / expanded / duplicate.
        fn on_clipboard_image(&mut self) {
            if !self.settings.shelf.screenshot_pill || self.overlay_state.is_expanded() || self.in_flow_mute() {
                return;
            }
            let Some((bgra, w, h)) = crate::platform::ocr::read_clipboard_dib_as_bgra() else {
                return;
            };
            let (w, h) = (w as u32, h as u32);
            if !self.shot_gate.check(w, h, shot_pill::pixel_hash(&bgra), Instant::now()) {
                return;
            }
            self.clip_pill = None;
            self.shot_pill = Some(ShotPill::new(ShotImage { bgra: Arc::new(bgra), w, h }));
            self.sync_target_springs();
        }

        fn run_shot_action(&mut self, act: ShotAction) {
            let Some(p) = self.shot_pill.take() else { return };
            let (bgra, w, h) = (p.img.bgra.clone(), p.img.w, p.img.h);
            let bus = self.bus.clone();
            match act {
                ShotAction::Shelf => {
                    let shelf = Arc::clone(&self.shelf);
                    self.tokio_rt.spawn_blocking(move || {
                        let _ = shelf.add_png(&bus, &bgra, w, h);
                    });
                }
                ShotAction::Text if !self.ocr_running => {
                    self.ocr_running = true;
                    self.ocr_toast = Some(OcrToast::new(ToastKind::Capturing));
                    self.tokio_rt.spawn_blocking(move || {
                        let r = crate::platform::ocr::ocr_bgra_to_result(&bgra, w as i32, h as i32);
                        bus.emit(AppEvent::OcrResult(r));
                    });
                }
                ShotAction::Text => {}
            }
            self.sync_target_springs();
            self.render_frame();
        }

        /// New clipboard text -> suggestion pill (never while expanded, muted by Flow mode, or on replay).
        fn on_clipboard_items(&mut self, items: Vec<ClipboardItem>) {
            let prev_max = self.clip_items.iter().map(|i| i.timestamp).max().unwrap_or(0);
            let newest = items.iter().max_by_key(|i| i.timestamp).cloned();
            self.clip_items = items;
            let Some(n) = newest else { return };
            let fresh = n.timestamp > prev_max
                && chrono::Utc::now().timestamp_millis() - n.timestamp < 3000;
            if !fresh
                || !self.settings.shelf.smart_clipboard
                || self.overlay_state.is_expanded()
                || self.in_flow_mute()
                || self.ocr_running
                || self.ocr_toast.is_some()
            {
                return;
            }
            let Some(sugg) = crate::services::smart_clip::classify_clip(&n.text) else {
                return;
            };
            self.clip_seq += 1;
            let id = self.clip_seq;
            if let crate::services::smart_clip::ClipSuggestion::Currency { amount, from, to } = sugg.clone() {
                let bus = self.bus.clone();
                self.tokio_rt.spawn(async move {
                    let result = crate::services::currency::convert_currency(amount, &from, &to)
                        .await
                        .map(|r| {
                            use crate::services::ask::fmt_number;
                            format!("{} {} = {} {}", fmt_number(r.amount), r.from, fmt_number(r.result), r.to)
                        });
                    bus.emit(AppEvent::ClipConverted { id, result });
                });
            }
            self.shot_pill = None;
            self.clip_pill = Some(ClipPill::new(id, sugg));
            self.sync_target_springs();
        }

        fn run_clip_action(&mut self, act: ClipAction) {
            match act {
                ClipAction::Copy(text) => {
                    self.tokio_rt.spawn_blocking(move || {
                        let _ = crate::platform::clipboard::set_clipboard_unicode_text(&text);
                    });
                }
                // ShellExecute may pump messages: wnd_proc opens it after the APP borrow ends.
                ClipAction::Open(url) => self.pending_url = Some(clip_pill::open_target(&url)),
                ClipAction::AddTodo(text) => {
                    let _ = self.pages.todo.add(&text, crate::services::todo::now_naive());
                }
            }
            self.clip_pill = None;
            self.sync_target_springs();
            self.render_frame();
        }

        /// Ctrl+Alt+Space (toggle) or OCR handoff (`context`): open the Ask Xarr panel in input mode.
        fn open_ask(&mut self, context: Option<String>) {
            self.ocr_toast = None;
            match (self.ask.as_mut(), context) {
                (Some(_), None) => {
                    self.close_ask();
                    return;
                }
                (Some(a), Some(c)) => a.set_context(c),
                (None, ctx) => {
                    let s = &self.settings.ask_xarr;
                    self.ask = Some(AskUi::new(ctx, &s.translate_from, &s.translate_to));
                }
            }
            self.reset_indicator_dock();
            self.set_expanded(true);
            self.begin_input();
            self.sync_target_springs();
            self.render_frame();
        }

        fn close_ask(&mut self) {
            self.ask = None;
            self.end_input(true);
            self.sync_target_springs();
            self.render_frame();
        }

        fn apply_ask_effect(&mut self, fx: AskEffect) {
            match fx {
                AskEffect::None => return,
                AskEffect::Redraw => {}
                AskEffect::Close => {
                    self.close_ask();
                    return;
                }
                AskEffect::Focus => self.begin_input(),
                AskEffect::Send(id, job) => {
                    let model = self.settings.ask_xarr.model.clone();
                    ask_svc::spawn_job(&self.tokio_rt, self.bus.clone(), id, job, model);
                }
                AskEffect::Copy(text) => {
                    // Clipboard writes happen off the UI thread.
                    self.tokio_rt.spawn_blocking(move || {
                        let _ = crate::platform::clipboard::set_clipboard_unicode_text(&text);
                    });
                }
                AskEffect::StartTimer(d, label) => {
                    self.activities.start_timer(label, d, Instant::now());
                    self.close_ask();
                    return;
                }
                AskEffect::StopTimers => {
                    self.activities.clear_timers();
                    self.close_ask();
                    return;
                }
                AskEffect::SaveLangs(from, to) => {
                    let _ = self.settings_store.update_patch(serde_json::json!({
                        "askXarr": { "translateFrom": from, "translateTo": to }
                    }));
                    self.settings = self.settings_store.get();
                }
            }
            self.render_frame();
        }

        /// Ctrl+Alt+T: launch the screen clip + offline OCR on the tokio runtime.
        fn start_ocr(&mut self) {
            if self.ocr_running {
                return;
            }
            self.ocr_running = true;
            self.ocr_toast = Some(OcrToast::new(ToastKind::Capturing));
            let bus = self.bus.clone();
            self.tokio_rt.spawn(async move {
                let _ = crate::platform::ocr::run_smart_ocr_capture(bus).await;
            });
            self.sync_target_springs();
            self.render_frame();
        }

        fn on_ocr_result(&mut self, r: crate::platform::ocr::SmartOcrResult) {
            self.ocr_running = false;
            let toast = OcrToast::from_result(&r);
            match (self.ask.as_mut(), &toast.kind) {
                // Ask Xarr already open: hand the text straight in as context.
                (Some(a), ToastKind::Done { text }) => {
                    a.set_context(text.clone());
                    self.ocr_toast = None;
                }
                _ => self.ocr_toast = Some(toast),
            }
            self.sync_target_springs();
        }

        fn apply_toast_action(&mut self, act: ToastAction) {
            match act {
                ToastAction::None => {}
                ToastAction::Ask(text) => self.open_ask(Some(text)),
                ToastAction::Dismiss => {
                    self.ocr_toast = None;
                    self.sync_target_springs();
                    self.render_frame();
                }
            }
        }

        /// 1 Hz: auto-dismiss the OCR toast.
        fn tick_quick(&mut self) {
            if self.ocr_toast.as_ref().is_some_and(|t| t.expired(Instant::now())) {
                self.ocr_toast = None;
                self.sync_target_springs();
            }
            // Smart clipboard pill: hover keeps it open, otherwise it leaves after SHOW_SECS.
            let now = Instant::now();
            if self.pointer_inside {
                if let Some(p) = self.clip_pill.as_mut() {
                    p.since = now;
                }
            } else if self.clip_pill.as_ref().is_some_and(|p| p.expired(now)) {
                self.clip_pill = None;
                self.sync_target_springs();
            }
            if self.pointer_inside {
                if let Some(p) = self.shot_pill.as_mut() {
                    p.since = now;
                }
            } else if self.shot_pill.as_ref().is_some_and(|p| p.expired(now)) {
                self.shot_pill = None;
                self.sync_target_springs();
            }
        }

        /// Enter text-input focus mode (field click). Win32 side runs after the borrow.
        fn begin_input(&mut self) {
            if !self.overlay_state.is_input_focused() {
                self.overlay_state
                    .input_focused
                    .store(true, Ordering::Relaxed);
                self.pending_focus = Some(FocusReq::Enter);
            }
        }

        /// Leave input focus mode; `restore` hands the foreground back. Typed text is kept.
        fn end_input(&mut self, restore: bool) {
            self.notes_focused = false;
            if self.overlay_state.input_focused.swap(false, Ordering::Relaxed) {
                self.pending_focus = Some(FocusReq::Leave(restore));
                if !self.pointer_inside && self.overlay_state.is_expanded() {
                    unsafe {
                        let _ = SetTimer(self.hwnd, TIMER_HOVER_CLOSE, HOVER_CLOSE_DELAY_MS, None);
                    }
                }
            }
        }

        fn chime(&self) {
            if self.settings.general.sound {
                unsafe {
                    // System "Asterisk" sound alias; async so the UI thread never blocks.
                    let _ = PlaySoundW(
                        w!("SystemAsterisk"),
                        None,
                        SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
                    );
                }
            }
        }

        /// 1 Hz service tick: focus timer, reminders, peek expiry, iCal refresh.
        fn tick_pages(&mut self) {
            let phase_before = (self.pages.focus.timer.phase, self.pages.focus.timer.running);
            let (chime, peeks_changed) = self
                .pages
                .tick(&self.settings, self.overlay_state.is_expanded());
            // F8: a Pomodoro phase ending, or the water goal first reached today, cheers the mascot up.
            let goal_met = self.pages.water.log.intake_ml
                >= crate::services::water::goal_ml(&self.settings.water);
            let finished = (self.pages.focus.timer.phase, self.pages.focus.timer.running) != phase_before
                && phase_before.1;
            let pomodoro_visible = !self.settings.pages.hidden.iter().any(|p| p == "pomodoro");
            if finished && phase_before.0 == crate::services::focus::Phase::Focus {
                let summary = self.focus_summary.finish();
                if self.effective_notch_alerts() && pomodoro_visible {
                    if let (true, Some(title)) = (self.settings.pomodoro.focus_summary, summary) {
                        self.pages.push_focus_summary(title);
                        self.sync_target_springs();
                    }
                }
            }
            if finished || (goal_met && self.water_goal_met == Some(false)) {
                self.happy_until =
                    Some(Instant::now() + std::time::Duration::from_secs_f32(crate::services::mood::HAPPY_SECS));
            }
            self.water_goal_met = Some(goal_met);
            if chime {
                self.chime();
            }
            // F1: Code in the foreground for 3 min with the timer idle -> one "Start a focus session?" per hour.
            let nudge = self.effective_notch_alerts()
                && pomodoro_visible
                && self.settings.general.context_aware
                && crate::platform::foreground::should_nudge(
                    self.code_since.map_or(0, |t| t.elapsed().as_secs()),
                    !self.pages.focus.timer.running,
                    self.overlay_state.is_expanded(),
                    self.last_nudge.map(|t| t.elapsed().as_secs()),
                );
            if nudge {
                self.last_nudge = Some(Instant::now());
                self.pages.push_focus_nudge();
            }
            if peeks_changed || nudge {
                self.sync_target_springs();
            }
        }

        /// Smart Flow Mode: true when Pomodoro is actively focusing and popup muting is enabled.
        fn in_flow_mute(&self) -> bool {
            self.settings.pomodoro.flow_mode
                && self.settings.pomodoro.flow_mute_notifications
                && self.pages.focus.timer.running
                && self.pages.focus.timer.phase == crate::services::focus::Phase::Focus
        }

        /// 1 Hz: sample SystemPulse only when compact telemetry, the system_pulse widget, or Dock sys_stats is active.
        fn tick_sys_pulse(&mut self) {
            let need = self.settings.general.compact_sys_pulse
                || self.settings.widgets.left == "system_pulse"
                || self.settings.widgets.right == "system_pulse"
                || (self.settings.dock.enabled && self.settings.dock.widgets.sys_stats);
            if need {
                self.sys_pulse = self.sys_pulse_sampler.sample();
            }
        }

        fn submit_note_input(&mut self) {
            let text = self.notes_input.text().trim().to_string();
            if !text.is_empty() {
                if self.notes_store.add(text).is_some() {
                    self.notes_store.save();
                    self.notes_selected = 0;
                }
            }
            self.notes_input.clear();
            self.end_input(true);
        }

        fn handle_page_action(&mut self, a: crate::render::pages::PageAction) {
            match a {
                PageAction::NoteSelect(i) => {
                    self.notes_selected = i;
                }
                PageAction::NoteDelete(i) => {
                    if let Some(id) = self.notes_store.items().get(i).map(|n| n.id.clone()) {
                        if self.notes_store.remove(&id) {
                            self.notes_store.save();
                            let len = self.notes_store.items().len();
                            if self.notes_selected >= len {
                                self.notes_selected = len.saturating_sub(1);
                            }
                        }
                    }
                }
                PageAction::NoteCopy(i) => {
                    if let Some(text) = self.notes_store.items().get(i).map(|n| n.text.clone()) {
                        self.tokio_rt.spawn_blocking(move || {
                            let _ = crate::platform::clipboard::set_clipboard_unicode_text(&text);
                        });
                    }
                }
                PageAction::NoteAsk(i) => {
                    if let Some(text) = self.notes_store.items().get(i).map(|n| n.text.clone()) {
                        self.open_ask(Some(text));
                        return;
                    }
                }
                PageAction::NoteField => {
                    self.notes_focused = true;
                    self.begin_input();
                }
                PageAction::NoteAdd => {
                    self.submit_note_input();
                }
                other => {
                    let reset_focus_summary = matches!(
                        other,
                        PageAction::FocusToggle | PageAction::FocusReset | PageAction::FocusSkip
                    );
                    match self.pages.page_action(other, &self.settings) {
                        PageEffect::None => {}
                        PageEffect::FocusInput => {
                            self.notes_focused = false;
                            self.begin_input();
                        }
                        PageEffect::CalViewChanged { week } => {
                            let _ = self
                                .settings_store
                                .update_patch(serde_json::json!({ "todo": { "calendarWeek": week } }));
                            self.settings = self.settings_store.get();
                        }
                    }
                    if reset_focus_summary {
                        self.focus_summary.start();
                    }
                }
            }
            self.render_frame();
        }

        fn handle_peek_action(&mut self, act: crate::render::pages::PeekAction) {
            if act == crate::render::pages::PeekAction::StartFocus {
                self.focus_summary.start();
            }
            if let Some(url) = self.pages.peek_action(act, &self.settings) {
                self.pending_url = Some(url);
            }
            if act == crate::render::pages::PeekAction::Show {
                if let Some(i) = self.visible_pages().iter().position(|p| p == "today") {
                    self.go_to_page(i, 0);
                }
                self.set_expanded(true);
            }
            self.pages.peek_hits.clear();
            self.sync_target_springs();
            self.render_frame();
        }

        /// `WM_KEYDOWN` while a field has focus.
        fn handle_input_key(&mut self, vk: u32) {
            if self.notes_focused {
                match classify_key(vk) {
                    KeyAction::Edit(k) => {
                        if self.notes_input.edit(k) {
                            self.render_frame();
                        }
                    }
                    KeyAction::Submit => {
                        self.submit_note_input();
                        self.render_frame();
                    }
                    KeyAction::Cancel => {
                        self.notes_input.clear();
                        self.end_input(true);
                        self.render_frame();
                    }
                    KeyAction::Ignore => {}
                }
                return;
            }
            match classify_key(vk) {
                KeyAction::Edit(k) => {
                    if self.pages.input.edit(k) {
                        self.render_frame();
                    }
                }
                KeyAction::Submit => {
                    self.pages.submit_input();
                    self.end_input(true);
                    self.render_frame();
                }
                KeyAction::Cancel => {
                    self.pages.input.clear();
                    self.end_input(true);
                    self.render_frame();
                }
                KeyAction::Ignore => {}
            }
        }

        /// Switch to page `idx`, sliding the old one out in direction `dir` (+1 forward).
        fn go_to_page(&mut self, idx: usize, dir: i32) {
            if idx == self.active_page_idx {
                return;
            }
            self.list_scroll = 0;
            if self.overlay_state.is_expanded() && dir != 0 {
                self.page_out = Some((self.active_page_idx, dir));
                self.motion.snap("page", 0.0);
                self.motion.spring("page", 1.0, MotionPreset::Page);
                self.ensure_anim_timer();
            }
            self.audio_picker_open = false;
            self.active_page_idx = idx;
            if self.overlay_state.is_expanded() {
                self.sync_target_springs();
            }
        }

        fn step_page(&mut self, dir: i32) {
            let count = self.visible_pages().len();
            self.go_to_page(page_step(self.active_page_idx, dir, count), dir);
        }

        /// F8: seconds since the last keyboard / mouse input system-wide.
        fn user_idle_secs() -> u64 {
            use windows::Win32::System::SystemInformation::GetTickCount;
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
            let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            // SAFETY: `li` is a valid, correctly sized out-parameter.
            if unsafe { GetLastInputInfo(&mut li) }.as_bool() {
                (unsafe { GetTickCount() }.wrapping_sub(li.dwTime) / 1000) as u64
            } else {
                0
            }
        }

        /// F8: current mascot mood (None when the setting is off).
        fn current_mood(&self) -> Option<crate::services::mood::Mood> {
            use chrono::Timelike;
            if !self.settings.appearance.mascot_moods {
                return None;
            }
            let now = Local::now();
            let w = &self.settings.water;
            Some(crate::services::mood::pick_mood(&crate::services::mood::MoodInputs {
                happy: self.happy_until.is_some_and(|t| Instant::now() < t),
                idle_secs: Self::user_idle_secs(),
                focus_running: self.pages.focus.timer.running,
                thirsty: w.enabled
                    && crate::services::mood::water_behind_pace(
                        self.pages.water.log.intake_ml,
                        crate::services::water::goal_ml(w),
                        now.hour() as f32 + now.minute() as f32 / 60.0,
                        w.start_hour,
                        w.end_hour,
                    ),
                music: self.media.has_session && self.media.playing,
            }))
        }

        /// Poll live cursor color while interactive Eyedropper mode is active.
        fn tick_eyedropper(&mut self) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
            };
            if !self.eyedropper_active {
                return;
            }
            let ldown = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let rdown = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            if rdown || esc {
                self.eyedropper_active = false;
                self.eyedropper_arm_released = false;
                self.active_popup = None;
                self.sync_target_springs();
                return;
            }
            let sample = crate::platform::color_picker::sample_cursor_color();
            if !self.eyedropper_arm_released {
                if !ldown {
                    self.eyedropper_arm_released = true;
                }
            } else if ldown {
                self.eyedropper_active = false;
                self.eyedropper_arm_released = false;
                if let Some(s) = sample {
                    let hex_copy = s.hex.clone();
                    self.tokio_rt.spawn_blocking(move || {
                        let _ = crate::platform::clipboard::set_clipboard_unicode_text(&hex_copy);
                    });
                    self.chime();
                    self.show_transient_popup(
                        PopupEventPayload {
                            kind: "color".to_string(),
                            title: s.hex.clone(),
                            subtitle: format!("Copied \u{00B7} {}", s.rgb_text),
                            level: None,
                            state: s.hex,
                        },
                        2800,
                    );
                } else {
                    self.active_popup = None;
                    self.sync_target_springs();
                }
                return;
            }
            if let Some(s) = sample {
                let changed = self
                    .active_popup
                    .as_ref()
                    .is_none_or(|p| p.kind != "color" || p.state != s.hex);
                if changed {
                    self.active_popup = Some(PopupEventPayload {
                        kind: "color".to_string(),
                        title: s.hex.clone(),
                        subtitle: "Click to pick \u{00B7} Esc".to_string(),
                        level: None,
                        state: s.hex,
                    });
                    self.sync_target_springs();
                }
            }
        }

        fn needs_high_fps(&self) -> bool {
            self.eyedropper_active
                || !self.springs.is_settled()
                || self.motion.is_animating()
                || self.ctl_motion.borrow().is_animating()
                || self.webcam_mirror.is_some()
        }

        fn needs_continuous_animation(&self) -> bool {
            if self.eyedropper_active {
                return true;
            }
            if !self.springs.is_settled() || self.motion.is_animating() {
                return true;
            }
            // ---- D3 ---- control springs, marquee / equalizer on the current expanded page.
            if self.ctl_motion.borrow().is_animating() || self.expanded_hits.keep_animating {
                return true;
            }
            // Live webcam mirror frames must keep repainting while active.
            if self.webcam_mirror.is_some() {
                return true;
            }
            if self.settings.appearance.reduced_motion {
                return false;
            }
            // Live Ask Neuxie mascot avatar animation (blinking, thinking pulse, reply joy).
            if self.ask.is_some() {
                return true;
            }
            // Keep 60 fps icon animations alive while transient HUD, Popup, Peek, or quick pills are visible.
            if self.active_hud.is_some()
                || self.active_popup.is_some()
                || !self.pages.peeks.is_empty()
                || self.clip_pill.is_some()
                || self.shot_pill.is_some()
                || self.ocr_toast.is_some()
            {
                return true;
            }
            // Equalizer bars animate while media is actively playing in compact mode.
            if self.media.has_session && self.media.playing && !self.overlay_state.is_expanded() {
                return true;
            }
            // Seek bar, synced lyrics, and top-right mini waveform advance while expanded & playing.
            if self.media.has_session && self.media.playing && self.overlay_state.is_expanded() {
                return true;
            }
            // Live Activity indeterminate spinner.
            if self.mode == 3 && self.activities.spinner_visible(self.settings.general.live_activities) {
                return true;
            }
            // Gentle mascot breathing / Full Mascot Idle face animation in compact idle mode.
            if self.settings.general.island_enabled
                && !self.overlay_state.fullscreen_hidden.load(Ordering::Relaxed)
                && !self.overlay_state.is_expanded()
                && (self.settings.general.mascot_idle
                    || (!self.settings.general.minimal && self.settings.general.mascot))
                && (!self.media.has_session || !self.media.playing)
                && self.active_hud.is_none()
                && self.active_popup.is_none()
            {
                return true;
            }
            false
        }

        fn ensure_anim_timer(&mut self) {
            if !self.anim_timer_active {
                self.anim_timer_active = true;
                self.last_frame = Instant::now();
                // Safety fallback timer so animations never freeze during Win32 modal loops
                // (e.g. window drag, context menu, or file picker); killed immediately on settle.
                unsafe {
                    let _ = SetTimer(self.hwnd, TIMER_ANIM, 33, None);
                }
            }
        }

        fn stop_anim_timer_if_idle(&mut self) {
            if self.anim_timer_active && !self.needs_continuous_animation() {
                self.anim_timer_active = false;
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_ANIM);
                }
                self.compositor.trim_gpu();
            }
        }

        fn refresh_clock(&mut self) -> bool {
            let now = Local::now();
            let new_clock = now.format("%H:%M").to_string();
            let new_date = now.format("%a %d").to_string();
            let new_header = now.format("%a %d %b %Y").to_string();
            let changed = new_clock != self.clock_text
                || new_date != self.date_text
                || new_header != self.header_date;
            if changed {
                self.clock_text = new_clock;
                self.date_text = new_date;
                self.header_date = new_header;
            }
            changed
        }

        fn reposition_and_resize(&mut self) {
            if let Ok(geom) = reposition_overlay_window(
                self.hwnd.0 as isize,
                None,
                &self.settings,
                &self.monitor_ctrl,
                self.overlay_state.is_expanded(),
            ) {
                let _ = self.compositor.resize(
                    geom.width.max(1) as u32,
                    geom.height.max(1) as u32,
                    geom.effective_scale as f32,
                );
                // Re-render immediately so the resized swapchain shows crisp centered content
                self.ensure_anim_timer();
            }
        }

        fn current_pill_rect(&self) -> PillRect {
            // Hover "bump" (design-spec §7): +BUMP_DW width, +BUMP_DH height while hovering compact.
            let bump = self.motion.value("bump");
            // F6: liquid squash-and-stretch between compact layouts (zero when expanded / reduced).
            let (ldw, ldh) = if self.layout_key == u8::MAX || self.settings.appearance.reduced_motion {
                (0.0, 0.0)
            } else {
                crate::render::motion::liquid_offsets(self.motion.value("liquid"))
            };
            let mut pill = PillRect::centered(
                self.springs.width.value * (1.0 + ldw)
                    + self.springs.hud_bounce.value
                    + crate::render::tokens::BUMP_DW * bump,
                self.springs.height.value * (1.0 + ldh) + crate::render::tokens::BUMP_DH * bump,
                self.springs.corner_radius.value,
                self.springs.top_offset.value,
                self.is_classic(),
            );
            pill.left += self.motion.value("gesture_nx"); // F7 rubber-band nudge (0 when idle)
            pill
        }

        /// F7: gestures are live only on the compact island with the setting on.
        fn gestures_active(&self) -> bool {
            self.settings.general.gestures
                && !self.overlay_state.is_expanded()
                && self.ask.is_none()
        }

        /// Release of a gesture press: classify and act. `Tap` keeps the old click behavior.
        fn finish_gesture(&mut self, lx: f32, ly: f32) {
            let Some(g) = self.gesture.take() else {
                return;
            };
            self.motion.spring("gesture_nx", 0.0, MotionPreset::Bump);
            self.ensure_anim_timer();
            if g.hold_fired {
                return; // Ask already opened by the hold timer
            }
            let held = g.t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
            use crate::render::gestures::{classify_gesture, Gesture};
            match classify_gesture(lx - g.x0, ly - g.y0, held, g.moved_max) {
                Gesture::SwipeLeft => {
                    let _ = self.media_ctrl.next_track();
                }
                Gesture::SwipeRight => {
                    let _ = self.media_ctrl.prev_track();
                }
                Gesture::Hold => self.open_ask(None),
                Gesture::Tap => self.handle_left_click(g.x0, g.y0),
            }
            self.render_frame();
        }

        fn render_frame(&mut self) {
            // Re-sync springs when mode or dynamic target dimensions (page height, lyrics) change.
            let (next_mode, next_pill) = self.compute_target_mode_and_pill();
            if next_mode != self.mode
                || (next_pill.width - self.springs.width.target).abs() > 0.5
                || (next_pill.height - self.springs.height.target).abs() > 0.5
                || (next_pill.corner_radius - self.springs.corner_radius.target).abs() > 0.5
            {
                self.sync_target_springs();
            }
            let now = Instant::now();
            let dt = now.duration_since(self.last_frame).as_secs_f32();
            self.last_frame = now;

            self.springs.step(
                dt,
                self.settings.appearance.fast_animation,
                self.settings.appearance.reduced_motion,
            );
            let reduced = self.settings.appearance.reduced_motion;
            self.motion.configure(reduced, self.settings.appearance.fast_animation);
            self.compositor.reduced_motion.set(reduced);
            // F6: a compact -> compact layout change restarts the liquid spring (never on expand/collapse).
            let key = self.compact_layout_key();
            if key != self.layout_key {
                let compact_swap = key != u8::MAX && self.layout_key != u8::MAX && !reduced;
                self.motion.snap("liquid", if compact_swap { 0.0 } else { 1.0 });
                self.layout_key = key;
            }
            let liquid_p = if reduced {
                1.0
            } else {
                self.motion.spring("liquid", 1.0, MotionPreset::Content).clamp(0.0, 1.0)
            };
            self.motion.step(dt);
            {
                // ---- D3 ----
                let mut ctl = self.ctl_motion.borrow_mut();
                ctl.configure(reduced, self.settings.appearance.fast_animation);
                ctl.step(dt);
            }
            let expanded = self.overlay_state.is_expanded();
            let bump_on = self.pointer_inside && !expanded && self.mode != 4;
            self.motion.spring("bump", bump_on as u8 as f32, MotionPreset::Bump);
            let nudge = match &self.gesture {
                Some(g) if !reduced && !g.hold_fired => crate::render::gestures::rubber_nudge(g.dx),
                _ => 0.0,
            };
            self.motion.spring("gesture_nx", nudge, MotionPreset::Bump);

            let pill = self.current_pill_rect();
            let target_pill = PillRect::centered(
                self.springs.width.target,
                self.springs.height.target,
                self.springs.corner_radius.target,
                self.springs.top_offset.target,
                self.is_classic(),
            );
            self.compositor.update_hit_region_smooth(
                &pill,
                &target_pill,
                self.springs.is_settled(),
            );

            let want_glass = self.settings.appearance.glass
                && self.win_transparency
                && !self.battery.battery_saver;
            let glass_style = crate::render::tokens::GlassStyle::parse(&self.settings.appearance.glass_style);
            let glass_active = self
                .compositor
                .update_glass_backdrop(&pill, want_glass, glass_style);

            // Resolve cached album art GPU bitmap if SMTC provided an art hash.
            let art_bytes = self
                .media
                .art_hash
                .as_deref()
                .and_then(|h| self.media_ctrl.art_cache.get(h))
                .map(|a| a.bytes);
            let album_bmp = self
                .compositor
                .resolve_album_art(self.media.art_hash.as_deref(), art_bytes.as_deref());
            let notch_theme = crate::render::tokens::NotchTheme::resolve(
                &self.settings.appearance.theme_id,
                &self.settings.appearance.accent_color,
            );
            // Album accent: one sampler, cached per art hash (fallback to user theme accent).
            let art_accent = crate::render::ui_compact::album_accent(
                &self.compositor,
                self.media.art_hash.as_deref(),
                art_bytes.as_deref(),
            );
            let music_accent = if notch_theme.id == crate::render::tokens::NotchThemeId::Custom {
                notch_theme.accent
            } else {
                art_accent.unwrap_or(notch_theme.accent)
            };

            let expand_t = self.springs.expand_t();
            let compact_opacity = (1.0 - expand_t * 1.8).clamp(0.0, 1.0);
            let expanded_opacity = ((expand_t - 0.35) / 0.65).clamp(0.0, 1.0);
            let anim_secs = self.start_time.elapsed().as_secs_f32();

            // F4 music pulse: thread captures while compact island pulse or Dock audio wave is active.
            let dock_wave_on = self.settings.dock.enabled
                && self.settings.dock.widgets.audio_wave
                && self.media.has_session
                && self.media.playing;
            let pulse_on = (self.settings.appearance.music_pulse
                && !reduced
                && !expanded
                && self.media.has_session
                && self.media.playing)
                || dock_wave_on;
            self.audio_pulse_gate.set_active(pulse_on);
            let pulse_lvl = self.motion.spring(
                "pulse_lvl",
                if pulse_on { self.audio_level } else { 0.0 },
                MotionPreset::Content,
            );
            let pulse_kick = self.motion.spring("pulse_kick", 0.0, MotionPreset::Content);
            let pulse_amp = if pulse_on {
                (pulse_lvl + 0.35 * pulse_kick).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let shell = if pulse_amp > 0.001 {
                let s = 1.0 + 0.012 * pulse_amp;
                crate::render::compositor::PillRect {
                    left: pill.left - pill.width * (s - 1.0) * 0.5,
                    width: pill.width * s,
                    height: pill.height * s,
                    ..pill
                }
            } else {
                pill
            };

            self.compositor.begin_frame();
            let day_tint = if self.settings.appearance.day_tint {
                self.day_tint_col
            } else {
                crate::render::tokens::Rgba::new(0.0, 0.0, 0.0, 0.0)
            };
            let glass_style =
                crate::render::tokens::GlassStyle::parse(&self.settings.appearance.glass_style);
            self.compositor.draw_pill_shell(
                &shell,
                glass_active,
                glass_style,
                self.settings.appearance.glass_tint,
                &notch_theme,
                self.hover_logical,
                reduced,
            );

            // D6/D9 ambient album-art bottom gradient glow (unified lyrics toggle in expanded & compact).
            let lyrics_active = self.music_lyrics_active();
            let expanded_glow = lyrics_active
                && self.on_music_page()
                && self.ask.is_none()
                && expanded_opacity > 0.05;
            let compact_glow = lyrics_active
                && self.active_hud.is_none()
                && self.active_popup.is_none()
                && self.mode != 4
                && self.mode != 3
                && compact_opacity > 0.02;
            let glow_alpha = if expanded_glow {
                crate::render::tokens::AMBIENT_GLOW_ALPHA * expanded_opacity
            } else if compact_glow {
                crate::render::tokens::AMBIENT_GLOW_ALPHA * compact_opacity
            } else {
                0.0
            };
            if glow_alpha > 0.004 {
                self.compositor
                    .draw_pill_ambient_glow(&pill, music_accent, glow_alpha);
            }

            // E1 subtle 1 px context-aware rim glow around the island squircle.
            if self.settings.appearance.context_rim_glow {
                use crate::render::tokens::{colors, NotchThemeId, Rgba};
                // F5: the day tint only colours the neutral rim (accent rims keep their hue).
                let neutral = if notch_theme.id == NotchThemeId::Custom {
                    notch_theme.neutral_rim
                } else {
                    crate::services::day_tint::rim(notch_theme.neutral_rim, day_tint)
                };
                let rim_col = if self.ask.is_some() {
                    colors::CYAN.with_alpha(0.30)
                } else if expanded {
                    let pages = self.visible_pages();
                    let cur_id = pages
                        .get(self.active_page_idx)
                        .map(|s| s.as_str())
                        .unwrap_or("music");
                    match cur_id {
                        "music" if self.media.has_session && !self.media.title.is_empty() => {
                            music_accent.with_alpha(0.30)
                        }
                        "pomodoro" => colors::PURPLE.with_alpha(0.32),
                        "prayer" | "todo" => colors::ORANGE.with_alpha(0.28),
                        "water" => colors::CYAN.with_alpha(0.30),
                        "notes" => Rgba::hex(0x2DD4BF, 0.30),
                        _ => neutral,
                    }
                } else if self.media.has_session && self.media.playing && !self.media.title.is_empty() {
                    music_accent.with_alpha(0.30 + 0.45 * pulse_amp)
                } else if self.pages.focus.timer.running {
                    colors::PURPLE.with_alpha(0.32)
                } else {
                    neutral
                };
                self.compositor.draw_pill_rim_glow(&shell, rim_col);
            }

            self.pages.peek_hits.clear();
            if compact_opacity > 0.02 && self.mode == 4 && self.ocr_toast.is_some() {
                if let Some(t) = self.ocr_toast.as_mut() {
                    let comp = &self.compositor;
                    let motion = &mut self.motion;
                    let hover = self.hover_logical;
                    t.hits = comp.with_light_ink_remap(notch_theme.is_light, || {
                        ocr_toast::draw(comp, motion, &pill, t, hover, compact_opacity)
                    });
                }
            } else if compact_opacity > 0.02 && self.mode == 4 && !self.pages.peeks.is_empty() {
                if let Some(p) = self.pages.peeks.front() {
                    let comp = &self.compositor;
                    let motion = &mut self.motion;
                    let hover = self.hover_logical;
                    self.pages.peek_hits = comp.with_light_ink_remap(notch_theme.is_light, || {
                        peek::draw(comp, motion, &pill, p, hover, compact_opacity)
                    });
                }
            } else if compact_opacity > 0.02 && self.mode == 4 && self.clip_pill.is_some() {
                if let Some(p) = self.clip_pill.as_mut() {
                    let comp = &self.compositor;
                    let motion = &mut self.motion;
                    let hover = self.hover_logical;
                    comp.with_light_ink_remap(notch_theme.is_light, || {
                        clip_pill::draw(comp, motion, &pill, p, hover, compact_opacity);
                    });
                }
            } else if compact_opacity > 0.02 && self.mode == 4 && self.shot_pill.is_some() {
                if let Some(p) = self.shot_pill.as_mut() {
                    let comp = &self.compositor;
                    let motion = &mut self.motion;
                    let hover = self.hover_logical;
                    comp.with_light_ink_remap(notch_theme.is_light, || {
                        shot_pill::draw(comp, motion, &pill, p, hover, compact_opacity);
                    });
                }
            } else if compact_opacity > 0.02
                && self.mode == 3
                && self.activities.primary(self.settings.general.live_activities).is_some()
            {
                if let Some((a, extra)) = self.activities.primary(self.settings.general.live_activities) {
                    use crate::services::activities::ActState;
                    // Done / Failed icon pops 0.8 -> 1 with overshoot; rests at 0.8 while running.
                    let finished = a.state != ActState::Running;
                    let pop = self.motion.spring(
                        "act_pop",
                        if finished { 1.0 } else { 0.8 },
                        MotionPreset::Press,
                    );
                    let comp = &self.compositor;
                    comp.with_light_ink_remap(notch_theme.is_light, || {
                        crate::render::ui_compact::draw_activity(
                            comp,
                            &pill,
                            &crate::render::ui_compact::ActivityView {
                                label: &a.label,
                                value: a.value,
                                remaining: a.remaining_secs(Instant::now()).filter(|_| a.state == ActState::Running),
                                state: a.state,
                                extra,
                                pop,
                                anim_time_secs: anim_secs,
                                reduced_motion: reduced,
                                opacity: compact_opacity,
                            },
                        );
                    });
                }
            } else if compact_opacity > 0.02 {
                let (cur_lyric, _) = self.compact_lyric_pair();
                let compact_line = crate::render::ui_compact::compact_lyric_display(
                    self.settings.music.show_lyrics,
                    self.has_synced_lyrics(),
                    cur_lyric,
                    &self.media.title,
                )
                .to_string();
                let focus_label = self.pages.focus_label();
                // ---- D2 ---- compact animation values (dissolve, icon pop, equalizer, lyric slide).
                let music = self.media.has_session && self.media.playing && !self.media.title.is_empty();
                let fx_display = if self.settings.music.compact_lyrics {
                    compact_line.as_str()
                } else {
                    ""
                };
                let mascot_idle_active = self.settings.general.mascot_idle;
                let compact_fx = crate::render::ui_compact::CompactFx::compute(
                    &mut self.motion,
                    &crate::render::ui_compact::FxInput {
                        hud: self.active_hud.is_some(),
                        popup: self.active_popup.is_some(),
                        music,
                        minimal: !mascot_idle_active && self.settings.general.minimal,
                        playing: self.media.playing,
                        display: fx_display,
                        t: anim_secs,
                        art_accent: art_accent.or(Some(notch_theme.accent)),
                        pulse: pulse_on.then_some(pulse_lvl),
                    },
                );
                let idle_progress = if self.pages.focus.timer.running {
                    Some((
                        self.pages.focus.timer.progress(&self.settings.pomodoro),
                        crate::render::tokens::colors::PURPLE,
                    ))
                } else if self.media.has_session
                    && self.media.playing
                    && self.media.duration_ms > 0
                {
                    Some((
                        (self.live_position_ms() as f32 / self.media.duration_ms as f32).clamp(0.0, 1.0),
                        music_accent,
                    ))
                } else if self.pages.water.log.intake_ml > 0 {
                    Some((
                        self.pages.water.log.fraction(&self.settings.water),
                        crate::render::tokens::colors::CYAN,
                    ))
                } else {
                    None
                };
                let sys_pulse_owned = self.settings.general.compact_sys_pulse.then(|| {
                    format!(
                        "CPU {:.0}% \u{00B7} \u{2193}{}",
                        self.sys_pulse.cpu_pct.round(),
                        crate::services::sys_pulse::format_rate(self.sys_pulse.net_down_kbps),
                    )
                });
                // F8: crossfade weights per mood (one spring per mood key).
                let mood_w = self.current_mood().map(|m| {
                    let mut w = [0.0_f32; 6];
                    for (i, mm) in crate::services::mood::Mood::ALL.iter().enumerate() {
                        w[i] = self.motion.spring(
                            ["mood_idle", "mood_sleepy", "mood_focus", "mood_happy", "mood_thirsty", "mood_music"][i],
                            if *mm == m { 1.0 } else { 0.0 },
                            MotionPreset::Content,
                        );
                    }
                    w.map(|x| x.clamp(0.0, 1.0))
                });
                let mascot_gaze = if mascot_idle_active && !self.settings.appearance.reduced_motion {
                    let (tx, ty) = self.compute_mascot_gaze(&pill);
                    let gx = self.motion.spring("m.gx", tx, MotionPreset::Content);
                    let gy = self.motion.spring("m.gy", ty, MotionPreset::Content);
                    (gx, gy)
                } else {
                    (0.0, 0.0)
                };
                let mascot_reaction = self.active_mascot_reaction();
                let vm = CompactViewModel {
                    mood_w,
                    caffeine_active: self.caffeine.is_active(),
                    mascot_idle: mascot_idle_active,
                    pointer_inside: self.pointer_inside,
                    mascot_gaze,
                    mascot_reaction,
                    fx: &compact_fx,
                    ring_progress: self.pages.ring_progress(&self.settings),
                    focus_label: focus_label.as_deref(),
                    idle_progress,
                    sys_pulse_text: sys_pulse_owned.as_deref(),
                    settings: &self.settings,
                    media: &self.media,
                    battery: &self.battery,
                    active_hud: self.active_hud.as_ref(),
                    active_popup: self.active_popup.as_ref(),
                    hud_level_anim: self.springs.hud_level.value,
                    synced_lyric_line: Some(compact_line.as_str()),
                    clock_text: &self.clock_text,
                    date_text: &self.date_text,
                    anim_time_secs: anim_secs,
                    opacity: compact_opacity,
                };
                // Compact content exits first: scale -> 0.92, blur -> 6 px (opacity is in the vm).
                let e = 1.0 - compact_opacity;
                // F6: between compact layouts the same layer also carries the liquid dissolve
                // (blur 6 -> 0, fade in); one blur per frame, so it is a single layer for all layouts.
                let lq = 1.0 - liquid_p;
                let fx = LayerFx::new(
                    1.0 - 0.5 * lq,
                    1.0 - 0.08 * e,
                    (0.0, 0.0),
                    crate::render::motion::LIQUID_BLUR * e.max(lq),
                    pill_center(&pill),
                );
                self.compositor.with_layer(fx, |c| {
                    draw_compact_pill(c, &pill, &vm, album_bmp.as_ref())
                });
            }

            if expanded_opacity > 0.05 {
                let pages = self.visible_pages();
                if self.active_page_idx >= pages.len() {
                    self.active_page_idx = 0;
                }
                if self.on_shelf_page() {
                    for it in &self.shelf_items {
                        if let Some(h) = &it.icon_hash {
                            self.compositor.resolve_icon(h, &self.media_ctrl.art_cache);
                        }
                    }
                }
                if self.qr_share.as_ref().is_some_and(|s| s.is_expired()) {
                    self.stop_qr_share();
                }
                let mirror_status = self.webcam_mirror.as_ref().map(|m| m.status());
                if let Some(m) = self.webcam_mirror.as_ref() {
                    if let Some(frame) = m.latest_frame() {
                        if frame.seq != self.mirror_frame_seq {
                            self.mirror_bmp = self.compositor.bitmap_from_bgra(frame.w, frame.h, &frame.bgra);
                            self.mirror_frame_size = Some((frame.w, frame.h));
                            self.mirror_frame_seq = frame.seq;
                        }
                    }
                }
                let shelf_tab = self.effective_shelf_tab();
                let pages_vm = self.pages.view(self.overlay_state.is_input_focused());
                let (today_view, widgets_view, prayer_view) = self.c2_views(self.active_page_idx);
                // Page slide (design-spec §7): outgoing page + progress `t`.
                let page_t = self.motion.spring("page", 1.0, MotionPreset::Page);
                if page_t >= 0.999 || self.page_out.is_some_and(|(i, _)| i >= pages.len()) {
                    self.page_out = None;
                }
                let outgoing = self.page_out.map(|(idx, dir)| {
                    let (today_view, widgets_view, prayer_view) = self.c2_views(idx);
                    OutgoingPage { idx, dir, t: page_t, today_view, widgets_view, prayer_view }
                });
                let dot_stretch: Vec<f32> = (0..pages.len())
                    .map(|i| {
                        let on = (i == self.active_page_idx) as u8 as f32;
                        self.motion.spring(&format!("dot{i}"), on, MotionPreset::Content)
                    })
                    .collect();
                let ind_hot = self
                    .hover_logical
                    .is_some_and(|(x, y)| self.expanded_hits.indicator.contains(x, y));
                let indicator_hover =
                    self.motion.spring("ind_hover", ind_hot as u8 as f32, MotionPreset::Content);
                let dock_want =
                    self.dock_open && self.settings.appearance.page_icons && self.ask.is_none();
                let dock_t =
                    self.motion.spring("ind_dock", dock_want as u8 as f32, MotionPreset::Content);
                let dock_icons: Vec<f32> = (0..pages.len())
                    .map(|i| {
                        let delay = if dock_want && !reduced {
                            i as f32 * crate::render::tokens::indicator_layout::DOCK_STAGGER_SECS
                        } else {
                            0.0
                        };
                        self.motion.spring_delayed(
                            &format!("ind_ic{i}"),
                            dock_want as u8 as f32,
                            MotionPreset::Content,
                            delay,
                        )
                    })
                    .collect();
                let playing = self.media.has_session && self.media.playing;
                let play_morph =
                    self.motion.spring("play", playing as u8 as f32, MotionPreset::Press);
                // Title marquee restarts (pause at start) whenever the track changes.
                if self.media.title != self.marquee_key.0 {
                    self.marquee_key = (self.media.title.clone(), anim_secs);
                }
                let marquee_secs = anim_secs - self.marquee_key.1;
                // ---- D3 ---- lyric line change restarts the slide-up / crossfade.
                let lyric_now = self.current_lyric_line().unwrap_or("").to_string();
                let lyric_t = {
                    let mut ctl = self.ctl_motion.borrow_mut();
                    if lyric_now != self.lyric_key {
                        self.lyric_key = lyric_now;
                        ctl.snap("lyric", 0.0);
                    }
                    ctl.spring("lyric", 1.0, MotionPreset::Content)
                };
                let notes_view = self.on_page("notes").then(|| {
                    let len = self.notes_store.items().len();
                    crate::render::pages::notes::NotesView {
                        items: self.notes_store.items(),
                        selected_idx: self.notes_selected.min(len.saturating_sub(1)),
                        input: &self.notes_input,
                        input_focused: self.notes_focused && self.overlay_state.is_input_focused(),
                    }
                });
                let mirror_overlay = mirror_status.as_ref().map(|status| MirrorOverlayView {
                    status,
                    frame_bmp: self.mirror_bmp.as_ref(),
                    frame_size: self.mirror_frame_size,
                });
                let vm = ExpandedViewModel {
                    fx: &self.ctl_motion,
                    press: self.press_logical,
                    accent: music_accent,
                    lyric_t,
                    time_secs: anim_secs,
                    marquee_secs,
                    list_scroll: self.list_scroll,
                    outgoing,
                    dot_stretch: &dot_stretch,
                    indicator_hover,
                    dock_t,
                    dock_icons: &dock_icons,
                    play_morph,
                    pages: &pages_vm,
                    today_view,
                    widgets_view,
                    prayer_view,
                    shelf_items: &self.shelf_items,
                    clip_items: &self.clip_items,
                    shelf_tab,
                    clipboard_enabled: self.settings.shelf.clipboard_enabled,
                    drop_active: self.drop_active,
                    icons: &self.compositor.icon_bitmaps,
                    settings: &self.settings,
                    media: &self.media,
                    position_ms: self.live_position_ms(),
                    lyric_lines: self.lyric_window(),
                    visible_pages: &pages,
                    active_page_idx: self.active_page_idx,
                    hover_logical: self.hover_logical,
                    opacity: expanded_opacity,
                    battery: &self.battery,
                    clock_text: &self.clock_text,
                    header_date: &self.header_date,
                    music_lyrics_open: self.music_lyrics_active(),
                    music_muted: self.music_muted,
                    notes_view,
                    audio_picker_open: self.audio_picker_open,
                    audio_devices: &self.audio_devices,
                    mirror_overlay,
                    qr_overlay: self.qr_share.as_ref(),
                    shortcut_states: crate::render::pages::shortcuts::ShortcutStates {
                        caffeine_active: self.caffeine.is_active(),
                        muted: self.music_muted,
                        focus_running: self.pages.focus.timer.running,
                        mirror_active: self.webcam_mirror.is_some(),
                    },
                };
                // Expanded content enters after the shell: opacity 0->1, scale 0.94->1,
                // blur 8->0, y -6->0 (`expanded_opacity` already lags the shell spring).
                let e = expanded_opacity;
                let fx = LayerFx::new(e, 0.94 + 0.06 * e, (0.0, -6.0 * (1.0 - e)), 8.0 * (1.0 - e), pill_center(&pill));
                self.expanded_hits = self.compositor.with_layer(fx, |c| {
                    draw_expanded_notch(c, &pill, &vm, album_bmp.as_ref())
                });
                if let Some(a) = self.ask.as_mut() {
                    let focused = self.overlay_state.is_input_focused();
                    let ui = crate::render::pages::common::Ui {
                        fx: &self.ctl_motion,
                        hover: self.hover_logical,
                        press: self.press_logical,
                    };
                    let ask_accent = if notch_theme.id == crate::render::tokens::NotchThemeId::Custom {
                        notch_theme.accent
                    } else {
                        crate::render::tokens::Rgba::hex(0x38BDF8, 1.0)
                    };
                    let hits = self.compositor.with_light_ink_remap(notch_theme.is_light, || unsafe {
                        askui::draw(
                            &self.compositor,
                            &pill,
                            a,
                            focused,
                            &ui,
                            expanded_opacity,
                            anim_secs,
                            ask_accent,
                        )
                    });
                    a.hits = hits;
                }
            } else {
                self.expanded_hits = ExpandedHitTargets::default();
            }

            let _ = self.compositor.end_frame();
            if self.motion.is_animating() {
                self.ensure_anim_timer();
            }
            self.stop_anim_timer_if_idle();
        }

        fn maybe_fetch_lyrics(&mut self) {
            if !self.settings.music.show_lyrics
                || !self.media.has_session
                || self.media.title.is_empty()
            {
                return;
            }
            let key = format!("{}::{}", self.media.title, self.media.artist);
            if key == self.lyrics_track_key {
                return;
            }
            self.lyrics_track_key = key.clone();
            self.lyrics = None;

            let title = self.media.title.clone();
            let artist = self.media.artist.clone();
            let album = if self.media.album.is_empty() {
                None
            } else {
                Some(self.media.album.clone())
            };
            let dur = if self.media.duration_ms > 0 {
                Some(self.media.duration_ms as f64 / 1000.0)
            } else {
                None
            };
            let bus = self.bus.clone();
            self.tokio_rt.spawn(async move {
                for attempt in 0..2 {
                    match search_lyrics(&title, &artist, album.as_deref(), dur).await {
                        Ok(Some(res)) => {
                            bus.emit(AppEvent::LyricsUpdated {
                                track_key: key,
                                lyrics: res,
                            });
                            break;
                        }
                        Ok(None) => break,
                        Err(_) if attempt == 0 => {
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        }
                        Err(_) => break,
                    }
                }
            });
        }

        fn process_events(&mut self) {
            let events = self.bus.drain();
            let mut need_render = false;

            for ev in events {
                match ev {
                    AppEvent::MediaChanged(state) => {
                        self.media = state;
                        self.media_snapshot_at = Instant::now();
                        self.maybe_fetch_lyrics();
                        self.sync_target_springs();
                        self.push_dock_media();
                        need_render = true;
                    }
                    AppEvent::BatteryChanged(bat) => {
                        self.battery = bat;
                        self.push_dock_sys_stats();
                        need_render = true;
                    }
                    AppEvent::Hud(hud) => {
                        if hud.kind == "volume" {
                            if let Some(dock) = &self.dock {
                                dock.update_live_data(neux_dock::DockLiveData {
                                    master_volume: Some(hud.value.clamp(0.0, 1.0)),
                                    master_muted: hud.muted,
                                    ..Default::default()
                                });
                            }
                        }
                        // Transient indicators never show over the expanded island.
                        if self.overlay_state.is_expanded() {
                            continue;
                        }
                        let target_pct = (hud.value * 100.0).clamp(0.0, 100.0);
                        self.springs.hud_level.set_target(target_pct, SpringPreset::Hud);
                        // Rubber-band: level key at 0%/100% kicks the pill width, spring settles it.
                        if let Some(v) = rubber_band_kick(hud.at_bound.as_deref()) {
                            self.springs.hud_bounce.velocity = v;
                            self.springs.hud_bounce.set_target(0.0, SpringPreset::Hud);
                            self.trigger_mascot_reaction(
                                crate::render::ui_compact::MascotReaction::Surprised,
                                2.0,
                            );
                        }
                        self.active_hud = Some(hud);
                        // Newest wins: a HUD replaces any popup.
                        self.active_popup = None;
                        self.sync_island_visibility();
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_POPUP_DISMISS);
                            // SetTimer on an existing id restarts the 1400ms countdown.
                            let _ = SetTimer(self.hwnd, TIMER_HUD_DISMISS, HUD_DISMISS_MS, None);
                        }
                        self.sync_target_springs();
                        self.ensure_anim_timer();
                        need_render = true;
                    }
                    AppEvent::Popup(p) => {
                        if self.overlay_state.is_expanded() {
                            continue;
                        }
                        // Smart Flow Mode: suppress non-critical popups while focusing.
                        let critical = p.kind == "battery"
                            && (p.state == "critical" || p.state == "low");
                        if self.in_flow_mute() && !critical {
                            self.focus_summary.record_popup();
                            continue;
                        }
                        let p_is_privacy = p.kind == "privacy";
                        let p_is_update = p.kind == "update";
                        let p_is_prayer = crate::platform::system_hud::is_prayer_card(&p);
                        let p_is_notif = p.kind == "notification";
                        let p_is_bt_low = p.kind == "bluetooth" && p.state == "low_battery";
                        if !self.effective_notch_alerts() && (p_is_prayer || p_is_notif || p_is_bt_low) {
                            continue;
                        }
                        if p_is_bt_low && !self.settings.hud.popup_bluetooth {
                            continue;
                        }
                        let p_is_card = crate::platform::system_hud::is_bluetooth_card(&p)
                            || crate::platform::system_hud::is_charging_card(&p);
                        if p_is_card || p_is_notif {
                            self.trigger_mascot_reaction(
                                crate::render::ui_compact::MascotReaction::Sparkle,
                                3.0,
                            );
                        }
                        self.active_popup = Some(p);
                        self.active_hud = None;
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_HUD_DISMISS);
                            let ms = if p_is_prayer {
                                6000
                            } else if p_is_update {
                                5000
                            } else if p_is_privacy {
                                2500
                            } else if p_is_card {
                                3000
                            } else {
                                POPUP_DISMISS_MS
                            };
                            let _ = SetTimer(self.hwnd, TIMER_POPUP_DISMISS, ms, None);
                        }
                        self.sync_target_springs();
                        need_render = true;
                    }
                    AppEvent::PageNav { direction } => {
                        self.end_input(true);
                        self.step_page(if direction == "prev" { -1 } else { 1 });
                        need_render = true;
                    }
                    AppEvent::PageNavTo { name } => {
                        let pages = self.visible_pages();
                        if let Some(idx) = pages.iter().position(|p| p.eq_ignore_ascii_case(&name)) {
                            self.end_input(true);
                            let dir = page_dir(self.active_page_idx, idx);
                            self.go_to_page(idx, dir);
                            need_render = true;
                        }
                    }
                    AppEvent::StartTimer { label, seconds } => {
                        self.activities.start_timer(
                            label,
                            std::time::Duration::from_secs(seconds),
                            Instant::now(),
                        );
                        need_render = true;
                    }
                    AppEvent::OpenSettingsAtSection(section) => {
                        crate::settings_window::set_pending_section(&section);
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                self.hwnd,
                                crate::settings_window::WM_APP_OPEN_SETTINGS,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    AppEvent::TrayAction(cmd) => {
                        self.handle_tray_command(cmd);
                        need_render = true;
                    }
                    AppEvent::CalendarUpdated(events) => {
                        self.pages.ical = events;
                        self.push_dock_calendar();
                        need_render = true;
                    }
                    AppEvent::SettingsChanged => {
                        let prev_follow = self.settings.general.follow_windows_theme;
                        self.settings = self.settings_store.get();
                        self.dock_dnd_active = !self.settings.general.notch_alerts;
                        if self.settings.general.follow_windows_theme && !prev_follow {
                            self.last_win_light_theme = None;
                        }
                        self.sync_windows_theme();
                        if self.settings.general.scenario_profile != self.applied_scenario {
                            let target = self.settings.general.scenario_profile.clone();
                            self.apply_scenario_profile(&target, false);
                        }
                        self.sync_spotlight_hotkey();
                        self.context_gate.set_enabled(self.settings.general.context_aware);
                        self.pages.focus.timer.apply_settings(&self.settings.pomodoro);
                        self.agenda.refresh_if_due(
                            &self.tokio_rt,
                            &self.bus,
                            &self.settings.todo.calendar_ics_url,
                        );
                        self.prayer_rt
                            .recompute(&self.settings.prayer, Local::now().naive_local());
                        self.service_registry
                            .sync_with_settings(&self.bus, &self.settings);
                        let _ = neux_dock::set_window_exclude_from_capture(
                            self.hwnd.0 as isize,
                            self.settings.general.hide_from_capture,
                        );
                        self.compositor.set_font_preference(
                            crate::render::fonts::FontPreference::from_setting(
                                &self.settings.appearance.font_family,
                            ),
                        );
                        self.sync_dock_runtime();
                        self.push_dock_prayer();
                        self.sync_island_visibility();
                        self.reposition_and_resize();
                        self.sync_target_springs();
                        need_render = true;
                    }
                    AppEvent::FullscreenChanged { fullscreen, reason } => {
                        self.sync_island_visibility();
                        if self.settings.general.auto_gaming_mode {
                            if fullscreen
                                && (reason == "d3d_fullscreen" || reason == "borderless_fullscreen")
                            {
                                if self.auto_gaming_prev_profile.is_none()
                                    && self.applied_scenario != "gaming"
                                {
                                    self.auto_gaming_prev_profile =
                                        Some(self.applied_scenario.clone());
                                    self.apply_scenario_profile("gaming", true);
                                    need_render = true;
                                }
                            } else if !fullscreen {
                                if let Some(prev) = self.auto_gaming_prev_profile.take() {
                                    self.apply_scenario_profile(&prev, true);
                                    need_render = true;
                                }
                            }
                        }
                    }
                    AppEvent::MonitorsChanged => {
                        self.reposition_and_resize();
                        need_render = true;
                    }
                    AppEvent::LyricsUpdated { track_key, lyrics } => {
                        if track_key == self.lyrics_track_key {
                            self.lyrics = Some(lyrics);
                            self.sync_target_springs();
                            self.push_dock_media();
                            need_render = true;
                        }
                    }
                    AppEvent::ShelfUpdated(items) => {
                        self.shelf_items = items;
                        self.push_dock_shelf();
                        need_render = true;
                    }
                    AppEvent::ClipboardUpdated(items) => {
                        self.on_clipboard_items(items);
                        self.push_dock_clipboard();
                        need_render = true;
                    }
                    AppEvent::ClipboardImage => {
                        self.on_clipboard_image();
                        need_render = true;
                    }
                    AppEvent::ClipConverted { id, result } => {
                        if self.clip_pill.as_ref().is_some_and(|p| p.id == id) {
                            match result {
                                Ok(text) => {
                                    if let Some(p) = self.clip_pill.as_mut() {
                                        p.answer = Some(text);
                                        p.since = Instant::now();
                                    }
                                }
                                Err(_) => {
                                    self.clip_pill = None;
                                    self.sync_target_springs();
                                }
                            }
                            need_render = true;
                        }
                    }
                    AppEvent::NotificationsUpdated(items) => {
                        let new_items: Vec<&NotificationItem> = items
                            .iter()
                            .filter(|i| !self.notifications.iter().any(|o| o.id == i.id))
                            .collect();
                        if self.in_flow_mute() {
                            self.focus_summary.record_notifications(new_items.len() as u32);
                        } else if self.notifs_initialized
                            && self.effective_notch_alerts()
                            && self.settings.today.notifications
                            && !self.overlay_state.is_expanded()
                        {
                            if let Some(latest) = new_items.first() {
                                let redacted = crate::platform::notifications::redact(
                                    latest,
                                    self.settings.today.notification_preview,
                                );
                                let subtitle = if redacted.body.is_empty() {
                                    if redacted.title == redacted.app_name {
                                        "New notification".to_string()
                                    } else {
                                        redacted.title
                                    }
                                } else {
                                    redacted.body
                                };
                                self.active_popup = Some(PopupEventPayload {
                                    kind: "notification".to_string(),
                                    title: redacted.app_name,
                                    subtitle,
                                    level: None,
                                    state: latest.app_name.clone(),
                                });
                                self.active_hud = None;
                                unsafe {
                                    let _ = SetTimer(self.hwnd, TIMER_POPUP_DISMISS, 3200, None);
                                }
                                self.sync_target_springs();
                            }
                        }
                        self.notifs_initialized = true;
                        self.notifications = items;
                        self.push_dock_notifications();
                        need_render = true;
                    }
                    AppEvent::DataRefreshed => {
                        self.push_dock_weather();
                        self.push_dock_calendar();
                        need_render = true;
                    }
                    AppEvent::HotkeyAskXarr => self.open_ask(None),
                    AppEvent::HotkeySmartOcr => self.start_ocr(),
                    AppEvent::OcrResult(r) => {
                        self.on_ocr_result(r);
                        need_render = true;
                    }
                    AppEvent::AskReply { id, result } => {
                        if self.ask.as_mut().is_some_and(|a| a.apply_reply(id, result)) {
                            need_render = true;
                        }
                    }
                    AppEvent::AskChunk { id, delta } => {
                        if self.ask.as_mut().is_some_and(|a| a.apply_chunk(id, &delta)) {
                            need_render = true;
                        }
                    }
                    AppEvent::AudioLevel { level, onset } => {
                        self.audio_level = level;
                        if onset {
                            self.motion.snap("pulse_kick", 1.0);
                        }
                        if self.dock.is_some() {
                            self.push_dock_media();
                        }
                        need_render |= self.audio_pulse_gate.is_active();
                    }
                    AppEvent::Activity(m) => {
                        self.activities.apply(m, Instant::now());
                        need_render = true;
                    }
                    AppEvent::SysPulseUpdated(p) => {
                        self.sys_pulse = p;
                        self.push_dock_sys_stats();
                        need_render = true;
                    }
                    AppEvent::PrivacyChanged { mic, cam } => {
                        // First activation of each pops a 2.5 s popup (through the normal Popup path).
                        if self.settings.general.context_aware {
                            for (now, before, title, state) in [
                                (&mic, &self.privacy_mic, "Microphone in use", "mic"),
                                (&cam, &self.privacy_cam, "Camera in use", "cam"),
                            ] {
                                if let (Some(app), None) = (now, before) {
                                    self.bus.emit(AppEvent::Popup(PopupEventPayload {
                                        kind: "privacy".to_string(),
                                        title: title.to_string(),
                                        subtitle: app.clone(),
                                        level: None,
                                        state: state.to_string(),
                                    }));
                                }
                            }
                        }
                        self.privacy_mic = mic;
                        self.privacy_cam = cam;
                        self.ensure_anim_timer();
                        need_render = true;
                    }
                    AppEvent::ForegroundChanged(cat) => {
                        use crate::platform::foreground::AppCategory;
                        self.fg_category = cat;
                        self.code_since = (cat == AppCategory::Code).then(Instant::now);
                    }
                    AppEvent::Preview(kind) => {
                        self.handle_preview_event(kind);
                        need_render = true;
                    }
                    AppEvent::DockEmergencyRestore => {
                        self.shutdown_dock_and_restore_shell();
                        if self.settings.dock.enabled {
                            if let Err(e) = self.settings_store.update_patch(serde_json::json!({
                                "dock": { "enabled": false }
                            })) {
                                crate::services::log::error(
                                    "store",
                                    format!("Failed to disable dock after emergency restore: {e}"),
                                );
                            }
                            self.settings = self.settings_store.get();
                            self.reposition_and_resize();
                        }
                    }
                    AppEvent::ToggleDockSpotlight => {
                        if self.settings.general.spotlight_hotkey == "ctrl_space" {
                            if let Some(dock) = &self.dock {
                                dock.toggle_spotlight();
                            }
                        }
                    }
                    AppEvent::UpdateAvailable(info) => {
                        crate::update_popup::open_or_focus(
                            info,
                            Arc::clone(&self.settings_store),
                            self.bus.clone(),
                        );
                    }
                    AppEvent::RequestExit => unsafe {
                        self.shutdown_dock_and_restore_shell();
                        let _ = KillTimer(self.hwnd, TIMER_ANIM);
                        let _ = KillTimer(self.hwnd, TIMER_CLOCK);
                        remove_tray_icon(self.hwnd);
                        let _ = DestroyWindow(self.hwnd);
                        PostQuitMessage(0);
                        return;
                    },
                }
            }

            if need_render {
                self.render_frame();
            }
        }

        fn handle_tray_command(&mut self, cmd: TrayCommand) {
            match cmd {
                TrayCommand::ToggleMinimal => {
                    let next = !self.settings.general.minimal;
                    let _ = self
                        .settings_store
                        .update_patch(serde_json::json!({ "general": { "minimal": next } }));
                    self.settings = self.settings_store.get();
                    self.sync_target_springs();
                }
                TrayCommand::SetNotchStyle(style) => {
                    let _ = self
                        .settings_store
                        .update_patch(serde_json::json!({ "appearance": { "notchStyle": style } }));
                    self.settings = self.settings_store.get();
                    self.reposition_and_resize();
                    self.sync_target_springs();
                }
                TrayCommand::ToggleGlass => {
                    let next = !self.settings.appearance.glass;
                    let _ = self
                        .settings_store
                        .update_patch(serde_json::json!({ "appearance": { "glass": next } }));
                    self.settings = self.settings_store.get();
                }
                TrayCommand::ToggleMascot => {
                    let next = !self.settings.general.mascot;
                    let _ = self
                        .settings_store
                        .update_patch(serde_json::json!({ "general": { "mascot": next } }));
                    self.settings = self.settings_store.get();
                }
                TrayCommand::SetNotchSize(size) => {
                    let _ = self
                        .settings_store
                        .update_patch(serde_json::json!({ "general": { "size": size } }));
                    self.settings = self.settings_store.get();
                    self.reposition_and_resize();
                }
                TrayCommand::SetMonitorPrimary => {
                    let _ = self.settings_store.update_patch(
                        serde_json::json!({ "display": { "monitorMode": "primary", "specificMonitorId": null } }),
                    );
                    self.settings = self.settings_store.get();
                    self.reposition_and_resize();
                }
                TrayCommand::SetMonitorFollowCursor => {
                    let _ = self.settings_store.update_patch(
                        serde_json::json!({ "display": { "monitorMode": "follow_cursor" } }),
                    );
                    self.settings = self.settings_store.get();
                    self.reposition_and_resize();
                }
                TrayCommand::SetMonitorSpecific(id) => {
                    let _ = self.settings_store.update_patch(
                        serde_json::json!({ "display": { "monitorMode": "specific", "specificMonitorId": id } }),
                    );
                    self.settings = self.settings_store.get();
                    self.reposition_and_resize();
                }
                TrayCommand::ToggleAutostart => {
                    let next = !autostart::is_enabled();
                    let _ = autostart::set_enabled(next);
                    let _ = self
                        .settings_store
                        .update_patch(serde_json::json!({ "general": { "launchAtStartup": next } }));
                    self.settings = self.settings_store.get();
                }
                TrayCommand::ToggleExpand => {
                    let next = !self.overlay_state.is_expanded();
                    self.set_expanded(next);
                }
                TrayCommand::OpenSettings => unsafe {
                    // Deferred: the Settings window must not be created while APP is borrowed.
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        self.hwnd,
                        crate::settings_window::WM_APP_OPEN_SETTINGS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                },
                TrayCommand::RestoreWindowsTaskbar => {
                    self.bus.emit(AppEvent::DockEmergencyRestore);
                }
                TrayCommand::Exit => unsafe {
                    self.shutdown_dock_and_restore_shell();
                    let _ = KillTimer(self.hwnd, TIMER_ANIM);
                    let _ = KillTimer(self.hwnd, TIMER_CLOCK);
                    remove_tray_icon(self.hwnd);
                    let _ = DestroyWindow(self.hwnd);
                    PostQuitMessage(0);
                },
            }
        }

        fn effective_notch_alerts(&self) -> bool {
            self.settings.general.notch_alerts && !self.dock_dnd_active
        }

        /// Poll Windows `AppsUseLightTheme` and sync Notch + Dock themes when `follow_windows_theme` is on.
        fn sync_windows_theme(&mut self) -> bool {
            if !self.settings.general.follow_windows_theme {
                return false;
            }
            let Some(is_light) = windows_apps_use_light_theme() else {
                return false;
            };
            if self.last_win_light_theme == Some(is_light) {
                return false;
            }
            self.last_win_light_theme = Some(is_light);
            let target_notch = if is_light { "frost" } else { "obsidian" };
            let target_dock = if is_light {
                neux_dock::DockThemePreset::SnowSolid
            } else {
                neux_dock::DockThemePreset::TahoeClear
            };
            let target_dock_str = if is_light { "snow_solid" } else { "tahoe_clear" };
            if self.settings.appearance.theme_id == target_notch
                && self.settings.dock.glass.theme == target_dock
            {
                return false;
            }
            if let Err(e) = self.settings_store.update_patch(serde_json::json!({
                "appearance": { "themeId": target_notch },
                "dock": { "glass": { "theme": target_dock_str } }
            })) {
                crate::services::log::error(
                    "store",
                    format!("Failed to persist Windows theme sync: {e}"),
                );
            }
            self.settings = self.settings_store.get();
            self.sync_dock_runtime();
            true
        }

        /// Apply Smart Scenario Profile (`"normal" | "work" | "gaming"`), optionally persisting it.
        fn apply_scenario_profile(&mut self, profile: &str, persist: bool) {
            let norm = match profile {
                "work" => "work",
                "gaming" => "gaming",
                _ => "normal",
            };
            self.applied_scenario = norm.to_string();
            let mut dock_auto_hide_patch: Option<bool> = None;
            let mut notch_alerts_patch: Option<bool> = None;

            match norm {
                "gaming" => {
                    if self.pre_gaming_notch_alerts.is_none() {
                        self.pre_gaming_notch_alerts = Some(self.settings.general.notch_alerts);
                    }
                    if self.pre_gaming_dock_auto_hide.is_none() {
                        self.pre_gaming_dock_auto_hide = Some(self.settings.dock.auto_hide);
                    }
                    self.dock_dnd_active = true;
                    self.caffeine.set_active(false);
                    if self.settings.general.notch_alerts {
                        notch_alerts_patch = Some(false);
                    }
                    if !self.settings.dock.auto_hide {
                        dock_auto_hide_patch = Some(true);
                    }
                }
                "work" => {
                    self.caffeine.set_active(true);
                    self.dock_dnd_active = false;
                    if !self.settings.general.notch_alerts {
                        notch_alerts_patch = Some(true);
                    }
                    if let Some(prev_ah) = self.pre_gaming_dock_auto_hide.take() {
                        if self.settings.dock.auto_hide != prev_ah {
                            dock_auto_hide_patch = Some(prev_ah);
                        }
                    }
                    self.pre_gaming_notch_alerts = None;
                }
                _ => {
                    self.caffeine.set_active(false);
                    let restore_alerts = self.pre_gaming_notch_alerts.take().unwrap_or(true);
                    self.dock_dnd_active = !restore_alerts;
                    if self.settings.general.notch_alerts != restore_alerts {
                        notch_alerts_patch = Some(restore_alerts);
                    }
                    if let Some(prev_ah) = self.pre_gaming_dock_auto_hide.take() {
                        if self.settings.dock.auto_hide != prev_ah {
                            dock_auto_hide_patch = Some(prev_ah);
                        }
                    }
                }
            }

            let mut general_obj = serde_json::Map::new();
            if persist && self.settings.general.scenario_profile != norm {
                general_obj.insert("scenarioProfile".to_string(), serde_json::json!(norm));
            }
            if let Some(alerts) = notch_alerts_patch {
                general_obj.insert("notchAlerts".to_string(), serde_json::json!(alerts));
            }
            let mut root = serde_json::Map::new();
            if !general_obj.is_empty() {
                root.insert("general".to_string(), serde_json::Value::Object(general_obj));
            }
            if let Some(ah) = dock_auto_hide_patch {
                root.insert("dock".to_string(), serde_json::json!({ "auto_hide": ah }));
            }
            if !root.is_empty() {
                if let Err(e) = self
                    .settings_store
                    .update_patch(serde_json::Value::Object(root))
                {
                    crate::services::log::error(
                        "store",
                        format!("Failed to persist scenario profile: {e}"),
                    );
                }
                self.settings = self.settings_store.get();
            }
            self.sync_dock_runtime();
            if let Some(dock) = &self.dock {
                dock.update_live_data(neux_dock::DockLiveData {
                    dnd_enabled: Some(self.dock_dnd_active),
                    scenario_profile: Some(self.applied_scenario.clone()),
                    ..Default::default()
                });
            }
        }

        /// Register or update the custom global Spotlight hotkey on the overlay HWND.
        fn sync_spotlight_hotkey(&mut self) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_SPACE,
            };
            let desired = self.settings.general.spotlight_hotkey.as_str();
            if self.registered_spotlight_hotkey == desired {
                return;
            }
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_CUSTOM_SPOTLIGHT);
                match desired {
                    "alt_space" => {
                        let _ = RegisterHotKey(
                            self.hwnd,
                            HOTKEY_CUSTOM_SPOTLIGHT,
                            MOD_NOREPEAT | MOD_ALT,
                            VK_SPACE.0 as u32,
                        );
                    }
                    "ctrl_alt_l" => {
                        let _ = RegisterHotKey(
                            self.hwnd,
                            HOTKEY_CUSTOM_SPOTLIGHT,
                            MOD_NOREPEAT | MOD_CONTROL | MOD_ALT,
                            b'L' as u32,
                        );
                    }
                    _ => {
                        // "ctrl_space" is already registered by input_hook.rs.
                    }
                }
            }
            self.registered_spotlight_hotkey = desired.to_string();
        }

        fn build_dock_callbacks(&self) -> neux_dock::DockCallbacks {
            let bus_settings = self.bus.clone();
            let bus_settings_at = self.bus.clone();
            let bus_ask = self.bus.clone();
            let bus_toggle = self.bus.clone();
            let bus_cfg = self.bus.clone();
            let store_cfg = Arc::clone(&self.settings_store);
            let bus_restore = self.bus.clone();
            let bus_vol = self.bus.clone();
            let bus_quit = self.bus.clone();
            let raw_hwnd = self.hwnd.0 as isize;
            neux_dock::DockCallbacks {
                on_open_settings: Some(Arc::new(move || {
                    bus_settings.emit(AppEvent::TrayAction(TrayCommand::OpenSettings));
                })),
                on_open_settings_at: Some(Arc::new(move |section| {
                    crate::settings_window::set_pending_section(&section);
                    bus_settings_at.emit(AppEvent::TrayAction(TrayCommand::OpenSettings));
                })),
                on_open_ask_neux: Some(Arc::new(move || {
                    bus_ask.emit(AppEvent::HotkeyAskXarr);
                })),
                on_toggle_notch: Some(Arc::new(move || {
                    bus_toggle.emit(AppEvent::TrayAction(TrayCommand::ToggleExpand));
                })),
                on_config_changed: Some(Arc::new(move |cfg| {
                    if let Ok(val) = serde_json::to_value(&cfg) {
                        if let Err(e) =
                            store_cfg.update_patch(serde_json::json!({ "dock": val }))
                        {
                            crate::services::log::error(
                                "store",
                                format!("Failed to persist dock config: {e}"),
                            );
                        }
                        bus_cfg.emit(AppEvent::SettingsChanged);
                    }
                })),
                on_emergency_restore: Some(Arc::new(move || {
                    bus_restore.emit(AppEvent::DockEmergencyRestore);
                })),
                on_volume_changed: Some(Arc::new(move |vol, muted| {
                    let v = vol.clamp(0.0, 1.0);
                    let at_bound = if v <= 0.001 {
                        Some("min".to_string())
                    } else if v >= 0.999 {
                        Some("max".to_string())
                    } else {
                        None
                    };
                    bus_vol.emit(AppEvent::Hud(HudEventPayload {
                        kind: "volume".to_string(),
                        value: v,
                        muted: Some(muted),
                        active: None,
                        label: None,
                        at_bound,
                    }));
                })),
                on_quit_app: Some(Arc::new(move || {
                    bus_quit.emit(AppEvent::TrayAction(TrayCommand::Exit));
                })),
                on_dnd_changed: Some(Arc::new(move |dnd| {
                    if raw_hwnd != 0 {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                HWND(raw_hwnd as *mut core::ffi::c_void),
                                WM_APP_DOCK_DND,
                                WPARAM(dnd as usize),
                                LPARAM(0),
                            );
                        }
                    }
                })),
                on_scenario_profile_changed: Some(Arc::new(move |profile| {
                    if raw_hwnd != 0 {
                        let code: usize = match profile.as_str() {
                            "work" => 1,
                            "gaming" => 2,
                            _ => 0,
                        };
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                HWND(raw_hwnd as *mut core::ffi::c_void),
                                WM_APP_DOCK_SCENARIO,
                                WPARAM(code),
                                LPARAM(0),
                            );
                        }
                    }
                })),
            }
        }

        fn sync_dock_runtime(&mut self) {
            if self.settings.dock.enabled {
                let mut cfg = self.settings.dock.clone();
                cfg.hide_from_capture = self.settings.general.hide_from_capture;
                cfg.widgets.photo_gif = self.settings.general.photo_gif_enabled;
                cfg.font_family = self.settings.appearance.font_family.clone();
                if let Some(dock) = &self.dock {
                    dock.update_config(cfg);
                    dock.update_live_data(neux_dock::DockLiveData {
                        user_profile_name: Some(self.settings.general.profile_name.clone()),
                        user_profile_avatar: Some(self.settings.general.profile_avatar_path.clone()),
                        photo_gif_path: Some(self.settings.general.photo_gif_path.clone()),
                        dnd_enabled: Some(self.dock_dnd_active),
                        scenario_profile: Some(self.applied_scenario.clone()),
                        settings_entries: Some(Self::build_dock_settings_entries()),
                        ..Default::default()
                    });
                } else {
                    let cb = self.build_dock_callbacks();
                    match neux_dock::DockRuntime::start(cfg, cb) {
                        Ok(rt) => {
                            crate::services::log::info("dock", "Neux Dock runtime started");
                            self.dock = Some(rt);
                            self.push_dock_live_data_full();
                        }
                        Err(e) => {
                            crate::services::log::error(
                                "dock",
                                format!("Neux Dock start failed: {e}"),
                            );
                        }
                    }
                }
            } else if let Some(mut dock) = self.dock.take() {
                dock.shutdown();
                crate::services::log::info("dock", "Neux Dock runtime stopped");
            }
        }

        fn build_dock_media(&mut self) -> neux_dock::DockLiveMedia {
            let elapsed_ms = self.media_snapshot_at.elapsed().as_millis() as u64;
            let pos_ms = extrapolate_position(
                self.media.position_ms,
                self.media.duration_ms,
                self.media.playing,
                elapsed_ms,
            );
            let album_art_rgba = match self.media.art_hash.as_deref() {
                Some(hash) => {
                    let cached_hit = self
                        .dock_art_cache
                        .as_ref()
                        .is_some_and(|(h, _)| h == hash);
                    if !cached_hit {
                        let decoded = self
                            .media_ctrl
                            .art_cache
                            .get(hash)
                            .and_then(|a| decode_album_art_rgba(&a.bytes));
                        self.dock_art_cache = decoded.map(|px| (hash.to_string(), px));
                    }
                    self.dock_art_cache.as_ref().map(|(_, px)| px.clone())
                }
                None => {
                    self.dock_art_cache = None;
                    None
                }
            };
            let lrc_lyrics = self.lyrics.as_ref().and_then(|l| {
                if !l.synced.is_empty() {
                    let mut out = String::new();
                    for line in &l.synced {
                        let mins = line.time_ms / 60_000;
                        let secs = (line.time_ms % 60_000) / 1_000;
                        let centis = (line.time_ms % 1_000) / 10;
                        out.push_str(&format!("[{:02}:{:02}.{:02}]{}\n", mins, secs, centis, line.text));
                    }
                    Some(out)
                } else {
                    l.plain.clone()
                }
            });
            neux_dock::DockLiveMedia {
                title: self.media.title.clone(),
                artist: self.media.artist.clone(),
                album: self.media.album.clone(),
                playing: self.media.has_session && self.media.playing,
                position_ms: pos_ms,
                duration_ms: self.media.duration_ms,
                audio_level: self.audio_level,
                album_art_rgba,
                lrc_lyrics,
            }
        }

        fn build_dock_weather(&self) -> Option<neux_dock::DockLiveWeather> {
            let w = self.weather.get()?;
            let location = if self.settings.prayer.city.trim().is_empty() {
                "Local Weather".to_string()
            } else {
                self.settings.prayer.city.clone()
            };
            let hourly = w
                .hourly
                .iter()
                .take(6)
                .map(|h| neux_dock::HourlyForecastSlot {
                    hour_label: h.hour_label.clone(),
                    temp_c: h.temp_c as f32,
                    condition: map_weather_condition(&h.symbol_code, &h.condition),
                })
                .collect();
            let daily = w
                .daily
                .iter()
                .take(7)
                .map(|d| neux_dock::DailyForecastSlot {
                    day_label: d.day_label.clone(),
                    condition: map_weather_condition(&d.symbol_code, &d.condition),
                    high_c: d.high_c as f32,
                    low_c: d.low_c as f32,
                    precip_pct: d.precip_pct,
                })
                .collect();
            Some(neux_dock::DockLiveWeather {
                location,
                temp_c: w.temp_c as f32,
                feels_like_c: w.feels_like_c.unwrap_or(w.temp_c) as f32,
                humidity_pct: w.humidity.unwrap_or(50.0).clamp(0.0, 100.0).round() as u8,
                wind_kph: w.wind_kmh.unwrap_or(0.0) as f32,
                condition: map_weather_condition(&w.symbol_code, &w.condition),
                use_fahrenheit: false,
                hourly,
                daily,
            })
        }

        fn build_dock_shelf(&self) -> Vec<std::path::PathBuf> {
            self.shelf_items
                .iter()
                .map(|it| std::path::PathBuf::from(&it.path))
                .collect()
        }

        fn build_dock_calendar(&self) -> Vec<neux_dock::DockLiveCalendarEvent> {
            use chrono::Datelike;
            let items = self.agenda.items(&self.pages.todo);
            items
                .into_iter()
                .enumerate()
                .map(|(idx, it)| {
                    let d = it.when.date();
                    let start_time = if it.all_day {
                        "All day".to_string()
                    } else {
                        it.when.format("%H:%M").to_string()
                    };
                    neux_dock::DockLiveCalendarEvent {
                        id: format!("agenda-{idx}-{}", d.format("%Y%m%d")),
                        title: it.title,
                        date_ymd: (d.year(), d.month(), d.day()),
                        start_time,
                        end_time: String::new(),
                        location: None,
                    }
                })
                .collect()
        }

        fn build_dock_audio_devices(&self) -> Vec<neux_dock::DockLiveAudioDevice> {
            self.audio_devices
                .iter()
                .map(|d| neux_dock::DockLiveAudioDevice {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    is_default: d.is_default,
                })
                .collect()
        }

        fn build_dock_notifications(&self) -> Vec<neux_dock::DockLiveNotification> {
            let show_preview = self.settings.today.notification_preview;
            self.notifications
                .iter()
                .map(|raw| {
                    let item = crate::platform::notifications::redact(raw, show_preview);
                    let ts_label = chrono::DateTime::from_timestamp(item.timestamp, 0)
                        .map(|dt| dt.with_timezone(&Local).format("%H:%M").to_string())
                        .unwrap_or_default();
                    neux_dock::DockLiveNotification {
                        id: item.id,
                        app_name: item.app_name,
                        title: item.title,
                        body: item.body,
                        timestamp_label: ts_label,
                    }
                })
                .collect()
        }

        fn build_dock_sys_stats(&self) -> neux_dock::DockLiveSysStats {
            neux_dock::DockLiveSysStats {
                cpu_pct: self.sys_pulse.cpu_pct,
                ram_pct: self.sys_pulse.ram_pct,
                ram_used_gb: self.sys_pulse.ram_used_gb,
                ram_total_gb: self.sys_pulse.ram_total_gb,
                net_down_mbps: self.sys_pulse.net_down_kbps / 1000.0,
                net_up_mbps: self.sys_pulse.net_up_kbps / 1000.0,
                battery_percent: self.battery.has_battery.then_some(self.battery.percent),
                on_ac_power: self.battery.plugged_in || self.battery.charging,
            }
        }

        fn build_dock_clipboard(&self) -> Vec<String> {
            self.clip_items.iter().map(|it| it.text.clone()).collect()
        }

        fn build_dock_settings_entries() -> Vec<neux_dock::DockLiveSettingsEntry> {
            crate::settings_window::sections::search_entries()
                .into_iter()
                .map(|(title, section, keywords)| neux_dock::DockLiveSettingsEntry {
                    title: title.to_string(),
                    section: section.to_string(),
                    keywords: keywords.into_iter().map(|k| k.to_string()).collect(),
                })
                .collect()
        }

        fn build_dock_prayer_schedule(&self) -> Vec<(String, String, bool)> {
            let now = Local::now().naive_local();
            let next = self.prayer_rt.next(now);
            self.prayer_rt
                .day
                .times
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    (
                        PRAYER_NAMES[i].to_string(),
                        t.format("%H:%M").to_string(),
                        i == next.idx,
                    )
                })
                .collect()
        }

        fn push_dock_live_data_full(&mut self) {
            if self.dock.is_none() {
                return;
            }
            if self.audio_devices.is_empty() {
                self.audio_devices = crate::platform::audio_devices::list_output_devices();
            }
            let data = neux_dock::DockLiveData {
                media: Some(self.build_dock_media()),
                weather: self.build_dock_weather(),
                shelf_paths: Some(self.build_dock_shelf()),
                calendar_events: Some(self.build_dock_calendar()),
                audio_devices: Some(self.build_dock_audio_devices()),
                notifications: Some(self.build_dock_notifications()),
                sys_stats: Some(self.build_dock_sys_stats()),
                master_volume: None,
                master_muted: None,
                clipboard_items: Some(self.build_dock_clipboard()),
                settings_entries: Some(Self::build_dock_settings_entries()),
                prayer_schedule: Some(self.build_dock_prayer_schedule()),
                user_profile_name: Some(self.settings.general.profile_name.clone()),
                user_profile_avatar: Some(self.settings.general.profile_avatar_path.clone()),
                photo_gif_path: Some(self.settings.general.photo_gif_path.clone()),
                dnd_enabled: Some(self.dock_dnd_active),
                scenario_profile: Some(self.applied_scenario.clone()),
            };
            if let Some(dock) = &self.dock {
                dock.update_live_data(data);
            }
        }

        fn push_dock_media(&mut self) {
            if self.dock.is_none() {
                return;
            }
            let media = self.build_dock_media();
            if let Some(dock) = &self.dock {
                dock.update_live_data(neux_dock::DockLiveData {
                    media: Some(media),
                    ..Default::default()
                });
            }
        }

        fn push_dock_weather(&self) {
            let Some(dock) = &self.dock else { return };
            if let Some(weather) = self.build_dock_weather() {
                dock.update_live_data(neux_dock::DockLiveData {
                    weather: Some(weather),
                    ..Default::default()
                });
            }
        }

        fn push_dock_shelf(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                shelf_paths: Some(self.build_dock_shelf()),
                ..Default::default()
            });
        }

        fn push_dock_calendar(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                calendar_events: Some(self.build_dock_calendar()),
                ..Default::default()
            });
        }

        fn push_dock_audio_devices(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                audio_devices: Some(self.build_dock_audio_devices()),
                ..Default::default()
            });
        }

        fn push_dock_notifications(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                notifications: Some(self.build_dock_notifications()),
                ..Default::default()
            });
        }

        fn push_dock_sys_stats(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                sys_stats: Some(self.build_dock_sys_stats()),
                ..Default::default()
            });
        }

        fn push_dock_clipboard(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                clipboard_items: Some(self.build_dock_clipboard()),
                ..Default::default()
            });
        }

        fn push_dock_prayer(&self) {
            let Some(dock) = &self.dock else { return };
            dock.update_live_data(neux_dock::DockLiveData {
                prayer_schedule: Some(self.build_dock_prayer_schedule()),
                ..Default::default()
            });
        }

        fn shutdown_dock_and_restore_shell(&mut self) {
            crate::platform::windows_osd::shutdown_windows_osd_suppressor();
            if let Some(mut dock) = self.dock.take() {
                dock.shutdown();
            }
            neux_dock::shell::emergency_restore_windows_shell();
        }

        fn sync_island_visibility(&self) {
            let fs_hidden = self.overlay_state.fullscreen_hidden.load(Ordering::Relaxed);
            let hud_peek = self.active_hud.as_ref().is_some_and(|h| {
                (h.kind == "volume" || h.kind == "brightness") && self.settings.hud.hide_windows_osd
            });
            let show = self.settings.general.island_enabled && (!fs_hidden || hud_peek);
            unsafe {
                let _ = ShowWindow(
                    self.hwnd,
                    if show { SW_SHOWNOACTIVATE } else { SW_HIDE },
                );
                if show && fs_hidden && hud_peek {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                    };
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }

        fn seek_ms_at(&self, lx: f32) -> u64 {
            let r = self.expanded_hits.seek_bar;
            seek_ms_from_x(lx, r.left, r.right, self.media.duration_ms)
        }

        /// Starts a seek-bar drag if (lx, ly) hits the bar; caller must SetCapture on true.
        fn begin_seek(&mut self, lx: f32, ly: f32) -> bool {
            if !self.overlay_state.is_expanded()
                || !self.media.has_session
                || self.media.duration_ms == 0
                || !self.expanded_hits.seek_bar.contains(lx, ly)
            {
                return false;
            }
            self.seek_drag_ms = Some(self.seek_ms_at(lx));
            self.render_frame();
            true
        }

        /// Commits the drag via SMTC; optimistic position until the next poll. Returns true if a drag ended.
        fn finish_seek(&mut self, lx: f32) -> bool {
            let Some(_) = self.seek_drag_ms.take() else {
                return false;
            };
            let target = self.seek_ms_at(lx);
            let _ = self.media_ctrl.seek(target);
            self.media.position_ms = target;
            self.media_snapshot_at = Instant::now();
            self.render_frame();
            true
        }

        fn can_toggle_compact_lyrics(&self) -> bool {
            !self.overlay_state.is_expanded()
                && self.active_hud.is_none()
                && self.active_popup.is_none()
                && self.mode != 4
                && self.media.has_session
                && self.media.playing
                && !self.media.title.is_empty()
        }

        fn toggle_compact_lyrics(&mut self) {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOVER_OPEN);
            }
            let next = !self.settings.music.compact_lyrics;
            let _ = self
                .settings_store
                .update_patch(serde_json::json!({ "music": { "compactLyrics": next } }));
            self.settings = self.settings_store.get();
            self.sync_target_springs();
            self.render_frame();
        }

        fn handle_shortcut_action(&mut self, action_id: &str) {
            use crate::platform::events::PreviewKind;
            use crate::render::pages::PageAction;

            match action_id {
                "ask" => self.open_ask(None),
                "ocr" => self.start_ocr(),
                "color_picker" => self.handle_preview_event(PreviewKind::ColorPicker),
                "mirror" => self.handle_preview_event(PreviewKind::QuickMirror),
                "caffeine" => self.handle_preview_event(PreviewKind::CaffeineToggle),
                "timer_5m" => {
                    self.activities.start_timer(
                        Some("5m Timer".to_string()),
                        std::time::Duration::from_secs(300),
                        Instant::now(),
                    );
                    self.set_expanded(false);
                    self.sync_target_springs();
                }
                "mute" => {
                    self.toggle_system_mute();
                }
                "settings" => unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        self.hwnd,
                        crate::settings_window::WM_APP_OPEN_SETTINGS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                },
                "focus_toggle" => {
                    self.handle_page_action(PageAction::FocusToggle);
                    return;
                }
                "water_drink" => {
                    self.handle_page_action(PageAction::WaterDrink);
                    return;
                }
                "new_note" => {
                    if let Some(i) = self.visible_pages().iter().position(|p| p == "notes") {
                        self.go_to_page(i, page_dir(self.active_page_idx, i));
                    }
                    self.notes_focused = true;
                    self.begin_input();
                }
                "qr_latest" => {
                    if let Some(it) = self
                        .shelf_items
                        .iter()
                        .find(|it| it.kind == "file" && !it.path.is_empty())
                        .cloned()
                    {
                        self.stop_mirror();
                        self.stop_qr_share();
                        match self.tokio_rt.block_on(
                            crate::services::qr_share::LocalShareServer::start_file_share(&it.path),
                        ) {
                            Ok(session) => {
                                self.qr_share = Some(session);
                                self.sync_target_springs();
                            }
                            Err(err) => {
                                self.show_transient_popup(
                                    PopupEventPayload {
                                        kind: "wifi".to_string(),
                                        title: "QR Share failed".to_string(),
                                        subtitle: err,
                                        level: None,
                                        state: "disconnected".to_string(),
                                    },
                                    2800,
                                );
                            }
                        }
                    } else {
                        self.show_transient_popup(
                            PopupEventPayload {
                                kind: "wifi".to_string(),
                                title: "No file in Shelf".to_string(),
                                subtitle: "Drop a file onto Shelf first".to_string(),
                                level: None,
                                state: "disconnected".to_string(),
                            },
                            2400,
                        );
                    }
                }
                _ => {}
            }
            self.render_frame();
        }

        fn toggle_system_mute(&mut self) {
            self.music_muted = !self.music_muted;
            unsafe {
                keybd_event(VK_VOLUME_MUTE.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
                keybd_event(VK_VOLUME_MUTE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            }
        }

        fn handle_left_click(&mut self, lx: f32, ly: f32) {
            if !self.overlay_state.is_expanded() {
                if self.mode == 4 {
                    if let Some(t) = &self.ocr_toast {
                        let act = t.click(lx, ly);
                        self.apply_toast_action(act);
                        return;
                    }
                    let hit = self
                        .pages
                        .peek_hits
                        .iter()
                        .find(|(_, r)| r.contains(lx, ly))
                        .map(|&(a, _)| a);
                    if let Some(a) = hit {
                        self.handle_peek_action(a);
                        return;
                    }
                    if self.pages.peeks.is_empty() {
                        if let Some(act) = self.clip_pill.as_ref().and_then(|p| p.click(lx, ly)) {
                            self.run_clip_action(act);
                            return;
                        }
                        if let Some(act) = self.shot_pill.as_ref().and_then(|p| p.click(lx, ly)) {
                            self.run_shot_action(act);
                            return;
                        }
                    }
                }
                if self.current_pill_rect().contains_logical(lx, ly) {
                    // G3: a finished download's pill opens the file (via Deferred::OpenUrl).
                    let act = if self.mode == 3 {
                        self.activities
                            .primary(self.settings.general.live_activities)
                            .and_then(|(a, _)| a.action.clone())
                    } else {
                        None
                    };
                    if let Some(crate::services::activities::ActAction::OpenPath(p)) = act {
                        self.pending_url = Some(p.to_string_lossy().into_owned());
                        return;
                    }
                    if !self.settings.appearance.open_click && self.can_toggle_compact_lyrics() {
                        self.toggle_compact_lyrics();
                    } else {
                        self.set_expanded(true);
                        self.render_frame();
                    }
                }
                return;
            }

            if let Some(a) = self.ask.as_mut() {
                let fx = a.click(lx, ly);
                self.apply_ask_effect(fx);
                return;
            }

            if self.webcam_mirror.is_some() || self.qr_share.is_some() {
                if self.expanded_hits.overlay_close.contains(lx, ly) {
                    self.stop_mirror();
                    self.stop_qr_share();
                    self.sync_target_springs();
                    self.render_frame();
                }
                return;
            }

            // Inline Audio Output switcher overlay (when open on Music).
            if self.audio_picker_open {
                if self.expanded_hits.audio_mute_chip.contains(lx, ly) {
                    self.toggle_system_mute();
                    self.render_frame();
                    return;
                }
                if let Some((dev_id, _)) = self
                    .expanded_hits
                    .audio_devices
                    .iter()
                    .find(|(_, r)| r.contains(lx, ly))
                    .cloned()
                {
                    let _ = crate::platform::audio_devices::set_default_output_device(&dev_id);
                    self.audio_devices = crate::platform::audio_devices::list_output_devices();
                    self.push_dock_audio_devices();
                    self.render_frame();
                    return;
                }
                if !self.expanded_hits.audio_picker_bounds.contains(lx, ly)
                    && !self.expanded_hits.toggle_mute.contains(lx, ly)
                {
                    self.audio_picker_open = false;
                    self.render_frame();
                    return;
                }
            }

            // Indicator dots / icon dock and edge chevrons take precedence over page controls.
            if let Some(idx) = self
                .expanded_hits
                .page_dots
                .iter()
                .find(|(_, r)| r.contains(lx, ly))
                .map(|&(i, _)| i)
            {
                self.end_input(true);
                self.go_to_page(idx, page_dir(self.active_page_idx, idx));
                self.render_frame();
                return;
            }
            if self.expanded_hits.prev_page.contains(lx, ly) {
                self.end_input(true);
                self.step_page(-1);
                self.render_frame();
                return;
            }
            if self.expanded_hits.next_page.contains(lx, ly) {
                self.end_input(true);
                self.step_page(1);
                self.render_frame();
                return;
            }

            let page_hit = self
                .expanded_hits
                .page_actions
                .iter()
                .find(|(_, r)| r.contains(lx, ly))
                .map(|&(a, _)| a);
            // Any click outside an active text field ends input focus mode.
            if page_hit != Some(PageAction::TodoField) && page_hit != Some(PageAction::NoteField) {
                self.end_input(true);
            }
            if let Some(a) = page_hit {
                self.handle_page_action(a);
                return;
            }

            if let Some(action_id) = self
                .expanded_hits
                .shortcuts
                .tiles
                .iter()
                .find(|(_, r)| r.contains(lx, ly))
                .map(|(id, _)| id.clone())
            {
                self.handle_shortcut_action(&action_id);
                return;
            }

            if self.handle_shelf_click(lx, ly) || self.handle_c2_click(lx, ly) {
                return;
            }

            // Expanded Music interactive hit targets
            if self.expanded_hits.toggle_lyrics.contains(lx, ly) {
                self.toggle_compact_lyrics();
            } else if self.expanded_hits.toggle_mute.contains(lx, ly) {
                if self.settings.music.audio_switcher {
                    self.audio_picker_open = !self.audio_picker_open;
                    if self.audio_picker_open {
                        self.audio_devices = crate::platform::audio_devices::list_output_devices();
                        self.push_dock_audio_devices();
                    }
                } else {
                    self.toggle_system_mute();
                }
                self.render_frame();
            } else if self.expanded_hits.prev_track.contains(lx, ly) {
                let _ = self.media_ctrl.prev_track();
            } else if self.expanded_hits.toggle_play.contains(lx, ly) {
                let _ = self.media_ctrl.toggle_play();
            } else if self.expanded_hits.next_track.contains(lx, ly) {
                let _ = self.media_ctrl.next_track();
            }
        }
    }

    fn send_copy_data(tag: usize, json: &[u8]) -> Result<(), String> {
        use windows::Win32::System::DataExchange::COPYDATASTRUCT;
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_COPYDATA};
        unsafe {
            let hwnd = FindWindowW(w!("NeuxOverlayWindow"), None)
                .map_err(|_| "Neux is not running".to_string())?;
            let cds = COPYDATASTRUCT {
                dwData: tag,
                cbData: json.len() as u32,
                lpData: json.as_ptr() as *mut _,
            };
            SendMessageW(hwnd, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize));
        }
        Ok(())
    }

    /// CLI client: deliver an activity update to the running overlay window.
    pub fn send_activity(m: crate::services::activities::ActivityMsg) -> Result<(), String> {
        let json = serde_json::to_vec(&m).map_err(|e| e.to_string())?;
        send_copy_data(crate::services::activities::COPYDATA_TAG, &json)
    }

    /// CLI client: deliver a parsed command to the running overlay window.
    pub fn send_cli_command(cmd: crate::services::activities::CliCommand) -> Result<(), String> {
        match cmd {
            crate::services::activities::CliCommand::Activity(m) => send_activity(m),
            other => {
                let payload = other
                    .to_payload()
                    .ok_or_else(|| "unsupported command".to_string())?;
                let json = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
                send_copy_data(crate::services::activities::COPYDATA_CMD_TAG, &json)
            }
        }
    }

    fn crash_log_path(
        dir: &std::path::Path,
        timestamp: &chrono::DateTime<chrono::Local>,
    ) -> std::path::PathBuf {
        let base = format!("crash-{}", timestamp.format("%Y%m%d-%H%M%S"));
        let mut path = dir.join(format!("{base}.log"));
        let mut suffix = 1u32;
        while path.exists() {
            path = dir.join(format!("{base}-{suffix}.log"));
            suffix += 1;
        }
        path
    }

    /// Global panic hook: writes a crash report, restores the Windows shell, notifies the user,
    /// then delegates to the previous hook so debug/test panics are never swallowed.
    fn install_panic_hook() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONERROR, MB_OK, MB_TOPMOST,
        };

        static INSTALLED: std::sync::Once = std::sync::Once::new();
        static IN_HOOK: AtomicBool = AtomicBool::new(false);
        INSTALLED.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if IN_HOOK.swap(true, Ordering::SeqCst) {
                    previous(info);
                    return;
                }
                let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = info.payload().downcast_ref::<String>() {
                    s.clone()
                } else {
                    "non-string panic payload".to_string()
                };
                let location = info
                    .location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                    .unwrap_or_else(|| "unknown".to_string());
                let thread = std::thread::current()
                    .name()
                    .unwrap_or("<unnamed>")
                    .to_string();
                let timestamp = chrono::Local::now();
                let dir = crate::services::log::logs_dir();
                let _ = std::fs::create_dir_all(&dir);
                let path = crash_log_path(&dir, &timestamp);
                let backtrace = if std::env::var("RUST_BACKTRACE")
                    .map(|v| v != "0")
                    .unwrap_or(false)
                {
                    format!("{}", std::backtrace::Backtrace::force_capture())
                } else {
                    "(backtrace disabled; set RUST_BACKTRACE=1 to capture)".to_string()
                };
                let report = format!(
                    "Neux crash report\n=================\nTimestamp: {}\nVersion: {}\nOS: {}\nThread: {}\nPanic: {}\nLocation: {}\n\nBacktrace:\n{}\n",
                    timestamp.format("%Y-%m-%d %H:%M:%S %:z"),
                    env!("CARGO_PKG_VERSION"),
                    crate::services::log::os_summary(),
                    thread,
                    message,
                    location,
                    backtrace
                );
                let _ = std::fs::write(&path, report);
                let crash_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("crash.log");
                crate::services::log::try_error(
                    "panic",
                    format!(
                        "Panic in thread {thread}: {message} at {location}; crash log: {crash_name}"
                    ),
                );
                neux_dock::shell::emergency_restore_windows_shell();
                let text = format!(
                    "Neux encountered an unexpected error and needs to close.\n\nA crash log was saved to:\n{}\n\nPlease report this issue with the crash log attached.",
                    path.display()
                );
                let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                unsafe {
                    let _ = MessageBoxW(
                        HWND::default(),
                        windows::core::PCWSTR(wide.as_ptr()),
                        w!("Neux crashed"),
                        MB_OK | MB_ICONERROR | MB_TOPMOST,
                    );
                }
                // Restore once more in case a dock tick was already in flight when the dialog opened.
                neux_dock::shell::emergency_restore_windows_shell();
                previous(info);
                IN_HOOK.store(false, Ordering::SeqCst);
            }));
        });
    }

    pub fn run() -> Result<(), String> {
        crate::services::log::init();
        install_panic_hook();
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let _ = OleInitialize(None);

            // Single-instance guard (`Local\Neux.SingleInstance`).
            // If Neux is already running, wake its Settings window instead of silently exiting.
            let mutex_name = w!("Local\\Neux.SingleInstance");
            let _mutex = CreateMutexW(None, false, mutex_name);
            if GetLastError() == ERROR_ALREADY_EXISTS {
                crate::services::log::info(
                    "app",
                    "Another Neux instance is already running; waking its Settings window",
                );
                use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
                if let Ok(existing) = FindWindowW(w!("NeuxOverlayWindow"), None) {
                    let _ = PostMessageW(
                        existing,
                        crate::settings_window::WM_APP_OPEN_SETTINGS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                CoUninitialize();
                return Ok(());
            }

            let settings_path = crate::services::store::app_data_dir().join("settings.json");
            let settings_existed = settings_path.exists();
            if settings_existed
                && std::fs::read_to_string(&settings_path)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                    .is_none()
            {
                crate::services::log::error(
                    "store",
                    "Failed to read/parse %APPDATA%\\Neux\\settings.json; falling back to defaults",
                );
            }
            let settings_store = Arc::new(SettingsStore::open_default());
            let settings = settings_store.get();
            crate::services::log::info(
                "store",
                format!(
                    "Settings loaded from %APPDATA%\\Neux\\settings.json (existing={}, island_enabled={}, dock_enabled={}, update_channel={})",
                    settings_existed,
                    settings.general.island_enabled,
                    settings.dock.enabled,
                    settings.updates.channel
                ),
            );
            let bus = EventBus::new();
            let overlay_state = Arc::new(OverlayRuntimeState::new());
            let monitor_ctrl = Arc::new(MonitorController::new());
            let art_cache = Arc::new(ArtCache::default());
            let media_ctrl = Arc::new(MediaController::new(Arc::clone(&art_cache)));

            let service_registry = Arc::new(ServiceRegistry::new());
            let clipboard_svc = Arc::new(ClipboardService::new(
                settings.shelf.clipboard_max,
                settings.shelf.clipboard_keep,
            ));
            let notif_svc = Arc::new(NotificationService::new());
            service_registry.register(clipboard_svc.clone());
            service_registry.register(notif_svc.clone());
            let shelf_store = Arc::new(ShelfStore::open_default(
                Arc::clone(&art_cache),
                settings.shelf.clear_on_startup,
            ));

            let tokio_rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("neux-async")
                .enable_all()
                .build()
                .map_err(|e| format!("tokio runtime failed: {e}"))?;

            // Determine initial overlay geometry on target monitor.
            let monitors = enumerate_monitors();
            let target_mon = monitor_ctrl
                .select_monitor(&monitors, &settings, None, false)
                .ok_or("no monitors detected")?;
            let geom = crate::platform::monitors::compute_overlay_geometry(&target_mon, &settings);
            monitor_ctrl.set_last_geometry(geom.clone());

            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("NeuxOverlayWindow");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: crate::render::branding::load_app_icon(32),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ex_style = WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST;
            let hwnd = CreateWindowExW(
                ex_style,
                class_name,
                w!("Neux"),
                WS_POPUP,
                geom.x,
                geom.y,
                geom.width,
                geom.height,
                None,
                None,
                hinstance,
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

            overlay_state.set_hwnd(hwnd.0 as isize);
            bus.attach_hwnd(hwnd.0 as isize);

            let mut compositor = NativeCompositor::new(
                hwnd,
                geom.width.max(1) as u32,
                geom.height.max(1) as u32,
                geom.effective_scale as f32,
            )?;
            compositor.set_font_preference(
                crate::render::fonts::FontPreference::from_setting(
                    &settings.appearance.font_family,
                ),
            );
            let _ = neux_dock::set_window_exclude_from_capture(
                hwnd.0 as isize,
                settings.general.hide_from_capture,
            );

            let taskbar_created_msg = register_taskbar_created_message();
            let _ = add_tray_icon(hwnd);

            let classic = !settings
                .appearance
                .notch_style
                .eq_ignore_ascii_case("floating");
            let init_pill = if settings.general.mascot_idle {
                PILL_MASCOT_IDLE
            } else if settings.general.minimal {
                PILL_MINIMAL
            } else {
                PILL_COMPACT_IDLE
            }
            .for_style(classic)
            .with_radius_scale(settings.appearance.corner_radius_scale);
            let top_off = if classic { 0.0 } else { FLOATING_TOP_OFFSET };

            let audio_pulse_gate = Arc::new(crate::platform::audio_pulse::AudioPulseGate::new());
            let context_gate = Arc::new(crate::platform::privacy::ContextGate::new(
                settings.general.context_aware,
            ));
            let mut app_state = AppState {
                hwnd,
                taskbar_created_msg,
                compositor,
                springs: NotchSprings::new(init_pill, top_off),
                settings_store: Arc::clone(&settings_store),
                settings: settings.clone(),
                bus: bus.clone(),
                overlay_state: Arc::clone(&overlay_state),
                monitor_ctrl: Arc::clone(&monitor_ctrl),
                media_ctrl: Arc::clone(&media_ctrl),
                service_registry: Arc::clone(&service_registry),
                tokio_rt,
                media: MediaState::default(),
                media_snapshot_at: Instant::now(),
                seek_drag_ms: None,
                battery: query_battery_status(),
                active_hud: None,
                active_popup: None,
                lyrics: None,
                lyrics_track_key: String::new(),
                active_page_idx: 0,
                mode: if settings.general.minimal { 2 } else { 1 },
                pointer_inside: false,
                tracking_leave: false,
                hover_logical: None,
                expanded_hits: ExpandedHitTargets::default(),
                anim_timer_active: false,
                start_time: Instant::now(),
                last_frame: Instant::now(),
                clock_text: String::new(),
                date_text: String::new(),
                header_date: String::new(),
                win_transparency: windows_transparency_enabled(),
                shelf_items: shelf_store.list(),
                clip_items: clipboard_svc.list(),
                shelf: Arc::clone(&shelf_store),
                clipboard: Arc::clone(&clipboard_svc),
                shelf_tab: 0,
                drop_active: false,
                drop_restore: None,
                dragging_out: false,
                shelf_press: None,
                gesture: None,
                pages: PagesRuntime::new(&settings),
                pending_focus: None,
                notif_svc: Arc::clone(&notif_svc),
                mascot_reaction: None,
                notifications: Vec::new(),
                notifs_initialized: false,
                agenda: Arc::new(AgendaStore::new()),
                weather: Arc::new(WeatherStore::new()),
                prayer_rt: PrayerRuntime::new(&settings.prayer, Local::now().naive_local()),
                day_tint_col: crate::render::tokens::Rgba::new(0.0, 0.0, 0.0, 0.0),
                ask: None,
                ocr_toast: None,
                activities: Default::default(),
                clip_pill: None,
                shot_pill: None,
                shot_gate: Default::default(),
                clip_seq: 0,
                pending_url: None,
                ocr_running: false,
                motion: Motion::new(),
                page_out: None,
                // ---- D3 ----
                ctl_motion: std::cell::RefCell::new(Motion::new()),
                press_logical: None,
                lyric_key: String::new(),
                marquee_key: (String::new(), 0.0),
                list_scroll: 0,
                indicator_hot: false,
                dock_open: false,
                layout_key: u8::MAX,
                music_muted: false,
                notes_store: crate::services::notes::NotesStore::load(),
                notes_selected: 0,
                notes_input: crate::render::text_input::TextBuffer::default(),
                notes_focused: false,
                sys_pulse_sampler: crate::services::sys_pulse::SysPulseSampler::new(),
                sys_pulse: crate::services::sys_pulse::SystemPulse::default(),
                audio_level: 0.0,
                audio_pulse_gate: Arc::clone(&audio_pulse_gate),
                happy_until: None,
                water_goal_met: None,
                context_gate: Arc::clone(&context_gate),
                privacy_mic: None,
                privacy_cam: None,
                fg_category: Default::default(),
                code_since: None,
                last_nudge: None,
                focus_summary: Default::default(),
                audio_picker_open: false,
                audio_devices: Vec::new(),
                caffeine: crate::platform::caffeine::CaffeineController::new(),
                webcam_mirror: None,
                mirror_bmp: None,
                mirror_frame_size: None,
                mirror_frame_seq: 0,
                qr_share: None,
                eyedropper_active: false,
                eyedropper_arm_released: false,
                dock: None,
                dock_art_cache: None,
                clock_ticks: 0,
                last_win_light_theme: None,
                dock_dnd_active: !settings.general.notch_alerts,
                applied_scenario: settings.general.scenario_profile.clone(),
                auto_gaming_prev_profile: None,
                pre_gaming_notch_alerts: None,
                pre_gaming_dock_auto_hide: None,
                registered_spotlight_hotkey: "ctrl_space".to_string(),
            };
            if !settings.dock.enabled || !settings.dock.hide_windows_taskbar {
                neux_dock::shell::recover_interrupted_shell_if_needed();
            }
            app_state.sync_windows_theme();
            if app_state.applied_scenario != "normal" {
                let initial_prof = app_state.applied_scenario.clone();
                app_state.apply_scenario_profile(&initial_prof, false);
            }
            app_state.sync_spotlight_hotkey();
            app_state.sync_dock_runtime();
            app_state.agenda.refresh_if_due(
                &app_state.tokio_rt,
                &app_state.bus,
                &app_state.settings.todo.calendar_ics_url,
            );
            app_state.refresh_clock();
            app_state.render_frame();
            let rt_handle = app_state.tokio_rt.handle().clone();

            APP.with(|cell| {
                *cell.borrow_mut() = Some(app_state);
            });

            // Inbound drag-and-drop (files / text) onto the overlay.
            let drop_target: IDropTarget = OverlayDropTarget {
                accepting: Cell::new(false),
            }
            .into();
            let _ = RegisterDragDrop(hwnd, &drop_target);

            // Register global emergency shell restore hotkey (Ctrl+Alt+Shift+R).
            let _ = neux_dock::shell::register_emergency_hotkey(hwnd.0 as isize);

            // Show without stealing focus (when Island is enabled) and start 1-second clock timer.
            let _ = ShowWindow(
                hwnd,
                if settings.general.island_enabled {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
            let _ = SetTimer(hwnd, TIMER_CLOCK, CLOCK_TICK_MS, None);

            // Spawn background platform services.
            media_ctrl.spawn_watcher(bus.clone());
            spawn_fullscreen_watcher(
                bus.clone(),
                Arc::clone(&overlay_state),
                Arc::clone(&settings_store),
            );
            spawn_input_hook(
                bus.clone(),
                Arc::clone(&overlay_state),
                Arc::clone(&settings_store),
            );
            spawn_system_hud_watchers(bus.clone(), Arc::clone(&settings_store));
            crate::platform::audio_pulse::spawn(bus.clone(), audio_pulse_gate);
            crate::platform::privacy::spawn_privacy_watcher(
                bus.clone(),
                Arc::clone(&context_gate),
            );
            crate::platform::foreground::spawn_foreground_watcher(bus.clone(), context_gate);
            if settings.general.download_activities {
                crate::platform::downloads::spawn(bus.clone());
            }
            if settings.general.local_api {
                crate::services::log::info(
                    "local_api",
                    "Local API enabled; starting named-pipe server",
                );
                crate::platform::local_api::spawn(bus.clone());
            }
            service_registry.sync_with_settings(&bus, &settings);

            {
                let update_bus = bus.clone();
                let update_store = Arc::clone(&settings_store);
                rt_handle.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                    loop {
                        let s = update_store.get();
                        if s.updates.auto_check {
                            let channel = crate::services::updater::UpdateChannel::from_setting(
                                &s.updates.channel,
                            );
                            if let Ok(crate::services::updater::UpdateStatus::Available(info)) =
                                crate::services::updater::check_latest_release_for_channel_async(
                                    channel,
                                )
                                .await
                            {
                                let skipped = !s.updates.skipped_version.trim().is_empty()
                                    && s.updates
                                        .skipped_version
                                        .trim()
                                        .eq_ignore_ascii_case(info.version.trim());
                                if !skipped {
                                    let badge = if info.prerelease { " (Beta)" } else { "" };
                                    let can_auto_install = s.updates.auto_install
                                        && std::env::current_exe()
                                            .map(|p| {
                                                !crate::services::updater::is_dev_build_path(&p)
                                            })
                                            .unwrap_or(false);
                                    if can_auto_install {
                                        update_bus.emit(AppEvent::Popup(PopupEventPayload {
                                            kind: "update".to_string(),
                                            title: format!(
                                                "Updating to Neux v{}{badge}",
                                                info.version
                                            ),
                                            subtitle: "Downloading update automatically..."
                                                .to_string(),
                                            level: None,
                                            state: info.tag_name.clone(),
                                        }));
                                        match crate::services::updater::download_and_apply_update_async(
                                            &info,
                                        )
                                        .await
                                        {
                                            Ok(()) => {
                                                update_bus.emit(AppEvent::TrayAction(
                                                    TrayCommand::Exit,
                                                ));
                                                return;
                                            }
                                            Err(e) => {
                                                crate::services::log::error(
                                                    "updater",
                                                    format!(
                                                        "Auto-install v{} failed: {e}",
                                                        info.version
                                                    ),
                                                );
                                            }
                                        }
                                    }
                                    crate::services::log::info(
                                        "updater",
                                        format!("Update available: v{}", info.version),
                                    );
                                    update_bus.emit(AppEvent::UpdateAvailable(info));
                                }
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(4 * 3600)).await;
                    }
                });
            }

            // Debug-only smoke hook: open the Settings window at startup.
            #[cfg(debug_assertions)]
            if std::env::var_os("NEUX_OPEN_SETTINGS").is_some()
                || std::env::var_os("XARR_OPEN_SETTINGS").is_some()
            {
                if let Err(e) =
                    crate::settings_window::open(Arc::clone(&settings_store), bus.clone())
                {
                    crate::services::log::error(
                        "settings",
                        format!("NEUX_OPEN_SETTINGS failed: {e}"),
                    );
                }
            }

            // Hybrid 0%-CPU-idle / native-refresh-rate DWM VSync message loop:
            // - Idle: blocks on GetMessageW (0% CPU)
            // - Animating: drains PeekMessageW without input starvation, then renders 1 VSync-paced frame
            let mut msg = MSG::default();
            loop {
                let animating = APP.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|app| app.anim_timer_active))
                        .unwrap_or(false)
                });
                if animating {
                    let mut quit = false;
                    while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                        if msg.message == WM_QUIT {
                            quit = true;
                            break;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if quit {
                        break;
                    }
                    let t0 = Instant::now();
                    let (rendered, high_fps) = APP.with(|cell| {
                        let Ok(mut borrow) = cell.try_borrow_mut() else {
                            return (false, false);
                        };
                        let Some(app) = borrow.as_mut() else {
                            return (false, false);
                        };
                        if app.anim_timer_active {
                            app.tick_eyedropper();
                            app.render_frame();
                            (true, app.needs_high_fps())
                        } else {
                            (false, false)
                        }
                    });
                    // Pace frames cleanly: ~120 FPS (8ms) during spring/morph motion,
                    // ~60 FPS (16ms) during steady background equalizer/lyrics (never spin at 250+ FPS).
                    if rendered {
                        let target = if high_fps {
                            std::time::Duration::from_millis(8)
                        } else {
                            std::time::Duration::from_millis(16)
                        };
                        if let Some(rem) = target.checked_sub(t0.elapsed()) {
                            std::thread::sleep(rem);
                        }
                    }
                } else {
                    if !GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            service_registry.stop_all();
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(
                hwnd,
                HOTKEY_CUSTOM_SPOTLIGHT,
            );
            neux_dock::shell::unregister_emergency_hotkey(hwnd.0 as isize);
            let _ = RevokeDragDrop(hwnd);
            drop(drop_target);
            remove_tray_icon(hwnd);
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().take() {
                    app.tokio_rt.shutdown_background();
                }
            });
            crate::services::log::info("app", "Neux shutting down");
            neux_dock::shell::emergency_restore_windows_shell();
            OleUninitialize();
            CoUninitialize();
            Ok(())
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_QUERYENDSESSION {
            return LRESULT(1);
        }
        let mut handled = false;
        let mut release_capture = false;
        let mut deferred: Option<Deferred> = None;

        APP.with(|cell| {
            // Win32 calls like SetWindowRgn/SetCapture/ShowWindow send messages synchronously
            // back into wnd_proc while APP is borrowed; let DefWindowProcW handle those.
            let Ok(mut borrow) = cell.try_borrow_mut() else {
                return;
            };
            let Some(app) = borrow.as_mut() else {
                return;
            };

            if app.taskbar_created_msg != 0 && msg == app.taskbar_created_msg {
                let _ = add_tray_icon(hwnd);
                handled = true;
                return;
            }

            match msg {
                WM_APP_WAKE => {
                    app.process_events();
                    handled = true;
                }
                WM_APP_DOCK_DND => {
                    let dnd = wparam.0 != 0;
                    app.dock_dnd_active = dnd;
                    let desired_alerts = !dnd;
                    if app.settings.general.notch_alerts != desired_alerts {
                        let _ = app.settings_store.update_patch(serde_json::json!({
                            "general": { "notchAlerts": desired_alerts }
                        }));
                        app.settings = app.settings_store.get();
                    }
                    app.render_frame();
                    handled = true;
                }
                WM_APP_DOCK_SCENARIO => {
                    let prof = match wparam.0 {
                        1 => "work",
                        2 => "gaming",
                        _ => "normal",
                    };
                    app.auto_gaming_prev_profile = None;
                    app.apply_scenario_profile(prof, true);
                    app.render_frame();
                    handled = true;
                }
                windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA => {
                    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
                    let cds = lparam.0 as *const COPYDATASTRUCT;
                    if !cds.is_null() && !(*cds).lpData.is_null() {
                        let bytes = std::slice::from_raw_parts(
                            (*cds).lpData as *const u8,
                            (*cds).cbData as usize,
                        );
                        match (*cds).dwData {
                            crate::services::activities::COPYDATA_TAG => {
                                if let Ok(m) = serde_json::from_slice(bytes) {
                                    app.activities.apply(m, Instant::now());
                                    app.render_frame();
                                }
                            }
                            crate::services::activities::COPYDATA_CMD_TAG => {
                                match crate::services::activities::parse_command_payload(bytes) {
                                    Ok(cmd) => {
                                        app.bus.emit(AppEvent::from_command(cmd));
                                    }
                                    Err(e) => {
                                        crate::services::log::warn(
                                            "cli",
                                            format!("WM_COPYDATA command rejected: {e}"),
                                        );
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    handled = true;
                }
                crate::settings_window::WM_APP_OPEN_SETTINGS => {
                    deferred = Some(Deferred::Settings(
                        Arc::clone(&app.settings_store),
                        app.bus.clone(),
                    ));
                    handled = true;
                }
                WM_APP_TRAY => {
                    let tray_evt = (lparam.0 & 0xFFFF) as u32;
                    if tray_evt == WM_RBUTTONUP {
                        let monitors = enumerate_monitors();
                        let auto = autostart::is_enabled();
                        if let Some(cmd) =
                            show_tray_context_menu(hwnd, &app.settings, &monitors, auto)
                        {
                            app.handle_tray_command(cmd);
                            app.render_frame();
                        }
                    } else if tray_evt == WM_LBUTTONUP {
                        app.handle_tray_command(TrayCommand::ToggleExpand);
                        app.render_frame();
                    }
                    handled = true;
                }
                WM_TIMER => {
                    match wparam.0 {
                        TIMER_ANIM => {
                            app.tick_eyedropper();
                            app.render_frame();
                        }
                        TIMER_CLOCK => {
                            app.clock_ticks = app.clock_ticks.wrapping_add(1);
                            let theme_changed = if app.clock_ticks % 3 == 0 {
                                app.sync_windows_theme()
                            } else {
                                false
                            };
                            let clock_changed = app.refresh_clock();
                            let had_timer = app
                                .activities
                                .primary(app.settings.general.live_activities)
                                .is_some();
                            let timer_fired = !app.activities.tick_timers(Instant::now()).is_empty();
                            if timer_fired {
                                app.chime();
                            }
                            let pruned = app.activities.prune(Instant::now());
                            if pruned {
                                app.sync_target_springs();
                            }
                            let peek_before = app.pages.peeks.len();
                            let quick_before = (
                                app.ocr_toast.is_some(),
                                app.clip_pill.is_some(),
                                app.shot_pill.is_some(),
                            );
                            app.tick_pages();
                            app.tick_c2();
                            app.tick_quick();
                            app.tick_sys_pulse();
                            if app.dock.is_some() {
                                if app.settings.dock.widgets.sys_stats {
                                    app.push_dock_sys_stats();
                                }
                                if clock_changed {
                                    app.push_dock_prayer();
                                }
                                if app.media.has_session && app.media.playing {
                                    app.push_dock_media();
                                }
                            }
                            let prev_trans = app.win_transparency;
                            if app.clock_ticks % 5 == 0 {
                                app.win_transparency = windows_transparency_enabled();
                            }
                            if app.settings.display.monitor_mode == "follow_cursor" {
                                app.reposition_and_resize();
                            }
                            let quick_after = (
                                app.ocr_toast.is_some(),
                                app.clip_pill.is_some(),
                                app.shot_pill.is_some(),
                            );
                            let needs_redraw = clock_changed
                                || theme_changed
                                || had_timer
                                || timer_fired
                                || pruned
                                || app.pages.peeks.len() != peek_before
                                || quick_after != quick_before
                                || app.win_transparency != prev_trans
                                || app.pages.focus.timer.running
                                || app.media.playing
                                || app.overlay_state.is_expanded()
                                || app.settings.general.compact_sys_pulse;
                            if !app.anim_timer_active && needs_redraw {
                                app.render_frame();
                            }
                        }
                        TIMER_HOVER_OPEN => {
                            let _ = KillTimer(hwnd, TIMER_HOVER_OPEN);
                            if app.pointer_inside
                                && app.gesture.is_none()
                                && !app.settings.appearance.open_click
                                && app.hover_open_allowed()
                            {
                                app.set_expanded(true);
                                app.render_frame();
                            }
                        }
                        TIMER_HOVER_CLOSE => {
                            let _ = KillTimer(hwnd, TIMER_HOVER_CLOSE);
                            if !app.pointer_inside
                                && app.overlay_state.is_expanded()
                                && !app.overlay_state.is_input_focused()
                            {
                                app.set_expanded(false);
                                app.render_frame();
                            }
                        }
                        TIMER_HUD_DISMISS => {
                            let _ = KillTimer(hwnd, TIMER_HUD_DISMISS);
                            app.active_hud = None;
                            app.sync_island_visibility();
                            app.sync_target_springs();
                            app.render_frame();
                        }
                        TIMER_POPUP_DISMISS => {
                            let _ = KillTimer(hwnd, TIMER_POPUP_DISMISS);
                            app.active_popup = None;
                            app.sync_target_springs();
                            app.render_frame();
                        }
                        TIMER_GESTURE_HOLD => {
                            let _ = KillTimer(hwnd, TIMER_GESTURE_HOLD);
                            let fire = app.gesture.as_mut().is_some_and(|g| {
                                let ok = !g.hold_fired
                                    && g.moved_max <= crate::render::gestures::HOLD_SLOP_PX;
                                g.hold_fired |= ok;
                                ok
                            });
                            if fire {
                                app.open_ask(None);
                            }
                        }
                        TIMER_DOCK_HOLD => {
                            let _ = KillTimer(hwnd, TIMER_DOCK_HOLD);
                            if app.indicator_hot
                                && app.overlay_state.is_expanded()
                                && app.ask.is_none()
                                && app.settings.appearance.page_icons
                            {
                                app.dock_open = true;
                                app.ensure_anim_timer();
                                app.render_frame();
                            }
                        }
                        _ => {}
                    }
                    handled = true;
                }
                WM_MOUSEMOVE => {
                    let px = (lparam.0 & 0xFFFF) as i16 as f32;
                    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    let lx = px / app.compositor.effective_scale;
                    let ly = py / app.compositor.effective_scale;
                    app.hover_logical = Some((lx, ly));
                    app.update_indicator_hover();

                    if app.seek_drag_ms.is_some() {
                        app.seek_drag_ms = Some(app.seek_ms_at(lx));
                        if !app.anim_timer_active {
                            app.render_frame();
                        }
                        handled = true;
                        return;
                    }

                    if let Some(g) = app.gesture.as_mut() {
                        let (dx, dy) = (lx - g.x0, ly - g.y0);
                        g.dx = dx;
                        g.moved_max = g.moved_max.max((dx * dx + dy * dy).sqrt());
                        app.ensure_anim_timer();
                        if !app.anim_timer_active {
                            app.render_frame();
                        }
                        handled = true;
                        return;
                    }

                    if let Some((id, x0, y0)) = app.shelf_press.clone() {
                        if exceeds_drag_threshold(lx - x0, ly - y0, DRAG_THRESHOLD) {
                            app.shelf_press = None;
                            deferred = Some(Deferred::Drag(Arc::clone(&app.shelf), id));
                            release_capture = true;
                        }
                        handled = true;
                        return;
                    }

                    if !app.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        app.tracking_leave = true;
                    }

                    let inside = app.current_pill_rect().contains_logical(lx, ly);
                    if inside && !app.pointer_inside {
                        app.pointer_inside = true;
                        app.ensure_anim_timer(); // hover bump / happy eyes
                        let _ = KillTimer(hwnd, TIMER_HOVER_CLOSE);
                        if !app.overlay_state.is_expanded()
                            && !app.settings.appearance.open_click
                            && app.hover_open_allowed()
                        {
                            let delay = if app.settings.general.gestures {
                                HOVER_OPEN_DELAY_GESTURE_MS
                            } else {
                                HOVER_OPEN_DELAY_MS
                            };
                            let _ = SetTimer(hwnd, TIMER_HOVER_OPEN, delay, None);
                        }
                    }

                    if (app.overlay_state.is_expanded() || app.mode == 4) && !app.anim_timer_active {
                        app.render_frame();
                    }
                    handled = true;
                }
                WM_MOUSELEAVE => {
                    app.tracking_leave = false;
                    app.pointer_inside = false;
                    app.hover_logical = None;
                    app.reset_indicator_dock();
                    app.ensure_anim_timer(); // bump / indicator hover settle back
                    let _ = KillTimer(hwnd, TIMER_HOVER_OPEN);
                    if app.overlay_state.is_expanded() {
                        let _ = SetTimer(hwnd, TIMER_HOVER_CLOSE, HOVER_CLOSE_DELAY_MS, None);
                    }
                    handled = true;
                }
                WM_LBUTTONDOWN => {
                    let px = (lparam.0 & 0xFFFF) as i16 as f32;
                    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    let lx = px / app.compositor.effective_scale;
                    let ly = py / app.compositor.effective_scale;
                    // ---- D3 ---- round-control press scale until the button is released.
                    app.press_logical = Some((lx, ly));
                    app.ensure_anim_timer();
                    if app.gestures_active() && app.current_pill_rect().contains_logical(lx, ly) {
                        app.gesture = Some(GesturePress {
                            x0: lx,
                            y0: ly,
                            t0: Instant::now(),
                            moved_max: 0.0,
                            hold_fired: false,
                            dx: 0.0,
                        });
                        let _ = KillTimer(hwnd, TIMER_HOVER_OPEN);
                        let _ = SetTimer(
                            hwnd,
                            TIMER_GESTURE_HOLD,
                            crate::render::gestures::HOLD_MS,
                            None,
                        );
                        let _ = SetCapture(hwnd);
                    } else if app.begin_seek(lx, ly) {
                        let _ = SetCapture(hwnd);
                    } else if app.begin_shelf_press(lx, ly) {
                        let _ = SetCapture(hwnd);
                    } else {
                        app.handle_left_click(lx, ly);
                        if let Some(url) = app.pending_url.take() {
                            deferred = Some(Deferred::OpenUrl(url));
                        }
                    }
                    handled = true;
                }
                WM_LBUTTONUP => {
                    let px = (lparam.0 & 0xFFFF) as i16 as f32;
                    let lx = px / app.compositor.effective_scale;
                    let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / app.compositor.effective_scale;
                    app.press_logical = None; // ---- D3 ----
                    app.ensure_anim_timer();
                    if app.gesture.is_some() {
                        let _ = KillTimer(hwnd, TIMER_GESTURE_HOLD);
                        app.finish_gesture(lx, ly);
                        release_capture = true;
                    } else if let Some((id, _, _)) = app.shelf_press.take() {
                        // Click without drag: open. ShellExecute may pump messages, so defer.
                        deferred = Some(Deferred::Open(Arc::clone(&app.shelf), id));
                        release_capture = true;
                    } else if app.finish_seek(lx) {
                        // ReleaseCapture sends WM_CAPTURECHANGED synchronously (re-entrant
                        // borrow of APP), so it is called after the borrow ends.
                        release_capture = true;
                    }
                    handled = true;
                }
                WM_RBUTTONUP => {
                    let px = (lparam.0 & 0xFFFF) as i16 as f32;
                    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    let lx = px / app.compositor.effective_scale;
                    let ly = py / app.compositor.effective_scale;
                    if app.settings.appearance.open_click
                        && app.can_toggle_compact_lyrics()
                        && app.current_pill_rect().contains_logical(lx, ly)
                    {
                        app.toggle_compact_lyrics();
                    }
                    handled = true;
                }
                WM_CAPTURECHANGED => {
                    // Capture lost mid-drag (alt-tab, etc.): cancel without seeking.
                    app.shelf_press = None;
                    if app.gesture.take().is_some() {
                        let _ = KillTimer(hwnd, TIMER_GESTURE_HOLD);
                        app.motion.spring("gesture_nx", 0.0, MotionPreset::Bump);
                        app.ensure_anim_timer();
                    }
                    if app.seek_drag_ms.take().is_some() {
                        app.render_frame();
                    }
                    handled = true;
                }
                WM_CHAR if app.overlay_state.is_input_focused() => {
                    if let Some(a) = app.ask.as_mut() {
                        let fx = a.on_char(wparam.0 as u16);
                        app.apply_ask_effect(fx);
                    } else if app.notes_focused {
                        if app.notes_input.push_utf16(wparam.0 as u16) {
                            app.render_frame();
                        }
                    } else if app.pages.input.push_utf16(wparam.0 as u16) {
                        app.render_frame();
                    }
                    handled = true;
                }
                WM_KEYDOWN if app.overlay_state.is_input_focused() => {
                    if let Some(a) = app.ask.as_mut() {
                        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                        let fx = a.on_key(wparam.0 as u32, ctrl);
                        app.apply_ask_effect(fx);
                    } else {
                        app.handle_input_key(wparam.0 as u32);
                    }
                    handled = true;
                }
                WM_MOUSEWHEEL if app.ask.is_some() => {
                    let notches = ((wparam.0 >> 16) as u16 as i16 as i32) / 120;
                    if let Some(a) = app.ask.as_mut() {
                        let fx = a.on_wheel(notches);
                        app.apply_ask_effect(fx);
                    }
                    handled = true;
                }
                WM_MOUSEWHEEL if app.overlay_state.is_expanded() => {
                    // ponytail: one page per wheel message; add delta accumulation if trackpads over-scroll.
                    let delta = (wparam.0 >> 16) as u16 as i16;
                    if delta != 0 {
                        // Over a list that overflows: scroll it (never jump pages from inside a list).
                        let over_list = app.expanded_hits.scroll_area.filter(|(r, max)| {
                            *max > 0 && app.hover_logical.is_some_and(|(x, y)| r.contains(x, y))
                        });
                        if let Some((_, max)) = over_list {
                            app.list_scroll = crate::render::pages::common::scroll_step(app.list_scroll, max, delta < 0);
                        } else {
                            app.end_input(true);
                            app.step_page(if delta < 0 { 1 } else { -1 });
                        }
                        app.render_frame();
                    }
                    handled = true;
                }
                // Middle click = play/pause also while expanded (hover-open must not swallow it).
                WM_MBUTTONUP if app.settings.general.gestures && app.ask.is_none() => {
                    let px = (lparam.0 & 0xFFFF) as i16 as f32;
                    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    let s = app.compositor.effective_scale;
                    if app.current_pill_rect().contains_logical(px / s, py / s) {
                        let _ = app.media_ctrl.toggle_play();
                    }
                    handled = true;
                }
                WM_MOUSEHWHEEL if app.settings.general.gestures && app.ask.is_none() => {
                    let delta = (wparam.0 >> 16) as u16 as i16;
                    if delta != 0 {
                        if app.overlay_state.is_expanded() {
                            app.end_input(true);
                            app.step_page(if delta > 0 { 1 } else { -1 });
                            app.render_frame();
                        } else if app.media.has_session {
                            let cur = app.live_position_ms();
                            let target = if delta > 0 {
                                cur.saturating_add(5000)
                            } else {
                                cur.saturating_sub(5000)
                            };
                            let target = if app.media.duration_ms > 0 {
                                target.min(app.media.duration_ms)
                            } else {
                                target
                            };
                            let _ = app.media_ctrl.seek(target);
                            app.media.position_ms = target;
                            app.media_snapshot_at = Instant::now();
                            app.render_frame();
                        }
                    }
                    handled = true;
                }
                WM_KILLFOCUS => {
                    // Focus went elsewhere: drop input mode without stealing it back.
                    app.end_input(false);
                    handled = true;
                }
                WM_DISPLAYCHANGE | WM_DPICHANGED => {
                    app.reposition_and_resize();
                    app.render_frame();
                    handled = true;
                }
                WM_HOTKEY
                    if wparam.0 as i32 == neux_dock::shell::EMERGENCY_RESTORE_HOTKEY_ID =>
                {
                    app.bus.emit(AppEvent::DockEmergencyRestore);
                    handled = true;
                }
                WM_HOTKEY if wparam.0 as i32 == HOTKEY_CUSTOM_SPOTLIGHT => {
                    if !app.overlay_state.is_input_focused() {
                        if let Some(dock) = &app.dock {
                            dock.toggle_spotlight();
                        }
                    }
                    handled = true;
                }
                WM_ENDSESSION => {
                    if wparam.0 != 0 {
                        app.shutdown_dock_and_restore_shell();
                        let _ = KillTimer(hwnd, TIMER_ANIM);
                        let _ = KillTimer(hwnd, TIMER_CLOCK);
                        remove_tray_icon(hwnd);
                        PostQuitMessage(0);
                    }
                    handled = true;
                }
                WM_DESTROY => {
                    app.shutdown_dock_and_restore_shell();
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    let _ = KillTimer(hwnd, TIMER_CLOCK);
                    PostQuitMessage(0);
                    handled = true;
                }
                _ => {}
            }
        });

        if release_capture {
            let _ = ReleaseCapture();
        }
        // Input focus mode switches (style change / SetForegroundWindow / SetFocus) re-enter
        // wnd_proc, so they run only now that APP is no longer borrowed.
        if let Some(req) = with_app(|a| a.pending_focus.take()).flatten() {
            apply_focus_req(hwnd, req);
        }
        match deferred {
            Some(Deferred::Open(shelf, id)) => {
                let _ = shelf.open_item(&id);
            }
            Some(Deferred::Drag(shelf, id)) => {
                // DoDragDrop pumps messages: APP must be unborrowed.
                set_dragging_out(true);
                let _ = shelf.start_drag_blocking(vec![id]);
                set_dragging_out(false);
            }
            Some(Deferred::Settings(store, bus)) => {
                let _ = crate::settings_window::open(store, bus);
            }
            Some(Deferred::OpenUrl(url)) => {
                let target = windows::core::HSTRING::from(url);
                windows::Win32::UI::Shell::ShellExecuteW(
                    None,
                    windows::core::w!("open"),
                    &target,
                    None,
                    None,
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                );
            }
            None => {}
        }
        if msg == WM_DESTROY {
            // DestroyWindow called re-entrantly from within `with_app` skips the `with_app` block
            // above; always post WM_QUIT so the message loop exits cleanly instead of hanging.
            PostQuitMessage(0);
            return LRESULT(0);
        }
        if handled {
            LRESULT(0)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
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
        if err.is_ok() {
            Some(val != 0)
        } else {
            None
        }
    }

    fn map_weather_condition(
        symbol_code: &str,
        condition: &str,
    ) -> neux_dock::widgets::WeatherCondition {
        use neux_dock::widgets::WeatherCondition;
        let s = symbol_code.to_ascii_lowercase();
        let c = condition.to_ascii_lowercase();
        if s.contains("thunder") || c.contains("storm") || c.contains("thunder") {
            WeatherCondition::Storm
        } else if s.contains("snow") || s.contains("sleet") || c.contains("snow") {
            WeatherCondition::Snow
        } else if s.contains("rain") || s.contains("drizzle") || c.contains("rain") {
            WeatherCondition::Rain
        } else if s.contains("fog") || c.contains("fog") || c.contains("mist") {
            WeatherCondition::Fog
        } else if s.contains("partlycloudy") || s.contains("fair") || c.contains("partly") {
            WeatherCondition::PartlyCloudy
        } else if s.contains("cloudy") || c.contains("cloud") || c.contains("overcast") {
            WeatherCondition::Cloudy
        } else {
            WeatherCondition::Clear
        }
    }

    fn decode_album_art_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
        use windows::Win32::Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone,
            WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
            WICDecodeMetadataCacheOnDemand,
        };
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

        if bytes.is_empty() {
            return None;
        }
        unsafe {
            let wic: IWICImagingFactory2 =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let stream = wic.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;
            let decoder = wic
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let conv = wic.CreateFormatConverter().ok()?;
            conv.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
            let (mut w, mut h) = (0u32, 0u32);
            conv.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 {
                return None;
            }
            let target = 64u32;
            let scaler = wic.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&conv, target, target, WICBitmapInterpolationModeFant)
                .ok()?;
            let stride = target * 4;
            let mut rgba = vec![0u8; (stride * target) as usize];
            scaler
                .CopyPixels(std::ptr::null(), stride, &mut rgba)
                .ok()?;
            Some((target, target, rgba))
        }
    }
}

#[cfg(test)]
mod notch_theme_propagation_tests {
    use crate::platform::events::{AppEvent, EventBus};
    use crate::render::tokens::{NotchTheme, NotchThemeId, PILL_EXPANDED};
    use crate::services::store::SettingsStore;
    use std::path::PathBuf;

    fn temp_store_path(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("neux_theme_prop_{tag}_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn settings_changed_propagates_theme_accent_and_radius_scale() {
        let path = temp_store_path("propagate");
        let store = SettingsStore::open_at(path.clone());
        let bus = EventBus::new();

        for (theme_id, accent, expected_id, radius_scale) in [
            ("obsidian", "#60a5fa", NotchThemeId::Obsidian, 1.0_f32),
            ("frost", "#0a84ff", NotchThemeId::Frost, 0.75_f32),
            ("midnight", "#38bdf8", NotchThemeId::Midnight, 1.25_f32),
            ("custom", "#ff375f", NotchThemeId::Custom, 1.40_f32),
        ] {
            store
                .update_patch(serde_json::json!({
                    "appearance": {
                        "themeId": theme_id,
                        "accentColor": accent,
                        "cornerRadiusScale": radius_scale,
                    }
                }))
                .expect("patch appearance");
            bus.emit(AppEvent::SettingsChanged);

            let events = bus.drain();
            assert!(
                events.iter().any(|e| matches!(e, AppEvent::SettingsChanged)),
                "SettingsChanged must be queued for {theme_id}"
            );
            let s = store.get();
            assert_eq!(s.appearance.theme_id, theme_id);
            assert_eq!(s.appearance.accent_color, accent);
            assert!((s.appearance.corner_radius_scale - radius_scale).abs() < 1e-4);

            let resolved = NotchTheme::resolve(&s.appearance.theme_id, &s.appearance.accent_color);
            assert_eq!(resolved.id, expected_id);
            let scaled = PILL_EXPANDED
                .for_style(true)
                .with_radius_scale(s.appearance.corner_radius_scale);
            assert!(
                (scaled.corner_radius - (PILL_EXPANDED.for_style(true).corner_radius * radius_scale).clamp(2.0, scaled.height * 0.5)).abs() < 0.01
            );
        }

        let _ = std::fs::remove_file(&path);
    }
}
