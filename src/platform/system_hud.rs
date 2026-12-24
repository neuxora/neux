use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::platform::events::{AppEvent, EventBus};
use crate::services::i18n::{self, Language};
use crate::services::store::{SettingsState, SettingsStore};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HudEventPayload {
    /// "volume" | "brightness" | "caps_lock" | "input_language"
    pub kind: String,
    /// Normalized 0.0..=1.0 (or 0.0 / 1.0 for toggles)
    pub value: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// "min" | "max" | null for rubber-band bounce at 0% / 100%
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_bound: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupEventPayload {
    /// "battery" | "wifi" | "bluetooth"
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BatteryStatus {
    pub percent: u8,
    pub charging: bool,
    pub plugged_in: bool,
    pub battery_saver: bool,
    pub remaining_secs: Option<u32>,
    pub has_battery: bool,
}

impl Default for BatteryStatus {
    fn default() -> Self {
        Self {
            percent: 100,
            charging: false,
            plugged_in: true,
            battery_saver: false,
            remaining_secs: None,
            has_battery: false,
        }
    }
}

/// Query current Windows battery state via `GetSystemPowerStatus`.
pub fn query_battery_status() -> BatteryStatus {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

        unsafe {
            let mut status = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut status).is_err() {
                return BatteryStatus::default();
            }
            let has_battery = (status.BatteryFlag & 128) == 0 && status.BatteryFlag != 255;
            let percent = if status.BatteryLifePercent <= 100 {
                status.BatteryLifePercent
            } else {
                100
            };
            let plugged_in = status.ACLineStatus == 1;
            let charging = (status.BatteryFlag & 8) != 0;
            let battery_saver = status.SystemStatusFlag != 0;
            let remaining_secs = if status.BatteryLifeTime != u32::MAX {
                Some(status.BatteryLifeTime)
            } else {
                None
            };

            BatteryStatus {
                percent,
                charging,
                plugged_in,
                battery_saver,
                remaining_secs,
                has_battery,
            }
        }
    }
    #[cfg(not(windows))]
    {
        BatteryStatus::default()
    }
}

/// Query default audio render endpoint volume scalar (0.0..=1.0) and mute flag via WASAPI.
#[cfg(windows)]
pub fn query_wasapi_volume() -> Option<(f32, bool)> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    unsafe {
        let co_res = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> windows::core::Result<(f32, bool)> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let level = endpoint.GetMasterVolumeLevelScalar()?;
            let muted = endpoint.GetMute()?.as_bool();
            Ok((level.clamp(0.0, 1.0), muted))
        })();
        if co_res.is_ok() {
            CoUninitialize();
        }
        result.ok()
    }
}

#[cfg(not(windows))]
pub fn query_wasapi_volume() -> Option<(f32, bool)> {
    Some((0.5, false))
}

/// Settings gate for the 4 transient HUDs (`volume|brightness|caps_lock|input_language`).
pub fn hud_enabled(settings: &SettingsState, kind: &str) -> bool {
    match kind {
        "volume" => settings.hud.volume,
        "brightness" => settings.hud.brightness,
        "caps_lock" => settings.hud.caps_lock,
        "input_language" => settings.hud.input_language,
        _ => false,
    }
}

/// Settings gate for the 3 system popups (`battery|wifi|bluetooth`).
pub fn popup_enabled(settings: &SettingsState, kind: &str) -> bool {
    match kind {
        "battery" => settings.hud.popup_battery,
        "wifi" => settings.hud.popup_wifi,
        "bluetooth" => settings.hud.popup_bluetooth,
        _ => false,
    }
}

fn popup(kind: &str, title: &str, subtitle: String, level: Option<u8>, state: &str) -> PopupEventPayload {
    PopupEventPayload {
        kind: kind.to_string(),
        title: title.to_string(),
        subtitle,
        level,
        state: state.to_string(),
    }
}

/// Pure battery transition -> popup (charger plugged/unplugged, low/critical, full).
pub fn battery_popup(prev: &BatteryStatus, bat: &BatteryStatus) -> Option<PopupEventPayload> {
    battery_popup_in(Language::En, prev, bat)
}

pub fn battery_popup_in(
    lang: Language,
    prev: &BatteryStatus,
    bat: &BatteryStatus,
) -> Option<PopupEventPayload> {
    if !bat.has_battery {
        return None;
    }
    let s = i18n::strings(lang);
    let p = bat.percent.min(100);
    if (bat.plugged_in && !prev.plugged_in) || (bat.charging && !prev.charging && bat.plugged_in) {
        if p == 100 {
            Some(popup("battery", s.popup_fully_charged, s.popup_charged_sub.to_string(), Some(100), "full"))
        } else {
            Some(popup("battery", s.popup_charger_connected, i18n::format(s.popup_charging_sub, &[&p]), Some(p), "charging"))
        }
    } else if !bat.plugged_in && prev.plugged_in {
        Some(popup("battery", s.popup_charger_unplugged, i18n::format(s.popup_remaining_sub, &[&p]), Some(p), "discharging"))
    } else if !bat.plugged_in && p <= 10 && prev.percent > 10 {
        Some(popup("battery", s.popup_battery_critical, i18n::format(s.popup_connect_charger_sub, &[&p]), Some(p), "critical"))
    } else if !bat.plugged_in && p <= 20 && prev.percent > 20 {
        Some(popup("battery", s.popup_low_battery, i18n::format(s.popup_remaining_sub, &[&p]), Some(p), "low"))
    } else if bat.plugged_in && p == 100 && prev.percent < 100 {
        Some(popup("battery", s.popup_fully_charged, s.popup_you_can_unplug.to_string(), Some(100), "full"))
    } else {
        None
    }
}

/// True when a popup should use the Celestial Liquid Glass Prayer Time card (`280x72`).
pub fn is_prayer_card(p: &PopupEventPayload) -> bool {
    p.kind == "prayer"
}

/// Build a Celestial Prayer Time card payload (used by both live prayer reminders and Settings preview).
pub fn prayer_card_payload(prayer_name: &str, time_hhmm: &str, early: bool) -> PopupEventPayload {
    let subtitle = if early {
        "10 menit lagi".to_string()
    } else {
        "Saatnya menunaikan shalat".to_string()
    };
    PopupEventPayload {
        kind: "prayer".to_string(),
        title: format!("Waktu {prayer_name}"),
        subtitle,
        level: None,
        state: format!("{}|{}", prayer_name.to_ascii_lowercase(), time_hhmm),
    }
}

/// True for the taller iOS MagSafe-style Charging Card popup variant (battery charging / full).
pub fn is_charging_card(p: &PopupEventPayload) -> bool {
    p.kind == "battery" && (p.state == "charging" || p.state == "full")
}

/// Preview payload for the iOS MagSafe-style Charging Card (e.g. triggered from Settings).
pub fn preview_charging_card(level: u8) -> PopupEventPayload {
    preview_charging_card_in(Language::En, level)
}

pub fn preview_charging_card_in(lang: Language, level: u8) -> PopupEventPayload {
    let s = i18n::strings(lang);
    let p = level.min(100);
    if p == 100 {
        popup("battery", s.popup_fully_charged, s.popup_charged_sub.to_string(), Some(100), "full")
    } else {
        popup("battery", s.popup_charging_title, i18n::format(s.popup_charging_sub, &[&p]), Some(p), "charging")
    }
}

/// Wi-Fi popup from connectivity ("internet" | "no_internet" | other) and SSID/profile name.
pub fn wifi_popup(connectivity: &str, ssid: &str) -> PopupEventPayload {
    wifi_popup_in(Language::En, connectivity, ssid)
}

pub fn wifi_popup_in(lang: Language, connectivity: &str, ssid: &str) -> PopupEventPayload {
    let s = i18n::strings(lang);
    let (title, state, fallback) = match connectivity {
        "internet" => (s.popup_wifi_connected, "connected", s.popup_network),
        "no_internet" => (s.popup_no_internet, "limited", s.popup_network),
        _ => (s.popup_wifi_disconnected, "disconnected", s.popup_not_connected),
    };
    let subtitle = if ssid.is_empty() { fallback } else { ssid };
    popup("wifi", title, subtitle.to_string(), None, state)
}

/// Bluetooth popup from device-count change (G1). Connect -> device card payload (title = name,
/// subtitle "Connected", `level` = battery when known); disconnect -> small popup titled
/// "<name> · Disconnected" with an empty subtitle. `name` falls back to "Bluetooth audio".
pub fn bluetooth_popup(
    prev_count: usize,
    count: usize,
    name: Option<&str>,
    battery: Option<u8>,
) -> Option<PopupEventPayload> {
    bluetooth_popup_in(Language::En, prev_count, count, name, battery)
}

pub fn bluetooth_popup_in(
    lang: Language,
    prev_count: usize,
    count: usize,
    name: Option<&str>,
    battery: Option<u8>,
) -> Option<PopupEventPayload> {
    let s = i18n::strings(lang);
    let name = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(s.popup_bluetooth_audio);
    match count.cmp(&prev_count) {
        std::cmp::Ordering::Greater => Some(popup(
            "bluetooth",
            name,
            s.popup_connected.to_string(),
            battery.map(|b| b.min(100)),
            "connected",
        )),
        std::cmp::Ordering::Less => Some(popup(
            "bluetooth",
            &format!("{name} · {}", s.popup_disconnected),
            String::new(),
            None,
            "disconnected",
        )),
        std::cmp::Ordering::Equal => None,
    }
}

/// Build a Bluetooth low-battery alert card payload (`<= 20%`).
pub fn bluetooth_low_battery_payload(device_name: &str, pct: u8) -> PopupEventPayload {
    bluetooth_low_battery_payload_in(Language::En, device_name, pct)
}

pub fn bluetooth_low_battery_payload_in(
    lang: Language,
    device_name: &str,
    pct: u8,
) -> PopupEventPayload {
    let s = i18n::strings(lang);
    let name = {
        let t = device_name.trim();
        if t.is_empty() { s.popup_bluetooth_device } else { t }
    };
    let p = pct.min(100);
    popup("bluetooth", name, i18n::format(s.popup_low_battery_sub, &[&p]), Some(p), "low_battery")
}

/// True for the taller "device card" popup variant (Bluetooth connect or low battery).
pub fn is_bluetooth_card(p: &PopupEventPayload) -> bool {
    p.kind == "bluetooth" && (p.state == "connected" || p.state == "low_battery")
}

/// `BTHENUM\{profile-uuid}_...\7&x&0&AABBCCDDEEFF_C00000000` -> `BTHENUM\DEV_AABBCCDDEEFF`, the
/// device node that carries the real friendly name and battery property.
pub fn bt_device_node_id(instance_id: &str) -> Option<String> {
    let tail = instance_id.rsplit('\\').next()?;
    let mac = tail.rsplit('&').next()?.split('_').next()?;
    (mac.len() == 12 && mac.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("BTHENUM\\DEV_{}", mac.to_ascii_uppercase()))
}

/// Resolve `(friendly name, battery %)` for a BTHENUM instance id. Never fails; battery is `None`
/// when the device does not report `{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2`.
#[cfg(windows)]
fn resolve_bt_device(instance_id: &str) -> (Option<String>, Option<u8>) {
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::DEVPROPKEY;

    let locate = |id: &str| -> Option<u32> {
        let w: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        let mut dn = 0u32;
        unsafe { (CM_Locate_DevNodeW(&mut dn, PCWSTR(w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS).then_some(dn) }
    };
    let prop = |dn: u32, key: &DEVPROPKEY| -> Option<Vec<u8>> {
        unsafe {
            let mut ty = Default::default();
            let mut size = 0u32;
            let _ = CM_Get_DevNode_PropertyW(dn, key, &mut ty, None, &mut size, 0);
            if size == 0 || size > 1024 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            if CM_Get_DevNode_PropertyW(dn, key, &mut ty, Some(buf.as_mut_ptr()), &mut size, 0) != CR_SUCCESS {
                return None;
            }
            buf.truncate(size as usize);
            Some(buf)
        }
    };
    let utf16 = |b: Vec<u8>| -> Option<String> {
        let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        let s = String::from_utf16_lossy(&u);
        (!s.trim().is_empty()).then_some(s)
    };
    // DEVPKEY_Device_FriendlyName, DEVPKEY_NAME, battery.
    let friendly = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    let dev_name = DEVPROPKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid: 10 };
    let battery = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

    let nodes = [bt_device_node_id(instance_id), Some(instance_id.to_string())];
    let mut name = None;
    let mut bat = None;
    for dn in nodes.iter().flatten().filter_map(|id| locate(id)) {
        name = name
            .or_else(|| prop(dn, &friendly).and_then(utf16))
            .or_else(|| prop(dn, &dev_name).and_then(utf16));
        bat = bat.or_else(|| prop(dn, &battery).and_then(|b| b.first().copied()).filter(|&b| b <= 100));
    }
    (name, bat)
}

#[cfg(not(windows))]
fn resolve_bt_device(_instance_id: &str) -> (Option<String>, Option<u8>) {
    (None, None)
}

pub fn emit_volume_hud(bus: &EventBus, settings: &SettingsState, key_dir: Option<i8>) {
    if !hud_enabled(settings, "volume") {
        return;
    }
    if let Some((level, muted)) = query_wasapi_volume() {
        let at_bound = if level <= 0.005 && key_dir == Some(-1) {
            Some("min".to_string())
        } else if level >= 0.995 && key_dir == Some(1) {
            Some("max".to_string())
        } else {
            None
        };
        bus.emit(AppEvent::Hud(HudEventPayload {
            kind: "volume".to_string(),
            value: level,
            muted: Some(muted),
            active: None,
            label: Some(format!("{}%", (level * 100.0).round() as u32)),
            at_bound,
        }));
    }
}

pub fn emit_caps_lock_hud(bus: &EventBus, settings: &SettingsState, active: bool) {
    if !hud_enabled(settings, "caps_lock") {
        return;
    }
    let s = i18n::strings(i18n::language_from_settings(settings));
    bus.emit(AppEvent::Hud(HudEventPayload {
        kind: "caps_lock".to_string(),
        value: if active { 1.0 } else { 0.0 },
        muted: None,
        active: Some(active),
        label: Some(if active {
            s.hud_caps_lock_on.to_string()
        } else {
            s.hud_caps_lock_off.to_string()
        }),
        at_bound: None,
    }));
}

pub fn emit_input_language_hud(bus: &EventBus, settings: &SettingsState, label: String) {
    if !hud_enabled(settings, "input_language") {
        return;
    }
    bus.emit(AppEvent::Hud(HudEventPayload {
        kind: "input_language".to_string(),
        value: 1.0,
        muted: None,
        active: Some(true),
        label: Some(label),
        at_bound: None,
    }));
}

/// Spawn background watchers for Brightness (`RegisterPowerSettingNotification`),
/// Battery (`GetSystemPowerStatus`), Wi-Fi (`NetworkInformation`), and Bluetooth (`BTHENUM`).
pub fn spawn_system_hud_watchers(bus: EventBus, settings_store: Arc<SettingsStore>) {
    // 0. Windows native Volume/Brightness OSD suppressor + WASAPI external volume watcher.
    crate::platform::windows_osd::spawn_windows_osd_suppressor(Arc::clone(&settings_store));
    crate::platform::windows_osd::spawn_wasapi_volume_watcher(
        bus.clone(),
        Arc::clone(&settings_store),
    );

    // 1. Brightness watcher (dedicated Win32 message window for WM_POWERBROADCAST).
    {
        let bus = bus.clone();
        let store = Arc::clone(&settings_store);
        std::thread::Builder::new()
            .name("neux-brightness-hud".to_string())
            .spawn(move || {
                #[cfg(windows)]
                run_brightness_listener(bus, store);
            })
            .ok();
    }

    // 2. Battery, Wi-Fi, and Bluetooth popup/telemetry poller.
    std::thread::Builder::new()
        .name("neux-system-popups".to_string())
        .spawn(move || {
            let mut prev_battery = query_battery_status();
            bus.emit(AppEvent::BatteryChanged(prev_battery.clone()));

            let mut prev_net = query_network_state();
            let mut prev_bt = query_connected_bt_devices();
            // Instance id -> friendly name, so a disconnect (node gone) can still be named.
            let mut bt_names: std::collections::HashMap<String, String> = prev_bt
                .iter()
                .filter_map(|id| resolve_bt_device(id).0.map(|n| (id.clone(), n)))
                .collect();
            let mut bt_low_alerted: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            let mut tick: u64 = 0;

            loop {
                std::thread::sleep(Duration::from_secs(3));
                tick = tick.wrapping_add(1);
                let settings = settings_store.get();

                // Battery telemetry & popups (every 3s)
                let lang = i18n::language_from_settings(&settings);
                let bat = query_battery_status();
                if bat != prev_battery {
                    bus.emit(AppEvent::BatteryChanged(bat.clone()));
                    if popup_enabled(&settings, "battery") {
                        if let Some(p) = battery_popup_in(lang, &prev_battery, &bat) {
                            bus.emit(AppEvent::Popup(p));
                        }
                    }
                    prev_battery = bat;
                }

                // Wi-Fi / Network state check (every 3s)
                let net = query_network_state();
                if net != prev_net {
                    if popup_enabled(&settings, "wifi") {
                        bus.emit(AppEvent::Popup(wifi_popup_in(
                            lang,
                            &net.connectivity,
                            &net.profile_name,
                        )));
                    }
                    prev_net = net;
                }

                // Bluetooth audio device presence check (every 6s)
                if tick % 2 == 0 {
                    let bt = query_connected_bt_devices();
                    if bt != prev_bt {
                        let added = bt.iter().find(|id| !prev_bt.contains(id));
                        let (mut name, mut battery) = (None, None);
                        if let Some(id) = added {
                            let (n, b) = resolve_bt_device(id);
                            if let Some(n) = &n {
                                bt_names.insert(id.clone(), n.clone());
                            }
                            (name, battery) = (n, b);
                        } else if let Some(id) = prev_bt.iter().find(|id| !bt.contains(id)) {
                            name = bt_names.get(id).cloned();
                        }
                        if popup_enabled(&settings, "bluetooth") {
                            if let Some(p) = bluetooth_popup_in(
                                lang,
                                prev_bt.len(),
                                bt.len(),
                                name.as_deref(),
                                battery,
                            ) {
                                bus.emit(AppEvent::Popup(p));
                            }
                        }
                        prev_bt = bt;
                    }

                    // Check connected Bluetooth devices for low battery (<= 20%, once per device per session).
                    if settings.general.notch_alerts && popup_enabled(&settings, "bluetooth") {
                        for id in &prev_bt {
                            let dev_key = bt_device_node_id(id).unwrap_or_else(|| id.clone());
                            if bt_low_alerted.contains(&dev_key) {
                                continue;
                            }
                            let (n, bat) = resolve_bt_device(id);
                            if let Some(name_str) = &n {
                                bt_names.insert(id.clone(), name_str.clone());
                            }
                            if let Some(pct) = bat {
                                if pct <= 20 {
                                    bt_low_alerted.insert(dev_key);
                                    let label = n
                                        .as_deref()
                                        .or_else(|| bt_names.get(id).map(String::as_str))
                                        .unwrap_or(i18n::strings(lang).popup_bluetooth_device);
                                    bus.emit(AppEvent::Popup(bluetooth_low_battery_payload_in(
                                        lang, label, pct,
                                    )));
                                }
                            }
                        }
                    }
                }
            }
        })
        .ok();
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct NetworkSnapshot {
    connectivity: String,
    profile_name: String,
}

#[cfg(windows)]
fn query_network_state() -> NetworkSnapshot {
    use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};

    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return NetworkSnapshot {
            connectivity: "disconnected".to_string(),
            profile_name: String::new(),
        };
    };

    let profile_name = profile
        .ProfileName()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let connectivity = match profile.GetNetworkConnectivityLevel() {
        Ok(NetworkConnectivityLevel::InternetAccess) => "internet",
        Ok(NetworkConnectivityLevel::LocalAccess)
        | Ok(NetworkConnectivityLevel::ConstrainedInternetAccess) => "no_internet",
        _ => "disconnected",
    };

    NetworkSnapshot {
        connectivity: connectivity.to_string(),
        profile_name,
    }
}

#[cfg(not(windows))]
fn query_network_state() -> NetworkSnapshot {
    NetworkSnapshot {
        connectivity: "internet".to_string(),
        profile_name: "Network".to_string(),
    }
}

/// Enumerate active Bluetooth device instances via `CM_Get_Device_ID_ListW("BTHENUM")`.
#[cfg(windows)]
fn query_connected_bt_devices() -> Vec<String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_GETIDLIST_FILTER_ENUMERATOR,
        CM_GETIDLIST_FILTER_PRESENT, CR_SUCCESS,
    };

    unsafe {
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        let filter = w!("BTHENUM");
        let mut buf_len = 0u32;
        if CM_Get_Device_ID_List_SizeW(&mut buf_len, PCWSTR(filter.as_ptr()), flags) != CR_SUCCESS
            || buf_len == 0
        {
            return Vec::new();
        }
        let mut buf = vec![0u16; buf_len as usize];
        if CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buf, flags) != CR_SUCCESS {
            return Vec::new();
        }
        // Parse multi-SZ string list, filtering for A2DP/HFP/HSP audio profile entries.
        let mut devices = Vec::new();
        for part in buf.split(|&c| c == 0) {
            if part.is_empty() {
                continue;
            }
            let id = String::from_utf16_lossy(part);
            let upper = id.to_uppercase();
            if upper.contains("0000110B") || upper.contains("0000111E") || upper.contains("00001108")
            {
                devices.push(id);
            }
        }
        devices.sort();
        devices.dedup();
        devices
    }
}

#[cfg(not(windows))]
fn query_connected_bt_devices() -> Vec<String> {
    Vec::new()
}

#[cfg(windows)]
fn run_brightness_listener(bus: EventBus, settings_store: Arc<SettingsStore>) {
    use std::sync::OnceLock;
    use windows::core::{w, GUID};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Power::{
        RegisterPowerSettingNotification, UnregisterPowerSettingNotification, POWERBROADCAST_SETTING,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        RegisterClassW, TranslateMessage, DEVICE_NOTIFY_WINDOW_HANDLE, HWND_MESSAGE, MSG,
        PBT_POWERSETTINGCHANGE, WM_POWERBROADCAST, WNDCLASSW,
    };

    // GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS = aded5e82-b909-4619-9949-f5d71dac0bcb
    const GUID_VIDEO_BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);

    struct BrightnessCtx {
        bus: EventBus,
        store: Arc<SettingsStore>,
        initialized: std::sync::atomic::AtomicBool,
    }

    static BRIGHTNESS_CTX: OnceLock<BrightnessCtx> = OnceLock::new();
    let _ = BRIGHTNESS_CTX.set(BrightnessCtx {
        bus,
        store: settings_store,
        initialized: std::sync::atomic::AtomicBool::new(false),
    });

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_POWERBROADCAST && wparam.0 as u32 == PBT_POWERSETTINGCHANGE {
            let setting = &*(lparam.0 as *const POWERBROADCAST_SETTING);
            if setting.PowerSetting == GUID_VIDEO_BRIGHTNESS && setting.DataLength >= 4 {
                let pct = *(setting.Data.as_ptr() as *const u32);
                if let Some(ctx) = BRIGHTNESS_CTX.get() {
                    // Skip the very first registration callback so startup doesn't flash a brightness HUD.
                    if ctx
                        .initialized
                        .swap(true, std::sync::atomic::Ordering::Relaxed)
                    {
                        let settings = ctx.store.get();
                        if crate::platform::windows_osd::should_suppress_osd_window(&settings) {
                            crate::platform::windows_osd::suppress_windows_osd_now();
                        }
                        if hud_enabled(&settings, "brightness") {
                            let val = (pct.min(100) as f32) / 100.0;
                            let at_bound = if pct == 0 {
                                Some("min".to_string())
                            } else if pct >= 100 {
                                Some("max".to_string())
                            } else {
                                None
                            };
                            ctx.bus.emit(AppEvent::Hud(HudEventPayload {
                                kind: "brightness".to_string(),
                                value: val,
                                muted: None,
                                active: None,
                                label: Some(format!("{}%", pct.min(100))),
                                at_bound,
                            }));
                        }
                    }
                }
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("NeuxBrightnessWatcher");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!(""),
            Default::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let notif = RegisterPowerSettingNotification(
            windows::Win32::Foundation::HANDLE(hwnd.0),
            &GUID_VIDEO_BRIGHTNESS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Ok(h) = notif {
            let _ = UnregisterPowerSettingNotification(h);
        }
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(percent: u8, plugged_in: bool) -> BatteryStatus {
        BatteryStatus { percent, plugged_in, charging: plugged_in, has_battery: true, ..Default::default() }
    }

    #[test]
    fn toggles_gate_each_hud_and_popup() {
        let mut s = SettingsState::default();
        assert!(hud_enabled(&s, "volume") && popup_enabled(&s, "wifi"));
        s.hud.volume = false;
        s.hud.brightness = false;
        s.hud.caps_lock = false;
        s.hud.input_language = false;
        s.hud.popup_battery = false;
        s.hud.popup_wifi = false;
        s.hud.popup_bluetooth = false;
        for k in ["volume", "brightness", "caps_lock", "input_language", "bogus"] {
            assert!(!hud_enabled(&s, k), "{k}");
        }
        for k in ["battery", "wifi", "bluetooth", "bogus"] {
            assert!(!popup_enabled(&s, k), "{k}");
        }
    }

    #[test]
    fn battery_popup_text_and_state() {
        let p = battery_popup(&bat(50, false), &bat(50, true)).unwrap();
        assert_eq!((p.title.as_str(), p.subtitle.as_str(), p.state.as_str()), ("Charger connected", "50% · Charging", "charging"));
        let p = battery_popup(&bat(50, true), &bat(49, false)).unwrap();
        assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Charger unplugged", "49% remaining"));
        assert_eq!(battery_popup(&bat(21, false), &bat(20, false)).unwrap().state, "low");
        assert_eq!(battery_popup(&bat(11, false), &bat(10, false)).unwrap().state, "critical");
        assert_eq!(battery_popup(&bat(99, true), &bat(100, true)).unwrap().state, "full");
        assert!(battery_popup(&bat(50, false), &bat(49, false)).is_none());
        let mut nb = bat(50, true);
        nb.has_battery = false;
        assert!(battery_popup(&bat(50, false), &nb).is_none());
    }

    #[test]
    fn wifi_and_bluetooth_popup_text() {
        let p = wifi_popup("internet", "HomeNet");
        assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Wi-Fi connected", "HomeNet"));
        let p = wifi_popup("disconnected", "");
        assert_eq!((p.title.as_str(), p.subtitle.as_str(), p.state.as_str()), ("Wi-Fi disconnected", "Not connected", "disconnected"));
        assert_eq!(bluetooth_popup(0, 1, None, None).unwrap().subtitle, "Connected");
        assert_eq!(bluetooth_popup(2, 1, None, None).unwrap().state, "disconnected");
        assert!(bluetooth_popup(1, 1, Some("X"), Some(5)).is_none());
    }

    #[test]
    fn bluetooth_card_payload() {
        let p = bluetooth_popup(0, 2, Some(" AirPods Pro "), Some(82)).unwrap();
        assert_eq!((p.title.as_str(), p.level, p.state.as_str()), ("AirPods Pro", Some(82), "connected"));
        assert!(is_bluetooth_card(&p));
        // Missing battery is omitted; out-of-range clamps; blank name falls back.
        let p = bluetooth_popup(0, 1, Some("  "), None).unwrap();
        assert_eq!((p.title.as_str(), p.level), ("Bluetooth audio", None));
        assert_eq!(bluetooth_popup(0, 1, Some("A"), Some(200)).unwrap().level, Some(100));
        // Disconnect stays a small popup.
        let p = bluetooth_popup(1, 0, Some("Buds"), Some(50)).unwrap();
        assert_eq!((p.title.as_str(), p.subtitle.as_str(), p.level), ("Buds · Disconnected", "", None));
        assert!(!is_bluetooth_card(&p));
    }

    #[test]
    fn bt_node_id_from_instance() {
        let id = r"BTHENUM\{0000110B-0000-1000-8000-00805F9B34FB}_LOCALMFG&006F\7&2A3F4B5&0&aabbccddeeff_C00000000";
        assert_eq!(bt_device_node_id(id).as_deref(), Some(r"BTHENUM\DEV_AABBCCDDEEFF"));
        assert!(bt_device_node_id(r"BTHENUM\garbage").is_none());
    }

    #[test]
    fn charging_card_detection_and_preview() {
        // Plugging in while < 100% produces a charging card.
        let charging = battery_popup(&bat(64, false), &bat(64, true)).unwrap();
        assert!(is_charging_card(&charging));
        assert_eq!(charging.level, Some(64));

        // Reaching 100% or plugging in at 100% produces a full charging card.
        let full = battery_popup(&bat(99, true), &bat(100, true)).unwrap();
        assert!(is_charging_card(&full));
        let plugged_full = battery_popup(&bat(100, false), &bat(100, true)).unwrap();
        assert!(is_charging_card(&plugged_full));
        assert_eq!(plugged_full.state, "full");

        // Unplugging, low, critical, and non-battery popups are NOT charging cards.
        assert!(!is_charging_card(&battery_popup(&bat(64, true), &bat(63, false)).unwrap()));
        assert!(!is_charging_card(&battery_popup(&bat(21, false), &bat(20, false)).unwrap()));
        assert!(!is_charging_card(&battery_popup(&bat(11, false), &bat(10, false)).unwrap()));
        assert!(!is_charging_card(&wifi_popup("internet", "HomeNet")));
        assert!(!is_charging_card(&bluetooth_popup(0, 1, Some("AirPods"), Some(80)).unwrap()));

        // Settings preview helper clamps to 100 and always produces a charging card.
        let prev78 = preview_charging_card(78);
        assert!(is_charging_card(&prev78));
        assert_eq!((prev78.kind.as_str(), prev78.level, prev78.state.as_str()), ("battery", Some(78), "charging"));
        assert_eq!(prev78.subtitle, "78% · Charging");

        let prev100 = preview_charging_card(140);
        assert!(is_charging_card(&prev100));
        assert_eq!((prev100.kind.as_str(), prev100.level, prev100.state.as_str()), ("battery", Some(100), "full"));
    }

    #[test]
    fn prayer_card_payload_formats_indonesian_copy_and_state() {
        let now_p = prayer_card_payload("Maghrib", "17:58", false);
        assert!(is_prayer_card(&now_p));
        assert_eq!(now_p.title, "Waktu Maghrib");
        assert_eq!(now_p.subtitle, "Saatnya menunaikan shalat");
        assert_eq!(now_p.state, "maghrib|17:58");

        let early_p = prayer_card_payload("Subuh", "04:15", true);
        assert!(is_prayer_card(&early_p));
        assert_eq!(early_p.title, "Waktu Subuh");
        assert_eq!(early_p.subtitle, "10 menit lagi");
        assert_eq!(early_p.state, "subuh|04:15");
    }

    #[test]
    fn bluetooth_low_battery_card_payload_formats_and_clamps() {
        let p = bluetooth_low_battery_payload("  AirPods Pro  ", 15);
        assert_eq!(p.kind, "bluetooth");
        assert_eq!(p.title, "AirPods Pro");
        assert_eq!(p.subtitle, "Low battery · 15%");
        assert_eq!(p.level, Some(15));
        assert_eq!(p.state, "low_battery");
        assert!(is_bluetooth_card(&p));

        let fallback = bluetooth_low_battery_payload("   ", 140);
        assert_eq!(fallback.title, "Bluetooth device");
        assert_eq!(fallback.level, Some(100));
        assert_eq!(fallback.subtitle, "Low battery · 100%");
    }

    #[test]
    fn indonesian_popup_copy_and_caps_lock_hud() {
        let p = battery_popup_in(Language::Id, &bat(50, false), &bat(50, true)).unwrap();
        assert_eq!(
            (p.title.as_str(), p.subtitle.as_str(), p.state.as_str()),
            ("Pengisi daya terhubung", "50% · Mengisi", "charging")
        );
        let p = battery_popup_in(Language::Id, &bat(50, true), &bat(49, false)).unwrap();
        assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Pengisi daya dicabut", "Sisa 49%"));

        let p = wifi_popup_in(Language::Id, "disconnected", "");
        assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Wi-Fi terputus", "Tidak terhubung"));
        let p = bluetooth_popup_in(Language::Id, 0, 1, None, None).unwrap();
        assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Audio Bluetooth", "Terhubung"));
        let p = bluetooth_low_battery_payload_in(Language::Id, "  ", 15);
        assert_eq!(
            (p.title.as_str(), p.subtitle.as_str()),
            ("Perangkat Bluetooth", "Baterai lemah · 15%")
        );
        let p = preview_charging_card_in(Language::Id, 78);
        assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Mengisi daya", "78% · Mengisi"));

        let bus = EventBus::new();
        let mut settings = SettingsState::default();
        settings.general.language = "id".to_string();
        emit_caps_lock_hud(&bus, &settings, true);
        let events = bus.drain();
        match &events[0] {
            AppEvent::Hud(h) => assert_eq!(h.label.as_deref(), Some("Caps Lock Aktif")),
            other => panic!("unexpected event {other:?}"),
        }
    }
}
