//! Reminder peek pill (task start/end, water): leading icon tile, title + subtitle, round controls
//! (hover fill springs, press scale 0.90). Same visual language as the compact island.

use crate::render::compositor::{rect, Align, NativeCompositor, PillRect};
use crate::render::motion::Motion;
use crate::render::pages::{Peek, PeekAction, PeekSource};
use crate::render::icons::{self, Icon, SymbolEffect};
use crate::render::tokens::{colors, compact_layout as cl, icon_size, peek_layout as kl, Rgba, TextStyle};
use crate::render::ui_compact::{control_button, Face};
use crate::render::ui_expanded::HitRect;
use crate::services::todo::ReminderKind;

/// Header text for a reminder (spec strings "Task Time!" / "Time's Up!").
pub fn header_for(source: PeekSource) -> &'static str {
    match source {
        PeekSource::Task(_, ReminderKind::Start) => "Task Time!",
        PeekSource::Task(_, ReminderKind::End) => "Time's Up!",
        PeekSource::Water => "Time to hydrate",
        PeekSource::Focus | PeekSource::FocusSummary => "Focus",
        PeekSource::Meeting => "Meeting",
    }
}

/// `(leading icon, accent)` of a reminder.
fn look(source: PeekSource) -> (Icon, Rgba) {
    match source {
        PeekSource::Water => (Icon::WaterDrop, colors::WATER_FILL),
        PeekSource::Focus | PeekSource::FocusSummary => (Icon::Timer, colors::PURPLE),
        PeekSource::Meeting => (Icon::Calendar, colors::BLUE),
        PeekSource::Task(_, ReminderKind::End) => (Icon::Bell, colors::ORANGE),
        PeekSource::Task(..) => (Icon::Bell, colors::BLUE),
    }
}

/// Draw the peek and return its button hit targets (logical px).
pub fn draw(
    comp: &NativeCompositor,
    motion: &mut Motion,
    pill: &PillRect,
    peek: &Peek,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> Vec<(PeekAction, HitRect)> {
    let cy = pill.top + pill.height * 0.5;
    let left = pill.left + cl::INSET;
    let right = pill.right() - cl::INSET;
    let (icon, accent) = look(peek.source);

    // Leading tile: tinted circle whose glyph moves once as the peek arrives.
    let tile = 28.0;
    let elapsed = peek.shown_at.map(|s| s.elapsed().as_secs_f32()).unwrap_or(0.0);
    let effect = match peek.source {
        _ if elapsed > 1.0 => SymbolEffect::None,
        PeekSource::Task(..) | PeekSource::Focus | PeekSource::FocusSummary => SymbolEffect::Wiggle,
        PeekSource::Water | PeekSource::Meeting => SymbolEffect::Bounce,
    };
    comp.fill_squircle((left, cy - tile * 0.5, left + tile, cy + tile * 0.5), tile * 0.5, accent.fade(0.20 * alpha));
    icons::draw_animated(
        comp,
        icon,
        (left + tile * 0.5, cy),
        icon_size::COMPACT,
        accent,
        alpha,
        effect,
        elapsed,
        comp.reduced_motion.get(),
    );

    // Round controls, right aligned.
    let buttons = peek.buttons();
    let n = buttons.len() as f32;
    let total = n * cl::BTN + (n - 1.0).max(0.0) * cl::BTN_GAP;
    let mut x = right - total;
    let text_l = left + tile + cl::GAP;
    let text_r = x - cl::GAP;

    let title: String = peek.title.chars().take(kl::TITLE_MAX_CHARS).collect();
    comp.text(&title, TextStyle::Compact, rect(text_l, cy - 17.0, text_r, cy), colors::TEXT_PRIMARY.fade(alpha), Align::Leading);
    comp.text(&peek.subtitle, TextStyle::Caption, rect(text_l, cy, text_r, cy + 16.0), colors::TEXT_SECONDARY.fade(alpha), Align::Leading);

    let mut hits = Vec::with_capacity(buttons.len());
    for (i, (label, action)) in buttons.into_iter().enumerate() {
        let r = HitRect::new(x, cy - cl::BTN * 0.5, x + cl::BTN, cy + cl::BTN * 0.5);
        let (face, primary) = match action {
            PeekAction::Snooze(_) => (Face::Text(label), None),
            PeekAction::StartFocus | PeekAction::Join | PeekAction::Show => (Face::Text(label), Some(accent)),
            PeekAction::Dismiss => (Face::Icon(Icon::Check), None),
            PeekAction::Drink => (Face::Icon(Icon::WaterDrop), Some(accent)),
        };
        control_button(comp, motion, &format!("peek.b{i}"), r, face, hover, alpha, primary);
        hits.push((action, r));
        x += cl::BTN + cl::BTN_GAP;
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
            url: None,
        };
        let snoozes: Vec<u32> = p
            .buttons()
            .iter()
            .filter_map(|(_, a)| if let PeekAction::Snooze(m) = a { Some(*m) } else { None })
            .collect();
        assert_eq!(snoozes, [5, 10, 15]);
    }

    #[test]
    fn every_source_has_a_leading_icon() {
        assert_eq!(look(PeekSource::Water).0, Icon::WaterDrop);
        assert_eq!(look(PeekSource::Task(1, ReminderKind::End)).0, Icon::Bell);
    }
}
