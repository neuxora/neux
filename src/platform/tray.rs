//! Pure Win32 system tray icon (`Shell_NotifyIconW`) + native popup menu (`CreatePopupMenu` / `TrackPopupMenuEx`).

use crate::platform::events::{TrayCommand, WM_APP_TRAY};
use crate::platform::monitors::MonitorInfo;
use crate::services::i18n;
use crate::services::store::SettingsState;

const TRAY_ICON_ID: u32 = 1;

// Menu command IDs
const CMD_MINIMAL: u32 = 1001;
const CMD_STYLE_CLASSIC: u32 = 1002;
const CMD_STYLE_FLOATING: u32 = 1003;
const CMD_GLASS: u32 = 1004;
const CMD_MASCOT: u32 = 1005;
const CMD_SIZE_AUTO: u32 = 1010;
const CMD_SIZE_100: u32 = 1011;
const CMD_SIZE_115: u32 = 1012;
const CMD_SIZE_130: u32 = 1013;
const CMD_SIZE_150: u32 = 1014;
const CMD_MON_PRIMARY: u32 = 1020;
const CMD_MON_FOLLOW: u32 = 1021;
const CMD_MON_SPECIFIC_BASE: u32 = 1100;
const CMD_AUTOSTART: u32 = 1030;
const CMD_SETTINGS: u32 = 1040;
const CMD_RESTORE_TASKBAR: u32 = 1045;
const CMD_EXIT: u32 = 1099;

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Register the `TaskbarCreated` message ID so the tray icon can be re-added if Explorer restarts.
#[cfg(windows)]
pub fn register_taskbar_created_message() -> u32 {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
    let name = wide("TaskbarCreated");
    unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
}

/// Add the Neux icon to the Windows notification area.
#[cfg(windows)]
pub fn add_tray_icon(hwnd: windows::Win32::Foundation::HWND) -> Result<(), String> {
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NOTIFYICONDATAW,
    };

    unsafe {
        let icon = crate::render::branding::load_app_icon(16);
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: icon,
            ..Default::default()
        };

        let tip: Vec<u16> = "Neux".encode_utf16().collect();
        for (dst, src) in nid.szTip.iter_mut().zip(tip.iter()) {
            *dst = *src;
        }

        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            return Err("Shell_NotifyIconW(NIM_ADD) failed".to_string());
        }
        Ok(())
    }
}

/// Remove the Neux icon from the Windows notification area on exit.
#[cfg(windows)]
pub fn remove_tray_icon(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// Show the native Win32 context menu at the cursor and return the selected `TrayCommand`, if any.
#[cfg(windows)]
pub fn show_tray_context_menu(
    hwnd: windows::Win32::Foundation::HWND,
    settings: &SettingsState,
    monitors: &[MonitorInfo],
    autostart_enabled: bool,
) -> Option<TrayCommand> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
        TrackPopupMenuEx, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
        TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
    };

    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let style_menu = CreatePopupMenu().ok()?;
        let size_menu = CreatePopupMenu().ok()?;
        let display_menu = CreatePopupMenu().ok()?;
        let lang = i18n::language_from_settings(settings);
        let t = i18n::strings(lang);

        let checked = |b: bool| if b { MF_STRING | MF_CHECKED } else { MF_STRING | MF_UNCHECKED };

        let lbl_settings = wide(t.tray_settings);
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS as usize, PCWSTR(lbl_settings.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        // Minimal notch
        let lbl = wide(t.tray_minimal_notch);
        let _ = AppendMenuW(menu, checked(settings.general.minimal), CMD_MINIMAL as usize, PCWSTR(lbl.as_ptr()));

        // Style submenu (Classic / Floating)
        let is_floating = settings.appearance.notch_style.eq_ignore_ascii_case("floating");
        let lbl_c = wide(t.tray_classic_top_edge);
        let lbl_f = wide(t.tray_floating_offset);
        let _ = AppendMenuW(style_menu, checked(!is_floating), CMD_STYLE_CLASSIC as usize, PCWSTR(lbl_c.as_ptr()));
        let _ = AppendMenuW(style_menu, checked(is_floating), CMD_STYLE_FLOATING as usize, PCWSTR(lbl_f.as_ptr()));
        let lbl_style = wide(t.tray_notch_style);
        let _ = AppendMenuW(menu, MF_POPUP, style_menu.0 as usize, PCWSTR(lbl_style.as_ptr()));

        // Frosted Glass & Mascot
        let lbl_glass = wide(t.tray_frosted_glass);
        let _ = AppendMenuW(menu, checked(settings.appearance.glass), CMD_GLASS as usize, PCWSTR(lbl_glass.as_ptr()));
        let lbl_mascot = wide(t.tray_neux_mascot);
        let _ = AppendMenuW(menu, checked(settings.general.mascot), CMD_MASCOT as usize, PCWSTR(lbl_mascot.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        // Notch size submenu
        let cur_size = settings.general.size.as_str();
        for (id, label, key) in [
            (CMD_SIZE_AUTO, t.opt_auto, "auto"),
            (CMD_SIZE_100, t.opt_small_100, "100"),
            (CMD_SIZE_115, t.opt_medium_115, "115"),
            (CMD_SIZE_130, t.opt_large_130, "130"),
            (CMD_SIZE_150, t.opt_extra_large_150, "150"),
        ] {
            let l = wide(label);
            let _ = AppendMenuW(size_menu, checked(cur_size.eq_ignore_ascii_case(key)), id as usize, PCWSTR(l.as_ptr()));
        }
        let lbl_size = wide(t.tray_notch_size);
        let _ = AppendMenuW(menu, MF_POPUP, size_menu.0 as usize, PCWSTR(lbl_size.as_ptr()));

        // Display monitor submenu
        let mode = settings.display.monitor_mode.as_str();
        let lbl_p = wide(t.opt_main_display);
        let lbl_fc = wide(t.opt_follow_cursor);
        let _ = AppendMenuW(display_menu, checked(mode == "primary"), CMD_MON_PRIMARY as usize, PCWSTR(lbl_p.as_ptr()));
        let _ = AppendMenuW(display_menu, checked(mode == "follow_cursor"), CMD_MON_FOLLOW as usize, PCWSTR(lbl_fc.as_ptr()));
        if !monitors.is_empty() {
            let _ = AppendMenuW(display_menu, MF_SEPARATOR, 0, PCWSTR::null());
            for (idx, mon) in monitors.iter().enumerate() {
                let is_sel = mode == "specific"
                    && settings.display.specific_monitor_id.as_deref() == Some(mon.id.as_str());
                let title = if mon.is_primary {
                    i18n::format(t.display_primary, &[&(idx + 1), &mon.width, &mon.height])
                } else {
                    i18n::format(t.display, &[&(idx + 1), &mon.width, &mon.height])
                };
                let l = wide(&title);
                let _ = AppendMenuW(
                    display_menu,
                    checked(is_sel),
                    (CMD_MON_SPECIFIC_BASE + idx as u32) as usize,
                    PCWSTR(l.as_ptr()),
                );
            }
        }
        let lbl_disp = wide(t.tray_display);
        let _ = AppendMenuW(menu, MF_POPUP, display_menu.0 as usize, PCWSTR(lbl_disp.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        // Start with Windows
        let lbl_auto = wide(t.row_start_with_windows);
        let _ = AppendMenuW(menu, checked(autostart_enabled), CMD_AUTOSTART as usize, PCWSTR(lbl_auto.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        // Emergency restore native Windows taskbar
        let lbl_restore = wide(t.tray_restore_taskbar);
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_RESTORE_TASKBAR as usize,
            PCWSTR(lbl_restore.as_ptr()),
        );

        // Exit
        let lbl_exit = wide(t.tray_exit);
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, PCWSTR(lbl_exit.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
        let _ = DestroyMenu(menu);

        if cmd.0 <= 0 {
            return None;
        }
        let cmd_id = cmd.0 as u32;
        match cmd_id {
            CMD_MINIMAL => Some(TrayCommand::ToggleMinimal),
            CMD_STYLE_CLASSIC => Some(TrayCommand::SetNotchStyle("classic".to_string())),
            CMD_STYLE_FLOATING => Some(TrayCommand::SetNotchStyle("floating".to_string())),
            CMD_GLASS => Some(TrayCommand::ToggleGlass),
            CMD_MASCOT => Some(TrayCommand::ToggleMascot),
            CMD_SIZE_AUTO => Some(TrayCommand::SetNotchSize("auto".to_string())),
            CMD_SIZE_100 => Some(TrayCommand::SetNotchSize("100".to_string())),
            CMD_SIZE_115 => Some(TrayCommand::SetNotchSize("115".to_string())),
            CMD_SIZE_130 => Some(TrayCommand::SetNotchSize("130".to_string())),
            CMD_SIZE_150 => Some(TrayCommand::SetNotchSize("150".to_string())),
            CMD_MON_PRIMARY => Some(TrayCommand::SetMonitorPrimary),
            CMD_MON_FOLLOW => Some(TrayCommand::SetMonitorFollowCursor),
            CMD_AUTOSTART => Some(TrayCommand::ToggleAutostart),
            CMD_SETTINGS => Some(TrayCommand::OpenSettings),
            CMD_RESTORE_TASKBAR => Some(TrayCommand::RestoreWindowsTaskbar),
            CMD_EXIT => Some(TrayCommand::Exit),
            id if id >= CMD_MON_SPECIFIC_BASE => {
                let idx = (id - CMD_MON_SPECIFIC_BASE) as usize;
                monitors
                    .get(idx)
                    .map(|m| TrayCommand::SetMonitorSpecific(m.id.clone()))
            }
            _ => None,
        }
    }
}
