use super::*;

impl AppState {
    /// Press on a shelf card (not its remove/share buttons): arm click / drag; caller must SetCapture.
    pub(super) fn begin_shelf_press(&mut self, lx: f32, ly: f32) -> bool {
        if !self.overlay_state.is_expanded()
            || self.webcam_mirror.is_some()
            || self.qr_share.is_some()
            || self.expanded_hits.shelf_remove.iter().any(|(_, r)| r.contains(lx, ly))
            || self.expanded_hits.shelf_share.iter().any(|(_, r)| r.contains(lx, ly))
        {
            return false;
        }
        let hit = self.expanded_hits.shelf_cards.iter().find(|(_, r)| r.contains(lx, ly)).map(|&(i, _)| i);
        let Some(item) = hit.and_then(|i| self.shelf_items.get(i)) else {
            return false;
        };
        self.shelf_press = Some((item.id.clone(), lx, ly));
        true
    }

    /// Tabs, Clear, remove (x), clipboard pin / copy. Returns true if consumed.
    pub(super) fn handle_shelf_click(&mut self, lx: f32, ly: f32) -> bool {
        let h = &self.expanded_hits;
        if h.tab_shelf.contains(lx, ly) && self.on_shelf_page() {
            self.shelf_tab = 0;
            self.list_scroll = 0;
        } else if h.tab_clipboard.contains(lx, ly) && self.settings.shelf.clipboard_enabled && self.on_shelf_page() {
            self.shelf_tab = 1;
            self.list_scroll = 0;
        } else if h.clear_btn.contains(lx, ly) && self.on_shelf_page() {
            if self.effective_shelf_tab() == 1 {
                let _ = self.clipboard.clear(&self.bus, true);
            } else {
                let _ = self.shelf.clear(&self.bus);
            }
        } else if h.shelf_qr_btn.contains(lx, ly) && self.on_shelf_page() {
            self.handle_shortcut_action("qr_latest");
            return true;
        } else if let Some(&(i, _)) = h.shelf_remove.iter().find(|(_, r)| r.contains(lx, ly)) {
            if let Some(it) = self.shelf_items.get(i) {
                let _ = self.shelf.remove(&self.bus, &it.id);
            }
        } else if let Some(&(i, _)) = h.shelf_share.iter().find(|(_, r)| r.contains(lx, ly)) {
            if let Some(it) = self.shelf_items.get(i).cloned() {
                if it.kind == "file" && !it.path.is_empty() {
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
                }
            }
        } else if let Some(&(i, _)) = h.clip_pins.iter().find(|(_, r)| r.contains(lx, ly)) {
            if let Some(it) = self.clip_items.get(i) {
                let _ = self.clipboard.pin(&self.bus, &it.id, !it.pinned);
            }
        } else if let Some(&(i, _)) = h.clip_rows.iter().find(|(_, r)| r.contains(lx, ly)) {
            if let Some(it) = self.clip_items.get(i) {
                let _ = self.clipboard.copy(&it.id);
            }
        } else {
            return false;
        }
        self.render_frame();
        true
    }

    /// Today "Clear" and Widgets slot cycling. No Win32 calls: safe under the APP borrow.
    pub(super) fn handle_c2_click(&mut self, lx: f32, ly: f32) -> bool {
        let slot = self
            .expanded_hits
            .widgets
            .slots
            .iter()
            .position(|r| r.contains(lx, ly))
            .filter(|_| self.on_page("widgets"));
        if self.expanded_hits.today.clear.contains(lx, ly) && self.on_page("today") {
            let _ = self.notif_svc.clear(&self.bus);
        } else if let Some(i) = slot {
            let w = &self.settings.widgets;
            let (key, cur, other) = if i == 0 {
                ("left", &w.left, &w.right)
            } else {
                ("right", &w.right, &w.left)
            };
            let next = next_widget(cur, other);
            let _ = self
                .settings_store
                .update_patch(serde_json::json!({ "widgets": { (key): next } }));
            self.settings = self.settings_store.get();
        } else {
            return false;
        }
        self.render_frame();
        true
    }

    // ---- Quick tools: Ask Xarr + Smart OCR ----

    pub(super) fn reset_indicator_dock(&mut self) {
        self.indicator_hot = false;
        self.dock_open = false;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_DOCK_HOLD);
        }
    }

    pub(super) fn update_indicator_hover(&mut self) {
        let enabled = self.overlay_state.is_expanded()
            && self.ask.is_none()
            && self.settings.appearance.page_icons
            && self.visible_pages().len() >= 2;
        let hot = enabled
            && self
                .hover_logical
                .is_some_and(|(x, y)| self.expanded_hits.indicator.contains(x, y));
        if hot && !self.indicator_hot {
            self.indicator_hot = true;
            unsafe {
                let _ = SetTimer(
                    self.hwnd,
                    TIMER_DOCK_HOLD,
                    crate::render::tokens::indicator_layout::HOLD_MS,
                    None,
                );
            }
            self.ensure_anim_timer();
        } else if !hot && self.indicator_hot {
            self.reset_indicator_dock();
            self.ensure_anim_timer();
        }
    }

    /// Enter text-input focus mode (field click). Win32 side runs after the borrow.
    pub(super) fn begin_input(&mut self) {
        if !self.overlay_state.is_input_focused() {
            self.overlay_state
                .input_focused
                .store(true, Ordering::Relaxed);
            self.pending_focus = Some(FocusReq::Enter);
        }
    }

    /// Leave input focus mode; `restore` hands the foreground back. Typed text is kept.
    pub(super) fn end_input(&mut self, restore: bool) {
        self.notes_focused = false;
        if self.overlay_state.input_focused.swap(false, Ordering::Relaxed) {
            self.pending_focus = Some(FocusReq::Leave(restore));
            if !self.pointer_inside && self.overlay_state.is_expanded() {
                unsafe {
                    let _ = SetTimer(self.hwnd, TIMER_HOVER_CLOSE, HOVER_CLOSE_DELAY_MS, None);
                }
            }
        }
    }

    pub(super) fn submit_note_input(&mut self) {
        let text = self.notes_input.text().trim().to_string();
        if !text.is_empty() {
            if self.notes_store.add(text).is_some() {
                self.notes_store.save();
                self.notes_selected = 0;
            }
        }
        self.notes_input.clear();
        self.end_input(true);
    }

    pub(super) fn handle_page_action(&mut self, a: crate::render::pages::PageAction) {
        match a {
            PageAction::NoteSelect(i) => {
                self.notes_selected = i;
            }
            PageAction::NoteDelete(i) => {
                if let Some(id) = self.notes_store.items().get(i).map(|n| n.id.clone()) {
                    if self.notes_store.remove(&id) {
                        self.notes_store.save();
                        let len = self.notes_store.items().len();
                        if self.notes_selected >= len {
                            self.notes_selected = len.saturating_sub(1);
                        }
                    }
                }
            }
            PageAction::NoteCopy(i) => {
                if let Some(text) = self.notes_store.items().get(i).map(|n| n.text.clone()) {
                    self.tokio_rt.spawn_blocking(move || {
                        let _ = crate::platform::clipboard::set_clipboard_unicode_text(&text);
                    });
                }
            }
            PageAction::NoteAsk(i) => {
                if let Some(text) = self.notes_store.items().get(i).map(|n| n.text.clone()) {
                    self.open_ask(Some(text));
                    return;
                }
            }
            PageAction::NoteField => {
                self.notes_focused = true;
                self.begin_input();
            }
            PageAction::NoteAdd => {
                self.submit_note_input();
            }
            other => {
                let reset_focus_summary = matches!(
                    other,
                    PageAction::FocusToggle | PageAction::FocusReset | PageAction::FocusSkip
                );
                match self.pages.page_action(other, &self.settings) {
                    PageEffect::None => {}
                    PageEffect::FocusInput => {
                        self.notes_focused = false;
                        self.begin_input();
                    }
                    PageEffect::CalViewChanged { week } => {
                        let _ = self
                            .settings_store
                            .update_patch(serde_json::json!({ "todo": { "calendarWeek": week } }));
                        self.settings = self.settings_store.get();
                    }
                }
                if reset_focus_summary {
                    self.focus_summary.start();
                }
            }
        }
        self.render_frame();
    }

    pub(super) fn handle_peek_action(&mut self, act: crate::render::pages::PeekAction) {
        if act == crate::render::pages::PeekAction::StartFocus {
            self.focus_summary.start();
        }
        if let Some(url) = self.pages.peek_action(act, &self.settings) {
            self.pending_url = Some(url);
        }
        if act == crate::render::pages::PeekAction::Show {
            if let Some(i) = self.visible_pages().iter().position(|p| p == "today") {
                self.go_to_page(i, 0);
            }
            self.set_expanded(true);
        }
        self.pages.peek_hits.clear();
        self.sync_target_springs();
        self.render_frame();
    }

    /// `WM_KEYDOWN` while a field has focus.
    pub(super) fn handle_input_key(&mut self, vk: u32) {
        if self.notes_focused {
            match classify_key(vk) {
                KeyAction::Edit(k) => {
                    if self.notes_input.edit(k) {
                        self.render_frame();
                    }
                }
                KeyAction::Submit => {
                    self.submit_note_input();
                    self.render_frame();
                }
                KeyAction::Cancel => {
                    self.notes_input.clear();
                    self.end_input(true);
                    self.render_frame();
                }
                KeyAction::Ignore => {}
            }
            return;
        }
        match classify_key(vk) {
            KeyAction::Edit(k) => {
                if self.pages.input.edit(k) {
                    self.render_frame();
                }
            }
            KeyAction::Submit => {
                self.pages.submit_input();
                self.end_input(true);
                self.render_frame();
            }
            KeyAction::Cancel => {
                self.pages.input.clear();
                self.end_input(true);
                self.render_frame();
            }
            KeyAction::Ignore => {}
        }
    }

    /// Switch to page `idx`, sliding the old one out in direction `dir` (+1 forward).
    pub(super) fn go_to_page(&mut self, idx: usize, dir: i32) {
        if idx == self.active_page_idx {
            return;
        }
        self.list_scroll = 0;
        if self.overlay_state.is_expanded() && dir != 0 {
            self.page_out = Some((self.active_page_idx, dir));
            self.motion.snap("page", 0.0);
            self.motion.spring("page", 1.0, MotionPreset::Page);
            self.ensure_anim_timer();
        }
        self.audio_picker_open = false;
        self.active_page_idx = idx;
        if self.overlay_state.is_expanded() {
            self.sync_target_springs();
        }
    }

    pub(super) fn step_page(&mut self, dir: i32) {
        let count = self.visible_pages().len();
        self.go_to_page(page_step(self.active_page_idx, dir, count), dir);
    }

    /// Release of a gesture press: classify and act. `Tap` keeps the old click behavior.
    pub(super) fn finish_gesture(&mut self, lx: f32, ly: f32) {
        let Some(g) = self.gesture.take() else {
            return;
        };
        self.motion.spring("gesture_nx", 0.0, MotionPreset::Bump);
        self.ensure_anim_timer();
        if g.hold_fired {
            return; // Ask already opened by the hold timer
        }
        let held = g.t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
        use crate::render::gestures::{classify_gesture, Gesture};
        match classify_gesture(lx - g.x0, ly - g.y0, held, g.moved_max) {
            Gesture::SwipeLeft => {
                let _ = self.media_ctrl.next_track();
            }
            Gesture::SwipeRight => {
                let _ = self.media_ctrl.prev_track();
            }
            Gesture::Hold => self.open_ask(None),
            Gesture::Tap => self.handle_left_click(g.x0, g.y0),
        }
        self.render_frame();
    }

    pub(super) fn seek_ms_at(&self, lx: f32) -> u64 {
        let r = self.expanded_hits.seek_bar;
        seek_ms_from_x(lx, r.left, r.right, self.media.duration_ms)
    }

    /// Starts a seek-bar drag if (lx, ly) hits the bar; caller must SetCapture on true.
    pub(super) fn begin_seek(&mut self, lx: f32, ly: f32) -> bool {
        if !self.overlay_state.is_expanded()
            || !self.media.has_session
            || self.media.duration_ms == 0
            || !self.expanded_hits.seek_bar.contains(lx, ly)
        {
            return false;
        }
        self.seek_drag_ms = Some(self.seek_ms_at(lx));
        self.render_frame();
        true
    }

    /// Commits the drag via SMTC; optimistic position until the next poll. Returns true if a drag ended.
    pub(super) fn finish_seek(&mut self, lx: f32) -> bool {
        let Some(_) = self.seek_drag_ms.take() else {
            return false;
        };
        let target = self.seek_ms_at(lx);
        let _ = self.media_ctrl.seek(target);
        self.media.position_ms = target;
        self.media_snapshot_at = Instant::now();
        self.render_frame();
        true
    }

    pub(super) fn toggle_compact_lyrics(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_HOVER_OPEN);
        }
        let next = !self.settings.music.compact_lyrics;
        let _ = self
            .settings_store
            .update_patch(serde_json::json!({ "music": { "compactLyrics": next } }));
        self.settings = self.settings_store.get();
        self.sync_target_springs();
        self.render_frame();
    }

    fn current_lyrics_track_key(&self) -> String {
        if !self.lyrics_track_key.is_empty() {
            return self.lyrics_track_key.clone();
        }
        let dur = if self.media.duration_ms > 0 {
            Some(self.media.duration_ms as f64 / 1000.0)
        } else {
            None
        };
        normalize_track_key(&self.media.title, &self.media.artist, dur)
    }

    pub(super) fn adjust_track_lyrics_offset(&mut self, delta_ms: i32) {
        let key = self.current_lyrics_track_key();
        if key.is_empty() {
            return;
        }
        let current = self
            .settings
            .music
            .track_offsets
            .get(&key)
            .copied()
            .unwrap_or(self.settings.music.lyrics_offset_ms);
        let next = (current + delta_ms).clamp(-3000, 3000);
        let _ = self.settings_store.set_track_offset(&key, Some(next));
        self.settings = self.settings_store.get();
        self.push_dock_media();
        self.render_frame();
    }

    pub(super) fn reset_track_lyrics_offset(&mut self) {
        let key = self.current_lyrics_track_key();
        if key.is_empty() {
            return;
        }
        let _ = self.settings_store.set_track_offset(&key, None);
        self.settings = self.settings_store.get();
        self.push_dock_media();
        self.render_frame();
    }

    pub(super) fn handle_left_click(&mut self, lx: f32, ly: f32) {
        if !self.overlay_state.is_expanded() {
            if self.mode == 4 {
                if let Some(t) = &self.ocr_toast {
                    let act = t.click(lx, ly);
                    self.apply_toast_action(act);
                    return;
                }
                let hit = self
                    .pages
                    .peek_hits
                    .iter()
                    .find(|(_, r)| r.contains(lx, ly))
                    .map(|&(a, _)| a);
                if let Some(a) = hit {
                    self.handle_peek_action(a);
                    return;
                }
                if self.pages.peeks.is_empty() {
                    if let Some(act) = self.clip_pill.as_ref().and_then(|p| p.click(lx, ly)) {
                        self.run_clip_action(act);
                        return;
                    }
                    if let Some(act) = self.shot_pill.as_ref().and_then(|p| p.click(lx, ly)) {
                        self.run_shot_action(act);
                        return;
                    }
                }
            }
            if self.current_pill_rect().contains_logical(lx, ly) {
                // G3: a finished download's pill opens the file (via Deferred::OpenUrl).
                let act = if self.mode == 3 {
                    self.activities
                        .primary(self.settings.general.live_activities)
                        .and_then(|(a, _)| a.action.clone())
                } else {
                    None
                };
                if let Some(crate::services::activities::ActAction::OpenPath(p)) = act {
                    self.pending_url = Some(p.to_string_lossy().into_owned());
                    return;
                }
                if !self.settings.appearance.open_click && self.can_toggle_compact_lyrics() {
                    self.toggle_compact_lyrics();
                } else {
                    self.set_expanded(true);
                    self.render_frame();
                }
            }
            return;
        }

        if let Some(a) = self.ask.as_mut() {
            let fx = a.click(lx, ly);
            self.apply_ask_effect(fx);
            return;
        }

        if self.webcam_mirror.is_some() || self.qr_share.is_some() {
            if self.expanded_hits.overlay_close.contains(lx, ly) {
                self.stop_mirror();
                self.stop_qr_share();
                self.sync_target_springs();
                self.render_frame();
            }
            return;
        }

        // Inline Audio Output switcher overlay (when open on Music).
        if self.audio_picker_open {
            if self.expanded_hits.audio_mute_chip.contains(lx, ly) {
                self.toggle_system_mute();
                self.render_frame();
                return;
            }
            if let Some((dev_id, _)) = self
                .expanded_hits
                .audio_devices
                .iter()
                .find(|(_, r)| r.contains(lx, ly))
                .cloned()
            {
                let _ = crate::platform::audio_devices::set_default_output_device(&dev_id);
                self.audio_devices = crate::platform::audio_devices::list_output_devices();
                self.push_dock_audio_devices();
                self.render_frame();
                return;
            }
            if !self.expanded_hits.audio_picker_bounds.contains(lx, ly)
                && !self.expanded_hits.toggle_mute.contains(lx, ly)
            {
                self.audio_picker_open = false;
                self.render_frame();
                return;
            }
        }

        // Indicator dots / icon dock and edge chevrons take precedence over page controls.
        if let Some(idx) = self
            .expanded_hits
            .page_dots
            .iter()
            .find(|(_, r)| r.contains(lx, ly))
            .map(|&(i, _)| i)
        {
            self.end_input(true);
            self.go_to_page(idx, page_dir(self.active_page_idx, idx));
            self.render_frame();
            return;
        }
        if self.expanded_hits.prev_page.contains(lx, ly) {
            self.end_input(true);
            self.step_page(-1);
            self.render_frame();
            return;
        }
        if self.expanded_hits.next_page.contains(lx, ly) {
            self.end_input(true);
            self.step_page(1);
            self.render_frame();
            return;
        }

        let page_hit = self
            .expanded_hits
            .page_actions
            .iter()
            .find(|(_, r)| r.contains(lx, ly))
            .map(|&(a, _)| a);
        // Any click outside an active text field ends input focus mode.
        if page_hit != Some(PageAction::TodoField) && page_hit != Some(PageAction::NoteField) {
            self.end_input(true);
        }
        if let Some(a) = page_hit {
            self.handle_page_action(a);
            return;
        }

        if let Some(action_id) = self
            .expanded_hits
            .shortcuts
            .tiles
            .iter()
            .find(|(_, r)| r.contains(lx, ly))
            .map(|(id, _)| id.clone())
        {
            self.handle_shortcut_action(&action_id);
            return;
        }

        if self.handle_shelf_click(lx, ly) || self.handle_c2_click(lx, ly) {
            return;
        }

        // Expanded Music interactive hit targets
        if self.expanded_hits.toggle_lyrics.contains(lx, ly) {
            self.toggle_compact_lyrics();
        } else if self.expanded_hits.lyric_offset_minus.contains(lx, ly) {
            self.adjust_track_lyrics_offset(-100);
        } else if self.expanded_hits.lyric_offset_plus.contains(lx, ly) {
            self.adjust_track_lyrics_offset(100);
        } else if self.expanded_hits.lyric_offset_reset.contains(lx, ly) {
            self.reset_track_lyrics_offset();
        } else if self.expanded_hits.toggle_mute.contains(lx, ly) {
            if self.settings.music.audio_switcher {
                self.audio_picker_open = !self.audio_picker_open;
                if self.audio_picker_open {
                    self.audio_devices = crate::platform::audio_devices::list_output_devices();
                    self.push_dock_audio_devices();
                }
            } else {
                self.toggle_system_mute();
            }
            self.render_frame();
        } else if self.expanded_hits.prev_track.contains(lx, ly) {
            let _ = self.media_ctrl.prev_track();
        } else if self.expanded_hits.toggle_play.contains(lx, ly) {
            let _ = self.media_ctrl.toggle_play();
        } else if self.expanded_hits.next_track.contains(lx, ly) {
            let _ = self.media_ctrl.next_track();
        }
    }
}
