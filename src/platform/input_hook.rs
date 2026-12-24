use serde::Serialize;
use std::sync::Arc;
use crate::platform::events::{AppEvent, EventBus, OverlayRuntimeState};
use crate::services::store::SettingsStore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageNavPayload {
    /// "prev" | "next"
    pub direction: String,
}

/// Spawn global hotkey (`Ctrl+Alt+Space`, `Ctrl+Alt+T`) and `WH_KEYBOARD_LL` listener thread.
pub fn spawn_input_hook(
    bus: EventBus,
    overlay_state: Arc<OverlayRuntimeState>,
    settings_store: Arc<SettingsStore>,
) {
    std::thread::Builder::new()
        .name("neux-input-hook".to_string())
        .spawn(move || {
            #[cfg(windows)]
            run_win32_input_hook(bus, overlay_state, settings_store);
            #[cfg(not(windows))]
            {
                let _ = (bus, overlay_state, settings_store);
            }
        })
        .ok();
}

#[cfg(windows)]
fn run_win32_input_hook(
    bus: EventBus,
    overlay_state: Arc<OverlayRuntimeState>,
    settings_store: Arc<SettingsStore>,
) {
    use std::sync::OnceLock;
    use std::time::Duration;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, GetKeyboardLayout, RegisterHotKey, UnregisterHotKey,
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_CAPITAL, VK_CONTROL, VK_LEFT, VK_LWIN, VK_MENU,
        VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW,
        GetWindowThreadProcessId, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
        HHOOK, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, MSG, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP,
        WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use crate::platform::system_hud::{
        emit_caps_lock_hud, emit_input_language_hud, emit_volume_hud, HudEventPayload,
    };
    use crate::platform::windows_osd::{
        adjust_wasapi_volume, should_suppress_volume_key, toggle_wasapi_mute, volume_step_fraction,
    };

    const HOTKEY_ASK_XARR: i32 = 0x4E41; // Ctrl+Alt+Space
    const HOTKEY_SMART_OCR: i32 = 0x4E42; // Ctrl+Alt+T
    const HOTKEY_SPOTLIGHT: i32 = 0x4E43; // Ctrl+Space

    struct HookCtx {
        bus: EventBus,
        overlay_state: Arc<OverlayRuntimeState>,
        settings_store: Arc<SettingsStore>,
    }

    static HOOK_CTX: OnceLock<HookCtx> = OnceLock::new();
    let _ = HOOK_CTX.set(HookCtx {
        bus: bus.clone(),
        overlay_state,
        settings_store,
    });

    fn is_down(vk: u16) -> bool {
        unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
    }

    fn current_input_lang_label() -> String {
        unsafe {
            let fg = GetForegroundWindow();
            let tid = if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            let hkl = GetKeyboardLayout(tid);
            let lang_id = (hkl.0 as usize & 0xFFFF) as u16;
            match lang_id & 0x03FF {
                0x09 => "ENG".to_string(),
                0x21 => "IND".to_string(),
                0x11 => "JPN".to_string(),
                0x12 => "KOR".to_string(),
                0x04 => "ZHO".to_string(),
                0x0C => "FRA".to_string(),
                0x07 => "DEU".to_string(),
                0x0A => "ESP".to_string(),
                0x19 => "RUS".to_string(),
                0x01 => "ARA".to_string(),
                _ => format!("0x{lang_id:04X}"),
            }
        }
    }

    unsafe extern "system" fn ll_keyboard_proc(
        n_code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if n_code >= 0 {
            let msg = wparam.0 as u32;
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let vk = kb.vkCode as u16;

            // Neux Alt+Tab switcher (no-op unless the Dock has armed it).
            let is_key_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let swallow = neux_dock::alt_tab::on_key(
                vk,
                is_key_down,
                neux_dock::alt_tab::KeyMods {
                    alt: (kb.flags & LLKHF_ALTDOWN).0 != 0,
                    shift: is_down(VK_SHIFT.0),
                    ctrl_or_win: is_down(VK_CONTROL.0)
                        || is_down(VK_LWIN.0)
                        || is_down(VK_RWIN.0),
                },
            );
            if swallow {
                return LRESULT(1);
            }
            if neux_dock::alt_tab::session_active() {
                // Shift+Tab inside the switcher is not a keyboard-layout chord.
                return CallNextHookEx(HHOOK::default(), n_code, wparam, lparam);
            }

            // Swallow matching key-up for intercepted hardware volume keys so Windows/apps never see an orphan keyup.
            if (msg == WM_KEYUP || msg == WM_SYSKEYUP)
                && (vk == VK_VOLUME_UP.0 || vk == VK_VOLUME_DOWN.0 || vk == VK_VOLUME_MUTE.0)
            {
                if let Some(ctx) = HOOK_CTX.get() {
                    if should_suppress_volume_key(&ctx.settings_store.get()) {
                        return LRESULT(1);
                    }
                }
            }

            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if let Some(ctx) = HOOK_CTX.get() {
                    // 1. Volume keys -> either intercept & control WASAPI directly (0ms flicker, hides native OSD)
                    //    or pass through to Windows with a delayed WASAPI query.
                    if vk == VK_VOLUME_UP.0 || vk == VK_VOLUME_DOWN.0 || vk == VK_VOLUME_MUTE.0 {
                        let settings = ctx.settings_store.get();
                        if should_suppress_volume_key(&settings) {
                            let step = volume_step_fraction(&settings);
                            let bus_clone = ctx.bus.clone();
                            let is_up = vk == VK_VOLUME_UP.0;
                            let is_down = vk == VK_VOLUME_DOWN.0;
                            std::thread::spawn(move || {
                                let res = if is_up {
                                    adjust_wasapi_volume(step)
                                } else if is_down {
                                    adjust_wasapi_volume(-step)
                                } else {
                                    toggle_wasapi_mute().map(|(l, m)| (l, m, None))
                                };
                                if let Some((level, muted, at_bound)) = res {
                                    bus_clone.emit(AppEvent::Hud(HudEventPayload {
                                        kind: "volume".to_string(),
                                        value: level,
                                        muted: Some(muted),
                                        active: None,
                                        label: Some(format!("{}%", (level * 100.0).round() as u32)),
                                        at_bound,
                                    }));
                                }
                            });
                            return LRESULT(1); // consume key so Windows native volume OSD never opens
                        }

                        let dir = if vk == VK_VOLUME_UP.0 {
                            Some(1)
                        } else if vk == VK_VOLUME_DOWN.0 {
                            Some(-1)
                        } else {
                            None
                        };
                        let bus_clone = ctx.bus.clone();
                        let store_clone = Arc::clone(&ctx.settings_store);
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(35));
                            let settings = store_clone.get();
                            emit_volume_hud(&bus_clone, &settings, dir);
                        });
                    }
                    // 2. Caps Lock -> read toggled state after keydown
                    else if vk == VK_CAPITAL.0 {
                        let bus_clone = ctx.bus.clone();
                        let store_clone = Arc::clone(&ctx.settings_store);
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(25));
                            let active = (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0;
                            let settings = store_clone.get();
                            emit_caps_lock_hud(&bus_clone, &settings, active);
                        });
                    }
                    // 3. Language-switch chords: Win+Space, Alt+Shift, Ctrl+Shift
                    else if (vk == VK_SPACE.0 && (is_down(VK_LWIN.0) || is_down(VK_RWIN.0)))
                        || (vk == VK_SHIFT.0 && (is_down(VK_MENU.0) || is_down(VK_CONTROL.0)))
                        || (vk == VK_MENU.0 && is_down(VK_SHIFT.0))
                    {
                        let bus_clone = ctx.bus.clone();
                        let store_clone = Arc::clone(&ctx.settings_store);
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(60));
                            let label = current_input_lang_label();
                            let settings = store_clone.get();
                            emit_input_language_hud(&bus_clone, &settings, label);
                        });
                    }
                    // 4. Left/Right arrows when island is expanded and not typing in an input
                    else if (vk == VK_LEFT.0 || vk == VK_RIGHT.0)
                        && ctx.overlay_state.is_expanded()
                        && !ctx.overlay_state.is_input_focused()
                        && !is_down(VK_CONTROL.0)
                        && !is_down(VK_MENU.0)
                        && !is_down(VK_SHIFT.0)
                        && !is_down(VK_LWIN.0)
                        && !is_down(VK_RWIN.0)
                    {
                        let direction = if vk == VK_LEFT.0 { "prev" } else { "next" };
                        ctx.bus.emit(AppEvent::PageNav {
                            direction: direction.to_string(),
                        });
                        return LRESULT(1); // consume arrow key
                    }
                }
            }
        }
        CallNextHookEx(HHOOK::default(), n_code, wparam, lparam)
    }

    unsafe {
        let mods = MOD_NOREPEAT | MOD_CONTROL | MOD_ALT;
        let _ = RegisterHotKey(None, HOTKEY_ASK_XARR, mods, VK_SPACE.0 as u32);
        let _ = RegisterHotKey(None, HOTKEY_SMART_OCR, mods, 0x54); // 'T'
        let _ = RegisterHotKey(
            None,
            HOTKEY_SPOTLIGHT,
            MOD_NOREPEAT | MOD_CONTROL,
            VK_SPACE.0 as u32,
        );

        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0).ok();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            // Global hotkeys are swallowed while a text field in the overlay has focus.
            let typing = HOOK_CTX.get().is_some_and(|c| c.overlay_state.is_input_focused());
            if msg.message == WM_HOTKEY && !typing {
                match msg.wParam.0 as i32 {
                    HOTKEY_ASK_XARR => {
                        bus.emit(AppEvent::HotkeyAskXarr);
                    }
                    HOTKEY_SMART_OCR => {
                        bus.emit(AppEvent::HotkeySmartOcr);
                    }
                    HOTKEY_SPOTLIGHT => {
                        bus.emit(AppEvent::ToggleDockSpotlight);
                    }
                    _ => {}
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(h) = hook {
            let _ = UnhookWindowsHookEx(h);
        }
        let _ = UnregisterHotKey(None, HOTKEY_ASK_XARR);
        let _ = UnregisterHotKey(None, HOTKEY_SMART_OCR);
        let _ = UnregisterHotKey(None, HOTKEY_SPOTLIGHT);
    }
}
