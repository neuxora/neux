use super::*;

impl AppState {
    /// Views for the C2 page at `idx` only (others are None).
    pub(super) fn c2_views(
        &self,
        idx: usize,
    ) -> (
        Option<today_page::TodayView>,
        Option<widgets_page::WidgetsView>,
        Option<prayer_page::PrayerView>,
    ) {
        let now_local = Local::now();
        let now = now_local.naive_local();
        let today = now.date();
        let pages = self.visible_pages();
        let on = |id: &str| pages.get(idx).is_some_and(|p| p == id);
        let today_view = on("today").then(|| {
            today_page::build_view(
                &self.notifications,
                &self.settings.today,
                self.notif_svc.access(),
                self.agenda.items(&self.pages.todo),
                today,
            )
        });
        let widgets_view = on("widgets").then(|| {
            let week = week_lines(&bucket_week(self.agenda.items(&self.pages.todo), today), today, 5);
            let weather = self.weather.get();
            let ctx = widgets_page::WidgetCtx {
                now,
                now_utc: now_local.with_timezone(&chrono::Utc),
                settings: &self.settings.widgets,
                next_prayer: self.prayer_rt.next(now),
                sunrise: self.prayer_rt.day.sunrise.format("%H:%M").to_string(),
                week: &week,
                battery: &self.battery,
                weather: weather.as_ref(),
                water_ml: (
                    self.pages.water.log.intake_ml,
                    crate::services::water::goal_ml(&self.settings.water),
                ),
                focus: (self.pages.focus.stats.minutes(), self.pages.focus.stats.sessions),
                sys_pulse: &self.sys_pulse,
            };
            widgets_page::build_view(&ctx)
        });
        let prayer_view = on("prayer").then(|| {
            prayer_page::build_view(
                &self.settings.prayer,
                &self.prayer_rt.day,
                &self.prayer_rt.next(now),
                now,
            )
        });
        (today_view, widgets_view, prayer_view)
    }

    /// The call panel in place of the idle Notch, or of the music while the mute warning shows.
    fn call_only(&self) -> bool {
        let music = self.media.has_session && self.media.playing && !self.media.title.is_empty();
        self.call_since.is_some() && (!music || self.call_warned.is_some())
    }

    /// Room for the call strip under the expanded page.
    fn call_strip(&self) -> f32 {
        let page = self.ask.is_none() && self.webcam_mirror.is_none() && self.qr_share.is_none();
        if page && self.call_since.is_some() { crate::render::call::STRIP_H } else { 0.0 }
    }

    pub(super) fn compute_target_mode_and_pill(&self) -> (u8, crate::render::tokens::PillGeometry) {
        let classic = self.is_classic();
        let (mode, pill) = if self.overlay_state.is_expanded() {
            let (w, h) = if self.ask.is_some() {
                (PILL_EXPANDED.width, crate::render::tokens::ASK_PANEL_H)
            } else if self.webcam_mirror.is_some() || self.qr_share.is_some() {
                (PILL_EXPANDED.width, 212.0)
            } else {
                let pages = self.visible_pages();
                let id = pages
                    .get(self.active_page_idx)
                    .map(|s| s.as_str())
                    .unwrap_or("music");
                let mut h = crate::render::tokens::page_height(id);
                if id == "music"
                    && self.music_lyrics_active()
                    && self.music_lyrics_has_secondary()
                {
                    h += if self.has_synced_lyrics() {
                        crate::render::tokens::MUSIC_LYRIC_EXTRA
                    } else {
                        crate::render::tokens::MUSIC_PLAIN_LYRIC_EXTRA
                    };
                }
                let w = if id == "music" && self.music_lyrics_active() {
                    crate::render::tokens::PILL_EXPANDED_LYRICS_W
                } else {
                    PILL_EXPANDED.width
                };
                (w, h)
            };
            (
                6,
                crate::render::tokens::PillGeometry {
                    width: w,
                    height: h + self.call_strip(),
                    ..PILL_EXPANDED
                },
            )
        } else if self.active_hud.is_some() {
            (5, PILL_HUD)
        } else if let Some(p) = &self.active_popup {
            if crate::platform::system_hud::is_prayer_card(p) {
                (
                    5,
                    crate::render::tokens::PillGeometry {
                        width: 280.0,
                        height: 72.0,
                        corner_radius: 22.0,
                    },
                )
            } else {
                let card = crate::platform::system_hud::is_bluetooth_card(p)
                    || crate::platform::system_hud::is_charging_card(p);
                (5, if card { crate::render::tokens::PILL_POPUP_CARD } else { PILL_POPUP })
            }
        } else if self.ocr_toast.is_some() {
            (4, crate::render::tokens::ask_layout::PILL_OCR_TOAST)
        } else if !self.pages.peeks.is_empty() {
            (4, PILL_REMINDER)
        } else if self.clip_pill.is_some() || self.shot_pill.is_some() {
            (4, PILL_REMINDER)
        } else if self.activities.primary(self.settings.general.live_activities).is_some() {
            (3, crate::render::tokens::PILL_ACTIVITY)
        } else if self.call_only() {
            (1, crate::render::tokens::PILL_CALL)
        } else if self.media.has_session && self.media.playing && !self.media.title.is_empty() {
            let mic = if self.call_since.is_some() { crate::render::call::MIC_SLOT } else { 0.0 };
            if self.settings.music.compact_lyrics {
                let (w, _) = self.compact_lyric_target_width();
                (
                    0,
                    crate::render::tokens::PillGeometry {
                        width: w + mic,
                        ..PILL_COMPACT_LYRICS
                    },
                )
            } else {
                (
                    1,
                    crate::render::tokens::PillGeometry {
                        width: PILL_COMPACT_MEDIA.width + mic,
                        ..PILL_COMPACT_MEDIA
                    },
                )
            }
        } else if self.settings.general.mascot_idle {
            (1, PILL_MASCOT_IDLE)
        } else if self.settings.general.minimal {
            (2, PILL_MINIMAL)
        } else {
            (1, PILL_COMPACT_IDLE)
        };
        (
            mode,
            pill.for_style(classic)
                .with_radius_scale(self.settings.appearance.corner_radius_scale),
        )
    }

    /// F6: which compact layout is showing (`u8::MAX` while expanded). Mirrors the priority
    /// chain of `compute_target_mode_and_pill`.
    pub(super) fn compact_layout_key(&self) -> u8 {
        if self.overlay_state.is_expanded() {
            u8::MAX
        } else if self.active_hud.is_some() {
            0
        } else if self.active_popup.is_some() {
            1
        } else if self.ocr_toast.is_some() {
            2
        } else if !self.pages.peeks.is_empty() {
            3
        } else if self.clip_pill.is_some() {
            4
        } else if self.shot_pill.is_some() {
            10
        } else if self.activities.primary(self.settings.general.live_activities).is_some() {
            5
        } else if self.call_only() {
            12
        } else if self.media.has_session && self.media.playing && !self.media.title.is_empty() {
            6 + self.settings.music.compact_lyrics as u8
        } else if self.settings.general.mascot_idle {
            11
        } else if self.settings.general.minimal {
            8
        } else {
            9
        }
    }

    pub(super) fn trigger_mascot_reaction(
        &mut self,
        reaction: crate::render::ui_compact::MascotReaction,
        secs: f32,
    ) {
        self.mascot_reaction = Some((reaction, Instant::now() + std::time::Duration::from_secs_f32(secs)));
        self.ensure_anim_timer();
    }

    pub(super) fn active_mascot_reaction(&mut self) -> Option<(crate::render::ui_compact::MascotReaction, f32)> {
        let (kind, until) = self.mascot_reaction?;
        let now = Instant::now();
        if now >= until {
            self.mascot_reaction = None;
            return None;
        }
        let rem = until.duration_since(now).as_secs_f32();
        Some((kind, (rem / 0.35).clamp(0.0, 1.0)))
    }

    /// Normalized cursor gaze `(-1..=1, -1..=1)` toward the pointer when within 300 logical px.
    pub(super) fn compute_mascot_gaze(&self, pill: &PillRect) -> (f32, f32) {
        use windows::Win32::Foundation::{POINT, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
        let mut pt = POINT::default();
        let mut wr = RECT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() || GetWindowRect(self.hwnd, &mut wr).is_err() {
                return (0.0, 0.0);
            }
        }
        let scale = self.compositor.effective_scale.max(0.5);
        let lx = (pt.x - wr.left) as f32 / scale;
        let ly = (pt.y - wr.top) as f32 / scale;
        let cx = pill.left + pill.width * 0.5;
        let cy = pill.top + pill.height * 0.5;
        let dx = lx - cx;
        let dy = ly - cy;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > 300.0 {
            return (0.0, 0.0);
        }
        let weight = (1.0 - (dist / 300.0)).clamp(0.0, 1.0);
        let gx = (dx / 120.0).clamp(-1.0, 1.0) * weight;
        let gy = (dy / 90.0).clamp(-1.0, 1.0) * weight;
        (gx, gy)
    }

    pub(super) fn sync_target_springs(&mut self) {
        let prev_mode = self.mode;
        let (next_mode, target_pill) = self.compute_target_mode_and_pill();
        let preset = SpringPreset::for_transition(prev_mode, next_mode);
        self.mode = next_mode;
        self.overlay_state
            .mode
            .store(next_mode, std::sync::atomic::Ordering::Relaxed);
        self.springs.transition_to(
            target_pill,
            next_mode == 6,
            self.desired_top_offset(),
            preset,
        );
        self.ensure_anim_timer();
    }

    pub(super) fn set_expanded(&mut self, expanded: bool) {
        if self.overlay_state.is_expanded() == expanded {
            return;
        }
        self.overlay_state.set_expanded(expanded);
        if expanded {
            neux_dock::memory::in_use();
            self.clip_pill = None;
            self.shot_pill = None;
        }
        if !expanded {
            self.ask = None;
            self.audio_picker_open = false;
            self.stop_mirror();
            self.stop_qr_share();
            self.reset_indicator_dock();
            self.end_input(true);
        }
        self.sync_target_springs();
    }

    pub(super) fn needs_high_fps(&self) -> bool {
        self.eyedropper_active
            || !self.springs.is_settled()
            || self.motion.is_transitioning()
            || self.ctl_motion.borrow().is_animating()
            || self.webcam_mirror.is_some()
    }

    /// Whether all that moves is the compact pill fitting itself to the next lyric line.
    fn only_lyric_slides(&self) -> bool {
        self.mode == 0
            && !self.pointer_inside
            && !self.eyedropper_active
            && self.gesture.is_none()
            && self.motion.value("hide") == 0.0
            && self.springs.height.is_settled()
            && self.springs.expand_pct.is_settled()
    }

    /// Whether the idle mascot does nothing but breathe for the next `ahead` seconds.
    fn mascot_rests(&self, ahead: f32) -> bool {
        self.settings.general.mascot_idle
            && self.mode == 1
            && !(self.media.has_session && self.media.playing)
            && self.mascot_reaction.is_none()
            && self.current_mood() != Some(crate::services::mood::Mood::Happy)
            && crate::render::ui_compact::idle_face_rests(self.start_time.elapsed().as_secs_f32(), ahead)
    }

    /// Time between frames: 8 ms while something moves (16 ms for a lyric line, which comes every
    /// few seconds all song long), 33 ms when only the compact equalizer or mascot is alive (audio
    /// levels arrive at 30 Hz), 100 ms while that mascot just breathes, 16 ms for everything else.
    pub(super) fn frame_interval(&self) -> std::time::Duration {
        let ms = if self.needs_high_fps() {
            if self.only_lyric_slides() { 16 } else { 8 }
        } else if self.overlay_state.is_expanded()
            || self.pointer_inside
            || self.ask.is_some()
            || self.mode == 3
            || self.active_hud.is_some()
            || self.active_popup.is_some()
            || !self.pages.peeks.is_empty()
            || self.clip_pill.is_some()
            || self.shot_pill.is_some()
            || self.ocr_toast.is_some()
            || self.call_shakes()
        {
            16
        } else if self.mascot_rests(0.1) {
            100
        } else {
            33
        };
        std::time::Duration::from_millis(ms)
    }

    fn call_shakes(&self) -> bool {
        self.call_warned
            .is_some_and(|t| t.elapsed().as_secs_f32() < crate::render::call::SHAKE_SECS)
    }

    pub(super) fn needs_continuous_animation(&self) -> bool {
        if self.eyedropper_active {
            return true;
        }
        // Out of sight: `sync_island_visibility` starts the loop again when the Notch returns.
        if self.island_hidden && self.motion.value("hide") >= 1.0 {
            return false;
        }
        if !self.springs.is_settled() || self.motion.is_animating() {
            return true;
        }
        // ---- D3 ---- control springs, marquee / equalizer on the current expanded page.
        if self.ctl_motion.borrow().is_animating() || self.expanded_hits.keep_animating {
            return true;
        }
        // Live webcam mirror frames must keep repainting while active.
        if self.webcam_mirror.is_some() {
            return true;
        }
        if self.settings.appearance.reduced_motion {
            return false;
        }
        // Live Ask Neuxie mascot avatar animation (blinking, thinking pulse, reply joy).
        if self.ask.is_some() {
            return true;
        }
        // Keep 60 fps icon animations alive while transient HUD, Popup, Peek, or quick pills are visible.
        if self.active_hud.is_some()
            || self.active_popup.is_some()
            || !self.pages.peeks.is_empty()
            || self.clip_pill.is_some()
            || self.shot_pill.is_some()
            || self.ocr_toast.is_some()
            || self.call_shakes()
        {
            return true;
        }
        // Equalizer bars animate while media is actively playing in compact mode.
        if self.media.has_session && self.media.playing && !self.overlay_state.is_expanded() {
            return true;
        }
        // Seek bar, synced lyrics, and top-right mini waveform advance while expanded & playing.
        if self.media.has_session && self.media.playing && self.overlay_state.is_expanded() {
            return true;
        }
        // Live Activity indeterminate spinner.
        if self.mode == 3 && self.activities.spinner_visible(self.settings.general.live_activities) {
            return true;
        }
        // Gentle mascot breathing / Full Mascot Idle face animation in compact idle mode.
        if self.settings.general.island_enabled
            && !self.overlay_state.fullscreen_hidden.load(Ordering::Relaxed)
            && !self.overlay_state.is_expanded()
            && (self.settings.general.mascot_idle
                || (!self.settings.general.minimal && self.settings.general.mascot))
            && (!self.media.has_session || !self.media.playing)
            && self.call_since.is_none()
            && self.active_hud.is_none()
            && self.active_popup.is_none()
        {
            return true;
        }
        false
    }

    pub(super) fn ensure_anim_timer(&mut self) {
        if !self.anim_timer_active {
            self.anim_timer_active = true;
            self.last_frame = Instant::now();
            // Safety fallback timer so animations never freeze during Win32 modal loops
            // (e.g. window drag, context menu, or file picker); killed immediately on settle.
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, 33, None);
            }
        }
    }

    pub(super) fn stop_anim_timer_if_idle(&mut self) {
        if self.anim_timer_active && !self.needs_continuous_animation() {
            self.anim_timer_active = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.compositor.trim_gpu();
        }
    }

    pub(super) fn refresh_clock(&mut self) -> bool {
        let now = Local::now();
        let new_clock = now.format("%H:%M").to_string();
        let new_date = now.format("%a %d").to_string();
        let new_header = now.format("%a %d %b %Y").to_string();
        let changed = new_clock != self.clock_text
            || new_date != self.date_text
            || new_header != self.header_date;
        if changed {
            self.clock_text = new_clock;
            self.date_text = new_date;
            self.header_date = new_header;
        }
        changed
    }

    pub(super) fn reposition_and_resize(&mut self) {
        if let Ok(geom) = reposition_overlay_window(
            self.hwnd.0 as isize,
            None,
            &self.settings,
            &self.monitor_ctrl,
            self.overlay_state.is_expanded(),
        ) {
            let _ = self.compositor.resize(
                geom.width.max(1) as u32,
                geom.height.max(1) as u32,
                geom.effective_scale as f32,
            );
            // Re-render immediately so the resized swapchain shows crisp centered content
            self.ensure_anim_timer();
            self.push_dock_notch();
        }
    }

    /// The pill as it is drawn now, including a slide in or out of sight.
    pub(super) fn current_pill_rect(&self) -> PillRect {
        self.resting_pill_rect().tucked(self.motion.value("hide"))
    }

    fn resting_pill_rect(&self) -> PillRect {
        // Hover "bump" (design-spec §7): +BUMP_DW width, +BUMP_DH height while hovering compact.
        let bump = self.motion.value("bump");
        // F6: liquid squash-and-stretch between compact layouts (zero when expanded / reduced).
        let (ldw, ldh) = if self.layout_key == u8::MAX || self.settings.appearance.reduced_motion {
            (0.0, 0.0)
        } else {
            crate::render::motion::liquid_offsets(self.motion.value("liquid"))
        };
        let mut pill = PillRect::centered(
            self.springs.width.value * (1.0 + ldw)
                + self.springs.hud_bounce.value
                + crate::render::tokens::BUMP_DW * bump,
            self.springs.height.value * (1.0 + ldh) + crate::render::tokens::BUMP_DH * bump,
            self.springs.corner_radius.value,
            self.springs.top_offset.value,
            self.is_classic(),
        );
        pill.left += self.motion.value("gesture_nx"); // F7 rubber-band nudge (0 when idle)
        pill
    }

    fn wants_glass(&self) -> bool {
        self.settings.appearance.glass && self.win_transparency && !self.battery.battery_saver
    }

    /// Look at the desktop behind the Notch and pick light or dark ink for the glass, by the
    /// Dock's own rule. Returns whether the ink changed.
    pub(super) fn sample_glass_backdrop(&mut self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
        if !self.wants_glass() || self.overlay_state.fullscreen_hidden.load(Ordering::Relaxed) {
            return false;
        }
        let mut wr = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_err() {
            return false;
        }
        let pill = self.resting_pill_rect();
        let px = |v: f32| (v * self.compositor.effective_scale) as i32;
        // The Notch is left out of captures. When the user lets it be captured it would see
        // itself, so look at the strip just below it instead.
        let top = if self.settings.general.hide_from_capture { pill.top } else { pill.bottom() + 4.0 };
        let seen = neux_dock::preview::capture_screen_region_bgra(
            wr.left + px(pill.left),
            wr.top + px(top),
            px(pill.width),
            px(pill.height),
            4,
        );
        let before = self.glass_over_light;
        self.glass_over_light = Some(match seen {
            Some((w, h, bgra)) => {
                neux_dock::themes::backdrop_is_light(&bgra, w, h, [0.0, 0.0, 1.0, 1.0], before)
            }
            None => before.unwrap_or(self.settings.appearance.theme_id == "frost"),
        });
        self.glass_over_light != before
    }

    pub(super) fn render_frame(&mut self) {
        // Re-sync springs when mode or dynamic target dimensions (page height, lyrics) change.
        let (next_mode, next_pill) = self.compute_target_mode_and_pill();
        if next_mode != self.mode
            || (next_pill.width - self.springs.width.target).abs() > 0.5
            || (next_pill.height - self.springs.height.target).abs() > 0.5
            || (next_pill.corner_radius - self.springs.corner_radius.target).abs() > 0.5
        {
            self.sync_target_springs();
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;

        self.springs.step(
            dt,
            self.settings.appearance.fast_animation,
            self.settings.appearance.reduced_motion,
        );
        let reduced = self.settings.appearance.reduced_motion;
        self.motion.configure(reduced, self.settings.appearance.fast_animation);
        self.compositor.reduced_motion.set(reduced);
        // F6: a compact -> compact layout change restarts the liquid spring (never on expand/collapse).
        let key = self.compact_layout_key();
        if key != self.layout_key {
            let compact_swap = key != u8::MAX && self.layout_key != u8::MAX && !reduced;
            self.motion.snap("liquid", if compact_swap { 0.0 } else { 1.0 });
            self.layout_key = key;
        }
        let liquid_p = if reduced {
            1.0
        } else {
            self.motion.spring("liquid", 1.0, MotionPreset::Content).clamp(0.0, 1.0)
        };
        self.motion.step(dt);
        {
            // ---- D3 ----
            let mut ctl = self.ctl_motion.borrow_mut();
            ctl.configure(reduced, self.settings.appearance.fast_animation);
            ctl.step(dt);
        }
        let expanded = self.overlay_state.is_expanded();
        let bump_on = self.pointer_inside && !expanded && self.mode != 4;
        self.motion.spring("bump", bump_on as u8 as f32, MotionPreset::Bump);
        let nudge = match &self.gesture {
            Some(g) if !reduced && !g.hold_fired => crate::render::gestures::rubber_nudge(g.dx),
            _ => 0.0,
        };
        self.motion.spring("gesture_nx", nudge, MotionPreset::Bump);

        let hide = self.motion.value("hide");
        let pill = self.current_pill_rect();
        let target_pill = PillRect::centered(
            self.springs.width.target,
            self.springs.height.target,
            self.springs.corner_radius.target,
            self.springs.top_offset.target,
            self.is_classic(),
        );
        self.compositor.update_hit_region_smooth(
            &pill,
            &target_pill,
            self.springs.is_settled() && (hide == 0.0 || hide == 1.0),
        );

        let want_glass = self.wants_glass();
        if want_glass && self.glass_over_light.is_none() {
            self.sample_glass_backdrop();
        }
        self.compositor.glass_over_light.set(self.glass_over_light.filter(|_| want_glass));
        let glass_style = crate::render::tokens::GlassStyle::parse(&self.settings.appearance.glass_style);
        let mut notch_theme = self.compositor.notch_theme(&self.settings.appearance);
        let glass_active = self
            .compositor
            .update_glass_backdrop(&pill, want_glass, glass_style, notch_theme.is_light);
        if !glass_active {
            // A solid shell keeps the ink of its own theme.
            self.compositor.glass_over_light.set(None);
            notch_theme = self.compositor.notch_theme(&self.settings.appearance);
        }

        // Resolve cached album art GPU bitmap if SMTC provided an art hash.
        let art_bytes = self
            .media
            .art_hash
            .as_deref()
            .and_then(|h| self.media_ctrl.art_cache.get(h))
            .map(|a| a.bytes);
        let album_bmp = self
            .compositor
            .resolve_album_art(self.media.art_hash.as_deref(), art_bytes.as_deref());
        // Album accent: one sampler, cached per art hash (fallback to user theme accent).
        let art_accent = crate::render::ui_compact::album_accent(
            &self.compositor,
            self.media.art_hash.as_deref(),
            art_bytes.as_deref(),
        );
        let music_accent = if notch_theme.id == crate::render::tokens::NotchThemeId::Custom {
            notch_theme.accent
        } else {
            art_accent.unwrap_or(notch_theme.accent)
        };

        let expand_t = self.springs.expand_t();
        // The content blurs away while the Notch slides out.
        let present = (1.0 - hide).clamp(0.0, 1.0);
        let compact_opacity = (1.0 - expand_t * 1.8).clamp(0.0, 1.0) * present;
        let expanded_opacity = ((expand_t - 0.35) / 0.65).clamp(0.0, 1.0) * present;
        let anim_secs = self.start_time.elapsed().as_secs_f32();

        // F4 music pulse: thread captures while compact island pulse or Dock audio wave is active.
        let dock_wave_on = self.settings.dock.enabled
            && self.settings.dock.widgets.audio_wave
            && self.media.has_session
            && self.media.playing;
        let pulse_on = (self.settings.appearance.music_pulse
            && !self.island_hidden
            && !reduced
            && !expanded
            && self.media.has_session
            && self.media.playing)
            || dock_wave_on;
        self.audio_pulse_gate.set_active(pulse_on);
        let pulse_lvl = self.motion.spring(
            "pulse_lvl",
            if pulse_on { self.audio_level } else { 0.0 },
            MotionPreset::Content,
        );
        let pulse_kick = self.motion.spring("pulse_kick", 0.0, MotionPreset::Content);
        let pulse_amp = if pulse_on {
            (pulse_lvl + 0.35 * pulse_kick).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let shell = if pulse_amp > 0.001 {
            let s = 1.0 + 0.012 * pulse_amp;
            crate::render::compositor::PillRect {
                left: pill.left - pill.width * (s - 1.0) * 0.5,
                width: pill.width * s,
                height: pill.height * s,
                ..pill
            }
        } else {
            pill
        };
        self.compositor.begin_frame();
        let day_tint = if self.settings.appearance.day_tint {
            self.day_tint_col
        } else {
            crate::render::tokens::Rgba::new(0.0, 0.0, 0.0, 0.0)
        };
        let glass_style =
            crate::render::tokens::GlassStyle::parse(&self.settings.appearance.glass_style);
        self.compositor.draw_pill_shell(
            &shell,
            glass_active,
            glass_style,
            self.settings.appearance.glass_tint,
            &notch_theme,
            self.hover_logical,
            reduced,
        );

        // D6/D9 ambient album-art bottom gradient glow (unified lyrics toggle in expanded & compact).
        let lyrics_active = self.music_lyrics_active();
        let expanded_glow = lyrics_active
            && self.on_music_page()
            && self.ask.is_none()
            && expanded_opacity > 0.05;
        let compact_glow = lyrics_active
            && self.active_hud.is_none()
            && self.active_popup.is_none()
            && self.mode != 4
            && self.mode != 3
            && compact_opacity > 0.02;
        let glow_alpha = if expanded_glow {
            crate::render::tokens::AMBIENT_GLOW_ALPHA * expanded_opacity
        } else if compact_glow {
            crate::render::tokens::AMBIENT_GLOW_ALPHA * compact_opacity
        } else {
            0.0
        };
        if glow_alpha > 0.004 {
            self.compositor
                .draw_pill_ambient_glow(&pill, music_accent, glow_alpha);
        }

        // E1 subtle 1 px context-aware rim glow around the island squircle.
        if self.settings.appearance.context_rim_glow {
            use crate::render::tokens::{colors, NotchThemeId, Rgba};
            // F5: the day tint only colours the neutral rim (accent rims keep their hue).
            let neutral = if notch_theme.id == NotchThemeId::Custom {
                notch_theme.neutral_rim
            } else {
                crate::services::day_tint::rim(notch_theme.neutral_rim, day_tint)
            };
            let rim_col = if self.ask.is_some() {
                colors::CYAN.with_alpha(0.30)
            } else if expanded {
                let pages = self.visible_pages();
                let cur_id = pages
                    .get(self.active_page_idx)
                    .map(|s| s.as_str())
                    .unwrap_or("music");
                match cur_id {
                    "music" if self.media.has_session && !self.media.title.is_empty() => {
                        music_accent.with_alpha(0.30)
                    }
                    "pomodoro" => colors::PURPLE.with_alpha(0.32),
                    "prayer" | "todo" => colors::ORANGE.with_alpha(0.28),
                    "water" => colors::CYAN.with_alpha(0.30),
                    "notes" => Rgba::hex(0x2DD4BF, 0.30),
                    _ => neutral,
                }
            } else if self.media.has_session && self.media.playing && !self.media.title.is_empty() {
                music_accent.with_alpha(0.30 + 0.45 * pulse_amp)
            } else if self.pages.focus.timer.running {
                colors::PURPLE.with_alpha(0.32)
            } else {
                neutral
            };
            self.compositor.draw_pill_rim_glow(&shell, rim_col);
        }
        self.pages.peek_hits.clear();
        self.call_hits = Default::default();
        let still_muted = crate::services::i18n::strings(
            crate::services::i18n::language_from_settings(&self.settings),
        )
        .call_still_muted;
        let call = self.call_since.map(|since| crate::render::call::CallView {
            secs: since.elapsed().as_secs(),
            muted: self.call_duck.muted(),
            warning: self.call_warned.map(|t| (still_muted, t.elapsed().as_secs_f32())),
            balance: self
                .settings
                .music
                .discord_call
                .then_some(self.call_drag.unwrap_or(self.settings.music.call_balance)),
        });
        // The mute button takes the right end of the pill; the rest is drawn beside it.
        let call_layout = matches!(self.layout_key, 6 | 7 | 12);
        let mut beside = pill;
        if let Some(v) = call.as_ref().filter(|_| compact_opacity > 0.02 && call_layout) {
            beside.width -= crate::render::call::MIC_SLOT;
            let (comp, motion, hover) = (&self.compositor, &mut self.motion, self.hover_logical);
            self.call_hits.0 = comp.with_light_ink_remap(notch_theme.is_light, || {
                crate::render::call::draw_mic(comp, motion, &pill, v.muted, hover, compact_opacity)
            });
        }
        if compact_opacity > 0.02 && self.mode == 4 && self.ocr_toast.is_some() {
            if let Some(t) = self.ocr_toast.as_mut() {
                let comp = &self.compositor;
                let motion = &mut self.motion;
                let hover = self.hover_logical;
                t.hits = comp.with_light_ink_remap(notch_theme.is_light, || {
                    ocr_toast::draw(comp, motion, &pill, t, hover, compact_opacity)
                });
            }
        } else if compact_opacity > 0.02 && self.mode == 4 && !self.pages.peeks.is_empty() {
            if let Some(p) = self.pages.peeks.front_mut() {
                // Its entrance starts with the first frame that shows it.
                p.shown_at.get_or_insert_with(Instant::now);
                let comp = &self.compositor;
                let motion = &mut self.motion;
                let hover = self.hover_logical;
                self.pages.peek_hits = comp.with_light_ink_remap(notch_theme.is_light, || {
                    peek::draw(comp, motion, &pill, p, hover, compact_opacity)
                });
            }
        } else if compact_opacity > 0.02 && self.mode == 4 && self.clip_pill.is_some() {
            if let Some(p) = self.clip_pill.as_mut() {
                let comp = &self.compositor;
                let motion = &mut self.motion;
                let hover = self.hover_logical;
                comp.with_light_ink_remap(notch_theme.is_light, || {
                    clip_pill::draw(comp, motion, &pill, p, hover, compact_opacity);
                });
            }
        } else if compact_opacity > 0.02 && self.mode == 4 && self.shot_pill.is_some() {
            if let Some(p) = self.shot_pill.as_mut() {
                let comp = &self.compositor;
                let motion = &mut self.motion;
                let hover = self.hover_logical;
                comp.with_light_ink_remap(notch_theme.is_light, || {
                    shot_pill::draw(comp, motion, &pill, p, hover, compact_opacity);
                });
            }
        } else if compact_opacity > 0.02
            && self.mode == 3
            && self.activities.primary(self.settings.general.live_activities).is_some()
        {
            if let Some((a, extra)) = self.activities.primary(self.settings.general.live_activities) {
                use crate::services::activities::ActState;
                // Done / Failed icon pops 0.8 -> 1 with overshoot; rests at 0.8 while running.
                let finished = a.state != ActState::Running;
                let pop = self.motion.spring(
                    "act_pop",
                    if finished { 1.0 } else { 0.8 },
                    MotionPreset::Press,
                );
                let comp = &self.compositor;
                comp.with_light_ink_remap(notch_theme.is_light, || {
                    crate::render::ui_compact::draw_activity(
                        comp,
                        &pill,
                        &crate::render::ui_compact::ActivityView {
                            label: &a.label,
                            value: a.value,
                            remaining: a.remaining_secs(Instant::now()).filter(|_| a.state == ActState::Running),
                            state: a.state,
                            extra,
                            pop,
                            anim_time_secs: anim_secs,
                            reduced_motion: reduced,
                            opacity: compact_opacity,
                        },
                    );
                });
            }
        } else if let Some(v) = call.as_ref().filter(|_| compact_opacity > 0.02 && self.layout_key == 12) {
            let comp = &self.compositor;
            comp.with_light_ink_remap(notch_theme.is_light, || {
                crate::render::call::draw_compact(comp, &beside, v, compact_opacity * liquid_p.clamp(0.0, 1.0));
            });
        } else if compact_opacity > 0.02 {
            let (cur_lyric, _) = self.compact_lyric_pair();
            let compact_line = crate::render::ui_compact::compact_lyric_display(
                self.settings.music.show_lyrics,
                self.has_synced_lyrics(),
                cur_lyric.as_deref(),
                &self.media.title,
            )
            .to_string();
            let focus_label = self.pages.focus_label();
            // ---- D2 ---- compact animation values (dissolve, icon pop, equalizer, lyric slide).
            let music = self.media.has_session && self.media.playing && !self.media.title.is_empty();
            let fx_display = if self.settings.music.compact_lyrics {
                compact_line.as_str()
            } else {
                ""
            };
            let mascot_idle_active = self.settings.general.mascot_idle;
            let compact_fx = crate::render::ui_compact::CompactFx::compute(
                &mut self.motion,
                &crate::render::ui_compact::FxInput {
                    hud: self.active_hud.is_some(),
                    popup: self.active_popup.is_some(),
                    music,
                    minimal: !mascot_idle_active && self.settings.general.minimal,
                    playing: self.media.playing,
                    display: fx_display,
                    t: anim_secs,
                    art_accent: art_accent.or(Some(notch_theme.accent)),
                    pulse: pulse_on.then_some(pulse_lvl),
                },
            );
            let idle_progress = if self.pages.focus.timer.running {
                Some((
                    self.pages.focus.timer.progress(&self.settings.pomodoro),
                    crate::render::tokens::colors::PURPLE,
                ))
            } else if self.media.has_session
                && self.media.playing
                && self.media.duration_ms > 0
            {
                Some((
                    (self.live_position_ms() as f32 / self.media.duration_ms as f32).clamp(0.0, 1.0),
                    music_accent,
                ))
            } else if self.pages.water.log.intake_ml > 0 {
                Some((
                    self.pages.water.log.fraction(&self.settings.water),
                    crate::render::tokens::colors::CYAN,
                ))
            } else {
                None
            };
            let sys_pulse_owned = self.settings.general.compact_sys_pulse.then(|| {
                format!(
                    "CPU {:.0}% \u{00B7} \u{2193}{}",
                    self.sys_pulse.cpu_pct.round(),
                    crate::services::sys_pulse::format_rate(self.sys_pulse.net_down_kbps),
                )
            });
            // F8: crossfade weights per mood (one spring per mood key).
            let mood_w = self.current_mood().map(|m| {
                let mut w = [0.0_f32; 6];
                for (i, mm) in crate::services::mood::Mood::ALL.iter().enumerate() {
                    w[i] = self.motion.spring(
                        ["mood_idle", "mood_sleepy", "mood_focus", "mood_happy", "mood_thirsty", "mood_music"][i],
                        if *mm == m { 1.0 } else { 0.0 },
                        MotionPreset::Content,
                    );
                }
                w.map(|x| x.clamp(0.0, 1.0))
            });
            let mascot_gaze = if mascot_idle_active && !self.settings.appearance.reduced_motion {
                let (tx, ty) = self.compute_mascot_gaze(&pill);
                let gx = self.motion.spring("m.gx", tx, MotionPreset::Content);
                let gy = self.motion.spring("m.gy", ty, MotionPreset::Content);
                (gx, gy)
            } else {
                (0.0, 0.0)
            };
            let mascot_reaction = self.active_mascot_reaction();
            let vm = CompactViewModel {
                mood_w,
                caffeine_active: self.caffeine.is_active(),
                mascot_idle: mascot_idle_active,
                pointer_inside: self.pointer_inside,
                mascot_gaze,
                mascot_reaction,
                fx: &compact_fx,
                ring_progress: self.pages.ring_progress(&self.settings),
                focus_label: focus_label.as_deref(),
                idle_progress,
                sys_pulse_text: sys_pulse_owned.as_deref(),
                settings: &self.settings,
                media: &self.media,
                battery: &self.battery,
                active_hud: self.active_hud.as_ref(),
                active_popup: self.active_popup.as_ref(),
                hud_level_anim: self.springs.hud_level.value,
                synced_lyric_line: Some(compact_line.as_str()),
                clock_text: &self.clock_text,
                date_text: &self.date_text,
                anim_time_secs: anim_secs,
                opacity: compact_opacity,
            };
            // Compact content exits first: scale -> 0.92, blur -> 6 px (opacity is in the vm).
            let e = 1.0 - compact_opacity;
            // F6: between compact layouts the same layer also carries the liquid dissolve
            // (blur 6 -> 0, fade in); one blur per frame, so it is a single layer for all layouts.
            let lq = 1.0 - liquid_p;
            let fx = LayerFx::new(
                1.0 - 0.5 * lq,
                1.0 - 0.08 * e,
                (0.0, 0.0),
                crate::render::motion::LIQUID_BLUR * e.max(lq),
                pill_center(&pill),
            );
            self.compositor.with_layer(fx, |c| {
                draw_compact_pill(c, &beside, &vm, album_bmp.as_ref())
            });
        }
        if expanded_opacity > 0.05 {
            let pages = self.visible_pages();
            if self.active_page_idx >= pages.len() {
                self.active_page_idx = 0;
            }
            if self.on_shelf_page() {
                for it in &self.shelf_items {
                    if let Some(h) = &it.icon_hash {
                        self.compositor.resolve_icon(h, &self.media_ctrl.art_cache);
                    }
                }
            }
            if self.qr_share.as_ref().is_some_and(|s| s.is_expired()) {
                self.stop_qr_share();
            }
            let mirror_status = self.webcam_mirror.as_ref().map(|m| m.status());
            if let Some(m) = self.webcam_mirror.as_ref() {
                if let Some(frame) = m.latest_frame() {
                    if frame.seq != self.mirror_frame_seq {
                        self.mirror_bmp = self.compositor.bitmap_from_bgra(frame.w, frame.h, &frame.bgra);
                        self.mirror_frame_size = Some((frame.w, frame.h));
                        self.mirror_frame_seq = frame.seq;
                    }
                }
            }
            let shelf_tab = self.effective_shelf_tab();
            let pages_vm = self.pages.view(self.overlay_state.is_input_focused());
            let (today_view, widgets_view, prayer_view) = self.c2_views(self.active_page_idx);
            // Page slide (design-spec §7): outgoing page + progress `t`.
            let page_t = self.motion.spring("page", 1.0, MotionPreset::Page);
            if page_t >= 0.999 || self.page_out.is_some_and(|(i, _)| i >= pages.len()) {
                self.page_out = None;
            }
            let outgoing = self.page_out.map(|(idx, dir)| {
                let (today_view, widgets_view, prayer_view) = self.c2_views(idx);
                OutgoingPage { idx, dir, t: page_t, today_view, widgets_view, prayer_view }
            });
            let dot_stretch: Vec<f32> = (0..pages.len())
                .map(|i| {
                    let on = (i == self.active_page_idx) as u8 as f32;
                    self.motion.spring(&format!("dot{i}"), on, MotionPreset::Content)
                })
                .collect();
            let ind_hot = self
                .hover_logical
                .is_some_and(|(x, y)| self.expanded_hits.indicator.contains(x, y));
            let indicator_hover =
                self.motion.spring("ind_hover", ind_hot as u8 as f32, MotionPreset::Content);
            let dock_want =
                self.dock_open && self.settings.appearance.page_icons && self.ask.is_none();
            let dock_t =
                self.motion.spring("ind_dock", dock_want as u8 as f32, MotionPreset::Content);
            let dock_icons: Vec<f32> = (0..pages.len())
                .map(|i| {
                    let delay = if dock_want && !reduced {
                        i as f32 * crate::render::tokens::indicator_layout::DOCK_STAGGER_SECS
                    } else {
                        0.0
                    };
                    self.motion.spring_delayed(
                        &format!("ind_ic{i}"),
                        dock_want as u8 as f32,
                        MotionPreset::Content,
                        delay,
                    )
                })
                .collect();
            let playing = self.media.has_session && self.media.playing;
            let play_morph =
                self.motion.spring("play", playing as u8 as f32, MotionPreset::Press);
            // Title marquee restarts (pause at start) whenever the track changes.
            if self.media.title != self.marquee_key.0 {
                self.marquee_key = (self.media.title.clone(), anim_secs);
            }
            let marquee_secs = anim_secs - self.marquee_key.1;
            // ---- D3 ---- lyric line change restarts the slide-up / crossfade.
            let lyric_now = self.current_lyric_line().unwrap_or("").to_string();
            let lyric_t = {
                let mut ctl = self.ctl_motion.borrow_mut();
                if lyric_now != self.lyric_key {
                    self.lyric_key = lyric_now;
                    ctl.snap("lyric", 0.0);
                }
                ctl.spring("lyric", 1.0, MotionPreset::Content)
            };
            let notes_view = self.on_page("notes").then(|| {
                let len = self.notes_store.items().len();
                crate::render::pages::notes::NotesView {
                    items: self.notes_store.items(),
                    selected_idx: self.notes_selected.min(len.saturating_sub(1)),
                    input: &self.notes_input,
                    input_focused: self.notes_focused && self.overlay_state.is_input_focused(),
                }
            });
            let mirror_overlay = mirror_status.as_ref().map(|status| MirrorOverlayView {
                status,
                frame_bmp: self.mirror_bmp.as_ref(),
                frame_size: self.mirror_frame_size,
            });
            let vm = ExpandedViewModel {
                fx: &self.ctl_motion,
                press: self.press_logical,
                accent: music_accent,
                lyric_t,
                time_secs: anim_secs,
                marquee_secs,
                list_scroll: self.list_scroll,
                outgoing,
                dot_stretch: &dot_stretch,
                indicator_hover,
                dock_t,
                dock_icons: &dock_icons,
                play_morph,
                pages: &pages_vm,
                today_view,
                widgets_view,
                prayer_view,
                shelf_items: &self.shelf_items,
                clip_items: &self.clip_items,
                shelf_tab,
                clipboard_enabled: self.settings.shelf.clipboard_enabled,
                drop_active: self.drop_active,
                icons: &self.compositor.icon_bitmaps,
                settings: &self.settings,
                media: &self.media,
                position_ms: self.live_position_ms(),
                lyric_lines: self.lyric_window(),
                plain_lyrics: self.plain_lyric_display_lines(),
                visible_pages: &pages,
                active_page_idx: self.active_page_idx,
                hover_logical: self.hover_logical,
                opacity: expanded_opacity,
                battery: &self.battery,
                clock_text: &self.clock_text,
                header_date: &self.header_date,
                music_lyrics_open: self.music_lyrics_active(),
                music_muted: self.music_muted,
                notes_view,
                audio_picker_open: self.audio_picker_open,
                audio_devices: &self.audio_devices,
                mirror_overlay,
                qr_overlay: self.qr_share.as_ref(),
                shortcut_states: crate::render::pages::shortcuts::ShortcutStates {
                    caffeine_active: self.caffeine.is_active(),
                    muted: self.music_muted,
                    focus_running: self.pages.focus.timer.running,
                    mirror_active: self.webcam_mirror.is_some(),
                },
            };
            // Expanded content grows out of the notch: opacity 0->1, scale 0.88->1 about the top
            // edge, blur 10->0 (`expanded_opacity` already lags the shell spring).
            let e = expanded_opacity;
            let fx = LayerFx::new(e, 0.88 + 0.12 * e, (0.0, 0.0), 10.0 * (1.0 - e), (pill_center(&pill).0, pill.top));
            // Ask Neux takes the page's place on the same glass.
            self.expanded_hits = if self.ask.is_some() {
                ExpandedHitTargets::default()
            } else {
                let mut page = pill;
                page.height -= self.call_strip();
                self.compositor.with_layer(fx, |c| {
                    draw_expanded_notch(c, &page, &vm, album_bmp.as_ref())
                })
            };
            if let Some(v) = call.as_ref().filter(|_| self.call_strip() > 0.0) {
                let (comp, motion, hover) = (&self.compositor, &mut self.motion, self.hover_logical);
                self.call_hits = comp.with_light_ink_remap(notch_theme.is_light, || {
                    crate::render::call::draw_strip(comp, motion, &pill, v, hover, expanded_opacity)
                });
            }
            if let Some(a) = self.ask.as_mut() {
                let focused = self.overlay_state.is_input_focused();
                let ui = crate::render::pages::common::Ui {
                    fx: &self.ctl_motion,
                    hover: self.hover_logical,
                    press: self.press_logical,
                };
                let ask_accent = if notch_theme.id == crate::render::tokens::NotchThemeId::Custom {
                    notch_theme.accent
                } else {
                    crate::render::tokens::Rgba::hex(0x38BDF8, 1.0)
                };
                let hits = self.compositor.with_light_ink_remap(notch_theme.is_light, || unsafe {
                    askui::draw(
                        &self.compositor,
                        &pill,
                        a,
                        focused,
                        &ui,
                        expanded_opacity,
                        anim_secs,
                        ask_accent,
                    )
                });
                a.hits = hits;
            }
        } else {
            self.expanded_hits = ExpandedHitTargets::default();
        }

        let _ = self.compositor.end_frame();
        if self.island_hidden && hide >= 1.0 {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.last_render_end = Instant::now();
        if self.motion.is_animating() {
            self.ensure_anim_timer();
        }
        self.stop_anim_timer_if_idle();
    }

    pub(super) fn maybe_fetch_lyrics(&mut self, force: bool) {
        if !self.settings.music.show_lyrics
            || !self.media.has_session
            || self.media.title.is_empty()
        {
            return;
        }
        let dur = if self.media.duration_ms > 0 {
            Some(self.media.duration_ms as f64 / 1000.0)
        } else {
            None
        };
        let key = normalize_track_key(&self.media.title, &self.media.artist, dur);
        if !force && key == self.lyrics_track_key {
            return;
        }
        self.lyrics_request_seq = self.lyrics_request_seq.wrapping_add(1);
        let request_id = self.lyrics_request_seq;
        self.lyrics_track_key = key.clone();
        self.lyrics = None;

        let title = self.media.title.clone();
        let artist = self.media.artist.clone();
        let album = if self.media.album.is_empty() {
            None
        } else {
            Some(self.media.album.clone())
        };
        let opts = LyricsMatchOptions {
            strict_duration: self.settings.music.strict_duration_match,
            duration_tolerance_secs: self.settings.music.duration_tolerance_secs as f64,
        };
        let bus = self.bus.clone();
        self.tokio_rt.spawn(async move {
            for attempt in 0..2 {
                match search_lyrics(&title, &artist, album.as_deref(), dur, opts).await {
                    Ok(Some(res)) => {
                        bus.emit(AppEvent::LyricsUpdated {
                            track_key: key,
                            request_id,
                            lyrics: res,
                        });
                        break;
                    }
                    Ok(None) => break,
                    Err(_) if attempt == 0 => {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    }
                    Err(_) => break,
                }
            }
        });
    }
}
