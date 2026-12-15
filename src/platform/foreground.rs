//! F1 foreground-app awareness: exe name of the foreground window every second -> category.

use crate::platform::events::{AppEvent, EventBus};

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
    let e = exe.to_ascii_lowercase();
    if CODE.contains(&e.as_str()) {
        AppCategory::Code
    } else if MEETING.contains(&e.as_str()) {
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

/// Spawn the 1 s poller; posts only when the category changes.
pub fn spawn_foreground_watcher(bus: EventBus) {
    std::thread::Builder::new()
        .name("xarr-foreground".to_string())
        .spawn(move || {
            let mut last = AppCategory::Other;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let now = foreground_exe().map(|e| categorize(&e)).unwrap_or_default();
                if now != last {
                    last = now;
                    bus.emit(AppEvent::ForegroundChanged(now));
                }
            }
        })
        .ok();
}

#[cfg(windows)]
fn foreground_exe() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().map(str::to_string)
    }
}

#[cfg(not(windows))]
fn foreground_exe() -> Option<String> {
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
