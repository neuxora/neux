use super::*;

pub(crate) fn format_dock_lrc(
    synced: &[crate::services::lrclib::LyricLine],
    romaji: &[Option<String>],
    mode: &str,
    order: &str,
    ja_on: bool,
    ko_on: bool,
    offset_ms: i64,
) -> String {
    let mut out = String::new();
    for (i, line) in synced.iter().enumerate() {
        let r = romaji.get(i).and_then(|r| r.as_deref());
        let (primary, secondary) = display_pair(&line.text, r, mode, order, ja_on, ko_on);
        let text = match secondary {
            Some(sec) => format!("{primary} \u{00B7} {sec}"),
            None => primary.to_string(),
        };
        let t_adj = (line.time_ms as i64 - offset_ms).max(0) as u64;
        let mins = t_adj / 60_000;
        let secs = (t_adj % 60_000) / 1_000;
        let centis = (t_adj % 1_000) / 10;
        out.push_str(&format!("[{:02}:{:02}.{:02}]{}\n", mins, secs, centis, text));
    }
    out
}

/// LRC payload pushed to the dock. Empty when lyrics are hidden or unavailable so the dock clears
/// stale lines instead of keeping the previous track's lyrics.
pub(crate) fn dock_lrc_payload(
    show_lyrics: bool,
    synced: &[crate::services::lrclib::LyricLine],
    romaji: &[Option<String>],
    plain: Option<&str>,
    mode: &str,
    order: &str,
    ja_on: bool,
    ko_on: bool,
    offset_ms: i64,
) -> String {
    if !show_lyrics {
        return String::new();
    }
    if !synced.is_empty() {
        return format_dock_lrc(synced, romaji, mode, order, ja_on, ko_on, offset_ms);
    }
    plain.unwrap_or("").to_string()
}

impl AppState {
    pub(super) fn build_dock_callbacks(&self) -> neux_dock::DockCallbacks {
        let bus_settings = self.bus.clone();
        let bus_settings_at = self.bus.clone();
        let bus_ask = self.bus.clone();
        let bus_toggle = self.bus.clone();
        let bus_cfg = self.bus.clone();
        let store_cfg = Arc::clone(&self.settings_store);
        let bus_restore = self.bus.clone();
        let bus_vol = self.bus.clone();
        let bus_quit = self.bus.clone();
        let bus_timer = self.bus.clone();
        let bus_note = self.bus.clone();
        let bus_photo = self.bus.clone();
        let store_photo = Arc::clone(&self.settings_store);
        let raw_hwnd = self.hwnd.0 as isize;
        neux_dock::DockCallbacks {
            on_open_settings: Some(Arc::new(move || {
                bus_settings.emit(AppEvent::TrayAction(TrayCommand::OpenSettings));
            })),
            on_open_settings_at: Some(Arc::new(move |section| {
                crate::settings_window::set_pending_section(&section);
                bus_settings_at.emit(AppEvent::TrayAction(TrayCommand::OpenSettings));
            })),
            on_open_ask_neux: Some(Arc::new(move || {
                bus_ask.emit(AppEvent::HotkeyAskXarr);
            })),
            on_toggle_notch: Some(Arc::new(move || {
                bus_toggle.emit(AppEvent::TrayAction(TrayCommand::ToggleExpand));
            })),
            on_config_changed: Some(Arc::new(move |cfg| {
                if let Ok(val) = serde_json::to_value(&cfg) {
                    if let Err(e) =
                        store_cfg.update_patch(serde_json::json!({ "dock": val }))
                    {
                        crate::services::log::error(
                            "store",
                            format!("Failed to persist dock config: {e}"),
                        );
                    }
                    bus_cfg.emit(AppEvent::SettingsChanged);
                }
            })),
            on_emergency_restore: Some(Arc::new(move || {
                bus_restore.emit(AppEvent::DockEmergencyRestore);
            })),
            on_volume_changed: Some(Arc::new(move |vol, muted| {
                let v = vol.clamp(0.0, 1.0);
                let at_bound = if v <= 0.001 {
                    Some("min".to_string())
                } else if v >= 0.999 {
                    Some("max".to_string())
                } else {
                    None
                };
                bus_vol.emit(AppEvent::Hud(HudEventPayload {
                    kind: "volume".to_string(),
                    value: v,
                    muted: Some(muted),
                    active: None,
                    label: None,
                    at_bound,
                }));
            })),
            on_quit_app: Some(Arc::new(move || {
                bus_quit.emit(AppEvent::TrayAction(TrayCommand::Exit));
            })),
            on_start_timer: Some(Arc::new(move |seconds, label| {
                bus_timer.emit(AppEvent::StartTimer { label, seconds });
            })),
            on_add_note: Some(Arc::new(move |text| {
                bus_note.emit(AppEvent::AddNote(text));
            })),
            on_photo_gif_changed: Some(Arc::new(move |path| {
                if let Err(e) = store_photo
                    .update_patch(serde_json::json!({ "general": { "photoGifPath": path } }))
                {
                    crate::services::log::error("store", format!("Failed to save the photo: {e}"));
                }
                bus_photo.emit(AppEvent::SettingsChanged);
            })),
            on_dnd_changed: Some(Arc::new(move |dnd| {
                if raw_hwnd != 0 {
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            HWND(raw_hwnd as *mut core::ffi::c_void),
                            WM_APP_DOCK_DND,
                            WPARAM(dnd as usize),
                            LPARAM(0),
                        );
                    }
                }
            })),
            on_scenario_profile_changed: Some(Arc::new(move |profile| {
                if raw_hwnd != 0 {
                    let code: usize = match profile.as_str() {
                        "work" => 1,
                        "gaming" => 2,
                        _ => 0,
                    };
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            HWND(raw_hwnd as *mut core::ffi::c_void),
                            WM_APP_DOCK_SCENARIO,
                            WPARAM(code),
                            LPARAM(0),
                        );
                    }
                }
            })),
        }
    }

    pub(super) fn sync_dock_runtime(&mut self) {
        if self.settings.dock.active() {
            let mut cfg = self.settings.dock.clone();
            cfg.hide_from_capture = self.settings.general.hide_from_capture;
            cfg.widgets.photo_gif = self.settings.general.photo_gif_enabled;
            cfg.font_family = self.settings.appearance.font_family.clone();
            if let Some(dock) = &self.dock {
                dock.update_config(cfg);
                dock.update_live_data(neux_dock::DockLiveData {
                    user_profile_name: Some(self.settings.general.profile_name.clone()),
                    user_profile_avatar: Some(self.settings.general.profile_avatar_path.clone()),
                    photo_gif_path: Some(self.settings.general.photo_gif_path.clone()),
                    dnd_enabled: Some(self.dock_dnd_active),
                    scenario_profile: Some(self.applied_scenario.clone()),
                    settings_entries: Some(self.build_dock_settings_entries()),
                    notch: Some(self.build_dock_notch()),
                    ..Default::default()
                });
            } else {
                let cb = self.build_dock_callbacks();
                match neux_dock::DockRuntime::start(cfg, cb) {
                    Ok(rt) => {
                        crate::services::log::info("dock", "Neux Dock runtime started");
                        self.dock = Some(rt);
                        self.push_dock_live_data_full();
                    }
                    Err(e) => {
                        crate::services::log::error(
                            "dock",
                            format!("Neux Dock start failed: {e}"),
                        );
                    }
                }
            }
        } else if let Some(mut dock) = self.dock.take() {
            dock.shutdown();
            crate::services::log::info("dock", "Neux Dock runtime stopped");
        }
    }

    pub(super) fn build_dock_media(&mut self) -> neux_dock::DockLiveMedia {
        let elapsed_ms = self.media_snapshot_at.elapsed().as_millis() as u64;
        let pos_ms = extrapolate_position(
            self.media.position_ms,
            self.media.duration_ms,
            self.media.playing,
            elapsed_ms,
        );
        let album_art_rgba = match self.media.art_hash.as_deref() {
            Some(hash) => {
                let cached_hit = self
                    .dock_art_cache
                    .as_ref()
                    .is_some_and(|(h, _)| h == hash);
                if !cached_hit {
                    let decoded = self
                        .media_ctrl
                        .art_cache
                        .get(hash)
                        .and_then(|a| decode_album_art_rgba(&a.bytes));
                    self.dock_art_cache = decoded.map(|px| (hash.to_string(), px));
                }
                self.dock_art_cache.as_ref().map(|(_, px)| px.clone())
            }
            None => {
                self.dock_art_cache = None;
                None
            }
        };
        let lrc_lyrics = Some({
            let m = &self.settings.music;
            let (synced, romaji, plain): (
                &[crate::services::lrclib::LyricLine],
                &[Option<String>],
                Option<&str>,
            ) = match self.lyrics.as_ref() {
                Some(l) => (&l.synced, &l.romaji, l.plain.as_deref()),
                None => (&[], &[], None),
            };
            dock_lrc_payload(
                m.show_lyrics,
                synced,
                romaji,
                plain,
                &m.lyrics_display_mode,
                &m.lyrics_line_order,
                m.romanize_japanese,
                m.romanize_korean,
                self.effective_lyrics_offset_ms(),
            )
        });
        neux_dock::DockLiveMedia {
            title: self.media.title.clone(),
            artist: self.media.artist.clone(),
            album: self.media.album.clone(),
            playing: self.media.has_session && self.media.playing,
            position_ms: pos_ms,
            duration_ms: self.media.duration_ms,
            audio_level: self.audio_level,
            album_art_rgba,
            lrc_lyrics,
        }
    }

    pub(super) fn build_dock_weather(&self) -> Option<neux_dock::DockLiveWeather> {
        let w = self.weather.get()?;
        let location = if self.settings.prayer.city.trim().is_empty() {
            "Local Weather".to_string()
        } else {
            self.settings.prayer.city.clone()
        };
        let hourly = w
            .hourly
            .iter()
            .take(6)
            .map(|h| neux_dock::HourlyForecastSlot {
                hour_label: h.hour_label.clone(),
                temp_c: h.temp_c as f32,
                condition: map_weather_condition(&h.symbol_code, &h.condition),
            })
            .collect();
        let daily = w
            .daily
            .iter()
            .take(7)
            .map(|d| neux_dock::DailyForecastSlot {
                day_label: d.day_label.clone(),
                condition: map_weather_condition(&d.symbol_code, &d.condition),
                high_c: d.high_c as f32,
                low_c: d.low_c as f32,
                precip_pct: d.precip_pct,
            })
            .collect();
        Some(neux_dock::DockLiveWeather {
            location,
            temp_c: w.temp_c as f32,
            feels_like_c: w.feels_like_c.unwrap_or(w.temp_c) as f32,
            humidity_pct: w.humidity.unwrap_or(50.0).clamp(0.0, 100.0).round() as u8,
            wind_kph: w.wind_kmh.unwrap_or(0.0) as f32,
            condition: map_weather_condition(&w.symbol_code, &w.condition),
            use_fahrenheit: false,
            hourly,
            daily,
        })
    }

    pub(super) fn build_dock_shelf(&self) -> Vec<std::path::PathBuf> {
        self.shelf_items
            .iter()
            .map(|it| std::path::PathBuf::from(&it.path))
            .collect()
    }

    pub(super) fn build_dock_calendar(&self) -> Vec<neux_dock::DockLiveCalendarEvent> {
        use chrono::Datelike;
        let items = self.agenda.items(&self.pages.todo);
        items
            .into_iter()
            .enumerate()
            .map(|(idx, it)| {
                let d = it.when.date();
                let start_time = if it.all_day {
                    "All day".to_string()
                } else {
                    it.when.format("%H:%M").to_string()
                };
                neux_dock::DockLiveCalendarEvent {
                    id: format!("agenda-{idx}-{}", d.format("%Y%m%d")),
                    title: it.title,
                    date_ymd: (d.year(), d.month(), d.day()),
                    start_time,
                    end_time: String::new(),
                    location: None,
                }
            })
            .collect()
    }

    pub(super) fn build_dock_audio_devices(&self) -> Vec<neux_dock::DockLiveAudioDevice> {
        self.audio_devices
            .iter()
            .map(|d| neux_dock::DockLiveAudioDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                is_default: d.is_default,
            })
            .collect()
    }

    pub(super) fn build_dock_notifications(&self) -> Vec<neux_dock::DockLiveNotification> {
        let show_preview = self.settings.today.notification_preview;
        self.notifications
            .iter()
            .map(|raw| {
                let item = crate::platform::notifications::redact(raw, show_preview);
                let ts_label = chrono::DateTime::from_timestamp(item.timestamp, 0)
                    .map(|dt| dt.with_timezone(&Local).format("%H:%M").to_string())
                    .unwrap_or_default();
                neux_dock::DockLiveNotification {
                    id: item.id,
                    app_name: item.app_name,
                    title: item.title,
                    body: item.body,
                    timestamp_label: ts_label,
                }
            })
            .collect()
    }

    pub(super) fn build_dock_sys_stats(&self) -> neux_dock::DockLiveSysStats {
        neux_dock::DockLiveSysStats {
            cpu_pct: self.sys_pulse.cpu_pct,
            ram_pct: self.sys_pulse.ram_pct,
            ram_used_gb: self.sys_pulse.ram_used_gb,
            ram_total_gb: self.sys_pulse.ram_total_gb,
            net_down_mbps: self.sys_pulse.net_down_kbps / 1000.0,
            net_up_mbps: self.sys_pulse.net_up_kbps / 1000.0,
            battery_percent: self.battery.has_battery.then_some(self.battery.percent),
            on_ac_power: self.battery.plugged_in || self.battery.charging,
        }
    }

    pub(super) fn build_dock_clipboard(&self) -> Vec<String> {
        self.clip_items.iter().map(|it| it.text.clone()).collect()
    }

    pub(super) fn build_dock_settings_entries(&self) -> Vec<neux_dock::DockLiveSettingsEntry> {
        dock_settings_entries_for_lang(crate::services::i18n::language_from_settings(
            &self.settings,
        ))
    }

    pub(super) fn build_dock_prayer_schedule(&self) -> Vec<(String, String, bool)> {
        let now = Local::now().naive_local();
        let next = self.prayer_rt.next(now);
        self.prayer_rt
            .day
            .times
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    PRAYER_NAMES[i].to_string(),
                    t.format("%H:%M").to_string(),
                    i == next.idx,
                )
            })
            .collect()
    }

    pub(super) fn push_dock_live_data_full(&mut self) {
        if self.dock.is_none() {
            return;
        }
        if self.audio_devices.is_empty() {
            self.audio_devices = crate::platform::audio_devices::list_output_devices();
        }
        let data = neux_dock::DockLiveData {
            media: Some(self.build_dock_media()),
            weather: self.build_dock_weather(),
            shelf_paths: Some(self.build_dock_shelf()),
            calendar_events: Some(self.build_dock_calendar()),
            audio_devices: Some(self.build_dock_audio_devices()),
            notifications: Some(self.build_dock_notifications()),
            sys_stats: Some(self.build_dock_sys_stats()),
            master_volume: None,
            master_muted: None,
            clipboard_items: Some(self.build_dock_clipboard()),
            settings_entries: Some(self.build_dock_settings_entries()),
            prayer_schedule: Some(self.build_dock_prayer_schedule()),
            user_profile_name: Some(self.settings.general.profile_name.clone()),
            user_profile_avatar: Some(self.settings.general.profile_avatar_path.clone()),
            photo_gif_path: Some(self.settings.general.photo_gif_path.clone()),
            dnd_enabled: Some(self.dock_dnd_active),
            scenario_profile: Some(self.applied_scenario.clone()),
            media_audio_level: None,
            media_progress: None,
            notch: Some(self.build_dock_notch()),
        };
        if let Some(dock) = &self.dock {
            dock.update_live_data(data);
        }
    }

    /// The space the menu bar keeps free. It is the widest compact Notch, so the items stay put
    /// while the Notch grows and shrinks with lyrics.
    fn build_dock_notch(&self) -> neux_dock::DockLiveNotch {
        self.monitor_ctrl
            .last_geometry()
            .filter(|_| self.settings.general.island_enabled)
            .map(|g| neux_dock::DockLiveNotch {
                center_x: g.x + g.width / 2,
                top: g.y,
                width: (f64::from(crate::render::tokens::LYRIC_W_MAX) * g.effective_scale).ceil()
                    as i32,
            })
            .unwrap_or_default()
    }

    pub(super) fn push_dock_notch(&self) {
        if let Some(dock) = &self.dock {
            dock.update_live_data(neux_dock::DockLiveData {
                notch: Some(self.build_dock_notch()),
                ..Default::default()
            });
        }
    }

    pub(super) fn push_dock_media(&mut self) {
        if self.dock.is_none() {
            return;
        }
        let media = self.build_dock_media();
        if let Some(dock) = &self.dock {
            dock.update_live_data(neux_dock::DockLiveData {
                media: Some(media),
                ..Default::default()
            });
        }
    }

    pub(super) fn push_dock_audio_level(&self, level: f32) {
        let Some(dock) = &self.dock else { return };
        let elapsed_ms = self.media_snapshot_at.elapsed().as_millis() as u64;
        let pos_ms = extrapolate_position(
            self.media.position_ms,
            self.media.duration_ms,
            self.media.playing,
            elapsed_ms,
        );
        let progress = if self.media.duration_ms > 0 {
            (pos_ms as f32 / self.media.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        dock.update_live_data(neux_dock::DockLiveData {
            media_audio_level: Some(level),
            media_progress: Some(progress),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_weather(&self) {
        let Some(dock) = &self.dock else { return };
        if let Some(weather) = self.build_dock_weather() {
            dock.update_live_data(neux_dock::DockLiveData {
                weather: Some(weather),
                ..Default::default()
            });
        }
    }

    pub(super) fn push_dock_shelf(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            shelf_paths: Some(self.build_dock_shelf()),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_calendar(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            calendar_events: Some(self.build_dock_calendar()),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_audio_devices(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            audio_devices: Some(self.build_dock_audio_devices()),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_notifications(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            notifications: Some(self.build_dock_notifications()),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_sys_stats(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            sys_stats: Some(self.build_dock_sys_stats()),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_clipboard(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            clipboard_items: Some(self.build_dock_clipboard()),
            ..Default::default()
        });
    }

    pub(super) fn push_dock_prayer(&self) {
        let Some(dock) = &self.dock else { return };
        dock.update_live_data(neux_dock::DockLiveData {
            prayer_schedule: Some(self.build_dock_prayer_schedule()),
            ..Default::default()
        });
    }

    pub(super) fn shutdown_dock_and_restore_shell(&mut self) {
        crate::platform::windows_osd::shutdown_windows_osd_suppressor();
        if let Some(mut dock) = self.dock.take() {
            dock.shutdown();
        }
        neux_dock::shell::emergency_restore_windows_shell();
    }
}

fn dock_settings_entries_for_lang(
    lang: crate::services::i18n::Language,
) -> Vec<neux_dock::DockLiveSettingsEntry> {
    use crate::services::i18n::Language;
    let entries = match lang {
        Language::En => crate::settings_window::sections::search_entries(),
        Language::Id => crate::settings_window::sections::search_entries_in(lang),
    };
    entries
        .into_iter()
        .map(|(title, section, keywords)| neux_dock::DockLiveSettingsEntry {
            title: title.to_string(),
            section: section.to_string(),
            keywords: keywords.into_iter().map(|k| k.to_string()).collect(),
        })
        .collect()
}

fn map_weather_condition(
    symbol_code: &str,
    condition: &str,
) -> neux_dock::widgets::WeatherCondition {
    use neux_dock::widgets::WeatherCondition;
    let s = symbol_code.to_ascii_lowercase();
    let c = condition.to_ascii_lowercase();
    if s.contains("thunder") || c.contains("storm") || c.contains("thunder") {
        WeatherCondition::Storm
    } else if s.contains("snow") || s.contains("sleet") || c.contains("snow") {
        WeatherCondition::Snow
    } else if s.contains("rain") || s.contains("drizzle") || c.contains("rain") {
        WeatherCondition::Rain
    } else if s.contains("fog") || c.contains("fog") || c.contains("mist") {
        WeatherCondition::Fog
    } else if s.contains("partlycloudy") || s.contains("fair") || c.contains("partly") {
        WeatherCondition::PartlyCloudy
    } else if s.contains("cloudy") || c.contains("cloud") || c.contains("overcast") {
        WeatherCondition::Cloudy
    } else {
        WeatherCondition::Clear
    }
}

fn decode_album_art_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone,
        WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let wic: IWICImagingFactory2 =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        conv.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let target = 64u32;
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&conv, target, target, WICBitmapInterpolationModeFant)
            .ok()?;
        let stride = target * 4;
        let mut rgba = vec![0u8; (stride * target) as usize];
        scaler
            .CopyPixels(std::ptr::null(), stride, &mut rgba)
            .ok()?;
        Some((target, target, rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::i18n::Language;
    use crate::services::lrclib::LyricLine;

    fn ll(t: u64, s: &str) -> LyricLine {
        LyricLine {
            time_ms: t,
            text: s.to_string(),
        }
    }

    #[test]
    fn dock_lrc_applies_display_mode_and_offset() {
        let lines = vec![ll(1000, "夜に駆ける"), ll(2000, "Hello")];
        let romaji = vec![Some("夜ni駆keru".to_string()), None];
        let both = format_dock_lrc(&lines, &romaji, "both", "originalTop", true, true, 500);
        assert_eq!(
            both,
            "[00:00.50]夜に駆ける \u{00B7} 夜ni駆keru\n[00:01.50]Hello\n"
        );
        let romaji_top = format_dock_lrc(&lines, &romaji, "both", "romajiTop", true, true, 0);
        assert_eq!(
            romaji_top,
            "[00:01.00]夜ni駆keru \u{00B7} 夜に駆ける\n[00:02.00]Hello\n"
        );
        let romaji_only = format_dock_lrc(&lines, &romaji, "romaji", "originalTop", true, true, 0);
        assert_eq!(romaji_only, "[00:01.00]夜ni駆keru\n[00:02.00]Hello\n");
        let original_only = format_dock_lrc(&lines, &romaji, "original", "originalTop", true, true, 0);
        assert_eq!(original_only, "[00:01.00]夜に駆ける\n[00:02.00]Hello\n");
        let ja_off = format_dock_lrc(&lines, &romaji, "both", "originalTop", false, true, 0);
        assert_eq!(ja_off, "[00:01.00]夜に駆ける\n[00:02.00]Hello\n");
        let clamped = format_dock_lrc(&lines, &romaji, "original", "originalTop", true, true, 5000);
        assert_eq!(clamped, "[00:00.00]夜に駆ける\n[00:00.00]Hello\n");
    }

    #[test]
    fn dock_lrc_payload_respects_show_lyrics_and_clears_stale_lines() {
        let lines = vec![ll(1000, "夜に駆ける"), ll(2000, "Hello")];
        let romaji = vec![Some("夜ni駆keru".to_string()), None];
        // Show lyrics off: empty payload even with synced lyrics, so the dock clears its lines.
        assert_eq!(
            dock_lrc_payload(false, &lines, &romaji, Some("plain"), "both", "originalTop", true, true, 0),
            ""
        );
        // Show lyrics on: formatted LRC follows the display mode.
        assert_eq!(
            dock_lrc_payload(true, &lines, &romaji, None, "both", "originalTop", true, true, 0),
            "[00:01.00]夜に駆ける \u{00B7} 夜ni駆keru\n[00:02.00]Hello\n"
        );
        assert_eq!(
            dock_lrc_payload(true, &lines, &romaji, None, "original", "originalTop", true, true, 0),
            "[00:01.00]夜に駆ける\n[00:02.00]Hello\n"
        );
        // Plain fallback when there are no synced lines; empty when nothing is available.
        assert_eq!(
            dock_lrc_payload(true, &[], &[], Some("plain line"), "both", "originalTop", true, true, 0),
            "plain line"
        );
        assert_eq!(
            dock_lrc_payload(true, &[], &[], None, "both", "originalTop", true, true, 0),
            ""
        );
    }

    #[test]
    fn dock_settings_entries_follow_selected_language() {
        let en = dock_settings_entries_for_lang(Language::En);
        let id = dock_settings_entries_for_lang(Language::Id);
        assert!(!en.is_empty());
        assert_eq!(en.len(), id.len());
        assert_ne!(en, id);
        assert!(en.iter().any(|e| e.title == "Language" && e.section == "General"));
        assert!(id.iter().any(|e| e.title == "Bahasa" && e.section == "Umum"));
        assert!(!id.iter().any(|e| e.section == "General"));
    }
}
