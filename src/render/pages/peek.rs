//! Reminder peek pill (task start/end, water): leading icon tile, title + subtitle, round controls
//! (hover fill springs, press scale 0.90). Same visual language as the compact island.

use crate::render::compositor::{rect, Align, LayerFx, NativeCompositor, PillRect};
use crate::render::motion::{enter, spring_in, swell, Motion, CARD_SETTLED};
use crate::render::pages::{Peek, PeekAction, PeekSource};
use crate::render::icons::{self, Icon, SymbolEffect};
use crate::render::tokens::{colors, compact_layout as cl, icon_size, peek_layout as kl, Rgba, TextStyle};
use crate::render::ui_compact::control_button;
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
        PeekSource::CallSummary => "Discord",
    }
}

/// `(leading icon, accent)` of a reminder.
fn look(source: PeekSource) -> (Icon, Rgba) {
    match source {
        PeekSource::Water => (Icon::WaterDrop, colors::WATER_FILL),
        PeekSource::Focus | PeekSource::FocusSummary => (Icon::Timer, colors::PURPLE),
        PeekSource::Meeting => (Icon::Calendar, colors::BLUE),
        PeekSource::CallSummary => (Icon::Bell, colors::PURPLE),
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

    // Leading tile: tinted circle that springs in; its glyph rings twice, then rests.
    let tile = 28.0;
    let t = if comp.reduced_motion.get() {
        CARD_SETTLED
    } else {
        peek.shown_at.map_or(CARD_SETTLED, |s| s.elapsed().as_secs_f32())
    };
    let effect = match peek.source {
        PeekSource::Task(..) | PeekSource::Focus | PeekSource::FocusSummary | PeekSource::CallSummary => {
            SymbolEffect::Wiggle
        },
        PeekSource::Water | PeekSource::Meeting => SymbolEffect::Bounce,
    };
    let tc = (left + tile * 0.5, cy);
    comp.draw_soft_glow(tc, tile, accent.with_alpha(0.45 * swell(t) * alpha));
    comp.with_layer(LayerFx::new(1.0, 0.5 + 0.5 * spring_in(t, 0.0), (0.0, 0.0), 0.0, tc), |c| {
        c.fill_squircle((left, cy - tile * 0.5, left + tile, cy + tile * 0.5), tile * 0.5, accent.fade(0.20 * alpha));
        let ring_t = if t > 1.6 { t - 1.6 } else { t - 0.2 };
        icons::draw_animated(c, icon, tc, icon_size::COMPACT, accent, alpha, effect, ring_t, false);
    });

    // Round controls, right aligned.
    let buttons = peek.buttons();
    let n = buttons.len() as f32;
    let total = n * cl::BTN + (n - 1.0).max(0.0) * cl::BTN_GAP;
    let mut x = right - total;
    let text_l = left + tile + cl::GAP;
    let text_r = x - cl::GAP;

    let hint = buttons.iter().enumerate().find_map(|(i, (label, _))| {
        let l = x + i as f32 * (cl::BTN + cl::BTN_GAP);
        let r = HitRect::new(l, cy - cl::BTN * 0.5, l + cl::BTN, cy + cl::BTN * 0.5);
        hover.is_some_and(|(hx, hy)| r.contains(hx, hy)).then_some(*label)
    });
    let title: String = peek.title.chars().take(kl::TITLE_MAX_CHARS).collect();
    for (s, style, (top, bottom), color, delay) in [
        (title.as_str(), TextStyle::Compact, (cy - 17.0, cy), colors::TEXT_PRIMARY, 0.08),
        (hint.unwrap_or(&peek.subtitle), TextStyle::Caption, (cy, cy + 16.0), colors::TEXT_SECONDARY, 0.16),
    ] {
        let p = enter(t, delay, 0.45);
        comp.with_layer(LayerFx::new(p, 1.0, (10.0 * (1.0 - p), 0.0), 0.0, tc), |c| {
            c.text(s, style, rect(text_l, top, text_r, bottom), color.fade(alpha), Align::Leading)
        });
    }

    let mut hits = Vec::with_capacity(buttons.len());
    for (i, (label, action)) in buttons.into_iter().enumerate() {
        let r = HitRect::new(x, cy - cl::BTN * 0.5, x + cl::BTN, cy + cl::BTN * 0.5);
        let (icon, primary) = match action {
            PeekAction::Snooze(m) => (Icon::Snooze(m as u8), None),
            PeekAction::StartFocus => (Icon::Play, Some(accent)),
            PeekAction::Join => (Icon::Video, Some(accent)),
            PeekAction::Show => (Icon::Calendar, Some(accent)),
            PeekAction::Dismiss if label == "Later" => (Icon::Close, None),
            PeekAction::Dismiss => (Icon::Check, None),
            PeekAction::Drink => (Icon::WaterDrop, Some(accent)),
        };
        // One after the other, once the text is on its way in.
        let bt = t - 0.15 - 0.07 * i as f32;
        control_button(comp, motion, &format!("peek.b{i}"), r, icon, bt, hover, alpha, primary);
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
