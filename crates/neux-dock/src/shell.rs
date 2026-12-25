//! Safe Windows taskbar hiding/restoring, single-cut per-monitor `SPI_SETWORKAREA`
//! reservation, panic/exit/hotkey restoration, monitor enumeration, per-monitor
//! fullscreen detection, and Dynamic Island top-edge clearance offset.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use crate::{DockEdge, DockMonitorMode};

/// Win32 global hotkey ID for `Ctrl + Alt + Shift + R` emergency shell restore.
pub const EMERGENCY_RESTORE_HOTKEY_ID: i32 = 0x4E58; // "NX"
/// Virtual-key code for `R`.
pub const VK_R: u32 = 0x52;

/// Logical clearance gap between a top-edge Dock and Neux's Dynamic Island Notch.
pub const TOP_EDGE_ISLAND_GAP_LOGICAL: f32 = 6.0;

/// Axis-aligned rectangle in physical screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn contains_point(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub const fn is_valid(&self) -> bool {
        self.right > self.left && self.bottom > self.top
    }
}

/// Snapshot of a physical display monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorDescriptor {
    pub id: String,
    pub handle: isize,
    pub name: String,
    pub is_primary: bool,
    pub bounds: ScreenRect,
    pub work_area: ScreenRect,
    pub dpi: u32,
    pub scale_factor: f32,
}

/// Saved original work area for a monitor so restoration is always exact and idempotent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkAreaBackup {
    pub original_work_area: ScreenRect,
    pub reserved_work_area: ScreenRect,
}

/// Global emergency backup state so panic hooks and `Ctrl+Alt+Shift+R` can always restore
/// Windows taskbar visibility and original work areas even without holding `&mut TaskbarShellGuard`.
#[derive(Default)]
struct GlobalShellBackup {
    taskbar_hidden: bool,
    original_autohide: Option<bool>,
    original_work_areas: BTreeMap<String, WorkAreaBackup>,
}

static GLOBAL_BACKUP: OnceLock<Mutex<GlobalShellBackup>> = OnceLock::new();
static TASKBAR_HIDDEN_FLAG: AtomicBool = AtomicBool::new(false);
/// Set by emergency restore so the dock's 1Hz maintenance tick cannot re-hide the taskbar
/// while a crash dialog is open (release builds abort without running the guard's Drop).
static TASKBAR_ENFORCEMENT_DISABLED: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_ONCE: Once = Once::new();

fn global_backup() -> &'static Mutex<GlobalShellBackup> {
    GLOBAL_BACKUP.get_or_init(|| Mutex::new(GlobalShellBackup::default()))
}

fn shell_restore_backup_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Neux").join("shell_restore.json"))
}

fn load_autohide_backup_from(path: &Path) -> Option<bool> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.get("original_autohide")?.as_bool()
}

fn save_autohide_backup_to(path: &Path, original_autohide: bool) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::json!({ "original_autohide": original_autohide }).to_string();
    let _ = std::fs::write(path, body);
}

fn load_saved_autohide_backup() -> Option<bool> {
    shell_restore_backup_path().and_then(|p| load_autohide_backup_from(&p))
}

fn save_autohide_backup(original_autohide: bool) {
    if let Some(path) = shell_restore_backup_path() {
        save_autohide_backup_to(&path, original_autohide);
    }
}

fn clear_autohide_backup() {
    if let Some(path) = shell_restore_backup_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Compute a single-cut reserved work area for a monitor without ever double-cutting.
///
/// Always starts from `original_work` (saved before Neux Dock touched the monitor),
/// then insets the edge where the Dock sits so maximized windows sit cleanly beside
/// the floating tray. Returns `original_work` unchanged when `auto_hide` is true or
/// `bar_thickness_px <= 0`.
pub fn compute_reserved_work_area(
    bounds: ScreenRect,
    original_work: ScreenRect,
    edge: DockEdge,
    bar_thickness_px: i32,
    auto_hide: bool,
) -> ScreenRect {
    if auto_hide || bar_thickness_px <= 0 || !bounds.is_valid() {
        return original_work;
    }

    // Never reserve more than 25% of the monitor's dimension on that axis.
    let max_vertical = (bounds.height() / 4).max(1);
    let max_horizontal = (bounds.width() / 4).max(1);

    let mut reserved = original_work;
    match edge {
        DockEdge::Bottom => {
            let cut = bar_thickness_px.min(max_vertical);
            let target_bottom = bounds.bottom - cut;
            reserved.bottom = reserved.bottom.min(target_bottom).max(bounds.top + 100);
        }
        DockEdge::Top => {
            let cut = bar_thickness_px.min(max_vertical);
            let target_top = bounds.top + cut;
            reserved.top = reserved.top.max(target_top).min(bounds.bottom - 100);
        }
        DockEdge::Left => {
            let cut = bar_thickness_px.min(max_horizontal);
            let target_left = bounds.left + cut;
            reserved.left = reserved.left.max(target_left).min(bounds.right - 100);
        }
        DockEdge::Right => {
            let cut = bar_thickness_px.min(max_horizontal);
            let target_right = bounds.right - cut;
            reserved.right = reserved.right.min(target_right).max(bounds.left + 100);
        }
    }

    if reserved.is_valid() {
        reserved
    } else {
        original_work
    }
}

/// Compute the vertical logical-pixel offset that Neux's Dynamic Island Notch should
/// shift downward when Neux Dock is anchored to the top edge.
///
/// Returns `0.0` whenever the Dock is disabled, not on `DockEdge::Top`, or auto-hidden.
pub fn top_edge_island_offset_logical(
    dock_enabled: bool,
    edge: DockEdge,
    auto_hide: bool,
    bar_size_logical: f32,
    floating_margin_logical: f32,
) -> f32 {
    if !dock_enabled || edge != DockEdge::Top || auto_hide {
        return 0.0;
    }
    let bar = bar_size_logical.max(0.0);
    let margin = floating_margin_logical.max(0.0);
    bar + margin * 2.0 + TOP_EDGE_ISLAND_GAP_LOGICAL
}

/// Pure geometry check determining whether a window rectangle covers a monitor fullscreen.
pub fn is_rect_fullscreen_on_monitor(
    win_rect: ScreenRect,
    monitor_bounds: ScreenRect,
    tolerance_px: i32,
) -> bool {
    if !win_rect.is_valid() || !monitor_bounds.is_valid() {
        return false;
    }
    let tol = tolerance_px.max(0);
    win_rect.left <= monitor_bounds.left + tol
        && win_rect.top <= monitor_bounds.top + tol
        && win_rect.right >= monitor_bounds.right - tol
        && win_rect.bottom >= monitor_bounds.bottom - tol
}

/// Filter enumerated monitors according to `DockMonitorMode` (`Primary`, `All`, `Cursor`).
pub fn filter_monitors_for_mode(
    monitors: &[MonitorDescriptor],
    mode: DockMonitorMode,
    cursor_pos: (i32, i32),
) -> Vec<MonitorDescriptor> {
    if monitors.is_empty() {
        return Vec::new();
    }
    match mode {
        DockMonitorMode::All => monitors.to_vec(),
        DockMonitorMode::Primary => monitors
            .iter()
            .find(|m| m.is_primary)
            .cloned()
            .or_else(|| monitors.first().cloned())
            .into_iter()
            .collect(),
        DockMonitorMode::Cursor => monitors
            .iter()
            .find(|m| m.bounds.contains_point(cursor_pos.0, cursor_pos.1))
            .cloned()
            .or_else(|| monitors.iter().find(|m| m.is_primary).cloned())
            .or_else(|| monitors.first().cloned())
            .into_iter()
            .collect(),
    }
}

/// RAII guard managing Windows taskbar visibility, 1Hz re-hide enforcement,
/// and single-cut `SPI_SETWORKAREA` reservations.
pub struct TaskbarShellGuard {
    hide_enabled: bool,
    original_autohide: Option<bool>,
    last_enforce: Instant,
    saved_work_areas: BTreeMap<String, WorkAreaBackup>,
}

impl Default for TaskbarShellGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskbarShellGuard {
    pub fn new() -> Self {
        install_panic_restore_hook();
        Self {
            hide_enabled: false,
            original_autohide: None,
            last_enforce: Instant::now() - Duration::from_secs(2),
            saved_work_areas: BTreeMap::new(),
        }
    }

    /// Returns `true` if this guard is currently hiding the Windows taskbar.
    pub fn is_taskbar_hidden(&self) -> bool {
        self.hide_enabled
    }

    /// Enable Windows taskbar auto-hide (backing up the user's original state) and hide
    /// `Shell_TrayWnd` and all `Shell_SecondaryTrayWnd` windows.
    pub fn hide_windows_taskbar(&mut self) {
        let orig_autohide = self
            .original_autohide
            .or_else(|| {
                global_backup()
                    .lock()
                    .ok()
                    .and_then(|guard| guard.original_autohide)
            })
            .or_else(load_saved_autohide_backup)
            .unwrap_or_else(platform::get_windows_taskbar_autohide);

        self.original_autohide = Some(orig_autohide);
        self.hide_enabled = true;
        TASKBAR_HIDDEN_FLAG.store(true, Ordering::SeqCst);
        TASKBAR_ENFORCEMENT_DISABLED.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = global_backup().lock() {
            guard.taskbar_hidden = true;
            guard.original_autohide = Some(orig_autohide);
        }
        save_autohide_backup(orig_autohide);

        if !orig_autohide {
            platform::set_windows_taskbar_autohide(true);
        }
        platform::set_windows_taskbars_visible(false);
        self.last_enforce = Instant::now();
    }

    /// Unconditionally restore `Shell_TrayWnd`, all `Shell_SecondaryTrayWnd` windows,
    /// the original Windows taskbar auto-hide setting, and all saved monitor work areas.
    pub fn restore_windows_taskbar(&mut self) {
        self.hide_enabled = false;
        TASKBAR_HIDDEN_FLAG.store(false, Ordering::SeqCst);
        TASKBAR_ENFORCEMENT_DISABLED.store(true, Ordering::SeqCst);
        let orig_autohide = self
            .original_autohide
            .take()
            .or_else(|| {
                global_backup()
                    .lock()
                    .ok()
                    .and_then(|mut guard| guard.original_autohide.take())
            })
            .or_else(load_saved_autohide_backup);

        platform::set_windows_taskbars_visible(true);
        if orig_autohide == Some(false) {
            platform::set_windows_taskbar_autohide(false);
        }
        clear_autohide_backup();
        self.restore_work_areas();
        if let Ok(mut guard) = global_backup().lock() {
            guard.taskbar_hidden = false;
            guard.original_autohide = None;
        }
    }

    /// 1Hz guard: re-hides `Shell_TrayWnd` and `Shell_SecondaryTrayWnd` if Explorer
    /// attempts to show them while Neux Dock is active.
    pub fn enforce_windows_taskbar_hidden(&mut self) {
        if !self.hide_enabled || TASKBAR_ENFORCEMENT_DISABLED.load(Ordering::SeqCst) {
            return;
        }
        if self.last_enforce.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_enforce = Instant::now();
        platform::rehide_visible_taskbars();
    }

    /// Apply single-cut per-monitor work-area reservations.
    ///
    /// Saves each monitor's original `rcWork` on first touch so repeated updates
    /// (e.g. changing bar height or edge) never compound/double-cut the work area.
    pub fn apply_work_area_reservation(
        &mut self,
        monitors: &[MonitorDescriptor],
        edge: DockEdge,
        bar_size_logical: f32,
        floating_margin_logical: f32,
        auto_hide: bool,
    ) {
        if auto_hide {
            self.restore_work_areas();
            return;
        }

        let total_logical = (bar_size_logical + floating_margin_logical * 2.0).max(0.0);

        for mon in monitors {
            let original = self
                .saved_work_areas
                .get(&mon.id)
                .map(|b| b.original_work_area)
                .unwrap_or(mon.work_area);

            let thickness_px = (total_logical * mon.scale_factor).round() as i32;
            let reserved =
                compute_reserved_work_area(mon.bounds, original, edge, thickness_px, auto_hide);

            let backup = WorkAreaBackup {
                original_work_area: original,
                reserved_work_area: reserved,
            };
            self.saved_work_areas.insert(mon.id.clone(), backup);
            if let Ok(mut guard) = global_backup().lock() {
                guard.original_work_areas.insert(mon.id.clone(), backup);
            }

            platform::set_work_area(reserved);
        }
    }

    /// Restore every monitor's original `rcWork` saved prior to Neux Dock's reservation.
    pub fn restore_work_areas(&mut self) {
        let backups: Vec<WorkAreaBackup> = self.saved_work_areas.values().copied().collect();
        self.saved_work_areas.clear();
        for backup in backups {
            platform::set_work_area(backup.original_work_area);
        }
        if let Ok(mut guard) = global_backup().lock() {
            guard.original_work_areas.clear();
        }
    }

    /// Inspect saved work-area backups (useful for diagnostics and tests).
    pub fn saved_work_areas(&self) -> &BTreeMap<String, WorkAreaBackup> {
        &self.saved_work_areas
    }
}

impl Drop for TaskbarShellGuard {
    fn drop(&mut self) {
        if self.hide_enabled || !self.saved_work_areas.is_empty() {
            self.restore_windows_taskbar();
        }
    }
}

/// Install a one-time panic hook wrapper that unconditionally restores the Windows
/// taskbar and original monitor work areas before delegating to the previous hook.
pub fn install_panic_restore_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            emergency_restore_windows_shell();
            prev(info);
        }));
    });
}

/// Unconditionally restore `Shell_TrayWnd`, `Shell_SecondaryTrayWnd`, original taskbar
/// auto-hide state, and all saved work areas. Safe to call from panic hooks, `WM_ENDSESSION`,
/// `Ctrl+Alt+Shift+R`, tray menu actions, or shutdown.
pub fn emergency_restore_windows_shell() {
    TASKBAR_ENFORCEMENT_DISABLED.store(true, Ordering::SeqCst);
    let was_hidden = TASKBAR_HIDDEN_FLAG.swap(false, Ordering::SeqCst);
    let (work_areas_to_restore, mem_autohide) = if let Ok(mut guard) = global_backup().lock() {
        let areas: Vec<ScreenRect> = guard
            .original_work_areas
            .values()
            .map(|b| b.original_work_area)
            .collect();
        guard.original_work_areas.clear();
        guard.taskbar_hidden = false;
        (areas, guard.original_autohide.take())
    } else {
        (Vec::new(), None)
    };
    let orig_autohide = mem_autohide.or_else(load_saved_autohide_backup);

    platform::set_windows_taskbars_visible(true);
    if orig_autohide == Some(false) {
        platform::set_windows_taskbar_autohide(false);
    }
    clear_autohide_backup();
    if was_hidden || !work_areas_to_restore.is_empty() {
        for rect in work_areas_to_restore {
            platform::set_work_area(rect);
        }
    }
}

/// If a previous Neux session was force-killed while Dock was hiding the Windows taskbar,
/// restore the backed-up Windows taskbar visibility and original auto-hide setting.
pub fn recover_interrupted_shell_if_needed() {
    if let Some(orig_autohide) = load_saved_autohide_backup() {
        platform::set_windows_taskbars_visible(true);
        if !orig_autohide {
            platform::set_windows_taskbar_autohide(false);
        }
        clear_autohide_backup();
    }
}

/// Register the global `Ctrl + Alt + Shift + R` emergency restore hotkey on `hwnd`.
pub fn register_emergency_hotkey(hwnd: isize) -> bool {
    platform::register_emergency_hotkey(hwnd)
}

/// Unregister the global `Ctrl + Alt + Shift + R` emergency restore hotkey on `hwnd`.
pub fn unregister_emergency_hotkey(hwnd: isize) {
    platform::unregister_emergency_hotkey(hwnd)
}

/// Reserve `rect` along the top of its monitor for window `hwnd`, the way a taskbar does. Explorer
/// keeps the space free, moves maximized windows, and drops the claim if the process dies. Safe to
/// repeat for the same window.
pub fn reserve_top_edge(hwnd: isize, rect: ScreenRect) {
    platform::reserve_top_edge(hwnd, rect)
}

/// Give back the space claimed with [`reserve_top_edge`].
pub fn release_edge(hwnd: isize) {
    platform::release_edge(hwnd)
}

/// Enumerate all active display monitors with physical bounds, work area, and DPI.
pub fn enumerate_monitors() -> Vec<MonitorDescriptor> {
    platform::enumerate_monitors()
}

/// Query the current cursor position in physical screen coordinates.
pub fn current_cursor_pos() -> (i32, i32) {
    platform::current_cursor_pos()
}

/// Per-monitor fullscreen detection: returns `true` if a non-shell, non-excluded
/// foreground window currently covers `monitor.bounds`.
pub fn is_monitor_fullscreen(monitor: &MonitorDescriptor, excluded_hwnds: &[isize]) -> bool {
    platform::is_monitor_fullscreen(monitor, excluded_hwnds)
}

/// Pure filter determining whether a top-level window belongs to an external Windows taskbar
/// (excluding Neux's own `Shell_TrayWnd` tray proxy).
pub fn is_external_taskbar_window(class_name: &str, window_pid: u32, current_pid: u32) -> bool {
    if window_pid == 0 || window_pid == current_pid {
        return false;
    }
    class_name == "Shell_TrayWnd" || class_name == "Shell_SecondaryTrayWnd"
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFOEXW,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT,
    };
    use windows::Win32::UI::Shell::{
        SHAppBarMessage, ABE_TOP, ABM_GETSTATE, ABM_NEW, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE,
        ABS_AUTOHIDE, APPBARDATA,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongW,
        GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, ShowWindow,
        SystemParametersInfoW, GWL_STYLE, SPIF_SENDCHANGE, SPI_SETWORKAREA, SW_HIDE, SW_SHOW,
        WS_CAPTION, WS_THICKFRAME,
    };

    const MONITORINFOF_PRIMARY: u32 = 1;
    const SHELL_CLASSES: [&str; 4] = [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
    ];

    fn collect_taskbar_hwnds() -> Vec<HWND> {
        struct Search {
            my_pid: u32,
            hwnds: Vec<HWND>,
        }

        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam.0 as *mut Search);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut cls = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut cls);
            if len > 0 {
                let name = String::from_utf16_lossy(&cls[..len as usize]);
                if is_external_taskbar_window(&name, pid, st.my_pid) {
                    st.hwnds.push(hwnd);
                }
            }
            BOOL(1)
        }

        let mut st = Search {
            my_pid: std::process::id(),
            hwnds: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(callback), LPARAM(&mut st as *mut Search as isize));
        }
        st.hwnds
    }

    pub fn get_windows_taskbar_autohide() -> bool {
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) };
        (state & (ABS_AUTOHIDE as usize)) != 0
    }

    pub fn set_windows_taskbar_autohide(autohide: bool) {
        let primary = collect_taskbar_hwnds().into_iter().next().unwrap_or_default();
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: primary,
            lParam: LPARAM(if autohide { ABS_AUTOHIDE as isize } else { 0 }),
            ..Default::default()
        };
        unsafe {
            let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
        }
    }

    pub fn reserve_top_edge(hwnd: isize, rect: ScreenRect) {
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: HWND(hwnd as *mut c_void),
            // Explorer's notices need an id. Nothing listens: the bar checks its monitor itself.
            uCallbackMessage: 0x8000 + 102,
            uEdge: ABE_TOP,
            rc: RECT {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            ..Default::default()
        };
        crate::tray_host::with_explorer_taskbar_first(|| unsafe {
            // ABM_NEW fails when the window is already registered, and ABM_SETPOS always reports
            // success, so the caller checks the work area instead.
            let _ = SHAppBarMessage(ABM_NEW, &mut abd);
            let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
        });
    }

    pub fn release_edge(hwnd: isize) {
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: HWND(hwnd as *mut c_void),
            ..Default::default()
        };
        unsafe {
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
        }
    }

    pub fn set_windows_taskbars_visible(visible: bool) {
        let cmd = if visible { SW_SHOW } else { SW_HIDE };
        for hwnd in collect_taskbar_hwnds() {
            unsafe {
                let _ = ShowWindow(hwnd, cmd);
            }
        }
    }

    pub fn rehide_visible_taskbars() {
        for hwnd in collect_taskbar_hwnds() {
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }

    pub fn set_work_area(rect: ScreenRect) {
        if !rect.is_valid() {
            return;
        }
        let mut win_rect = RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&mut win_rect as *mut RECT as *mut c_void),
                SPIF_SENDCHANGE,
            );
        }
    }

    pub fn register_emergency_hotkey(hwnd: isize) -> bool {
        let mods = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0);
        unsafe {
            RegisterHotKey(
                HWND(hwnd as *mut c_void),
                EMERGENCY_RESTORE_HOTKEY_ID,
                mods,
                VK_R,
            )
            .is_ok()
        }
    }

    pub fn unregister_emergency_hotkey(hwnd: isize) {
        unsafe {
            let _ = UnregisterHotKey(HWND(hwnd as *mut c_void), EMERGENCY_RESTORE_HOTKEY_ID);
        }
    }

    pub fn current_cursor_pos() -> (i32, i32) {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_ok() {
                return (pt.x, pt.y);
            }
        }
        (0, 0)
    }

    pub fn enumerate_monitors() -> Vec<MonitorDescriptor> {
        let mut list: Vec<MonitorDescriptor> = Vec::new();
        unsafe extern "system" fn callback(
            hmon: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let out = &mut *(lparam.0 as *mut Vec<MonitorDescriptor>);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _).as_bool() {
                let mut dpi_x = 96u32;
                let mut dpi_y = 96u32;
                let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
                if dpi_x == 0 {
                    dpi_x = 96;
                }
                let raw_name: Vec<u16> = info
                    .szDevice
                    .iter()
                    .copied()
                    .take_while(|&c| c != 0)
                    .collect();
                let name = String::from_utf16_lossy(&raw_name);
                let bounds = ScreenRect::new(
                    info.monitorInfo.rcMonitor.left,
                    info.monitorInfo.rcMonitor.top,
                    info.monitorInfo.rcMonitor.right,
                    info.monitorInfo.rcMonitor.bottom,
                );
                let work_area = ScreenRect::new(
                    info.monitorInfo.rcWork.left,
                    info.monitorInfo.rcWork.top,
                    info.monitorInfo.rcWork.right,
                    info.monitorInfo.rcWork.bottom,
                );
                let handle = hmon.0 as isize;
                let id = if name.is_empty() {
                    format!("monitor-{handle}")
                } else {
                    name.clone()
                };
                out.push(MonitorDescriptor {
                    id,
                    handle,
                    name,
                    is_primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
                    bounds,
                    work_area,
                    dpi: dpi_x,
                    scale_factor: dpi_x as f32 / 96.0,
                });
            }
            BOOL(1)
        }

        unsafe {
            let _ = EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(callback),
                LPARAM(&mut list as *mut Vec<MonitorDescriptor> as isize),
            );
        }
        list
    }

    pub fn is_monitor_fullscreen(monitor: &MonitorDescriptor, excluded_hwnds: &[isize]) -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return false;
            }
            let fg_raw = fg.0 as isize;
            if excluded_hwnds.contains(&fg_raw) {
                return false;
            }
            if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
                return false;
            }

            // Exclude our own process (Neux Island, Settings, Dock popups).
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            if fg_pid == std::process::id() {
                return false;
            }

            // Exclude any maximized desktop work window (including custom-titlebar Electron/IDE
            // apps that cover the full screen when Windows taskbar auto-hide is enabled).
            // True fullscreen games and F11 video players are not WS_MAXIMIZE and strip caption/frame.
            let style = GetWindowLongW(fg, GWL_STYLE) as u32;
            if IsZoomed(fg).as_bool()
                || (style & WS_CAPTION.0) == WS_CAPTION.0
                || (style & WS_THICKFRAME.0) != 0
            {
                return false;
            }

            let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            if fg_mon.0 as isize != monitor.handle {
                return false;
            }

            let mut cls_buf = [0u16; 128];
            let cls_len = GetClassNameW(fg, &mut cls_buf);
            if cls_len > 0 {
                let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);
                if SHELL_CLASSES.iter().any(|&c| c.eq_ignore_ascii_case(&cls)) {
                    return false;
                }
            }

            let mut rect = RECT::default();
            if GetWindowRect(fg, &mut rect).is_err() {
                return false;
            }
            let win_rect = ScreenRect::new(rect.left, rect.top, rect.right, rect.bottom);
            is_rect_fullscreen_on_monitor(win_rect, monitor.bounds, 2)
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn set_windows_taskbars_visible(_visible: bool) {}
    pub fn rehide_visible_taskbars() {}
    pub fn set_work_area(_rect: ScreenRect) {}
    pub fn reserve_top_edge(_hwnd: isize, _rect: ScreenRect) {}
    pub fn release_edge(_hwnd: isize) {}
    pub fn register_emergency_hotkey(_hwnd: isize) -> bool {
        false
    }
    pub fn get_windows_taskbar_autohide() -> bool {
        false
    }
    pub fn set_windows_taskbar_autohide(_autohide: bool) {}
    pub fn unregister_emergency_hotkey(_hwnd: isize) {}
    pub fn current_cursor_pos() -> (i32, i32) {
        (0, 0)
    }
    pub fn enumerate_monitors() -> Vec<MonitorDescriptor> {
        vec![MonitorDescriptor {
            id: "DISPLAY1".to_string(),
            handle: 1,
            name: "DISPLAY1".to_string(),
            is_primary: true,
            bounds: ScreenRect::new(0, 0, 1920, 1080),
            work_area: ScreenRect::new(0, 0, 1920, 1040),
            dpi: 96,
            scale_factor: 1.0,
        }]
    }
    pub fn is_monitor_fullscreen(_monitor: &MonitorDescriptor, _excluded_hwnds: &[isize]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitor(id: &str, primary: bool, left: i32) -> MonitorDescriptor {
        MonitorDescriptor {
            id: id.to_string(),
            handle: if primary { 1 } else { 2 },
            name: id.to_string(),
            is_primary: primary,
            bounds: ScreenRect::new(left, 0, left + 1920, 1080),
            work_area: ScreenRect::new(left, 0, left + 1920, 1080),
            dpi: 96,
            scale_factor: 1.0,
        }
    }

    #[test]
    fn single_cut_work_area_does_not_double_cut() {
        let bounds = ScreenRect::new(0, 0, 1920, 1080);
        let original = ScreenRect::new(0, 0, 1920, 1080);

        let cut1 = compute_reserved_work_area(bounds, original, DockEdge::Bottom, 76, false);
        assert_eq!(cut1, ScreenRect::new(0, 0, 1920, 1004));

        // Re-applying with original work area produces the exact same rect (no double cut).
        let cut2 = compute_reserved_work_area(bounds, original, DockEdge::Bottom, 76, false);
        assert_eq!(cut1, cut2);

        // Changing edge from Bottom to Left restores bottom and cuts left cleanly.
        let cut_left = compute_reserved_work_area(bounds, original, DockEdge::Left, 72, false);
        assert_eq!(cut_left, ScreenRect::new(72, 0, 1920, 1080));

        // Auto-hide returns original work area untouched.
        let auto = compute_reserved_work_area(bounds, original, DockEdge::Bottom, 76, true);
        assert_eq!(auto, original);
    }

    #[test]
    fn top_edge_island_offset_only_applies_when_visible_on_top() {
        assert_eq!(
            top_edge_island_offset_logical(false, DockEdge::Top, false, 56.0, 10.0),
            0.0
        );
        assert_eq!(
            top_edge_island_offset_logical(true, DockEdge::Bottom, false, 56.0, 10.0),
            0.0
        );
        assert_eq!(
            top_edge_island_offset_logical(true, DockEdge::Top, true, 56.0, 10.0),
            0.0
        );
        assert_eq!(
            top_edge_island_offset_logical(true, DockEdge::Top, false, 56.0, 10.0),
            82.0
        );
    }

    #[test]
    fn fullscreen_rect_detection_respects_tolerance() {
        let mon = ScreenRect::new(0, 0, 2560, 1440);
        assert!(is_rect_fullscreen_on_monitor(mon, mon, 2));
        assert!(is_rect_fullscreen_on_monitor(
            ScreenRect::new(1, 1, 2559, 1439),
            mon,
            2
        ));
        assert!(!is_rect_fullscreen_on_monitor(
            ScreenRect::new(100, 100, 1900, 1100),
            mon,
            2
        ));
    }

    #[test]
    fn monitor_filtering_matches_primary_all_and_cursor() {
        let m1 = sample_monitor("DISPLAY1", true, 0);
        let m2 = sample_monitor("DISPLAY2", false, 1920);
        let mons = vec![m1.clone(), m2.clone()];

        assert_eq!(
            filter_monitors_for_mode(&mons, DockMonitorMode::All, (0, 0)).len(),
            2
        );
        assert_eq!(
            filter_monitors_for_mode(&mons, DockMonitorMode::Primary, (2500, 500)),
            vec![m1]
        );
        assert_eq!(
            filter_monitors_for_mode(&mons, DockMonitorMode::Cursor, (2500, 500)),
            vec![m2]
        );
    }

    #[test]
    fn external_taskbar_filter_excludes_own_proxy_and_non_taskbar_classes() {
        let my_pid = 4242;
        let explorer_pid = 1000;
        assert!(is_external_taskbar_window(
            "Shell_TrayWnd",
            explorer_pid,
            my_pid
        ));
        assert!(is_external_taskbar_window(
            "Shell_SecondaryTrayWnd",
            explorer_pid,
            my_pid
        ));
        // Must ignore Neux's own Shell_TrayWnd tray proxy!
        assert!(!is_external_taskbar_window("Shell_TrayWnd", my_pid, my_pid));
        assert!(!is_external_taskbar_window("Shell_TrayWnd", 0, my_pid));
        assert!(!is_external_taskbar_window("Progman", explorer_pid, my_pid));
    }

    #[test]
    fn autohide_recovery_backup_roundtrips_and_clears() {
        let path = std::env::temp_dir().join(format!(
            "neux_shell_restore_test_{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        assert_eq!(load_autohide_backup_from(&path), None);

        save_autohide_backup_to(&path, false);
        assert_eq!(load_autohide_backup_from(&path), Some(false));

        save_autohide_backup_to(&path, true);
        assert_eq!(load_autohide_backup_from(&path), Some(true));

        let _ = std::fs::remove_file(&path);
        assert_eq!(load_autohide_backup_from(&path), None);
    }
}
