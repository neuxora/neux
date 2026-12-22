use super::*;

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

    pub(super) fn current_lyric_index(&self) -> Option<usize> {
        if !self.settings.music.show_lyrics || !self.media.has_session {
            return None;
        }
        let res = self.lyrics.as_ref()?;
        current_lyric_index(
            &res.synced,
            self.live_position_ms(),
            lead_ms(self.settings.music.lyrics_earlier),
        )
    }

    pub(super) fn current_lyric_line(&self) -> Option<&str> {
        let i = self.current_lyric_index()?;
        Some(self.lyrics.as_ref()?.synced[i].text.as_str())
    }

    pub(super) fn has_synced_lyrics(&self) -> bool {
        self.lyrics.as_ref().is_some_and(|r| !r.synced.is_empty())
    }

    /// `(current non-empty lyric, next non-empty lyric)` for compact lyric mode.
    pub(super) fn compact_lyric_pair(&self) -> (Option<&str>, Option<&str>) {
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
        let cur = cur_idx
            .and_then(|i| res.synced.get(i))
            .map(|l| l.text.trim())
            .filter(|s| !s.is_empty());
        let start_next = cur_idx.map_or(0, |i| i + 1);
        let next = res.synced[start_next..]
            .iter()
            .map(|l| l.text.trim())
            .find(|s| !s.is_empty());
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
                    let wc = self.compositor.measure_text(c, TextStyle::Compact, false);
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
    pub(super) fn lyric_window(&self) -> [Option<&str>; 3] {
        let (Some(i), Some(res)) = (self.current_lyric_index(), self.lyrics.as_ref()) else {
            return [None; 3];
        };
        let get = |j: Option<usize>| {
            j.and_then(|j| res.synced.get(j))
                .map(|l| l.text.as_str())
                .filter(|t| !t.is_empty())
        };
        [get(i.checked_sub(1)), get(Some(i)), get(Some(i + 1))]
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

    pub(super) fn sync_island_visibility(&self) {
        let fs_hidden = self.overlay_state.fullscreen_hidden.load(Ordering::Relaxed);
        let hud_peek = self.active_hud.as_ref().is_some_and(|h| {
            (h.kind == "volume" || h.kind == "brightness") && self.settings.hud.hide_windows_osd
        });
        let show = self.settings.general.island_enabled && (!fs_hidden || hud_peek);
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                if show { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
            if show && fs_hidden && hud_peek {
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
