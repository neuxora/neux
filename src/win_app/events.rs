use super::*;

impl AppState {
    /// 1 Hz: prayer reminders / midnight recompute + background data refresh.
    pub(super) fn tick_c2(&mut self) {
        let now = Local::now().naive_local();
        let prayer_page_visible = !self.settings.pages.hidden.iter().any(|p| p == "prayer");
        for r in self.prayer_rt.tick(&self.settings.prayer, now) {
            if self.effective_notch_alerts() && prayer_page_visible {
                self.fire_prayer_reminder(r);
            }
        }
        {
            use chrono::Timelike;
            let m = |t: chrono::NaiveDateTime| (t.hour() * 60 + t.minute()) as i32;
            let d = &self.prayer_rt.day;
            let anchors = if self.settings.prayer.enabled {
                [m(d.times[0]), m(d.sunrise), m(d.times[1]), m(d.times[3]), m(d.times[4])]
            } else {
                crate::services::day_tint::FALLBACK
            };
            let mins = (now.hour() * 60 + now.minute()) as f32 + now.second() as f32 / 60.0;
            self.day_tint_col = crate::services::day_tint::day_tint(mins, anchors);
        }
        self.agenda
            .refresh_if_due(&self.tokio_rt, &self.bus, &self.settings.todo.calendar_ics_url);
        let w = &self.settings.widgets;
        let dock_weather = self.settings.dock.enabled && self.settings.dock.widgets.weather;
        if w.left == "weather" || w.right == "weather" || dock_weather {
            self.weather.refresh_if_due(
                &self.tokio_rt,
                &self.bus,
                self.settings.prayer.lat,
                self.settings.prayer.lon,
            );
        }
    }

    /// Early / at-time reminder as a Celestial Prayer Time Card, plus optional SMTC auto-pause & chime.
    pub(super) fn fire_prayer_reminder(&mut self, r: Reminder) {
        let s = &self.settings.prayer;
        let name = PRAYER_NAMES[r.idx];
        let hhmm = self.prayer_rt.day.times[r.idx].format("%H:%M").to_string();
        let payload = match r.kind {
            ReminderKind::Early => Some(crate::platform::system_hud::prayer_card_payload(name, &hhmm, true)),
            ReminderKind::AtTime => {
                if s.pause_media && self.media.playing {
                    self.media_ctrl.pause_detached();
                }
                if s.reminder {
                    if s.sound {
                        self.chime();
                    }
                    Some(crate::platform::system_hud::prayer_card_payload(name, &hhmm, false))
                } else {
                    None
                }
            }
        };
        if let Some(p) = payload {
            self.bus.emit(AppEvent::Popup(p));
        }
    }

    pub(super) fn show_transient_popup(&mut self, p: PopupEventPayload, dismiss_ms: u32) {
        self.active_popup = Some(p);
        self.active_hud = None;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_HUD_DISMISS);
            let _ = SetTimer(self.hwnd, TIMER_POPUP_DISMISS, dismiss_ms, None);
        }
        self.sync_target_springs();
    }

    pub(super) fn handle_preview_event(&mut self, kind: crate::platform::events::PreviewKind) {
        use crate::platform::events::PreviewKind;
        use crate::render::pages::{Peek, PeekSource};
        use crate::services::activities::{ActState, ActivityMsg};

        match kind {
            PreviewKind::VolumeHud => {
                self.set_expanded(false);
                self.active_popup = None;
                self.active_hud = Some(HudEventPayload {
                    kind: "volume".to_string(),
                    value: 0.72,
                    muted: Some(false),
                    active: None,
                    label: Some("72%".to_string()),
                    at_bound: None,
                });
                self.springs.hud_level.set_target(0.72, SpringPreset::Hud);
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_POPUP_DISMISS);
                    let _ = SetTimer(self.hwnd, TIMER_HUD_DISMISS, 1800, None);
                }
                self.sync_target_springs();
            }
            PreviewKind::BluetoothCard => {
                self.set_expanded(false);
                self.show_transient_popup(
                    PopupEventPayload {
                        kind: "bluetooth".to_string(),
                        title: "AirPods Pro".to_string(),
                        subtitle: "Connected".to_string(),
                        level: Some(85),
                        state: "connected".to_string(),
                    },
                    3000,
                );
            }
            PreviewKind::ChargingCard => {
                self.set_expanded(false);
                let payload = crate::platform::system_hud::preview_charging_card(82);
                self.show_transient_popup(payload, 3000);
            }
            PreviewKind::DownloadActivity => {
                self.set_expanded(false);
                self.active_hud = None;
                self.active_popup = None;
                self.activities.apply(
                    ActivityMsg {
                        id: "dl:neux-preview.zip".to_string(),
                        label: "neux-preview.zip".to_string(),
                        value: Some(64),
                        state: ActState::Running,
                        clear: false,
                        action: None,
                    },
                    Instant::now(),
                );
                let bus = self.bus.clone();
                self.tokio_rt.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    bus.emit(AppEvent::Activity(ActivityMsg {
                        id: "dl:neux-preview.zip".to_string(),
                        label: "neux-preview.zip".to_string(),
                        value: Some(100),
                        state: ActState::Done,
                        clear: false,
                        action: None,
                    }));
                });
                self.sync_target_springs();
            }
            PreviewKind::Notification => {
                self.set_expanded(false);
                self.show_transient_popup(
                    PopupEventPayload {
                        kind: "notification".to_string(),
                        title: "Messages".to_string(),
                        subtitle: "Neux Liquid Glass looks awesome".to_string(),
                        level: None,
                        state: "Messages".to_string(),
                    },
                    3200,
                );
            }
            PreviewKind::FocusSummary => {
                self.set_expanded(false);
                self.active_hud = None;
                self.active_popup = None;
                self.pages.peeks.push_back(Peek {
                    source: PeekSource::FocusSummary,
                    title: "Focus done \u{00B7} 3 notifications".to_string(),
                    subtitle: "Tap Show to review".to_string(),
                    shown_at: None,
                    url: None,
                });
                self.sync_target_springs();
            }
            PreviewKind::ColorPicker => {
                self.set_expanded(false);
                self.active_hud = None;
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_POPUP_DISMISS);
                }
                self.eyedropper_active = true;
                self.eyedropper_arm_released = false;
                if let Some(sample) = crate::platform::color_picker::sample_cursor_color() {
                    self.active_popup = Some(PopupEventPayload {
                        kind: "color".to_string(),
                        title: sample.hex.clone(),
                        subtitle: "Click to pick \u{00B7} Esc".to_string(),
                        level: None,
                        state: sample.hex,
                    });
                }
                self.sync_target_springs();
                self.ensure_anim_timer();
            }
            PreviewKind::QuickMirror => {
                if self.webcam_mirror.is_some() {
                    self.stop_mirror();
                    self.set_expanded(false);
                } else {
                    self.ask = None;
                    self.stop_qr_share();
                    match crate::platform::webcam::WebcamMirror::start() {
                        Ok(mirror) => {
                            self.webcam_mirror = Some(mirror);
                            self.set_expanded(true);
                            self.sync_target_springs();
                            self.ensure_anim_timer();
                        }
                        Err(err) => {
                            self.show_transient_popup(
                                PopupEventPayload {
                                    kind: "privacy".to_string(),
                                    title: "Quick Mirror".to_string(),
                                    subtitle: err,
                                    level: None,
                                    state: "cam".to_string(),
                                },
                                2800,
                            );
                        }
                    }
                }
            }
            PreviewKind::CaffeineToggle => {
                let on = self.caffeine.toggle();
                self.set_expanded(false);
                self.show_transient_popup(
                    PopupEventPayload {
                        kind: "caffeine".to_string(),
                        title: if on { "Caffeine On" } else { "Caffeine Off" }.to_string(),
                        subtitle: if on {
                            "Screen stays awake"
                        } else {
                            "Normal sleep restored"
                        }
                        .to_string(),
                        level: None,
                        state: if on { "caffeine_on" } else { "caffeine_off" }.to_string(),
                    },
                    2400,
                );
            }
            PreviewKind::PrayerCard => {
                let next = self.prayer_rt.next(Local::now().naive_local());
                let hhmm = next.at.format("%H:%M").to_string();
                self.set_expanded(false);
                self.chime();
                self.show_transient_popup(
                    crate::platform::system_hud::prayer_card_payload(
                        PRAYER_NAMES[next.idx],
                        &hhmm,
                        false,
                    ),
                    6000,
                );
            }
        }
    }

    /// 1 Hz: the Notch panel of a Discord call. Returns whether it changed.
    pub(super) fn tick_call(&mut self) -> bool {
        let before = (self.call_since.is_some(), self.call_warned);
        if self.settings.music.call_panel && self.call_duck.in_call() {
            self.call_since.get_or_insert_with(Instant::now);
            if self.call_duck.take_talked() && self.call_duck.muted() {
                self.call_warned = Some(Instant::now());
            }
            let old = |t: Instant| t.elapsed().as_secs_f32() >= crate::render::call::WARN_SECS;
            if self.call_warned.is_some_and(old) {
                self.call_warned = None;
            }
        } else {
            (self.call_since, self.call_warned) = (None, None);
        }
        let changed = before != (self.call_since.is_some(), self.call_warned);
        if changed {
            self.sync_target_springs();
        }
        changed
    }

    /// 1 Hz service tick: focus timer, reminders, peek expiry, iCal refresh.
    pub(super) fn tick_pages(&mut self) {
        let phase_before = (self.pages.focus.timer.phase, self.pages.focus.timer.running);
        let (chime, peeks_changed) = self
            .pages
            .tick(&self.settings, self.overlay_state.is_expanded());
        // F8: a Pomodoro phase ending, or the water goal first reached today, cheers the mascot up.
        let goal_met = self.pages.water.log.intake_ml
            >= crate::services::water::goal_ml(&self.settings.water);
        let finished = (self.pages.focus.timer.phase, self.pages.focus.timer.running) != phase_before
            && phase_before.1;
        let pomodoro_visible = !self.settings.pages.hidden.iter().any(|p| p == "pomodoro");
        if finished && phase_before.0 == crate::services::focus::Phase::Focus {
            let summary = self.focus_summary.finish();
            if self.effective_notch_alerts() && pomodoro_visible {
                if let (true, Some(title)) = (self.settings.pomodoro.focus_summary, summary) {
                    self.pages.push_summary(crate::render::pages::PeekSource::FocusSummary, title);
                    self.sync_target_springs();
                }
            }
        }
        if self.call_held > 0 && !self.call_duck.in_call() {
            let lang = crate::services::i18n::language_from_settings(&self.settings);
            let title = crate::platform::call::summary(lang, std::mem::take(&mut self.call_held));
            if let Some(title) = title.filter(|_| self.effective_notch_alerts()) {
                self.pages.push_summary(crate::render::pages::PeekSource::CallSummary, title);
                self.sync_target_springs();
            }
        }
        if finished || (goal_met && self.water_goal_met == Some(false)) {
            self.happy_until =
                Some(Instant::now() + std::time::Duration::from_secs_f32(crate::services::mood::HAPPY_SECS));
        }
        self.water_goal_met = Some(goal_met);
        if chime {
            self.chime();
        }
        // F1: Code in the foreground for 3 min with the timer idle -> one "Start a focus session?" per hour.
        let nudge = self.effective_notch_alerts()
            && pomodoro_visible
            && self.settings.general.context_aware
            && crate::platform::foreground::should_nudge(
                self.code_since.map_or(0, |t| t.elapsed().as_secs()),
                !self.pages.focus.timer.running,
                self.overlay_state.is_expanded(),
                self.last_nudge.map(|t| t.elapsed().as_secs()),
            );
        if nudge {
            self.last_nudge = Some(Instant::now());
            self.pages.push_focus_nudge();
        }
        if peeks_changed || nudge {
            self.sync_target_springs();
        }
    }

    /// 1 Hz: sample SystemPulse only when compact telemetry, the system_pulse widget, or Dock sys_stats is active.
    pub(super) fn tick_sys_pulse(&mut self) {
        let need = self.settings.general.compact_sys_pulse
            || self.settings.widgets.left == "system_pulse"
            || self.settings.widgets.right == "system_pulse"
            || (self.settings.dock.enabled && self.settings.dock.widgets.sys_stats);
        if need {
            self.sys_pulse = self.sys_pulse_sampler.sample();
        }
    }

    /// Poll live cursor color while interactive Eyedropper mode is active.
    pub(super) fn tick_eyedropper(&mut self) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
        };
        if !self.eyedropper_active {
            return;
        }
        let ldown = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let rdown = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
        if rdown || esc {
            self.eyedropper_active = false;
            self.eyedropper_arm_released = false;
            self.active_popup = None;
            self.sync_target_springs();
            return;
        }
        let sample = crate::platform::color_picker::sample_cursor_color();
        if !self.eyedropper_arm_released {
            if !ldown {
                self.eyedropper_arm_released = true;
            }
        } else if ldown {
            self.eyedropper_active = false;
            self.eyedropper_arm_released = false;
            if let Some(s) = sample {
                let hex_copy = s.hex.clone();
                self.tokio_rt.spawn_blocking(move || {
                    let _ = crate::platform::clipboard::set_clipboard_unicode_text(&hex_copy);
                });
                self.chime();
                self.show_transient_popup(
                    PopupEventPayload {
                        kind: "color".to_string(),
                        title: s.hex.clone(),
                        subtitle: format!("Copied \u{00B7} {}", s.rgb_text),
                        level: None,
                        state: s.hex,
                    },
                    2800,
                );
            } else {
                self.active_popup = None;
                self.sync_target_springs();
            }
            return;
        }
        if let Some(s) = sample {
            let changed = self
                .active_popup
                .as_ref()
                .is_none_or(|p| p.kind != "color" || p.state != s.hex);
            if changed {
                self.active_popup = Some(PopupEventPayload {
                    kind: "color".to_string(),
                    title: s.hex.clone(),
                    subtitle: "Click to pick \u{00B7} Esc".to_string(),
                    level: None,
                    state: s.hex,
                });
                self.sync_target_springs();
            }
        }
    }

    pub(super) fn process_events(&mut self) {
        let events = self.bus.drain();
        let mut need_render = false;

        for ev in events {
            match ev {
                AppEvent::MediaChanged(state) => {
                    self.media = state;
                    self.call_duck.set_sources(&self.media.all_apps);
                    self.media_snapshot_at = Instant::now();
                    self.maybe_fetch_lyrics(false);
                    self.sync_target_springs();
                    self.push_dock_media();
                    need_render = true;
                }
                AppEvent::BatteryChanged(bat) => {
                    self.battery = bat;
                    self.push_dock_sys_stats();
                    need_render = true;
                }
                AppEvent::Hud(hud) => {
                    if hud.kind == "volume" {
                        if let Some(dock) = &self.dock {
                            dock.update_live_data(neux_dock::DockLiveData {
                                master_volume: Some(hud.value.clamp(0.0, 1.0)),
                                master_muted: hud.muted,
                                ..Default::default()
                            });
                        }
                    }
                    // Transient indicators never show over the expanded island.
                    if self.overlay_state.is_expanded() {
                        continue;
                    }
                    let target_pct = (hud.value * 100.0).clamp(0.0, 100.0);
                    self.springs.hud_level.set_target(target_pct, SpringPreset::Hud);
                    // Rubber-band: level key at 0%/100% kicks the pill width, spring settles it.
                    if let Some(v) = rubber_band_kick(hud.at_bound.as_deref()) {
                        self.springs.hud_bounce.velocity = v;
                        self.springs.hud_bounce.set_target(0.0, SpringPreset::Hud);
                        self.trigger_mascot_reaction(
                            crate::render::ui_compact::MascotReaction::Surprised,
                            2.0,
                        );
                    }
                    self.active_hud = Some(hud);
                    // Newest wins: a HUD replaces any popup.
                    self.active_popup = None;
                    self.sync_island_visibility();
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_POPUP_DISMISS);
                        // SetTimer on an existing id restarts the 1400ms countdown.
                        let _ = SetTimer(self.hwnd, TIMER_HUD_DISMISS, HUD_DISMISS_MS, None);
                    }
                    self.sync_target_springs();
                    self.ensure_anim_timer();
                    need_render = true;
                }
                AppEvent::Popup(p) => {
                    if self.overlay_state.is_expanded() {
                        continue;
                    }
                    // Smart Flow Mode: suppress non-critical popups while focusing.
                    let critical = p.kind == "battery"
                        && (p.state == "critical" || p.state == "low");
                    if self.in_flow_mute() && !critical {
                        self.focus_summary.record_popup();
                        continue;
                    }
                    let p_is_privacy = p.kind == "privacy";
                    let p_is_update = p.kind == "update";
                    let p_is_prayer = crate::platform::system_hud::is_prayer_card(&p);
                    let p_is_notif = p.kind == "notification";
                    let p_is_bt_low = p.kind == "bluetooth" && p.state == "low_battery";
                    if !self.effective_notch_alerts() && (p_is_prayer || p_is_notif || p_is_bt_low) {
                        continue;
                    }
                    if p_is_bt_low && !self.settings.hud.popup_bluetooth {
                        continue;
                    }
                    let p_is_card = crate::platform::system_hud::is_bluetooth_card(&p)
                        || crate::platform::system_hud::is_charging_card(&p);
                    if p_is_card || p_is_notif {
                        self.trigger_mascot_reaction(
                            crate::render::ui_compact::MascotReaction::Sparkle,
                            3.0,
                        );
                    }
                    self.active_popup = Some(p);
                    self.active_hud = None;
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_HUD_DISMISS);
                        let ms = if p_is_prayer {
                            6000
                        } else if p_is_update {
                            5000
                        } else if p_is_privacy {
                            2500
                        } else if p_is_card {
                            3000
                        } else {
                            POPUP_DISMISS_MS
                        };
                        let _ = SetTimer(self.hwnd, TIMER_POPUP_DISMISS, ms, None);
                    }
                    self.sync_target_springs();
                    need_render = true;
                }
                AppEvent::PageNav { direction } => {
                    self.end_input(true);
                    self.step_page(if direction == "prev" { -1 } else { 1 });
                    need_render = true;
                }
                AppEvent::PageNavTo { name } => {
                    let pages = self.visible_pages();
                    if let Some(idx) = pages.iter().position(|p| p.eq_ignore_ascii_case(&name)) {
                        self.end_input(true);
                        let dir = page_dir(self.active_page_idx, idx);
                        self.go_to_page(idx, dir);
                        need_render = true;
                    }
                }
                AppEvent::StartTimer { label, seconds } => {
                    self.activities.start_timer(
                        label,
                        std::time::Duration::from_secs(seconds),
                        Instant::now(),
                    );
                    need_render = true;
                }
                AppEvent::AddNote(text) => {
                    if self.notes_store.add(text.clone()).is_some() {
                        self.notes_selected = 0;
                        // Shown in the notch, so that it is clear where the note went.
                        self.bus.emit(AppEvent::Popup(PopupEventPayload {
                            kind: "notify".to_string(),
                            title: crate::services::i18n::strings(crate::services::i18n::language_from_settings(&self.settings)).page_quick_notes.to_string(),
                            subtitle: text,
                            level: None,
                            state: "info".to_string(),
                        }));
                        need_render = true;
                    }
                }
                AppEvent::OpenSettingsAtSection(section) => {
                    crate::settings_window::set_pending_section(&section);
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            self.hwnd,
                            crate::settings_window::WM_APP_OPEN_SETTINGS,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
                AppEvent::TrayAction(cmd) => {
                    self.handle_tray_command(cmd);
                    need_render = true;
                }
                AppEvent::CalendarUpdated(events) => {
                    self.pages.ical = events;
                    self.push_dock_calendar();
                    need_render = true;
                }
                AppEvent::SettingsChanged => {
                    let prev_follow = self.settings.general.follow_windows_theme;
                    let prev_music = self.settings.music.clone();
                    self.settings = self.settings_store.get();
                    let next_music = &self.settings.music;
                    let fetch_changed = prev_music.strict_duration_match
                        != next_music.strict_duration_match
                        || prev_music.duration_tolerance_secs
                            != next_music.duration_tolerance_secs
                        || prev_music.show_lyrics != next_music.show_lyrics;
                    let lyrics_display_changed = prev_music.lyrics_display_mode
                        != next_music.lyrics_display_mode
                        || prev_music.show_lyrics != next_music.show_lyrics
                        || prev_music.romanize_japanese != next_music.romanize_japanese
                        || prev_music.romanize_korean != next_music.romanize_korean
                        || prev_music.lyrics_line_order != next_music.lyrics_line_order
                        || prev_music.lyrics_offset_ms != next_music.lyrics_offset_ms
                        || prev_music.track_offsets != next_music.track_offsets
                        || prev_music.unsynced_fallback != next_music.unsynced_fallback
                        || prev_music.romaji_opacity_pct != next_music.romaji_opacity_pct
                        || prev_music.lyrics_earlier != next_music.lyrics_earlier;
                    if fetch_changed {
                        if self.media.has_session {
                            self.maybe_fetch_lyrics(true);
                        } else {
                            self.lyrics_track_key.clear();
                        }
                    }
                    if lyrics_display_changed {
                        self.push_dock_media();
                    }
                    self.dock_dnd_active = !self.settings.general.notch_alerts;
                    if self.settings.general.follow_windows_theme && !prev_follow {
                        self.last_win_light_theme = None;
                    }
                    self.sync_windows_theme();
                    if self.settings.general.scenario_profile != self.applied_scenario {
                        let target = self.settings.general.scenario_profile.clone();
                        self.apply_scenario_profile(&target, false);
                    }
                    self.sync_spotlight_hotkey();
                    self.context_gate.set_enabled(self.settings.general.context_aware);
                    self.call_duck.update(&self.settings.music);
                    self.pages.focus.timer.apply_settings(&self.settings.pomodoro);
                    self.agenda.refresh_if_due(
                        &self.tokio_rt,
                        &self.bus,
                        &self.settings.todo.calendar_ics_url,
                    );
                    self.prayer_rt
                        .recompute(&self.settings.prayer, Local::now().naive_local());
                    self.service_registry
                        .sync_with_settings(&self.bus, &self.settings);
                    let _ = neux_dock::set_window_exclude_from_capture(
                        self.hwnd.0 as isize,
                        self.settings.general.hide_from_capture,
                    );
                    self.compositor.set_font_preference(
                        crate::render::fonts::FontPreference::from_setting(
                            &self.settings.appearance.font_family,
                        ),
                    );
                    self.sync_dock_runtime();
                    self.push_dock_prayer();
                    self.sync_island_visibility();
                    self.reposition_and_resize();
                    self.sync_target_springs();
                    need_render = true;
                }
                AppEvent::FullscreenChanged { fullscreen, reason } => {
                    self.sync_island_visibility();
                    if self.settings.general.auto_gaming_mode {
                        if fullscreen
                            && (reason == "d3d_fullscreen" || reason == "borderless_fullscreen")
                        {
                            if self.auto_gaming_prev_profile.is_none()
                                && self.applied_scenario != "gaming"
                            {
                                self.auto_gaming_prev_profile =
                                    Some(self.applied_scenario.clone());
                                self.apply_scenario_profile("gaming", true);
                                need_render = true;
                            }
                        } else if !fullscreen {
                            if let Some(prev) = self.auto_gaming_prev_profile.take() {
                                self.apply_scenario_profile(&prev, true);
                                need_render = true;
                            }
                        }
                    }
                }
                AppEvent::MonitorsChanged => {
                    self.reposition_and_resize();
                    need_render = true;
                }
                AppEvent::LyricsUpdated {
                    track_key,
                    request_id,
                    lyrics,
                } => {
                    if lyrics_update_is_current(
                        request_id,
                        self.lyrics_request_seq,
                        &track_key,
                        &self.lyrics_track_key,
                    ) {
                        self.lyrics = Some(lyrics);
                        self.sync_target_springs();
                        self.push_dock_media();
                        need_render = true;
                    }
                }
                AppEvent::ShelfUpdated(items) => {
                    self.shelf_items = items;
                    self.push_dock_shelf();
                    need_render = true;
                }
                AppEvent::ClipboardUpdated(items) => {
                    self.on_clipboard_items(items);
                    self.push_dock_clipboard();
                    need_render = true;
                }
                AppEvent::ClipboardImage => {
                    self.on_clipboard_image();
                    need_render = true;
                }
                AppEvent::ClipConverted { id, result } => {
                    if self.clip_pill.as_ref().is_some_and(|p| p.id == id) {
                        match result {
                            Ok(text) => {
                                if let Some(p) = self.clip_pill.as_mut() {
                                    p.answer = Some(text);
                                    p.since = Instant::now();
                                }
                            }
                            Err(_) => {
                                self.clip_pill = None;
                                self.sync_target_springs();
                            }
                        }
                        need_render = true;
                    }
                }
                AppEvent::NotificationsUpdated(items) => {
                    let mut new_items: Vec<&NotificationItem> = items
                        .iter()
                        .filter(|i| !self.notifications.iter().any(|o| o.id == i.id))
                        .collect();
                    if self.in_flow_mute() {
                        self.focus_summary.record_notifications(new_items.len() as u32);
                    } else if self.notifs_initialized
                        && self.effective_notch_alerts()
                        && self.settings.today.notifications
                    {
                        if self.settings.music.call_quiet && self.call_duck.in_call() {
                            let all = new_items.len();
                            new_items.retain(|i| crate::platform::call::is_discord_app(&i.app_name));
                            self.call_held += (all - new_items.len()) as u32;
                        }
                        let latest = new_items.first().filter(|_| !self.overlay_state.is_expanded());
                        if let Some(latest) = latest {
                            let redacted = crate::platform::notifications::redact(
                                latest,
                                self.settings.today.notification_preview,
                            );
                            let subtitle = if redacted.body.is_empty() {
                                if redacted.title == redacted.app_name {
                                    "New notification".to_string()
                                } else {
                                    redacted.title
                                }
                            } else {
                                redacted.body
                            };
                            self.active_popup = Some(PopupEventPayload {
                                kind: "notification".to_string(),
                                title: redacted.app_name,
                                subtitle,
                                level: None,
                                state: latest.app_name.clone(),
                            });
                            self.active_hud = None;
                            unsafe {
                                let _ = SetTimer(self.hwnd, TIMER_POPUP_DISMISS, 3200, None);
                            }
                            self.sync_target_springs();
                        }
                    }
                    self.notifs_initialized = true;
                    self.notifications = items;
                    self.push_dock_notifications();
                    need_render = true;
                }
                AppEvent::DataRefreshed => {
                    self.push_dock_weather();
                    self.push_dock_calendar();
                    need_render = true;
                }
                AppEvent::HotkeyAskXarr => self.open_ask(None),
                AppEvent::HotkeySmartOcr => self.start_ocr(),
                AppEvent::OcrResult(r) => {
                    self.on_ocr_result(r);
                    need_render = true;
                }
                AppEvent::AskReply { id, result } => {
                    if self.ask.as_mut().is_some_and(|a| a.apply_reply(id, result)) {
                        need_render = true;
                    }
                }
                AppEvent::AskChunk { id, delta } => {
                    if self.ask.as_mut().is_some_and(|a| a.apply_chunk(id, &delta)) {
                        need_render = true;
                    }
                }
                AppEvent::AudioLevel { level, onset } => {
                    self.audio_level = level;
                    if onset {
                        self.motion.snap("pulse_kick", 1.0);
                    }
                    if self.dock.is_some() {
                        self.push_dock_audio_level(level);
                    }
                    // The frame loop already picks the level up while it runs.
                    need_render |= self.audio_pulse_gate.is_active()
                        && !self.anim_timer_active
                        && !self.island_hidden;
                }
                AppEvent::Activity(m) => {
                    self.activities.apply(m, Instant::now());
                    need_render = true;
                }
                AppEvent::SysPulseUpdated(p) => {
                    self.sys_pulse = p;
                    self.push_dock_sys_stats();
                    need_render = true;
                }
                AppEvent::PrivacyChanged { mic, cam } => {
                    // First activation of each pops a 2.5 s popup (through the normal Popup path).
                    if self.settings.general.context_aware {
                        for (now, before, title, state) in [
                            (&mic, &self.privacy_mic, "Microphone in use", "mic"),
                            (&cam, &self.privacy_cam, "Camera in use", "cam"),
                        ] {
                            if let (Some(app), None) = (now, before) {
                                self.bus.emit(AppEvent::Popup(PopupEventPayload {
                                    kind: "privacy".to_string(),
                                    title: title.to_string(),
                                    subtitle: app.clone(),
                                    level: None,
                                    state: state.to_string(),
                                }));
                            }
                        }
                    }
                    self.privacy_mic = mic;
                    self.privacy_cam = cam;
                    self.ensure_anim_timer();
                    need_render = true;
                }
                AppEvent::ForegroundChanged(cat) => {
                    use crate::platform::foreground::AppCategory;
                    self.fg_category = cat;
                    self.code_since = (cat == AppCategory::Code).then(Instant::now);
                }
                AppEvent::Preview(kind) => {
                    self.handle_preview_event(kind);
                    need_render = true;
                }
                AppEvent::DockEmergencyRestore => {
                    self.shutdown_dock_and_restore_shell();
                    if self.settings.dock.active() {
                        if let Err(e) = self.settings_store.update_patch(serde_json::json!({
                            "dock": {
                                "enabled": false,
                                "alt_tab_switcher": false,
                                "menu_bar": { "enabled": false }
                            }
                        })) {
                            crate::services::log::error(
                                "store",
                                format!("Failed to disable dock after emergency restore: {e}"),
                            );
                        }
                        self.settings = self.settings_store.get();
                        self.reposition_and_resize();
                    }
                }
                AppEvent::ToggleDockSpotlight => {
                    if self.settings.general.spotlight_hotkey == "ctrl_space" {
                        if let Some(dock) = &self.dock {
                            dock.toggle_spotlight();
                        }
                    }
                }
                AppEvent::UpdateAvailable(info) => {
                    crate::update_popup::open_or_focus(
                        info,
                        Arc::clone(&self.settings_store),
                        self.bus.clone(),
                    );
                }
                AppEvent::RequestExit => unsafe {
                    self.shutdown_dock_and_restore_shell();
                    let _ = KillTimer(self.hwnd, TIMER_ANIM);
                    let _ = KillTimer(self.hwnd, TIMER_CLOCK);
                    remove_tray_icon(self.hwnd);
                    let _ = DestroyWindow(self.hwnd);
                    PostQuitMessage(0);
                    return;
                },
            }
        }

        if need_render {
            self.render_frame();
        }
    }

    /// Poll Windows `AppsUseLightTheme` and sync Notch + Dock themes when `follow_windows_theme` is on.
    pub(super) fn sync_windows_theme(&mut self) -> bool {
        if !self.settings.general.follow_windows_theme {
            return false;
        }
        let Some(is_light) = windows_apps_use_light_theme() else {
            return false;
        };
        if self.last_win_light_theme == Some(is_light) {
            return false;
        }
        self.last_win_light_theme = Some(is_light);
        let target_notch = if is_light { "frost" } else { "obsidian" };
        let target_dock = if is_light {
            neux_dock::DockThemePreset::SnowSolid
        } else {
            neux_dock::DockThemePreset::TahoeClear
        };
        let target_dock_str = if is_light { "snow_solid" } else { "tahoe_clear" };
        if self.settings.appearance.theme_id == target_notch
            && self.settings.dock.glass.theme == target_dock
        {
            return false;
        }
        if let Err(e) = self.settings_store.update_patch(serde_json::json!({
            "appearance": { "themeId": target_notch },
            "dock": { "glass": { "theme": target_dock_str } }
        })) {
            crate::services::log::error(
                "store",
                format!("Failed to persist Windows theme sync: {e}"),
            );
        }
        self.settings = self.settings_store.get();
        self.sync_dock_runtime();
        true
    }

    /// Apply Smart Scenario Profile (`"normal" | "work" | "gaming"`), optionally persisting it.
    pub(super) fn apply_scenario_profile(&mut self, profile: &str, persist: bool) {
        let norm = match profile {
            "work" => "work",
            "gaming" => "gaming",
            _ => "normal",
        };
        self.applied_scenario = norm.to_string();
        let mut dock_auto_hide_patch: Option<bool> = None;
        let mut notch_alerts_patch: Option<bool> = None;

        match norm {
            "gaming" => {
                if self.pre_gaming_notch_alerts.is_none() {
                    self.pre_gaming_notch_alerts = Some(self.settings.general.notch_alerts);
                }
                if self.pre_gaming_dock_auto_hide.is_none() {
                    self.pre_gaming_dock_auto_hide = Some(self.settings.dock.auto_hide);
                }
                self.dock_dnd_active = true;
                self.caffeine.set_active(false);
                if self.settings.general.notch_alerts {
                    notch_alerts_patch = Some(false);
                }
                if !self.settings.dock.auto_hide {
                    dock_auto_hide_patch = Some(true);
                }
            }
            "work" => {
                self.caffeine.set_active(true);
                self.dock_dnd_active = false;
                if !self.settings.general.notch_alerts {
                    notch_alerts_patch = Some(true);
                }
                if let Some(prev_ah) = self.pre_gaming_dock_auto_hide.take() {
                    if self.settings.dock.auto_hide != prev_ah {
                        dock_auto_hide_patch = Some(prev_ah);
                    }
                }
                self.pre_gaming_notch_alerts = None;
            }
            _ => {
                self.caffeine.set_active(false);
                let restore_alerts = self.pre_gaming_notch_alerts.take().unwrap_or(true);
                self.dock_dnd_active = !restore_alerts;
                if self.settings.general.notch_alerts != restore_alerts {
                    notch_alerts_patch = Some(restore_alerts);
                }
                if let Some(prev_ah) = self.pre_gaming_dock_auto_hide.take() {
                    if self.settings.dock.auto_hide != prev_ah {
                        dock_auto_hide_patch = Some(prev_ah);
                    }
                }
            }
        }

        let mut general_obj = serde_json::Map::new();
        if persist && self.settings.general.scenario_profile != norm {
            general_obj.insert("scenarioProfile".to_string(), serde_json::json!(norm));
        }
        if let Some(alerts) = notch_alerts_patch {
            general_obj.insert("notchAlerts".to_string(), serde_json::json!(alerts));
        }
        let mut root = serde_json::Map::new();
        if !general_obj.is_empty() {
            root.insert("general".to_string(), serde_json::Value::Object(general_obj));
        }
        if let Some(ah) = dock_auto_hide_patch {
            root.insert("dock".to_string(), serde_json::json!({ "auto_hide": ah }));
        }
        if !root.is_empty() {
            if let Err(e) = self
                .settings_store
                .update_patch(serde_json::Value::Object(root))
            {
                crate::services::log::error(
                    "store",
                    format!("Failed to persist scenario profile: {e}"),
                );
            }
            self.settings = self.settings_store.get();
        }
        self.sync_dock_runtime();
        if let Some(dock) = &self.dock {
            dock.update_live_data(neux_dock::DockLiveData {
                dnd_enabled: Some(self.dock_dnd_active),
                scenario_profile: Some(self.applied_scenario.clone()),
                ..Default::default()
            });
        }
    }
}

fn windows_apps_use_light_theme() -> Option<bool> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if err.is_ok() {
        Some(val != 0)
    } else {
        None
    }
}
