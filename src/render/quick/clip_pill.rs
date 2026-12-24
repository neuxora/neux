//! Smart clipboard suggestion pill: compact peek-sized pill with an icon, the answer text and one
//! action chip (Copy / Open / Add). Lifetime and click handling live here; `main.rs` wires it in.

use std::time::{Duration, Instant};

use crate::render::compositor::{Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::Motion;
use crate::render::tokens::{colors, compact_layout as cl, icon_size, Rgba, TextStyle};
use crate::render::ui_compact::{control_button, put};
use crate::render::ui_expanded::{truncate_chars, HitRect};
use crate::services::smart_clip::ClipSuggestion;

/// How long the pill stays (hover keeps it open).
pub const SHOW_SECS: u64 = 4;

/// What clicking the chip does; `main.rs` performs it (shell calls run after the `APP` borrow).
#[derive(Debug, Clone, PartialEq)]
pub enum ClipAction {
    Copy(String),
    Open(String),
    AddTodo(String),
}

pub struct ClipPill {
    pub id: u64,
    pub sugg: ClipSuggestion,
    /// Display text; `None` while a currency rate is loading.
    pub answer: Option<String>,
    pub since: Instant,
    pub chip: HitRect,
}

impl ClipPill {
    pub fn new(id: u64, sugg: ClipSuggestion) -> Self {
        let answer = sugg.answer();
        Self { id, sugg, answer, since: Instant::now(), chip: HitRect::default() }
    }

    pub fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.since) >= Duration::from_secs(SHOW_SECS)
    }

    /// Chip press -> action (`None` outside the chip, or while the answer is still loading).
    pub fn click(&self, x: f32, y: f32) -> Option<ClipAction> {
        if !self.chip.contains(x, y) {
            return None;
        }
        let answer = self.answer.as_ref()?;
        Some(match &self.sugg {
            // Number only: a copied "1,600,000 IDR" would classify as a new currency amount.
            ClipSuggestion::Currency { .. } => {
                let tail = answer.rsplit_once("= ").map_or(answer.as_str(), |(_, r)| r);
                ClipAction::Copy(tail.split_whitespace().next().unwrap_or(tail).to_string())
            }
            ClipSuggestion::Math { result, .. } => ClipAction::Copy(crate::services::ask::fmt_number(*result)),
            ClipSuggestion::Url(u) => ClipAction::Open(u.clone()),
            ClipSuggestion::Todo(t) => ClipAction::AddTodo(t.clone()),
        })
    }
}

/// URLs without a scheme (`www.x.com`) need one for ShellExecute.
pub fn open_target(url: &str) -> String {
    if url.to_ascii_lowercase().starts_with("http") {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

fn look(s: &ClipSuggestion) -> (Icon, Rgba) {
    match s {
        ClipSuggestion::Currency { .. } | ClipSuggestion::Math { .. } => (Icon::Sparkle, colors::BLUE),
        ClipSuggestion::Url(_) => (Icon::Search, colors::CYAN),
        ClipSuggestion::Todo(_) => (Icon::Calendar, colors::ORANGE),
    }
}

/// What the button does with the answer: copy, open or add.
fn chip_icon(s: &ClipSuggestion) -> Icon {
    match s {
        ClipSuggestion::Currency { .. } | ClipSuggestion::Math { .. } => Icon::Copy,
        ClipSuggestion::Url(_) => Icon::External,
        ClipSuggestion::Todo(_) => Icon::Add,
    }
}

pub fn draw(
    comp: &NativeCompositor,
    motion: &mut Motion,
    pill: &PillRect,
    p: &mut ClipPill,
    hover: Option<(f32, f32)>,
    alpha: f32,
) {
    let cy = pill.top + pill.height * 0.5;
    let left = pill.left + cl::INSET + 4.0;
    let right = pill.right() - cl::INSET - 4.0;

    let (icon, accent) = look(&p.sugg);
    let tile = 28.0;
    comp.fill_squircle((left, cy - tile * 0.5, left + tile, cy + tile * 0.5), tile * 0.5, accent.fade(0.20 * alpha));
    let elapsed = p.since.elapsed().as_secs_f32();
    icons::draw_animated(
        comp,
        icon,
        (left + tile * 0.5, cy),
        icon_size::COMPACT,
        accent,
        alpha,
        crate::render::icon_anim::SymbolEffect::Bounce,
        elapsed,
        comp.reduced_motion.get(),
    );

    let b = cl::BTN;
    let chip = HitRect::new(right - b, cy - b * 0.5, right, cy + b * 0.5);
    let ready = p.answer.is_some();
    control_button(comp, motion, "clip.chip", chip, chip_icon(&p.sugg), elapsed - 0.15, hover, if ready { alpha } else { alpha * 0.4 }, Some(accent));
    p.chip = chip;

    let text_l = left + tile + cl::GAP + 2.0;
    let text_r = chip.left - cl::GAP;
    let (text, color) = match &p.sugg {
        ClipSuggestion::Currency { amount, from, to } if p.answer.is_none() => (
            format!("{} {from} \u{2192} {to}\u{2026}", crate::services::ask::fmt_number(*amount)),
            colors::TEXT_SECONDARY,
        ),
        _ => (p.answer.clone().unwrap_or_default(), colors::TEXT_PRIMARY),
    };
    let max_chars = (((text_r - text_l) / 6.6) as usize).max(8);
    put(comp, &truncate_chars(&text, max_chars), TextStyle::Body, (text_l, text_r), cy, color, alpha, Align::Leading, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pill(s: ClipSuggestion) -> ClipPill {
        let mut p = ClipPill::new(1, s);
        p.chip = HitRect::new(0.0, 0.0, 10.0, 10.0);
        p
    }

    #[test]
    fn click_maps_to_actions() {
        let m = pill(ClipSuggestion::Math { expr: "2+2".into(), result: 4.0 });
        assert_eq!(m.click(5.0, 5.0), Some(ClipAction::Copy("4".into())));
        assert_eq!(m.click(50.0, 5.0), None);
        let u = pill(ClipSuggestion::Url("www.a.com".into()));
        assert_eq!(u.click(5.0, 5.0), Some(ClipAction::Open("www.a.com".into())));
        let t = pill(ClipSuggestion::Todo("Call @14:30".into()));
        assert_eq!(t.click(5.0, 5.0), Some(ClipAction::AddTodo("Call @14:30".into())));
    }

    #[test]
    fn currency_waits_for_rate_then_copies_result() {
        let mut c = pill(ClipSuggestion::Currency { amount: 100.0, from: "USD".into(), to: "IDR".into() });
        assert_eq!(c.click(5.0, 5.0), None);
        c.answer = Some("100 USD = 1,600,000 IDR".into());
        assert_eq!(c.click(5.0, 5.0), Some(ClipAction::Copy("1,600,000".into())));
    }

    #[test]
    fn expiry_and_url_scheme() {
        let p = pill(ClipSuggestion::Url("x.com".into()));
        assert!(!p.expired(p.since));
        assert!(p.expired(p.since + Duration::from_secs(SHOW_SECS)));
        assert_eq!(open_target("www.a.com"), "https://www.a.com");
        assert_eq!(open_target("http://a.com"), "http://a.com");
    }
}
