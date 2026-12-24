//! Smart OCR toast: compact pill with the recognized text preview and an
//! "Ask about this text" button that hands the text into Ask Neux.

use std::time::{Duration, Instant};

use crate::platform::ocr::SmartOcrResult;
use crate::render::compositor::{rect, Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::Motion;
use crate::render::tokens::{ask_layout as al, colors, compact_layout as cl, icon_size, Rgba, TextStyle};
use crate::render::ui_compact::control_button;
use crate::render::ui_expanded::{truncate_chars, HitRect};
use crate::services::ask::wrap_lines;

#[derive(Debug, Clone, PartialEq)]
pub enum ToastKind {
    /// `ms-screenclip:` launched, waiting for the capture.
    Capturing,
    Done { text: String },
    Failed(String),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ToastHits {
    pub ask: HitRect,
    pub dismiss: HitRect,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToastAction {
    None,
    Ask(String),
    Dismiss,
}

pub struct OcrToast {
    pub kind: ToastKind,
    pub since: Instant,
    pub hits: ToastHits,
}

/// Single-line preview: whitespace collapsed, cut to `max` chars with an ellipsis.
pub fn preview(text: &str, max: usize) -> String {
    truncate_chars(text, max)
}

impl OcrToast {
    pub fn new(kind: ToastKind) -> Self {
        Self { kind, since: Instant::now(), hits: ToastHits::default() }
    }

    pub fn from_result(r: &SmartOcrResult) -> Self {
        let kind = if r.ok && !r.text.trim().is_empty() {
            ToastKind::Done { text: r.text.clone() }
        } else {
            ToastKind::Failed(r.error.clone().unwrap_or_else(|| "No text recognized.".to_string()))
        };
        Self::new(kind)
    }

    /// Auto-dismiss: results linger longer than failures; the capture hint waits for the result.
    pub fn expired(&self, now: Instant) -> bool {
        let secs = match self.kind {
            ToastKind::Capturing => return false,
            ToastKind::Done { .. } => al::OCR_TOAST_OK_SECS,
            ToastKind::Failed(_) => al::OCR_TOAST_ERR_SECS,
        };
        now.duration_since(self.since) >= Duration::from_secs(secs)
    }

    pub fn click(&self, x: f32, y: f32) -> ToastAction {
        match &self.kind {
            ToastKind::Done { text } if self.hits.ask.contains(x, y) => ToastAction::Ask(text.clone()),
            _ if self.hits.dismiss.contains(x, y) => ToastAction::Dismiss,
            _ => ToastAction::None,
        }
    }
}

/// Leading icon + accent of a toast state.
fn look(kind: &ToastKind) -> (Icon, Rgba) {
    match kind {
        ToastKind::Capturing => (Icon::Scan, colors::BLUE),
        ToastKind::Done { .. } => (Icon::Check, colors::GREEN),
        ToastKind::Failed(_) => (Icon::Close, colors::RED),
    }
}

/// Wrapped body lines, at most two, the last ellipsized when cut.
fn body_lines(comp: &NativeCompositor, body: &str, width: f32) -> Vec<String> {
    let measure = |s: &str| comp.measure_text(s, TextStyle::Body, false);
    let mut lines = wrap_lines(body, width, &measure);
    if lines.len() > 2 {
        lines.truncate(2);
        if let Some(last) = lines.last_mut() {
            *last = format!("{}\u{2026}", last.trim_end_matches('\u{2026}'));
        }
    }
    lines
}

pub fn draw(
    comp: &NativeCompositor,
    motion: &mut Motion,
    pill: &PillRect,
    toast: &OcrToast,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> ToastHits {
    let cy = pill.top + pill.height * 0.5;
    let left = pill.left + al::PAD;
    let right = pill.right() - al::PAD;
    let mut hits = ToastHits::default();

    let (mut header, body, tone) = match &toast.kind {
        ToastKind::Capturing => ("Smart OCR".to_string(), "Select an area of the screen to capture\u{2026}".to_string(), colors::TEXT_SECONDARY),
        ToastKind::Done { text } => (
            format!("Copied {} characters", text.chars().count()),
            preview(text, al::OCR_PREVIEW_MAX_CHARS),
            colors::TEXT_PRIMARY,
        ),
        ToastKind::Failed(e) => ("Smart OCR".to_string(), e.clone(), colors::TEXT_SECONDARY),
    };

    // Leading tinted tile.
    let (icon, accent) = look(&toast.kind);
    let tile = 32.0;
    comp.fill_squircle((left, cy - tile * 0.5, left + tile, cy + tile * 0.5), tile * 0.5, accent.fade(0.20 * alpha));
    let elapsed = toast.since.elapsed().as_secs_f32();
    let eff = match toast.kind {
        ToastKind::Capturing => crate::render::icon_anim::SymbolEffect::VariableWave,
        ToastKind::Done { .. } => crate::render::icon_anim::SymbolEffect::DrawOn((elapsed / 0.35).clamp(0.0, 1.0)),
        ToastKind::Failed(_) => crate::render::icon_anim::SymbolEffect::Wiggle,
    };
    icons::draw_animated(
        comp,
        icon,
        (left + tile * 0.5, cy),
        icon_size::COMPACT,
        accent,
        alpha,
        eff,
        elapsed,
        comp.reduced_motion.get(),
    );

    // Round controls on the right: [Ask] [x].
    let b = cl::BTN;
    let dismiss = HitRect::new(right - b, cy - b * 0.5, right, cy + b * 0.5);
    control_button(comp, motion, "ocr.dismiss", dismiss, Icon::Close, elapsed - 0.22, hover, alpha, None);
    hits.dismiss = dismiss;
    let mut ctrl_l = dismiss.left;
    if matches!(toast.kind, ToastKind::Done { .. }) {
        let ask = HitRect::new(dismiss.left - cl::BTN_GAP - b, cy - b * 0.5, dismiss.left - cl::BTN_GAP, cy + b * 0.5);
        control_button(comp, motion, "ocr.ask", ask, Icon::Sparkle, elapsed - 0.15, hover, alpha, Some(colors::BLUE));
        if hover.is_some_and(|(x, y)| ask.contains(x, y)) {
            header = "Ask about this text".into();
        }
        hits.ask = ask;
        ctrl_l = ask.left;
    }

    // Header + up to two body lines between the tile and the controls.
    let text_l = left + tile + cl::GAP + 2.0;
    let text_r = ctrl_l - cl::GAP;
    let lines = body_lines(comp, &body, (text_r - text_l).max(40.0));
    let block_h = 14.0 + lines.len() as f32 * al::LINE_H;
    let top = cy - block_h * 0.5;
    comp.text(&header, TextStyle::Caption, rect(text_l, top, text_r, top + 14.0), colors::TEXT_TERTIARY.fade(alpha), Align::Leading);
    for (i, l) in lines.iter().enumerate() {
        let y = top + 14.0 + i as f32 * al::LINE_H;
        comp.text(l, TextStyle::Body, rect(text_l, y, text_r, y + al::LINE_H), tone.fade(alpha), Align::Leading);
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_collapses_and_truncates() {
        assert_eq!(preview("a\n  b\tc", 20), "a b c");
        let p = preview(&"word ".repeat(40), 90);
        assert_eq!(p.chars().count(), 90);
        assert!(p.ends_with('\u{2026}'));
    }

    fn result(ok: bool, text: &str) -> SmartOcrResult {
        SmartOcrResult {
            text: text.into(),
            ok,
            copied_to_clipboard: ok,
            char_count: text.chars().count(),
            error: (!ok).then(|| "No text recognized in captured region.".to_string()),
        }
    }

    #[test]
    fn toast_kind_from_result() {
        assert!(matches!(OcrToast::from_result(&result(true, "hi")).kind, ToastKind::Done { .. }));
        assert!(matches!(OcrToast::from_result(&result(false, "")).kind, ToastKind::Failed(_)));
    }

    #[test]
    fn expiry_and_clicks() {
        let mut t = OcrToast::from_result(&result(true, "hello"));
        t.hits.ask = HitRect::new(0.0, 0.0, 10.0, 10.0);
        t.hits.dismiss = HitRect::new(20.0, 0.0, 30.0, 10.0);
        assert_eq!(t.click(5.0, 5.0), ToastAction::Ask("hello".into()));
        assert_eq!(t.click(25.0, 5.0), ToastAction::Dismiss);
        assert_eq!(t.click(50.0, 5.0), ToastAction::None);
        assert!(!t.expired(t.since));
        assert!(t.expired(t.since + Duration::from_secs(al::OCR_TOAST_OK_SECS)));
        assert!(!OcrToast::new(ToastKind::Capturing).expired(Instant::now() + Duration::from_secs(999)));
    }
}
