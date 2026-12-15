//! Page 3: Pomodoro focus timer (ring + mm:ss, session dots, Start/Pause/Reset/Skip).

use crate::render::compositor::{NativeCompositor, PillRect};
use crate::render::pages::common::{draw_arc_ring, fill_circle, stroke_circle};
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, focus_layout as fl, page_layout as pl};
use crate::render::ui_expanded::{
    draw_label, draw_pill_button, ExpandedHitTargets, ExpandedViewModel, HitRect,
};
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
    content_bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let f = &vm.pages.focus;
    let s = &vm.settings.pomodoro;
    let t = &f.timer;
    let left = pill.left + pl::PAD;
    let right = pill.right() - pl::PAD;
    let mid_y = (content_top + content_bottom) * 0.5 + 2.0;

    // Ring with mm:ss.
    let cx = left + fl::RING_R + 12.0;
    let ring_col = if t.phase == Phase::Focus { colors::FOCUS_RING } else { colors::BREAK_RING };
    draw_arc_ring(comp, cx, mid_y, fl::RING_R, fl::RING_W, t.progress(s), ring_col, alpha);
    draw_label(
        comp,
        &fmt_mmss(t.remaining_ms),
        &comp.formats.display,
        HitRect::new(cx - 56.0, mid_y - 22.0, cx + 56.0, mid_y + 14.0),
        colors::TEXT_PRIMARY,
        alpha,
    );
    let started = t.remaining_ms != phase_ms(t.phase, s);
    let state = if t.running {
        "Running"
    } else if started {
        "Paused"
    } else {
        "Ready"
    };
    draw_label(
        comp,
        state,
        &comp.formats.caption_center,
        HitRect::new(cx - 50.0, mid_y + 16.0, cx + 50.0, mid_y + 34.0),
        colors::TEXT_SECONDARY,
        alpha,
    );

    // Right column.
    let col_l = cx + fl::RING_R + 26.0;
    draw_label(
        comp,
        t.phase.label(),
        &comp.formats.expanded_title,
        HitRect::new(col_l, content_top + 16.0, right, content_top + 40.0),
        colors::TEXT_PRIMARY,
        alpha,
    );
    draw_label(
        comp,
        &session_caption(t.phase, t.done_in_round),
        &comp.formats.expanded_subtitle,
        HitRect::new(col_l, content_top + 40.0, right, content_top + 60.0),
        colors::TEXT_SECONDARY,
        alpha,
    );

    // Session dots: filled = completed sessions this round.
    let dots_y = content_top + 76.0;
    let filled = t.dots_filled();
    for i in 0..SESSIONS_PER_ROUND {
        let x = col_l + fl::DOT_R + i as f32 * fl::DOT_GAP;
        if i < filled {
            fill_circle(comp, x, dots_y, fl::DOT_R, colors::FOCUS_RING, alpha);
        } else {
            stroke_circle(comp, x, dots_y, fl::DOT_R - 0.5, 1.2, colors::TEXT_MUTED, alpha);
        }
    }

    let stats = &f.stats;
    draw_label(
        comp,
        &format!("Today: {} min, {} sessions", stats.minutes(), stats.sessions),
        &comp.formats.caption,
        HitRect::new(col_l, content_top + 92.0, right, content_top + 110.0),
        colors::TEXT_MUTED,
        alpha,
    );

    // Controls.
    let by = content_bottom - pl::BTN_H - 14.0;
    let btn = |i: f32| {
        let l = col_l + i * (fl::CTRL_W + fl::CTRL_GAP);
        HitRect::new(l, by, l + fl::CTRL_W, by + pl::BTN_H)
    };
    let main_label = if t.running {
        "Pause"
    } else if started {
        "Resume"
    } else {
        "Start"
    };
    let (b0, b1, b2) = (btn(0.0), btn(1.0), btn(2.0));
    draw_pill_button(comp, b0, main_label, vm.hover_logical, alpha, true);
    draw_pill_button(comp, b1, "Reset", vm.hover_logical, alpha, false);
    draw_pill_button(comp, b2, "Skip", vm.hover_logical, alpha, false);
    hits.page_actions.push((PageAction::FocusToggle, b0));
    hits.page_actions.push((PageAction::FocusReset, b1));
    hits.page_actions.push((PageAction::FocusSkip, b2));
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
