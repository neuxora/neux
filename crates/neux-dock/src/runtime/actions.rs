use super::*;
use crate::tray_apps::TrayAppEntry;
use crate::tray_host::TrayClick;

impl DockApp {
    pub(super) fn execute_switcher_action(&mut self, action: SwitcherAction) {
        match action {
            SwitcherAction::CommitSwitch(hwnd) | SwitcherAction::QuickSwitch(hwnd) => {
                self.switcher_window = None;
                crate::switcher::activate_window(hwnd);
                self.note_foreground(hwnd);
            }
            SwitcherAction::CloseWindow(hwnd) => {
                crate::apps::close_window(hwnd);
                // The panel shrinks with its grid, so let the next sync rebuild the overlay.
                self.switcher_window = None;
            }
            SwitcherAction::Cancelled => {
                self.switcher_window = None;
            }
            _ => {}
        }
    }

    pub(super) fn execute_popup_action(&mut self, action: PopupAction) {
        match action {
            PopupAction::None => {}
            PopupAction::ClosePopup => {
                diag_log("POPUP_ACTION ClosePopup");
                self.popups.close_at(Instant::now());
            }
            PopupAction::LaunchApp { path, args } => {
                diag_log(&format!("POPUP_ACTION LaunchApp path={path}"));
                launch_shell_target(&path, args.as_deref());
            }
            PopupAction::OpenPath(path) => {
                diag_log(&format!("POPUP_ACTION OpenPath path={path}"));
                launch_shell_target(&path, None);
            }
            PopupAction::OpenUrl(url) => {
                diag_log(&format!("POPUP_ACTION OpenUrl url={url}"));
                launch_shell_target(&url, None);
            }
            PopupAction::OpenSettings => {
                diag_log("POPUP_ACTION OpenSettings");
                if let Some(cb) = &self.callbacks.on_open_settings {
                    cb();
                }
            }
            PopupAction::OpenSettingsAt { section } => {
                diag_log(&format!("POPUP_ACTION OpenSettingsAt section={section}"));
                if let Some(cb) = &self.callbacks.on_open_settings_at {
                    cb(section);
                } else if let Some(cb) = &self.callbacks.on_open_settings {
                    cb();
                }
            }
            PopupAction::PowerCommand(power) => {
                diag_log(&format!("POPUP_ACTION PowerCommand power={power:?}"));
                execute_power_action(power);
            }
            PopupAction::SetMasterVolume(vol) => {
                if let Ok(applied) = audio::set_master_volume(vol) {
                    let muted = audio::get_master_volume().map(|(_, m)| m).unwrap_or(false);
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.master_volume = applied.clamp(0.0, 1.0);
                    cc.master_muted = muted;
                    if let Some(cb) = &self.callbacks.on_volume_changed {
                        cb(applied, muted);
                    }
                }
            }
            PopupAction::ToggleMasterMute => {
                diag_log("POPUP_ACTION ToggleMasterMute");
                if let Ok(res) = audio::toggle_master_mute() {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.master_volume = res.volume.clamp(0.0, 1.0);
                    cc.master_muted = res.muted;
                    if let Some(cb) = &self.callbacks.on_volume_changed {
                        cb(res.volume, res.muted);
                    }
                }
            }
            PopupAction::SetDarkMode(on) => {
                diag_log(&format!("POPUP_ACTION SetDarkMode on={on}"));
                os_actions::set_dark_mode_async(on);
            }
            PopupAction::StartTimer { seconds, label } => {
                diag_log(&format!("POPUP_ACTION StartTimer seconds={seconds}"));
                if let Some(cb) = &self.callbacks.on_start_timer {
                    cb(seconds, label);
                }
            }
            PopupAction::AddNote(text) => {
                diag_log(&format!("POPUP_ACTION AddNote len={}", text.len()));
                if let Some(cb) = &self.callbacks.on_add_note {
                    cb(text);
                }
            }
            PopupAction::SetAppVolume { pid, volume } => {
                let _ = audio::set_pid_volume(pid, volume);
            }
            PopupAction::ToggleAppMute(pid) => {
                diag_log(&format!("POPUP_ACTION ToggleAppMute pid={pid}"));
                let _ = audio::toggle_pid_mute(pid);
            }
            PopupAction::DismissNotification(id) => {
                diag_log(&format!("POPUP_ACTION DismissNotification id={id}"));
                self.popups
                    .state_mut()
                    .notifications
                    .items
                    .retain(|n| n.id != id);
            }
            PopupAction::ClearAllNotifications => {
                diag_log("POPUP_ACTION ClearAllNotifications");
                self.popups.state_mut().notifications.items.clear();
            }
            PopupAction::ActivateTrayApp {
                pid,
                exe_path,
                tray_hwnd,
                uid,
                callback_msg,
                version,
            } => {
                diag_log(&format!(
                    "POPUP_ACTION ActivateTrayApp pid={pid} tray_hwnd={tray_hwnd} ver={version} exe={exe_path}"
                ));
                if crate::tray_apps::can_send_tray_icon_click(tray_hwnd, callback_msg) {
                    crate::tray_apps::prepare_tray_icon_foreground(tray_hwnd, pid);
                    self.popups.close_at(Instant::now());
                    self.popup_window = None;
                    if crate::tray_apps::send_tray_icon_click(
                        tray_hwnd,
                        pid,
                        uid,
                        callback_msg,
                        version,
                        TrayClick::Left,
                    ) {
                        return;
                    }
                }
                let _ = crate::tray_apps::activate_tray_app(pid, &exe_path);
            }
            PopupAction::EndTask { pid, exe_path } => {
                diag_log(&format!(
                    "POPUP_ACTION EndTask pid={pid:?} exe={exe_path}"
                ));
                if os_actions::end_task_process(pid, &exe_path) {
                    let _ = self.app_tracker.refresh();
                }
            }
            PopupAction::OpenFileLocation(exe_path) => {
                diag_log(&format!("POPUP_ACTION OpenFileLocation path={exe_path}"));
                let _ = os_actions::open_file_location(&exe_path);
            }
            PopupAction::RunAsAdmin(exe_path) => {
                diag_log(&format!("POPUP_ACTION RunAsAdmin path={exe_path}"));
                let _ = os_actions::run_as_administrator(&exe_path);
            }
            PopupAction::SetPhotoGifAspect(aspect) => {
                diag_log(&format!("POPUP_ACTION SetPhotoGifAspect aspect={aspect}"));
                self.config.widgets.photo_gif_aspect = aspect;
                if let Ok(mut guard) = self.shared_config.write() {
                    guard.widgets.photo_gif_aspect = self.config.widgets.photo_gif_aspect.clone();
                }
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::ChoosePhotoGif => {
                if let Some(path) = os_actions::pick_image_or_gif_file() {
                    let _ = self.widgets.dispatch_action(
                        "photo_gif",
                        &WidgetAction::Custom {
                            name: "set_media_path".to_string(),
                            payload: path,
                        },
                    );
                }
            }
            PopupAction::ClearPhotoGif => {
                let _ = self
                    .widgets
                    .dispatch_action("photo_gif", &WidgetAction::Trigger("clear_photo_gif".into()));
            }
            PopupAction::WidgetAction { widget_id, command } => {
                diag_log(&format!(
                    "POPUP_ACTION WidgetAction widget={widget_id} command={command}"
                ));
                if widget_id == "photo_gif" && command == "choose_photo_gif" {
                    if let Some(path) = os_actions::pick_image_or_gif_file() {
                        let _ = self.widgets.dispatch_action(
                            "photo_gif",
                            &WidgetAction::Custom {
                                name: "set_media_path".to_string(),
                                payload: path,
                            },
                        );
                    }
                } else {
                    let cmd = self
                        .widgets
                        .dispatch_action(&widget_id, &WidgetAction::Trigger(command));
                    self.execute_widget_command(cmd, None);
                }
            }
            PopupAction::PinApp(exe_path) => {
                if !exe_path.is_empty() && !self.config.pinned_apps.contains(&exe_path) {
                    self.config.pinned_apps.push(exe_path);
                    self.app_tracker
                        .set_pinned_apps(self.config.pinned_apps.clone());
                    if let Some(cb) = &self.callbacks.on_config_changed {
                        cb(self.config.clone());
                    }
                }
            }
            PopupAction::UnpinApp(app_id) => {
                self.config
                    .pinned_apps
                    .retain(|p| !crate::apps::normalize_app_id(p).eq_ignore_ascii_case(&app_id));
                self.app_tracker
                    .set_pinned_apps(self.config.pinned_apps.clone());
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::ToggleMinimizeWindow(hwnd) => {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
                    if IsIconic(HWND(hwnd as *mut core::ffi::c_void)).as_bool() {
                        let _ = crate::apps::focus_window(hwnd);
                    } else {
                        let _ = crate::apps::minimize_window(hwnd);
                    }
                }
            }
            PopupAction::FocusWindow(hwnd) => {
                let _ = crate::apps::focus_window(hwnd);
            }
            PopupAction::CloseAppWindow(hwnd) => {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    let _ = PostMessageW(
                        HWND(hwnd as *mut core::ffi::c_void),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            PopupAction::CloseAppWindows(hwnds) => {
                for hwnd in hwnds {
                    crate::apps::close_window(hwnd);
                }
            }
            PopupAction::ToggleMaximizeWindow(hwnd) => crate::apps::toggle_maximize_window(hwnd),
            PopupAction::ToggleAutoHide => {
                self.config.auto_hide = !self.config.auto_hide;
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::ReloadDock => {
                self.needs_rebuild_windows = true;
            }
            PopupAction::QuitApp => {
                if let Some(cb) = &self.callbacks.on_quit_app {
                    cb();
                }
            }
            PopupAction::SelectAudioOutput(id) => {
                if let Err(e) = audio::set_default_audio_output(&id) {
                    diag_log(&format!("AUDIO_OUTPUT switch failed id={id}: {e}"));
                } else {
                    diag_log(&format!("AUDIO_OUTPUT switched id={id}"));
                }
            }
            PopupAction::SelectAudioInput(id) => {
                if let Err(e) = audio::set_default_audio_input(&id) {
                    diag_log(&format!("AUDIO_INPUT switch failed id={id}: {e}"));
                } else {
                    diag_log(&format!("AUDIO_INPUT switched id={id}"));
                }
            }
            PopupAction::OpenWindowsSettings(uri) => {
                diag_log(&format!("POPUP_ACTION OpenWindowsSettings uri={uri}"));
                // Starting Settings can take a second, and the Dock should not wait for it.
                std::thread::spawn(move || os_actions::open_ms_settings(&uri));
            }
            PopupAction::RefreshWifiNetworks => {
                let (tx, rx) = mpsc::channel();
                self.wifi_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-wifi-scan".to_string())
                    .spawn(move || {
                        let _ = tx.send(os_actions::list_wifi_networks());
                    });
            }
            PopupAction::ConnectWifi { ssid, password } => {
                diag_log(&format!(
                    "POPUP_ACTION ConnectWifi ssid={ssid} has_pw={}",
                    password.is_some()
                ));
                os_actions::connect_wifi_network_async(ssid, password);
                // Re-scan after a short delay so the UI reflects the new connection
                let (tx, rx) = mpsc::channel();
                self.wifi_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-wifi-rescan".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1800));
                        let _ = tx.send(os_actions::list_wifi_networks());
                    });
            }
            PopupAction::DisconnectWifi => {
                diag_log("POPUP_ACTION DisconnectWifi");
                os_actions::disconnect_wifi_async();
                let (tx, rx) = mpsc::channel();
                self.wifi_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-wifi-rescan".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1200));
                        let _ = tx.send(os_actions::list_wifi_networks());
                    });
            }
            PopupAction::RefreshBluetoothDevices => {
                let (tx, rx) = mpsc::channel();
                self.bt_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-bt-scan".to_string())
                    .spawn(move || {
                        let _ = tx.send(os_actions::list_bluetooth_devices());
                    });
            }
            PopupAction::ToggleBluetoothDevice { id, connect } => {
                diag_log(&format!(
                    "POPUP_ACTION ToggleBluetoothDevice connect={connect}"
                ));
                os_actions::toggle_bluetooth_device_async(id, connect);
                let (tx, rx) = mpsc::channel();
                self.bt_scan_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-bt-rescan".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1500));
                        let _ = tx.send(os_actions::list_bluetooth_devices());
                    });
            }
            PopupAction::ToggleNightLight(on) => {
                os_actions::set_night_light_async(on);
                diag_log(&format!("POPUP_ACTION ToggleNightLight on={on}"));
            }
            PopupAction::ToggleAirplaneMode(on) => {
                os_actions::set_airplane_mode_async(on);
                diag_log(&format!("POPUP_ACTION ToggleAirplaneMode on={on}"));
            }
            PopupAction::ToggleHotspot(on) => {
                os_actions::set_hotspot_async(on);
                diag_log(&format!("POPUP_ACTION ToggleHotspot on={on}"));
            }
            PopupAction::CopyToClipboard(text) => match os_actions::copy_text_to_clipboard(&text) {
                Ok(()) => diag_log(&format!("POPUP_ACTION CopyToClipboard len={}", text.len())),
                Err(e) => diag_log(&format!("POPUP_ACTION CopyToClipboard failed: {e}")),
            },
            PopupAction::ShowFileProperties(path) => {
                show_file_properties(&path);
            }
            PopupAction::SaveLaunchpadPins(paths) => {
                self.config.launchpad_pinned = Some(paths);
                if let Ok(mut guard) = self.shared_config.write() {
                    guard.launchpad_pinned = self.config.launchpad_pinned.clone();
                }
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::TogglePinToDockByPath(path) => {
                if !path.is_empty() {
                    let target_id = crate::apps::normalize_app_id(&path);
                    let existed = self.config.pinned_apps.iter().any(|p| {
                        p.eq_ignore_ascii_case(&path)
                            || crate::apps::normalize_app_id(p).eq_ignore_ascii_case(&target_id)
                    });
                    if existed {
                        self.config.pinned_apps.retain(|p| {
                            !p.eq_ignore_ascii_case(&path)
                                && !crate::apps::normalize_app_id(p)
                                    .eq_ignore_ascii_case(&target_id)
                        });
                    } else {
                        self.config.pinned_apps.push(path);
                    }
                    self.app_tracker
                        .set_pinned_apps(self.config.pinned_apps.clone());
                    self.popups.state_mut().launchpad.dock_pinned_paths =
                        self.config.pinned_apps.clone();
                    if let Ok(mut guard) = self.shared_config.write() {
                        guard.pinned_apps = self.config.pinned_apps.clone();
                    }
                    if let Some(cb) = &self.callbacks.on_config_changed {
                        cb(self.config.clone());
                    }
                }
            }
            PopupAction::RefreshLaunchpadIndex => {
                self.trigger_app_index_refresh();
                self.trigger_file_index_refresh();
                diag_log("LAUNCHPAD refreshing Start Menu + Spotlight file index");
            }
            PopupAction::ToggleCaffeine(on) => {
                os_actions::set_caffeine(on);
                diag_log(&format!("POPUP_ACTION ToggleCaffeine on={on}"));
            }
            PopupAction::ToggleWifi(on) => {
                os_actions::set_radio_enabled_async(os_actions::RadioTarget::Wifi, on);
                diag_log(&format!("POPUP_ACTION ToggleWifi on={on} (WinRT Radio)"));
            }
            PopupAction::ToggleBluetooth(on) => {
                os_actions::set_radio_enabled_async(os_actions::RadioTarget::Bluetooth, on);
                diag_log(&format!(
                    "POPUP_ACTION ToggleBluetooth on={on} (WinRT Radio)"
                ));
            }
            PopupAction::ToggleDnd(on) => {
                diag_log(&format!("POPUP_ACTION ToggleDnd on={on} (two-way Neux DND)"));
                self.popups.state_mut().control_center.dnd_enabled = on;
                if let Some(cb) = &self.callbacks.on_dnd_changed {
                    cb(on);
                }
            }
            PopupAction::MediaControl(cmd) => {
                diag_log(&format!("POPUP_ACTION MediaControl cmd={cmd:?}"));
                os_actions::send_media_control(cmd);
            }
            PopupAction::ToggleMicMute => {
                diag_log("POPUP_ACTION ToggleMicMute");
                if let Ok(muted) = audio::toggle_mic_mute() {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.mic_muted = muted;
                    if muted {
                        cc.mic_level = 0.0;
                    }
                }
            }
            PopupAction::SetPowerPlan(plan) => {
                diag_log(&format!("POPUP_ACTION SetPowerPlan plan={plan:?}"));
                self.popups.state_mut().control_center.power_plan = plan;
                os_actions::set_power_plan_async(plan);
            }
            PopupAction::SetScenarioProfile(profile) => {
                let key = profile.as_str().to_string();
                diag_log(&format!("POPUP_ACTION SetScenarioProfile profile={key}"));
                self.popups.state_mut().control_center.scenario_profile = profile;
                if let Some(cb) = &self.callbacks.on_scenario_profile_changed {
                    cb(key);
                }
            }
            PopupAction::EmptyRecycleBin => {
                diag_log("POPUP_ACTION EmptyRecycleBin");
                os_actions::empty_recycle_bin_async();
            }
            PopupAction::SaveLaunchpadFolders(folders) => {
                diag_log(&format!(
                    "POPUP_ACTION SaveLaunchpadFolders count={}",
                    folders.len()
                ));
                self.config.launchpad_folders = folders;
                if let Ok(mut guard) = self.shared_config.write() {
                    guard.launchpad_folders = self.config.launchpad_folders.clone();
                }
                if let Some(cb) = &self.callbacks.on_config_changed {
                    cb(self.config.clone());
                }
            }
            PopupAction::SetBrightness(val) => {
                let pct = (val.clamp(0.0, 1.0) * 100.0).round() as u8;
                os_actions::set_display_brightness_async(pct);
                diag_log(&format!("POPUP_ACTION SetBrightness pct={pct}"));
            }
            PopupAction::SelectCalendarDate { year, month, day } => {
                diag_log(&format!(
                    "POPUP_ACTION SelectCalendarDate {year:04}-{month:02}-{day:02}"
                ));
            }
        }
    }

    pub(super) fn execute_widget_command(
        &mut self,
        cmd: WidgetCommand,
        at: Option<PopupAt>,
    ) {
        match cmd {
            WidgetCommand::None => {}
            WidgetCommand::Redraw => {
                diag_log("WIDGET_CMD Redraw");
            }
            WidgetCommand::OpenAskNeux => {
                diag_log("WIDGET_CMD OpenAskNeux");
                if let Some(cb) = &self.callbacks.on_open_ask_neux {
                    cb();
                }
            }
            WidgetCommand::OpenPopup(widget_id) => {
                if let Some(at) = at {
                    if let Some(model) = self.widgets.build_popup(widget_id) {
                        let layout = build_widget_bento_layout(
                            &model,
                            &PopupTheme::from_glass_config(&self.config.glass),
                            None,
                        );
                        self.popups.state_mut().widget_size = layout.draw_list.size;
                    }
                    self.popup_anchor_ctx = Some((at.anchor, at.mon_rect()));
                    diag_log(&format!(
                        "WIDGET_CMD OpenPopup widget={widget_id} size={:.0}x{:.0}",
                        self.popups.state().widget_size[0],
                        self.popups.state().widget_size[1]
                    ));
                    self.toggle_popup(PopupKind::Widget(widget_id.to_string()), at);
                }
            }
            WidgetCommand::ClosePopup => {
                diag_log("WIDGET_CMD ClosePopup");
                self.popups.close_at(Instant::now());
            }
            WidgetCommand::OpenPath(path) => {
                let s = path.to_string_lossy().to_string();
                diag_log(&format!("WIDGET_CMD OpenPath path={s}"));
                launch_shell_target(&s, None);
            }
            WidgetCommand::OpenUrl(url) => {
                diag_log(&format!("WIDGET_CMD OpenUrl url={url}"));
                launch_shell_target(&url, None);
            }
            WidgetCommand::LaunchExecutable { path, args } => {
                let s = path.to_string_lossy().to_string();
                let arg_str = if args.is_empty() {
                    None
                } else {
                    Some(args.join(" "))
                };
                diag_log(&format!(
                    "WIDGET_CMD LaunchExecutable path={s} args={args:?}"
                ));
                launch_shell_target(&s, arg_str.as_deref());
            }
            WidgetCommand::CopyToClipboard(text) | WidgetCommand::PasteText(text) => {
                match os_actions::copy_text_to_clipboard(&text) {
                    Ok(()) => diag_log(&format!(
                        "WIDGET_CMD CopyToClipboard len={}",
                        text.len()
                    )),
                    Err(e) => diag_log(&format!("WIDGET_CMD CopyToClipboard failed: {e}")),
                }
            }
            WidgetCommand::SwitchWorkspace(idx) => {
                let delta = idx as i32 - self.current_workspace_index as i32;
                if delta != 0 {
                    os_actions::switch_virtual_desktop(delta);
                }
                self.current_workspace_index = idx;
                diag_log(&format!(
                    "WIDGET_CMD SwitchWorkspace idx={idx} delta={delta}"
                ));
            }
            WidgetCommand::CreateWorkspace => {
                os_actions::create_virtual_desktop();
                self.current_workspace_index += 1;
                diag_log(&format!(
                    "WIDGET_CMD CreateWorkspace idx={}",
                    self.current_workspace_index
                ));
            }
            WidgetCommand::MediaControl(media_cmd) => {
                diag_log(&format!("WIDGET_CMD MediaControl cmd={media_cmd:?}"));
                os_actions::send_media_control(media_cmd);
            }
            WidgetCommand::DetachLyricsPlayer => {
                diag_log("WIDGET_CMD DetachLyricsPlayer");
                self.toggle_detached_media();
            }
            WidgetCommand::RunAutomation(rule_id) => {
                diag_log(&format!("WIDGET_CMD RunAutomation rule={rule_id}"));
            }
            WidgetCommand::ClearRam => {
                let trimmed = os_actions::clear_ram_working_sets();
                diag_log(&format!("WIDGET_CMD ClearRam trimmed={trimmed}"));
            }
            WidgetCommand::ClickTrayIcon(app) => self.click_tray_icon(app),
            WidgetCommand::OpenTrayIconMenu(app) => self.open_tray_icon_menu(app, at),
            WidgetCommand::Batch(cmds) => {
                for c in cmds {
                    self.execute_widget_command(c, at.clone());
                }
            }
        }
    }

    /// Pass a left click on to the app; a second one in time is a double click, like in Windows.
    fn click_tray_icon(&mut self, app: TrayAppEntry) {
        diag_log(&format!("TRAY click id={} hwnd={}", app.id, app.tray_hwnd));
        let last = self.tray_click.take();
        if !crate::tray_apps::can_send_tray_icon_click(app.tray_hwnd, app.callback_msg) {
            self.popups.close_at(Instant::now());
            let _ = crate::tray_apps::activate_tray_app(app.pid, &app.exe_path);
            return;
        }
        let double = last.is_some_and(|(id, at)| id == app.id && at.elapsed() < double_click_time());
        if !double {
            // Set first: the click takes the focus from the panel, which would close it.
            self.tray_click = Some((app.id.clone(), Instant::now()));
        }
        let kind = if double { TrayClick::Double } else { TrayClick::Left };
        let (hwnd, msg) = (app.tray_hwnd, app.callback_msg);
        crate::tray_apps::send_tray_icon_click(hwnd, app.pid, app.uid, msg, app.version, kind);
        if double {
            self.popups.close_at(Instant::now());
        }
    }

    /// Close the tray panel once a click on one of its icons can no longer become a double click.
    pub(super) fn tick_tray_click(&mut self) {
        if self.tray_click.as_ref().is_some_and(|(_, at)| at.elapsed() >= double_click_time()) {
            self.tray_click = None;
            if matches!(self.popups.active_kind(), Some(PopupKind::Widget(w)) if w == "tray_apps") {
                self.popups.close_at(Instant::now());
            }
        }
    }

    /// Open the app's own menu, or ours when the app cannot be reached.
    fn open_tray_icon_menu(&mut self, app: TrayAppEntry, at: Option<PopupAt>) {
        diag_log(&format!("TRAY menu id={} hwnd={}", app.id, app.tray_hwnd));
        self.tray_click = None;
        let (hwnd, msg) = (app.tray_hwnd, app.callback_msg);
        if crate::tray_apps::can_send_tray_icon_click(hwnd, msg) {
            // Hand over the foreground and close the panel first: closing it later would take the
            // focus back and dismiss the menu.
            crate::tray_apps::prepare_tray_icon_foreground(hwnd, app.pid);
            self.popups.close_at(Instant::now());
            self.popup_window = None;
            let kind = TrayClick::Right;
            if crate::tray_apps::send_tray_icon_click(hwnd, app.pid, app.uid, msg, app.version, kind) {
                return;
            }
        }
        if let Some(at) = at {
            self.popups.state_mut().context_menu.open_for_target(
                crate::popups::ContextMenuTarget::TrayApp {
                    pid: app.pid,
                    name: app.name,
                    exe_path: app.exe_path,
                },
            );
            self.toggle_popup(PopupKind::ContextMenu, at);
        }
    }
}

fn double_click_time() -> Duration {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
    Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(windows)]
pub(super) fn launch_shell_target(target: &str, args: Option<&str>) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let params_buf: Option<Vec<u16>> = args.map(|a| a.encode_utf16().chain(std::iter::once(0)).collect());
    let params_ptr = params_buf
        .as_ref()
        .map(|b| PCWSTR(b.as_ptr()))
        .unwrap_or(PCWSTR::null());

    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            params_ptr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(not(windows))]
pub(super) fn launch_shell_target(_target: &str, _args: Option<&str>) {}

#[cfg(windows)]
fn show_file_properties(target: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    if target.trim().is_empty() {
        return;
    }
    let verb: Vec<u16> = "properties\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOW.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

#[cfg(not(windows))]
fn show_file_properties(_target: &str) {}

#[cfg(windows)]
fn execute_power_action(action: PowerAction) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    match action {
        PowerAction::Lock => {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["user32.dll,LockWorkStation"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        PowerAction::Sleep => {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        PowerAction::Restart => {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/r", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        PowerAction::Shutdown => {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/s", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
}

#[cfg(not(windows))]
fn execute_power_action(_action: PowerAction) {}
