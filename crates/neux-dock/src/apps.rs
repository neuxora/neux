//! Win32 & UWP taskbar-eligible window tracking (`SetWinEventHook` + `EnumWindows`),
//! bounded PID -> executable path cache, `AppGroup` merging of pinned + running windows,
//! and focus / minimize / cycle / launch / close actions.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Shell / desktop window classes excluded from the Dock app strip.
pub const EXCLUDED_SHELL_CLASSES: [&str; 6] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "ForegroundStaging",
];

/// Metadata for a single taskbar-eligible top-level window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub class_name: String,
    pub exe_path: String,
    pub app_id: String,
    pub is_minimized: bool,
    pub is_focused: bool,
    pub is_uwp: bool,
    pub monitor_handle: isize,
}

/// Merged representation of a pinned and/or running application in the Dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppGroup {
    pub app_id: String,
    pub display_name: String,
    pub exe_path: String,
    pub pinned: bool,
    pub pinned_index: Option<usize>,
    pub windows: Vec<WindowInfo>,
    pub active_window_index: usize,
    pub is_focused: bool,
}

impl AppGroup {
    pub fn is_running(&self) -> bool {
        !self.windows.is_empty()
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    /// Return the next HWND to cycle to when clicking a multi-window group.
    pub fn next_cycle_hwnd(&self) -> Option<isize> {
        if self.windows.is_empty() {
            return None;
        }
        let next = (self.active_window_index + 1) % self.windows.len();
        Some(self.windows[next].hwnd)
    }
}

/// Action to execute when a user left-clicks an `AppGroup` icon in the Dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppClickAction {
    Launch(String),
    Focus(isize),
    Minimize(isize),
    CycleTo(isize),
}

/// Bounded FIFO/LRU cache mapping process IDs to executable paths so Win32
/// `OpenProcess` + `QueryFullProcessImageNameW` is not called redundantly.
#[derive(Debug, Clone)]
pub struct PidExeCache {
    max_entries: usize,
    entries: HashMap<u32, String>,
    order: VecDeque<u32>,
}

impl Default for PidExeCache {
    fn default() -> Self {
        Self::new(256)
    }
}

impl PidExeCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(8),
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn get(&self, pid: u32) -> Option<&str> {
        self.entries.get(&pid).map(String::as_str)
    }

    pub fn insert(&mut self, pid: u32, path: String) {
        if let Some(existing) = self.entries.get_mut(&pid) {
            *existing = path;
            return;
        }
        if self.entries.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(pid, path);
        self.order.push_back(pid);
    }

    pub fn remove(&mut self, pid: u32) {
        if self.entries.remove(&pid).is_some() {
            self.order.retain(|&p| p != pid);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Resolve a PID's executable path using the cache, querying the OS only on miss.
    pub fn resolve_pid(&mut self, pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        if let Some(cached) = self.get(pid) {
            return cached.to_string();
        }
        let resolved = platform::query_process_exe_path(pid).unwrap_or_default();
        if !resolved.is_empty() {
            self.insert(pid, resolved.clone());
        }
        resolved
    }
}

/// Normalize an executable or shortcut path into a canonical lowercase app ID.
pub fn normalize_app_id(exe_or_path: &str) -> String {
    let trimmed = exe_or_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return String::new();
    }
    let normalized = trimmed.replace('/', "\\");
    let stem = Path::new(&normalized)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&normalized);
    stem.to_ascii_lowercase()
}

/// Derive a clean human-readable display name from an executable or shortcut path.
pub fn display_name_from_path(exe_or_path: &str) -> String {
    let trimmed = exe_or_path.trim().trim_matches('"');
    let normalized = trimmed.replace('/', "\\");
    let stem = Path::new(&normalized)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed);
    if stem.is_empty() {
        return "App".to_string();
    }
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "App".to_string(),
    }
}

/// Pure Win32 taskbar-eligibility filter (mirroring Windows Shell taskbar rules).
pub fn is_window_style_taskbar_eligible(
    visible: bool,
    ex_style: u32,
    has_owner: bool,
    is_cloaked: bool,
    is_shell_class: bool,
    title_non_empty: bool,
) -> bool {
    const WS_EX_TOOLWINDOW_BIT: u32 = 0x0000_0080;
    const WS_EX_APPWINDOW_BIT: u32 = 0x0004_0000;
    const WS_EX_NOACTIVATE_BIT: u32 = 0x0800_0000;

    if !visible || is_cloaked || is_shell_class || !title_non_empty {
        return false;
    }
    let is_tool = (ex_style & WS_EX_TOOLWINDOW_BIT) != 0;
    let is_app = (ex_style & WS_EX_APPWINDOW_BIT) != 0;
    let is_noactivate = (ex_style & WS_EX_NOACTIVATE_BIT) != 0;

    if is_tool && !is_app {
        return false;
    }
    if is_noactivate && !is_app {
        return false;
    }
    if has_owner && !is_app {
        return false;
    }
    true
}

/// What the menu bar should do with the window now in the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForegroundKind {
    /// Our own window, a dialog, or a shell surface: the previous app is still the active one.
    Keep,
    Desktop,
    App,
}

fn classify_foreground(is_own: bool, class_name: &str, eligible: bool) -> ForegroundKind {
    if is_own {
        ForegroundKind::Keep
    } else if ["Progman", "WorkerW"].iter().any(|c| c.eq_ignore_ascii_case(class_name)) {
        ForegroundKind::Desktop
    } else if eligible {
        ForegroundKind::App
    } else {
        ForegroundKind::Keep
    }
}

struct ForegroundWindow {
    pid: u32,
    title: String,
    class_name: String,
    eligible: bool,
}

/// Store apps all run inside ApplicationFrameHost, so its program says nothing about them.
fn is_store_frame(class_name: &str) -> bool {
    class_name.eq_ignore_ascii_case("ApplicationFrameWindow")
}

/// The active app, as shown in the menu bar.
pub struct ForegroundApp {
    last_hwnd: isize,
    /// The active app's window, 0 on the desktop.
    window: isize,
    pids: PidExeCache,
    names: HashMap<String, String>,
    current: String,
    /// What the icon of the active app is read from: its program, or its AppsFolder entry.
    icon_path: String,
}

impl Default for ForegroundApp {
    fn default() -> Self {
        Self {
            last_hwnd: 0,
            window: 0,
            pids: PidExeCache::default(),
            names: HashMap::new(),
            current: "Neux".to_string(),
            icon_path: String::new(),
        }
    }
}

impl ForegroundApp {
    /// Look at the foreground window. Unless `force` is set, the same window as last time is not
    /// examined again.
    pub fn poll(&mut self, force: bool) -> &str {
        let hwnd = platform::foreground_hwnd();
        if hwnd == 0 || (hwnd == self.last_hwnd && !force) {
            return &self.current;
        }
        self.last_hwnd = hwnd;
        let win = platform::describe_window(hwnd);
        match classify_foreground(win.pid == std::process::id(), &win.class_name, win.eligible) {
            ForegroundKind::Keep => {}
            ForegroundKind::Desktop => {
                self.window = 0;
                self.current = "Desktop".to_string();
            }
            ForegroundKind::App => {
                self.window = hwnd;
                self.icon_path = if is_store_frame(&win.class_name) {
                    platform::store_app_path(hwnd).unwrap_or_default()
                } else {
                    self.pids.resolve_pid(win.pid)
                };
                self.current = self.app_name(win);
            }
        }
        &self.current
    }

    pub fn has_window(&self) -> bool {
        self.window != 0
    }

    /// The active app's window and the path its icon comes from, `None` on the desktop.
    pub fn icon_source(&self) -> Option<(isize, &str)> {
        self.has_window().then_some((self.window, self.icon_path.as_str()))
    }

    /// Every window of the active app, the active one first.
    pub fn windows(&mut self) -> Vec<WindowInfo> {
        if self.window == 0 {
            return Vec::new();
        }
        windows_of_same_app(platform::enumerate_taskbar_windows(&mut self.pids), self.window)
    }

    fn app_name(&mut self, win: ForegroundWindow) -> String {
        if is_store_frame(&win.class_name) {
            return win.title;
        }
        let exe = self.pids.resolve_pid(win.pid);
        if exe.is_empty() {
            return win.title;
        }
        self.names
            .entry(exe)
            .or_insert_with_key(|exe| {
                platform::file_description(exe).unwrap_or_else(|| display_name_from_path(exe))
            })
            .clone()
    }
}

/// The windows in `all` that belong to the app of window `active`, that one first. A window whose
/// program is unknown stands alone, because the caller may close everything returned.
fn windows_of_same_app(mut all: Vec<WindowInfo>, active: isize) -> Vec<WindowInfo> {
    let Some(at) = all.iter().position(|w| w.hwnd == active) else {
        return Vec::new();
    };
    let first = all.remove(at);
    all.retain(|w| {
        !first.exe_path.is_empty() && w.app_id == first.app_id && w.exe_path == first.exe_path
    });
    all.insert(0, first);
    all
}

/// Merge pinned application paths and currently running windows into ordered `AppGroup`s.
///
/// Pinned apps stay first in their exact user-configured order; running windows matching
/// a pinned app attach to that group; unpinned running apps follow in stable discovery order.
pub fn merge_pinned_and_running(
    pinned_paths: &[String],
    running_windows: &[WindowInfo],
) -> Vec<AppGroup> {
    let mut groups: Vec<AppGroup> = Vec::new();
    let mut id_to_index: BTreeMap<String, usize> = BTreeMap::new();

    for (pin_idx, path) in pinned_paths.iter().enumerate() {
        let app_id = normalize_app_id(path);
        if app_id.is_empty() || id_to_index.contains_key(&app_id) {
            continue;
        }
        let idx = groups.len();
        id_to_index.insert(app_id.clone(), idx);
        groups.push(AppGroup {
            app_id,
            display_name: display_name_from_path(path),
            exe_path: path.clone(),
            pinned: true,
            pinned_index: Some(pin_idx),
            windows: Vec::new(),
            active_window_index: 0,
            is_focused: false,
        });
    }

    for win in running_windows {
        let app_id = if win.app_id.is_empty() {
            normalize_app_id(&win.exe_path)
        } else {
            win.app_id.clone()
        };
        let key = if app_id.is_empty() {
            format!("hwnd-{}", win.hwnd)
        } else {
            app_id
        };

        let idx = if let Some(&existing) = id_to_index.get(&key) {
            existing
        } else {
            let new_idx = groups.len();
            id_to_index.insert(key.clone(), new_idx);
            let display = if !win.exe_path.is_empty() {
                display_name_from_path(&win.exe_path)
            } else {
                win.title.clone()
            };
            groups.push(AppGroup {
                app_id: key,
                display_name: display,
                exe_path: win.exe_path.clone(),
                pinned: false,
                pinned_index: None,
                windows: Vec::new(),
                active_window_index: 0,
                is_focused: false,
            });
            new_idx
        };

        let group = &mut groups[idx];
        let win_pos = group.windows.len();
        if win.is_focused {
            group.is_focused = true;
            group.active_window_index = win_pos;
        }
        if group.exe_path.is_empty() && !win.exe_path.is_empty() {
            group.exe_path = win.exe_path.clone();
        }
        group.windows.push(win.clone());
    }

    groups
}

/// Stable version of [`merge_pinned_and_running`] that locks unpinned running apps in their
/// first-seen discovery order (`seen_order`), preventing icons from jumping/shuffling whenever
/// Windows `EnumWindows` Z-order changes on focus or Alt+Tab.
pub fn merge_pinned_and_running_stable(
    pinned_paths: &[String],
    running_windows: &[WindowInfo],
    seen_order: &mut Vec<String>,
) -> Vec<AppGroup> {
    let mut raw = merge_pinned_and_running(pinned_paths, running_windows);
    let pinned_count = raw.iter().take_while(|g| g.pinned).count();
    let unpinned_slice = raw.split_off(pinned_count);

    let mut unpinned_map: BTreeMap<String, AppGroup> = unpinned_slice
        .into_iter()
        .map(|g| (g.app_id.clone(), g))
        .collect();

    // Prune closed unpinned apps from seen_order
    seen_order.retain(|id| unpinned_map.contains_key(id));
    // Append any newly opened unpinned apps in deterministic order
    for id in unpinned_map.keys() {
        if !seen_order.contains(id) {
            seen_order.push(id.clone());
        }
    }

    for id in seen_order.iter() {
        if let Some(grp) = unpinned_map.remove(id) {
            raw.push(grp);
        }
    }
    raw
}

/// Determine macOS/Windows Dock click behavior for an `AppGroup`:
/// - Not running -> Launch
/// - Single window, currently focused & not minimized -> Minimize
/// - Single window, unfocused or minimized -> Focus
/// - Multiple windows -> Cycle to next window (or focus first if none focused)
pub fn compute_click_action(group: &AppGroup) -> AppClickAction {
    if group.windows.is_empty() {
        return AppClickAction::Launch(group.exe_path.clone());
    }
    if group.windows.len() == 1 {
        let w = &group.windows[0];
        if w.is_focused && !w.is_minimized {
            return AppClickAction::Minimize(w.hwnd);
        }
        return AppClickAction::Focus(w.hwnd);
    }
    if group.is_focused {
        if let Some(next_hwnd) = group.next_cycle_hwnd() {
            return AppClickAction::CycleTo(next_hwnd);
        }
    }
    let target = group
        .windows
        .get(group.active_window_index)
        .unwrap_or(&group.windows[0]);
    AppClickAction::Focus(target.hwnd)
}

/// High-level tracker combining `PidExeCache`, pinned apps, and live `AppGroup` state.
pub struct AppTracker {
    pid_cache: PidExeCache,
    pinned_apps: Vec<String>,
    /// Optional app_id absorbed into the Dock's dedicated File widget (default file manager)
    /// so it doesn't show a duplicate app icon when the File widget is enabled.
    absorbed_app_id: Option<String>,
    /// Latest running windows for the absorbed file manager (if any) so the File icon can
    /// show its running dot and focus/minimize its window directly.
    absorbed_group: Option<AppGroup>,
    /// Persistent first-seen discovery order of unpinned running app IDs so apps
    /// never jump/shuffle positions when Windows EnumWindows Z-order changes on focus.
    seen_order: Vec<String>,
    groups: Vec<AppGroup>,
    dirty: Arc<AtomicBool>,
    _hook: Option<WinEventHookGuard>,
}

impl Default for AppTracker {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl AppTracker {
    pub fn new(pinned_apps: Vec<String>) -> Self {
        let dirty = Arc::new(AtomicBool::new(true));
        Self {
            pid_cache: PidExeCache::default(),
            pinned_apps,
            absorbed_app_id: None,
            absorbed_group: None,
            seen_order: Vec::new(),
            groups: Vec::new(),
            dirty,
            _hook: None,
        }
    }

    /// Set or clear an app ID (e.g. default file manager stem) to absorb into the File widget.
    pub fn set_absorbed_app_id(&mut self, app_id: Option<String>) {
        let normalized = app_id.map(|s| s.to_ascii_lowercase());
        if self.absorbed_app_id != normalized {
            self.absorbed_app_id = normalized;
            if self.absorbed_app_id.is_none() {
                self.absorbed_group = None;
            }
            self.dirty.store(true, Ordering::Release);
        }
    }

    /// Returns `true` if the absorbed default file manager currently has a running window.
    pub fn is_absorbed_running(&self) -> bool {
        self.absorbed_group.as_ref().is_some_and(|g| g.is_running())
    }

    /// Focus, cycle, or minimize the absorbed file manager's running window if any.
    /// Returns `Some(action)` if a running window was handled, or `None` if it should be launched.
    pub fn activate_absorbed(&self) -> Option<AppClickAction> {
        let grp = self.absorbed_group.as_ref()?;
        if !grp.is_running() {
            return None;
        }
        let action = compute_click_action(grp);
        match &action {
            AppClickAction::Launch(_) => return None,
            AppClickAction::Focus(hwnd) | AppClickAction::CycleTo(hwnd) => {
                let _ = focus_window(*hwnd);
            }
            AppClickAction::Minimize(hwnd) => {
                let _ = minimize_window(*hwnd);
            }
        }
        Some(action)
    }

    /// Install `SetWinEventHook` watchers on the current Win32 UI thread.
    pub fn install_win_event_hooks(&mut self) -> bool {
        let guard = WinEventHookGuard::install(Arc::clone(&self.dirty));
        let ok = guard.is_active();
        self._hook = Some(guard);
        ok
    }

    /// Update the pinned app list and mark the tracker dirty.
    pub fn set_pinned_apps(&mut self, pinned_apps: Vec<String>) {
        if self.pinned_apps != pinned_apps {
            self.pinned_apps = pinned_apps;
            self.dirty.store(true, Ordering::Release);
        }
    }

    /// Returns `true` if a WinEvent or config change has marked app state dirty.
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    /// Re-enumerate taskbar-eligible windows and rebuild `AppGroup`s with stable app ordering.
    pub fn refresh(&mut self) -> &[AppGroup] {
        self.dirty.store(false, Ordering::Release);
        let running = enumerate_taskbar_windows(&mut self.pid_cache);
        let mut merged =
            merge_pinned_and_running_stable(&self.pinned_apps, &running, &mut self.seen_order);
        if let Some(absorbed_id) = self.absorbed_app_id.as_deref() {
            if let Some(pos) = merged
                .iter()
                .position(|g| !g.pinned && g.app_id.eq_ignore_ascii_case(absorbed_id))
            {
                self.absorbed_group = Some(merged.remove(pos));
            } else {
                self.absorbed_group = None;
            }
        } else {
            self.absorbed_group = None;
        }
        self.groups = merged;
        &self.groups
    }

    /// Return the last computed `AppGroup` snapshot.
    pub fn groups(&self) -> &[AppGroup] {
        &self.groups
    }

    /// Inspect what `activate_group(app_id)` will do (and whether the target window is minimized)
    /// WITHOUT executing it yet, so callers can capture a live `PrintWindow` frame before minimize.
    pub fn peek_click_action(&self, app_id: &str) -> Option<(AppClickAction, bool)> {
        let group = self.groups.iter().find(|g| g.app_id == app_id)?;
        let action = compute_click_action(group);
        let target_minimized = match action {
            AppClickAction::Focus(hwnd) | AppClickAction::CycleTo(hwnd) => group
                .windows
                .iter()
                .find(|w| w.hwnd == hwnd)
                .is_some_and(|w| w.is_minimized),
            _ => false,
        };
        Some((action, target_minimized))
    }

    /// Execute the appropriate click action (launch / focus / minimize / cycle) for `app_id`.
    pub fn activate_group(&self, app_id: &str) -> Option<AppClickAction> {
        let group = self.groups.iter().find(|g| g.app_id == app_id)?;
        let action = compute_click_action(group);
        match &action {
            AppClickAction::Launch(target) => {
                let _ = launch_app(target);
            }
            AppClickAction::Focus(hwnd) | AppClickAction::CycleTo(hwnd) => {
                let _ = focus_window(*hwnd);
            }
            AppClickAction::Minimize(hwnd) => {
                let _ = minimize_window(*hwnd);
            }
        }
        Some(action)
    }
}

/// RAII guard for Win32 `SetWinEventHook` handles; automatically calls `UnhookWinEvent` on drop.
pub struct WinEventHookGuard {
    handles: Vec<isize>,
}

impl WinEventHookGuard {
    pub fn install(dirty_flag: Arc<AtomicBool>) -> Self {
        let handles = platform::install_win_event_hooks(dirty_flag);
        Self { handles }
    }

    pub fn is_active(&self) -> bool {
        !self.handles.is_empty()
    }
}

impl Drop for WinEventHookGuard {
    fn drop(&mut self) {
        platform::uninstall_win_event_hooks(&mut self.handles);
    }
}

/// Enumerate all currently visible, non-cloaked, taskbar-eligible Win32 & UWP windows.
pub fn enumerate_taskbar_windows(cache: &mut PidExeCache) -> Vec<WindowInfo> {
    platform::enumerate_taskbar_windows(cache)
}

/// Restore (if minimized) and bring `hwnd` to the foreground.
pub fn focus_window(hwnd: isize) -> bool {
    platform::focus_window(hwnd)
}

/// Minimize `hwnd`.
pub fn minimize_window(hwnd: isize) -> bool {
    platform::minimize_window(hwnd)
}

/// Whether `hwnd` is maximized, `None` when it cannot be.
pub fn maximized(hwnd: isize) -> Option<bool> {
    platform::maximized(hwnd)
}

pub fn toggle_maximize_window(hwnd: isize) {
    platform::toggle_maximize_window(hwnd);
}

/// Politely close `hwnd` via `WM_CLOSE`.
pub fn close_window(hwnd: isize) -> bool {
    platform::close_window(hwnd)
}

/// Launch an executable, shortcut (`.lnk`), URL, or folder via `ShellExecuteW`.
pub fn launch_app(target: &str) -> Result<(), String> {
    platform::launch_app(target)
}

/// Shell folder of every installed app. Store (MSIX) apps have no file to launch, only an entry here.
const APPS_FOLDER: &str = "shell:AppsFolder\\";

/// Whether `path` is an AppsFolder entry and not a file on disk.
pub fn is_apps_folder_path(path: &str) -> bool {
    path.get(..APPS_FOLDER.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(APPS_FOLDER))
}

/// Whether a shortcut to `target` starts a program, and not a document, web page or folder.
/// `target` is empty for shell items without a path, such as File Explorer.
fn is_app_target(target: &str, args: &str) -> bool {
    // Installer shortcuts (WSL, for one) report their icon as the target.
    const PROGRAMS: [&str; 17] = [
        "exe", "com", "bat", "cmd", "msc", "cpl", "scr", "vbs", "js", "wsf", "ps1", "py", "pyw",
        "jar", "ahk", "appref-ms", "ico",
    ];
    if target.is_empty() || target.starts_with("::") {
        return true;
    }
    let path = Path::new(target);
    let named = |name: &str| path.file_name().is_some_and(|f| f.eq_ignore_ascii_case(name));
    if named("explorer.exe") && !args.trim().is_empty() {
        // Explorer with an argument opens a folder, unless it is an entry like `shell:AppsFolder`.
        return args.trim().trim_matches('"').to_ascii_lowercase().starts_with("shell:");
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PROGRAMS.iter().any(|p| p.eq_ignore_ascii_case(e)))
}

/// Whether the `.lnk` file at `path` starts a program. One that cannot be read counts as an app.
pub fn shortcut_opens_app(path: &Path) -> bool {
    platform::shortcut_target(path).is_none_or(|(target, args)| is_app_target(&target, &args))
}

/// `(name, shell path)` of every installed Store (MSIX) app.
pub fn store_apps() -> Vec<(String, String)> {
    platform::store_apps()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, BOOL, HMODULE, HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindow,
        GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindow, IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindow, ASFW_ANY,
        EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, IsZoomed,
        SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WS_MAXIMIZEBOX,
    };

    static HOOK_DIRTY_FLAG: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();

    fn hook_flag_slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
        HOOK_DIRTY_FLAG.get_or_init(|| Mutex::new(None))
    }

    unsafe extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        _event: u32,
        _hwnd: HWND,
        id_object: i32,
        _id_child: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        // OBJID_WINDOW == 0
        if id_object != 0 {
            return;
        }
        if let Ok(guard) = hook_flag_slot().lock() {
            if let Some(flag) = guard.as_ref() {
                flag.store(true, Ordering::Release);
            }
        }
    }

    pub fn install_win_event_hooks(dirty_flag: Arc<AtomicBool>) -> Vec<isize> {
        if let Ok(mut guard) = hook_flag_slot().lock() {
            *guard = Some(dirty_flag);
        }
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        ];
        let mut handles = Vec::new();
        unsafe {
            for (min_ev, max_ev) in ranges {
                let h = SetWinEventHook(
                    min_ev,
                    max_ev,
                    HMODULE::default(),
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                if !h.0.is_null() {
                    handles.push(h.0 as isize);
                }
            }
        }
        handles
    }

    pub fn uninstall_win_event_hooks(handles: &mut Vec<isize>) {
        unsafe {
            for raw in handles.drain(..) {
                let _ = UnhookWinEvent(HWINEVENTHOOK(raw as *mut c_void));
            }
        }
    }

    pub fn query_process_exe_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if ok && size > 0 {
                Some(String::from_utf16_lossy(&buf[..size as usize]))
            } else {
                None
            }
        }
    }

    fn is_window_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut c_void,
                size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
        }
    }

    pub fn foreground_hwnd() -> isize {
        unsafe { GetForegroundWindow().0 as isize }
    }

    pub(super) fn describe_window(raw_hwnd: isize) -> ForegroundWindow {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut cls = [0u16; 128];
            let n = GetClassNameW(hwnd, &mut cls).max(0) as usize;
            let class_name = String::from_utf16_lossy(&cls[..n]);
            let mut title = [0u16; 256];
            let n = GetWindowTextW(hwnd, &mut title).max(0) as usize;
            let title = String::from_utf16_lossy(&title[..n]);
            let is_shell = EXCLUDED_SHELL_CLASSES
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&class_name));
            let has_owner = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null());
            let eligible = is_window_style_taskbar_eligible(
                IsWindowVisible(hwnd).as_bool(),
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
                has_owner,
                is_window_cloaked(hwnd),
                is_shell,
                !title.is_empty(),
            );
            ForegroundWindow {
                pid,
                title,
                class_name,
                eligible,
            }
        }
    }

    /// The shell path of the Store app in frame window `raw_hwnd`.
    pub fn store_app_path(raw_hwnd: isize) -> Option<String> {
        use windows::core::GUID;
        use windows::Win32::UI::Shell::PropertiesSystem::{
            IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY,
        };
        // PKEY_AppUserModel_ID
        let key = PROPERTYKEY {
            fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
            pid: 5,
        };
        let id = unsafe {
            let store: IPropertyStore =
                SHGetPropertyStoreForWindow(HWND(raw_hwnd as *mut c_void)).ok()?;
            store.GetValue(&key).ok()?.to_string()
        };
        (!id.is_empty()).then(|| format!("{APPS_FOLDER}{id}"))
    }

    /// Target and arguments of the `.lnk` file at `path`. A web address counts as a target.
    pub fn shortcut_target(path: &Path) -> Option<(String, String)> {
        use windows::core::Interface;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        };
        use windows::Win32::UI::Shell::{
            IShellLinkW, SHGetNameFromIDList, ShellLink, SIGDN_DESKTOPABSOLUTEPARSING,
        };

        fn text(buf: &[u16]) -> String {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..len])
        }

        let file: Vec<u16> =
            path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            link.cast::<IPersistFile>().ok()?.Load(PCWSTR(file.as_ptr()), STGM_READ).ok()?;
            let mut buf = [0u16; 1024];
            let _ = link.GetPath(&mut buf, std::ptr::null_mut(), 0);
            let mut target = text(&buf);
            if target.is_empty() {
                if let Ok(id) = link.GetIDList() {
                    if !id.is_null() {
                        if let Ok(raw) = SHGetNameFromIDList(id, SIGDN_DESKTOPABSOLUTEPARSING) {
                            let name = raw.to_string().unwrap_or_default();
                            CoTaskMemFree(Some(raw.0 as *const c_void));
                            if name.contains("://") {
                                target = name;
                            }
                        }
                        CoTaskMemFree(Some(id as *const c_void));
                    }
                }
            }
            buf.fill(0);
            let _ = link.GetArguments(&mut buf);
            Some((target, text(&buf)))
        }
    }

    pub fn store_apps() -> Vec<(String, String)> {
        use windows::Win32::System::Com::{
            CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{
            BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem,
            SHGetKnownFolderItem, KF_FLAG_DEFAULT, SIGDN, SIGDN_NORMALDISPLAY,
            SIGDN_PARENTRELATIVEPARSING,
        };

        unsafe fn text(item: &IShellItem, kind: SIGDN) -> Option<String> {
            let raw = item.GetDisplayName(kind).ok()?;
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0 as *const c_void));
            text.filter(|t| !t.is_empty())
        }

        let mut out = Vec::new();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let items = SHGetKnownFolderItem::<_, IShellItem>(
                &FOLDERID_AppsFolder,
                KF_FLAG_DEFAULT,
                None,
            )
            .and_then(|folder| folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems));
            let Ok(items) = items else {
                return out;
            };
            loop {
                let mut next = [None];
                if items.Next(&mut next, None).is_err() {
                    break;
                }
                let [Some(item)] = next else {
                    break;
                };
                // Store apps are listed as `family!app`; the rest are ordinary shortcuts.
                let Some(id) = text(&item, SIGDN_PARENTRELATIVEPARSING)
                    .filter(|id| id.contains('!') && !id.contains('\\'))
                else {
                    continue;
                };
                if let Some(name) = text(&item, SIGDN_NORMALDISPLAY) {
                    out.push((name, format!("{APPS_FOLDER}{id}")));
                }
            }
        }
        out
    }

    /// The name an executable gives itself ("Google Chrome" for `chrome.exe`).
    pub fn file_description(exe: &str) -> Option<String> {
        let path: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
            if size == 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            GetFileVersionInfoW(PCWSTR(path.as_ptr()), 0, size, data.as_mut_ptr() as *mut c_void)
                .ok()?;
            // Length is in bytes for the translation table and in characters for strings.
            let query = |key: &str| -> Option<(*const u16, usize)> {
                let key: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
                let mut ptr: *mut c_void = std::ptr::null_mut();
                let mut len = 0u32;
                let ok = VerQueryValueW(
                    data.as_ptr() as *const c_void,
                    PCWSTR(key.as_ptr()),
                    &mut ptr,
                    &mut len,
                );
                (ok.as_bool() && !ptr.is_null() && len > 0)
                    .then_some((ptr as *const u16, len as usize))
            };
            let (langs, bytes) = query("\\VarFileInfo\\Translation")?;
            if bytes < 4 {
                return None;
            }
            let (lang, page) = (langs.read_unaligned(), langs.add(1).read_unaligned());
            let (text, len) =
                query(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\FileDescription"))?;
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            let text = text.trim_end_matches('\0').trim();
            (!text.is_empty()).then(|| text.to_string())
        }
    }

    pub fn enumerate_taskbar_windows(cache: &mut PidExeCache) -> Vec<WindowInfo> {
        struct EnumCtx<'a> {
            cache: &'a mut PidExeCache,
            foreground: isize,
            out: Vec<WindowInfo>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx<'_>);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }

            let title_len = GetWindowTextLengthW(hwnd);
            if title_len <= 0 {
                return BOOL(1);
            }

            let mut cls_buf = [0u16; 128];
            let cls_len = GetClassNameW(hwnd, &mut cls_buf);
            let class_name = if cls_len > 0 {
                String::from_utf16_lossy(&cls_buf[..cls_len as usize])
            } else {
                String::new()
            };
            let is_shell = EXCLUDED_SHELL_CLASSES
                .iter()
                .any(|&c| c.eq_ignore_ascii_case(&class_name));

            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let has_owner = GetWindow(hwnd, GW_OWNER)
                .map(|o| !o.0.is_null())
                .unwrap_or(false);
            let cloaked = is_window_cloaked(hwnd);

            if !is_window_style_taskbar_eligible(true, ex_style, has_owner, cloaked, is_shell, true)
            {
                return BOOL(1);
            }

            let mut title_buf = vec![0u16; (title_len as usize) + 1];
            let read_len = GetWindowTextW(hwnd, &mut title_buf);
            let title = String::from_utf16_lossy(&title_buf[..read_len.max(0) as usize]);

            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let exe_path = ctx.cache.resolve_pid(pid);
            let is_uwp = class_name.eq_ignore_ascii_case("ApplicationFrameWindow");
            let app_id = if is_uwp && !title.is_empty() {
                format!("uwp:{}", title.to_ascii_lowercase())
            } else {
                normalize_app_id(&exe_path)
            };

            let raw_hwnd = hwnd.0 as isize;
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0 as isize;

            ctx.out.push(WindowInfo {
                hwnd: raw_hwnd,
                pid,
                title,
                class_name,
                exe_path,
                app_id,
                is_minimized: IsIconic(hwnd).as_bool(),
                is_focused: raw_hwnd == ctx.foreground,
                is_uwp,
                monitor_handle: monitor,
            });
            BOOL(1)
        }

        let foreground = unsafe { GetForegroundWindow().0 as isize };
        let mut ctx = EnumCtx {
            cache,
            foreground,
            out: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx<'_> as isize));
        }
        ctx.out
    }

    pub fn focus_window(raw_hwnd: isize) -> bool {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            if !IsWindow(hwnd).as_bool() {
                return false;
            }
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            SetForegroundWindow(hwnd).as_bool()
        }
    }

    pub fn minimize_window(raw_hwnd: isize) -> bool {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            if !IsWindow(hwnd).as_bool() {
                return false;
            }
            ShowWindow(hwnd, SW_MINIMIZE).as_bool()
        }
    }

    pub fn maximized(raw_hwnd: isize) -> Option<bool> {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            let zoomed = IsZoomed(hwnd).as_bool();
            let can = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_MAXIMIZEBOX.0 != 0;
            (zoomed || can).then_some(zoomed)
        }
    }

    pub fn toggle_maximize_window(raw_hwnd: isize) {
        let Some(zoomed) = maximized(raw_hwnd) else {
            return;
        };
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            let _ = ShowWindow(hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
        }
    }

    pub fn close_window(raw_hwnd: isize) -> bool {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            if !IsWindow(hwnd).as_bool() {
                return false;
            }
            PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
        }
    }

    pub fn launch_app(target: &str) -> Result<(), String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("empty launch target".to_string());
        }
        let open: Vec<u16> = "open\0".encode_utf16().collect();
        let file: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let res = ShellExecuteW(
                HWND::default(),
                PCWSTR(open.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if (res.0 as isize) > 32 {
                Ok(())
            } else {
                Err(format!("ShellExecuteW failed with code {}", res.0 as isize))
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn install_win_event_hooks(_dirty_flag: Arc<AtomicBool>) -> Vec<isize> {
        Vec::new()
    }
    pub fn uninstall_win_event_hooks(handles: &mut Vec<isize>) {
        handles.clear();
    }
    pub fn query_process_exe_path(_pid: u32) -> Option<String> {
        None
    }
    pub fn foreground_hwnd() -> isize {
        0
    }
    pub(super) fn describe_window(_hwnd: isize) -> ForegroundWindow {
        ForegroundWindow {
            pid: 0,
            title: String::new(),
            class_name: String::new(),
            eligible: false,
        }
    }
    pub fn store_app_path(_hwnd: isize) -> Option<String> {
        None
    }
    pub fn shortcut_target(_path: &Path) -> Option<(String, String)> {
        None
    }
    pub fn store_apps() -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn file_description(_exe: &str) -> Option<String> {
        None
    }
    pub fn enumerate_taskbar_windows(_cache: &mut PidExeCache) -> Vec<WindowInfo> {
        Vec::new()
    }
    pub fn focus_window(_hwnd: isize) -> bool {
        false
    }
    pub fn minimize_window(_hwnd: isize) -> bool {
        false
    }
    pub fn maximized(_hwnd: isize) -> Option<bool> {
        None
    }
    pub fn toggle_maximize_window(_hwnd: isize) {}
    pub fn close_window(_hwnd: isize) -> bool {
        false
    }
    pub fn launch_app(_target: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shortcuts_to_programs_are_apps() {
        for (target, args) in [
            ("C:\\Apps\\Code.exe", ""),
            ("C:\\Tools\\PMV.BAT", ""),
            ("C:\\Windows\\system32\\services.msc", ""),
            ("C:\\Windows\\Installer\\{1}\\wsl.ico", ""),
            ("C:\\Windows\\explorer.exe", ""),
            ("C:\\Windows\\explorer.exe", "shell:AppsFolder\\Claude_x!Claude"),
            ("", ""),
        ] {
            assert!(is_app_target(target, args), "{target} {args}");
        }
        for (target, args) in [
            ("C:\\Apps\\Doc\\ReadMe.pdf", ""),
            ("C:\\Apps\\license.txt", ""),
            ("C:\\Apps\\App.chm", ""),
            ("C:\\Apps\\Website.url", ""),
            ("https://docs.python.org/3.14/", ""),
            ("C:\\Apps\\Samples", ""),
            ("C:\\Windows\\explorer.exe", "\"C:\\Program Files (x86)\\Windows Kits\\10\\\""),
        ] {
            assert!(!is_app_target(target, args), "{target} {args}");
        }
    }

    fn sample_win(hwnd: isize, exe: &str, focused: bool, minimized: bool) -> WindowInfo {
        WindowInfo {
            hwnd,
            pid: hwnd as u32,
            title: format!("Window {hwnd}"),
            class_name: "Chrome_WidgetWin_1".to_string(),
            exe_path: exe.to_string(),
            app_id: normalize_app_id(exe),
            is_minimized: minimized,
            is_focused: focused,
            is_uwp: false,
            monitor_handle: 1,
        }
    }

    #[test]
    fn only_windows_of_the_active_app_are_grouped() {
        let win = |hwnd: isize, exe: &str| WindowInfo {
            hwnd,
            pid: 1,
            title: "t".into(),
            class_name: String::new(),
            exe_path: exe.into(),
            app_id: normalize_app_id(exe),
            is_minimized: false,
            is_focused: false,
            is_uwp: false,
            monitor_handle: 0,
        };
        let all = vec![
            win(1, "C:\\a\\app.exe"),
            win(2, ""),
            win(3, "C:\\b\\app.exe"),
            win(4, ""),
            win(5, "C:\\a\\app.exe"),
        ];
        let of = |active| -> Vec<isize> {
            windows_of_same_app(all.clone(), active).iter().map(|w| w.hwnd).collect()
        };
        assert_eq!(of(5), [5, 1]);
        // An unknown program must not take the other unknown ones with it.
        assert_eq!(of(4), [4]);
        assert!(of(9).is_empty());
    }

    #[test]
    fn foreground_keeps_the_app_behind_our_windows_dialogs_and_start() {
        use ForegroundKind::*;
        assert_eq!(classify_foreground(true, "NeuxSettings", true), Keep);
        assert_eq!(classify_foreground(false, "Progman", false), Desktop);
        assert_eq!(classify_foreground(false, "WorkerW", false), Desktop);
        assert_eq!(classify_foreground(false, "Windows.UI.Core.CoreWindow", false), Keep);
        assert_eq!(classify_foreground(false, "#32770", false), Keep);
        assert_eq!(classify_foreground(false, "Chrome_WidgetWin_1", true), App);
    }

    #[cfg(windows)]
    #[test]
    fn file_description_names_a_system_app() {
        let dir = std::env::var("SystemRoot").unwrap();
        let name = platform::file_description(&format!("{dir}\\explorer.exe"));
        assert!(name.is_some_and(|n| n.len() > 3 && !n.contains('\0')));
        assert_eq!(platform::file_description("C:\\no\\such.exe"), None);
    }

    #[test]
    fn pid_cache_respects_capacity_and_evicts_oldest() {
        let mut cache = PidExeCache::new(8);
        for pid in 1..=12 {
            cache.insert(pid, format!("C:\\app{pid}.exe"));
        }
        assert_eq!(cache.len(), 8);
        assert_eq!(cache.get(1), None);
        assert_eq!(cache.get(12), Some("C:\\app12.exe"));
    }

    #[test]
    fn taskbar_eligibility_filters_cloaked_tool_and_owned_windows() {
        assert!(is_window_style_taskbar_eligible(
            true, 0, false, false, false, true
        ));
        assert!(!is_window_style_taskbar_eligible(
            true, 0, false, true, false, true
        )); // cloaked
        assert!(!is_window_style_taskbar_eligible(
            true, 0x80, false, false, false, true
        )); // WS_EX_TOOLWINDOW
        assert!(is_window_style_taskbar_eligible(
            true, 0x0004_0080, false, false, false, true
        )); // APPWINDOW overrides TOOLWINDOW
        assert!(!is_window_style_taskbar_eligible(
            true, 0, true, false, false, true
        )); // owned without APPWINDOW
        assert!(!is_window_style_taskbar_eligible(
            true, 0, false, false, true, true
        )); // shell class
    }

    #[test]
    fn merge_preserves_pinned_order_and_groups_multi_window_apps() {
        let pinned = vec![
            r"C:\Program Files\Firefox\firefox.exe".to_string(),
            r"C:\Users\Vaii\AppData\Local\Programs\VSCode\Code.exe".to_string(),
        ];
        let running = vec![
            sample_win(101, r"C:\Users\Vaii\AppData\Local\Programs\VSCode\Code.exe", false, false),
            sample_win(102, r"C:\Users\Vaii\AppData\Local\Programs\VSCode\Code.exe", true, false),
            sample_win(201, r"C:\Windows\System32\notepad.exe", false, false),
        ];

        let groups = merge_pinned_and_running(&pinned, &running);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].app_id, "firefox");
        assert!(groups[0].pinned);
        assert!(!groups[0].is_running());

        assert_eq!(groups[1].app_id, "code");
        assert!(groups[1].pinned);
        assert_eq!(groups[1].window_count(), 2);
        assert!(groups[1].is_focused);
        assert_eq!(groups[1].active_window_index, 1);

        assert_eq!(groups[2].app_id, "notepad");
        assert!(!groups[2].pinned);
        assert_eq!(groups[2].window_count(), 1);
    }

    #[test]
    fn stable_merge_prevents_z_order_shuffling_when_focus_changes() {
        let pinned = vec![r"C:\Windows\explorer.exe".to_string()];
        let mut seen_order = Vec::new();

        // First scan: Chrome focused on top of Z-order, then Discord, then Code
        let pass1 = vec![
            sample_win(1, r"C:\Apps\chrome.exe", true, false),
            sample_win(2, r"C:\Apps\discord.exe", false, false),
            sample_win(3, r"C:\Apps\code.exe", false, false),
        ];
        let g1 = merge_pinned_and_running_stable(&pinned, &pass1, &mut seen_order);
        let ids1: Vec<&str> = g1.iter().map(|g| g.app_id.as_str()).collect();
        assert_eq!(ids1.len(), 4);

        // Second scan: User focuses Code -> EnumWindows returns Code first, then Chrome, then Discord
        let pass2 = vec![
            sample_win(3, r"C:\Apps\code.exe", true, false),
            sample_win(1, r"C:\Apps\chrome.exe", false, false),
            sample_win(2, r"C:\Apps\discord.exe", false, false),
        ];
        let g2 = merge_pinned_and_running_stable(&pinned, &pass2, &mut seen_order);
        let ids2: Vec<&str> = g2.iter().map(|g| g.app_id.as_str()).collect();
        assert_eq!(ids1, ids2, "unpinned apps must never jump positions on focus change");
    }

    #[test]
    fn click_action_launches_focuses_minimizes_and_cycles() {
        let pinned_only = AppGroup {
            app_id: "firefox".into(),
            display_name: "Firefox".into(),
            exe_path: "firefox.exe".into(),
            pinned: true,
            pinned_index: Some(0),
            windows: vec![],
            active_window_index: 0,
            is_focused: false,
        };
        assert_eq!(
            compute_click_action(&pinned_only),
            AppClickAction::Launch("firefox.exe".into())
        );

        let focused_single = AppGroup {
            windows: vec![sample_win(10, "firefox.exe", true, false)],
            is_focused: true,
            ..pinned_only.clone()
        };
        assert_eq!(
            compute_click_action(&focused_single),
            AppClickAction::Minimize(10)
        );

        let multi = AppGroup {
            windows: vec![
                sample_win(10, "firefox.exe", true, false),
                sample_win(20, "firefox.exe", false, false),
            ],
            active_window_index: 0,
            is_focused: true,
            ..pinned_only
        };
        assert_eq!(compute_click_action(&multi), AppClickAction::CycleTo(20));
    }
}
