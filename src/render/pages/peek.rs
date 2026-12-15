//! Reminder peek pill (task start/end, water): title + subtitle + snooze / action buttons.

use crate::render::compositor::{NativeCompositor, PillRect};
use crate::render::pages::{Peek, PeekAction, PeekSource};
use crate::render::tokens::{colors, peek_layout as kl};
use crate::render::ui_expanded::{draw_label, draw_pill_button, truncate_chars, HitRect};
use crate::services::todo::ReminderKind;

use crate::render::pages::common::fill_circle;

/// Header text for a reminder (spec strings "Task Time!" / "Time's Up!").
pub fn header_for(source: PeekSource) -> &'static str {
    match source {
        PeekSource::Task(_, ReminderKind::Start) => "Task Time!",
        PeekSource::Task(_, ReminderKind::End) => "Time's Up!",
        PeekSource::Water => "Time to hydrate",
    }
}

/// Draw the peek and return its button hit targets (logical px).
pub unsafe fn draw(
    comp: &NativeCompositor,
    pill: &PillRect,
    peek: &Peek,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> Vec<(PeekAction, HitRect)> {
    let pad = 18.0;
    let accent = match peek.source {
        PeekSource::Water => colors::WATER_FILL,
        PeekSource::Task(_, ReminderKind::End) => colors::ACCENT_AMBER,
        PeekSource::Task(..) => colors::ACCENT_BLUE,
    };
    fill_circle(comp, pill.left + pad + 4.0, pill.top + 19.0, 4.0, accent, alpha);
    draw_label(
        comp,
        &truncate_chars(&peek.title, kl::TITLE_MAX_CHARS),
        &comp.formats.expanded_title,
        HitRect::new(pill.left + pad + 16.0, pill.top + 8.0, pill.right() - pad, pill.top + 30.0),
        colors::TEXT_PRIMARY,
        alpha,
    );

    let buttons = peek.buttons();
    let by = pill.top + 34.0;
    let total_w = buttons.len() as f32 * kl::BTN_W + (buttons.len() as f32 - 1.0) * kl::BTN_GAP;
    let mut x = pill.right() - pad - total_w;
    draw_label(
        comp,
        &peek.subtitle,
        &comp.formats.caption,
        HitRect::new(pill.left + pad + 16.0, by, x - 8.0, by + kl::BTN_H),
        colors::TEXT_SECONDARY,
        alpha,
    );
    let mut hits = Vec::with_capacity(buttons.len());
    for (label, action) in buttons {
        let r = HitRect::new(x, by, x + kl::BTN_W, by + kl::BTN_H);
        draw_pill_button(comp, r, label, hover, alpha, action == PeekAction::Drink);
        hits.push((action, r));
        x += kl::BTN_W + kl::BTN_GAP;
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_and_buttons() {
        assert_eq!(header_for(PeekSource::Task(1, ReminderKind::Start)), "Task Time!");
        assert_eq!(header_for(PeekSource::Task(1, ReminderKind::End)), "Time's Up!");
        let p = Peek {
            source: PeekSource::Task(1, ReminderKind::Start),
            title: "t".into(),
            subtitle: String::new(),
            shown_at: None,
        };
        let snoozes: Vec<u32> = p
            .buttons()
            .iter()
            .filter_map(|(_, a)| if let PeekAction::Snooze(m) = a { Some(*m) } else { None })
            .collect();
        assert_eq!(snoozes, [5, 10, 15]);
    }
}
