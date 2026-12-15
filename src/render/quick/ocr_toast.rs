//! Smart OCR toast: compact pill with the recognized text preview and an
//! "Ask about this text" button that hands the text into Ask Xarr.

use std::time::{Duration, Instant};

use crate::platform::ocr::SmartOcrResult;
use crate::render::compositor::{NativeCompositor, PillRect};
use crate::render::tokens::{ask_layout as al, colors};
use crate::render::ui_expanded::{draw_label, draw_pill_button, truncate_chars, HitRect};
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

pub unsafe fn draw(
    comp: &NativeCompositor,
    pill: &PillRect,
    toast: &OcrToast,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> ToastHits {
    let left = pill.left + al::PAD;
    let right = pill.right() - al::PAD;
    let fmt = &comp.formats;
    let mut hits = ToastHits::default();

    let (header, body, tone) = match &toast.kind {
        ToastKind::Capturing => ("Smart OCR".to_string(), "Select an area of the screen to capture\u{2026}".to_string(), colors::TEXT_SECONDARY),
        ToastKind::Done { text } => (
            format!("Copied {} characters", text.chars().count()),
            preview(text, al::OCR_PREVIEW_MAX_CHARS),
            colors::TEXT_PRIMARY,
        ),
        ToastKind::Failed(e) => ("Smart OCR".to_string(), e.clone(), colors::ACCENT_ROSE),
    };

    draw_label(comp, &header, &fmt.caption, HitRect::new(left, pill.top + 8.0, right, pill.top + 24.0), colors::TEXT_MUTED, alpha);

    let measure = |s: &str| comp.text_width(s, &fmt.expanded_subtitle);
    let mut lines = wrap_lines(&body, right - left, &measure);
    if lines.len() > 2 {
        lines.truncate(2);
        if let Some(last) = lines.last_mut() {
            *last = format!("{}\u{2026}", last.trim_end_matches('\u{2026}'));
        }
    }
    for (i, l) in lines.iter().enumerate() {
        let y = pill.top + 26.0 + i as f32 * al::LINE_H;
        draw_label(comp, l, &fmt.expanded_subtitle, HitRect::new(left, y, right, y + al::LINE_H), tone, alpha);
    }

    let by = pill.bottom() - 34.0;
    let dismiss = HitRect::new(right - 72.0, by, right, by + 24.0);
    draw_pill_button(comp, dismiss, "Dismiss", hover, alpha, false);
    hits.dismiss = dismiss;
    if matches!(toast.kind, ToastKind::Done { .. }) {
        let ask = HitRect::new(left, by, left + 156.0, by + 24.0);
        draw_pill_button(comp, ask, "Ask about this text", hover, alpha, true);
        hits.ask = ask;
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
