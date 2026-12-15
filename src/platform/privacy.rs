//! F1 privacy indicators: which app is using the microphone / webcam, from the registry
//! `CapabilityAccessManager\ConsentStore` (polled every second; event posted only on change).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::platform::events::{AppEvent, EventBus};

/// Shared gate for context-aware background watchers (privacy + foreground).
/// Parks watchers on a `Condvar` (0 wakeups) whenever `context_aware` is disabled.
pub struct ContextGate {
    enabled: AtomicBool,
    lock: Mutex<bool>,
    cvar: Condvar,
}

impl ContextGate {
    pub fn new(initial: bool) -> Self {
        Self {
            enabled: AtomicBool::new(initial),
            lock: Mutex::new(initial),
            cvar: Condvar::new(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn set_enabled(&self, on: bool) {
        if self.enabled.load(Ordering::Relaxed) == on {
            return;
        }
        if let Ok(mut guard) = self.lock.lock() {
            *guard = on;
            self.enabled.store(on, Ordering::Release);
            if on {
                self.cvar.notify_all();
            }
        }
    }

    pub fn wait_enabled(&self) {
        let Ok(mut guard) = self.lock.lock() else {
            return;
        };
        while !*guard {
            match self.cvar.wait(guard) {
                Ok(g) => guard = g,
                Err(_) => return,
            }
        }
    }
}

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

/// Spawn the privacy poller (parks with 0 wakeups when `context_aware` is disabled).
pub fn spawn_privacy_watcher(bus: EventBus, gate: Arc<ContextGate>) {
    std::thread::Builder::new()
        .name("neux-privacy".to_string())
        .spawn(move || {
            let mut last = PrivacyState::default();
            loop {
                if !gate.is_enabled() {
                    if last != PrivacyState::default() {
                        last = PrivacyState::default();
                        bus.emit(AppEvent::PrivacyChanged { mic: None, cam: None });
                    }
                    gate.wait_enabled();
                    continue;
                }
                let now = PrivacyState {
                    mic: active_app(Capability::Microphone),
                    cam: active_app(Capability::Webcam),
                };
                if now != last {
                    last = now.clone();
                    bus.emit(AppEvent::PrivacyChanged { mic: now.mic, cam: now.cam });
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        })
        .ok();
}

#[derive(Clone, Copy)]
enum Capability {
    Microphone,
    Webcam,
}

#[cfg(windows)]
fn active_app(capability: Capability) -> Option<String> {
    use windows::core::{w, PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    let base_path = match capability {
        Capability::Microphone => {
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone")
        }
        Capability::Webcam => {
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam")
        }
    };
    const NON_PACKAGED: &[u16] = &[
        b'N' as u16, b'o' as u16, b'n' as u16, b'P' as u16, b'a' as u16, b'c' as u16,
        b'k' as u16, b'a' as u16, b'g' as u16, b'e' as u16, b'd' as u16,
    ];

    let mut base_key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, base_path, 0, KEY_READ, &mut base_key) }.is_err() {
        return None;
    }

    let mut found = None;
    let mut name_buf = [0u16; 512];
    for i in 0.. {
        let mut len = name_buf.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(
                base_key,
                i,
                PWSTR(name_buf.as_mut_ptr()),
                &mut len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if r.is_err() {
            break;
        }
        let slice = &name_buf[..len as usize];
        if slice == NON_PACKAGED {
            let mut np_key = HKEY::default();
            if unsafe {
                RegOpenKeyExW(base_key, PCWSTR(name_buf.as_ptr()), 0, KEY_READ, &mut np_key)
            }
            .is_ok()
            {
                let mut app_buf = [0u16; 512];
                for j in 0.. {
                    let mut alen = app_buf.len() as u32;
                    let ar = unsafe {
                        RegEnumKeyExW(
                            np_key,
                            j,
                            PWSTR(app_buf.as_mut_ptr()),
                            &mut alen,
                            None,
                            PWSTR::null(),
                            None,
                            None,
                        )
                    };
                    if ar.is_err() {
                        break;
                    }
                    if subkey_in_use(np_key, PCWSTR(app_buf.as_ptr())) {
                        let app = String::from_utf16_lossy(&app_buf[..alen as usize]);
                        found = Some(nonpackaged_name(&app));
                        break;
                    }
                }
                unsafe {
                    let _ = RegCloseKey(np_key);
                }
                if found.is_some() {
                    break;
                }
            }
        } else if subkey_in_use(base_key, PCWSTR(name_buf.as_ptr())) {
            let pkg = String::from_utf16_lossy(slice);
            found = Some(packaged_name(&pkg));
            break;
        }
    }

    unsafe {
        let _ = RegCloseKey(base_key);
    }
    found
}

#[cfg(not(windows))]
fn active_app(_capability: Capability) -> Option<String> {
    None
}

#[cfg(windows)]
fn subkey_in_use(
    parent: windows::Win32::System::Registry::HKEY,
    subkey: windows::core::PCWSTR,
) -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ,
    };

    let mut h = HKEY::default();
    if unsafe { RegOpenKeyExW(parent, subkey, 0, KEY_READ, &mut h) }.is_err() {
        return false;
    }
    let query_qword = |name: windows::core::PCWSTR| -> u64 {
        let mut buf = [0u8; 8];
        let mut len = 8u32;
        let r = unsafe {
            RegQueryValueExW(h, name, None, None, Some(buf.as_mut_ptr()), Some(&mut len))
        };
        if r.is_ok() {
            u64::from_le_bytes(buf)
        } else {
            0
        }
    };
    let start = query_qword(w!("LastUsedTimeStart"));
    let res = if start != 0 {
        in_use(start, query_qword(w!("LastUsedTimeStop")))
    } else {
        false
    };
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
