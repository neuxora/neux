use super::*;

pub(crate) fn effective_lyrics_offset_ms_for(
    lead_secs: f32,
    global_ms: i32,
    track_override: Option<i32>,
) -> i64 {
    let lead = lead_ms(lead_secs) as i64;
    let base = track_override.unwrap_or(global_ms) as i64;
    lead + base.clamp(-3000, 3000)
}

impl AppState {
    pub(super) fn visible_pages(&self) -> Vec<String> {
        let pages: Vec<String> = self
            .settings
            .pages
            .order
            .iter()
            .filter(|p| !self.settings.pages.hidden.contains(p))
            .cloned()
            .collect();
        if pages.is_empty() {
            vec!["music".to_string()]
        } else {
            pages
        }
    }

    /// Playback position: scrub preview while dragging, else SMTC snapshot extrapolated.
    pub(super) fn live_position_ms(&self) -> u64 {
        if let Some(p) = self.seek_drag_ms {
            return p;
        }
        extrapolate_position(
            self.media.position_ms,
            self.media.duration_ms,
            self.media.playing,
            self.media_snapshot_at.elapsed().as_millis() as u64,
        )
    }

    pub(super) fn effective_lyrics_offset_ms(&self) -> i64 {
        effective_lyrics_offset_ms_for(
            self.settings.music.lyrics_earlier,
            self.settings.music.lyrics_offset_ms,
            self.settings
                .music
                .track_offsets
                .get(&self.lyrics_track_key)
                .copied(),
        )
    }

    fn display_pair_for<'a>(
        &self,
        original: &'a str,
        romaji: Option<&'a str>,
    ) -> (&'a str, Option<&'a str>) {
        let m = &self.settings.music;
        display_pair(
            original,
            romaji,
            &m.lyrics_display_mode,
            &m.lyrics_line_order,
            m.romanize_japanese,
            m.romanize_korean,
        )
    }

    pub(super) fn current_lyric_index(&self) -> Option<usize> {
        if !self.settings.music.show_lyrics || !self.media.has_session {
            return None;
        }
        let res = self.lyrics.as_ref()?;
        current_lyric_index_offset(
            &res.synced,
            self.live_position_ms(),
            self.effective_lyrics_offset_ms(),
        )
    }

    pub(super) fn current_lyric_line(&self) -> Option<&str> {
        let i = self.current_lyric_index()?;
        let res = self.lyrics.as_ref()?;
        let line = res.synced.get(i)?;
        let romaji = res.romaji.get(i).and_then(|r| r.as_deref());
        Some(self.display_pair_for(&line.text, romaji).0)
    }

    pub(super) fn has_synced_lyrics(&self) -> bool {
        self.lyrics.as_ref().is_some_and(|r| !r.synced.is_empty())
    }

    /// `(current non-empty lyric, next non-empty lyric)` for compact lyric mode. The current line
    /// carries the secondary romanization line when the display mode shows both.
    pub(super) fn compact_lyric_pair(&self) -> (Option<String>, Option<String>) {
        if !self.settings.music.show_lyrics || !self.media.has_session {
            return (None, None);
        }
        let Some(res) = self.lyrics.as_ref() else {
            return (None, None);
        };
        if res.synced.is_empty() {
            return (None, None);
        }
        let cur_idx = self.current_lyric_index();
        let cur = cur_idx.and_then(|i| {
            let line = res.synced.get(i)?;
            let text = line.text.trim();
            if text.is_empty() {
                return None;
            }
            let romaji = res.romaji.get(i).and_then(|r| r.as_deref());
            let (primary, secondary) = self.display_pair_for(text, romaji);
            Some(crate::render::ui_compact::compact_lyric_text(primary, secondary))
        });
        let start_next = cur_idx.map_or(0, |i| i + 1);
        let next = res.synced[start_next..]
            .iter()
            .enumerate()
            .find_map(|(off, line)| {
                let text = line.text.trim();
                if text.is_empty() {
                    return None;
                }
                let idx = start_next + off;
                let romaji = res.romaji.get(idx).and_then(|r| r.as_deref());
                let (primary, secondary) = self.display_pair_for(text, romaji);
                Some(crate::render::ui_compact::compact_lyric_text(primary, secondary))
            });
        (cur, next)
    }

    /// Target width for compact lyric mode and whether it comes from a real line (vs gap).
    pub(super) fn compact_lyric_target_width(&self) -> (f32, bool) {
        use crate::render::tokens::{lyric_mode_width, TextStyle, LYRIC_W_MIN};
        use crate::render::ui_compact::COMPACT_LYRIC_CHROME_W;

        if self.settings.music.show_lyrics && self.has_synced_lyrics() {
            let (cur, _) = self.compact_lyric_pair();
            match cur {
                Some(c) => {
                    let wc = self.compositor.measure_text(&c, TextStyle::Compact, false);
                    (lyric_mode_width(wc, COMPACT_LYRIC_CHROME_W), true)
                }
                None => (LYRIC_W_MIN, false),
            }
        } else {
            let wt = self
                .compositor
                .measure_text(&self.media.title, TextStyle::Compact, false);
            (lyric_mode_width(wt, COMPACT_LYRIC_CHROME_W), true)
        }
    }

    /// Previous / current / next synced lines for the expanded music page.
    pub(super) fn lyric_window(&self) -> [Option<LyricWindowLine<'_>>; 3] {
        let (Some(i), Some(res)) = (self.current_lyric_index(), self.lyrics.as_ref()) else {
            return [None, None, None];
        };
        let get = |j: Option<usize>| -> Option<LyricWindowLine<'_>> {
            let j = j?;
            let line = res.synced.get(j)?;
            let text = line.text.as_str();
            if text.is_empty() {
                return None;
            }
            let romaji = res.romaji.get(j).and_then(|r| r.as_deref());
            let (primary, secondary) = self.display_pair_for(text, romaji);
            Some(LyricWindowLine { primary, secondary })
        };
        [get(i.checked_sub(1)), get(Some(i)), get(Some(i + 1))]
    }

    /// Static plain-lyrics fallback lines (when synced lyrics are absent and fallback is on).
    pub(super) fn plain_lyric_display_lines(&self) -> Vec<LyricWindowLine<'_>> {
        if !self.settings.music.show_lyrics || !self.media.has_session {
            return Vec::new();
        }
        let Some(res) = self.lyrics.as_ref() else {
            return Vec::new();
        };
        if !res.synced.is_empty() || !self.settings.music.unsynced_fallback {
            return Vec::new();
        }
        let Some(plain) = res.plain.as_deref() else {
            return Vec::new();
        };
        if plain.trim().is_empty() {
            return Vec::new();
        }
        let romaji_lines: Vec<&str> = res
            .plain_romaji
            .as_deref()
            .map(|s| s.lines().collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        for (idx, line) in plain.lines().enumerate() {
            let text = line.trim();
            if text.is_empty() {
                continue;
            }
            let romaji = romaji_lines
                .get(idx)
                .copied()
                .filter(|r| !r.trim().is_empty() && *r != text);
            let (primary, secondary) = self.display_pair_for(text, romaji);
            out.push(LyricWindowLine { primary, secondary });
        }
        out
    }

    pub(super) fn music_lyrics_has_secondary(&self) -> bool {
        if !self.settings.music.show_lyrics || !self.media.has_session {
            return false;
        }
        if self.has_synced_lyrics() {
            let window = self.lyric_window();
            window[1..]
                .iter()
                .any(|l| l.as_ref().is_some_and(|l| l.secondary.is_some()))
        } else {
            self.plain_lyric_display_lines()
                .iter()
                .any(|l| l.secondary.is_some())
        }
    }

    pub(super) fn on_music_page(&self) -> bool {
        self.visible_pages()
            .get(self.active_page_idx)
            .is_some_and(|p| p == "music")
    }

    pub(super) fn on_shelf_page(&self) -> bool {
        self.visible_pages()
            .get(self.active_page_idx)
            .is_some_and(|p| p == "shelf")
    }

    /// Active tab, forced to Shelf when clipboard history is disabled.
    pub(super) fn effective_shelf_tab(&self) -> u8 {
        if self.settings.shelf.clipboard_enabled {
            self.shelf_tab
        } else {
            0
        }
    }

    // ---- C2: Today / Widgets Hub / Prayer ----

    pub(super) fn on_page(&self, id: &str) -> bool {
        self.visible_pages()
            .get(self.active_page_idx)
            .is_some_and(|p| p == id)
    }

    pub(super) fn is_classic(&self) -> bool {
        !self
            .settings
            .appearance
            .notch_style
            .eq_ignore_ascii_case("floating")
    }

    pub(super) fn desired_top_offset(&self) -> f32 {
        if self.is_classic() {
            0.0
        } else {
            FLOATING_TOP_OFFSET
        }
    }

    /// Single source of truth for whether synced lyrics are active (both expanded Music 2-col
    /// split and compact notch lyrics), gated on active playback so the user's toggle is kept.
    pub(super) fn music_lyrics_active(&self) -> bool {
        self.settings.music.compact_lyrics
            && self.media.has_session
            && self.media.playing
            && !self.media.title.is_empty()
    }

    pub(super) fn stop_mirror(&mut self) {
        if let Some(mut m) = self.webcam_mirror.take() {
            m.stop();
        }
        self.mirror_bmp = None;
        self.mirror_frame_size = None;
        self.mirror_frame_seq = 0;
    }

    pub(super) fn stop_qr_share(&mut self) {
        if let Some(mut s) = self.qr_share.take() {
            s.stop();
        }
    }

    /// Hover must not auto-expand the island over a reminder peek or the OCR toast.
    pub(super) fn hover_open_allowed(&self) -> bool {
        self.pages.peeks.is_empty()
            && self.ocr_toast.is_none()
            && self.clip_pill.is_none()
            && self.shot_pill.is_none()
            && !self.hover_logical.is_some_and(|(x, y)| self.call_hits.0.contains(x, y))
    }

    pub(super) fn chime(&self) {
        if self.settings.general.sound {
            unsafe {
                // System "Asterisk" sound alias; async so the UI thread never blocks.
                let _ = PlaySoundW(
                    w!("SystemAsterisk"),
                    None,
                    SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
                );
            }
        }
    }

    /// Smart Flow Mode: true when Pomodoro is actively focusing and popup muting is enabled.
    pub(super) fn in_flow_mute(&self) -> bool {
        self.settings.pomodoro.flow_mode
            && self.settings.pomodoro.flow_mute_notifications
            && self.pages.focus.timer.running
            && self.pages.focus.timer.phase == crate::services::focus::Phase::Focus
    }

    /// F8: seconds since the last keyboard / mouse input system-wide.
    pub(super) fn user_idle_secs() -> u64 {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: `li` is a valid, correctly sized out-parameter.
        if unsafe { GetLastInputInfo(&mut li) }.as_bool() {
            (unsafe { GetTickCount() }.wrapping_sub(li.dwTime) / 1000) as u64
        } else {
            0
        }
    }

    /// F8: current mascot mood (None when the setting is off).
    pub(super) fn current_mood(&self) -> Option<crate::services::mood::Mood> {
        use chrono::Timelike;
        if !self.settings.appearance.mascot_moods {
            return None;
        }
        let now = Local::now();
        let w = &self.settings.water;
        Some(crate::services::mood::pick_mood(&crate::services::mood::MoodInputs {
            happy: self.happy_until.is_some_and(|t| Instant::now() < t),
            idle_secs: Self::user_idle_secs(),
            focus_running: self.pages.focus.timer.running,
            thirsty: w.enabled
                && crate::services::mood::water_behind_pace(
                    self.pages.water.log.intake_ml,
                    crate::services::water::goal_ml(w),
                    now.hour() as f32 + now.minute() as f32 / 60.0,
                    w.start_hour,
                    w.end_hour,
                ),
            music: self.media.has_session && self.media.playing,
        }))
    }

    /// F7: gestures are live only on the compact island with the setting on.
    pub(super) fn gestures_active(&self) -> bool {
        self.settings.general.gestures
            && !self.overlay_state.is_expanded()
            && self.ask.is_none()
    }

    pub(super) fn effective_notch_alerts(&self) -> bool {
        self.settings.general.notch_alerts && !self.dock_dnd_active
    }

    /// Show or hide the Notch. It slides through the top edge; `render_frame` hides the window
    /// once it is out of sight.
    pub(super) fn sync_island_visibility(&mut self) {
        let fs_hidden = self.overlay_state.fullscreen_hidden.load(Ordering::Relaxed);
        let hud_peek = self.active_hud.as_ref().is_some_and(|h| {
            (h.kind == "volume" || h.kind == "brightness") && self.settings.hud.hide_windows_osd
        });
        let show = self.settings.general.island_enabled && (!fs_hidden || hud_peek);
        let was_visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        let to = if show { 0.0 } else { 1.0 };
        if self.settings.appearance.reduced_motion || (!show && !was_visible) {
            self.motion.snap("hide", to);
        } else {
            // From wherever it is now: at rest, out of sight, or part way through a slide.
            let from = if was_visible { self.motion.value("hide") } else { 1.0 };
            if !was_visible || from == 0.0 {
                self.motion.snap("hide", from);
            }
            self.motion.spring("hide", to, if show { MotionPreset::Bump } else { MotionPreset::Page });
        }
        self.island_hidden = !show;
        self.ensure_anim_timer();
        if !show {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            if !was_visible || (fs_hidden && hud_peek) {
                use windows::Win32::UI::WindowsAndMessaging::{
                    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                };
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub(super) fn can_toggle_compact_lyrics(&self) -> bool {
        !self.overlay_state.is_expanded()
            && self.active_hud.is_none()
            && self.active_popup.is_none()
            && self.mode != 4
            && self.media.has_session
            && self.media.playing
            && !self.media.title.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_offset_adds_lead_and_prefers_track_override() {
        assert_eq!(effective_lyrics_offset_ms_for(0.0, 0, None), 0);
        assert_eq!(effective_lyrics_offset_ms_for(0.3, 0, None), 300);
        assert_eq!(effective_lyrics_offset_ms_for(0.3, 500, None), 800);
        assert_eq!(effective_lyrics_offset_ms_for(0.3, 500, Some(-200)), 100);
        assert_eq!(effective_lyrics_offset_ms_for(0.0, 0, Some(1200)), 1200);
        assert_eq!(effective_lyrics_offset_ms_for(0.0, 9999, None), 3000);
        assert_eq!(effective_lyrics_offset_ms_for(0.0, 0, Some(-9999)), -3000);
        assert_eq!(effective_lyrics_offset_ms_for(1.0, 3000, None), 4000);
    }
}
