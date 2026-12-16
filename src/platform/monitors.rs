use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use crate::platform::events::{AppEvent, EventBus};
use crate::services::store::SettingsState;

pub const BASE_LOGICAL_WIDTH: f64 = 740.0;
pub const BASE_LOGICAL_HEIGHT: f64 = 320.0;
/// The window sits at the screen top; the floating pill is inset by `tokens::FLOATING_TOP_OFFSET` inside the canvas.
pub const FLOATING_TOP_OFFSET_LOGICAL: f64 = 0.0;
pub const FOLLOW_CURSOR_HYSTERESIS_MS: u64 = 250;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    pub id: String,
    pub name: String,
    pub friendly_name: String,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub dpi_scale: f64,
    pub logical_width: f64,
    pub auto_scale: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverlayGeometry {
    pub monitor_id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi_scale: f64,
    pub notch_scale: f64,
    pub effective_scale: f64,
    pub top_offset_logical: f64,
}

/// Exact Nusa 1.3.4 auto-scale formula based on logical monitor width (`rcMonitor.width / dpi_scale`).
pub fn compute_auto_scale(logical_width: f64) -> f64 {
    if logical_width < 2400.0 {
        1.0
    } else if logical_width < 3000.0 {
        1.15
    } else {
        1.30
    }
}

/// Resolve notch scale from settings (`"auto"`, `"100"`, `"115"`, `"130"`, `"150"`, or numeric percent).
pub fn resolve_notch_scale(size_setting: &str, logical_width: f64) -> f64 {
    if size_setting.eq_ignore_ascii_case("auto") || size_setting == "0" {
        return compute_auto_scale(logical_width);
    }
    if let Ok(pct) = size_setting.trim_end_matches('%').parse::<f64>() {
        return (pct / 100.0).clamp(0.8, 2.0);
    }
    compute_auto_scale(logical_width)
}

/// Classic = 0.0 logical px; Floating = also 0.0 (the pill is inset inside the canvas).
pub fn top_offset_logical(notch_style: &str) -> f64 {
    if notch_style.eq_ignore_ascii_case("floating") {
        FLOATING_TOP_OFFSET_LOGICAL
    } else {
        0.0
    }
}

/// Compute target physical overlay geometry centered horizontally at the top of `monitor`.
pub fn compute_overlay_geometry(monitor: &MonitorInfo, settings: &SettingsState) -> OverlayGeometry {
    let notch_scale = resolve_notch_scale(&settings.general.size, monitor.logical_width);
    let effective_scale = monitor.dpi_scale * notch_scale;
    let width = (BASE_LOGICAL_WIDTH * effective_scale).round() as i32;
    let height = (BASE_LOGICAL_HEIGHT * effective_scale).round() as i32;
    let dock_top_offset = neux_dock::shell::top_edge_island_offset_logical(
        settings.dock.enabled,
        settings.dock.edge,
        settings.dock.auto_hide,
        settings.dock.bar_size,
        settings.dock.floating_margin,
    ) as f64;
    let top_offset = top_offset_logical(&settings.appearance.notch_style) + dock_top_offset;

    let x = monitor.x + (monitor.width - width) / 2
        + (settings.display.offset_x as f64 * monitor.dpi_scale).round() as i32;
    let y = monitor.y
        + ((top_offset + settings.display.offset_y as f64) * monitor.dpi_scale).round() as i32;

    OverlayGeometry {
        monitor_id: monitor.id.clone(),
        x,
        y,
        width,
        height,
        dpi_scale: monitor.dpi_scale,
        notch_scale,
        effective_scale,
        top_offset_logical: top_offset,
    }
}

/// Tracks active monitor selection and follow-cursor hysteresis.
pub struct MonitorController {
    inner: Mutex<MonitorControllerInner>,
}

struct MonitorControllerInner {
    active_monitor_id: Option<String>,
    pending_monitor_id: Option<String>,
    pending_since: Option<Instant>,
    last_geometry: Option<OverlayGeometry>,
}

impl Default for MonitorController {
    fn default() -> Self {
        Self::new()
    }
}

impl MonitorController {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(MonitorControllerInner {
                active_monitor_id: None,
                pending_monitor_id: None,
                pending_since: None,
                last_geometry: None,
            }),
        }
    }

    pub fn last_geometry(&self) -> Option<OverlayGeometry> {
        self.inner.lock().ok().and_then(|g| g.last_geometry.clone())
    }

    pub fn set_last_geometry(&self, geom: OverlayGeometry) {
        if let Ok(mut g) = self.inner.lock() {
            g.active_monitor_id = Some(geom.monitor_id.clone());
            g.last_geometry = Some(geom);
        }
    }

    /// Select target monitor according to `settings.display.monitor_mode`.
    /// When `follow_cursor` is active and `pause_follow` is false, applies 250ms hysteresis.
    pub fn select_monitor(
        &self,
        monitors: &[MonitorInfo],
        settings: &SettingsState,
        cursor_monitor_id: Option<&str>,
        pause_follow: bool,
    ) -> Option<MonitorInfo> {
        if monitors.is_empty() {
            return None;
        }

        let primary = monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| monitors.first())
            .cloned()?;

        match settings.display.monitor_mode.as_str() {
            "specific" => {
                if let Some(ref target_id) = settings.display.specific_monitor_id {
                    if let Some(found) = monitors.iter().find(|m| &m.id == target_id) {
                        return Some(found.clone());
                    }
                }
                Some(primary)
            }
            "follow_cursor" => {
                let mut guard = match self.inner.lock() {
                    Ok(g) => g,
                    Err(_) => return Some(primary),
                };

                if pause_follow {
                    if let Some(ref active) = guard.active_monitor_id {
                        if let Some(found) = monitors.iter().find(|m| &m.id == active) {
                            return Some(found.clone());
                        }
                    }
                    return Some(primary);
                }

                let target_id = cursor_monitor_id
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| primary.id.clone());

                if guard.active_monitor_id.as_deref() == Some(target_id.as_str()) {
                    guard.pending_monitor_id = None;
                    guard.pending_since = None;
                } else if guard.pending_monitor_id.as_deref() == Some(target_id.as_str()) {
                    let elapsed = guard
                        .pending_since
                        .map(|t| t.elapsed())
                        .unwrap_or_default();
                    if elapsed >= Duration::from_millis(FOLLOW_CURSOR_HYSTERESIS_MS) {
                        guard.active_monitor_id = Some(target_id.clone());
                        guard.pending_monitor_id = None;
                        guard.pending_since = None;
                    }
                } else {
                    guard.pending_monitor_id = Some(target_id);
                    guard.pending_since = Some(Instant::now());
                }

                let chosen_id = guard
                    .active_monitor_id
                    .clone()
                    .unwrap_or_else(|| primary.id.clone());
                monitors
                    .iter()
                    .find(|m| m.id == chosen_id)
                    .cloned()
                    .or(Some(primary))
            }
            _ => Some(primary),
        }
    }
}

#[cfg(windows)]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    use std::collections::HashMap;
    use std::mem::size_of;
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    // Build map from GDI device name (e.g. \\.\DISPLAY1) -> friendly monitor name via QueryDisplayConfig.
    let mut friendly_map: HashMap<String, String> = HashMap::new();
    unsafe {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            .is_ok()
            && path_count > 0
        {
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            if QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
            .is_ok()
            {
                for path in paths.iter().take(path_count as usize) {
                    let mut source_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                    source_name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
                    source_name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
                    source_name.header.adapterId = path.sourceInfo.adapterId;
                    source_name.header.id = path.sourceInfo.id;

                    let mut target_name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                    target_name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
                    target_name.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
                    target_name.header.adapterId = path.targetInfo.adapterId;
                    target_name.header.id = path.targetInfo.id;

                    if DisplayConfigGetDeviceInfo(&mut source_name.header) == 0
                        && DisplayConfigGetDeviceInfo(&mut target_name.header) == 0
                    {
                        let gdi_name = utf16_slice_to_string(&source_name.viewGdiDeviceName);
                        let friendly = utf16_slice_to_string(&target_name.monitorFriendlyDeviceName);
                        if !gdi_name.is_empty() && !friendly.is_empty() {
                            friendly_map.insert(gdi_name, friendly);
                        }
                    }
                }
            }
        }
    }

    struct EnumCtx {
        monitors: Vec<MonitorInfo>,
        friendly_map: HashMap<String, String>,
    }

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut _).as_bool() {
            let rc = info.monitorInfo.rcMonitor;
            let width = rc.right - rc.left;
            let height = rc.bottom - rc.top;
            let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
            let device_name = utf16_slice_to_string(&info.szDevice);

            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            let dpi = if dpi_x == 0 { 96 } else { dpi_x };
            let dpi_scale = dpi as f64 / 96.0;
            let logical_width = width as f64 / dpi_scale;
            let auto_scale = compute_auto_scale(logical_width);

            let idx = ctx.monitors.len() + 1;
            let friendly_name = ctx
                .friendly_map
                .get(&device_name)
                .cloned()
                .unwrap_or_else(|| {
                    if is_primary {
                        format!("Primary Display ({idx})")
                    } else {
                        format!("Display {idx}")
                    }
                });

            ctx.monitors.push(MonitorInfo {
                id: device_name.clone(),
                name: device_name,
                friendly_name,
                is_primary,
                x: rc.left,
                y: rc.top,
                width,
                height,
                dpi,
                dpi_scale,
                logical_width,
                auto_scale,
            });
        }
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        monitors: Vec::new(),
        friendly_map,
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_proc),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        );
    }
    ctx.monitors
}

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    vec![MonitorInfo {
        id: "DISPLAY1".to_string(),
        name: "DISPLAY1".to_string(),
        friendly_name: "Primary Display".to_string(),
        is_primary: true,
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        dpi: 96,
        dpi_scale: 1.0,
        logical_width: 1920.0,
        auto_scale: 1.0,
    }]
}

#[cfg(windows)]
pub fn monitor_id_at_cursor() -> Option<String> {
    use std::mem::size_of;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _).as_bool() {
            let name = utf16_slice_to_string(&info.szDevice);
            if !name.is_empty() {
                return Some(name);
            }
        }
        None
    }
}

#[cfg(not(windows))]
pub fn monitor_id_at_cursor() -> Option<String> {
    Some("DISPLAY1".to_string())
}

#[cfg(windows)]
fn utf16_slice_to_string(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len]).trim().to_string()
}

/// Apply computed overlay geometry to the native Win32 overlay HWND using `SetWindowPos(HWND_TOPMOST)`.
pub fn reposition_overlay_window(
    raw_hwnd: isize,
    bus: Option<&EventBus>,
    settings: &SettingsState,
    controller: &MonitorController,
    pause_follow: bool,
) -> Result<OverlayGeometry, String> {
    let monitors = enumerate_monitors();
    let cursor_mon = if settings.display.monitor_mode == "follow_cursor" {
        monitor_id_at_cursor()
    } else {
        None
    };

    let target = controller
        .select_monitor(&monitors, settings, cursor_mon.as_deref(), pause_follow)
        .ok_or_else(|| "no active monitors found".to_string())?;
    let geom = compute_overlay_geometry(&target, settings);

    let prev = controller.last_geometry();
    let changed = prev.as_ref() != Some(&geom);

    if raw_hwnd != 0 {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE,
            };
            unsafe {
                let _ = SetWindowPos(
                    HWND(raw_hwnd as *mut core::ffi::c_void),
                    HWND_TOPMOST,
                    geom.x,
                    geom.y,
                    geom.width,
                    geom.height,
                    SWP_NOACTIVATE,
                );
            }
        }
    }

    controller.set_last_geometry(geom.clone());
    if changed {
        if let Some(bus) = bus {
            bus.emit(AppEvent::MonitorsChanged);
        }
    }

    Ok(geom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitor(width: i32, dpi: u32) -> MonitorInfo {
        let dpi_scale = dpi as f64 / 96.0;
        let logical_width = width as f64 / dpi_scale;
        MonitorInfo {
            id: r"\\.\DISPLAY1".to_string(),
            name: r"\\.\DISPLAY1".to_string(),
            friendly_name: "Test Monitor".to_string(),
            is_primary: true,
            x: 0,
            y: 0,
            width,
            height: 1080,
            dpi,
            dpi_scale,
            logical_width,
            auto_scale: compute_auto_scale(logical_width),
        }
    }

    #[test]
    fn auto_scale_thresholds_match_nusa_spec() {
        assert_eq!(compute_auto_scale(1920.0), 1.0);
        assert_eq!(compute_auto_scale(2399.9), 1.0);
        assert_eq!(compute_auto_scale(2400.0), 1.15);
        assert_eq!(compute_auto_scale(2560.0), 1.15);
        assert_eq!(compute_auto_scale(2999.9), 1.15);
        assert_eq!(compute_auto_scale(3000.0), 1.30);
        assert_eq!(compute_auto_scale(3840.0), 1.30);
    }

    #[test]
    fn manual_scale_presets_and_clamping() {
        assert_eq!(resolve_notch_scale("auto", 2560.0), 1.15);
        assert_eq!(resolve_notch_scale("100", 3840.0), 1.0);
        assert_eq!(resolve_notch_scale("115", 1920.0), 1.15);
        assert_eq!(resolve_notch_scale("130", 1920.0), 1.30);
        assert_eq!(resolve_notch_scale("150", 1920.0), 1.50);
        assert_eq!(resolve_notch_scale("50", 1920.0), 0.8);
        assert_eq!(resolve_notch_scale("300", 1920.0), 2.0);
    }

    #[test]
    fn classic_vs_floating_top_offset() {
        assert_eq!(top_offset_logical("classic"), 0.0);
        assert_eq!(top_offset_logical("floating"), 0.0);

        let mon = sample_monitor(2560, 144); // 1.5x DPI -> logical width 1706.67 -> auto 1.0
        let mut settings = SettingsState::default();
        settings.appearance.notch_style = "floating".to_string();

        let geom = compute_overlay_geometry(&mon, &settings);
        assert_eq!(geom.dpi_scale, 1.5);
        assert_eq!(geom.notch_scale, 1.0);
        assert_eq!(geom.effective_scale, 1.5);
        assert_eq!(geom.width, (740.0 * 1.5) as i32);
        assert_eq!(geom.height, (320.0 * 1.5) as i32);
        assert_eq!(geom.y, 0); // pill offset lives inside the canvas
        assert_eq!(geom.x, (2560 - geom.width) / 2);
    }
}
