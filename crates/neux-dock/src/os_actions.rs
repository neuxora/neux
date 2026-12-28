//! Real Win32 OS action executors and local game library scanner for Neux Dock.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::widgets::MediaControlCmd;

/// Minimum interval between detached PowerShell brightness commands while dragging a slider.
const BRIGHTNESS_MIN_INTERVAL: Duration = Duration::from_millis(180);

static LAST_BRIGHTNESS_SET: Mutex<Option<Instant>> = Mutex::new(None);

/// Send a global hardware media control key event via Win32 `SendInput`.
pub fn send_media_control(cmd: MediaControlCmd) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
        };
        let vk = match cmd {
            MediaControlCmd::PlayPause => VK_MEDIA_PLAY_PAUSE.0,
            MediaControlCmd::Next => VK_MEDIA_NEXT_TRACK.0,
            MediaControlCmd::Previous => VK_MEDIA_PREV_TRACK.0,
            MediaControlCmd::SeekRatio(_) => return,
        };
        send_vk_tap(vk);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Send `VK_MEDIA_STOP` via Win32 `SendInput`.
pub fn send_media_stop() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_MEDIA_STOP;
        send_vk_tap(VK_MEDIA_STOP.0);
    }
}

/// Copy UTF-8 text to the Windows clipboard as `CF_UNICODETEXT`.
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        const CF_UNICODETEXT: u32 = 13;
        const GMEM_MOVEABLE: u32 = 0x0002;

        extern "system" {
            fn OpenClipboard(hwnd_new_owner: isize) -> i32;
            fn EmptyClipboard() -> i32;
            fn SetClipboardData(u_format: u32, h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
            fn CloseClipboard() -> i32;
            fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut core::ffi::c_void;
            fn GlobalLock(h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
            fn GlobalUnlock(h_mem: *mut core::ffi::c_void) -> i32;
            fn GlobalFree(h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
        }

        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * std::mem::size_of::<u16>();

        unsafe {
            if OpenClipboard(0) == 0 {
                return Err("OpenClipboard failed".to_string());
            }
            if EmptyClipboard() == 0 {
                CloseClipboard();
                return Err("EmptyClipboard failed".to_string());
            }
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                CloseClipboard();
                return Err("GlobalAlloc failed".to_string());
            }
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                return Err("GlobalLock failed".to_string());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);

            let res = SetClipboardData(CF_UNICODETEXT, hmem);
            CloseClipboard();
            if res.is_null() {
                GlobalFree(hmem);
                return Err("SetClipboardData failed".to_string());
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Ok(())
    }
}

/// Text on the Windows clipboard, if it holds any.
pub fn clipboard_text() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;

        OpenClipboard(None).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
            let mem = HGLOBAL(handle.0);
            let ptr = GlobalLock(mem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let wide = std::slice::from_raw_parts(ptr, GlobalSize(mem) / 2);
            let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
            let text = String::from_utf16_lossy(&wide[..end]);
            let _ = GlobalUnlock(mem);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
    #[cfg(not(windows))]
    None
}

/// Target radio kind for native WinRT radio toggling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadioTarget {
    Wifi,
    Bluetooth,
}

/// Snapshot of Windows Explorer's real Virtual Desktops from the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDesktopsSnapshot {
    pub names: Vec<String>,
    pub active_index: usize,
}

impl Default for VirtualDesktopsSnapshot {
    fn default() -> Self {
        Self {
            names: vec!["Desktop 1".to_string()],
            active_index: 0,
        }
    }
}

/// Read the real Windows Virtual Desktop list and active desktop index from Explorer's registry.
pub fn list_virtual_desktops() -> VirtualDesktopsSnapshot {
    #[cfg(windows)]
    {
        const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
        let Some(ids) = reg_binary_hkcu(ROOT, "VirtualDesktopIDs") else {
            return VirtualDesktopsSnapshot::default();
        };
        let count = ids.len() / 16;
        if count == 0 {
            return VirtualDesktopsSnapshot::default();
        }
        let current = reg_binary_hkcu(ROOT, "CurrentVirtualDesktop");
        let mut active_index = 0usize;
        let mut names = Vec::with_capacity(count);
        for i in 0..count {
            let chunk = &ids[i * 16..(i + 1) * 16];
            if let Some(cur) = &current {
                if cur.len() == 16 && cur.as_slice() == chunk {
                    active_index = i;
                }
            }
            let guid = format_guid_key(chunk);
            let sub = format!(r"{ROOT}\Desktops\{guid}");
            let name = reg_string_hkcu(&sub, "Name")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Desktop {}", i + 1));
            names.push(name);
        }
        VirtualDesktopsSnapshot {
            names,
            active_index,
        }
    }
    #[cfg(not(windows))]
    {
        VirtualDesktopsSnapshot::default()
    }
}

/// Switch Windows Virtual Desktop left (`delta < 0`) or right (`delta > 0`) via `Win + Ctrl + Left/Right`.
pub fn switch_virtual_desktop(delta: i32) {
    if delta == 0 {
        return;
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            VK_LCONTROL, VK_LEFT, VK_LWIN, VK_RIGHT,
        };
        let arrow = if delta > 0 { VK_RIGHT.0 } else { VK_LEFT.0 };
        let steps = delta.unsigned_abs().min(8);
        std::thread::spawn(move || {
            for i in 0..steps {
                send_vk_chord(&[VK_LWIN.0, VK_LCONTROL.0, arrow]);
                if i + 1 < steps {
                    std::thread::sleep(Duration::from_millis(110));
                }
            }
        });
    }
}

/// Create a new Windows Virtual Desktop via `Win + Ctrl + D`.
pub fn create_virtual_desktop() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_D, VK_LCONTROL, VK_LWIN};
        std::thread::spawn(move || {
            send_vk_chord(&[VK_LWIN.0, VK_LCONTROL.0, VK_D.0]);
        });
    }
}

/// Query real Wi-Fi and Bluetooth radio states via WinRT `Windows::Devices::Radios::Radio`.
pub fn query_radio_states() -> (Option<bool>, Option<bool>) {
    #[cfg(windows)]
    {
        use windows::Devices::Radios::{Radio, RadioKind, RadioState};
        let Ok(op) = Radio::GetRadiosAsync() else {
            return (None, None);
        };
        let Ok(radios) = op.get() else {
            return (None, None);
        };
        let mut wifi = None;
        let mut bt = None;
        for radio in radios {
            let Ok(kind) = radio.Kind() else { continue };
            let Ok(state) = radio.State() else { continue };
            let is_on = state == RadioState::On;
            if kind == RadioKind::WiFi {
                wifi = Some(is_on);
            } else if kind == RadioKind::Bluetooth {
                bt = Some(is_on);
            }
        }
        (wifi, bt)
    }
    #[cfg(not(windows))]
    {
        (None, None)
    }
}

/// Toggle Wi-Fi or Bluetooth radio natively in-place via WinRT `Windows::Devices::Radios::Radio`
/// without opening Windows Settings.
pub fn set_radio_enabled_async(target: RadioTarget, enabled: bool) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            use windows::Devices::Radios::{Radio, RadioKind, RadioState};
            let Ok(op) = Radio::GetRadiosAsync() else {
                return;
            };
            let Ok(radios) = op.get() else {
                return;
            };
            let want_kind = match target {
                RadioTarget::Wifi => RadioKind::WiFi,
                RadioTarget::Bluetooth => RadioKind::Bluetooth,
            };
            let want_state = if enabled {
                RadioState::On
            } else {
                RadioState::Off
            };
            for radio in radios {
                if radio.Kind().ok() == Some(want_kind) {
                    if let Ok(set_op) = radio.SetStateAsync(want_state) {
                        let _ = set_op.get();
                    }
                }
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (target, enabled);
    }
}

/// Enable or disable Caffeine keep-awake via `SetThreadExecutionState`.
pub fn set_caffeine(enabled: bool) {
    #[cfg(windows)]
    {
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

        extern "system" {
            fn SetThreadExecutionState(es_flags: u32) -> u32;
        }

        let flags = if enabled {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        unsafe {
            SetThreadExecutionState(flags);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
    }
}

/// Open a Windows Settings URI (`ms-settings:...`) or shell target via `ShellExecuteW`.
pub fn open_ms_settings(uri: &str) {
    #[cfg(windows)]
    {
        use windows::core::{w, HSTRING};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let target = HSTRING::from(uri);
        unsafe {
            ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = uri;
    }
}

/// Discovered Wi-Fi network entry for the Control Center Wi-Fi picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WifiNetworkInfo {
    pub ssid: String,
    pub signal_percent: u8,
    pub secured: bool,
    pub connected: bool,
    pub saved: bool,
}

/// Complete Wi-Fi scan snapshot, including Windows 11 24H2 Location permission fallback status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WifiScanResult {
    pub connected_ssid: Option<String>,
    pub networks: Vec<WifiNetworkInfo>,
    pub location_permission_required: bool,
}

/// Paired or nearby Bluetooth device entry for the Control Center Bluetooth picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BluetoothDeviceInfo {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    pub device_type: String,
    #[serde(default)]
    pub battery_percent: Option<u8>,
}

/// Windows Power Plan scheme selector for Control Center.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize)]
pub enum PowerPlanKind {
    PowerSaver,
    #[default]
    Balanced,
    Performance,
}

impl PowerPlanKind {
    pub const ALL: [Self; 3] = [Self::PowerSaver, Self::Balanced, Self::Performance];

    pub const fn label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Saver",
            Self::Balanced => "Balanced",
            Self::Performance => "Perf",
        }
    }

    pub const fn full_label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Power Saver",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
        }
    }

    pub const fn windows_guid(self) -> &'static str {
        match self {
            Self::PowerSaver => "a1841308-3541-4fab-bc81-f71556f20b4a",
            Self::Balanced => "381b4222-f694-41f0-9685-ff5bb260df2e",
            Self::Performance => "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        }
    }
}

/// Parse the stdout of `powercfg /getactivescheme` into a [`PowerPlanKind`].
pub fn parse_power_plan_output(output: &str) -> PowerPlanKind {
    let lower = output.to_ascii_lowercase();
    if lower.contains("a1841308-3541-4fab-bc81-f71556f20b4a")
        || lower.contains("power saver")
    {
        PowerPlanKind::PowerSaver
    } else if lower.contains("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")
        || lower.contains("e9a42b02-d5df-448d-aa00-03f14749eb61")
        || lower.contains("high performance")
        || lower.contains("ultimate performance")
    {
        PowerPlanKind::Performance
    } else {
        PowerPlanKind::Balanced
    }
}

/// Query the active Windows Power Plan via `powercfg /getactivescheme`.
pub fn query_power_plan() -> PowerPlanKind {
    #[cfg(windows)]
    {
        run_hidden_command_stdout("powercfg", &["/getactivescheme"])
            .map(|out| parse_power_plan_output(&out))
            .unwrap_or(PowerPlanKind::Balanced)
    }
    #[cfg(not(windows))]
    {
        PowerPlanKind::Balanced
    }
}

/// Switch the active Windows Power Plan asynchronously via `powercfg /setactive <GUID>`.
pub fn set_power_plan_async(plan: PowerPlanKind) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            let _ = run_hidden_command_stdout("powercfg", &["/setactive", plan.windows_guid()]);
        });
    }
    #[cfg(not(windows))]
    {
        let _ = plan;
    }
}

/// Empty the Windows Recycle Bin asynchronously without confirmation dialog or sound.
pub fn empty_recycle_bin_async() {
    #[cfg(windows)]
    {
        std::thread::spawn(|| {
            use windows::core::PCWSTR;
            use windows::Win32::UI::Shell::{
                SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
            };
            unsafe {
                let _ = SHEmptyRecycleBinW(
                    None,
                    PCWSTR::null(),
                    SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                );
            }
        });
    }
}

#[cfg(windows)]
fn run_hidden_command_stdout(program: &str, args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Parse `netsh wlan show networks mode=bssid`, `show interfaces`, and `show profiles` outputs
/// into a deduplicated, sorted list of Wi-Fi networks.
///
/// On Windows 11 24H2+, when Windows Location Services are off, `netsh wlan show networks` and
/// `show interfaces` return a location-permission error while `show profiles` still works.
/// In that case we fall back cleanly to `fallback_connected_ssid` + saved profiles and flag
/// `location_permission_required = true` so Control Center can offer a 1-click Location Settings link.
pub fn parse_netsh_wifi_networks(
    networks_out: &str,
    interfaces_out: &str,
    profiles_out: &str,
    fallback_connected_ssid: Option<&str>,
) -> WifiScanResult {
    use std::collections::{BTreeMap, HashSet};

    let net_lower = networks_out.to_ascii_lowercase();
    let iface_lower = interfaces_out.to_ascii_lowercase();
    let location_permission_required = net_lower.contains("privacy-location")
        || net_lower.contains("location permission")
        || iface_lower.contains("privacy-location")
        || iface_lower.contains("location permission");

    // 1. Saved profiles from `netsh wlan show profiles` (preserve Windows priority order)
    let mut saved_order: Vec<String> = Vec::new();
    let mut saved_profiles: HashSet<String> = HashSet::new();
    for line in profiles_out.lines() {
        if let Some((left, v)) = line.split_once(':') {
            let name = v.trim();
            if !name.is_empty()
                && !name.eq_ignore_ascii_case("<None>")
                && left.to_ascii_lowercase().contains("profile")
                && saved_profiles.insert(name.to_string())
            {
                saved_order.push(name.to_string());
            }
        }
    }

    // 2. Currently connected SSID from `netsh wlan show interfaces`
    let mut connected_ssid: Option<String> = None;
    let mut iface_connected = false;
    for line in interfaces_out.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "state" {
                iface_connected = val.eq_ignore_ascii_case("connected");
            } else if key == "ssid" && !val.is_empty() && iface_connected {
                connected_ssid = Some(val.to_string());
                break;
            }
        }
    }

    // Fallback connected SSID (e.g. from Get-NetConnectionProfile on Windows 11 24H2 when Location is off).
    // Windows sometimes suffixes connection profile names like "maruhitam 3"; match to the real saved profile if present.
    if connected_ssid.is_none() {
        if let Some(raw) = fallback_connected_ssid.map(str::trim).filter(|s| !s.is_empty()) {
            let matched = saved_order
                .iter()
                .find(|p| p.eq_ignore_ascii_case(raw))
                .or_else(|| {
                    // Strip trailing " <digits>" suffix added by Windows Network List Manager
                    let stripped = raw
                        .rsplit_once(' ')
                        .filter(|(_, num)| num.chars().all(|c| c.is_ascii_digit()))
                        .map(|(base, _)| base.trim())
                        .unwrap_or(raw);
                    saved_order.iter().find(|p| p.eq_ignore_ascii_case(stripped))
                });
            connected_ssid = Some(matched.cloned().unwrap_or_else(|| raw.to_string()));
        }
    }

    // 3. Visible networks from `netsh wlan show networks mode=bssid`
    let mut by_ssid: BTreeMap<String, WifiNetworkInfo> = BTreeMap::new();
    let mut cur_ssid: Option<String> = None;

    for line in networks_out.lines() {
        let trimmed = line.trim();
        let Some((k, v)) = trimmed.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();

        if key.starts_with("ssid ") && !key.starts_with("bssid") {
            let ssid = val.to_string();
            if ssid.is_empty() {
                cur_ssid = None;
            } else {
                let is_connected = connected_ssid
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&ssid));
                let is_saved = saved_profiles.contains(&ssid) || is_connected;
                by_ssid.entry(ssid.clone()).or_insert(WifiNetworkInfo {
                    ssid: ssid.clone(),
                    signal_percent: 0,
                    secured: true,
                    connected: is_connected,
                    saved: is_saved,
                });
                cur_ssid = Some(ssid);
            }
        } else if key == "authentication" {
            let secured = !val.eq_ignore_ascii_case("open");
            if let Some(ssid) = &cur_ssid {
                if let Some(entry) = by_ssid.get_mut(ssid) {
                    entry.secured = secured;
                }
            }
        } else if key == "signal" {
            if let Some(pct) = val.trim_end_matches('%').trim().parse::<u8>().ok() {
                if let Some(ssid) = &cur_ssid {
                    if let Some(entry) = by_ssid.get_mut(ssid) {
                        entry.signal_percent = entry.signal_percent.max(pct.min(100));
                    }
                }
            }
        }
    }

    // Fallback: if live scan returned nothing (e.g. Windows 11 24H2 Location Services off),
    // populate with saved Wi-Fi profiles so users can still connect/switch with 1 click.
    if by_ssid.is_empty() {
        for ssid in &saved_order {
            let is_connected = connected_ssid
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case(ssid));
            by_ssid.entry(ssid.clone()).or_insert(WifiNetworkInfo {
                ssid: ssid.clone(),
                signal_percent: 0,
                secured: true,
                connected: is_connected,
                saved: true,
            });
        }
    }

    // Ensure connected SSID appears even if beacon scan missed it transiently
    if let Some(ref c_ssid) = connected_ssid {
        by_ssid.entry(c_ssid.clone()).or_insert(WifiNetworkInfo {
            ssid: c_ssid.clone(),
            signal_percent: if location_permission_required { 0 } else { 100 },
            secured: true,
            connected: true,
            saved: true,
        });
    }

    let mut list: Vec<WifiNetworkInfo> = by_ssid.into_values().collect();
    if location_permission_required {
        // Keep Windows' saved-profile recency order (connected first)
        let order_idx = |ssid: &str| {
            saved_order
                .iter()
                .position(|p| p.eq_ignore_ascii_case(ssid))
                .unwrap_or(usize::MAX)
        };
        list.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| order_idx(&a.ssid).cmp(&order_idx(&b.ssid)))
        });
    } else {
        list.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| b.saved.cmp(&a.saved))
                .then_with(|| b.signal_percent.cmp(&a.signal_percent))
                .then_with(|| a.ssid.to_ascii_lowercase().cmp(&b.ssid.to_ascii_lowercase()))
        });
    }

    WifiScanResult {
        connected_ssid,
        networks: list,
        location_permission_required,
    }
}

#[cfg(windows)]
fn query_active_wifi_connection_profile() -> Option<String> {
    let script = r#"(Get-NetConnectionProfile -ErrorAction SilentlyContinue | Where-Object { $_.InterfaceAlias -like 'Wi-Fi*' -or $_.InterfaceAlias -like 'WLAN*' } | Select-Object -First 1 -ExpandProperty Name)"#;
    run_hidden_command_stdout(
        "powershell.exe",
        &["-NoProfile", "-WindowStyle", "Hidden", "-Command", script],
    )
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

/// Enumerate visible Wi-Fi networks, connected SSID, and saved profile status via `netsh wlan`,
/// with automatic Windows 11 24H2 fallback to `Get-NetConnectionProfile` + saved profiles when
/// Windows Location Services are disabled.
pub fn list_wifi_networks() -> WifiScanResult {
    #[cfg(windows)]
    {
        let networks = run_hidden_command_stdout("netsh", &["wlan", "show", "networks", "mode=bssid"])
            .unwrap_or_default();
        let interfaces =
            run_hidden_command_stdout("netsh", &["wlan", "show", "interfaces"]).unwrap_or_default();
        let profiles =
            run_hidden_command_stdout("netsh", &["wlan", "show", "profiles"]).unwrap_or_default();
        let needs_fallback = interfaces.to_ascii_lowercase().contains("location permission")
            || interfaces.to_ascii_lowercase().contains("privacy-location");
        let fallback_ssid = if needs_fallback {
            query_active_wifi_connection_profile()
        } else {
            None
        };
        parse_netsh_wifi_networks(&networks, &interfaces, &profiles, fallback_ssid.as_deref())
    }
    #[cfg(not(windows))]
    {
        WifiScanResult::default()
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Connect to a Wi-Fi network asynchronously. When `password` is `Some`, creates a WPA2-PSK
/// user profile temporarily and imports it before connecting.
pub fn connect_wifi_network_async(ssid: String, password: Option<String>) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            if let Some(pw) = password.filter(|p| !p.is_empty()) {
                let ssid_xml = xml_escape(&ssid);
                let pw_xml = xml_escape(&pw);
                let profile_xml = format!(
                    r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{ssid_xml}</name>
  <SSIDConfig>
    <SSID>
      <name>{ssid_xml}</name>
    </SSID>
  </SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>auto</connectionMode>
  <MSM>
    <security>
      <authEncryption>
        <authentication>WPA2PSK</authentication>
        <encryption>AES</encryption>
        <useOneX>false</useOneX>
      </authEncryption>
      <sharedKey>
        <keyType>passPhrase</keyType>
        <protected>false</protected>
        <keyMaterial>{pw_xml}</keyMaterial>
      </sharedKey>
    </security>
  </MSM>
</WLANProfile>"#
                );
                let tmp_path = std::env::temp_dir().join(format!(
                    "neux-wifi-{}.xml",
                    std::process::id()
                ));
                if fs::write(&tmp_path, profile_xml).is_ok() {
                    let arg = format!("filename={}", tmp_path.to_string_lossy());
                    let _ = run_hidden_command_stdout(
                        "netsh",
                        &["wlan", "add", "profile", &arg, "user=current"],
                    );
                    let _ = fs::remove_file(&tmp_path);
                }
            }
            let name_arg = format!("name={ssid}");
            let _ = run_hidden_command_stdout("netsh", &["wlan", "connect", &name_arg]);
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (ssid, password);
    }
}

/// Disconnect from the current Wi-Fi network asynchronously.
pub fn disconnect_wifi_async() {
    #[cfg(windows)]
    {
        std::thread::spawn(|| {
            let _ = run_hidden_command_stdout("netsh", &["wlan", "disconnect"]);
        });
    }
}

/// Parse a single tab-delimited Bluetooth PnP query line (`InstanceId\tFriendlyName\tConnected\tBatteryPct`).
pub fn parse_bluetooth_device_line(line: &str) -> Option<BluetoothDeviceInfo> {
    let parts: Vec<&str> = line.split('\t').collect();
    if parts.len() < 3 {
        return None;
    }
    let id = parts[0].trim().to_string();
    let name = parts[1].trim().to_string();
    let connected = parts[2].trim() == "1";
    let battery_percent = parts
        .get(3)
        .and_then(|s| s.trim().parse::<u8>().ok())
        .filter(|&b| b <= 100);
    if name.is_empty() {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let device_type = if lower.contains("head")
        || lower.contains("bud")
        || lower.contains("pod")
        || lower.contains("ear")
        || lower.contains("speaker")
        || lower.contains("audio")
    {
        "Audio"
    } else if lower.contains("mouse")
        || lower.contains("mx master")
        || lower.contains("mx anywhere")
        || lower.contains("trackpad")
    {
        "Mouse"
    } else if lower.contains("keyb") {
        "Keyboard"
    } else if lower.contains("controller")
        || lower.contains("xbox")
        || lower.contains("dualsense")
    {
        "Controller"
    } else {
        "Device"
    }
    .to_string();

    Some(BluetoothDeviceInfo {
        id,
        name,
        connected,
        paired: true,
        device_type,
        battery_percent,
    })
}

/// Enumerate paired Bluetooth devices, their live connection status, and battery percentage
/// (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2`) via PowerShell PnP query.
pub fn list_bluetooth_devices() -> Vec<BluetoothDeviceInfo> {
    #[cfg(windows)]
    {
        let script = r#"
$devs = Get-PnpDevice -Class Bluetooth -ErrorAction SilentlyContinue | Where-Object {
    $_.FriendlyName -and
    ($_.InstanceId -like 'BTHENUM\DEV_*' -or $_.InstanceId -like 'BTHLE\DEV_*')
}
foreach ($d in $devs) {
    $conn = ($d.Status -eq 'OK')
    $prop = Get-PnpDeviceProperty -InstanceId $d.InstanceId -KeyName '{83DA6326-97A6-4088-9453-A1923F573B29} 15' -ErrorAction SilentlyContinue
    if ($prop -and $prop.Data -ne $null) { $conn = [bool]$prop.Data }
    $bat = Get-PnpDeviceProperty -InstanceId $d.InstanceId -KeyName '{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2' -ErrorAction SilentlyContinue
    $batVal = ''
    if ($bat -and $bat.Data -ne $null) { $batVal = [string]$bat.Data }
    Write-Output ("{0}`t{1}`t{2}`t{3}" -f $d.InstanceId, $d.FriendlyName, $(if ($conn) { '1' } else { '0' }), $batVal)
}
"#;
        let out = run_hidden_command_stdout(
            "powershell.exe",
            &["-NoProfile", "-WindowStyle", "Hidden", "-Command", script],
        )
        .unwrap_or_default();

        let mut seen = std::collections::HashSet::new();
        let mut list = Vec::new();
        for line in out.lines() {
            let Some(dev) = parse_bluetooth_device_line(line) else {
                continue;
            };
            if !seen.insert(dev.name.to_ascii_lowercase()) {
                continue;
            }
            list.push(dev);
        }
        list.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        list
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Trigger a connect/disconnect or device toggle for a paired Bluetooth device.
/// Falls back to opening `ms-settings:bluetooth` if Windows requires user confirmation.
pub fn toggle_bluetooth_device_async(device_id: String, connect: bool) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            if device_id.is_empty() {
                open_ms_settings("ms-settings:bluetooth");
                return;
            }
            let escaped = device_id.replace('\'', "''");
            let cmd = if connect {
                format!("Enable-PnpDevice -InstanceId '{escaped}' -Confirm:$false -ErrorAction SilentlyContinue")
            } else {
                format!("Disable-PnpDevice -InstanceId '{escaped}' -Confirm:$false -ErrorAction SilentlyContinue")
            };
            let res = run_hidden_command_stdout(
                "powershell.exe",
                &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &cmd],
            );
            // If non-elevated PnP toggle couldn't change the connection, open Windows Bluetooth settings
            // so the user is never left stuck.
            if res.is_none() {
                open_ms_settings("ms-settings:bluetooth");
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (device_id, connect);
    }
}

#[cfg(windows)]
const NIGHT_LIGHT_REG_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";

/// Read whether Windows Night Light is currently enabled from the CloudStore registry state blob.
pub fn query_night_light_enabled() -> bool {
    #[cfg(windows)]
    {
        let Some(data) = reg_binary_hkcu(NIGHT_LIGHT_REG_KEY, "Data") else {
            return false;
        };
        data.len() > 18 && data[18] == 0x15
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Toggle Windows Night Light natively by updating the CloudStore state blob in HKCU.
pub fn set_night_light_async(enabled: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::REG_BINARY;
        std::thread::spawn(move || {
            let Some(mut data) = reg_binary_hkcu(NIGHT_LIGHT_REG_KEY, "Data") else {
                open_ms_settings("ms-settings:nightlight");
                return;
            };
            if data.len() < 25 {
                open_ms_settings("ms-settings:nightlight");
                return;
            }
            let currently_on = data[18] == 0x15;
            if currently_on == enabled {
                return;
            }
            if enabled {
                // Insert 0x10 0x00 at byte 23 and set state byte [18] = 0x15
                data[18] = 0x15;
                data.insert(23, 0x10);
                data.insert(24, 0x00);
            } else {
                // Remove 2 bytes at [23..25] and set state byte [18] = 0x13
                data[18] = 0x13;
                if data.len() > 24 {
                    data.drain(23..25);
                }
            }
            // Increment header timestamp bytes [10..15] so Windows applies the change immediately
            for b in data.iter_mut().skip(10).take(5) {
                if *b < 0xFF {
                    *b += 1;
                    break;
                }
            }
            let _ = reg_set_hkcu(NIGHT_LIGHT_REG_KEY, "Data", REG_BINARY, &data);
        });
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
    }
}

/// Switch Windows and its apps between the dark and the light theme.
pub fn set_dark_mode_async(dark: bool) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        use windows::core::w;
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Registry::REG_DWORD;
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
        };
        const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        let light = u32::from(!dark).to_le_bytes();
        for value in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
            let _ = reg_set_hkcu(KEY, value, REG_DWORD, &light);
        }
        // Open windows repaint once they hear about it.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                200,
                None,
            );
        }
    });
    #[cfg(not(windows))]
    let _ = dark;
}

#[cfg(windows)]
fn reg_set_hkcu(
    subkey: &str,
    value: &str,
    kind: windows::Win32::System::Registry::REG_VALUE_TYPE,
    data: &[u8],
) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };

    let sub_u16: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_u16: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = HKEY::default();
    let open = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_u16.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open.is_err() {
        return false;
    }
    let set = unsafe { RegSetValueExW(hkey, PCWSTR(val_u16.as_ptr()), 0, kind, Some(data)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    set.is_ok()
}

/// Read Windows Airplane Mode state from `HKLM\SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState`.
pub fn query_airplane_mode_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};

        let sub_u16: Vec<u16> = r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let st = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(sub_u16.as_ptr()),
                PCWSTR::null(),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut val as *mut u32 as *mut core::ffi::c_void),
                Some(&mut size),
            )
        };
        st.is_ok() && val == 1
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Toggle Airplane Mode by switching Wi-Fi and Bluetooth radios off/on together.
pub fn set_airplane_mode_async(enabled: bool) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            use windows::Devices::Radios::{Radio, RadioKind, RadioState};
            let Ok(op) = Radio::GetRadiosAsync() else {
                open_ms_settings("ms-settings:network-airplanemode");
                return;
            };
            let Ok(radios) = op.get() else {
                open_ms_settings("ms-settings:network-airplanemode");
                return;
            };
            let want = if enabled { RadioState::Off } else { RadioState::On };
            let mut changed = false;
            for radio in radios {
                if let Ok(kind) = radio.Kind() {
                    if kind == RadioKind::WiFi || kind == RadioKind::Bluetooth {
                        if let Ok(set_op) = radio.SetStateAsync(want) {
                            let _ = set_op.get();
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                open_ms_settings("ms-settings:network-airplanemode");
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
    }
}

/// Query Windows Mobile Hotspot state via WinRT `NetworkOperatorTetheringManager`.
pub fn query_hotspot_enabled() -> bool {
    #[cfg(windows)]
    {
        let script = r#"
[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime] | Out-Null
[Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime] | Out-Null
$p = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile()
if ($p) {
    $m = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager]::CreateFromConnectionProfile($p)
    Write-Output $m.TetheringOperationalState
}
"#;
        let out = run_hidden_command_stdout(
            "powershell.exe",
            &["-NoProfile", "-WindowStyle", "Hidden", "-Command", script],
        )
        .unwrap_or_default();
        out.trim().eq_ignore_ascii_case("On")
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Toggle Windows Mobile Hotspot asynchronously via WinRT `NetworkOperatorTetheringManager`.
pub fn set_hotspot_async(enabled: bool) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            let method = if enabled {
                "StartTetheringAsync"
            } else {
                "StopTetheringAsync"
            };
            let script = format!(
                r#"
[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime] | Out-Null
[Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime] | Out-Null
$p = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile()
if ($p) {{
    $m = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager]::CreateFromConnectionProfile($p)
    $op = $m.{method}()
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($op.Status -eq 0 -and $sw.ElapsedMilliseconds -lt 6000) {{ Start-Sleep -Milliseconds 100 }}
}}
"#
            );
            let _ = run_hidden_command_stdout(
                "powershell.exe",
                &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script],
            );
        });
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
    }
}

/// Read current monitor brightness (`0..=100`) from DDC/CI external monitors.
pub fn get_display_brightness() -> Option<u8> {
    #[cfg(windows)]
    {
        ddc_get_primary_brightness()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Set display brightness (`0..=100`) asynchronously using native DDC/CI (`dxva2.dll`) for
/// external desktop monitors first, falling back to WMI for internal laptop panels.
/// Rate-limited to prevent DDC/CI bus saturation while dragging a slider.
pub fn set_display_brightness_async(pct_0_to_100: u8) {
    let pct = pct_0_to_100.min(100);
    if !should_run_brightness_update(Instant::now()) {
        return;
    }
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            if ddc_set_all_monitors_brightness(pct) {
                return;
            }
            // Fallback for internal laptop panels that do not expose DDC/CI
            use std::os::windows::process::CommandExt;
            use std::process::{Command, Stdio};

            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let script = format!(
                "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods).WmiSetBrightness(1, {pct})"
            );
            let _ = Command::new("powershell.exe")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        });
    }
    #[cfg(not(windows))]
    {
        let _ = pct;
    }
}

#[cfg(windows)]
static DDC_BUS_LOCK: Mutex<()> = Mutex::new(());

#[cfg(windows)]
fn enum_hmonitors() -> Vec<windows::Win32::Graphics::Gdi::HMONITOR> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

    unsafe extern "system" fn cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<HMONITOR>);
        list.push(hmon);
        BOOL(1)
    }

    let mut list: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(cb),
            LPARAM(&mut list as *mut Vec<HMONITOR> as isize),
        );
    }
    list
}

#[cfg(windows)]
fn ddc_get_primary_brightness() -> Option<u8> {
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    };

    let _guard = DDC_BUS_LOCK.lock().ok()?;
    for hmon in enum_hmonitors() {
        let mut count = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_err()
            || count == 0
        {
            continue;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons) }.is_err() {
            continue;
        }
        let mut result = None;
        for m in &mons {
            let (mut min_b, mut cur_b, mut max_b) = (0u32, 0u32, 0u32);
            if unsafe { GetMonitorBrightness(m.hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) }
                != 0
                && max_b > min_b
            {
                let pct = ((cur_b.saturating_sub(min_b) * 100) / (max_b - min_b)).min(100) as u8;
                result = Some(pct);
                break;
            }
        }
        unsafe {
            let _ = DestroyPhysicalMonitors(&mons);
        }
        if result.is_some() {
            return result;
        }
    }
    None
}

#[cfg(windows)]
fn ddc_set_all_monitors_brightness(pct: u8) -> bool {
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
    };

    let Ok(_guard) = DDC_BUS_LOCK.lock() else {
        return false;
    };
    let mut any_ok = false;
    for hmon in enum_hmonitors() {
        let mut count = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_err()
            || count == 0
        {
            continue;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons) }.is_err() {
            continue;
        }
        for m in &mons {
            let (mut min_b, mut cur_b, mut max_b) = (0u32, 0u32, 100u32);
            let got = unsafe {
                GetMonitorBrightness(m.hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b)
            };
            let target = if got != 0 && max_b > min_b {
                min_b + ((max_b - min_b) * pct as u32 + 50) / 100
            } else {
                pct as u32
            };
            if unsafe { SetMonitorBrightness(m.hPhysicalMonitor, target) } != 0 {
                any_ok = true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        unsafe {
            let _ = DestroyPhysicalMonitors(&mons);
        }
    }
    any_ok
}

#[cfg(windows)]
fn reg_binary_hkcu(subkey: &str, value: &str) -> Option<Vec<u8>> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};

    let sub_u16: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_u16: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size = 0u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_u16.as_ptr()),
            PCWSTR(val_u16.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
    };
    if st.is_err() || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let st2 = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_u16.as_ptr()),
            PCWSTR(val_u16.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st2.is_err() {
        return None;
    }
    buf.truncate(size as usize);
    Some(buf)
}

#[cfg(windows)]
fn reg_string_hkcu(subkey: &str, value: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    let sub_u16: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_u16: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size = 0u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_u16.as_ptr()),
            PCWSTR(val_u16.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if st.is_err() || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize + 1) / 2];
    let st2 = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_u16.as_ptr()),
            PCWSTR(val_u16.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st2.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(windows)]
fn format_guid_key(b: &[u8]) -> String {
    let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let d2 = u16::from_le_bytes([b[4], b[5]]);
    let d3 = u16::from_le_bytes([b[6], b[7]]);
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        d1, d2, d3, b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn should_run_brightness_update(now: Instant) -> bool {
    let Ok(mut guard) = LAST_BRIGHTNESS_SET.lock() else {
        return true;
    };
    if let Some(prev) = *guard {
        if now.duration_since(prev) < BRIGHTNESS_MIN_INTERVAL {
            return false;
        }
    }
    *guard = Some(now);
    true
}

/// Discovered local game entry with resolved launch target, install directory, executable, and icon/artwork path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedGame {
    pub id: String,
    pub title: String,
    pub launch_target: String,
    pub install_path: Option<PathBuf>,
    pub executable: Option<PathBuf>,
    pub icon_path: Option<PathBuf>,
}

/// Detected default Windows file manager (custom/Rust file manager or Windows Explorer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultFileManager {
    pub name: String,
    pub exe_path: String,
    pub process_stem: String,
}

impl Default for DefaultFileManager {
    fn default() -> Self {
        Self {
            name: "File Explorer".to_string(),
            exe_path: r"C:\Windows\explorer.exe".to_string(),
            process_stem: "explorer".to_string(),
        }
    }
}

/// Detect whether the user has configured a custom/Rust default file manager (such as
/// Files, Spacedrive, OneCommander, Directory Opus, Q-Dir, or RustFile) in the Windows
/// registry before falling back to `C:\Windows\explorer.exe`.
pub fn detect_default_file_manager() -> DefaultFileManager {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER};

        let candidates = [
            (
                HKEY_CURRENT_USER,
                r"Software\Classes\Folder\shell\open\command",
            ),
            (
                HKEY_CURRENT_USER,
                r"Software\Classes\Directory\shell\open\command",
            ),
            (HKEY_CLASSES_ROOT, r"Folder\shell\open\command"),
        ];

        for (root, subkey) in candidates {
            if let Some(cmd) = reg_string_default(root, subkey) {
                if let Some(fm) = parse_file_manager_command(&cmd) {
                    if fm.process_stem != "explorer" {
                        return fm;
                    }
                }
            }
        }
    }

    DefaultFileManager::default()
}

/// Parse a Windows shell `open\command` string into a [`DefaultFileManager`].
pub fn parse_file_manager_command(command: &str) -> Option<DefaultFileManager> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }

    let raw_exe = if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        &rest[..end]
    } else {
        let lower = trimmed.to_ascii_lowercase();
        if let Some(idx) = lower.find(".exe") {
            &trimmed[..idx + 4]
        } else {
            trimmed.split_whitespace().next()?
        }
    };

    let expanded = expand_common_env_vars(raw_exe.trim());
    if expanded.is_empty() {
        return None;
    }

    let path = Path::new(&expanded);
    let stem_raw = path.file_stem()?.to_str()?.trim();
    if stem_raw.is_empty() {
        return None;
    }
    let process_stem = stem_raw.to_ascii_lowercase();
    if matches!(
        process_stem.as_str(),
        "rundll32" | "cmd" | "powershell" | "pwsh" | "conhost"
    ) {
        return None;
    }

    let name = match process_stem.as_str() {
        "explorer" => "File Explorer".to_string(),
        "files" | "files.app" => "Files".to_string(),
        "spacedrive" => "Spacedrive".to_string(),
        "onecommander" => "OneCommander".to_string(),
        "dopus" | "dopusrt" => "Directory Opus".to_string(),
        "q-dir" | "qdir" => "Q-Dir".to_string(),
        "rustfile" => "RustFile".to_string(),
        "totalcmd" | "totalcmd64" => "Total Commander".to_string(),
        "xyplorer" => "XYplorer".to_string(),
        "freecommander" => "FreeCommander".to_string(),
        "tablacus" | "te64" | "te32" => "Tablacus Explorer".to_string(),
        _ => stem_raw.to_string(),
    };

    Some(DefaultFileManager {
        name,
        exe_path: expanded,
        process_stem,
    })
}

fn expand_common_env_vars(input: &str) -> String {
    let mut out = input.to_string();
    let pairs = [
        ("%SystemRoot%", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())),
        ("%SYSTEMROOT%", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())),
        ("%WINDIR%", std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())),
        ("%windir%", std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())),
        ("%LOCALAPPDATA%", std::env::var("LOCALAPPDATA").unwrap_or_default()),
        ("%ProgramFiles%", std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())),
        ("%ProgramFiles(x86)%", std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into())),
    ];
    for (needle, val) in pairs {
        if !val.is_empty() && out.contains(needle) {
            out = out.replace(needle, &val);
        }
    }
    out
}

#[cfg(windows)]
fn reg_string_default(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegGetValueW, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    };

    let sub_u16: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let mut size = 0u32;
    let st = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub_u16.as_ptr()),
            PCWSTR::null(),
            flags,
            None,
            None,
            Some(&mut size),
        )
    };
    if st.is_err() || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize + 1) / 2];
    let st2 = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub_u16.as_ptr()),
            PCWSTR::null(),
            flags,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st2.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]);
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Open a native Win32 file picker dialog filtered to images and animated GIFs.
pub fn pick_image_or_gif_file() -> Option<String> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct OpenFileNameW {
            l_struct_size: u32,
            hwnd_owner: isize,
            h_instance: isize,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: isize,
            lpfn_hook: isize,
            lp_template_name: *const u16,
            pv_reserved: *mut core::ffi::c_void,
            dw_reserved: u32,
            flags_ex: u32,
        }

        #[link(name = "comdlg32")]
        extern "system" {
            fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
        }

        const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
        const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
        const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

        let filter: Vec<u16> =
            "Images & GIFs (*.png;*.jpg;*.jpeg;*.gif;*.webp)\0*.png;*.jpg;*.jpeg;*.gif;*.webp\0All Files (*.*)\0*.*\0\0"
                .encode_utf16()
                .collect();
        let title: Vec<u16> = "Choose Photo or GIF\0".encode_utf16().collect();
        let mut file_buf = vec![0u16; 1024];

        let mut ofn = OpenFileNameW {
            l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: 0,
            h_instance: 0,
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title.as_ptr(),
            flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: 0,
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            return None;
        }
        let end = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        let selected = String::from_utf16_lossy(&file_buf[..end]);
        if selected.trim().is_empty() {
            None
        } else {
            Some(selected)
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Scan local Steam and Epic Games manifests and return [`ScannedGame`] entries with resolved icons/executables.
pub fn scan_installed_games() -> Vec<ScannedGame> {
    let mut steam_dirs: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps"),
        PathBuf::from(r"C:\Program Files\Steam\steamapps"),
        PathBuf::from(r"D:\SteamLibrary\steamapps"),
        PathBuf::from(r"E:\SteamLibrary\steamapps"),
    ];

    // Discover additional Steam library folders from libraryfolders.vdf if present.
    let vdf_path = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf");
    if let Ok(content) = fs::read_to_string(&vdf_path) {
        for lib_path in parse_steam_library_folders(&content) {
            let apps = lib_path.join("steamapps");
            if !steam_dirs.contains(&apps) {
                steam_dirs.push(apps);
            }
        }
    }

    let epic_dirs = vec![PathBuf::from(
        r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests",
    )];

    let steam_refs: Vec<&Path> = steam_dirs.iter().map(PathBuf::as_path).collect();
    let epic_refs: Vec<&Path> = epic_dirs.iter().map(PathBuf::as_path).collect();
    scan_games_in_dirs(&steam_refs, &epic_refs)
}

/// Scan explicit Steam `steamapps` and Epic `Manifests` directories into deduplicated [`ScannedGame`] entries.
pub fn scan_games_in_dirs(steam_dirs: &[&Path], epic_dirs: &[&Path]) -> Vec<ScannedGame> {
    let mut out: Vec<ScannedGame> = Vec::new();
    let mut push_unique = |game: ScannedGame| {
        if !out.iter().any(|existing| existing.id == game.id) {
            out.push(game);
        }
    };

    for dir in steam_dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_acf = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("appmanifest_") && n.ends_with(".acf"));
                if !is_acf {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(&path) {
                    if let Some((appid, title, installdir)) = parse_steam_acf_info(&content) {
                        // Skip Steamworks Common Redistributables.
                        if appid == "228980" {
                            continue;
                        }
                        let install_path =
                            installdir.map(|d| dir.join("common").join(d));
                        let (icon_path, executable) = resolve_steam_game_media(
                            dir,
                            &appid,
                            install_path.as_deref(),
                        );
                        push_unique(ScannedGame {
                            id: format!("steam_{appid}"),
                            title,
                            launch_target: format!("steam://rungameid/{appid}"),
                            install_path,
                            executable,
                            icon_path,
                        });
                    }
                }
            }
        }
    }

    for dir in epic_dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("item") {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(&path) {
                    if let Some(game) = parse_epic_item(&content) {
                        push_unique(game);
                    }
                }
            }
        }
    }

    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    out
}

/// Resolve a Steam game's `(icon_path, largest_exe)` by checking Steam `librarycache` artwork,
/// `steam/games/*.ico`, and the largest non-uninstaller `.exe` inside `<steamapps>/common/<installdir>`.
pub fn resolve_steam_game_media(
    steamapps_dir: &Path,
    appid: &str,
    install_dir: Option<&Path>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let largest_exe = install_dir.and_then(find_largest_game_exe);

    let mut steam_roots: Vec<PathBuf> = Vec::new();
    if let Some(parent) = steamapps_dir.parent() {
        steam_roots.push(parent.to_path_buf());
    }
    for default_root in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let p = PathBuf::from(default_root);
        if !steam_roots.contains(&p) {
            steam_roots.push(p);
        }
    }

    let mut artwork: Option<PathBuf> = None;
    'roots: for root in &steam_roots {
        let libcache = root.join("appcache").join("librarycache");
        for candidate in [
            libcache.join(format!("{appid}_icon.jpg")),
            libcache.join(format!("{appid}_header.jpg")),
            libcache.join(format!("{appid}_library_600x900.jpg")),
        ] {
            if candidate.is_file() {
                artwork = Some(candidate);
                break 'roots;
            }
        }

        let steam_games_dir = root.join("steam").join("games");
        let direct_ico = steam_games_dir.join(format!("{appid}.ico"));
        if direct_ico.is_file() {
            artwork = Some(direct_ico);
            break 'roots;
        }
        if let Ok(entries) = fs::read_dir(&steam_games_dir) {
            let prefix = format!("{appid}_");
            for entry in entries.flatten() {
                let p = entry.path();
                let matches = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| {
                        let low = n.to_ascii_lowercase();
                        low.ends_with(".ico") && low.starts_with(&prefix)
                    });
                if matches && p.is_file() {
                    artwork = Some(p);
                    break 'roots;
                }
            }
        }
    }

    let icon_path = artwork.or_else(|| largest_exe.clone());
    (icon_path, largest_exe)
}

/// Find the largest non-uninstaller `.exe` inside `install_dir` up to depth `<= 2`.
pub fn find_largest_game_exe(install_dir: &Path) -> Option<PathBuf> {
    if !install_dir.is_dir() {
        return None;
    }
    let mut best: Option<(u64, PathBuf)> = None;
    scan_exe_recursive(install_dir, 0, &mut best);
    best.map(|(_, p)| p)
}

fn scan_exe_recursive(dir: &Path, depth: usize, best: &mut Option<(u64, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < 2 {
                scan_exe_recursive(&path, depth + 1, best);
            }
            continue;
        }
        let is_exe = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if !is_exe {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_skipped_game_exe(fname) {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if best.as_ref().is_none_or(|(best_sz, _)| size > *best_sz) {
            *best = Some((size, path));
        }
    }
}

fn is_skipped_game_exe(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.starts_with("unins")
        || lower.starts_with("crash")
        || lower.starts_with("vc_redist")
        || lower.starts_with("vcredist")
        || lower.starts_with("dxsetup")
        || lower.starts_with("unitycrashhandler")
}

fn parse_steam_library_folders(content: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("\"path\"") {
            let rest = rest.trim();
            if let Some(stripped) = rest.strip_prefix('"') {
                if let Some(end) = stripped.find('"') {
                    let raw = stripped[..end].replace("\\\\", "\\");
                    if !raw.is_empty() {
                        paths.push(PathBuf::from(raw));
                    }
                }
            }
        }
    }
    paths
}

fn parse_steam_acf_info(content: &str) -> Option<(String, String, Option<String>)> {
    let appid = extract_vdf_value(content, "appid")?;
    let name = extract_vdf_value(content, "name")?;
    let installdir = extract_vdf_value(content, "installdir");
    Some((appid, name, installdir))
}

fn extract_vdf_value(content: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&needle) {
            let rest = rest.trim();
            if let Some(stripped) = rest.strip_prefix('"') {
                if let Some(end) = stripped.find('"') {
                    return Some(stripped[..end].to_string());
                }
            }
        }
    }
    None
}

fn parse_epic_item(content: &str) -> Option<ScannedGame> {
    let value: serde_json::Value = serde_json::from_str(content).ok()?;
    let title = value.get("DisplayName")?.as_str()?.to_string();
    let app_name = value.get("AppName")?.as_str()?;
    let launch_target =
        format!("com.epicgames.launcher://apps/{app_name}?action=launch&silent=true");
    let install_path = value
        .get("InstallLocation")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let executable = value
        .get("LaunchExecutable")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .and_then(|exe| install_path.as_ref().map(|dir| dir.join(exe)));
    let icon_path = executable
        .clone()
        .filter(|p| p.is_file())
        .or_else(|| install_path.as_deref().and_then(find_largest_game_exe))
        .or_else(|| executable.clone());

    Some(ScannedGame {
        id: format!("epic_{app_name}"),
        title,
        launch_target,
        install_path,
        executable,
        icon_path,
    })
}

#[cfg(windows)]
fn send_vk_tap(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        VIRTUAL_KEY,
    };

    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];

    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn send_vk_chord(vks: &[u16]) {
    hold_vk_chord(vks, Duration::ZERO);
}

/// Press the keys in order, wait, and release them in reverse. Blocks for `hold`: some programs
/// miss a global shortcut that is over at once.
#[cfg(windows)]
pub fn hold_vk_chord(vks: &[u16], hold: Duration) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_LEFT, VK_LWIN,
        VK_RIGHT, VK_RWIN,
    };

    let is_extended = |vk: u16| -> bool {
        vk == VK_LWIN.0 || vk == VK_RWIN.0 || vk == VK_LEFT.0 || vk == VK_RIGHT.0
    };

    let send = |inputs: &[INPUT]| unsafe {
        let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    };
    let mut inputs = Vec::with_capacity(vks.len() * 2);
    for &vk in vks {
        let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
        let flags = if is_extended(vk) {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    if !hold.is_zero() {
        send(&inputs);
        inputs.clear();
        std::thread::sleep(hold);
    }
    for &vk in vks.iter().rev() {
        let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
        let mut flags = KEYEVENTF_KEYUP;
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    send(&inputs);
}

/// Local fixed storage drive usage snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveUsage {
    pub letter: String,
    pub used_gb: f32,
    pub total_gb: f32,
    pub used_pct: f32,
}

/// Aggregated memory usage for a running process executable.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessMemInfo {
    pub name: String,
    pub pid: u32,
    pub ram_mb: f32,
    pub exe_path: Option<String>,
}

/// Enumerate fixed local Windows drives (`C:\`, `D:\`, ...) sorted by drive letter.
pub fn list_storage_drives() -> Vec<DriveUsage> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
        };

        const DRIVE_FIXED_TYPE: u32 = 3;
        const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;

        let mask = unsafe { GetLogicalDrives() };
        let mut drives = Vec::new();
        for i in 0..26u8 {
            if (mask & (1u32 << i)) == 0 {
                continue;
            }
            let letter = format!("{}:\\", (b'A' + i) as char);
            let wide: Vec<u16> = letter.encode_utf16().chain(std::iter::once(0)).collect();
            let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
            if dtype != DRIVE_FIXED_TYPE {
                continue;
            }
            let mut free_avail: u64 = 0;
            let mut total_bytes: u64 = 0;
            let mut total_free: u64 = 0;
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    PCWSTR(wide.as_ptr()),
                    Some(&mut free_avail),
                    Some(&mut total_bytes),
                    Some(&mut total_free),
                )
            }
            .is_ok();
            if !ok || total_bytes == 0 {
                continue;
            }
            let total_gb = (total_bytes as f64 / BYTES_PER_GIB) as f32;
            if !total_gb.is_finite() || total_gb < 0.1 {
                continue;
            }
            let used_bytes = total_bytes.saturating_sub(total_free);
            let used_gb = (used_bytes as f64 / BYTES_PER_GIB) as f32;
            let used_pct = ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32;
            drives.push(DriveUsage {
                letter,
                used_gb,
                total_gb,
                used_pct,
            });
        }
        drives.sort_by(|a, b| a.letter.cmp(&b.letter));
        drives
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Enumerate running processes, aggregate working-set RAM by executable name,
/// and return the top `limit` processes sorted by RAM MB descending.
pub fn list_top_memory_processes(limit: usize) -> Vec<ProcessMemInfo> {
    if limit == 0 {
        return Vec::new();
    }
    #[cfg(windows)]
    {
        use std::collections::HashMap;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::core::PWSTR;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
        };

        const BYTES_PER_MIB: f32 = 1024.0 * 1024.0;

        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };

        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        // Keyed by lowercase exe name -> (display_name, lead_pid, lead_pid_ram_mb, total_ram_mb)
        let mut by_name: HashMap<String, (String, u32, f32, f32)> = HashMap::new();

        let mut has_entry = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
        while has_entry {
            let pid = pe.th32ProcessID;
            if pid != 0 {
                let name_end = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..name_end]);
                if !name.is_empty() {
                    let hproc = unsafe {
                        OpenProcess(
                            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                            false,
                            pid,
                        )
                        .or_else(|_| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid))
                    };
                    if let Ok(hproc) = hproc {
                        let mut pmc = PROCESS_MEMORY_COUNTERS::default();
                        let ok = unsafe {
                            K32GetProcessMemoryInfo(
                                hproc,
                                &mut pmc,
                                std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                            )
                        }
                        .as_bool();
                        unsafe {
                            let _ = CloseHandle(hproc);
                        }
                        if ok {
                            let mb = pmc.WorkingSetSize as f32 / BYTES_PER_MIB;
                            let key = name.to_ascii_lowercase();
                            by_name
                                .entry(key)
                                .and_modify(|e| {
                                    e.3 += mb;
                                    if mb > e.2 {
                                        e.1 = pid;
                                        e.2 = mb;
                                    }
                                })
                                .or_insert((name, pid, mb, mb));
                        }
                    }
                }
            }
            has_entry = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
        }

        unsafe {
            let _ = CloseHandle(snap);
        }

        let mut list: Vec<ProcessMemInfo> = by_name
            .into_values()
            .filter(|(_, _, _, total_mb)| *total_mb > 0.1)
            .map(|(name, pid, _, ram_mb)| ProcessMemInfo {
                name,
                pid,
                ram_mb,
                exe_path: None,
            })
            .collect();
        list.sort_by(|a, b| {
            b.ram_mb
                .partial_cmp(&a.ram_mb)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.name.cmp(&b.name))
        });
        list.truncate(limit);
        for proc_info in &mut list {
            if let Ok(hproc) =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, proc_info.pid) }
            {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                let ok = unsafe {
                    QueryFullProcessImageNameW(
                        hproc,
                        PROCESS_NAME_FORMAT(0),
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                }
                .is_ok();
                unsafe {
                    let _ = CloseHandle(hproc);
                }
                if ok && len > 0 {
                    proc_info.exe_path =
                        Some(String::from_utf16_lossy(&buf[..len as usize]));
                }
            }
        }
        list
    }
    #[cfg(not(windows))]
    {
        let _ = limit;
        Vec::new()
    }
}

/// Safely trim working sets for the current process and accessible user-session processes
/// without requiring elevation. Returns the count of processes successfully trimmed.
pub fn clear_ram_working_sets() -> usize {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetCurrentProcessId, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
        };

        let mut trimmed = 0usize;
        let current_pid = unsafe { GetCurrentProcessId() };
        if unsafe { K32EmptyWorkingSet(GetCurrentProcess()) }.as_bool() {
            trimmed += 1;
        }

        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return trimmed;
        };

        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut has_entry = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
        while has_entry {
            let pid = pe.th32ProcessID;
            if pid != 0 && pid != current_pid {
                if let Ok(hproc) = unsafe {
                    OpenProcess(
                        PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                        false,
                        pid,
                    )
                } {
                    if unsafe { K32EmptyWorkingSet(hproc) }.as_bool() {
                        trimmed += 1;
                    }
                    unsafe {
                        let _ = CloseHandle(hproc);
                    }
                }
            }
            has_entry = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
        }

        unsafe {
            let _ = CloseHandle(snap);
        }
        trimmed
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Force-terminate a process by PID (or by executable filename fallback when PID is unknown).
pub fn end_task_process(pid: Option<u32>, exe_path: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        if let Some(p) = pid.filter(|&v| v > 0) {
            if let Ok(status) = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &p.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
            {
                if status.success() {
                    return true;
                }
            }
        }
        if let Some(name) = Path::new(exe_path).file_name().and_then(|n| n.to_str()) {
            if !name.is_empty() {
                if let Ok(status) = std::process::Command::new("taskkill")
                    .args(["/F", "/IM", name])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                {
                    return status.success();
                }
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, exe_path);
        false
    }
}

/// Reveal `exe_path` inside Windows File Explorer (`explorer.exe /select,"<path>"`).
pub fn open_file_location(exe_path: &str) -> bool {
    #[cfg(windows)]
    {
        let trimmed = exe_path.trim();
        if trimmed.is_empty() {
            return false;
        }
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{trimmed}"))
            .spawn()
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        false
    }
}

/// Launch an executable elevated via Win32 `ShellExecuteW(..., "runas", ...)`.
pub fn run_as_administrator(exe_path: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let trimmed = exe_path.trim();
        if trimmed.is_empty() {
            return false;
        }
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let h = ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            h.0 as isize > 32
        }
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_steam_acf_and_epic_item_manifests_with_icons_and_skips_redistributables() {
        let root = std::env::temp_dir().join(format!("neux_os_actions_games_{}", std::process::id()));
        let steam = root.join("steamapps");
        let epic = root.join("epic");
        let libcache = root.join("appcache").join("librarycache");
        let cp_dir = steam.join("common").join("Cyberpunk 2077").join("bin");
        let hk_dir = steam.join("common").join("Hollow Knight");
        let epic_install = root.join("EpicGames").join("AW2");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&steam).expect("create steam dir");
        fs::create_dir_all(&epic).expect("create epic dir");
        fs::create_dir_all(&libcache).expect("create libcache");
        fs::create_dir_all(&cp_dir).expect("create cp dir");
        fs::create_dir_all(&hk_dir).expect("create hk dir");
        fs::create_dir_all(&epic_install).expect("create epic install");

        // Steam game #1: has librarycache icon AND an exe
        let cp_icon = libcache.join("1091500_icon.jpg");
        fs::write(&cp_icon, b"fake_jpg").expect("write icon");
        let cp_exe = cp_dir.join("Cyberpunk2077.exe");
        fs::write(&cp_exe, vec![0u8; 4096]).expect("write cp exe");
        fs::write(cp_dir.join("unins000.exe"), vec![0u8; 99999]).expect("write unins");

        fs::write(
            steam.join("appmanifest_1091500.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"1091500\"\n\t\"name\"\t\t\"Cyberpunk 2077\"\n\t\"installdir\"\t\t\"Cyberpunk 2077\"\n}\n",
        )
        .expect("write acf");

        // Steam game #2: no librarycache, falls back to largest non-skipped .exe
        let hk_exe = hk_dir.join("hollow_knight.exe");
        fs::write(&hk_exe, vec![0u8; 2048]).expect("write hk exe");
        fs::write(hk_dir.join("UnityCrashHandler64.exe"), vec![0u8; 8192]).expect("write crash");
        fs::write(hk_dir.join("vc_redist.x64.exe"), vec![0u8; 8192]).expect("write vcredist");
        fs::write(
            steam.join("appmanifest_367520.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"367520\"\n\t\"name\"\t\t\"Hollow Knight\"\n\t\"installdir\"\t\t\"Hollow Knight\"\n}\n",
        )
        .expect("write hk acf");

        // Redistributable skipped
        fs::write(
            steam.join("appmanifest_228980.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"228980\"\n\t\"name\"\t\t\"Steamworks Common Redistributables\"\n}\n",
        )
        .expect("write redist");

        // Epic game: resolves InstallLocation + LaunchExecutable
        let aw2_exe = epic_install.join("AlanWake2.exe");
        fs::write(&aw2_exe, vec![0u8; 1024]).expect("write aw2 exe");
        let epic_json = serde_json::json!({
            "DisplayName": "Alan Wake 2",
            "AppName": "AlanWake2",
            "InstallLocation": epic_install.to_string_lossy(),
            "LaunchExecutable": "AlanWake2.exe"
        });
        fs::write(epic.join("aw2.item"), epic_json.to_string()).expect("write epic");

        let games = scan_games_in_dirs(&[steam.as_path()], &[epic.as_path()]);
        assert_eq!(games.len(), 3);

        assert_eq!(games[0].id, "epic_AlanWake2");
        assert_eq!(games[0].title, "Alan Wake 2");
        assert_eq!(
            games[0].launch_target,
            "com.epicgames.launcher://apps/AlanWake2?action=launch&silent=true"
        );
        assert_eq!(games[0].executable.as_deref(), Some(aw2_exe.as_path()));
        assert_eq!(games[0].icon_path.as_deref(), Some(aw2_exe.as_path()));

        assert_eq!(games[1].id, "steam_1091500");
        assert_eq!(games[1].title, "Cyberpunk 2077");
        assert_eq!(games[1].launch_target, "steam://rungameid/1091500");
        assert_eq!(games[1].icon_path.as_deref(), Some(cp_icon.as_path()));
        assert_eq!(games[1].executable.as_deref(), Some(cp_exe.as_path()));

        assert_eq!(games[2].id, "steam_367520");
        assert_eq!(games[2].title, "Hollow Knight");
        assert_eq!(games[2].icon_path.as_deref(), Some(hk_exe.as_path()));
        assert_eq!(games[2].executable.as_deref(), Some(hk_exe.as_path()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_custom_and_default_file_manager_commands() {
        let files = parse_file_manager_command(
            r#""C:\Users\me\AppData\Local\Files\Files.exe" "%1""#,
        )
        .expect("Files");
        assert_eq!(files.name, "Files");
        assert_eq!(files.process_stem, "files");
        assert!(files.exe_path.ends_with("Files.exe"));

        let spacedrive = parse_file_manager_command(
            r#"C:\Program Files\Spacedrive\spacedrive.exe %1"#,
        )
        .expect("Spacedrive");
        assert_eq!(spacedrive.name, "Spacedrive");
        assert_eq!(spacedrive.process_stem, "spacedrive");

        let one_cmd = parse_file_manager_command(
            r#""D:\Tools\OneCommander\OneCommander.exe" "%V""#,
        )
        .expect("OneCommander");
        assert_eq!(one_cmd.name, "OneCommander");
        assert_eq!(one_cmd.process_stem, "onecommander");

        let rustfile = parse_file_manager_command(
            r#""C:\Tools\RustFile.exe" "%1""#,
        )
        .expect("RustFile");
        assert_eq!(rustfile.name, "RustFile");
        assert_eq!(rustfile.process_stem, "rustfile");

        let explorer = parse_file_manager_command(
            r#"%SystemRoot%\Explorer.exe /separate,/idlist,%I,%L"#,
        )
        .expect("Explorer");
        assert_eq!(explorer.name, "File Explorer");
        assert_eq!(explorer.process_stem, "explorer");

        let detected = detect_default_file_manager();
        assert!(!detected.name.is_empty());
        assert!(!detected.exe_path.is_empty());
        assert!(!detected.process_stem.is_empty());
    }

    #[test]
    fn parses_steam_library_folders_vdf() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
    }
    "1"
    {
        "path"      "D:\\Games\\SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_folders(vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[1], PathBuf::from(r"D:\Games\SteamLibrary"));
    }

    #[test]
    fn brightness_rate_limiter_throttles_burst_calls() {
        let t0 = Instant::now();
        {
            let mut g = LAST_BRIGHTNESS_SET.lock().unwrap();
            *g = None;
        }
        assert!(should_run_brightness_update(t0));
        assert!(!should_run_brightness_update(t0 + Duration::from_millis(50)));
        assert!(should_run_brightness_update(t0 + Duration::from_millis(250)));
    }

    #[test]
    fn enumerates_fixed_storage_drives_and_top_memory_processes() {
        let drives = list_storage_drives();
        #[cfg(windows)]
        {
            assert!(!drives.is_empty(), "Windows host should report at least one fixed drive");
            for d in &drives {
                assert!(d.letter.ends_with(":\\"), "drive letter format: {}", d.letter);
                assert!(d.total_gb >= 0.1);
                assert!((0.0..=100.0).contains(&d.used_pct));
            }
        }
        let procs = list_top_memory_processes(5);
        #[cfg(windows)]
        {
            assert!(!procs.is_empty(), "Windows host should report running processes");
            assert!(procs.len() <= 5);
            for w in procs.windows(2) {
                assert!(w[0].ram_mb >= w[1].ram_mb, "processes must be sorted by RAM MB descending");
            }
        }
        let _ = (drives, procs);
    }

    #[test]
    fn parses_netsh_wifi_networks_with_connected_and_saved_priority() {
        let networks = r#"
SSID 1 : CoffeeShop
    Network type            : Infrastructure
    Authentication          : Open
    Encryption              : None
    BSSID 1                 : aa:bb:cc:dd:ee:01
         Signal             : 64%

SSID 2 : HomeWiFi
    Network type            : Infrastructure
    Authentication          : WPA2-Personal
    Encryption              : CCMP
    BSSID 1                 : aa:bb:cc:dd:ee:02
         Signal             : 88%

SSID 3 : Office5G
    Network type            : Infrastructure
    Authentication          : WPA2-Personal
    Encryption              : CCMP
    BSSID 1                 : aa:bb:cc:dd:ee:03
         Signal             : 92%
"#;
        let interfaces = r#"
    Name                   : Wi-Fi
    State                  : connected
    SSID                   : HomeWiFi
"#;
        let profiles = r#"
    All User Profile     : HomeWiFi
    All User Profile     : Office5G
"#;
        let res = parse_netsh_wifi_networks(networks, interfaces, profiles, None);
        assert_eq!(res.connected_ssid.as_deref(), Some("HomeWiFi"));
        assert!(!res.location_permission_required);
        let list = res.networks;
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].ssid, "HomeWiFi");
        assert!(list[0].connected && list[0].saved && list[0].secured);
        assert_eq!(list[1].ssid, "Office5G");
        assert!(!list[1].connected && list[1].saved && list[1].secured);
        assert_eq!(list[2].ssid, "CoffeeShop");
        assert!(!list[2].connected && !list[2].saved && !list[2].secured);
        assert_eq!(list[2].signal_percent, 64);

        // Windows 11 24H2 Location-blocked fallback uses saved profiles + NetConnectionProfile SSID
        let blocked = "Network shell commands need location permission to access WLAN information. ms-settings:privacy-location";
        let fb = parse_netsh_wifi_networks(blocked, blocked, profiles, Some("Office5G 2"));
        assert!(fb.location_permission_required);
        assert_eq!(fb.connected_ssid.as_deref(), Some("Office5G"));
        assert_eq!(fb.networks.len(), 2);
        assert_eq!(fb.networks[0].ssid, "Office5G");
        assert!(fb.networks[0].connected && fb.networks[0].saved);
    }

    #[test]
    fn parses_bluetooth_battery_and_power_plan_outputs() {
        let dev = parse_bluetooth_device_line("BTHENUM\\DEV_AABB\tAirPods Pro\t1\t85")
            .expect("bluetooth line");
        assert_eq!(dev.name, "AirPods Pro");
        assert!(dev.connected);
        assert_eq!(dev.device_type, "Audio");
        assert_eq!(dev.battery_percent, Some(85));

        let dev_no_bat = parse_bluetooth_device_line("BTHLE\\DEV_CCDD\tMX Master 3S\t0\t")
            .expect("bluetooth line without battery");
        assert_eq!(dev_no_bat.device_type, "Mouse");
        assert_eq!(dev_no_bat.battery_percent, None);

        let dev_oob = parse_bluetooth_device_line("BTHLE\\DEV_EEFF\tKeyboard\t1\t255")
            .expect("bluetooth line out of range battery");
        assert_eq!(dev_oob.battery_percent, None);

        assert_eq!(
            parse_power_plan_output(
                "Power Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (Power saver)"
            ),
            PowerPlanKind::PowerSaver
        );
        assert_eq!(
            parse_power_plan_output(
                "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)"
            ),
            PowerPlanKind::Balanced
        );
        assert_eq!(
            parse_power_plan_output(
                "Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)"
            ),
            PowerPlanKind::Performance
        );
    }
}
