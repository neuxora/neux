//! WASAPI master & per-PID volume control (`IAudioEndpointVolume` + `IAudioSessionManager2`),
//! mute toggling, active app audio session listing, and audio output device enumeration.

/// Default volume adjustment step per mouse wheel notch (5%).
pub const DEFAULT_SCROLL_VOLUME_STEP: f32 = 0.05;

/// Active audio render output device summary.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub detail: Option<String>,
    pub is_default: bool,
}

/// Extract a clean display name and optional detail subtitle from Windows WASAPI
/// endpoint properties (`PKEY_Device_FriendlyName`, `PKEY_Device_DeviceDesc`,
/// `PKEY_DeviceInterface_FriendlyName`).
///
/// Examples:
/// - `friendly_name = "Headphones (May)"` -> `("Headphones (May)", Some("May · Stereo"))`
/// - `friendly_name = "Headset (May Hands-Free)"` -> `("Headset (May Hands-Free)", Some("May · Hands-Free"))`
/// - `friendly_name = "Speakers (Realtek(R) Audio)"` -> `("Speakers (Realtek(R) Audio)", Some("Realtek(R) Audio"))`
pub fn parse_audio_device_detail(
    friendly_name: &str,
    device_desc: Option<&str>,
    interface_name: Option<&str>,
) -> (String, Option<String>) {
    let name = friendly_name.trim().to_string();
    let desc = device_desc.map(str::trim).filter(|s| !s.is_empty());
    let iface = interface_name.map(str::trim).filter(|s| !s.is_empty());

    // Extract balanced parenthetical suffix if present, e.g. "Headphones (May)" -> "May"
    // or "Speakers (Realtek(R) Audio)" -> "Realtek(R) Audio".
    let paren = extract_parenthetical(&name);
    let combined_lower = format!(
        "{} {} {}",
        name.to_ascii_lowercase(),
        desc.unwrap_or("").to_ascii_lowercase(),
        iface.unwrap_or("").to_ascii_lowercase()
    );
    let is_headphone_like = combined_lower.contains("headphone")
        || combined_lower.contains("headset")
        || combined_lower.contains("airpod")
        || combined_lower.contains("earbud")
        || combined_lower.contains("earphone")
        || combined_lower.contains("buds")
        || combined_lower.contains("bluetooth")
        || combined_lower.contains("hands-free")
        || combined_lower.contains("stereo")
        || combined_lower.contains("may");

    let detail = if let Some(inner) = paren {
        let inner_lower = inner.to_ascii_lowercase();
        if inner_lower.contains("hands-free") {
            let cleaned = strip_profile_suffix(inner, "hands-free");
            if cleaned.is_empty() {
                Some("Hands-Free".to_string())
            } else {
                Some(format!("{cleaned} · Hands-Free"))
            }
        } else if inner_lower.contains("stereo") {
            let cleaned = strip_profile_suffix(inner, "stereo");
            if cleaned.is_empty() {
                Some("Stereo".to_string())
            } else {
                Some(format!("{cleaned} · Stereo"))
            }
        } else if is_headphone_like {
            Some(format!("{inner} · Stereo"))
        } else {
            Some(inner.to_string())
        }
    } else if let Some(iface_str) = iface.filter(|s| !s.eq_ignore_ascii_case(&name)) {
        if is_headphone_like
            && !iface_str.to_ascii_lowercase().contains("stereo")
            && !iface_str.to_ascii_lowercase().contains("hands-free")
        {
            Some(format!("{iface_str} · Stereo"))
        } else {
            Some(iface_str.to_string())
        }
    } else if let Some(desc_str) = desc.filter(|s| !s.eq_ignore_ascii_case(&name)) {
        Some(desc_str.to_string())
    } else {
        None
    };

    (name, detail)
}

fn extract_parenthetical(s: &str) -> Option<&str> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    if close > open + 1 {
        let inner = s[open + 1..close].trim();
        if !inner.is_empty() {
            return Some(inner);
        }
    }
    None
}

fn strip_profile_suffix(s: &str, token_lower: &str) -> String {
    let lower = s.to_ascii_lowercase();
    if let Some(pos) = lower.find(token_lower) {
        let mut out = String::with_capacity(s.len());
        out.push_str(s[..pos].trim_end_matches(|c: char| c.is_whitespace() || c == '-' || c == '·'));
        let tail = s[pos + token_lower.len()..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == '-' || c == '·');
        if !tail.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(tail);
        }
        out.trim().to_string()
    } else {
        s.trim().to_string()
    }
}

/// Active or inactive per-application WASAPI audio session.
#[derive(Debug, Clone, PartialEq)]
pub struct AppAudioSession {
    pub pid: u32,
    pub display_name: String,
    pub exe_path: Option<String>,
    /// Normalized scalar volume in `0.0..=1.0`.
    pub volume: f32,
    pub muted: bool,
    pub is_active: bool,
}

/// Result returned after a master or per-PID volume / mute change for inline OSD feedback.
#[derive(Debug, Clone, PartialEq)]
pub struct VolumeChangeResult {
    /// `None` for system master volume, `Some(pid)` for an individual application session.
    pub target_pid: Option<u32>,
    pub volume: f32,
    pub muted: bool,
}

/// Apply a scroll-wheel delta (in notches; positive = up, negative = down) to a normalized volume.
pub fn apply_scroll_volume_delta(current_volume: f32, wheel_steps: f32, step_size: f32) -> f32 {
    let step = if step_size.is_finite() && step_size > 0.0 {
        step_size
    } else {
        DEFAULT_SCROLL_VOLUME_STEP
    };
    let next = current_volume + wheel_steps * step;
    if next.is_finite() {
        next.clamp(0.0, 1.0)
    } else {
        current_volume.clamp(0.0, 1.0)
    }
}

/// Format a normalized volume + mute state for Dock tooltips / inline OSD.
pub fn format_volume_percent(volume: f32, muted: bool) -> String {
    if muted {
        "Muted".to_string()
    } else {
        let pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u32;
        format!("{pct}%")
    }
}

/// Query the default audio render endpoint's `(volume, muted)` state.
pub fn get_master_volume() -> Result<(f32, bool), String> {
    platform::get_master_volume()
}

/// Set the default audio render endpoint's scalar volume (`0.0..=1.0`).
pub fn set_master_volume(volume: f32) -> Result<f32, String> {
    platform::set_master_volume(volume.clamp(0.0, 1.0))
}

/// Adjust master volume by `wheel_steps` notches (e.g. `+1.0` or `-1.0`).
pub fn adjust_master_volume_scroll(
    wheel_steps: f32,
    step_size: f32,
) -> Result<VolumeChangeResult, String> {
    let (current, muted) = get_master_volume()?;
    let next = apply_scroll_volume_delta(current, wheel_steps, step_size);
    let applied = set_master_volume(next)?;
    Ok(VolumeChangeResult {
        target_pid: None,
        volume: applied,
        muted,
    })
}

/// Toggle the default audio render endpoint's mute state.
pub fn toggle_master_mute() -> Result<VolumeChangeResult, String> {
    platform::toggle_master_mute()
}

/// Enumerate all non-system WASAPI audio sessions on the default render endpoint.
pub fn list_app_audio_sessions() -> Result<Vec<AppAudioSession>, String> {
    platform::list_app_audio_sessions()
}

/// Set scalar volume (`0.0..=1.0`) for all WASAPI sessions belonging to `pid`.
pub fn set_pid_volume(pid: u32, volume: f32) -> Result<f32, String> {
    platform::set_pid_volume(pid, volume.clamp(0.0, 1.0))
}

/// Adjust volume for `pid` by `wheel_steps` notches (for Dock icon scroll-wheel volume).
pub fn adjust_pid_volume_scroll(
    pid: u32,
    wheel_steps: f32,
    step_size: f32,
) -> Result<VolumeChangeResult, String> {
    platform::adjust_pid_volume_scroll(pid, wheel_steps, step_size)
}

/// Toggle mute state for all WASAPI sessions belonging to `pid` (e.g. middle-click on Dock icon).
pub fn toggle_pid_mute(pid: u32) -> Result<VolumeChangeResult, String> {
    platform::toggle_pid_mute(pid)
}

/// Enumerate all active audio render output devices.
pub fn list_audio_output_devices() -> Result<Vec<AudioOutputDevice>, String> {
    platform::list_audio_output_devices()
}

/// Set the default Windows audio output device across Console, Multimedia, and Communications roles.
pub fn set_default_audio_output(device_id: &str) -> Result<(), String> {
    platform::set_default_audio_output(device_id)
}

/// Enumerate all active audio capture (microphone) input devices.
pub fn list_audio_input_devices() -> Result<Vec<AudioOutputDevice>, String> {
    platform::list_audio_input_devices()
}

/// Set the default Windows audio input (microphone) device across Console, Multimedia, and Communications roles.
pub fn set_default_audio_input(device_id: &str) -> Result<(), String> {
    platform::set_default_audio_output(device_id)
}

/// Query the default audio capture (microphone) endpoint's `(muted, peak_level)` state.
/// `peak_level` is normalized in `0.0..=1.0` (0.0 when muted or when peak meter is unavailable).
pub fn get_mic_state() -> Result<(bool, f32), String> {
    platform::get_mic_state()
}

/// Toggle the default audio capture (microphone) endpoint's mute state.
/// Returns the new `muted` state.
pub fn toggle_mic_mute() -> Result<bool, String> {
    platform::toggle_mic_mute()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use windows::core::Interface;
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, AudioSessionStateActive, EDataFlow, IAudioSessionControl2,
        IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume,
        MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    fn resolve_process_exe_path(pid: u32) -> Option<String> {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                hproc,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(hproc);
            if ok && len > 0 {
                Some(String::from_utf16_lossy(&buf[..len as usize]))
            } else {
                None
            }
        }
    }

    fn friendly_name_from_exe(path: &str) -> String {
        let stem = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("App");
        match stem.to_ascii_lowercase().as_str() {
            "msedge" => "Microsoft Edge".to_string(),
            "chrome" => "Google Chrome".to_string(),
            "brave" => "Brave".to_string(),
            "firefox" => "Firefox".to_string(),
            "spotify" => "Spotify".to_string(),
            "discord" => "Discord".to_string(),
            "code" => "VS Code".to_string(),
            "vlc" => "VLC".to_string(),
            "obs64" => "OBS Studio".to_string(),
            _ => {
                let mut chars = stem.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => "App".to_string(),
                }
            }
        }
    }

    fn ensure_com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    unsafe fn default_render_device() -> Result<IMMDevice, String> {
        ensure_com();
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator error: {e}"))?;
        enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("GetDefaultAudioEndpoint error: {e}"))
    }

    unsafe fn default_capture_device() -> Result<IMMDevice, String> {
        ensure_com();
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator error: {e}"))?;
        enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .map_err(|e| format!("GetDefaultAudioEndpoint(eCapture) error: {e}"))
    }

    unsafe fn pwstr_to_string_and_free(pwstr: windows::core::PWSTR) -> String {
        if pwstr.0.is_null() {
            return String::new();
        }
        let s = pwstr.to_string().unwrap_or_default();
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        s
    }

    pub fn get_master_volume() -> Result<(f32, bool), String> {
        unsafe {
            let device = default_render_device()?;
            let endpoint: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioEndpointVolume error: {e}"))?;
            let vol = endpoint
                .GetMasterVolumeLevelScalar()
                .map_err(|e| format!("GetMasterVolumeLevelScalar error: {e}"))?;
            let muted = endpoint
                .GetMute()
                .map_err(|e| format!("GetMute error: {e}"))?
                .as_bool();
            Ok((vol.clamp(0.0, 1.0), muted))
        }
    }

    pub fn set_master_volume(volume: f32) -> Result<f32, String> {
        let clamped = volume.clamp(0.0, 1.0);
        unsafe {
            let device = default_render_device()?;
            let endpoint: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioEndpointVolume error: {e}"))?;
            endpoint
                .SetMasterVolumeLevelScalar(clamped, std::ptr::null())
                .map_err(|e| format!("SetMasterVolumeLevelScalar error: {e}"))?;
            Ok(clamped)
        }
    }

    pub fn toggle_master_mute() -> Result<VolumeChangeResult, String> {
        unsafe {
            let device = default_render_device()?;
            let endpoint: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioEndpointVolume error: {e}"))?;
            let current_mute = endpoint
                .GetMute()
                .map_err(|e| format!("GetMute error: {e}"))?
                .as_bool();
            let next_mute = !current_mute;
            endpoint
                .SetMute(next_mute, std::ptr::null())
                .map_err(|e| format!("SetMute error: {e}"))?;
            let vol = endpoint.GetMasterVolumeLevelScalar().unwrap_or(0.5);
            Ok(VolumeChangeResult {
                target_pid: None,
                volume: vol.clamp(0.0, 1.0),
                muted: next_mute,
            })
        }
    }

    pub fn get_mic_state() -> Result<(bool, f32), String> {
        unsafe {
            let device = default_capture_device()?;
            let endpoint: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate capture IAudioEndpointVolume error: {e}"))?;
            let muted = endpoint
                .GetMute()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if muted {
                return Ok((true, 0.0));
            }
            let level = device
                .Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                .ok()
                .and_then(|meter| meter.GetPeakValue().ok())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            Ok((false, level))
        }
    }

    pub fn toggle_mic_mute() -> Result<bool, String> {
        unsafe {
            let device = default_capture_device()?;
            let endpoint: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate capture IAudioEndpointVolume error: {e}"))?;
            let current_mute = endpoint
                .GetMute()
                .map_err(|e| format!("GetMute(mic) error: {e}"))?
                .as_bool();
            let next_mute = !current_mute;
            endpoint
                .SetMute(next_mute, std::ptr::null())
                .map_err(|e| format!("SetMute(mic) error: {e}"))?;
            Ok(next_mute)
        }
    }

    pub fn list_app_audio_sessions() -> Result<Vec<AppAudioSession>, String> {
        unsafe {
            let device = default_render_device()?;
            let manager: IAudioSessionManager2 = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioSessionManager2 error: {e}"))?;
            let enumerator = manager
                .GetSessionEnumerator()
                .map_err(|e| format!("GetSessionEnumerator error: {e}"))?;
            let count = enumerator
                .GetCount()
                .map_err(|e| format!("GetCount error: {e}"))?;

            let mut sessions = Vec::new();
            for i in 0..count {
                let Ok(ctrl) = enumerator.GetSession(i) else {
                    continue;
                };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let pid = ctrl2.GetProcessId().unwrap_or(0);
                if pid == 0 {
                    continue;
                }
                let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else {
                    continue;
                };
                let volume = simple.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                let muted = simple.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let is_active = ctrl2
                    .GetState()
                    .map(|s| s == AudioSessionStateActive)
                    .unwrap_or(false);
                let exe_path = resolve_process_exe_path(pid);
                let raw_name = ctrl2
                    .GetDisplayName()
                    .map(|p| pwstr_to_string_and_free(p))
                    .unwrap_or_default();
                let clean_raw = raw_name.trim();
                let display_name = if let Some(path) = exe_path.as_deref() {
                    friendly_name_from_exe(path)
                } else if !clean_raw.is_empty() && !clean_raw.starts_with('@') {
                    clean_raw.to_string()
                } else {
                    format!("App {pid}")
                };

                sessions.push(AppAudioSession {
                    pid,
                    display_name,
                    exe_path,
                    volume,
                    muted,
                    is_active,
                });
            }
            Ok(sessions)
        }
    }

    pub fn set_pid_volume(target_pid: u32, volume: f32) -> Result<f32, String> {
        let clamped = volume.clamp(0.0, 1.0);
        unsafe {
            let device = default_render_device()?;
            let manager: IAudioSessionManager2 = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioSessionManager2 error: {e}"))?;
            let enumerator = manager
                .GetSessionEnumerator()
                .map_err(|e| format!("GetSessionEnumerator error: {e}"))?;
            let count = enumerator
                .GetCount()
                .map_err(|e| format!("GetCount error: {e}"))?;

            let mut matched = false;
            for i in 0..count {
                let Ok(ctrl) = enumerator.GetSession(i) else {
                    continue;
                };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                if ctrl2.GetProcessId().unwrap_or(0) != target_pid {
                    continue;
                }
                if let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() {
                    let _ = simple.SetMasterVolume(clamped, std::ptr::null());
                    matched = true;
                }
            }
            if matched {
                Ok(clamped)
            } else {
                Err(format!("no audio session found for PID {target_pid}"))
            }
        }
    }

    pub fn adjust_pid_volume_scroll(
        target_pid: u32,
        wheel_steps: f32,
        step_size: f32,
    ) -> Result<VolumeChangeResult, String> {
        let sessions = list_app_audio_sessions()?;
        let session = sessions
            .into_iter()
            .find(|s| s.pid == target_pid)
            .ok_or_else(|| format!("no audio session found for PID {target_pid}"))?;
        let next = apply_scroll_volume_delta(session.volume, wheel_steps, step_size);
        let applied = set_pid_volume(target_pid, next)?;
        Ok(VolumeChangeResult {
            target_pid: Some(target_pid),
            volume: applied,
            muted: session.muted,
        })
    }

    pub fn toggle_pid_mute(target_pid: u32) -> Result<VolumeChangeResult, String> {
        unsafe {
            let device = default_render_device()?;
            let manager: IAudioSessionManager2 = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioSessionManager2 error: {e}"))?;
            let enumerator = manager
                .GetSessionEnumerator()
                .map_err(|e| format!("GetSessionEnumerator error: {e}"))?;
            let count = enumerator
                .GetCount()
                .map_err(|e| format!("GetCount error: {e}"))?;

            let mut result: Option<VolumeChangeResult> = None;
            for i in 0..count {
                let Ok(ctrl) = enumerator.GetSession(i) else {
                    continue;
                };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                if ctrl2.GetProcessId().unwrap_or(0) != target_pid {
                    continue;
                }
                if let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() {
                    let cur_mute = simple.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let next_mute = !cur_mute;
                    let _ = simple.SetMute(next_mute, std::ptr::null());
                    let vol = simple.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                    result = Some(VolumeChangeResult {
                        target_pid: Some(target_pid),
                        volume: vol,
                        muted: next_mute,
                    });
                }
            }
            result.ok_or_else(|| format!("no audio session found for PID {target_pid}"))
        }
    }

    /// Read `PKEY_Device_FriendlyName`, `PKEY_Device_DeviceDesc`, and
    /// `PKEY_DeviceInterface_FriendlyName` from an `IMMDevice` via raw COM vtable
    /// calls (`IMMDevice::OpenPropertyStore` slot 4, `IPropertyStore::GetValue` slot 5)
    /// so no extra `windows` Cargo feature is required.
    unsafe fn read_device_properties(
        dev: &IMMDevice,
    ) -> (Option<String>, Option<String>, Option<String>) {
        use windows::core::{GUID, HRESULT, PCWSTR};
        use windows::Win32::System::Com::STGM_READ;

        const VT_LPWSTR: u16 = 31;

        #[repr(C)]
        struct RawPropertyKey {
            fmtid: GUID,
            pid: u32,
        }

        #[repr(C)]
        struct RawPropVariant {
            vt: u16,
            reserved1: u16,
            reserved2: u16,
            reserved3: u16,
            ptr: *mut u16,
            _pad: usize,
        }

        #[link(name = "ole32")]
        extern "system" {
            fn PropVariantClear(pvar: *mut RawPropVariant) -> HRESULT;
        }

        // PKEY_Device_FriendlyName = {a45c254e-df1c-4efd-8020-67d146a850e0}, 14
        const PKEY_DEVICE_FRIENDLY_NAME: RawPropertyKey = RawPropertyKey {
            fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
            pid: 14,
        };
        // PKEY_Device_DeviceDesc = {a45c254e-df1c-4efd-8020-67d146a850e0}, 2
        const PKEY_DEVICE_DESC: RawPropertyKey = RawPropertyKey {
            fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
            pid: 2,
        };
        // PKEY_DeviceInterface_FriendlyName = {026e516e-b814-414b-83cd-856d6fef4822}, 2
        const PKEY_DEVICE_INTERFACE_FRIENDLY_NAME: RawPropertyKey = RawPropertyKey {
            fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822),
            pid: 2,
        };

        let dev_ptr = Interface::as_raw(dev);
        if dev_ptr.is_null() {
            return (None, None, None);
        }

        type OpenPropertyStoreFn =
            unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT;
        let dev_vtbl = *(dev_ptr as *const *const *const c_void);
        let open_prop_store: OpenPropertyStoreFn = std::mem::transmute(*dev_vtbl.add(4));

        let mut store_ptr: *mut c_void = std::ptr::null_mut();
        let hr = open_prop_store(dev_ptr, STGM_READ.0, &mut store_ptr);
        if hr.is_err() || store_ptr.is_null() {
            return (None, None, None);
        }
        let _store_guard = ComPtrGuard(store_ptr);

        type GetValueFn = unsafe extern "system" fn(
            *mut c_void,
            *const RawPropertyKey,
            *mut RawPropVariant,
        ) -> HRESULT;
        let store_vtbl = *(store_ptr as *const *const *const c_void);
        let get_value: GetValueFn = std::mem::transmute(*store_vtbl.add(5));

        let read_key = |key: &RawPropertyKey| -> Option<String> {
            let mut pv = RawPropVariant {
                vt: 0,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                ptr: std::ptr::null_mut(),
                _pad: 0,
            };
            let hr = get_value(store_ptr, key, &mut pv);
            if hr.is_err() {
                return None;
            }
            let val = if pv.vt == VT_LPWSTR && !pv.ptr.is_null() {
                PCWSTR(pv.ptr).to_string().ok()
            } else {
                None
            };
            let _ = PropVariantClear(&mut pv);
            val.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        };

        (
            read_key(&PKEY_DEVICE_FRIENDLY_NAME),
            read_key(&PKEY_DEVICE_DESC),
            read_key(&PKEY_DEVICE_INTERFACE_FRIENDLY_NAME),
        )
    }

    fn list_audio_devices_by_flow(
        flow: EDataFlow,
        fallback_prefix: &str,
    ) -> Result<Vec<AudioOutputDevice>, String> {
        unsafe {
            ensure_com();
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("MMDeviceEnumerator error: {e}"))?;

            let default_id = enumerator
                .GetDefaultAudioEndpoint(flow, eConsole)
                .ok()
                .and_then(|d| d.GetId().ok())
                .map(|p| pwstr_to_string_and_free(p))
                .unwrap_or_default();

            let collection = enumerator
                .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
                .map_err(|e| format!("EnumAudioEndpoints error: {e}"))?;
            let count = collection
                .GetCount()
                .map_err(|e| format!("GetCount error: {e}"))?;

            let mut devices = Vec::with_capacity(count as usize);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let id = dev
                    .GetId()
                    .map(|p| pwstr_to_string_and_free(p))
                    .unwrap_or_else(|_| format!("device-{i}"));
                let is_default = !default_id.is_empty() && id == default_id;
                let (friendly, desc, iface) = read_device_properties(&dev);
                let fallback = if is_default {
                    format!("Default {fallback_prefix} #{}", i + 1)
                } else {
                    format!("{fallback_prefix} #{}", i + 1)
                };
                let raw_name = friendly
                    .as_deref()
                    .or(desc.as_deref())
                    .or(iface.as_deref())
                    .unwrap_or(&fallback);
                let (name, detail) =
                    parse_audio_device_detail(raw_name, desc.as_deref(), iface.as_deref());
                devices.push(AudioOutputDevice {
                    id,
                    name,
                    detail,
                    is_default,
                });
            }
            devices.sort_by(|a, b| {
                b.is_default
                    .cmp(&a.is_default)
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            });
            Ok(devices)
        }
    }

    pub fn list_audio_output_devices() -> Result<Vec<AudioOutputDevice>, String> {
        list_audio_devices_by_flow(eRender, "Audio Output")
    }

    pub fn list_audio_input_devices() -> Result<Vec<AudioOutputDevice>, String> {
        list_audio_devices_by_flow(eCapture, "Microphone")
    }

    struct ComPtrGuard(*mut c_void);

    impl Drop for ComPtrGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
                    let vtbl = *(self.0 as *const *const *const c_void);
                    let release: ReleaseFn = std::mem::transmute(*vtbl.add(2));
                    let _ = release(self.0);
                }
            }
        }
    }

    pub fn set_default_audio_output(device_id: &str) -> Result<(), String> {
        use windows::core::{GUID, HRESULT, IUnknown, PCWSTR};
        use windows::Win32::Media::Audio::{eCommunications, eMultimedia, ERole};

        if device_id.trim().is_empty() {
            return Err("device_id is empty".to_string());
        }

        // CPolicyConfigClient CLSID: {870af99c-171d-4f9e-af0d-e63df40c2bc9}
        const CLSID_POLICY_CONFIG_CLIENT: GUID =
            GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
        // IPolicyConfig IID: {f8679f50-850a-41cf-9c72-430f290290c8}
        const IID_IPOLICY_CONFIG: GUID =
            GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

        unsafe {
            ensure_com();
            let unknown: IUnknown =
                CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
                    .map_err(|e| format!("CoCreateInstance(CPolicyConfigClient) failed: {e}"))?;

            let mut policy_ptr: *mut c_void = std::ptr::null_mut();
            let qi_hr = (Interface::vtable(&unknown).QueryInterface)(
                Interface::as_raw(&unknown),
                &IID_IPOLICY_CONFIG,
                &mut policy_ptr,
            );
            if qi_hr.is_err() || policy_ptr.is_null() {
                return Err(format!("QueryInterface(IPolicyConfig) failed: {qi_hr}"));
            }
            let _guard = ComPtrGuard(policy_ptr);

            type SetDefaultEndpointFn =
                unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;
            let vtbl = *(policy_ptr as *const *const *const c_void);
            let set_default_endpoint: SetDefaultEndpointFn = std::mem::transmute(*vtbl.add(13));

            let wide: Vec<u16> = device_id
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let pcwstr = PCWSTR(wide.as_ptr());

            for role in [eConsole, eMultimedia, eCommunications] {
                let hr = set_default_endpoint(policy_ptr, pcwstr, role);
                if hr.is_err() {
                    return Err(format!(
                        "SetDefaultEndpoint(role={}) failed: {hr}",
                        role.0
                    ));
                }
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn get_master_volume() -> Result<(f32, bool), String> {
        Ok((0.5, false))
    }

    pub fn set_master_volume(volume: f32) -> Result<f32, String> {
        Ok(volume.clamp(0.0, 1.0))
    }

    pub fn toggle_master_mute() -> Result<VolumeChangeResult, String> {
        Ok(VolumeChangeResult {
            target_pid: None,
            volume: 0.5,
            muted: true,
        })
    }

    pub fn list_app_audio_sessions() -> Result<Vec<AppAudioSession>, String> {
        Ok(Vec::new())
    }

    pub fn set_pid_volume(_pid: u32, volume: f32) -> Result<f32, String> {
        Ok(volume.clamp(0.0, 1.0))
    }

    pub fn adjust_pid_volume_scroll(
        pid: u32,
        wheel_steps: f32,
        step_size: f32,
    ) -> Result<VolumeChangeResult, String> {
        Ok(VolumeChangeResult {
            target_pid: Some(pid),
            volume: apply_scroll_volume_delta(0.5, wheel_steps, step_size),
            muted: false,
        })
    }

    pub fn toggle_pid_mute(pid: u32) -> Result<VolumeChangeResult, String> {
        Ok(VolumeChangeResult {
            target_pid: Some(pid),
            volume: 0.5,
            muted: true,
        })
    }

    pub fn list_audio_output_devices() -> Result<Vec<AudioOutputDevice>, String> {
        Ok(Vec::new())
    }

    pub fn list_audio_input_devices() -> Result<Vec<AudioOutputDevice>, String> {
        Ok(Vec::new())
    }

    pub fn set_default_audio_output(_device_id: &str) -> Result<(), String> {
        Err("Audio output switching is only supported on Windows".to_string())
    }

    pub fn get_mic_state() -> Result<(bool, f32), String> {
        Ok((false, 0.0))
    }

    pub fn toggle_mic_mute() -> Result<bool, String> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_volume_clamps_to_unit_interval() {
        assert!((apply_scroll_volume_delta(0.50, 1.0, 0.05) - 0.55).abs() < 1e-6);
        assert!((apply_scroll_volume_delta(0.50, -2.0, 0.05) - 0.40).abs() < 1e-6);
        assert_eq!(apply_scroll_volume_delta(0.98, 2.0, 0.05), 1.0);
        assert_eq!(apply_scroll_volume_delta(0.02, -2.0, 0.05), 0.0);
        assert!((apply_scroll_volume_delta(0.50, 1.0, -1.0) - 0.55).abs() < 1e-6);
    }

    #[test]
    fn format_volume_handles_muted_and_percentages() {
        assert_eq!(format_volume_percent(0.75, true), "Muted");
        assert_eq!(format_volume_percent(0.0, false), "0%");
        assert_eq!(format_volume_percent(0.646, false), "65%");
        assert_eq!(format_volume_percent(1.2, false), "100%");
    }

    #[test]
    fn parse_audio_device_detail_extracts_headphone_and_speaker_subtitles() {
        let (name, detail) =
            parse_audio_device_detail("Headphones (May)", Some("Headphones"), Some("May"));
        assert_eq!(name, "Headphones (May)");
        assert_eq!(detail.as_deref(), Some("May · Stereo"));

        let (name2, detail2) = parse_audio_device_detail(
            "Headset (May Hands-Free)",
            Some("Headset"),
            Some("May Hands-Free"),
        );
        assert_eq!(name2, "Headset (May Hands-Free)");
        assert_eq!(detail2.as_deref(), Some("May · Hands-Free"));

        let (name3, detail3) = parse_audio_device_detail(
            "Speakers (Realtek(R) Audio)",
            Some("Speakers"),
            Some("Realtek(R) Audio"),
        );
        assert_eq!(name3, "Speakers (Realtek(R) Audio)");
        assert_eq!(detail3.as_deref(), Some("Realtek(R) Audio"));
    }
}
