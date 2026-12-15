//! Page 3: Focus / Pomodoro. Row 1 progress ring (leading visual) + DISPLAY timer + phase line +
//! session dots, Row 2 progress track with elapsed / total, Row 3 round restart / play-pause / skip.

use crate::render::compositor::{Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{
    draw_arc_ring, fill_circle, progress_bar, put_text, put_text_tnum, round_button, Glyph, Ui,
};
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, expanded_layout as el, icon_size, TextStyle};
use crate::render::ui_expanded::{ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::focus::{fmt_mmss, phase_ms, Phase, SESSIONS_PER_ROUND};

/// "Session 2 of 4" style caption for the right column.
pub fn session_caption(phase: Phase, done_in_round: u8) -> String {
    match phase {
        Phase::Focus => format!("Session {} of {}", done_in_round + 1, SESSIONS_PER_ROUND),
        Phase::ShortBreak => format!("{} of {} done this round", done_in_round, SESSIONS_PER_ROUND),
        Phase::LongBreak => "Round complete".to_string(),
    }
}

pub unsafe fn draw(
    comp: &NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    alpha: f32,
    content_top: f32,
    _content_bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let f = &vm.pages.focus;
    let s = &vm.settings.pomodoro;
    let t = &f.timer;
    let ui = Ui::from_vm(vm);
    let left = pill.left + el::PAD;
    let right = pill.right() - el::PAD;
    // The three rows are ~138 px tall inside a ~196 px area: nudge down so it sits optically centered.
    let y0 = content_top + 12.0;
    let accent = if t.phase == Phase::Focus { colors::FOCUS_RING } else { colors::BREAK_RING };

    // ---- Row 1: ring + timer + phase line, session dots on the right
    let (cx, cy) = (left + el::ART * 0.5, y0 + el::ART * 0.5);
    draw_arc_ring(comp, cx, cy, el::RING_R, el::RING_W, t.progress(s), accent, alpha);
    let phase_icon = if t.phase == Phase::Focus { Icon::Timer } else { Icon::Moon };
    icons::draw(comp, phase_icon, (cx, cy), icon_size::BUTTON, accent, alpha);

    let started = t.remaining_ms != phase_ms(t.phase, s);
    let state = if t.running {
        "Running"
    } else if started {
        "Paused"
    } else {
        "Ready"
    };
    let text_l = left + el::ART + 16.0;
    put_text(
        comp,
        &fmt_mmss(t.remaining_ms),
        TextStyle::Display,
        HitRect::new(text_l, y0 - 2.0, text_l + 170.0, y0 + 36.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );
    put_text(
        comp,
        &format!("{} \u{00B7} {}", t.phase.label(), state),
        TextStyle::Body,
        HitRect::new(text_l, y0 + 35.0, text_l + 200.0, y0 + 53.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );

    // Trailing accessory: session caption over 4 dots (filled = sessions done this round).
    put_text(
        comp,
        &session_caption(t.phase, t.done_in_round),
        TextStyle::Caption,
        HitRect::new(right - 190.0, y0 + 10.0, right, y0 + 26.0),
        colors::TEXT_SECONDARY,
        Align::Trailing,
        alpha,
    );
    let filled = t.dots_filled();
    let gap = el::FOCUS_DOT + 8.0;
    for i in 0..SESSIONS_PER_ROUND {
        let x = right - el::FOCUS_DOT * 0.5 - (SESSIONS_PER_ROUND - 1 - i) as f32 * gap;
        let on = ui.spring(&format!("focus.dot{i}"), (i < filled) as u8 as f32, MotionPreset::Content);
        fill_circle(comp, x, y0 + 38.0, el::FOCUS_DOT * 0.5, colors::FILL_HOVER, alpha);
        fill_circle(comp, x, y0 + 38.0, el::FOCUS_DOT * 0.5 * on.clamp(0.0, 1.0), accent, alpha);
    }

    // ---- Row 2: progress + elapsed / total + today's stats
    let bar_y = y0 + el::ART + 14.0;
    progress_bar(comp, left, right, bar_y, t.progress(s), accent, alpha);
    let total = phase_ms(t.phase, s);
    let cap_y = bar_y + el::TRACK_H + 4.0;
    put_text_tnum(
        comp,
        &fmt_mmss(total.saturating_sub(t.remaining_ms)),
        TextStyle::Caption,
        HitRect::new(left, cap_y, left + 64.0, cap_y + el::CAPTION_H),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );
    put_text_tnum(
        comp,
        &fmt_mmss(total),
        TextStyle::Caption,
        HitRect::new(right - 64.0, cap_y, right, cap_y + el::CAPTION_H),
        colors::TEXT_SECONDARY,
        Align::Trailing,
        alpha,
    );
    let stats = &f.stats;
    put_text_tnum(
        comp,
        &format!("Today \u{00B7} {} min \u{00B7} {} sessions", stats.minutes(), stats.sessions),
        TextStyle::Caption,
        HitRect::new(left + 70.0, cap_y, right - 70.0, cap_y + el::CAPTION_H),
        colors::TEXT_TERTIARY,
        Align::Center,
        alpha,
    );

    // ---- Row 3: round controls (restart / start-pause / skip)
    let ctrl_y = cap_y + el::CAPTION_H + 6.0;
    let mid = (left + right) * 0.5;
    let c = el::CTRL;
    let at = |x: f32| HitRect::new(x, ctrl_y, x + c, ctrl_y + c);
    let main = at(mid - c * 0.5);
    let reset = at(mid - c * 0.5 - el::CTRL_GAP - c);
    let skip = at(mid + c * 0.5 + el::CTRL_GAP);
    let run_morph = ui.spring("focus.play", t.running as u8 as f32, MotionPreset::Press);
    round_button(comp, &ui, "focus.reset", reset, Glyph::Icon(Icon::Previous), None, alpha);
    round_button(comp, &ui, "focus.main", main, Glyph::PlayPause(run_morph), Some(accent), alpha);
    round_button(comp, &ui, "focus.skip", skip, Glyph::Icon(Icon::Next), None, alpha);
    hits.page_actions.push((PageAction::FocusToggle, main));
    hits.page_actions.push((PageAction::FocusReset, reset));
    hits.page_actions.push((PageAction::FocusSkip, skip));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions() {
        assert_eq!(session_caption(Phase::Focus, 0), "Session 1 of 4");
        assert_eq!(session_caption(Phase::Focus, 3), "Session 4 of 4");
        assert_eq!(session_caption(Phase::ShortBreak, 2), "2 of 4 done this round");
        assert_eq!(session_caption(Phase::LongBreak, 0), "Round complete");
    }
}
