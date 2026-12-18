use serde::Serialize;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use crate::platform::events::{AppEvent, EventBus, OverlayRuntimeState};
use crate::services::store::SettingsStore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullscreenChangedPayload {
    pub fullscreen: bool,
    pub reason: String,
}

const SHELL_CLASSES: [&str; 13] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    // Windows 10/11 Alt+Tab, Task View, Snap Assist, Start, Search, Quick Settings & Tray overlays
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "TaskSwitcherWnd",
    "TaskSwitcherOverlayWnd",
    "ForegroundStaging",
    "Windows.UI.Core.CoreWindow",
    "Shell_InputSwitchTopLevelWindow",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

/// Cached sample from the previous fullscreen poll to skip redundant Win32/string work when unchanged.
#[derive(Default)]
struct FullscreenSampleCache {
    overlay_hwnd: isize,
    hide_enabled: bool,
    fg_hwnd: isize,
    fg_rect: (i32, i32, i32, i32),
    fg_style: u32,
    quns: Option<i32>,
    allowlist_len: usize,
    result: (bool, &'static str),
}

/// Spawn the 500ms fullscreen detector implementing the exact Nusa 1.3.4 algorithm.
pub fn spawn_fullscreen_watcher(
    bus: EventBus,
    overlay_state: Arc<OverlayRuntimeState>,
    settings_store: Arc<SettingsStore>,
) {
    std::thread::Builder::new()
        .name("neux-fullscreen".to_string())
        .spawn(move || {
            let mut is_hidden = false;
            let mut cache = FullscreenSampleCache::default();
            #[cfg(windows)]
            let own_pid = unsafe { windows::Win32::System::Threading::GetCurrentProcessId() };
            #[cfg(not(windows))]
            let own_pid = 0u32;

            loop {
                std::thread::sleep(Duration::from_millis(500));

                let raw_hwnd = overlay_state.get_hwnd();
                if raw_hwnd == 0 {
                    continue;
                }
                let settings = settings_store.get();

                let (should_hide, reason) = detect_fullscreen(
                    raw_hwnd,
                    own_pid,
                    settings.general.hide_fullscreen,
                    &settings.general.fullscreen_allowlist,
                    &mut cache,
                );

                if should_hide && !is_hidden {
                    is_hidden = true;
                    overlay_state
                        .fullscreen_hidden
                        .store(true, Ordering::Relaxed);
                    hide_overlay_native(raw_hwnd);
                    bus.emit(AppEvent::FullscreenChanged {
                        fullscreen: true,
                        reason: reason.to_string(),
                    });
                } else if !should_hide && is_hidden {
                    is_hidden = false;
                    overlay_state
                        .fullscreen_hidden
                        .store(false, Ordering::Relaxed);
                    if settings.general.island_enabled {
                        restore_overlay_noactivate(raw_hwnd);
                    }
                    bus.emit(AppEvent::FullscreenChanged {
                        fullscreen: false,
                        reason: "none".to_string(),
                    });
                }
            }
        })
        .ok();
}

#[cfg(windows)]
fn detect_fullscreen(
    overlay_raw_hwnd: isize,
    own_pid: u32,
    hide_fullscreen_enabled: bool,
    allowlist: &[String],
    cache: &mut FullscreenSampleCache,
) -> (bool, &'static str) {
    use std::mem::size_of;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, GWL_STYLE, WS_CAPTION,
    };

    unsafe {
        // Step 1: SHQueryUserNotificationState() -> QUNS_RUNNING_D3D_FULL_SCREEN (3) hides immediately.
        let quns = SHQueryUserNotificationState().ok();
        let quns_raw = quns.map(|q| q.0);
        if quns == Some(QUNS_RUNNING_D3D_FULL_SCREEN) {
            cache.fg_hwnd = 0;
            return (true, "d3d_fullscreen");
        }

        if !hide_fullscreen_enabled {
            cache.fg_hwnd = 0;
            return (false, "disabled");
        }

        // Step 2: Inspect foreground HWND.
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            cache.fg_hwnd = 0;
            return (false, "none");
        }
        let fg_raw = fg.0 as isize;
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        let mut fg_rc = RECT::default();
        if GetWindowRect(fg, &mut fg_rc).is_err() {
            cache.fg_hwnd = 0;
            return (false, "none");
        }
        let rect_tuple = (fg_rc.left, fg_rc.top, fg_rc.right, fg_rc.bottom);

        // Fast path: if foreground window, rect, style, QUNS, overlay HWND, and allowlist size are
        // unchanged, reuse the previous classification without querying class/title/monitor info.
        if allowlist.is_empty()
            && cache.allowlist_len == 0
            && cache.overlay_hwnd == overlay_raw_hwnd
            && cache.hide_enabled == hide_fullscreen_enabled
            && cache.fg_hwnd == fg_raw
            && cache.fg_rect == rect_tuple
            && cache.fg_style == style
            && cache.quns == quns_raw
        {
            return cache.result;
        }

        let mut finish = |res: (bool, &'static str)| -> (bool, &'static str) {
            cache.overlay_hwnd = overlay_raw_hwnd;
            cache.hide_enabled = hide_fullscreen_enabled;
            cache.fg_hwnd = fg_raw;
            cache.fg_rect = rect_tuple;
            cache.fg_style = style;
            cache.quns = quns_raw;
            cache.allowlist_len = allowlist.len();
            cache.result = res;
            res
        };

        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return finish((false, "none"));
        }

        // Exclude own PID.
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        if fg_pid == own_pid {
            return finish((false, "own_process"));
        }

        // Exclude standard titled maximized windows: (GWL_STYLE & WS_CAPTION) == WS_CAPTION && IsZoomed.
        if (style & WS_CAPTION.0) == WS_CAPTION.0 && IsZoomed(fg).as_bool() {
            return finish((false, "maximized_titled"));
        }

        // Exclude shell classes.
        let mut class_buf = [0u16; 256];
        let class_len = GetClassNameW(fg, &mut class_buf);
        let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
        if SHELL_CLASSES.iter().any(|&c| c.eq_ignore_ascii_case(&class_name)) {
            return finish((false, "shell_window"));
        }

        // Respect user fullscreen allowlist (match class name or title substring).
        if !allowlist.is_empty() {
            let mut title_buf = [0u16; 256];
            let title_len = GetWindowTextW(fg, &mut title_buf);
            let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
            let title_lower = title.to_lowercase();
            for entry in allowlist {
                if !entry.is_empty()
                    && (class_name.eq_ignore_ascii_case(entry)
                        || title_lower.contains(&entry.to_lowercase()))
                {
                    return finish((false, "allowlisted"));
                }
            }
        }

        // Confirm foreground window is on the same HMONITOR as the overlay.
        let overlay_hwnd = HWND(overlay_raw_hwnd as *mut core::ffi::c_void);
        let overlay_mon = MonitorFromWindow(overlay_hwnd, MONITOR_DEFAULTTONEAREST);
        let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if overlay_mon != fg_mon {
            return finish((false, "other_monitor"));
        }

        // Check rcMonitor coverage.
        let mut mon_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(overlay_mon, &mut mon_info).as_bool() {
            return finish((false, "none"));
        }

        let mon_rc = mon_info.rcMonitor;
        let covers_monitor = fg_rc.left <= mon_rc.left
            && fg_rc.top <= mon_rc.top
            && fg_rc.right >= mon_rc.right
            && fg_rc.bottom >= mon_rc.bottom;

        if covers_monitor {
            return finish((true, "borderless_fullscreen"));
        }

        // Fallback: QUNS_BUSY (2) when foreground covers >= 98% of monitor area.
        if quns == Some(QUNS_BUSY) {
            let mon_area = ((mon_rc.right - mon_rc.left).max(1) as f64)
                * ((mon_rc.bottom - mon_rc.top).max(1) as f64);
            let inter_w = (fg_rc.right.min(mon_rc.right) - fg_rc.left.max(mon_rc.left)).max(0) as f64;
            let inter_h = (fg_rc.bottom.min(mon_rc.bottom) - fg_rc.top.max(mon_rc.top)).max(0) as f64;
            if (inter_w * inter_h) / mon_area >= 0.98 {
                return finish((true, "quns_busy"));
            }
        }

        finish((false, "none"))
    }
}

#[cfg(not(windows))]
fn detect_fullscreen(
    _overlay_raw_hwnd: isize,
    _own_pid: u32,
    _hide_fullscreen_enabled: bool,
    _allowlist: &[String],
    _cache: &mut FullscreenSampleCache,
) -> (bool, &'static str) {
    (false, "none")
}

#[cfg(windows)]
fn hide_overlay_native(raw_hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    unsafe {
        let _ = ShowWindow(HWND(raw_hwnd as *mut core::ffi::c_void), SW_HIDE);
    }
}

#[cfg(not(windows))]
fn hide_overlay_native(_raw_hwnd: isize) {}

/// Restore overlay without stealing focus (`SW_SHOWNOACTIVATE` + `HWND_TOPMOST`).
#[cfg(windows)]
fn restore_overlay_noactivate(raw_hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SW_SHOWNOACTIVATE,
    };
    unsafe {
        let hwnd = HWND(raw_hwnd as *mut core::ffi::c_void);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}

#[cfg(not(windows))]
fn restore_overlay_noactivate(_raw_hwnd: isize) {}
