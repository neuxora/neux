//! F1 privacy indicators: which app is using the microphone / webcam, from the registry
//! `CapabilityAccessManager\ConsentStore` (polled every second; event posted only on change).

use crate::platform::events::{AppEvent, EventBus};

/// A capability is in use while it was started and not yet stopped.
pub fn in_use(start: u64, stop: u64) -> bool {
    start != 0 && stop == 0
}

/// NonPackaged key names encode the exe path with `#` for `\`: `C:#Apps#Zoom#bin#Zoom.exe` -> `Zoom`.
pub fn nonpackaged_name(key: &str) -> String {
    let file = key.rsplit('#').next().unwrap_or(key);
    let stem = match file.rfind('.') {
        Some(i) if file[i..].eq_ignore_ascii_case(".exe") => &file[..i],
        _ => file,
    };
    stem.to_string()
}

/// Packaged key names are package family names: `Microsoft.WindowsCamera_8wekyb3d8bbwe` -> `Microsoft.WindowsCamera`.
pub fn packaged_name(key: &str) -> String {
    key.split('_').next().unwrap_or(key).to_string()
}

/// `(mic app, camera app)` currently in use, as friendly names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrivacyState {
    pub mic: Option<String>,
    pub cam: Option<String>,
}

/// Spawn the 1 s poller.
pub fn spawn_privacy_watcher(bus: EventBus) {
    std::thread::Builder::new()
        .name("neux-privacy".to_string())
        .spawn(move || {
            let mut last = PrivacyState::default();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let now = PrivacyState { mic: active_app("microphone"), cam: active_app("webcam") };
                if now != last {
                    last = now.clone();
                    bus.emit(AppEvent::PrivacyChanged { mic: now.mic, cam: now.cam });
                }
            }
        })
        .ok();
}

#[cfg(windows)]
fn active_app(capability: &str) -> Option<String> {
    let base = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{capability}"
    );
    for name in subkeys(&base) {
        if name == "NonPackaged" {
            let np = format!("{base}\\NonPackaged");
            for app in subkeys(&np) {
                if used(&format!("{np}\\{app}")) {
                    return Some(nonpackaged_name(&app));
                }
            }
        } else if used(&format!("{base}\\{name}")) {
            return Some(packaged_name(&name));
        }
    }
    None
}

#[cfg(not(windows))]
fn active_app(_capability: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn open(path: &str) -> Option<windows::Win32::System::Registry::HKEY> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
    let w = wide(path);
    let mut h = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()), 0, KEY_READ, &mut h).is_ok().then_some(h) }
}

#[cfg(windows)]
fn subkeys(path: &str) -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW};
    let Some(h) = open(path) else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0.. {
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let r = unsafe { RegEnumKeyExW(h, i, PWSTR(buf.as_mut_ptr()), &mut len, None, PWSTR::null(), None, None) };
        if r.is_err() {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    unsafe {
        let _ = RegCloseKey(h);
    }
    out
}

#[cfg(windows)]
fn used(path: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegCloseKey, RegQueryValueExW};
    let Some(h) = open(path) else { return false };
    let qword = |name: &str| -> u64 {
        let w = wide(name);
        let mut buf = [0u8; 8];
        let mut len = 8u32;
        let r = unsafe {
            RegQueryValueExW(h, PCWSTR(w.as_ptr()), None, None, Some(buf.as_mut_ptr()), Some(&mut len))
        };
        if r.is_ok() { u64::from_le_bytes(buf) } else { 0 }
    };
    let res = in_use(qword("LastUsedTimeStart"), qword("LastUsedTimeStop"));
    unsafe {
        let _ = RegCloseKey(h);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_nonpackaged_exe_stem() {
        assert_eq!(nonpackaged_name("C:#Program Files#Zoom#bin#Zoom.exe"), "Zoom");
        assert_eq!(nonpackaged_name("C:#x#OBS64.EXE"), "OBS64");
        assert_eq!(nonpackaged_name("plain"), "plain");
    }

    #[test]
    fn packaged_family_name() {
        assert_eq!(packaged_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"), "Microsoft.WindowsCamera");
    }

    #[test]
    fn in_use_decision() {
        assert!(in_use(133, 0));
        assert!(!in_use(0, 0));
        assert!(!in_use(133, 134));
    }
}
