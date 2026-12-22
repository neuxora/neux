//! Ask Neux panel: single-line input (shared `TextBuffer`), Ask / Translate tabs, inline math and
//! currency, Gemini chat. Pure state + key handling live here; `main.rs` forwards Win32 input and
//! performs the `AskEffect`s (spawning jobs, clipboard, focus) after releasing its `APP` borrow.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED;

use crate::render::compositor::{rect, Align, LayerFx, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon, SymbolEffect};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{is_hot, mix, Ui};
use crate::render::text_input::{classify_key, KeyAction, TextBuffer};
use crate::render::tokens::{ask_layout as al, colors, d4_layout as dl, expanded_layout as el, icon_size, Rgba, TextStyle};
use crate::render::ui_expanded::{truncate_chars, HitRect};
use crate::services::ask::{self, compose_prompt, fmt_number, wrap_lines, Intent, Job};
use crate::services::translate;

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

mod key {
    pub const TAB: u32 = 0x09;
    pub const PRIOR: u32 = 0x21;
    pub const NEXT: u32 = 0x22;
    pub const UP: u32 = 0x26;
    pub const DOWN: u32 = 0x28;
    pub const LEFT: u32 = 0x25;
    pub const RIGHT: u32 = 0x27;
    pub const C: u32 = 0x43;
}

/// What `main.rs` must do after forwarding an input event.
#[derive(Debug)]
pub enum AskEffect {
    /// Nothing changed.
    None,
    Redraw,
    Close,
    /// (Re-)enter the overlay's text input focus mode.
    Focus,
    Send(u64, Job),
    Copy(String),
    /// Persist the translate language pair (`from`, `to`).
    SaveLangs(String, String),
    /// G6: start a countdown Live Activity (no model request).
    StartTimer(std::time::Duration, Option<String>),
    /// G6: clear all timers.
    StopTimers,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Idle,
    Busy,
    Reply(String),
    Failed(String),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AskHits {
    pub ask_tab: HitRect,
    pub translate_tab: HitRect,
    pub close: HitRect,
    pub field: HitRect,
    pub from_chip: HitRect,
    pub to_chip: HitRect,
}

pub struct AskUi {
    pub input: TextBuffer,
    pub translate: bool,
    /// Text handed over from Smart OCR; prepended to chat prompts.
    pub context: Option<String>,
    pub status: Status,
    pub from: String,
    pub to: String,
    pub hits: AskHits,
    history: Vec<(bool, String)>,
    pending_user: Option<String>,
    last_q: String,
    req_id: u64,
    /// Partial assistant text streamed for the in-flight request.
    partial: String,
    scroll: usize,
    max_scroll: Cell<usize>,
    wrap_cache: RefCell<Vec<(String, i32, Vec<String>)>>,
}

impl AskUi {
    pub fn new(context: Option<String>, from: &str, to: &str) -> Self {
        Self {
            input: TextBuffer::default(),
            translate: false,
            context: context.filter(|c| !c.trim().is_empty()),
            status: Status::Idle,
            from: from.to_string(),
            to: to.to_string(),
            hits: AskHits::default(),
            history: Vec::new(),
            pending_user: None,
            last_q: String::new(),
            req_id: 0,
            partial: String::new(),
            scroll: 0,
            max_scroll: Cell::new(0),
            wrap_cache: RefCell::new(Vec::new()),
        }
    }

    /// Replace the context (second OCR handoff while the panel is already open).
    pub fn set_context(&mut self, text: String) {
        self.context = Some(text).filter(|c| !c.trim().is_empty());
        self.translate = false;
        self.status = Status::Idle;
        self.partial.clear();
        self.scroll = 0;
    }

    fn set_translate(&mut self, on: bool) {
        if self.translate != on && self.status != Status::Busy {
            self.translate = on;
            self.status = Status::Idle;
            self.partial.clear();
            self.scroll = 0;
        }
    }

    fn scroll_by(&mut self, delta: i32) {
        let max = self.max_scroll.get() as i32;
        self.scroll = (self.scroll as i32 + delta).clamp(0, max) as usize;
    }

    /// Mouse wheel (positive = up).
    pub fn on_wheel(&mut self, notches: i32) -> AskEffect {
        self.scroll_by(-notches * 3);
        AskEffect::Redraw
    }

    /// One UTF-16 unit from `WM_CHAR`.
    pub fn on_char(&mut self, unit: u16) -> AskEffect {
        if !self.input.push_utf16(unit) {
            return AskEffect::None;
        }
        if ask::wants_auto_send(self.input.text()) {
            return self.submit();
        }
        AskEffect::Redraw
    }

    /// `WM_KEYDOWN` while the panel owns the keyboard.
    pub fn on_key(&mut self, vk: u32, ctrl: bool) -> AskEffect {
        match vk {
            key::TAB => {
                self.set_translate(!self.translate);
                AskEffect::Redraw
            }
            key::LEFT | key::RIGHT if ctrl && self.translate => {
                self.to = translate::step_lang(&self.to, if vk == key::LEFT { -1 } else { 1 }, false);
                AskEffect::SaveLangs(self.from.clone(), self.to.clone())
            }
            key::UP | key::DOWN if ctrl && self.translate => {
                self.from = translate::step_lang(&self.from, if vk == key::UP { -1 } else { 1 }, true);
                AskEffect::SaveLangs(self.from.clone(), self.to.clone())
            }
            key::UP => self.scrolled(-1),
            key::DOWN => self.scrolled(1),
            key::PRIOR => self.scrolled(-5),
            key::NEXT => self.scrolled(5),
            key::C if ctrl => match &self.status {
                Status::Reply(t) => AskEffect::Copy(t.clone()),
                _ => AskEffect::None,
            },
            _ => match classify_key(vk) {
                KeyAction::Edit(k) => {
                    if self.input.edit(k) {
                        AskEffect::Redraw
                    } else {
                        AskEffect::None
                    }
                }
                KeyAction::Submit => self.submit(),
                KeyAction::Cancel => AskEffect::Close,
                KeyAction::Ignore => AskEffect::None,
            },
        }
    }

    fn scrolled(&mut self, d: i32) -> AskEffect {
        self.scroll_by(d);
        AskEffect::Redraw
    }

    fn new_request(&mut self) -> u64 {
        self.req_id = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        self.status = Status::Busy;
        self.partial.clear();
        self.scroll = 0;
        self.req_id
    }

    /// Enter: route the text and start the matching job (math is answered inline).
    pub fn submit(&mut self) -> AskEffect {
        if self.status == Status::Busy {
            return AskEffect::None;
        }
        let text = self.input.text().trim().to_string();
        if !self.translate {
            if ask::is_stop_timer(&text) {
                return AskEffect::StopTimers;
            }
            if let Some((d, label)) = ask::parse_timer(&text) {
                return AskEffect::StartTimer(d, label);
            }
        }
        match ask::route(&text, self.translate) {
            Intent::Math(v) => {
                let s = fmt_number(v);
                self.status = Status::Reply(s.clone());
                AskEffect::Copy(s)
            }
            Intent::Currency { amount, from, to } => {
                let id = self.new_request();
                AskEffect::Send(id, Job::Currency { amount, from, to })
            }
            Intent::Translate(text) => {
                let id = self.new_request();
                AskEffect::Send(id, Job::Translate { text, from: self.from.clone(), to: self.to.clone() })
            }
            Intent::Chat(_) | Intent::Empty if text.is_empty() && self.context.is_none() => AskEffect::None,
            Intent::Chat(_) | Intent::Empty => {
                let prompt = compose_prompt(self.context.as_deref(), &text);
                let history = self.history.clone();
                let id = self.new_request();
                self.last_q = if text.is_empty() { "Explain this text.".to_string() } else { text };
                self.pending_user = Some(prompt.clone());
                self.input.clear();
                AskEffect::Send(id, Job::Chat { history, prompt })
            }
        }
    }

    /// A streamed reply delta arrived. Stale chunks (older request / not busy) are ignored.
    pub fn apply_chunk(&mut self, id: u64, delta: &str) -> bool {
        if id != self.req_id || self.status != Status::Busy || delta.is_empty() {
            return false;
        }
        self.partial.push_str(delta);
        true
    }

    /// A background job finished. Stale replies (older request / panel reopened) are ignored.
    pub fn apply_reply(&mut self, id: u64, result: Result<String, String>) -> bool {
        if id != self.req_id || self.status != Status::Busy {
            return false;
        }
        self.partial.clear();
        self.scroll = 0;
        match result {
            Ok(text) => {
                if let Some(q) = self.pending_user.take() {
                    self.history.push((true, q));
                    self.history.push((false, text.clone()));
                    let over = self.history.len().saturating_sub(al::HISTORY_MAX);
                    self.history.drain(..over);
                }
                self.status = Status::Reply(text);
            }
            Err(e) => {
                self.pending_user = None;
                self.status = Status::Failed(e);
            }
        }
        true
    }

    pub fn click(&mut self, x: f32, y: f32) -> AskEffect {
        let h = self.hits;
        if h.close.contains(x, y) {
            AskEffect::Close
        } else if h.ask_tab.contains(x, y) {
            self.set_translate(false);
            AskEffect::Redraw
        } else if h.translate_tab.contains(x, y) {
            self.set_translate(true);
            AskEffect::Redraw
        } else if self.translate && h.from_chip.contains(x, y) {
            self.from = translate::step_lang(&self.from, 1, true);
            AskEffect::SaveLangs(self.from.clone(), self.to.clone())
        } else if self.translate && h.to_chip.contains(x, y) {
            self.to = translate::step_lang(&self.to, 1, false);
            AskEffect::SaveLangs(self.from.clone(), self.to.clone())
        } else {
            AskEffect::Focus
        }
    }

    /// Text shown in the result area plus its tone.
    fn body(&self) -> (String, Tone) {
        if self.status == Status::Busy {
            if !self.partial.is_empty() {
                return (self.partial.clone(), Tone::Normal);
            }
            let t = if self.translate { "Translating\u{2026}" } else { "Thinking\u{2026}" };
            return (t.to_string(), Tone::Muted);
        }
        let routed = ask::route(self.input.text(), self.translate);
        if let Intent::Math(v) = routed {
            return (format!("= {}   (Enter to copy)", fmt_number(v)), Tone::Normal);
        }
        match &self.status {
            Status::Reply(t) => (t.clone(), Tone::Normal),
            Status::Failed(e) => (e.clone(), Tone::Error),
            _ => match routed {
                Intent::Currency { .. } => ("Press Enter (or type =) to convert".to_string(), Tone::Muted),
                Intent::Translate(_) => ("Press Enter to translate".to_string(), Tone::Muted),
                Intent::Chat(_) => ("Press Enter to ask".to_string(), Tone::Muted),
                _ if self.context.is_some() => ("Press Enter to explain the text, or ask a question".to_string(), Tone::Muted),
                _ => (
                    "Ask anything, or try 12 \u{00D7} 7, 100 usd to idr =\nTab: Translate    Enter: send    Esc: close".to_string(),
                    Tone::Muted,
                ),
            },
        }
    }

    fn wrapped(&self, comp: &NativeCompositor, text: &str, width: f32) -> Vec<String> {
        let w = width as i32;
        let mut cache = self.wrap_cache.borrow_mut();
        if let Some((_, _, lines)) = cache.iter().find(|(t, cw, _)| *cw == w && t == text) {
            return lines.clone();
        }
        let fmt = &comp.formats.expanded_subtitle;
        let lines = wrap_lines(text, width, &|s| comp.text_width(s, fmt));
        if cache.len() >= 6 {
            cache.clear();
        }
        cache.push((text.to_string(), w, lines.clone()));
        lines
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Normal,
    Muted,
    Error,
}

impl Tone {
    fn color(self) -> Rgba {
        match self {
            Tone::Normal => colors::TEXT_PRIMARY,
            Tone::Muted => colors::TEXT_SECONDARY,
            Tone::Error => colors::RED,
        }
    }
}

/// Draw the panel over the expanded island and record click targets in `ask.hits` (via return).
/// `alpha` is the shell's open progress: the black cover fades with it and the content enters with
/// opacity 0->1, scale 0.97->1, y -6->0 (design-spec §7) so open/close never pops.
pub unsafe fn draw(
    comp: &NativeCompositor,
    pill: &PillRect,
    ask: &AskUi,
    input_focused: bool,
    ui: &Ui<'_>,
    alpha: f32,
    anim_secs: f32,
    accent: Rgba,
) -> AskHits {
    comp.fill_squircle(
        (pill.left + 1.0, pill.top + 1.0, pill.right() - 1.0, pill.bottom() - 1.0),
        pill.corner_radius,
        colors::ISLAND_BG.fade(alpha),
    );
    let e = alpha.clamp(0.0, 1.0);
    let pivot = (pill.left + pill.width * 0.5, pill.top + pill.height * 0.5);
    let fx = LayerFx::new(e, 0.97 + 0.03 * e, (0.0, -6.0 * (1.0 - e)), 0.0, pivot);
    comp.with_layer(fx, |c| draw_body(c, pill, ask, input_focused, ui, anim_secs, accent))
}

/// Segment / chip / round-control fill: FILL -> FILL_HOVER by hover amount `t` (spring).
fn fill_t(t: f32) -> Rgba {
    mix(colors::FILL, colors::FILL_HOVER, t)
}

/// Press scale (spring) of `r` around its center.
fn press_fx(ui: &Ui<'_>, key: &str, r: HitRect) -> LayerFx {
    let p = ui.spring(&format!("{key}.p"), is_hot(ui.press, r) as u8 as f32, MotionPreset::Press);
    let scale = 1.0 - (1.0 - el::PRESS_SCALE) * p.clamp(0.0, 1.2);
    LayerFx::new(1.0, scale, (0.0, 0.0), 0.0, ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5))
}

fn ask_blink(t: f32) -> f32 {
    let pulse = |phase: f32, dur: f32| -> f32 {
        if phase < dur {
            1.0 - 0.88 * ((phase / dur) * std::f32::consts::PI).sin()
        } else {
            1.0
        }
    };
    pulse(t % 3.6, 0.16).min(pulse((t + 0.24) % 10.8, 0.14))
}

fn draw_mini_glow_eye(comp: &NativeCompositor, cx: f32, cy: f32, w: f32, h: f32, col: Rgba) {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let r = (hw.min(hh) * 0.72).max(0.8);
    // 2-pass soft ambient glow + solid core + tiny top specular glint.
    for (pad, ga) in [(3.2_f32, 0.14_f32), (1.4, 0.28)] {
        comp.fill_squircle(
            (cx - hw - pad, cy - hh - pad * 0.85, cx + hw + pad, cy + hh + pad * 0.85),
            (r + pad * 0.6).min(hw + pad).min(hh + pad * 0.85),
            col.fade(ga),
        );
    }
    comp.fill_squircle((cx - hw, cy - hh, cx + hw, cy + hh), r, col.fade(0.96));
    if h >= 3.2 && w >= 3.6 {
        let iw = (w - 2.2).max(1.4);
        let ih = (h * 0.34).clamp(1.0, 2.2);
        let iy = cy - hh + 1.0 + ih * 0.5;
        comp.fill_squircle(
            (cx - iw * 0.5, iy - ih * 0.5, cx + iw * 0.5, iy + ih * 0.5),
            (ih * 0.5).min(iw * 0.5),
            Rgba::new(1.0, 1.0, 1.0, 0.34),
        );
    }
}

/// Mini dark Liquid Glass capsule avatar on the left of the Ask Neuxie input field,
/// matching the idle Dynamic Island's expressive glowing squircle eyes.
fn draw_ask_mascot_avatar(
    comp: &NativeCompositor,
    cx: f32,
    cy: f32,
    ask: &AskUi,
    anim_secs: f32,
    base_accent: Rgba,
) {
    let calm = comp.reduced_motion.get();
    let t = if calm { 0.0 } else { anim_secs };
    let (cw, ch) = (32.0_f32, 24.0_f32);
    let (l, top, r, bot) = (cx - cw * 0.5, cy - ch * 0.5, cx + cw * 0.5, cy + ch * 0.5);

    let eye_col = match ask.status {
        Status::Busy => Rgba::hex(0x818CF8, 1.0),
        Status::Reply(_) => Rgba::hex(0x34D399, 1.0),
        Status::Failed(_) => Rgba::hex(0xFF453A, 1.0),
        Status::Idle => base_accent,
    };

    // Dark Liquid Glass mini capsule + subtle expression-tinted specular rim.
    comp.fill_squircle((l, top, r, bot), ch * 0.5, Rgba::new(0.05, 0.06, 0.09, 0.95));
    comp.stroke_squircle((l, top, r, bot), ch * 0.5, 1.0, eye_col.fade(0.26));
    comp.stroke_squircle(
        (l + 0.5, top + 0.5, r - 0.5, bot - 0.5),
        ch * 0.5 - 0.5,
        0.75,
        colors::GLASS_SPECULAR.with_alpha(0.16),
    );

    let eye_sep = 5.6_f32;
    match ask.status {
        Status::Busy => {
            // Thinking / Translating: violet-blue pulsing eyes glancing upward.
            let pulse = if calm { 1.0 } else { 1.0 + (t * 6.5).sin() * 0.08 };
            let ox = if calm { 0.0 } else { (t * 2.5).sin() * 2.4 };
            let oy = -1.6 + if calm { 0.0 } else { (t * 5.0).cos() * 0.45 };
            for side in [-1.0_f32, 1.0] {
                draw_mini_glow_eye(
                    comp,
                    cx + side * eye_sep + ox,
                    cy + oy,
                    5.4 * pulse,
                    4.4 * pulse,
                    eye_col,
                );
            }
        }
        Status::Reply(_) => {
            // Answer ready: joyful glowing upward arcs (^ ^) with emerald-cyan glow.
            let bounce = if calm { 0.0 } else { -(t * 6.2).sin().abs() * 0.8 };
            let yb = cy + 1.2 + bounce;
            for side in [-1.0_f32, 1.0] {
                let ex = cx + side * eye_sep;
                let mut pts = [(0.0_f32, 0.0_f32); 7];
                for (i, p) in pts.iter_mut().enumerate() {
                    let u = (i as f32 / 6.0) * 2.0 - 1.0;
                    *p = (ex + u * 3.1, yb - (1.0 - u * u) * 2.6);
                }
                comp.stroke_polyline(&pts, 4.4, eye_col.fade(0.20), false);
                comp.stroke_polyline(&pts, 1.9, eye_col.fade(0.96), false);
                comp.stroke_polyline(&pts, 0.8, Rgba::new(1.0, 1.0, 1.0, 0.45), false);
            }
        }
        Status::Failed(_) => {
            // Error: cute asymmetrical surprised red eyes.
            let shiver = if calm { 0.0 } else { (t * 16.0).sin() * 0.35 };
            draw_mini_glow_eye(comp, cx - eye_sep + shiver, cy - 0.2, 6.0, 6.4, eye_col);
            draw_mini_glow_eye(comp, cx + eye_sep + shiver, cy + 0.3, 4.6, 4.4, eye_col);
        }
        Status::Idle => {
            let blink = if calm { 1.0 } else { ask_blink(t) };
            let typing = !ask.input.is_empty();
            let ox = if typing {
                2.5
            } else if calm {
                0.0
            } else {
                (t * 0.8).sin() * 1.1
            };
            let oy = if typing {
                ((ask.input.text().len() as f32) * 0.85).sin() * 0.55
            } else if calm {
                0.0
            } else {
                (t * 2.1).sin() * 0.4
            };
            for side in [-1.0_f32, 1.0] {
                let persp = 1.0 + (ox / 3.0) * side * 0.06;
                let w = 5.6 * persp;
                let h = (5.4 * persp * blink).max(1.2);
                draw_mini_glow_eye(comp, cx + side * eye_sep + ox, cy + oy, w, h, eye_col);
            }
        }
    }
}

fn draw_body(
    comp: &NativeCompositor,
    pill: &PillRect,
    ask: &AskUi,
    input_focused: bool,
    ui: &Ui<'_>,
    anim_secs: f32,
    accent: Rgba,
) -> AskHits {
    let left = pill.left + dl::INSET;
    let right = pill.right() - dl::INSET;
    let mut hits = AskHits::default();

    // Tabs: one capsule track with a selection capsule that slides (spring) between segments.
    let ty = pill.top + 16.0;
    let (ask_w, tr_w, th) = (72.0, 98.0, 28.0);
    hits.ask_tab = HitRect::new(left, ty, left + ask_w, ty + th);
    hits.translate_tab = HitRect::new(left + ask_w, ty, left + ask_w + tr_w, ty + th);
    comp.fill_squircle((left, ty, left + ask_w + tr_w, ty + th), th * 0.5, colors::FILL);
    comp.stroke_squircle((left, ty, left + ask_w + tr_w, ty + th), th * 0.5, 1.0, colors::GLASS_SPECULAR.with_alpha(0.12));
    let t = ui.spring("ask.tab", ask.translate as u8 as f32, MotionPreset::Content);
    let (a, b) = (hits.ask_tab, hits.translate_tab);
    let (sl, sr) = (a.left + (b.left - a.left) * t, a.right + (b.right - a.right) * t);
    comp.fill_squircle((sl + 2.0, ty + 2.0, sr - 2.0, ty + th - 2.0), th * 0.5 - 2.0, colors::FILL_PRESSED);
    comp.stroke_squircle(
        (sl + 2.0, ty + 2.0, sr - 2.0, ty + th - 2.0),
        th * 0.5 - 2.0,
        1.0,
        colors::GLASS_SPECULAR.with_alpha(0.22),
    );
    let reduced = comp.reduced_motion.get();
    for (i, (r, icon, label)) in [(a, Icon::Sparkle, "Ask"), (b, Icon::Globe, "Translate")].into_iter().enumerate() {
        let on = 1.0 - (t - i as f32).abs().min(1.0);
        let h = ui.hover_t(&format!("ask.tab{i}"), r);
        let col = mix(mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY.fade(0.8), h), colors::TEXT_PRIMARY, on);
        let bt = if h > 0.02 && h < 0.98 { h * 0.20 } else { 0.0 };
        let eff = if bt > 0.0 { SymbolEffect::Bounce } else { SymbolEffect::None };
        icons::draw_animated(comp, icon, (r.left + 18.0, ty + th * 0.5), icon_size::INLINE, col, 1.0, eff, bt, reduced);
        comp.text(label, TextStyle::Caption, rect(r.left + 32.0, r.top, r.right - 6.0, r.bottom), col, Align::Leading);
    }
    hits.close = HitRect::new(right - th, ty, right, ty + th);
    let c = hits.close;
    let ch = ui.hover_t("ask.close", c);
    comp.with_layer(press_fx(ui, "ask.close", c), |comp| {
        comp.fill_squircle((c.left, ty, c.right, ty + th), th * 0.5, fill_t(ch));
        if ch > 0.02 {
            comp.stroke_squircle((c.left, ty, c.right, ty + th), th * 0.5, 1.0, colors::GLASS_SPECULAR.with_alpha(0.16 * ch));
        }
        icons::draw(comp, Icon::Close, (right - th * 0.5, ty + th * 0.5), 12.0, colors::TEXT_PRIMARY, 1.0);
    });

    // Input field: capsule FILL (no focus stroke), leading search glyph, text + caret.
    let fy = pill.top + 56.0;
    hits.field = HitRect::new(left, fy, right, fy + dl::ASK_FIELD_H);
    let f = hits.field;
    comp.fill_squircle(
        (f.left, f.top, f.right, f.bottom),
        dl::ASK_FIELD_H * 0.5,
        fill_t(ui.hover_t("ask.field", f).max(input_focused as u8 as f32)),
    );
    let cy = fy + dl::ASK_FIELD_H * 0.5;
    draw_ask_mascot_avatar(comp, f.left + 22.0, cy, ask, anim_secs, accent);
    let (il, ir) = (f.left + 46.0, f.right - 16.0);
    let placeholder = if ask.translate {
        "Type text to translate"
    } else if ask.context.is_some() {
        "Ask about the selected text"
    } else {
        "Ask Neux, or try 12 \u{00D7} 7 or 100 usd to idr"
    };
    let caret_x = comp.measure_text(ask.input.before_caret(), TextStyle::Body, false);
    let scroll = (caret_x - (ir - il - 4.0)).max(0.0);
    unsafe { comp.d2d_ctx.PushAxisAlignedClip(&rect(il, f.top, ir, f.bottom), D2D1_ANTIALIAS_MODE_ALIASED) };
    let (txt, col) = if ask.input.is_empty() {
        (placeholder, colors::TEXT_TERTIARY)
    } else {
        (ask.input.text(), colors::TEXT_PRIMARY)
    };
    comp.text(txt, TextStyle::Body, rect(il - scroll, f.top, il - scroll + 4096.0, f.bottom), col, Align::Leading);
    if input_focused {
        let x = il - scroll + caret_x;
        comp.fill_squircle((x, f.top + 8.0, x + 1.5, f.bottom - 8.0), 0.75, colors::CARET);
    }
    unsafe { comp.d2d_ctx.PopAxisAlignedClip() };

    // Sub row: language chips (translate) or context line (ask).
    let sy = fy + dl::ASK_FIELD_H + 10.0;
    let has_sub = ask.translate || ask.context.is_some();
    let area_right = right - al::SCROLL_W - 6.0;
    let col_w = (area_right - left - al::COL_GAP) / 2.0;
    if ask.translate {
        let chip_w = col_w.min(150.0);
        hits.from_chip = HitRect::new(left, sy, left + chip_w, sy + dl::ASK_CHIP_H);
        let c2 = left + col_w + al::COL_GAP;
        hits.to_chip = HitRect::new(c2, sy, c2 + chip_w, sy + dl::ASK_CHIP_H);
        for (i, (r, name)) in [(hits.from_chip, translate::lang_name(&ask.from)), (hits.to_chip, translate::lang_name(&ask.to))]
            .into_iter()
            .enumerate()
        {
            let key = if i == 0 { "ask.from" } else { "ask.to" };
            let h = ui.hover_t(key, r);
            comp.with_layer(press_fx(ui, key, r), |comp| {
                comp.fill_squircle((r.left, r.top, r.right, r.bottom), dl::ASK_CHIP_H * 0.5, fill_t(h));
                if h > 0.02 {
                    comp.stroke_squircle((r.left, r.top, r.right, r.bottom), dl::ASK_CHIP_H * 0.5, 1.0, colors::GLASS_SPECULAR.with_alpha(0.16 * h));
                }
                icons::draw(comp, Icon::Globe, (r.left + 16.0, r.top + dl::ASK_CHIP_H * 0.5), icon_size::INLINE, colors::TEXT_SECONDARY, 1.0);
                comp.text(name, TextStyle::Caption, rect(r.left + 30.0, r.top, r.right - 10.0, r.bottom), colors::TEXT_PRIMARY, Align::Leading);
            });
        }
        icons::chevron(comp, (left + col_w + al::COL_GAP * 0.5, sy + dl::ASK_CHIP_H * 0.5), 12.0, icons::Dir::Right, colors::TEXT_SECONDARY, 1.0);
    } else if let Some(c) = &ask.context {
        icons::draw(comp, Icon::Scan, (left + 7.0, sy + dl::ASK_CHIP_H * 0.5), icon_size::INLINE, colors::TEXT_TERTIARY, 1.0);
        comp.text(
            &format!("Context: {}", truncate_chars(c, al::CONTEXT_PREVIEW_CHARS)),
            TextStyle::Caption,
            rect(left + 22.0, sy, right, sy + dl::ASK_CHIP_H),
            colors::TEXT_TERTIARY,
            Align::Leading,
        );
    }

    // Result area (scrollable, wrapped).
    let body_top = pill.top + al::BODY_TOP + if has_sub { 30.0 } else { 0.0 };
    let body_bottom = pill.bottom() - al::BODY_BOTTOM_PAD;
    let visible = (((body_bottom - body_top) / al::LINE_H).floor() as usize).max(1);
    let (body, tone) = ask.body();
    let indent = if ask.translate { 0.0 } else { 24.0 };

    let mut cols: Vec<(f32, f32, Vec<(String, Tone)>)> = Vec::new();
    if ask.translate {
        let src = ask.wrapped(comp, ask.input.text(), col_w);
        cols.push((left, left + col_w, src.into_iter().map(|l| (l, Tone::Muted)).collect()));
        let res = ask.wrapped(comp, &body, col_w).into_iter().map(|l| (l, tone)).collect();
        cols.push((left + col_w + al::COL_GAP, area_right, res));
        let sx = left + col_w + al::COL_GAP * 0.5;
        comp.fill_squircle((sx - 0.5, body_top, sx + 0.5, body_bottom), 0.0, colors::SEPARATOR);
    } else {
        let mut lines: Vec<(String, Tone)> = Vec::new();
        if matches!(ask.status, Status::Reply(_)) && !ask.last_q.is_empty() && tone == Tone::Normal {
            lines.push((truncate_chars(&ask.last_q, 60), Tone::Muted));
        }
        lines.extend(ask.wrapped(comp, &body, area_right - left - indent).into_iter().map(|l| (l, tone)));
        cols.push((left, area_right, lines));
        // Leading glyph of the answer block.
        let (icon, col) = match (&ask.status, tone) {
            (_, Tone::Error) => (Icon::Close, colors::RED),
            (Status::Reply(_), _) => (Icon::Sparkle, colors::TEXT_SECONDARY),
            _ => (Icon::Sparkle, colors::TEXT_TERTIARY),
        };
        icons::draw(comp, icon, (left + 7.0, body_top + al::LINE_H * 0.5), icon_size::INLINE, col, 1.0);
    }

    let longest = cols.iter().map(|c| c.2.len()).max().unwrap_or(0);
    let max_scroll = longest.saturating_sub(visible);
    ask.max_scroll.set(max_scroll);
    let scroll = ask.scroll.min(max_scroll);
    for (x0, x1, lines) in &cols {
        for (i, (line, t)) in lines.iter().skip(scroll).take(visible).enumerate() {
            let y = body_top + i as f32 * al::LINE_H;
            comp.text(line, TextStyle::Body, rect(*x0 + indent, y, *x1, y + al::LINE_H), t.color(), Align::Leading);
        }
    }
    if max_scroll > 0 {
        let track_h = body_bottom - body_top;
        let thumb_h = (track_h * visible as f32 / longest as f32).max(16.0);
        let thumb_t = body_top + (track_h - thumb_h) * scroll as f32 / max_scroll as f32;
        let x = right - al::SCROLL_W;
        comp.fill_squircle((x, thumb_t, x + al::SCROLL_W, thumb_t + thumb_h), al::SCROLL_W * 0.5, colors::FILL_PRESSED);
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ui() -> AskUi {
        AskUi::new(None, "auto", "en")
    }

    fn type_str(a: &mut AskUi, s: &str) -> Vec<AskEffect> {
        s.encode_utf16().map(|u| a.on_char(u)).collect()
    }

    #[test]
    fn math_answers_inline_and_copies() {
        let mut a = ui();
        type_str(&mut a, "12 * 7");
        assert!(matches!(a.submit(), AskEffect::Copy(s) if s == "84"));
        assert_eq!(a.status, Status::Reply("84".into()));
    }

    #[test]
    fn currency_auto_sends_on_equals() {
        let mut a = ui();
        let fx = type_str(&mut a, "100 usd to idr =");
        match fx.last() {
            Some(AskEffect::Send(_, Job::Currency { amount, from, to })) => {
                assert_eq!((*amount, from.as_str(), to.as_str()), (100.0, "USD", "IDR"));
            }
            other => panic!("expected currency job, got {other:?}"),
        }
        assert_eq!(a.status, Status::Busy);
        assert!(matches!(a.submit(), AskEffect::None), "busy ignores Enter");
    }

    #[test]
    fn chat_clears_input_keeps_history_and_ignores_stale_replies() {
        let mut a = ui();
        type_str(&mut a, "hello there");
        let id = match a.submit() {
            AskEffect::Send(id, Job::Chat { prompt, history }) => {
                assert_eq!(prompt, "hello there");
                assert!(history.is_empty());
                id
            }
            other => panic!("{other:?}"),
        };
        assert!(a.input.is_empty());
        assert!(!a.apply_reply(id + 99, Ok("x".into())));
        assert!(a.apply_reply(id, Ok("hi!".into())));
        type_str(&mut a, "again");
        match a.submit() {
            AskEffect::Send(_, Job::Chat { history, .. }) => assert_eq!(history.len(), 2),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn context_with_empty_input_explains() {
        let mut a = AskUi::new(Some("some ocr text".into()), "auto", "en");
        match a.submit() {
            AskEffect::Send(_, Job::Chat { prompt, .. }) => {
                assert!(prompt.contains("some ocr text") && prompt.ends_with("Explain this text."));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(ui().submit(), AskEffect::None));
    }

    #[test]
    fn tab_toggles_translate_and_ctrl_arrows_pick_languages() {
        let mut a = ui();
        a.on_key(key::TAB, false);
        assert!(a.translate);
        assert!(matches!(a.on_key(key::RIGHT, true), AskEffect::SaveLangs(_, to) if to == "id"));
        assert!(matches!(a.on_key(key::DOWN, true), AskEffect::SaveLangs(from, _) if from == "en"));
        type_str(&mut a, "halo");
        assert!(matches!(a.submit(), AskEffect::Send(_, Job::Translate { .. })));
    }

    #[test]
    fn esc_closes_and_failed_reply_shows_error() {
        let mut a = ui();
        assert!(matches!(a.on_key(0x1B, false), AskEffect::Close));
        type_str(&mut a, "hi");
        let AskEffect::Send(id, _) = a.submit() else { panic!() };
        assert!(a.apply_reply(id, Err("boom".into())));
        assert_eq!(a.status, Status::Failed("boom".into()));
    }

    #[test]
    fn streaming_chunks_show_partial_and_ignore_stale_ids() {
        let mut a = ui();
        type_str(&mut a, "hello");
        let AskEffect::Send(id, _) = a.submit() else { panic!() };
        assert_eq!(a.body().0, "Thinking\u{2026}");
        assert!(!a.apply_chunk(id + 99, "stale"));
        assert_eq!(a.body().0, "Thinking\u{2026}");
        assert!(a.apply_chunk(id, "Hel"));
        assert!(a.apply_chunk(id, "lo"));
        assert_eq!(a.body().0, "Hello");
        assert_eq!(a.status, Status::Busy);
        assert!(a.apply_reply(id, Ok("Hello!".into())));
        assert_eq!(a.status, Status::Reply("Hello!".into()));
        assert_eq!(a.body().0, "Hello!");
        assert!(!a.apply_chunk(id, "late"));
        assert_eq!(a.body().0, "Hello!");

        // History stores the final reply, not the partial text.
        type_str(&mut a, "again");
        match a.submit() {
            AskEffect::Send(_, Job::Chat { history, .. }) => {
                assert_eq!(history.len(), 2);
                assert_eq!(history[1], (false, "Hello!".to_string()));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn streaming_error_clears_partial_and_new_request_resets_it() {
        let mut a = ui();
        type_str(&mut a, "hi");
        let AskEffect::Send(id, _) = a.submit() else { panic!() };
        assert!(a.apply_chunk(id, "partial"));
        assert!(a.apply_reply(id, Err("boom".into())));
        assert_eq!(a.status, Status::Failed("boom".into()));
        assert_eq!(a.body().0, "boom");

        type_str(&mut a, "next");
        let AskEffect::Send(id2, _) = a.submit() else { panic!() };
        assert_ne!(id, id2);
        assert_eq!(a.body().0, "Thinking\u{2026}");
        assert!(!a.apply_chunk(id, "old request"));
        assert_eq!(a.body().0, "Thinking\u{2026}");
    }
}
