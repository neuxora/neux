use super::*;

impl AppState {
    /// Register or update the custom global Spotlight hotkey on the overlay HWND.
    pub(super) fn sync_spotlight_hotkey(&mut self) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_SPACE,
        };
        let desired = self.settings.general.spotlight_hotkey.as_str();
        if self.registered_spotlight_hotkey == desired {
            return;
        }
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_CUSTOM_SPOTLIGHT);
            match desired {
                "alt_space" => {
                    let _ = RegisterHotKey(
                        self.hwnd,
                        HOTKEY_CUSTOM_SPOTLIGHT,
                        MOD_NOREPEAT | MOD_ALT,
                        VK_SPACE.0 as u32,
                    );
                }
                "ctrl_alt_l" => {
                    let _ = RegisterHotKey(
                        self.hwnd,
                        HOTKEY_CUSTOM_SPOTLIGHT,
                        MOD_NOREPEAT | MOD_CONTROL | MOD_ALT,
                        b'L' as u32,
                    );
                }
                _ => {
                    // "ctrl_space" is already registered by input_hook.rs.
                }
            }
        }
        self.registered_spotlight_hotkey = desired.to_string();
    }

    pub(super) fn handle_shortcut_action(&mut self, action_id: &str) {
        use crate::platform::events::PreviewKind;
        use crate::render::pages::PageAction;

        match action_id {
            "ask" => self.open_ask(None),
            "ocr" => self.start_ocr(),
            "color_picker" => self.handle_preview_event(PreviewKind::ColorPicker),
            "mirror" => self.handle_preview_event(PreviewKind::QuickMirror),
            "caffeine" => self.handle_preview_event(PreviewKind::CaffeineToggle),
            "timer_5m" => {
                self.activities.start_timer(
                    Some("5m Timer".to_string()),
                    std::time::Duration::from_secs(300),
                    Instant::now(),
                );
                self.set_expanded(false);
                self.sync_target_springs();
            }
            "mute" => {
                self.toggle_system_mute();
            }
            "settings" => unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    self.hwnd,
                    crate::settings_window::WM_APP_OPEN_SETTINGS,
                    WPARAM(0),
                    LPARAM(0),
                );
            },
            "focus_toggle" => {
                self.handle_page_action(PageAction::FocusToggle);
                return;
            }
            "water_drink" => {
                self.handle_page_action(PageAction::WaterDrink);
                return;
            }
            "new_note" => {
                if let Some(i) = self.visible_pages().iter().position(|p| p == "notes") {
                    self.go_to_page(i, page_dir(self.active_page_idx, i));
                }
                self.notes_focused = true;
                self.begin_input();
            }
            "qr_latest" => {
                if let Some(it) = self
                    .shelf_items
                    .iter()
                    .find(|it| it.kind == "file" && !it.path.is_empty())
                    .cloned()
                {
                    self.stop_mirror();
                    self.stop_qr_share();
                    match self.tokio_rt.block_on(
                        crate::services::qr_share::LocalShareServer::start_file_share(&it.path),
                    ) {
                        Ok(session) => {
                            self.qr_share = Some(session);
                            self.sync_target_springs();
                        }
                        Err(err) => {
                            self.show_transient_popup(
                                PopupEventPayload {
                                    kind: "wifi".to_string(),
                                    title: "QR Share failed".to_string(),
                                    subtitle: err,
                                    level: None,
                                    state: "disconnected".to_string(),
                                },
                                2800,
                            );
                        }
                    }
                } else {
                    self.show_transient_popup(
                        PopupEventPayload {
                            kind: "wifi".to_string(),
                            title: "No file in Shelf".to_string(),
                            subtitle: "Drop a file onto Shelf first".to_string(),
                            level: None,
                            state: "disconnected".to_string(),
                        },
                        2400,
                    );
                }
            }
            _ => {}
        }
        self.render_frame();
    }

    pub(super) fn toggle_system_mute(&mut self) {
        self.music_muted = !self.music_muted;
        unsafe {
            keybd_event(VK_VOLUME_MUTE.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(VK_VOLUME_MUTE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}
