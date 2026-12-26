use super::*;

/// Where Spotlight keeps how often things were opened.
fn spotlight_usage_path() -> Option<std::path::PathBuf> {
    let base = std::path::PathBuf::from(std::env::var_os("APPDATA")?);
    Some(base.join("Neux").join("data").join("spotlight_usage.json"))
}

const MEDIA_ART_TEX_NAMESPACE: u64 = 0x4D45_4441_0000_0000;

impl DockApp {
    pub(super) fn apply_indexed_start_menu_apps(&mut self, apps: Vec<crate::popups::launchpad::LaunchpadApp>) {
        let state = self.popups.state_mut();
        state.launchpad.dock_pinned_paths = self.config.pinned_apps.clone();
        state.launchpad.folders = self.config.launchpad_folders.clone();
        if let Some(saved_paths) = &self.config.launchpad_pinned {
            let mut resolved = Vec::with_capacity(saved_paths.len());
            for path in saved_paths {
                if let Some(found) = apps.iter().find(|a| a.path.eq_ignore_ascii_case(path)) {
                    resolved.push(found.clone());
                } else {
                    let name = std::path::Path::new(path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App")
                        .to_string();
                    resolved.push(crate::popups::launchpad::LaunchpadApp::new(
                        name,
                        path.clone(),
                    ));
                }
            }
            state.launchpad.pinned_apps = resolved;
        } else if state.launchpad.pinned_apps.is_empty() {
            state.launchpad.pinned_apps = apps.iter().take(18).cloned().collect();
        }
        state.spotlight.indexed_apps = apps
            .iter()
            .map(|a| SpotlightItem::app(a.name.clone(), a.path.clone()))
            .collect();
        state.launchpad.all_apps = apps;
    }

    pub(super) fn ensure_start_menu_indexed(&mut self) {
        if !self.start_menu_indexed {
            self.start_menu_indexed = true;
            if let Some(json) = spotlight_usage_path().and_then(|p| std::fs::read_to_string(p).ok()) {
                self.popups.state_mut().spotlight.load_usage(&json);
            }
            self.trigger_app_index_refresh();
        }
        let lp = &mut self.popups.state_mut().launchpad;
        lp.dock_pinned_paths = self.config.pinned_apps.clone();
        lp.folders = self.config.launchpad_folders.clone();
    }

    pub(super) fn trigger_app_index_refresh(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.app_index_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("neux-app-index".to_string())
            .spawn(move || {
                let _ = tx.send(crate::popups::launchpad::index_start_menu_apps());
            });
    }

    pub(super) fn trigger_file_index_refresh(&mut self) {
        if self.file_index_in_flight {
            return;
        }
        self.file_index_started = true;
        self.file_index_in_flight = true;
        let (tx, rx) = mpsc::channel();
        self.file_index_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("neux-file-index".to_string())
            .spawn(move || {
                let items = crate::popups::spotlight::index_user_files_and_folders();
                let _ = tx.send(items);
            });
    }

    pub(super) fn ensure_file_index_started(&mut self) {
        if self.file_index_started {
            return;
        }
        self.trigger_file_index_refresh();
    }

    fn handle_global_spotlight_toggle(&mut self) {
        if !self.spotlight_toggle_flag.swap(false, Ordering::SeqCst) {
            return;
        }
        let cursor = get_cursor_pos_px().unwrap_or((0, 0));
        let monitors = || {
            self.surfaces.values().map(|s| &s.monitor).chain(self.menu_bars.monitors())
        };
        let target_mon = monitors()
            .find(|m| m.bounds.contains_point(cursor.0, cursor.1))
            .or_else(|| monitors().find(|m| m.is_primary))
            .or_else(|| monitors().next())
            .cloned();
        let Some(mon) = target_mon else {
            return;
        };
        let mut at = PopupAt {
            edge: self.config.edge,
            mon,
            anchor: PopupRect::new(0.0, 0.0, 48.0, 48.0),
        };
        at.anchor.x = at.mon_rect().width * 0.5 - 24.0;
        self.toggle_spotlight(at);
    }

    pub(super) fn sync_spotlight_running_windows(&mut self) {
        let mut wins = Vec::new();
        for grp in self.app_tracker.groups() {
            for w in &grp.windows {
                let title = if w.title.trim().is_empty() {
                    grp.display_name.clone()
                } else {
                    w.title.clone()
                };
                let mut win = crate::popups::spotlight::SpotlightRunningWindow::new(
                    w.hwnd,
                    title,
                    grp.display_name.clone(),
                );
                win.exe_path = grp.exe_path.clone();
                wins.push(win);
            }
        }
        let recent_files = collect_recent_files(8);
        let sp = &mut self.popups.state_mut().spotlight;
        sp.running_windows = wins;
        sp.clipboard_items = self.recent_clipboard_items.clone();
        sp.recent_files = recent_files;
    }

    pub(super) fn poll_spotlight_indexers(&mut self) {
        self.handle_global_spotlight_toggle();
        if let Some(json) = self.popups.state_mut().spotlight.take_usage_json() {
            if let Some(path) = spotlight_usage_path() {
                let tmp = path.with_extension("json.tmp");
                let saved = std::fs::create_dir_all(path.parent().unwrap_or(&path))
                    .and_then(|_| std::fs::write(&tmp, json))
                    .and_then(|_| std::fs::rename(&tmp, &path));
                if let Err(e) = saved {
                    diag_log(&format!("SPOTLIGHT usage not saved: {e}"));
                }
            }
        }
        if self.config.widgets.spotlight {
            if !self.file_index_started {
                self.ensure_file_index_started();
            } else if !self.file_index_in_flight
                && self.last_file_index_at.elapsed() >= Duration::from_secs(600)
            {
                self.trigger_file_index_refresh();
            }
        }
        if !self.start_menu_indexed {
            // Started with the Dock, so that Launchpad has its apps by the time it opens.
            self.ensure_start_menu_indexed();
        }
        if let Some(apps) = self.app_index_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.app_index_rx = None;
            diag_log(&format!("LAUNCHPAD indexed {} apps", apps.len()));
            self.apply_indexed_start_menu_apps(apps);
            let state = self.popups.state_mut();
            // Both point into the list that was just replaced.
            state.launchpad.hovered = None;
            state.launchpad.drag_state = None;
            if !state.spotlight.query.trim().is_empty() {
                state.spotlight.recompute_results();
            }
            self.popup_dirty = true;
        }
        if let Some(rx) = &self.file_index_rx {
            if let Ok(items) = rx.try_recv() {
                let count = items.len();
                let sp = &mut self.popups.state_mut().spotlight;
                sp.indexed_files = items;
                if !sp.query.trim().is_empty() {
                    sp.recompute_results();
                }
                self.file_index_rx = None;
                self.file_index_in_flight = false;
                self.last_file_index_at = Instant::now();
                self.popup_dirty = true;
                diag_log(&format!("SPOTLIGHT indexed {count} user files/folders"));
            }
        }
        if let Some(rx) = &self.fallback_search_rx {
            if let Ok((q, items)) = rx.try_recv() {
                self.popups.state_mut().spotlight.set_fallback_results(q, items);
                self.fallback_search_rx = None;
                self.popup_dirty = true;
            }
        }
        if let Some(rx) = &self.wifi_scan_rx {
            if let Ok(scan) = rx.try_recv() {
                let cc = &mut self.popups.state_mut().control_center;
                if let Some(ssid) = scan.connected_ssid {
                    cc.wifi_ssid = ssid;
                } else if cc.wifi_enabled {
                    cc.wifi_ssid = "Not Connected".to_string();
                }
                cc.wifi_networks = scan.networks;
                cc.wifi_needs_location_permission = scan.location_permission_required;
                cc.wifi_scanning = false;
                cc.wifi_status_message = None;
                self.wifi_scan_rx = None;
                self.popup_dirty = true;
                if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                    if let Some(prev) = self.popups.state().placement {
                        let size = self.popups.state().control_center.preferred_size();
                        self.popups.state_mut().placement = Some(
                            crate::popups::PopupPlacement::compute(
                                prev.edge,
                                prev.anchor,
                                prev.monitor,
                                size,
                                crate::popups::DEFAULT_POPUP_GAP,
                                crate::popups::DEFAULT_MONITOR_MARGIN,
                            ),
                        );
                    }
                }
            }
        }
        if let Some(rx) = &self.bt_scan_rx {
            if let Ok(devs) = rx.try_recv() {
                let cc = &mut self.popups.state_mut().control_center;
                cc.bluetooth_devices = devs;
                cc.bluetooth_scanning = false;
                self.bt_scan_rx = None;
                self.popup_dirty = true;
                if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
                    if let Some(prev) = self.popups.state().placement {
                        let size = self.popups.state().control_center.preferred_size();
                        self.popups.state_mut().placement = Some(
                            crate::popups::PopupPlacement::compute(
                                prev.edge,
                                prev.anchor,
                                prev.monitor,
                                size,
                                crate::popups::DEFAULT_POPUP_GAP,
                                crate::popups::DEFAULT_MONITOR_MARGIN,
                            ),
                        );
                    }
                }
            }
        }
        if let Some(rx) = &self.hotspot_state_rx {
            if let Ok(on) = rx.try_recv() {
                self.popups.state_mut().control_center.hotspot_enabled = on;
                self.hotspot_state_rx = None;
                self.popup_dirty = true;
            }
        }
        if let Some(rx) = &self.power_plan_rx {
            if let Ok(plan) = rx.try_recv() {
                self.popups.state_mut().control_center.power_plan = plan;
                self.power_plan_rx = None;
                self.popup_dirty = true;
            }
        }
        if self.popups.active_kind() == Some(&PopupKind::Spotlight) {
            let needs_fb = self.popups.state().spotlight.needs_fallback_search();
            let q = self.popups.state().spotlight.query.trim().to_string();
            if needs_fb
                && !q.eq_ignore_ascii_case(&self.fallback_last_query)
                && self.fallback_last_spawn.elapsed() >= Duration::from_millis(180)
            {
                self.fallback_last_query = q.clone();
                self.fallback_last_spawn = Instant::now();
                let (tx, rx) = mpsc::channel();
                self.fallback_search_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("neux-spotlight-fb".to_string())
                    .spawn(move || {
                        let found = crate::popups::spotlight::search_fallback_drives(&q, 6, 120);
                        let _ = tx.send((q, found));
                    });
            }
        }
    }

    pub(super) fn drain_live_data(&mut self) {
        let updates: Vec<DockLiveData> = if let Ok(mut q) = self.live_data_queue.lock() {
            if q.is_empty() {
                return;
            }
            std::mem::take(&mut *q)
        } else {
            return;
        };

        self.popup_dirty = true;
        for ms in self.surfaces.values_mut() {
            ms.needs_redraw = true;
        }

        for data in updates {
            self.widgets.apply_live_data(&data);

            if let Some(m) = &data.media {
                let progress = if m.duration_ms > 0 {
                    (m.position_ms as f32 / m.duration_ms as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                {
                    let cc = &mut self.popups.state_mut().control_center;
                    cc.media.active = !m.title.trim().is_empty();
                    cc.media.title = m.title.clone();
                    cc.media.artist = m.artist.clone();
                    cc.media.playing = m.playing;
                    cc.media.progress = progress;
                }
                if let Some((w, h, rgba)) = &m.album_art_rgba {
                    if *w > 0 && *h > 0 && rgba.len() >= (*w as usize) * (*h as usize) * 4 {
                        let art_hash = hash_bytes_u64(rgba)
                            ^ ((*w as u64) << 32)
                            ^ (*h as u64);
                        if self.media_art_hash != Some(art_hash) {
                            self.media_art_hash = Some(art_hash);
                            self.media_ambient_palette = extract_ambient_palette(rgba, *w, *h);
                            let bgra = rgba_to_premul_bgra(rgba);
                            let tex_id = MEDIA_ART_TEX_NAMESPACE
                                | (hash_bytes_u64(&bgra) & 0x0000_0000_FFFF_FFFF);
                            self.media_album_art = Some((tex_id, *w, *h, bgra));
                        }
                    }
                } else if m.title.is_empty() {
                    self.media_album_art = None;
                    self.media_art_hash = None;
                    self.media_ambient_palette = AmbientPalette::neutral_glass();
                }
            }

            if let Some(progress) = data.media_progress {
                let cc = &mut self.popups.state_mut().control_center;
                cc.media.progress = progress.clamp(0.0, 1.0);
            }

            if let Some(w) = &data.weather {
                self.weather_condition = w.condition;
            }

            if let Some(events) = data.calendar_events {
                let accent = themes::parse_hex_rgba(&self.config.glass.accent_hex, 1.0);
                self.popups.state_mut().calendar.events = events
                    .into_iter()
                    .filter_map(|ev| {
                        let (y, m, d) = ev.date_ymd;
                        let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
                        Some(CalendarEvent {
                            id: ev.id,
                            title: ev.title,
                            date,
                            start_time: ev.start_time,
                            end_time: ev.end_time,
                            location: ev.location,
                            color_rgba: accent,
                        })
                    })
                    .collect();
            }

            if let Some(devices) = data.audio_devices {
                self.popups.state_mut().control_center.audio_outputs = devices
                    .into_iter()
                    .map(|d| AudioOutputDevice {
                        id: d.id,
                        name: d.name,
                        detail: None,
                        is_default: d.is_default,
                    })
                    .collect();
            }

            if let Some(notifs) = data.notifications {
                self.popups.state_mut().notifications.items = notifs
                    .into_iter()
                    .map(|n| NotificationItem {
                        id: n.id,
                        app_name: n.app_name,
                        title: n.title,
                        body: n.body,
                        timestamp_label: n.timestamp_label,
                        unread: true,
                    })
                    .collect();
            }

            if let Some(stats) = data.sys_stats {
                let cc = &mut self.popups.state_mut().control_center;
                cc.telemetry.cpu_percent = stats.cpu_pct;
                cc.telemetry.ram_used_gb = stats.ram_used_gb;
                cc.telemetry.ram_total_gb = stats.ram_total_gb;
                cc.telemetry.net_down_mbps = stats.net_down_mbps;
                cc.telemetry.net_up_mbps = stats.net_up_mbps;
                cc.telemetry.battery_percent = stats.battery_percent;
                cc.telemetry.on_ac_power = stats.on_ac_power;
            }

            if let Some(notch) = data.notch {
                self.menu_bars.notch = notch;
            }

            if let Some(vol) = data.master_volume {
                self.popups.state_mut().control_center.master_volume = vol.clamp(0.0, 1.0);
            }
            if let Some(muted) = data.master_muted {
                self.popups.state_mut().control_center.master_muted = muted;
            }
            if let Some(clips) = data.clipboard_items {
                self.recent_clipboard_items = clips;
                self.popups.state_mut().spotlight.clipboard_items =
                    self.recent_clipboard_items.clone();
            }
            if let Some(entries) = data.settings_entries {
                let sp = &mut self.popups.state_mut().spotlight;
                sp.settings_entries = entries;
                if !sp.query.trim().is_empty() {
                    sp.recompute_results();
                }
            }
            if let Some(dnd) = data.dnd_enabled {
                self.popups.state_mut().control_center.dnd_enabled = dnd;
            }
            if let Some(profile_str) = data.scenario_profile {
                self.popups.state_mut().control_center.scenario_profile =
                    crate::popups::ScenarioProfile::from_str_lossy(&profile_str);
            }
            if let Some(name) = data.user_profile_name {
                let clean = name.trim().to_string();
                self.popups.state_mut().launchpad.user_display_name =
                    if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(avatar) = data.user_profile_avatar {
                let clean = avatar.trim().to_string();
                self.popups.state_mut().launchpad.user_avatar_path =
                    if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(path) = data.photo_gif_path {
                let clean = path.trim().to_string();
                let _ = self.widgets.dispatch_action(
                    "photo_gif",
                    &WidgetAction::Custom {
                        name: "set_media_path".to_string(),
                        payload: clean,
                    },
                );
            }
        }
    }
}

fn rgba_to_premul_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3] as u16;
        dst[0] = ((src[2] as u16 * a + 127) / 255) as u8;
        dst[1] = ((src[1] as u16 * a + 127) / 255) as u8;
        dst[2] = ((src[0] as u16 * a + 127) / 255) as u8;
        dst[3] = src[3];
    }
    out
}

fn hash_bytes_u64(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    for chunk in bytes.chunks(64).take(64) {
        chunk.hash(&mut h);
    }
    h.finish()
}

/// Collect up to `limit` recently opened files from Windows' `%APPDATA%\Microsoft\Windows\Recent`
/// folder (sorted newest-first) for Spotlight quick access.
fn collect_recent_files(limit: usize) -> Vec<SpotlightItem> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Vec::new();
    };
    let recent_dir = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Recent");
    let Ok(entries) = std::fs::read_dir(&recent_dir) else {
        return Vec::new();
    };
    let mut dated: Vec<(std::time::SystemTime, String, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let title = stem.trim();
        if title.is_empty() {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        dated.push((modified, title.to_string(), path.to_string_lossy().to_string()));
    }
    dated.sort_by(|a, b| b.0.cmp(&a.0));
    dated
        .into_iter()
        .take(limit)
        .map(|(_, title, path)| SpotlightItem::file(title, path))
        .collect()
}
