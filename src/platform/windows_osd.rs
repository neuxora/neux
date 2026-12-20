//! Hybrid Windows native Volume & Brightness OSD suppression + WASAPI direct volume control.
//!
//! 1. **Volume keys (`VK_VOLUME_UP/DOWN/MUTE`)**: intercepted in `input_hook.rs` when
//!    `should_suppress_volume_key(settings)` is true, adjusted directly via WASAPI
//!    (`IAudioEndpointVolume`) with a custom `NEUX_AUDIO_CTX` GUID so Windows never spawns
//!    its native volume flyout (0 ms flicker).
//! 2. **External volume changes (headset dials, mouse wheels, other apps)**: monitored via
//!    `IAudioEndpointVolumeCallback` (ignoring `NEUX_AUDIO_CTX` to prevent duplicates) so
//!    external volume changes still trigger Neux's Volume HUD and suppress any fallback OSD.
//! 3. **Brightness & fallback Windows OSD windows**: detected via `SetWinEventHook`
//!    (`EVENT_OBJECT_SHOW` / `EVENT_OBJECT_CREATE`) and hidden safely with `ShowWindow(SW_HIDE)`.
//!    Strictly matches only Win10 `NativeHWNDHost` -> `DirectUIHWND` and Win11
//!    `XamlExplorerHostIslandWindow` (`HardwareConfirmator` or small bottom-center flyout owned
//!    by `explorer.exe` / `ShellHost.exe`), never touching Start Menu, Quick Settings, or Alt+Tab.

use std::sync::Arc;
use crate::platform::events::{AppEvent, EventBus};
use crate::platform::system_hud::{hud_enabled, HudEventPayload};
use crate::services::store::{SettingsState, SettingsStore};

/// Normalized volume step fraction (`0.02`, `0.04`, or `0.05`) from `settings.hud.volume_step`.
pub fn volume_step_fraction(settings: &SettingsState) -> f32 {
    match settings.hud.volume_step {
        4 => 0.04,
        5 => 0.05,
        _ => 0.02,
    }
}

/// True when Neux should intercept hardware volume keys and control WASAPI directly.
pub fn should_suppress_volume_key(settings: &SettingsState) -> bool {
    settings.general.island_enabled && settings.hud.hide_windows_osd && settings.hud.volume
}

/// True when Neux should suppress the native Windows volume/brightness OSD window.
pub fn should_suppress_osd_window(settings: &SettingsState) -> bool {
    settings.general.island_enabled
        && settings.hud.hide_windows_osd
        && (settings.hud.volume || settings.hud.brightness)
}

/// Pure step computation for WASAPI scalar volume with clean 1% rounding and bound detection.
pub fn compute_next_volume(current: f32, delta: f32) -> (f32, Option<String>) {
    let cur = current.clamp(0.0, 1.0);
    let next = ((cur + delta).clamp(0.0, 1.0) * 100.0).round() / 100.0;
    let at_bound = if delta < 0.0 && next <= 0.005 {
        Some("min".to_string())
    } else if delta > 0.0 && next >= 0.995 {
        Some("max".to_string())
    } else {
        None
    };
    (next, at_bound)
}

/// Geometric fingerprint for an unnamed Windows 11 `XamlExplorerHostIslandWindow`
/// HardwareConfirmator flyout (small pill centered horizontally near the bottom of a monitor).
pub fn is_win11_osd_geometry(
    win_l: i32,
    win_t: i32,
    win_r: i32,
    win_b: i32,
    mon_l: i32,
    mon_t: i32,
    mon_r: i32,
    mon_b: i32,
) -> bool {
    let w = win_r - win_l;
    let h = win_b - win_t;
    let mw = mon_r - mon_l;
    let mh = mon_b - mon_t;
    if w <= 0 || h <= 0 || mw <= 0 || mh <= 0 {
        return false;
    }
    // Flyout is compact (typically ~200-300 logical px wide, ~48-72 logical px tall;
    // allow up to 3x DPI scaling -> max ~900x260 physical px, and strictly < 45% monitor width
    // and < 22% monitor height so Start Menu / Quick Settings / Alt+Tab never match).
    if w > (mw * 45) / 100 || h > (mh * 22) / 100 || h > 280 {
        return false;
    }
    // Horizontally centered on the monitor within 8% of monitor width.
    let win_cx = win_l + w / 2;
    let mon_cx = mon_l + mw / 2;
    let max_dx = (mw * 8) / 100 + 24;
    if (win_cx - mon_cx).abs() > max_dx {
        return false;
    }
    // Positioned in the lower third of the monitor (above the taskbar).
    win_t >= mon_t + (mh * 60) / 100
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows::core::{implement, w, GUID, PCWSTR};
    use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::Media::Audio::Endpoints::{
        IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    };
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, EnumWindows, FindWindowExW, GetClassNameW, GetMessageW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostThreadMessageW, ShowWindow,
        TranslateMessage, EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, MSG, OBJID_WINDOW, SW_HIDE,
        WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
    };

    /// Fixed context GUID stamped on WASAPI calls initiated by Neux so the callback ignores them.
    const NEUX_AUDIO_CTX: GUID = GUID::from_u128(0x7e4a_9b12_5c3d_4f01_a8b2_6e9d_1c4f_8021);

    static OSD_SETTINGS: OnceLock<Arc<SettingsStore>> = OnceLock::new();
    static OSD_ACTIVE: AtomicBool = AtomicBool::new(true);
    static OSD_THREAD_ID: OnceLock<u32> = OnceLock::new();

    /// Adjust system master volume via WASAPI by `delta` (e.g. +0.02 / -0.02), auto-unmuting
    /// on change like Windows, and return `(new_level, muted, at_bound)`.
    pub fn adjust_wasapi_volume(delta: f32) -> Option<(f32, bool, Option<String>)> {
        unsafe {
            let co_res = CoInitializeEx(None, COINIT_MULTITHREADED);
            let result = (|| -> windows::core::Result<(f32, bool, Option<String>)> {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
                let cur = endpoint.GetMasterVolumeLevelScalar()?;
                let muted = endpoint.GetMute()?.as_bool();
                let (next, at_bound) = compute_next_volume(cur, delta);
                if muted && delta != 0.0 {
                    let _ = endpoint.SetMute(false, &NEUX_AUDIO_CTX);
                }
                endpoint.SetMasterVolumeLevelScalar(next, &NEUX_AUDIO_CTX)?;
                Ok((next, false, at_bound))
            })();
            if co_res.is_ok() {
                CoUninitialize();
            }
            result.ok()
        }
    }

    /// Toggle system master mute via WASAPI and return `(current_level, new_muted)`.
    pub fn toggle_wasapi_mute() -> Option<(f32, bool)> {
        unsafe {
            let co_res = CoInitializeEx(None, COINIT_MULTITHREADED);
            let result = (|| -> windows::core::Result<(f32, bool)> {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
                let cur = endpoint.GetMasterVolumeLevelScalar()?.clamp(0.0, 1.0);
                let muted = endpoint.GetMute()?.as_bool();
                let next_muted = !muted;
                endpoint.SetMute(next_muted, &NEUX_AUDIO_CTX)?;
                Ok((cur, next_muted))
            })();
            if co_res.is_ok() {
                CoUninitialize();
            }
            result.ok()
        }
    }

    fn process_exe_lower(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(h);
            if !ok || len == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            full.rsplit('\\').next().map(|s| s.to_ascii_lowercase())
        }
    }

    unsafe fn is_windows_osd_hwnd(hwnd: HWND) -> bool {
        if hwnd.0.is_null() {
            return false;
        }
        let mut cls_buf = [0u16; 128];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf);
        if cls_len <= 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        let is_win10_host = cls == "NativeHWNDHost";
        let is_win11_island = cls == "XamlExplorerHostIslandWindow";
        if !is_win10_host && !is_win11_island {
            return false;
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        let Some(exe) = process_exe_lower(pid) else {
            return false;
        };
        if exe != "explorer.exe" && exe != "shellhost.exe" {
            return false;
        }

        if is_win10_host {
            // Windows 10 volume/brightness OSD always has a DirectUIHWND child.
            let child = FindWindowExW(hwnd, HWND::default(), w!("DirectUIHWND"), PCWSTR::null());
            return child.is_ok_and(|c| !c.0.is_null());
        }

        // Windows 11 HardwareConfirmator flyout.
        let mut title_buf = [0u16; 128];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };
        if title.contains("HardwareConfirmator") {
            return true;
        }
        if !title.is_empty() {
            return false;
        }

        // Unnamed XamlExplorerHostIslandWindow: check strict bottom-center small pill geometry
        // so Start Menu, Quick Settings, Search, and Alt+Tab are never matched.
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() {
            return false;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return false;
        }
        let mr = mi.rcMonitor;
        is_win11_osd_geometry(
            wr.left, wr.top, wr.right, wr.bottom, mr.left, mr.top, mr.right, mr.bottom,
        )
    }

    unsafe fn try_hide_osd_hwnd(hwnd: HWND) {
        if !OSD_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        let Some(store) = OSD_SETTINGS.get() else {
            return;
        };
        let settings = store.get();
        if !should_suppress_osd_window(&settings) {
            return;
        }
        if is_windows_osd_hwnd(hwnd) && IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }

    unsafe extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        _event: u32,
        hwnd: HWND,
        id_object: i32,
        _id_child: i32,
        _id_event_thread: u32,
        _dwms_event_time: u32,
    ) {
        if id_object != OBJID_WINDOW.0 {
            return;
        }
        try_hide_osd_hwnd(hwnd);
    }

    unsafe extern "system" fn enum_hide_cb(hwnd: HWND, _lparam: LPARAM) -> BOOL {
        try_hide_osd_hwnd(hwnd);
        BOOL(1)
    }

    /// Immediately scan top-level windows and hide any visible Windows volume/brightness OSD.
    pub fn suppress_windows_osd_now() {
        if !OSD_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        let Some(store) = OSD_SETTINGS.get() else {
            return;
        };
        if !should_suppress_osd_window(&store.get()) {
            return;
        }
        unsafe {
            let _ = EnumWindows(Some(enum_hide_cb), LPARAM(0));
        }
    }

    /// Spawn the `SetWinEventHook` background thread that hides Windows 10/11 volume & brightness OSDs.
    pub fn spawn_windows_osd_suppressor(settings_store: Arc<SettingsStore>) {
        let _ = OSD_SETTINGS.set(Arc::clone(&settings_store));
        OSD_ACTIVE.store(true, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("neux-osd-suppressor".to_string())
            .spawn(move || unsafe {
                let tid = windows::Win32::System::Threading::GetCurrentThreadId();
                let _ = OSD_THREAD_ID.set(tid);
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                let hook_show = SetWinEventHook(
                    EVENT_OBJECT_SHOW,
                    EVENT_OBJECT_SHOW,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let hook_create = SetWinEventHook(
                    EVENT_OBJECT_CREATE,
                    EVENT_OBJECT_CREATE,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if !hook_show.is_invalid() {
                    let _ = UnhookWinEvent(hook_show);
                }
                if !hook_create.is_invalid() {
                    let _ = UnhookWinEvent(hook_create);
                }
            })
            .ok();
    }

    /// Stop suppressing Windows OSD windows on clean Neux shutdown.
    pub fn shutdown_windows_osd_suppressor() {
        OSD_ACTIVE.store(false, Ordering::Relaxed);
        if let Some(&tid) = OSD_THREAD_ID.get() {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }

    // ---- WASAPI External Volume Callback (headset dials, mouse wheels, other apps) ----

    #[implement(IAudioEndpointVolumeCallback)]
    struct VolumeCallback {
        bus: EventBus,
        store: Arc<SettingsStore>,
        last: Mutex<(f32, bool, Instant)>,
    }

    impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
        fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
            if pnotify.is_null() {
                return Ok(());
            }
            let data = unsafe { &*pnotify };
            // Ignore changes originated by Neux itself (already emitted with 0ms latency).
            if data.guidEventContext == NEUX_AUDIO_CTX {
                return Ok(());
            }
            let level = data.fMasterVolume.clamp(0.0, 1.0);
            let muted = data.bMuted.as_bool();
            let now = Instant::now();
            if let Ok(mut guard) = self.last.lock() {
                let (prev_lvl, prev_muted, prev_at) = *guard;
                if (prev_lvl - level).abs() < 0.004
                    && prev_muted == muted
                    && now.duration_since(prev_at) < Duration::from_millis(80)
                {
                    return Ok(());
                }
                *guard = (level, muted, now);
            }
            let settings = self.store.get();
            if should_suppress_osd_window(&settings) {
                suppress_windows_osd_now();
            }
            if hud_enabled(&settings, "volume") {
                self.bus.emit(AppEvent::Hud(HudEventPayload {
                    kind: "volume".to_string(),
                    value: level,
                    muted: Some(muted),
                    active: None,
                    label: Some(format!("{}%", (level * 100.0).round() as u32)),
                    at_bound: None,
                }));
            }
            Ok(())
        }
    }

    /// Spawn a lightweight WASAPI `IAudioEndpointVolumeCallback` listener so external volume
    /// changes (headset wheels, mouse buttons, taskbar slider) also show Neux's Volume HUD.
    pub fn spawn_wasapi_volume_watcher(bus: EventBus, settings_store: Arc<SettingsStore>) {
        std::thread::Builder::new()
            .name("neux-wasapi-vol-watch".to_string())
            .spawn(move || unsafe {
                let co_res = CoInitializeEx(None, COINIT_MULTITHREADED);
                let mut bound_id: Option<String> = None;
                let mut bound_endpoint: Option<IAudioEndpointVolume> = None;
                let mut bound_cb: Option<IAudioEndpointVolumeCallback> = None;

                loop {
                    if !OSD_ACTIVE.load(Ordering::Relaxed) {
                        break;
                    }
                    // Periodically verify the default render device hasn't switched (e.g. headset plugged in).
                    if let Ok(enumerator) =
                        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    {
                        if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                            let dev_id = device
                                .GetId()
                                .ok()
                                .and_then(|p| p.to_string().ok());
                            if dev_id != bound_id {
                                if let (Some(ep), Some(cb)) = (bound_endpoint.take(), bound_cb.take()) {
                                    let _ = ep.UnregisterControlChangeNotify(&cb);
                                }
                                if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                                    let init_lvl = ep.GetMasterVolumeLevelScalar().unwrap_or(0.5);
                                    let init_mute = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                                    let cb: IAudioEndpointVolumeCallback = VolumeCallback {
                                        bus: bus.clone(),
                                        store: Arc::clone(&settings_store),
                                        last: Mutex::new((init_lvl, init_mute, Instant::now())),
                                    }
                                    .into();
                                    if ep.RegisterControlChangeNotify(&cb).is_ok() {
                                        bound_endpoint = Some(ep);
                                        bound_cb = Some(cb);
                                        bound_id = dev_id;
                                    }
                                }
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_secs(3));
                }

                if let (Some(ep), Some(cb)) = (bound_endpoint.take(), bound_cb.take()) {
                    let _ = ep.UnregisterControlChangeNotify(&cb);
                }
                if co_res.is_ok() {
                    CoUninitialize();
                }
            })
            .ok();
    }
}

#[cfg(windows)]
pub use win_impl::{
    adjust_wasapi_volume, shutdown_windows_osd_suppressor, spawn_wasapi_volume_watcher,
    spawn_windows_osd_suppressor, suppress_windows_osd_now, toggle_wasapi_mute,
};

#[cfg(not(windows))]
pub fn adjust_wasapi_volume(_delta: f32) -> Option<(f32, bool, Option<String>)> {
    None
}
#[cfg(not(windows))]
pub fn toggle_wasapi_mute() -> Option<(f32, bool)> {
    None
}
#[cfg(not(windows))]
pub fn suppress_windows_osd_now() {}
#[cfg(not(windows))]
pub fn spawn_windows_osd_suppressor(_settings_store: Arc<SettingsStore>) {}
#[cfg(not(windows))]
pub fn shutdown_windows_osd_suppressor() {}
#[cfg(not(windows))]
pub fn spawn_wasapi_volume_watcher(_bus: EventBus, _settings_store: Arc<SettingsStore>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppression_respects_notch_and_hud_gates() {
        let mut s = SettingsState::default();
        assert!(should_suppress_volume_key(&s));
        assert!(should_suppress_osd_window(&s));

        // Disabling the toggle stops all suppression.
        s.hud.hide_windows_osd = false;
        assert!(!should_suppress_volume_key(&s));
        assert!(!should_suppress_osd_window(&s));

        // Disabling the Notch stops all suppression so user never loses feedback.
        s.hud.hide_windows_osd = true;
        s.general.island_enabled = false;
        assert!(!should_suppress_volume_key(&s));
        assert!(!should_suppress_osd_window(&s));

        // Disabling volume HUD stops volume interception, but brightness HUD keeps window suppression.
        s.general.island_enabled = true;
        s.hud.volume = false;
        assert!(!should_suppress_volume_key(&s));
        assert!(should_suppress_osd_window(&s));

        // Disabling both volume and brightness HUDs stops window suppression too.
        s.hud.brightness = false;
        assert!(!should_suppress_osd_window(&s));
    }

    #[test]
    fn volume_step_and_next_volume_clamping() {
        let mut s = SettingsState::default();
        assert!((volume_step_fraction(&s) - 0.02).abs() < 1e-6);
        s.hud.volume_step = 4;
        assert!((volume_step_fraction(&s) - 0.04).abs() < 1e-6);
        s.hud.volume_step = 5;
        assert!((volume_step_fraction(&s) - 0.05).abs() < 1e-6);
        s.hud.volume_step = 99;
        assert!((volume_step_fraction(&s) - 0.02).abs() < 1e-6);

        let (v, b) = compute_next_volume(0.50, 0.02);
        assert!((v - 0.52).abs() < 1e-6 && b.is_none());

        let (v_max, b_max) = compute_next_volume(0.99, 0.05);
        assert!((v_max - 1.0).abs() < 1e-6 && b_max.as_deref() == Some("max"));

        let (v_min, b_min) = compute_next_volume(0.01, -0.02);
        assert!((v_min - 0.0).abs() < 1e-6 && b_min.as_deref() == Some("min"));
    }

    #[test]
    fn win11_osd_geometry_matches_flyout_only() {
        // 1920x1080 monitor: bottom-center 260x64 flyout matches.
        assert!(is_win11_osd_geometry(830, 920, 1090, 984, 0, 0, 1920, 1080));
        // Quick Settings (right-aligned, tall): rejected.
        assert!(!is_win11_osd_geometry(1500, 480, 1900, 1020, 0, 0, 1920, 1080));
        // Start Menu (centered, large): rejected.
        assert!(!is_win11_osd_geometry(640, 320, 1280, 1020, 0, 0, 1920, 1080));
        // Top-center notch-like window: rejected.
        assert!(!is_win11_osd_geometry(830, 0, 1090, 48, 0, 0, 1920, 1080));
    }
}
