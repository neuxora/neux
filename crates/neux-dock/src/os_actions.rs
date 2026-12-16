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
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_LEFT, VK_LWIN,
        VK_RIGHT, VK_RWIN,
    };

    let is_extended = |vk: u16| -> bool {
        vk == VK_LWIN.0 || vk == VK_RWIN.0 || vk == VK_LEFT.0 || vk == VK_RIGHT.0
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

    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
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
}
