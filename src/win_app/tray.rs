use super::*;

impl AppState {
    pub(super) fn handle_tray_command(&mut self, cmd: TrayCommand) {
        match cmd {
            TrayCommand::ToggleMinimal => {
                let next = !self.settings.general.minimal;
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "general": { "minimal": next } }));
                self.settings = self.settings_store.get();
                self.sync_target_springs();
            }
            TrayCommand::SetNotchStyle(style) => {
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "appearance": { "notchStyle": style } }));
                self.settings = self.settings_store.get();
                self.reposition_and_resize();
                self.sync_target_springs();
            }
            TrayCommand::ToggleGlass => {
                let next = !self.settings.appearance.glass;
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "appearance": { "glass": next } }));
                self.settings = self.settings_store.get();
            }
            TrayCommand::ToggleMascot => {
                let next = !self.settings.general.mascot;
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "general": { "mascot": next } }));
                self.settings = self.settings_store.get();
            }
            TrayCommand::SetNotchSize(size) => {
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "general": { "size": size } }));
                self.settings = self.settings_store.get();
                self.reposition_and_resize();
            }
            TrayCommand::SetMonitorPrimary => {
                let _ = self.settings_store.update_patch(
                    serde_json::json!({ "display": { "monitorMode": "primary", "specificMonitorId": null } }),
                );
                self.settings = self.settings_store.get();
                self.reposition_and_resize();
            }
            TrayCommand::SetMonitorFollowCursor => {
                let _ = self.settings_store.update_patch(
                    serde_json::json!({ "display": { "monitorMode": "follow_cursor" } }),
                );
                self.settings = self.settings_store.get();
                self.reposition_and_resize();
            }
            TrayCommand::SetMonitorSpecific(id) => {
                let _ = self.settings_store.update_patch(
                    serde_json::json!({ "display": { "monitorMode": "specific", "specificMonitorId": id } }),
                );
                self.settings = self.settings_store.get();
                self.reposition_and_resize();
            }
            TrayCommand::ToggleAutostart => {
                let next = !autostart::is_enabled();
                let _ = autostart::set_enabled(next);
                let _ = self
                    .settings_store
                    .update_patch(serde_json::json!({ "general": { "launchAtStartup": next } }));
                self.settings = self.settings_store.get();
            }
            TrayCommand::ToggleExpand => {
                let next = !self.overlay_state.is_expanded();
                self.set_expanded(next);
            }
            TrayCommand::OpenSettings => unsafe {
                // Deferred: the Settings window must not be created while APP is borrowed.
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    self.hwnd,
                    crate::settings_window::WM_APP_OPEN_SETTINGS,
                    WPARAM(0),
                    LPARAM(0),
                );
            },
            TrayCommand::RestoreWindowsTaskbar => {
                self.bus.emit(AppEvent::DockEmergencyRestore);
            }
            TrayCommand::Exit => unsafe {
                self.shutdown_dock_and_restore_shell();
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
                let _ = KillTimer(self.hwnd, TIMER_CLOCK);
                remove_tray_icon(self.hwnd);
                let _ = DestroyWindow(self.hwnd);
                PostQuitMessage(0);
            },
        }
    }
}
