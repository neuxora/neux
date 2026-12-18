//! Live Windows 11/10 System Tray application scanner and activator.
//!
//! Correlates `HKCU\Control Panel\NotifyIconSettings` registry entries against the
//! live running process snapshot so Neux Dock can present real running tray apps
//! with their executable paths (for native icon extraction) and bring them to the
//! foreground on click.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A currently running application with a registered Windows System Tray icon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayAppEntry {
    pub id: String,
    pub name: String,
    pub tooltip: String,
    pub exe_path: String,
    pub pid: u32,
    /// Native Win32 owner window handle for this tray icon (`0` if unavailable on Win11 XAML-only).
    #[serde(default)]
    pub tray_hwnd: isize,
    /// Native Win32 `NOTIFYICONDATA.uID` identifier.
    #[serde(default)]
    pub uid: u32,
    /// Native Win32 `NOTIFYICONDATA.uCallbackMessage`.
    #[serde(default)]
    pub callback_msg: u32,
    /// Native Win32 `NOTIFYICON_VERSION` (0, 3, or 4).
    #[serde(default)]
    pub version: u32,
}

/// Core Windows system / shell host binaries excluded from the user tray app list.
const SKIPPED_SYSTEM_EXES: &[&str] = &[
    "svchost.exe",
    "conhost.exe",
    "csrss.exe",
    "dwm.exe",
    "explorer.exe",
    "neux.exe",
    "sihost.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "ctfmon.exe",
    "fontdrvhost.exe",
    "dllhost.exe",
    "backgroundtaskhost.exe",
    "applicationframehost.exe",
];

/// Snapshot of a running process indexed by lowercase executable filename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunningProcessInfo {
    pub pid: u32,
    pub exe_path: Option<String>,
}

/// Raw entry read from `HKCU\Control Panel\NotifyIconSettings\<subkey>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawNotifyIconRecord {
    pub executable_path: String,
    pub initial_tooltip: String,
}

/// Return `true` if `exe_name_lower` is a core Windows system binary that should be skipped.
pub(crate) fn is_skipped_system_exe(exe_name_lower: &str) -> bool {
    SKIPPED_SYSTEM_EXES.contains(&exe_name_lower)
}

/// Resolve Windows Known Folder `{GUID}` prefixes in `NotifyIconSettings\ExecutablePath`
/// into standard filesystem paths.
pub(crate) fn normalize_known_folder_path(raw_path: &str) -> String {
    let trimmed = raw_path.trim().trim_matches('"');
    if !trimmed.starts_with('{') {
        return trimmed.to_string();
    }
    let Some(close_idx) = trimmed.find('}') else {
        return trimmed.to_string();
    };

    let guid_upper = trimmed[..=close_idx].to_ascii_uppercase();
    let rest = &trimmed[close_idx + 1..];

    let base: Option<String> = match guid_upper.as_str() {
        // FOLDERID_ProgramFilesX64 / FOLDERID_ProgramFiles
        "{6D809377-6AF0-444B-8957-A3773F02200E}" | "{905E63B6-C1BF-494E-B29C-65B732D3D21A}" => {
            Some(
                std::env::var("ProgramFiles")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| r"C:\Program Files".to_string()),
            )
        }
        // FOLDERID_ProgramFilesX86
        "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}" => Some(
            std::env::var("ProgramFiles(x86)")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| r"C:\Program Files (x86)".to_string()),
        ),
        // FOLDERID_System
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}" => Some(r"C:\Windows\System32".to_string()),
        // FOLDERID_SystemX86
        "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}" => Some(r"C:\Windows\SysWOW64".to_string()),
        // FOLDERID_Windows
        "{F38BF404-1D43-42F2-9305-67DE0B28FC23}" => Some(
            std::env::var("SystemRoot")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| r"C:\Windows".to_string()),
        ),
        // FOLDERID_LocalAppData
        "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}" => std::env::var("LOCALAPPDATA")
            .ok()
            .filter(|s| !s.is_empty()),
        // FOLDERID_RoamingAppData
        "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}" => {
            std::env::var("APPDATA").ok().filter(|s| !s.is_empty())
        }
        // FOLDERID_Profile
        "{5E6C858F-0E22-4760-9AFE-EA3317B67173}" => std::env::var("USERPROFILE")
            .ok()
            .filter(|s| !s.is_empty()),
        _ => None,
    };

    let Some(base) = base else {
        return trimmed.to_string();
    };

    let base_trimmed = base.trim_end_matches(['\\', '/']);
    let rest_trimmed = rest.trim_start_matches(['\\', '/']);
    if rest_trimmed.is_empty() {
        base_trimmed.to_string()
    } else {
        format!(r"{base_trimmed}\{rest_trimmed}")
    }
}

/// Extract the lowercase executable filename (e.g. `"discord.exe"`) from a path or GUID-prefixed path.
pub(crate) fn extract_exe_filename_lower(path: &str) -> Option<String> {
    let trimmed = path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let file_name = trimmed
        .rsplit(['\\', '/'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(file_name.to_ascii_lowercase())
}

/// Derive a clean human-readable app name from `InitialTooltip` or the executable filename stem.
pub(crate) fn derive_friendly_name(tooltip: &str, exe_name: &str) -> String {
    if let Some(first_line) = tooltip
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
    {
        let shortened = first_line
            .split(" - ")
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(first_line);
        if shortened.len() <= 48 {
            return shortened.to_string();
        }
        return shortened.chars().take(48).collect::<String>().trim_end().to_string();
    }

    let stem = Path::new(exe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(exe_name);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => exe_name.to_string(),
    }
}

/// Correlate raw `NotifyIconSettings` records with the live running process snapshot,
/// deduplicating by lowercase executable filename and sorting alphabetically.
pub(crate) fn build_tray_app_entries(
    records: &[RawNotifyIconRecord],
    running_procs: &HashMap<String, RunningProcessInfo>,
) -> Vec<TrayAppEntry> {
    let mut deduped: HashMap<String, TrayAppEntry> = HashMap::new();

    for rec in records {
        let normalized_path = normalize_known_folder_path(&rec.executable_path);
        let Some(exe_lower) = extract_exe_filename_lower(&normalized_path) else {
            continue;
        };
        if is_skipped_system_exe(&exe_lower) {
            continue;
        }
        let Some(proc_info) = running_procs.get(&exe_lower) else {
            continue;
        };

        let resolved_exe_path = proc_info
            .exe_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or(normalized_path);

        let tooltip_clean = rec.initial_tooltip.trim().to_string();
        let name = derive_friendly_name(&tooltip_clean, &exe_lower);
        let tooltip = if tooltip_clean.is_empty() {
            name.clone()
        } else {
            tooltip_clean
        };

        let candidate = TrayAppEntry {
            id: exe_lower.clone(),
            name,
            tooltip,
            exe_path: resolved_exe_path,
            pid: proc_info.pid,
            tray_hwnd: 0,
            uid: 0,
            callback_msg: 0,
            version: 0,
        };

        match deduped.get_mut(&exe_lower) {
            Some(existing) => {
                // Prefer the record that carries a richer non-empty tooltip.
                let existing_has_real_tooltip = !rec.initial_tooltip.trim().is_empty()
                    && existing.tooltip.eq_ignore_ascii_case(&existing.name)
                    && !candidate.tooltip.eq_ignore_ascii_case(&candidate.name);
                if existing_has_real_tooltip
                    || (existing.tooltip.is_empty() && !candidate.tooltip.is_empty())
                {
                    *existing = candidate;
                }
            }
            None => {
                deduped.insert(exe_lower, candidate);
            }
        }
    }

    let mut entries: Vec<TrayAppEntry> = deduped.into_values().collect();
    entries.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    entries
}

/// Scan the live Windows System Tray for currently running applications.
/// Reads live `ToolbarWindow32` notification icons first (so left/right clicks forward
/// real Win32 tray callback messages), and merges with `NotifyIconSettings` for Win11 XAML icons.
pub fn list_running_tray_apps() -> Vec<TrayAppEntry> {
    #[cfg(windows)]
    {
        let running = snapshot_running_processes();
        if running.is_empty() {
            return Vec::new();
        }
        let records = read_notify_icon_settings_records();
        let mut entries = build_tray_app_entries(&records, &running);
        let mut by_id: HashMap<String, TrayAppEntry> =
            entries.into_iter().map(|e| (e.id.clone(), e)).collect();

        // Merge legacy ToolbarWindow32 icons (Windows 10 / 11 21H2)
        for live in read_live_toolbar_tray_icons(&running) {
            by_id
                .entry(live.id.clone())
                .and_modify(|existing| {
                    existing.tray_hwnd = live.tray_hwnd;
                    existing.uid = live.uid;
                    existing.callback_msg = live.callback_msg;
                    if live.pid != 0 {
                        existing.pid = live.pid;
                    }
                    if !live.exe_path.is_empty() {
                        existing.exe_path = live.exe_path.clone();
                    }
                })
                .or_insert(live);
        }

        // Merge live Shell_TrayWnd proxy icons (Lucent-style, works on Windows 11 22H2/23H2/24H2!)
        for live in crate::tray_host::live_icons() {
            let name = derive_friendly_name(&live.tip, &live.exe_lower);
            let tooltip = if live.tip.is_empty() {
                name.clone()
            } else {
                live.tip.clone()
            };
            by_id
                .entry(live.exe_lower.clone())
                .and_modify(|existing| {
                    if live.callback_msg != 0 || existing.callback_msg == 0 {
                        existing.tray_hwnd = live.hwnd;
                        existing.uid = live.uid;
                        existing.callback_msg = live.callback_msg;
                        existing.version = live.version;
                    }
                    if live.pid != 0 {
                        existing.pid = live.pid;
                    }
                    if !live.exe_path.is_empty() {
                        existing.exe_path = live.exe_path.clone();
                    }
                    if !live.tip.is_empty() {
                        existing.tooltip = tooltip.clone();
                        existing.name = name.clone();
                    }
                })
                .or_insert(TrayAppEntry {
                    id: live.exe_lower,
                    name,
                    tooltip,
                    exe_path: live.exe_path,
                    pid: live.pid,
                    tray_hwnd: live.hwnd,
                    uid: live.uid,
                    callback_msg: live.callback_msg,
                    version: live.version,
                });
        }

        entries = by_id.into_values().collect();
        entries.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        entries
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Check whether `(tray_hwnd, callback_msg)` can receive native Win32 tray clicks.
pub fn can_send_tray_icon_click(tray_hwnd: isize, callback_msg: u32) -> bool {
    crate::tray_host::can_send_click(tray_hwnd, callback_msg)
}

/// Grant foreground permission to the tray icon's owning process before dismissing our popup.
pub fn prepare_tray_icon_foreground(tray_hwnd: isize, pid: u32) {
    crate::tray_host::allow_foreground_for_hwnd(tray_hwnd, pid);
}

/// Forward a real Win32 Notification Area mouse click (left or right) to a tray icon's owner HWND
/// using the exact `NOTIFYICON_VERSION` (v0/v3/v4) protocol at the current cursor position.
pub fn send_tray_icon_click(
    tray_hwnd: isize,
    pid: u32,
    uid: u32,
    callback_msg: u32,
    version: u32,
    right_click: bool,
) -> bool {
    let kind = if right_click {
        crate::tray_host::TrayClick::Right
    } else {
        crate::tray_host::TrayClick::Left
    };
    crate::tray_host::send_click(tray_hwnd, pid, callback_msg, version, uid, kind)
}

/// Open the native Windows 11/10 System Tray overflow flyout directly.
pub fn open_native_windows_tray_overflow() -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
            VK_B, VK_LWIN, VK_RETURN,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowW, SetForegroundWindow, ShowWindow, ASFW_ANY,
            SW_SHOW,
        };

        // Try direct native Windows 11 / 10 overflow window first
        for class in [
            "TopLevelWindowForOverflowXamlIsland",
            "NotifyIconOverflowWindow",
        ] {
            let wide: Vec<u16> = class.encode_utf16().chain(std::iter::once(0)).collect();
            if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(wide.as_ptr()), PCWSTR::null()) } {
                if !hwnd.0.is_null() {
                    unsafe {
                        let _ = AllowSetForegroundWindow(ASFW_ANY);
                        let _ = ShowWindow(hwnd, SW_SHOW);
                        let _ = SetForegroundWindow(hwnd);
                    }
                    return true;
                }
            }
        }

        // Fallback: Win+B (focus system tray chevron) + Enter on a detached thread
        std::thread::spawn(|| {
            let key_input = |vk: VIRTUAL_KEY, up: bool| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: if up {
                            KEYEVENTF_KEYUP
                        } else {
                            Default::default()
                        },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let chord = [
                key_input(VK_LWIN, false),
                key_input(VK_B, false),
                key_input(VK_B, true),
                key_input(VK_LWIN, true),
            ];
            unsafe {
                SendInput(&chord, std::mem::size_of::<INPUT>() as i32);
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
            let enter = [key_input(VK_RETURN, false), key_input(VK_RETURN, true)];
            unsafe {
                SendInput(&enter, std::mem::size_of::<INPUT>() as i32);
            }
        });
        true
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn read_live_toolbar_tray_icons(
    running: &HashMap<String, RunningProcessInfo>,
) -> Vec<TrayAppEntry> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, FindWindowW, GetWindowThreadProcessId, SendMessageW,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn ReadProcessMemory(
            hprocess: *mut core::ffi::c_void,
            lpbaseaddress: *const core::ffi::c_void,
            lpbuffer: *mut core::ffi::c_void,
            nsize: usize,
            lpnumberofbytesread: *mut usize,
        ) -> i32;
    }

    const TB_BUTTONCOUNT: u32 = 0x0418;
    const TB_GETBUTTON: u32 = 0x0417;

    #[repr(C)]
    #[derive(Default)]
    struct TbButton64 {
        i_bitmap: i32,
        id_command: i32,
        fs_state: u8,
        fs_style: u8,
        b_reserved: [u8; 6],
        dw_data: usize,
        i_string: isize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct TrayData64 {
        hwnd: usize,
        uid: u32,
        callback_msg: u32,
        reserved: [u32; 2],
        hicon: usize,
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

    let mut toolbars: Vec<HWND> = Vec::new();
    unsafe {
        if let Ok(shell) = FindWindowW(PCWSTR(wide("Shell_TrayWnd").as_ptr()), PCWSTR::null()) {
            if let Ok(notify) = FindWindowExW(
                shell,
                HWND::default(),
                PCWSTR(wide("TrayNotifyWnd").as_ptr()),
                PCWSTR::null(),
            ) {
                if let Ok(pager) = FindWindowExW(
                    notify,
                    HWND::default(),
                    PCWSTR(wide("SysPager").as_ptr()),
                    PCWSTR::null(),
                ) {
                    if let Ok(tb) = FindWindowExW(
                        pager,
                        HWND::default(),
                        PCWSTR(wide("ToolbarWindow32").as_ptr()),
                        PCWSTR::null(),
                    ) {
                        toolbars.push(tb);
                    }
                }
            }
        }
        if let Ok(overflow) = FindWindowW(
            PCWSTR(wide("NotifyIconOverflowWindow").as_ptr()),
            PCWSTR::null(),
        ) {
            if let Ok(tb) = FindWindowExW(
                overflow,
                HWND::default(),
                PCWSTR(wide("ToolbarWindow32").as_ptr()),
                PCWSTR::null(),
            ) {
                toolbars.push(tb);
            }
        }
    }

    let mut out = Vec::new();
    let pid_to_info: HashMap<u32, (&String, &RunningProcessInfo)> =
        running.iter().map(|(k, v)| (v.pid, (k, v))).collect();

    for tb in toolbars {
        if tb.0.is_null() {
            continue;
        }
        let mut explorer_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(tb, Some(&mut explorer_pid));
        }
        if explorer_pid == 0 {
            continue;
        }
        let Ok(hproc) = (unsafe {
            OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ, false, explorer_pid)
        }) else {
            continue;
        };
        let count = unsafe { SendMessageW(tb, TB_BUTTONCOUNT, WPARAM(0), LPARAM(0)).0 } as usize;
        if count == 0 || count > 128 {
            unsafe {
                let _ = CloseHandle(hproc);
            }
            continue;
        }
        let remote = unsafe {
            VirtualAllocEx(
                hproc,
                None,
                std::mem::size_of::<TbButton64>(),
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if remote.is_null() {
            unsafe {
                let _ = CloseHandle(hproc);
            }
            continue;
        }

        for idx in 0..count {
            let ok = unsafe {
                SendMessageW(tb, TB_GETBUTTON, WPARAM(idx), LPARAM(remote as isize)).0 != 0
            };
            if !ok {
                continue;
            }
            let mut btn = TbButton64::default();
            let mut read = 0usize;
            if unsafe {
                ReadProcessMemory(
                    hproc.0,
                    remote,
                    &mut btn as *mut _ as *mut core::ffi::c_void,
                    std::mem::size_of::<TbButton64>(),
                    &mut read,
                )
            } == 0
                || btn.dw_data == 0
            {
                continue;
            }
            let mut tdata = TrayData64::default();
            if unsafe {
                ReadProcessMemory(
                    hproc.0,
                    btn.dw_data as *const core::ffi::c_void,
                    &mut tdata as *mut _ as *mut core::ffi::c_void,
                    std::mem::size_of::<TrayData64>(),
                    &mut read,
                )
            } == 0
                || tdata.hwnd == 0
            {
                continue;
            }

            let mut owner_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(
                    HWND(tdata.hwnd as *mut core::ffi::c_void),
                    Some(&mut owner_pid),
                );
            }
            if owner_pid == 0 {
                continue;
            }
            let Some((exe_lower, info)) = pid_to_info.get(&owner_pid) else {
                continue;
            };
            if is_skipped_system_exe(exe_lower) {
                continue;
            }
            let exe_path = info.exe_path.clone().unwrap_or_default();
            let name = derive_friendly_name("", exe_lower);
            out.push(TrayAppEntry {
                id: (*exe_lower).clone(),
                name: name.clone(),
                tooltip: name,
                exe_path,
                pid: owner_pid,
                tray_hwnd: tdata.hwnd as isize,
                uid: tdata.uid,
                callback_msg: tdata.callback_msg,
                version: 0,
            });
        }

        unsafe {
            let _ = VirtualFreeEx(hproc, remote, 0, MEM_RELEASE);
            let _ = CloseHandle(hproc);
        }
    }

    out
}

/// Bring a running tray app to the foreground by restoring its top-level window if present,
/// or launching `exe_path` via `ShellExecuteW` (which surfaces single-instance tray apps).
pub fn activate_tray_app(pid: u32, exe_path: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, IsIconic, SetForegroundWindow, ShowWindow, ASFW_ANY,
            SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
        };

        if pid != 0 {
            if let Some(hwnd) = find_top_level_window_for_pid(pid) {
                unsafe {
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    let _ = SetForegroundWindow(hwnd);
                }
                return true;
            }
        }

        let trimmed = exe_path.trim();
        if trimmed.is_empty() {
            return false;
        }
        let open_wide: Vec<u16> = "open\0".encode_utf16().collect();
        let path_wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        let res = unsafe {
            ShellExecuteW(
                HWND::default(),
                PCWSTR(open_wide.as_ptr()),
                PCWSTR(path_wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        (res.0 as isize) > 32
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, exe_path);
        false
    }
}

#[cfg(windows)]
fn snapshot_running_processes() -> HashMap<String, RunningProcessInfo> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return HashMap::new();
    };

    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut procs: HashMap<String, RunningProcessInfo> = HashMap::new();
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
            let key = name.to_ascii_lowercase();
            if !key.is_empty() && !is_skipped_system_exe(&key) {
                let mut full_path: Option<String> = None;
                if let Ok(hproc) =
                    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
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
                        full_path = Some(String::from_utf16_lossy(&buf[..len as usize]));
                    }
                }

                procs
                    .entry(key)
                    .and_modify(|existing| {
                        if existing.exe_path.is_none() && full_path.is_some() {
                            existing.pid = pid;
                            existing.exe_path = full_path.clone();
                        }
                    })
                    .or_insert(RunningProcessInfo {
                        pid,
                        exe_path: full_path,
                    });
            }
        }
        has_entry = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
    }

    unsafe {
        let _ = CloseHandle(snap);
    }
    procs
}

#[cfg(windows)]
fn read_notify_icon_settings_records() -> Vec<RawNotifyIconRecord> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    const ROOT_PATH: &str = r"Control Panel\NotifyIconSettings";
    let root_wide: Vec<u16> = ROOT_PATH.encode_utf16().chain(std::iter::once(0)).collect();
    let mut root_key = HKEY::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(root_wide.as_ptr()),
            0,
            KEY_READ,
            &mut root_key,
        )
    };
    if open_res.is_err() {
        return Vec::new();
    }

    let mut records = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        let enum_res = unsafe {
            RegEnumKeyExW(
                root_key,
                index,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        index += 1;

        if enum_res == ERROR_NO_MORE_ITEMS || enum_res.is_err() {
            break;
        }
        if name_len == 0 {
            continue;
        }

        let mut sub_key = HKEY::default();
        let sub_open = unsafe {
            RegOpenKeyExW(
                root_key,
                PCWSTR(name_buf.as_ptr()),
                0,
                KEY_READ,
                &mut sub_key,
            )
        };
        if sub_open.is_err() {
            continue;
        }

        let executable_path = reg_query_string_value(sub_key, "ExecutablePath").unwrap_or_default();
        let initial_tooltip = reg_query_string_value(sub_key, "InitialTooltip").unwrap_or_default();
        unsafe {
            let _ = RegCloseKey(sub_key);
        }

        if !executable_path.trim().is_empty() {
            records.push(RawNotifyIconRecord {
                executable_path,
                initial_tooltip,
            });
        }
    }

    unsafe {
        let _ = RegCloseKey(root_key);
    }
    records
}

#[cfg(windows)]
fn reg_query_string_value(hkey: windows::Win32::System::Registry::HKEY, name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegQueryValueExW, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    let name_wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut value_type = REG_VALUE_TYPE::default();
    let mut byte_len = 0u32;

    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_wide.as_ptr()),
            None,
            Some(&mut value_type),
            None,
            Some(&mut byte_len),
        )
    };
    if res.is_err() || byte_len < 2 || (value_type != REG_SZ && value_type != REG_EXPAND_SZ) {
        return None;
    }

    let mut buf = vec![0u16; (byte_len as usize + 1) / 2];
    let res2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_wide.as_ptr()),
            None,
            Some(&mut value_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        )
    };
    if res2.is_err() {
        return None;
    }

    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(windows)]
fn find_top_level_window_for_pid(target_pid: u32) -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
    };

    struct SearchState {
        target_pid: u32,
        primary: Option<HWND>,
        fallback: Option<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam.0 as *mut SearchState);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != state.target_pid {
            return BOOL(1);
        }

        let visible_or_iconic = IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool();
        if !visible_or_iconic {
            return BOOL(1);
        }

        let has_owner = GetWindow(hwnd, GW_OWNER)
            .map(|h| !h.0.is_null())
            .unwrap_or(false);
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let is_tool = (ex_style & WS_EX_TOOLWINDOW.0) != 0;

        if !has_owner && !is_tool {
            state.primary = Some(hwnd);
            return BOOL(0);
        }

        if state.fallback.is_none() {
            state.fallback = Some(hwnd);
        }
        BOOL(1)
    }

    let mut state = SearchState {
        target_pid,
        primary: None,
        fallback: None,
    };
    let _ = unsafe { EnumWindows(Some(enum_proc), LPARAM(&mut state as *mut _ as isize)) };
    state.primary.or(state.fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_known_folder_guid_prefixes() {
        let pf = normalize_known_folder_path(
            r"{6D809377-6AF0-444B-8957-A3773F02200E}\ShareX\ShareX.exe",
        );
        assert!(pf.ends_with(r"\ShareX\ShareX.exe"));
        assert!(!pf.starts_with('{'));

        let pfx86 = normalize_known_folder_path(
            r"{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}\Steam\steam.exe",
        );
        assert!(pfx86.ends_with(r"\Steam\steam.exe"));
        assert!(!pfx86.starts_with('{'));

        let sys32 = normalize_known_folder_path(
            r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\SecurityHealthSystray.exe",
        );
        assert_eq!(sys32, r"C:\Windows\System32\SecurityHealthSystray.exe");

        let win = normalize_known_folder_path(
            r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\notepad.exe",
        );
        assert!(win.ends_with(r"\notepad.exe"));
        assert!(!win.starts_with('{'));

        let plain = normalize_known_folder_path(r"C:\Tools\Discord\Discord.exe");
        assert_eq!(plain, r"C:\Tools\Discord\Discord.exe");
    }

    #[test]
    fn extracts_lowercase_exe_filename() {
        assert_eq!(
            extract_exe_filename_lower(
                r"{6D809377-6AF0-444B-8957-A3773F02200E}\Discord\Discord.exe"
            )
            .as_deref(),
            Some("discord.exe")
        );
        assert_eq!(
            extract_exe_filename_lower(r#""C:\Program Files\Spotify\Spotify.EXE""#).as_deref(),
            Some("spotify.exe")
        );
        assert_eq!(
            extract_exe_filename_lower("/opt/apps/Telegram.exe").as_deref(),
            Some("telegram.exe")
        );
        assert_eq!(extract_exe_filename_lower("   "), None);
    }

    #[test]
    fn deduplicates_filters_running_and_sorts_entries() {
        let mut running = HashMap::new();
        running.insert(
            "discord.exe".to_string(),
            RunningProcessInfo {
                pid: 4100,
                exe_path: Some(r"C:\Users\Alice\AppData\Local\Discord\Discord.exe".to_string()),
            },
        );
        running.insert(
            "steam.exe".to_string(),
            RunningProcessInfo {
                pid: 2200,
                exe_path: Some(r"C:\Program Files (x86)\Steam\steam.exe".to_string()),
            },
        );
        running.insert(
            "explorer.exe".to_string(),
            RunningProcessInfo {
                pid: 1000,
                exe_path: Some(r"C:\Windows\explorer.exe".to_string()),
            },
        );

        let records = vec![
            RawNotifyIconRecord {
                executable_path: r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Steam\steam.exe"
                    .to_string(),
                initial_tooltip: "Steam".to_string(),
            },
            RawNotifyIconRecord {
                executable_path: r"C:\OldPath\Discord.exe".to_string(),
                initial_tooltip: "".to_string(),
            },
            RawNotifyIconRecord {
                executable_path: r"C:\Users\Alice\AppData\Local\Discord\Discord.exe".to_string(),
                initial_tooltip: "Discord - Online".to_string(),
            },
            // Not running — should be excluded.
            RawNotifyIconRecord {
                executable_path: r"C:\Program Files\Spotify\Spotify.exe".to_string(),
                initial_tooltip: "Spotify".to_string(),
            },
            // Core Windows binary — should be excluded.
            RawNotifyIconRecord {
                executable_path: r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\explorer.exe".to_string(),
                initial_tooltip: "Explorer".to_string(),
            },
        ];

        let entries = build_tray_app_entries(&records, &running);
        assert_eq!(entries.len(), 2);

        assert_eq!(entries[0].id, "discord.exe");
        assert_eq!(entries[0].name, "Discord");
        assert_eq!(entries[0].tooltip, "Discord - Online");
        assert_eq!(entries[0].pid, 4100);
        assert_eq!(
            entries[0].exe_path,
            r"C:\Users\Alice\AppData\Local\Discord\Discord.exe"
        );

        assert_eq!(entries[1].id, "steam.exe");
        assert_eq!(entries[1].name, "Steam");
        assert_eq!(entries[1].pid, 2200);
    }
}
