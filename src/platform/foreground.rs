//! F1 foreground-app awareness: exe name of the foreground window every second -> category.

use std::sync::Arc;
use std::time::Duration;

use crate::platform::events::{AppEvent, EventBus};
use crate::platform::privacy::ContextGate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppCategory {
    Code,
    Meeting,
    #[default]
    Other,
}

/// Category of a foreground exe file name (case-insensitive). Slack is deliberately not a meeting app.
pub fn categorize(exe: &str) -> AppCategory {
    const CODE: [&str; 9] = [
        "code.exe", "cursor.exe", "devenv.exe", "windowsterminal.exe", "idea64.exe",
        "pycharm64.exe", "rider64.exe", "sublime_text.exe", "zed.exe",
    ];
    const MEETING: [&str; 3] = ["zoom.exe", "ms-teams.exe", "teams.exe"];
    if CODE.iter().any(|c| exe.eq_ignore_ascii_case(c)) {
        AppCategory::Code
    } else if MEETING.iter().any(|m| exe.eq_ignore_ascii_case(m)) {
        AppCategory::Meeting
    } else {
        AppCategory::Other
    }
}

/// Continuous Code time that triggers the focus nudge, and the minimum gap between nudges.
pub const NUDGE_AFTER_SECS: u64 = 180;
pub const NUDGE_GAP_SECS: u64 = 3600;

/// Show the "Start a focus session?" peek.
pub fn should_nudge(
    code_secs: u64,
    pomodoro_idle: bool,
    expanded: bool,
    since_last_nudge: Option<u64>,
) -> bool {
    code_secs >= NUDGE_AFTER_SECS
        && pomodoro_idle
        && !expanded
        && since_last_nudge.is_none_or(|s| s >= NUDGE_GAP_SECS)
}

/// Spawn the foreground-app poller; parks with 0 wakeups when `context_aware` is disabled,
/// caches the last foreground HWND/PID to skip redundant `OpenProcess` queries, and posts only on change.
pub fn spawn_foreground_watcher(bus: EventBus, gate: Arc<ContextGate>) {
    std::thread::Builder::new()
        .name("neux-foreground".to_string())
        .spawn(move || {
            let mut last = AppCategory::Other;
            let mut last_hwnd: isize = 0;
            let mut last_pid: u32 = 0;
            loop {
                if !gate.is_enabled() {
                    last_hwnd = 0;
                    last_pid = 0;
                    if last != AppCategory::Other {
                        last = AppCategory::Other;
                        bus.emit(AppEvent::ForegroundChanged(AppCategory::Other));
                    }
                    gate.wait_enabled();
                    continue;
                }
                if let Some(now) = poll_foreground_category(&mut last_hwnd, &mut last_pid) {
                    if now != last {
                        last = now;
                        bus.emit(AppEvent::ForegroundChanged(now));
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .ok();
}

#[cfg(windows)]
fn poll_foreground_category(last_hwnd: &mut isize, last_pid: &mut u32) -> Option<AppCategory> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let fg = GetForegroundWindow();
        let fg_raw = fg.0 as isize;
        if fg_raw == *last_hwnd {
            return None;
        }
        *last_hwnd = fg_raw;
        if fg.0.is_null() {
            *last_pid = 0;
            return Some(AppCategory::Other);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            *last_pid = 0;
            return Some(AppCategory::Other);
        }
        if pid == *last_pid {
            return None;
        }
        *last_pid = pid;
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Some(AppCategory::Other);
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        if r.is_err() {
            return Some(AppCategory::Other);
        }
        let slice = &buf[..len as usize];
        let start = slice
            .iter()
            .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
            .map_or(0, |i| i + 1);
        let exe = String::from_utf16_lossy(&slice[start..]);
        Some(categorize(&exe))
    }
}

#[cfg(not(windows))]
fn poll_foreground_category(_last_hwnd: &mut isize, _last_pid: &mut u32) -> Option<AppCategory> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categorizes_known_exes() {
        assert_eq!(categorize("Code.exe"), AppCategory::Code);
        assert_eq!(categorize("WindowsTerminal.exe"), AppCategory::Code);
        assert_eq!(categorize("zed.exe"), AppCategory::Code);
        assert_eq!(categorize("Zoom.exe"), AppCategory::Meeting);
        assert_eq!(categorize("ms-teams.exe"), AppCategory::Meeting);
        assert_eq!(categorize("slack.exe"), AppCategory::Other);
        assert_eq!(categorize("notepad.exe"), AppCategory::Other);
    }

    #[test]
    fn nudge_rules() {
        assert!(should_nudge(180, true, false, None));
        assert!(!should_nudge(179, true, false, None));
        assert!(!should_nudge(300, false, false, None));
        assert!(!should_nudge(300, true, true, None));
        assert!(!should_nudge(300, true, false, Some(3599)));
        assert!(should_nudge(300, true, false, Some(3600)));
    }
}
