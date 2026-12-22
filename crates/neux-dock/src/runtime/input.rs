use super::*;
use super::actions::launch_shell_target;
use super::dock_items::dock_zone_for_id;

impl DockApp {
    fn handle_click(&mut self, hwnd: isize, button: NativeMouseButton) {
        // Check Floating Detached Media Player clicks (Prev / Play / Next / Seek / Dock-Back)
        if let Some(dm) = &self.detached_media {
            if dm.hwnd == hwnd {
                if button == NativeMouseButton::Left {
                    let scale = dm.monitor.scale_factor.max(1.0);
                    let local_cursor = dm.cursor_local_logical.or_else(|| {
                        get_cursor_pos_px().map(|(gx, gy)| {
                            [(gx - dm.x_px) as f32 / scale, (gy - dm.y_px) as f32 / scale]
                        })
                    });
                    if let Some([cx, cy]) = local_cursor {
                        let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                        let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                        if let Some(model) = self.widgets.build_popup("media") {
                            let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
                            let layout = build_detached_media_layout(
                                &model,
                                &popup_theme,
                                Some([lx, ly]),
                            );
                            if let Some(action) = hit_test_widget_bento(&layout, lx, ly) {
                                diag_log(&format!("DETACHED_MEDIA action={action:?}"));
                                if matches!(
                                    &action,
                                    WidgetAction::Trigger(s)
                                        if s == "toggle_detach" || s == "detach"
                                ) {
                                    self.toggle_detached_media();
                                } else {
                                    let cmd = self.widgets.dispatch_action("media", &action);
                                    self.execute_widget_command(cmd, None);
                                }
                            }
                        }
                    }
                }
                return;
            }
        }

        // Check Popup window clicks (with GetCursorPos fallback so first-frame clicks never miss)
        let popup_click_ctx = self.popup_window.as_ref().and_then(|pw| {
            if pw.hwnd != hwnd {
                return None;
            }
            let scale = pw.monitor.scale_factor.max(1.0);
            let local_cursor = pw.cursor_local_logical.or_else(|| {
                get_cursor_pos_px().map(|(gx, gy)| {
                    [(gx - pw.x_px) as f32 / scale, (gy - pw.y_px) as f32 / scale]
                })
            });
            Some((
                scale,
                local_cursor,
                pw.x_px,
                pw.y_px,
                pw.logical_size,
                pw.monitor.clone(),
            ))
        });
        if let Some((scale, local_cursor, pw_x_px, pw_y_px, pw_logical_size, pw_monitor)) =
            popup_click_ctx
        {
                if button == NativeMouseButton::Right {
                    if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
                        if let Some([cx, cy]) = local_cursor {
                            let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                            let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                            let action = self
                                .popups
                                .state_mut()
                                .spotlight
                                .handle_right_click(lx, ly);
                            self.execute_popup_action(action);
                        }
                        return;
                    }
                    if self.popups.active_kind() == Some(&PopupKind::Launchpad) {
                        if let Some([cx, cy]) = local_cursor {
                            let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                            let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                            self.popups.state_mut().launchpad.dock_pinned_paths =
                                self.config.pinned_apps.clone();
                            let action = self
                                .popups
                                .state_mut()
                                .launchpad
                                .handle_right_click(lx, ly);
                            self.execute_popup_action(action);
                        }
                        return;
                    }
                    if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                        if let Some([cx, cy]) = local_cursor {
                            let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                            let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                            let tray_hit = self
                                .popups
                                .state()
                                .control_center
                                .hit_test_tray_app(lx, ly)
                                .cloned();
                            if let Some(app) = tray_hit {
                                // Try real native Windows System Tray right-click menu first!
                                // Grant foreground permission and dismiss Control Center BEFORE
                                // posting the native click so DestroyWindow cannot steal focus
                                // and cancel the tray app's TrackPopupMenu.
                                if crate::tray_apps::can_send_tray_icon_click(
                                    app.tray_hwnd,
                                    app.callback_msg,
                                ) {
                                    crate::tray_apps::prepare_tray_icon_foreground(
                                        app.tray_hwnd,
                                        app.pid,
                                    );
                                    self.popups.close_at(Instant::now());
                                    self.popup_window = None;
                                    if crate::tray_apps::send_tray_icon_click(
                                        app.tray_hwnd,
                                        app.pid,
                                        app.uid,
                                        app.callback_msg,
                                        app.version,
                                        true,
                                    ) {
                                        return;
                                    }
                                }
                                let mon = pw_monitor.clone();
                                let mon_rect = PopupRect::new(
                                    0.0,
                                    0.0,
                                    mon.bounds.width().max(320) as f32 / scale,
                                    mon.bounds.height().max(240) as f32 / scale,
                                );
                                let anchor_x = ((pw_x_px - mon.bounds.left) as f32 / scale) + cx;
                                let anchor_y = ((pw_y_px - mon.bounds.top) as f32 / scale) + cy;
                                let anchor = PopupRect::new(anchor_x - 14.0, anchor_y - 14.0, 28.0, 28.0);
                                self.popups.state_mut().context_menu.open_for_target(
                                    crate::popups::ContextMenuTarget::TrayApp {
                                        pid: app.pid,
                                        name: app.name,
                                        exe_path: app.exe_path,
                                    },
                                );
                                self.popup_anchor_monitor = Some(mon);
                                let _ = self.popups.open_at(
                                    PopupKind::ContextMenu,
                                    self.config.edge,
                                    anchor,
                                    mon_rect,
                                    Instant::now(),
                                );
                            }
                        }
                    }
                    return;
                }
                if button == NativeMouseButton::Left {
                    if let Some([cx, cy]) = local_cursor {
                        let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                        let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                        if lx < 0.0
                            || ly < 0.0
                            || lx > pw_logical_size[0]
                            || ly > pw_logical_size[1]
                        {
                            self.popups.close_at(Instant::now());
                        } else if let Some(PopupKind::Widget(wid)) = self.popups.active_kind().cloned()
                        {
                            if let Some(model) = self.widgets.build_popup(&wid) {
                                let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
                                let scroll = self.popups.state().widget_scroll;
                                let layout = build_widget_bento_layout_scrolled(
                                    &model,
                                    &popup_theme,
                                    Some([lx, ly]),
                                    scroll,
                                );
                                self.popups.state_mut().widget_max_scroll = layout.max_scroll;
                                if let Some(action) = hit_test_widget_bento(&layout, lx, ly) {
                                    diag_log(&format!(
                                        "WIDGET_ACTION widget={wid} action={action:?}"
                                    ));
                                    if wid == "media"
                                        && matches!(
                                            &action,
                                            WidgetAction::Trigger(s)
                                                if s == "toggle_detach" || s == "detach"
                                        )
                                    {
                                        self.toggle_detached_media();
                                        return;
                                    }
                                    if wid == "photo_gif"
                                        && matches!(
                                            &action,
                                            WidgetAction::Trigger(s) if s == "choose_photo_gif"
                                        )
                                    {
                                        if let Some(path) = os_actions::pick_image_or_gif_file() {
                                            let _ = self.widgets.dispatch_action(
                                                "photo_gif",
                                                &WidgetAction::Custom {
                                                    name: "set_media_path".to_string(),
                                                    payload: path,
                                                },
                                            );
                                        }
                                        return;
                                    }
                                    let cmd = self.widgets.dispatch_action(&wid, &action);
                                    self.execute_widget_command(cmd, None);
                                    if self.popups.active_kind()
                                        == Some(&PopupKind::Widget(wid.clone()))
                                    {
                                        if let Some(updated_model) = self.widgets.build_popup(&wid)
                                        {
                                            let updated_layout = build_widget_bento_layout(
                                                &updated_model,
                                                &popup_theme,
                                                Some([lx, ly]),
                                            );
                                            let new_size = updated_layout.draw_list.size;
                                            let cur_size = self.popups.state().widget_size;
                                            if (new_size[0] - cur_size[0]).abs() > 1.0
                                                || (new_size[1] - cur_size[1]).abs() > 1.0
                                            {
                                                self.popups.state_mut().widget_size = new_size;
                                                if let Some((anchor, mon_rect)) =
                                                    self.popup_anchor_ctx
                                                {
                                                    self.popups.open_at(
                                                        PopupKind::Widget(wid),
                                                        self.config.edge,
                                                        anchor,
                                                        mon_rect,
                                                        Instant::now(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            let action = self.popups.handle_pointer_down(lx, ly, Instant::now());
                            self.execute_popup_action(action);
                        }
                    }
                }
                return;
        }

        // Check Alt+Tab Switcher clicks
        if let Some(sw) = &self.switcher_window {
            if sw.hwnd == hwnd {
                if button == NativeMouseButton::Left {
                    if let Some([cx, cy]) = sw.cursor_local_logical {
                        let panel = self.switcher.layout().panel_rect;
                        let sx = panel.x + cx;
                        let sy = panel.y + cy;
                        if let Some(hit) = crate::switcher::hit_test(
                            self.switcher.layout(),
                            sx,
                            sy,
                            self.switcher.hovered_index(),
                        ) {
                            let action = match hit {
                                SwitcherHit::Tile(idx) => {
                                    if let Some(item) = self.switcher.items().get(idx) {
                                        let hwnd = item.hwnd;
                                        self.switcher.reset();
                                        SwitcherAction::CommitSwitch(hwnd)
                                    } else {
                                        SwitcherAction::None
                                    }
                                }
                                SwitcherHit::Close(idx) => self.switcher.close_item(idx),
                            };
                            self.execute_switcher_action(action);
                        }
                    }
                }
                return;
            }
        }

        // Main Dock monitor bar (and unified in-dock hover preview) click
        let Some(ms) = self.surfaces.get(&hwnd) else {
            return;
        };
        let mon_scale = ms.monitor.scale_factor.max(1.0);
        let local_cursor = ms.cursor_local_logical.or_else(|| {
            get_cursor_pos_px().map(|(gx, gy)| {
                [
                    (gx - ms.strip.x_px) as f32 / mon_scale,
                    (gy - ms.strip.y_px) as f32 / mon_scale,
                ]
            })
        });
        let Some([cx, cy]) = local_cursor else {
            return;
        };
        let mon_x = cx + ms.strip.origin_logical[0];
        let mon_y = cy + ms.strip.origin_logical[1];

        // 1. Check unified in-dock PrintWindow preview card clicks first
        if button == NativeMouseButton::Left {
            if let Some(ap) = self
                .active_preview
                .as_ref()
                .filter(|ap| ap.monitor_hwnd == hwnd)
            {
                if let Some(hit) = crate::preview::hit_test(&ap.layout, mon_x, mon_y) {
                    match hit {
                        PreviewHit::Card(idx) => {
                            if let Some(card) = ap.layout.cards.get(idx) {
                                let target_hwnd = card.hwnd;
                                diag_log(&format!("CLICK item=preview_card:{}", ap.app_id));
                                PreviewFlyout::focus_window(target_hwnd);
                                self.active_preview = None;
                                self.preview_hysteresis.reset();
                            }
                        }
                        PreviewHit::Close(idx) => {
                            if let Some(card) = ap.layout.cards.get(idx) {
                                let target_hwnd = card.hwnd;
                                diag_log(&format!("CLICK item=preview_close:{}", ap.app_id));
                                PreviewFlyout::close_window(target_hwnd);
                                self.active_preview = None;
                                self.preview_hysteresis.reset();
                            }
                        }
                    }
                    return;
                }
            }
        }

        // 2. Check Dock capsule items
        let Some(hit) = layout::hit_test(&ms.last_layout, mon_x, mon_y).cloned() else {
            return;
        };

        let mon = ms.monitor.clone();
        let mon_rect = PopupRect::new(
            0.0,
            0.0,
            mon.bounds.width().max(320) as f32 / mon_scale,
            mon.bounds.height().max(240) as f32 / mon_scale,
        );
        let anchor = PopupRect::new(
            hit.visual_rect.x,
            hit.visual_rect.y,
            hit.visual_rect.w,
            hit.visual_rect.h,
        );

        match button {
            NativeMouseButton::Left => {
                diag_log(&format!("CLICK item={}", hit.id));
                self.active_preview = None;
                self.preview_hysteresis.reset();
                match &hit.kind {
                    DockItemKind::Launchpad => {
                        self.bounces.trigger_hop(&hit.id);
                        self.ensure_start_menu_indexed();
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::Launchpad,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                    }
                    DockItemKind::Spotlight => {
                        self.bounces.trigger_hop(&hit.id);
                        self.ensure_start_menu_indexed();
                        self.ensure_file_index_started();
                        self.sync_spotlight_running_windows();
                        self.fallback_last_query.clear();
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::Spotlight,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                        if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
                            self.popups.state_mut().spotlight.recompute_results();
                        }
                    }
                    DockItemKind::ControlCenter => {
                        self.bounces.trigger_hop(&hit.id);
                        let (wifi_on, bt_on) = os_actions::query_radio_states();
                        let night_light = os_actions::query_night_light_enabled();
                        let airplane = os_actions::query_airplane_mode_enabled();
                        let cc = &mut self.popups.state_mut().control_center;
                        cc.page = crate::popups::ControlCenterPage::Main;
                        cc.wifi_password_ssid = None;
                        cc.wifi_password_input.clear();
                        if let Some(w) = wifi_on {
                            cc.wifi_enabled = w;
                        }
                        if let Some(b) = bt_on {
                            cc.bluetooth_enabled = b;
                        }
                        cc.night_light_enabled = night_light;
                        cc.airplane_mode_enabled = airplane;
                        if let Some(b_pct) = os_actions::get_display_brightness() {
                            cc.brightness = b_pct as f32 / 100.0;
                        }
                        if let Ok((vol, muted)) = audio::get_master_volume() {
                            cc.master_volume = vol.clamp(0.0, 1.0);
                            cc.master_muted = muted;
                        }
                        if let Ok((mic_muted, mic_level)) = audio::get_mic_state() {
                            cc.mic_muted = mic_muted;
                            cc.mic_level = mic_level.clamp(0.0, 1.0);
                        }
                        if let Ok(outputs) = audio::list_audio_output_devices() {
                            cc.audio_outputs = outputs
                                .into_iter()
                                .map(|d| crate::popups::AudioOutputDevice {
                                    id: d.id,
                                    name: d.name,
                                    detail: d.detail,
                                    is_default: d.is_default,
                                })
                                .collect();
                        }
                        if let Ok(inputs) = audio::list_audio_input_devices() {
                            cc.audio_inputs = inputs
                                .into_iter()
                                .map(|d| crate::popups::AudioOutputDevice {
                                    id: d.id,
                                    name: d.name,
                                    detail: d.detail,
                                    is_default: d.is_default,
                                })
                                .collect();
                        }
                        if let Ok(sessions) = audio::list_app_audio_sessions() {
                            cc.app_sessions = sessions
                                .into_iter()
                                .filter(|s| s.is_active)
                                .take(4)
                                .map(|s| crate::popups::AppAudioRow {
                                    pid: s.pid,
                                    name: s.display_name,
                                    exe_path: s.exe_path,
                                    volume: s.volume.clamp(0.0, 1.0),
                                    muted: s.muted,
                                })
                                .collect();
                        }
                        cc.tray_apps = crate::tray_apps::list_running_tray_apps();
                        // Refresh Wi-Fi SSID & Hotspot state asynchronously without blocking popup open
                        let (wtx, wrx) = mpsc::channel();
                        self.wifi_scan_rx = Some(wrx);
                        let _ = std::thread::Builder::new()
                            .name("neux-wifi-scan".to_string())
                            .spawn(move || {
                                let _ = wtx.send(os_actions::list_wifi_networks());
                            });
                        let (htx, hrx) = mpsc::channel();
                        self.hotspot_state_rx = Some(hrx);
                        let _ = std::thread::Builder::new()
                            .name("neux-hotspot-query".to_string())
                            .spawn(move || {
                                let _ = htx.send(os_actions::query_hotspot_enabled());
                            });
                        let (ptx, prx) = mpsc::channel();
                        self.power_plan_rx = Some(prx);
                        let _ = std::thread::Builder::new()
                            .name("neux-power-plan-query".to_string())
                            .spawn(move || {
                                let _ = ptx.send(os_actions::query_power_plan());
                            });
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::ControlCenter,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                    }
                    DockItemKind::Clock => {
                        self.bounces.trigger_hop(&hit.id);
                        self.popup_anchor_monitor = Some(mon);
                        let _ = self.popups.toggle(
                            PopupKind::Calendar,
                            self.config.edge,
                            anchor,
                            mon_rect,
                            Instant::now(),
                        );
                    }
                    DockItemKind::App { app_id, .. } => {
                        if let Some(action) = self.app_tracker.activate_group(app_id) {
                            match action {
                                AppClickAction::Launch(_) => {
                                    if self.config.launch_bounce {
                                        self.bounces.trigger(&hit.id);
                                    }
                                }
                                AppClickAction::Minimize(_) => {
                                    // Clean downward dip on Dock icon (no conflicting fullscreen Genie overlay)
                                    self.bounces.trigger_dip(&hit.id);
                                }
                                AppClickAction::Focus(_) | AppClickAction::CycleTo(_) => {
                                    self.bounces.trigger_hop(&hit.id);
                                }
                            }
                        }
                    }
                    DockItemKind::FileShelf => {
                        // Focus/minimize running default file manager if absorbed, otherwise launch it
                        if let Some(action) = self.app_tracker.activate_absorbed() {
                            if matches!(action, AppClickAction::Minimize(_)) {
                                self.bounces.trigger_dip(&hit.id);
                            } else {
                                self.bounces.trigger_hop(&hit.id);
                            }
                        } else {
                            self.bounces.trigger_hop(&hit.id);
                            launch_shell_target(&self.default_file_manager.exe_path, None);
                        }
                    }
                    DockItemKind::MediaPill | DockItemKind::Widget { .. } => {
                        self.bounces.trigger_hop(&hit.id);
                        let wid = match &hit.kind {
                            DockItemKind::MediaPill => "media",
                            DockItemKind::Widget { widget_id } => widget_id.as_str(),
                            _ => "",
                        };
                        let cmd = self.widgets.dispatch_action(wid, &WidgetAction::Click);
                        self.execute_widget_command(cmd, Some((mon, anchor, mon_rect)));
                    }
                }
            }
            NativeMouseButton::Middle => match &hit.kind {
                DockItemKind::App { app_id, .. } => {
                    if let Some(grp) = self
                        .app_tracker
                        .groups()
                        .iter()
                        .find(|g| g.app_id == *app_id)
                    {
                        if let Some(win) = grp.windows.first() {
                            let _ = audio::toggle_pid_mute(win.pid);
                        }
                    }
                }
                DockItemKind::ControlCenter => {
                    if let Ok(res) = audio::toggle_master_mute() {
                        let cc = &mut self.popups.state_mut().control_center;
                        cc.master_volume = res.volume.clamp(0.0, 1.0);
                        cc.master_muted = res.muted;
                        if let Some(cb) = &self.callbacks.on_volume_changed {
                            cb(res.volume, res.muted);
                        }
                    }
                }
                _ => {}
            },
            NativeMouseButton::Right => {
                // Lucent-style Liquid Glass right-click context menu
                let ctx_menu = &mut self.popups.state_mut().context_menu;
                match &hit.kind {
                    DockItemKind::App {
                        app_id,
                        pinned,
                        running,
                        ..
                    } => {
                        let grp = self
                            .app_tracker
                            .groups()
                            .iter()
                            .find(|g| g.app_id == *app_id);
                        let exe_path = grp.map(|g| g.exe_path.clone()).unwrap_or_default();
                        let hwnd = grp.and_then(|g| g.windows.first().map(|w| w.hwnd));
                        let pid = grp.and_then(|g| g.windows.first().map(|w| w.pid));
                        ctx_menu.open_for_target(crate::popups::ContextMenuTarget::App {
                            app_id: app_id.clone(),
                            exe_path,
                            pinned: *pinned,
                            running: *running,
                            hwnd,
                            pid,
                        });
                    }
                    DockItemKind::Widget { widget_id } if widget_id == "photo_gif" => {
                        ctx_menu.open_for_target(
                            crate::popups::ContextMenuTarget::PhotoGifWidget {
                                current_aspect: self.config.widgets.photo_gif_aspect.clone(),
                            },
                        );
                    }
                    _ => {
                        ctx_menu.open_for_dock_bar(self.config.auto_hide);
                    }
                }
                self.popup_anchor_monitor = Some(mon);
                let _ = self.popups.open_at(
                    PopupKind::ContextMenu,
                    self.config.edge,
                    anchor,
                    mon_rect,
                    Instant::now(),
                );
            }
        }
    }

    fn handle_scroll(&mut self, hwnd: isize, delta_y: f32) {
        if delta_y.abs() < f32::EPSILON {
            return;
        }
        if let Some(pw) = &self.popup_window {
            if pw.hwnd == hwnd {
                self.popups.handle_scroll(delta_y);
                return;
            }
        }
        let Some(ms) = self.surfaces.get(&hwnd) else {
            return;
        };
        let Some([cx, cy]) = ms.cursor_local_logical else {
            return;
        };
        let mon_x = cx + ms.strip.origin_logical[0];
        let mon_y = cy + ms.strip.origin_logical[1];
        let Some(hit) = layout::hit_test(&ms.last_layout, mon_x, mon_y).cloned() else {
            return;
        };

        match &hit.kind {
            DockItemKind::App { app_id, .. } if self.config.per_app_scroll_volume => {
                if let Some(grp) = self
                    .app_tracker
                    .groups()
                    .iter()
                    .find(|g| g.app_id == *app_id)
                {
                    if let Some(win) = grp.windows.first() {
                        let _ = audio::adjust_pid_volume_scroll(win.pid, delta_y, 0.05);
                    }
                }
            }
            DockItemKind::ControlCenter => {
                if let Ok(res) = audio::adjust_master_volume_scroll(delta_y, 0.05) {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.master_volume = res.volume.clamp(0.0, 1.0);
                    cc.master_muted = res.muted;
                    if let Some(cb) = &self.callbacks.on_volume_changed {
                        cb(res.volume, res.muted);
                    }
                }
            }
            DockItemKind::Widget { widget_id } => {
                let cmd = self
                    .widgets
                    .dispatch_action(widget_id, &WidgetAction::Scroll(delta_y));
                self.execute_widget_command(cmd, None);
            }
            _ => {}
        }
    }

    fn handle_keyboard_input(&mut self, hwnd: isize, key: PopupKey) {
        if let Some(pw) = &self.popup_window {
            if pw.hwnd == hwnd {
                let action = self.popups.handle_key(key, Instant::now());
                self.execute_popup_action(action);
                return;
            }
        }
        if let Some(sw) = &self.switcher_window {
            if sw.hwnd == hwnd {
                match key {
                    PopupKey::Escape => {
                        let action = self.switcher.cancel();
                        self.execute_switcher_action(action);
                    }
                    PopupKey::Enter => {
                        let action = self.switcher.release_alt(Instant::now());
                        self.execute_switcher_action(action);
                    }
                    PopupKey::Tab | PopupKey::Right => {
                        self.switcher.step_tab(false);
                    }
                    PopupKey::Left => {
                        self.switcher.step_tab(true);
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn handle_native_event(&mut self, event: NativeEvent) {
        self.popup_dirty = true;
        for ms in self.surfaces.values_mut() {
            ms.needs_redraw = true;
        }
        match event {
            NativeEvent::CursorMoved { hwnd, x_px, y_px } => {
                if let Some(dm) = self.detached_media.as_mut() {
                    if dm.hwnd == hwnd {
                        let scale = dm.monitor.scale_factor.max(1.0);
                        dm.cursor_local_logical = Some([x_px / scale, y_px / scale]);
                        if dm.dragging {
                            if let Some((gx, gy)) = get_cursor_pos_px() {
                                let nx = dm.drag_start_win_px.0 + (gx - dm.drag_start_cursor_px.0);
                                let ny = dm.drag_start_win_px.1 + (gy - dm.drag_start_cursor_px.1);
                                if (nx - dm.x_px).abs() > 1 || (ny - dm.y_px).abs() > 1 {
                                    dm.drag_moved = true;
                                    dm.x_px = nx;
                                    dm.y_px = ny;
                                    dm.window.set_position(nx, ny);
                                    self.detached_media_pos_px = Some((nx, ny));
                                }
                            }
                        }
                        return;
                    }
                }
                if let Some(pw) = self.popup_window.as_mut() {
                    if pw.hwnd == hwnd {
                        let scale = pw.monitor.scale_factor.max(1.0);
                        let cx = x_px / scale;
                        let cy = y_px / scale;
                        pw.cursor_local_logical = Some([cx, cy]);
                        let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                        let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                        self.popups.handle_pointer_move(lx, ly);
                        if self.popup_dragging_left
                            && self.popups.active_kind() == Some(&PopupKind::ControlCenter)
                        {
                            if let Some(action) =
                                self.popups.state_mut().control_center.update_slider_drag(lx)
                            {
                                self.execute_popup_action(action);
                            }
                        }
                        return;
                    }
                }
                if let Some(sw) = self.switcher_window.as_mut() {
                    if sw.hwnd == hwnd {
                        let scale = sw.scale.max(1.0);
                        sw.cursor_local_logical = Some([x_px / scale, y_px / scale]);
                        return;
                    }
                }
                if let Some(ms) = self.surfaces.get_mut(&hwnd) {
                    let scale = ms.monitor.scale_factor.max(1.0);
                    let lx = x_px / scale;
                    let ly = y_px / scale;
                    ms.cursor_local_logical = Some([lx, ly]);
                    let mon_x = lx + ms.strip.origin_logical[0];
                    let mon_y = ly + ms.strip.origin_logical[1];
                    if let Some((drag_hwnd, ref drag_wid, start_pos, ref mut moved)) =
                        self.widget_drag
                    {
                        if drag_hwnd == hwnd {
                            let dist = ((mon_x - start_pos[0]).powi(2)
                                + (mon_y - start_pos[1]).powi(2))
                            .sqrt();
                            if dist >= 10.0 {
                                *moved = true;
                            }
                            if *moved {
                                let layout = &ms.last_layout;
                                if let Some(target_item) =
                                    layout.items.iter().find(|it| it.base_rect.contains(mon_x, mon_y))
                                {
                                    let tw = target_item.id.as_str();
                                    if tw != drag_wid.as_str()
                                        && dock_zone_for_id(drag_wid.as_str())
                                            == dock_zone_for_id(tw)
                                    {
                                        if self.config.item_order.is_empty() {
                                            self.config.item_order = layout
                                                .items
                                                .iter()
                                                .map(|it| it.id.clone())
                                                .collect();
                                        }
                                        for id in [drag_wid.as_str(), tw] {
                                            if !self.config.item_order.iter().any(|s| s == id) {
                                                self.config.item_order.push(id.to_string());
                                            }
                                        }
                                        if let (Some(a), Some(b)) = (
                                            self.config
                                                .item_order
                                                .iter()
                                                .position(|s| s == drag_wid),
                                            self.config.item_order.iter().position(|s| s == tw),
                                        ) {
                                            self.config.item_order.swap(a, b);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            NativeEvent::CursorLeft { hwnd } => {
                if let Some(dm) = self.detached_media.as_mut() {
                    if dm.hwnd == hwnd {
                        if !dm.dragging {
                            dm.cursor_local_logical = None;
                        }
                        return;
                    }
                }
                if let Some(pw) = self.popup_window.as_mut() {
                    if pw.hwnd == hwnd {
                        pw.cursor_local_logical = None;
                        self.popup_dragging_left = false;
                        self.popups.state_mut().control_center.end_slider_drag();
                        return;
                    }
                }
                if let Some(sw) = self.switcher_window.as_mut() {
                    if sw.hwnd == hwnd {
                        sw.cursor_local_logical = None;
                        return;
                    }
                }
                if let Some(ms) = self.surfaces.get_mut(&hwnd) {
                    ms.cursor_local_logical = None;
                }
            }
            NativeEvent::FocusLost { hwnd } => {
                if let Some(pw) = &self.popup_window {
                    if pw.hwnd == hwnd && pw.opened_at.elapsed() >= Duration::from_millis(180) {
                        self.popup_dragging_left = false;
                        self.popups.state_mut().control_center.end_slider_drag();
                        self.popups.close_at(Instant::now());
                    }
                }
            }
            NativeEvent::MouseDown { hwnd, button } => {
                if button == NativeMouseButton::Left {
                    if let Some(dm) = self.detached_media.as_mut() {
                        if dm.hwnd == hwnd {
                            let scale = dm.monitor.scale_factor.max(1.0);
                            let local_cursor = dm.cursor_local_logical.or_else(|| {
                                get_cursor_pos_px().map(|(gx, gy)| {
                                    [
                                        (gx - dm.x_px) as f32 / scale,
                                        (gy - dm.y_px) as f32 / scale,
                                    ]
                                })
                            });
                            let hit_interactive = local_cursor.is_some_and(|[cx, cy]| {
                                let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                                let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                                if let Some(model) = self.widgets.build_popup("media") {
                                    let popup_theme =
                                        PopupTheme::from_glass_config(&self.config.glass);
                                    let layout = build_detached_media_layout(
                                        &model,
                                        &popup_theme,
                                        Some([lx, ly]),
                                    );
                                    hit_test_widget_bento(&layout, lx, ly).is_some()
                                } else {
                                    false
                                }
                            });
                            if !hit_interactive {
                                dm.dragging = true;
                                dm.drag_moved = false;
                                dm.drag_start_cursor_px =
                                    get_cursor_pos_px().unwrap_or((dm.x_px, dm.y_px));
                                dm.drag_start_win_px = (dm.x_px, dm.y_px);
                            }
                            return;
                        }
                    }
                    if let Some(ms) = self.surfaces.get(&hwnd) {
                        let scale = ms.monitor.scale_factor.max(1.0);
                        let local = ms.cursor_local_logical.or_else(|| {
                            get_cursor_pos_px().map(|(gx, gy)| {
                                [
                                    (gx - ms.strip.x_px) as f32 / scale,
                                    (gy - ms.strip.y_px) as f32 / scale,
                                ]
                            })
                        });
                        if let Some([cx, cy]) = local {
                            let layout = &ms.last_layout;
                            let mon_x = cx + ms.strip.origin_logical[0];
                            let mon_y = cy + ms.strip.origin_logical[1];
                            if let Some(hit) = layout
                                .items
                                .iter()
                                .find(|it| it.visual_rect.contains(mon_x, mon_y) || it.base_rect.contains(mon_x, mon_y))
                            {
                                self.widget_drag =
                                    Some((hwnd, hit.id.clone(), [mon_x, mon_y], false));
                            }
                        }
                    }
                    if let Some(pw) = &self.popup_window {
                        if pw.hwnd == hwnd {
                            self.popup_dragging_left = true;
                            let scale = pw.monitor.scale_factor.max(1.0);
                            let local_cursor = pw.cursor_local_logical.or_else(|| {
                                get_cursor_pos_px().map(|(gx, gy)| {
                                    [
                                        (gx - pw.x_px) as f32 / scale,
                                        (gy - pw.y_px) as f32 / scale,
                                    ]
                                })
                            });
                            if let Some([cx, cy]) = local_cursor {
                                let lx = cx - POPUP_SHADOW_PAD_LOGICAL;
                                let ly = cy - POPUP_SHADOW_PAD_LOGICAL;
                                if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                                    if let Some(action) = self
                                        .popups
                                        .state_mut()
                                        .control_center
                                        .begin_slider_drag(lx, ly)
                                    {
                                        self.execute_popup_action(action);
                                    }
                                } else if self.popups.active_kind() == Some(&PopupKind::Launchpad) {
                                    self.popups.state_mut().launchpad.begin_drag(lx, ly);
                                }
                            }
                        }
                    }
                }
            }
            NativeEvent::MouseUp { hwnd, button } => {
                if button == NativeMouseButton::Left {
                    if let Some(dm) = self.detached_media.as_mut() {
                        if dm.hwnd == hwnd && dm.dragging {
                            let moved = dm.drag_moved;
                            dm.dragging = false;
                            dm.drag_moved = false;
                            if moved {
                                return;
                            }
                        }
                    }
                    if let Some((drag_hwnd, _, _, moved)) = self.widget_drag.take() {
                        if drag_hwnd == hwnd && moved {
                            if let Ok(mut guard) = self.shared_config.write() {
                                guard.item_order = self.config.item_order.clone();
                            }
                            if let Some(cb) = &self.callbacks.on_config_changed {
                                cb(self.config.clone());
                            }
                            return;
                        }
                    }
                    self.popup_dragging_left = false;
                    if self.popup_window.as_ref().is_some_and(|pw| pw.hwnd == hwnd) {
                        if self.popups.state_mut().control_center.end_slider_drag() {
                            return;
                        }
                        if self.popups.active_kind() == Some(&PopupKind::Launchpad) {
                            if let Some(action) = self.popups.state_mut().launchpad.end_drag() {
                                self.execute_popup_action(action);
                                return;
                            }
                        }
                    }
                }
                self.handle_click(hwnd, button);
            }
            NativeEvent::MouseWheel { hwnd, delta_lines } => {
                self.handle_scroll(hwnd, delta_lines);
            }
            NativeEvent::Key { hwnd, key } => {
                self.handle_keyboard_input(hwnd, key);
            }
            NativeEvent::Paint { .. } => {}
        }
    }
}
