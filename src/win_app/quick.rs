use super::*;

impl AppState {
    /// G2: a bitmap (no text) hit the clipboard -> screenshot pill. Reads the DIB on the UI
    /// thread (OpenClipboard does not pump messages); skips when muted / expanded / duplicate.
    pub(super) fn on_clipboard_image(&mut self) {
        if !self.settings.shelf.screenshot_pill || self.overlay_state.is_expanded() || self.in_flow_mute() {
            return;
        }
        let Some((bgra, w, h)) = crate::platform::ocr::read_clipboard_dib_as_bgra() else {
            return;
        };
        let (w, h) = (w as u32, h as u32);
        if !self.shot_gate.check(w, h, shot_pill::pixel_hash(&bgra), Instant::now()) {
            return;
        }
        self.clip_pill = None;
        self.shot_pill = Some(ShotPill::new(ShotImage { bgra: Arc::new(bgra), w, h }));
        self.sync_target_springs();
    }

    pub(super) fn run_shot_action(&mut self, act: ShotAction) {
        let Some(p) = self.shot_pill.take() else { return };
        let (bgra, w, h) = (p.img.bgra.clone(), p.img.w, p.img.h);
        let bus = self.bus.clone();
        match act {
            ShotAction::Shelf => {
                let shelf = Arc::clone(&self.shelf);
                self.tokio_rt.spawn_blocking(move || {
                    let _ = shelf.add_png(&bus, &bgra, w, h);
                });
            }
            ShotAction::Text if !self.ocr_running => {
                self.ocr_running = true;
                self.ocr_toast = Some(OcrToast::new(ToastKind::Capturing));
                self.tokio_rt.spawn_blocking(move || {
                    let r = crate::platform::ocr::ocr_bgra_to_result(&bgra, w as i32, h as i32);
                    bus.emit(AppEvent::OcrResult(r));
                });
            }
            ShotAction::Text => {}
        }
        self.sync_target_springs();
        self.render_frame();
    }

    /// New clipboard text -> suggestion pill (never while expanded, muted by Flow mode, or on replay).
    pub(super) fn on_clipboard_items(&mut self, items: Vec<ClipboardItem>) {
        let prev_max = self.clip_items.iter().map(|i| i.timestamp).max().unwrap_or(0);
        let newest = items.iter().max_by_key(|i| i.timestamp).cloned();
        self.clip_items = items;
        let Some(n) = newest else { return };
        let fresh = n.timestamp > prev_max
            && chrono::Utc::now().timestamp_millis() - n.timestamp < 3000;
        if !fresh
            || !self.settings.shelf.smart_clipboard
            || self.overlay_state.is_expanded()
            || self.in_flow_mute()
            || self.ocr_running
            || self.ocr_toast.is_some()
        {
            return;
        }
        let Some(sugg) = crate::services::smart_clip::classify_clip(&n.text) else {
            return;
        };
        self.clip_seq += 1;
        let id = self.clip_seq;
        if let crate::services::smart_clip::ClipSuggestion::Currency { amount, from, to } = sugg.clone() {
            let bus = self.bus.clone();
            self.tokio_rt.spawn(async move {
                let result = crate::services::currency::convert_currency(amount, &from, &to)
                    .await
                    .map(|r| {
                        use crate::services::ask::fmt_number;
                        format!("{} {} = {} {}", fmt_number(r.amount), r.from, fmt_number(r.result), r.to)
                    });
                bus.emit(AppEvent::ClipConverted { id, result });
            });
        }
        self.shot_pill = None;
        self.clip_pill = Some(ClipPill::new(id, sugg));
        self.sync_target_springs();
    }

    pub(super) fn run_clip_action(&mut self, act: ClipAction) {
        match act {
            ClipAction::Copy(text) => {
                self.tokio_rt.spawn_blocking(move || {
                    let _ = crate::platform::clipboard::set_clipboard_unicode_text(&text);
                });
            }
            // ShellExecute may pump messages: wnd_proc opens it after the APP borrow ends.
            ClipAction::Open(url) => self.pending_url = Some(clip_pill::open_target(&url)),
            ClipAction::AddTodo(text) => {
                let _ = self.pages.todo.add(&text, crate::services::todo::now_naive());
            }
        }
        self.clip_pill = None;
        self.sync_target_springs();
        self.render_frame();
    }

    /// Ctrl+Alt+Space (toggle) or OCR handoff (`context`): open the Ask Xarr panel in input mode.
    pub(super) fn open_ask(&mut self, context: Option<String>) {
        self.ocr_toast = None;
        match (self.ask.as_mut(), context) {
            (Some(_), None) => {
                self.close_ask();
                return;
            }
            (Some(a), Some(c)) => a.set_context(c),
            (None, ctx) => {
                let s = &self.settings.ask_xarr;
                self.ask = Some(AskUi::new(ctx, &s.translate_from, &s.translate_to));
            }
        }
        self.reset_indicator_dock();
        self.set_expanded(true);
        self.begin_input();
        self.sync_target_springs();
        self.render_frame();
    }

    pub(super) fn close_ask(&mut self) {
        self.ask = None;
        self.end_input(true);
        self.sync_target_springs();
        self.render_frame();
    }

    pub(super) fn apply_ask_effect(&mut self, fx: AskEffect) {
        match fx {
            AskEffect::None => return,
            AskEffect::Redraw => {}
            AskEffect::Close => {
                self.close_ask();
                return;
            }
            AskEffect::Focus => self.begin_input(),
            AskEffect::Send(id, job) => {
                let model = self.settings.ask_xarr.model.clone();
                ask_svc::spawn_job(&self.tokio_rt, self.bus.clone(), id, job, model);
            }
            AskEffect::Copy(text) => {
                // Clipboard writes happen off the UI thread.
                self.tokio_rt.spawn_blocking(move || {
                    let _ = crate::platform::clipboard::set_clipboard_unicode_text(&text);
                });
            }
            AskEffect::StartTimer(d, label) => {
                self.activities.start_timer(label, d, Instant::now());
                self.close_ask();
                return;
            }
            AskEffect::StopTimers => {
                self.activities.clear_timers();
                self.close_ask();
                return;
            }
            AskEffect::SaveLangs(from, to) => {
                let _ = self.settings_store.update_patch(serde_json::json!({
                    "askXarr": { "translateFrom": from, "translateTo": to }
                }));
                self.settings = self.settings_store.get();
            }
        }
        self.render_frame();
    }

    /// Ctrl+Alt+T: launch the screen clip + offline OCR on the tokio runtime.
    pub(super) fn start_ocr(&mut self) {
        if self.ocr_running {
            return;
        }
        self.ocr_running = true;
        self.ocr_toast = Some(OcrToast::new(ToastKind::Capturing));
        let bus = self.bus.clone();
        self.tokio_rt.spawn(async move {
            let _ = crate::platform::ocr::run_smart_ocr_capture(bus).await;
        });
        self.sync_target_springs();
        self.render_frame();
    }

    pub(super) fn on_ocr_result(&mut self, r: crate::platform::ocr::SmartOcrResult) {
        self.ocr_running = false;
        let toast = OcrToast::from_result(&r);
        match (self.ask.as_mut(), &toast.kind) {
            // Ask Xarr already open: hand the text straight in as context.
            (Some(a), ToastKind::Done { text }) => {
                a.set_context(text.clone());
                self.ocr_toast = None;
            }
            _ => self.ocr_toast = Some(toast),
        }
        self.sync_target_springs();
    }

    pub(super) fn apply_toast_action(&mut self, act: ToastAction) {
        match act {
            ToastAction::None => {}
            ToastAction::Ask(text) => self.open_ask(Some(text)),
            ToastAction::Dismiss => {
                self.ocr_toast = None;
                self.sync_target_springs();
                self.render_frame();
            }
        }
    }

    /// 1 Hz: auto-dismiss the OCR toast.
    pub(super) fn tick_quick(&mut self) {
        if self.ocr_toast.as_ref().is_some_and(|t| t.expired(Instant::now())) {
            self.ocr_toast = None;
            self.sync_target_springs();
        }
        // Smart clipboard pill: hover keeps it open, otherwise it leaves after SHOW_SECS.
        let now = Instant::now();
        if self.pointer_inside {
            if let Some(p) = self.clip_pill.as_mut() {
                p.since = now;
            }
        } else if self.clip_pill.as_ref().is_some_and(|p| p.expired(now)) {
            self.clip_pill = None;
            self.sync_target_springs();
        }
        if self.pointer_inside {
            if let Some(p) = self.shot_pill.as_mut() {
                p.since = now;
            }
        } else if self.shot_pill.as_ref().is_some_and(|p| p.expired(now)) {
            self.shot_pill = None;
            self.sync_target_springs();
        }
    }
}
