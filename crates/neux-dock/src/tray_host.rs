//! Real Windows 11/10 System Tray host proxy (Lucent-style `Shell_TrayWnd` interceptor).
//!
//! Windows 11 moved the Notification Area to XAML Islands (`TopLevelWindowForOverflowXamlIsland`),
//! which hides live tray icons from legacy `ToolbarWindow32` scraping. Instead, every app sends
//! `Shell_NotifyIcon` via `WM_COPYDATA` (`dwData == 1`, magic `0x3475_3423`) to the topmost
//! `Shell_TrayWnd` window.
//!
//! This module spawns a lightweight background thread owning an invisible `Shell_TrayWnd` proxy
//! window positioned above Explorer's taskbar:
//! - Every `WM_COPYDATA` is forwarded synchronously to Explorer's real `Shell_TrayWnd` via
//!   `SendMessageTimeoutW` so Windows's own tray stays 100% exact and recovers cleanly on exit.
//! - Each `Shell_NotifyIcon` payload is parsed to record the app's live `hwnd`, `uid`,
//!   `callback_msg`, `version`, `tip`, and `hidden` state.
//! - On startup, `RegisterWindowMessageW("TaskbarCreated")` is broadcast to running windows so
//!   already-running tray apps (Discord, Steam, IDM, NVIDIA, etc.) re-register their live icons.
//! - Clicking or right-clicking any tray icon forwards the exact Win32 v3/v4 callback messages
//!   at the current cursor position so the app's real native window or context menu opens.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// Magic header in `SHELLTRAYDATA` sent by `Shell_NotifyIcon` via `WM_COPYDATA`.
pub const NOTIFY_MAGIC: u32 = 0x3475_3423;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETVERSION: u32 = 4;

const WM_USER_VAL: u32 = 0x0400;
const NIN_SELECT: u32 = WM_USER_VAL;
const WM_LBUTTONDOWN_VAL: u32 = 0x0201;
const WM_LBUTTONUP_VAL: u32 = 0x0202;
const WM_LBUTTONDBLCLK_VAL: u32 = 0x0203;
const WM_RBUTTONDOWN_VAL: u32 = 0x0204;
const WM_RBUTTONUP_VAL: u32 = 0x0205;
const WM_CONTEXTMENU_VAL: u32 = 0x007B;

/// Parsed fields from a `Shell_NotifyIcon` `WM_COPYDATA` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedNotify {
    pub message: u32,
    pub hwnd: u32,
    pub uid: u32,
    pub callback: Option<u32>,
    pub tip: Option<String>,
    pub hidden: Option<bool>,
    pub version: u32,
}

/// Live tray icon tracked by the `Shell_TrayWnd` proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTrayIcon {
    pub hwnd: isize,
    pub uid: u32,
    pub pid: u32,
    pub exe_path: String,
    pub exe_lower: String,
    pub callback_msg: u32,
    pub version: u32,
    pub tip: String,
    pub hidden: bool,
}

/// Mouse click kind forwarded to a tray icon owner window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayClick {
    Left,
    Double,
    Right,
}

static STARTED: AtomicBool = AtomicBool::new(false);
static HOST_HWND: AtomicIsize = AtomicIsize::new(0);
static REAL_TASKBAR_HWND: AtomicIsize = AtomicIsize::new(0);
static LIVE_ICONS: OnceLock<Mutex<Vec<LiveTrayIcon>>> = OnceLock::new();

fn live_store() -> &'static Mutex<Vec<LiveTrayIcon>> {
    LIVE_ICONS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Parse a `WM_COPYDATA` `SHELLTRAYDATA` buffer sent by `Shell_NotifyIcon` (64-bit Windows).
/// Bounds-checks every field so untrusted payloads can never panic.
pub fn parse_notify_blob(blob: &[u8]) -> Option<ParsedNotify> {
    let at = |offset: usize| -> Option<u32> {
        blob.get(offset..offset + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    if at(0)? != NOTIFY_MAGIC {
        return None;
    }
    let flags = at(20)?;
    let has = |bit: u32| (flags & bit) != 0;

    // `szTip` is up to 128 UTF-16 code units at byte offsets 32..288 when `NIF_TIP` (0x04) is set.
    let tip = if has(0x04) {
        blob.get(32..288).map(|raw| {
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            String::from_utf16_lossy(&units[..end]).trim().to_string()
        })
    } else {
        None
    };

    let hidden = if has(0x08) && (at(292).unwrap_or(0) & 1) != 0 {
        at(288).map(|s| (s & 1) != 0)
    } else {
        None
    };

    Some(ParsedNotify {
        message: at(4)?,
        hwnd: at(12)?,
        uid: at(16)?,
        callback: has(0x01).then(|| at(24)).flatten(),
        tip,
        hidden,
        version: at(808).unwrap_or(0),
    })
}

/// Build the exact `(wParam, lParam)` sequence Explorer sends for `click`, per `NOTIFYICON_VERSION`.
pub fn click_params(version: u32, uid: u32, click: TrayClick, x: i32, y: i32) -> Vec<(usize, isize)> {
    let mut msgs = match click {
        TrayClick::Left => vec![WM_LBUTTONDOWN_VAL, WM_LBUTTONUP_VAL],
        TrayClick::Double => vec![WM_LBUTTONDBLCLK_VAL, WM_LBUTTONUP_VAL],
        TrayClick::Right => vec![WM_RBUTTONDOWN_VAL, WM_RBUTTONUP_VAL],
    };
    if version >= 3 {
        match click {
            TrayClick::Left => msgs.push(NIN_SELECT),
            TrayClick::Right => msgs.push(WM_CONTEXTMENU_VAL),
            TrayClick::Double => {}
        }
    }
    msgs.into_iter()
        .map(|m| {
            if version >= 4 {
                let wp = (((y as u16) as usize) << 16) | ((x as u16) as usize);
                let lp = ((((uid as u16) as u32) << 16) | m) as isize;
                (wp, lp)
            } else {
                (uid as usize, m as isize)
            }
        })
        .collect()
}

/// Snapshot all currently live, visible tray icons captured by the `Shell_TrayWnd` proxy.
pub fn live_icons() -> Vec<LiveTrayIcon> {
    let Ok(mut guard) = live_store().lock() else {
        return Vec::new();
    };
    // Prune dead HWNDs on read
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;
        guard.retain(|item| unsafe {
            IsWindow(HWND(item.hwnd as *mut core::ffi::c_void)).as_bool()
        });
    }
    guard.iter().filter(|i| !i.hidden).cloned().collect()
}

/// Return `true` when `(hwnd, callback_msg)` points to a live Win32 window that can receive
/// native tray click notifications.
pub fn can_send_click(hwnd: isize, callback_msg: u32) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;
        hwnd != 0
            && callback_msg != 0
            && unsafe { IsWindow(HWND(hwnd as *mut core::ffi::c_void)).as_bool() }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, callback_msg);
        false
    }
}

/// Grant foreground activation permission to the process owning `hwnd` (or `pid`) BEFORE closing
/// our own popup window, so `SetForegroundWindow` + `TrackPopupMenu` succeed reliably.
pub fn allow_foreground_for_hwnd(hwnd: isize, pid: u32) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, GetWindowThreadProcessId, IsWindow, ASFW_ANY,
        };
        let mut actual_pid = 0u32;
        if hwnd != 0 {
            let target = HWND(hwnd as *mut core::ffi::c_void);
            unsafe {
                if IsWindow(target).as_bool() {
                    GetWindowThreadProcessId(target, Some(&mut actual_pid));
                }
            }
        }
        let target_pid = if actual_pid != 0 {
            actual_pid
        } else if pid != 0 {
            pid
        } else {
            ASFW_ANY
        };
        unsafe {
            let _ = AllowSetForegroundWindow(target_pid);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, pid);
    }
}

/// Forward a native Win32 tray click (`Left`, `Double`, or `Right`) at the current cursor position.
pub fn send_click(
    hwnd: isize,
    pid: u32,
    callback_msg: u32,
    version: u32,
    uid: u32,
    click: TrayClick,
) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, GetAncestor, GetCursorPos, GetWindowThreadProcessId,
            IsWindow, PostMessageW, SetForegroundWindow, ASFW_ANY, GA_ROOT,
        };

        if hwnd == 0 || callback_msg == 0 {
            return false;
        }
        let target = HWND(hwnd as *mut core::ffi::c_void);
        let mut cursor = POINT::default();
        unsafe {
            if !IsWindow(target).as_bool() {
                return false;
            }
            let _ = GetCursorPos(&mut cursor);
            let mut actual_pid = 0u32;
            GetWindowThreadProcessId(target, Some(&mut actual_pid));
            let target_pid = if actual_pid != 0 {
                actual_pid
            } else if pid != 0 {
                pid
            } else {
                ASFW_ANY
            };
            let _ = AllowSetForegroundWindow(target_pid);
            if !SetForegroundWindow(target).as_bool() {
                let root = GetAncestor(target, GA_ROOT);
                if !root.0.is_null() && root != target {
                    let _ = SetForegroundWindow(root);
                }
            }
        }
        let params = click_params(version, uid, click, cursor.x, cursor.y);
        let mut any_ok = false;
        for (w, l) in params {
            if unsafe { PostMessageW(target, callback_msg, WPARAM(w), LPARAM(l)) }.is_ok() {
                any_ok = true;
            }
        }
        any_ok
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, pid, callback_msg, version, uid, click);
        false
    }
}

/// Ensure the background `Shell_TrayWnd` proxy thread is running (idempotent).
pub fn ensure_started() {
    #[cfg(windows)]
    {
        if STARTED
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("neux-tray-host".to_string())
            .spawn(platform::run_host_thread);
    }
}

/// Run `f` while `FindWindow("Shell_TrayWnd")` finds Explorer's taskbar instead of our proxy.
///
/// `SHAppBarMessage` shares the reserved rectangle with the process that owns the window it finds,
/// so forwarding `ABM_SETPOS` from the proxy hands Explorer a handle it cannot open.
///
/// ponytail: a tray icon update sent during `f` reaches Explorer but not our icon list.
#[cfg(windows)]
pub(crate) fn with_explorer_taskbar_first<T>(f: impl FnOnce() -> T) -> T {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_BOTTOM, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    let host = HWND(HOST_HWND.load(Ordering::SeqCst) as *mut std::ffi::c_void);
    let place = |after: HWND| {
        if !host.0.is_null() {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = unsafe { SetWindowPos(host, after, 0, 0, 0, 0, flags) };
        }
    };
    place(HWND_BOTTOM);
    let result = f();
    place(HWND_TOPMOST);
    result
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;

    use windows::core::{w, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        EnumWindows, FindWindowW, GetMessageW, GetPropW, GetWindowRect, GetWindowThreadProcessId,
        IsWindow, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW,
        SendNotifyMessageW, SetPropW, SetTimer, SetWindowPos, TranslateMessage, HWND_TOPMOST, MSG, MSGFLT_ALLOW,
        SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WM_COPYDATA, WM_ENDSESSION,
        WM_QUERYENDSESSION, WM_TIMER,
        WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_EX_TRANSPARENT, WS_POPUP,
    };

    use super::{
        live_store, parse_notify_blob, LiveTrayIcon, ParsedNotify, HOST_HWND, NIM_DELETE,
        NIM_SETVERSION, REAL_TASKBAR_HWND,
    };

    const FORWARD_TIMEOUT_MS: u32 = 3000;

    fn find_explorer_taskbar() -> Option<HWND> {
        struct Search {
            my_pid: u32,
            found: Option<HWND>,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam.0 as *mut Search);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == st.my_pid {
                return BOOL(1);
            }
            let mut cls = [0u16; 32];
            let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut cls);
            if len > 0 {
                let name = String::from_utf16_lossy(&cls[..len as usize]);
                if name == "Shell_TrayWnd" {
                    st.found = Some(hwnd);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let mut st = Search {
            my_pid: std::process::id(),
            found: None,
        };
        let _ = unsafe { EnumWindows(Some(cb), LPARAM(&mut st as *mut _ as isize)) };
        st.found
    }

    fn query_exe_path(pid: u32) -> Option<String> {
        let hproc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(hproc, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len)
        }
        .is_ok();
        unsafe {
            let _ = CloseHandle(hproc);
        }
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }

    fn record_notify(n: ParsedNotify) {
        let hwnd = n.hwnd as i32 as isize;
        if hwnd == 0 {
            return;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(HWND(hwnd as *mut c_void), Some(&mut pid));
        }
        if pid == 0 || pid == std::process::id() {
            return;
        }
        let Ok(mut guard) = live_store().lock() else {
            return;
        };
        if n.message == NIM_DELETE {
            guard.retain(|item| !(item.hwnd == hwnd && item.uid == n.uid));
            return;
        }

        if let Some(existing) = guard
            .iter_mut()
            .find(|item| item.hwnd == hwnd && item.uid == n.uid)
        {
            if let Some(cb) = n.callback {
                existing.callback_msg = cb;
            }
            if n.message == NIM_SETVERSION {
                existing.version = n.version;
            }
            if let Some(hidden) = n.hidden {
                existing.hidden = hidden;
            }
            if let Some(tip) = n.tip {
                if !tip.is_empty() {
                    existing.tip = tip;
                }
            }
            return;
        }

        let exe_path = query_exe_path(pid).unwrap_or_default();
        let exe_lower = std::path::Path::new(&exe_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if exe_lower.is_empty() || crate::tray_apps::is_skipped_system_exe(&exe_lower) {
            return;
        }

        guard.push(LiveTrayIcon {
            hwnd,
            uid: n.uid,
            pid,
            exe_path,
            exe_lower,
            callback_msg: n.callback.unwrap_or(0),
            version: if n.message == NIM_SETVERSION {
                n.version
            } else {
                0
            },
            tip: n.tip.unwrap_or_default(),
            hidden: n.hidden.unwrap_or(false),
        });
    }

    /// Explorer's taskbar, looked up again when Explorer has restarted.
    fn explorer_taskbar() -> Option<HWND> {
        let known = HWND(REAL_TASKBAR_HWND.load(Ordering::SeqCst) as *mut c_void);
        if !known.0.is_null() && unsafe { IsWindow(known) }.as_bool() {
            return Some(known);
        }
        let found = find_explorer_taskbar()?;
        REAL_TASKBAR_HWND.store(found.0 as isize, Ordering::SeqCst);
        Some(found)
    }

    /// Give `host` the task list handle of the taskbar `real`. Windows reads it from the topmost
    /// `Shell_TrayWnd`; without it `ITaskbarList::HrInit` fails, which crashes some WPF apps.
    pub(super) fn copy_task_list(real: HWND, host: HWND) {
        let name = w!("TaskbandHWND");
        unsafe {
            let list = GetPropW(real, name);
            if !list.0.is_null() && list != GetPropW(host, name) {
                let _ = SetPropW(host, name, list);
            }
        }
    }

    fn forward_to_explorer(msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let Some(real) = explorer_taskbar() else {
            return LRESULT(0);
        };
        let mut answer = 0usize;
        let ok = unsafe {
            SendMessageTimeoutW(
                real,
                msg,
                wparam,
                lparam,
                SMTO_ABORTIFHUNG,
                FORWARD_TIMEOUT_MS,
                Some(&mut answer),
            )
        };
        if ok.0 != 0 {
            LRESULT(answer as isize)
        } else {
            LRESULT(0)
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_QUERYENDSESSION {
            return LRESULT(1);
        }
        if msg == WM_ENDSESSION {
            if wparam.0 != 0 {
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER {
            if let Some(real) = explorer_taskbar() {
                copy_task_list(real, hwnd);
            }
            // Explorer raises its visible taskbar now and then, and apps report their icons to
            // whichever window is on top.
            // ponytail: an icon added before the next tick reaches Explorer but not our list.
            if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|top| top != hwnd) {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
            return LRESULT(0);
        }
        if msg == WM_COPYDATA {
            let answer = forward_to_explorer(msg, wparam, lparam);
            let cds = lparam.0 as *const COPYDATASTRUCT;
            if !cds.is_null() {
                let cds_ref = &*cds;
                if cds_ref.dwData == 1 && !cds_ref.lpData.is_null() && cds_ref.cbData >= 32 {
                    let blob = std::slice::from_raw_parts(
                        cds_ref.lpData as *const u8,
                        cds_ref.cbData as usize,
                    );
                    if let Some(parsed) = parse_notify_blob(blob) {
                        record_notify(parsed);
                    }
                }
            }
            return answer;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    fn broadcast_taskbar_created(real: HWND) {
        struct Ctx {
            msg: u32,
            skip_pids: [u32; 2],
        }
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &*(lparam.0 as *const Ctx);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 && !ctx.skip_pids.contains(&pid) {
                let _ = SendNotifyMessageW(hwnd, ctx.msg, WPARAM(0), LPARAM(0));
            }
            BOOL(1)
        }
        let mut explorer_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(real, Some(&mut explorer_pid));
            let msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            let ctx = Ctx {
                msg,
                skip_pids: [std::process::id(), explorer_pid],
            };
            let _ = EnumWindows(Some(cb), LPARAM(&ctx as *const Ctx as isize));
        }
    }

    pub fn run_host_thread() {
        let mut real = None;
        for _ in 0..60 {
            if let Some(found) = find_explorer_taskbar() {
                real = Some(found);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        let Some(real) = real else {
            return;
        };
        REAL_TASKBAR_HWND.store(real.0 as isize, Ordering::SeqCst);

        let hinst: windows::Win32::Foundation::HINSTANCE =
            unsafe { GetModuleHandleW(None).ok() }
                .map(Into::into)
                .unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        let mut rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(real, &mut rect);
        }
        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);

        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                // Never shown by us, but other processes do show `Shell_TrayWnd` windows, and this
                // one covers the screen edge: LAYERED + TRANSPARENT lets clicks through even then.
                WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                w!("Shell_TrayWnd"),
                w!("Neux Tray Host"),
                WS_POPUP,
                rect.left,
                rect.top,
                w,
                h,
                None,
                None,
                hinst,
                None,
            )
        }) else {
            return;
        };

        copy_task_list(real, hwnd);
        HOST_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        unsafe {
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                rect.left,
                rect.top,
                w,
                h,
                SWP_NOACTIVATE,
            );
        }

        unsafe { SetTimer(hwnd, 1, 1000, None) };

        // Ask all currently running tray apps to re-register their live icons through our proxy
        broadcast_taskbar_created(real);

        let mut msg = MSG::default();
        unsafe {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn proxy_follows_the_task_list_of_the_real_taskbar() {
        use windows::core::w;
        use windows::Win32::Foundation::{HANDLE, HWND};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetPropW, RemovePropW, SetPropW, WS_POPUP,
        };
        let window = || unsafe {
            CreateWindowExW(
                Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None,
            )
            .unwrap()
        };
        let list = |hwnd: HWND| unsafe { GetPropW(hwnd, w!("TaskbandHWND")).0 as usize };
        let (real, host) = (window(), window());
        platform::copy_task_list(real, host);
        assert_eq!(list(host), 0);
        // The second value stands for Explorer after a restart.
        for value in [0x1234usize, 0x5678] {
            unsafe { SetPropW(real, w!("TaskbandHWND"), HANDLE(value as *mut _)).unwrap() };
            platform::copy_task_list(real, host);
            assert_eq!(list(host), value);
        }
        unsafe {
            for hwnd in [real, host] {
                let _ = RemovePropW(hwnd, w!("TaskbandHWND"));
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    #[test]
    fn parses_shell_notify_icon_blob_and_rejects_bad_magic() {
        let mut blob = vec![0u8; 964];
        blob[0..4].copy_from_slice(&NOTIFY_MAGIC.to_le_bytes());
        blob[4..8].copy_from_slice(&NIM_ADD.to_le_bytes());
        blob[12..16].copy_from_slice(&0x1234u32.to_le_bytes());
        blob[16..20].copy_from_slice(&7u32.to_le_bytes());
        blob[20..24].copy_from_slice(&(0x01u32 | 0x04u32).to_le_bytes()); // NIF_MESSAGE | NIF_TIP
        blob[24..28].copy_from_slice(&0x0405u32.to_le_bytes());
        let tip: Vec<u16> = "Discord\0".encode_utf16().collect();
        for (i, u) in tip.iter().enumerate() {
            blob[32 + i * 2..32 + i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        blob[808..812].copy_from_slice(&4u32.to_le_bytes());

        let parsed = parse_notify_blob(&blob).expect("valid notify blob");
        assert_eq!(parsed.message, NIM_ADD);
        assert_eq!(parsed.hwnd, 0x1234);
        assert_eq!(parsed.uid, 7);
        assert_eq!(parsed.callback, Some(0x0405));
        assert_eq!(parsed.tip.as_deref(), Some("Discord"));
        assert_eq!(parsed.version, 4);

        blob[0] = 0;
        assert!(parse_notify_blob(&blob).is_none());
    }

    #[test]
    fn formats_click_params_for_v3_and_v4_protocols() {
        let v0_right = click_params(0, 9, TrayClick::Right, 100, 200);
        assert_eq!(
            v0_right,
            vec![
                (9, WM_RBUTTONDOWN_VAL as isize),
                (9, WM_RBUTTONUP_VAL as isize),
            ]
        );

        let v4_right = click_params(4, 9, TrayClick::Right, 100, 200);
        assert_eq!(v4_right.len(), 3);
        let expected_wp = (200usize << 16) | 100usize;
        assert_eq!(v4_right[0].0, expected_wp);
        assert_eq!(v4_right[2].1, ((9u32 << 16) | WM_CONTEXTMENU_VAL) as isize);

        // Negative multi-monitor coordinates encode as signed 16-bit values in MAKEWPARAM(x, y)
        let neg = click_params(4, 3, TrayClick::Right, -120, -40);
        let expected_neg_wp = (((-40i16 as u16) as usize) << 16) | ((-120i16 as u16) as usize);
        assert_eq!(neg[0].0, expected_neg_wp);
        assert!(!can_send_click(0, 0));
    }
}
