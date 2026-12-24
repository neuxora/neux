//! Page 3: Focus / Pomodoro. Left: phase, big tabular timer, Start / Pause and reset.
//! Right: segmented round bar (1 to 4, then the long break) and the round summary.

use crate::render::compositor::{Align, LayerFx, NativeCompositor, PillRect};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{fill_circle, is_hot, mix, pill_button, put_text, put_text_tnum, rolling_text, Ui};
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, expanded_layout as el, header_layout as hl, Rgba, TextStyle};
use crate::render::ui_expanded::{ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::focus::{fmt_mmss, phase_ms, Phase, SESSIONS_PER_ROUND};
use crate::services::store::PomodoroSettings;

const FOCUS_PURPLE: Rgba = Rgba::hex(0x8B5CF6, 1.0);

/// "Session 2 of 4" style caption (kept for compatibility and unit tests).
pub fn session_caption(phase: Phase, done_in_round: u8) -> String {
    match phase {
        Phase::Focus => format!("Session {} of {}", done_in_round + 1, SESSIONS_PER_ROUND),
        Phase::ShortBreak => format!("{} of {} done this round", done_in_round, SESSIONS_PER_ROUND),
        Phase::LongBreak => "Round complete".to_string(),
    }
}

fn phase_header(phase: Phase, done_in_round: u8) -> String {
    match phase {
        Phase::Focus => format!(
            "Focus \u{00B7} {} of {}",
            (done_in_round + 1).min(SESSIONS_PER_ROUND),
            SESSIONS_PER_ROUND
        ),
        Phase::ShortBreak => format!("Short break \u{00B7} {} of {}", done_in_round, SESSIONS_PER_ROUND),
        Phase::LongBreak => "Long break \u{00B7} Round done".to_string(),
    }
}

fn fmt_round_summary(s: &PomodoroSettings) -> String {
    let total_min = s.focus_min as u32 * SESSIONS_PER_ROUND as u32
        + s.short_break_min as u32 * (SESSIONS_PER_ROUND as u32 - 1)
        + s.long_break_min as u32;
    let h = total_min / 60;
    let m = total_min % 60;
    if h > 0 && m > 0 {
        format!("{h} h {m} min \u{00B7} {SESSIONS_PER_ROUND} sessions")
    } else if h > 0 {
        format!("{h} h \u{00B7} {SESSIONS_PER_ROUND} sessions")
    } else {
        format!("{m} min \u{00B7} {SESSIONS_PER_ROUND} sessions")
    }
}

/// Vector circular reset glyph (open counter-clockwise arc with arrowhead).
fn draw_reset_glyph(comp: &NativeCompositor, cx: f32, cy: f32, r: f32, col: Rgba, alpha: f32) {
    let mut pts = Vec::with_capacity(17);
    // Arc from -65 deg clockwise to +215 deg (leaving a clean top-left gap for the arrow).
    let start_deg: f32 = -55.0;
    let end_deg: f32 = 225.0;
    let steps = 16;
    for i in 0..=steps {
        let deg = start_deg + (end_deg - start_deg) * (i as f32 / steps as f32);
        let rad = deg.to_radians();
        pts.push((cx + r * rad.cos(), cy + r * rad.sin()));
    }
    let c = col.fade(alpha);
    comp.stroke_polyline(&pts, 1.5, c, false);
    // Arrowhead at the start point pointing counter-clockwise.
    let tip = pts[0];
    let arrow = [
        (tip.0 - 3.2, tip.1 - 0.5),
        tip,
        (tip.0 + 0.6, tip.1 - 3.3),
    ];
    comp.stroke_polyline(&arrow, 1.5, c, false);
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
    let ui = Ui::from_vm(vm);

    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let l_right = left + (right - left).max(200.0) * 0.40;
    let r_left = l_right + 24.0;
    let y0 = (content_top + content_bottom - 2.0) * 0.5 - 49.0;
    let accent = if t.phase == Phase::Focus { FOCUS_PURPLE } else { colors::GREEN };

    // ---- Left column: phase, timer, controls
    put_text(
        comp,
        &phase_header(t.phase, t.done_in_round),
        TextStyle::Body,
        HitRect::new(left, y0, l_right, y0 + 16.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );
    rolling_text(
        comp,
        &ui,
        "focus.timer.roll",
        &fmt_mmss(t.remaining_ms),
        TextStyle::Display,
        HitRect::new(left, y0 + 17.0, l_right, y0 + 53.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );

    let started = t.remaining_ms != phase_ms(t.phase, s);
    let main_r = HitRect::new(left, y0 + 68.0, left + 92.0, y0 + 98.0);
    let label = if t.running { "Pause" } else if started { "Resume" } else { "Start" };
    pill_button(comp, &ui, "focus.main", main_r, None, label, Some(accent), alpha);
    hits.page_actions.push((PageAction::FocusToggle, main_r));

    let reset_r = HitRect::new(main_r.right + 8.0, main_r.top, main_r.right + 38.0, main_r.bottom);
    let rh = ui.hover_t("focus.reset", reset_r);
    let rp = ui.spring("focus.reset.p", is_hot(ui.press, reset_r) as u8 as f32, MotionPreset::Press);
    let r_scale = 1.0 - (1.0 - el::PRESS_SCALE) * rp.clamp(0.0, 1.2);
    let r_center = ((reset_r.left + reset_r.right) * 0.5, (reset_r.top + reset_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, r_scale, (0.0, 0.0), 0.0, r_center), |c| {
        let bg = mix(colors::FILL, colors::FILL_HOVER, rh);
        c.fill_squircle((reset_r.left, reset_r.top, reset_r.right, reset_r.bottom), 15.0, bg.fade(alpha));
        draw_reset_glyph(c, r_center.0, r_center.1, 6.0, colors::TEXT_PRIMARY, alpha);
    });
    hits.page_actions.push((PageAction::FocusReset, reset_r));

    // ---- Right column: this round
    let state_label = match (t.running, started, t.phase == Phase::Focus) {
        (true, _, true) => "Focusing",
        (true, _, false) => "On a break",
        (false, true, _) => "Paused",
        _ => "Ready",
    };
    put_text(
        comp,
        "This round",
        TextStyle::Body,
        HitRect::new(r_left, y0, right - 74.0, y0 + 16.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );
    put_text(
        comp,
        state_label,
        TextStyle::Compact,
        HitRect::new(right - 80.0, y0, right, y0 + 16.0),
        colors::TEXT_PRIMARY,
        Align::Trailing,
        alpha,
    );

    // ---- Segmented round bar: 1 · 2 · 3 · 4 · Long
    let seg_y = y0 + 36.0;
    let seg_h = 6.0;
    let rw = (right - r_left).max(120.0);
    let dot_gap = 8.0;
    let long_w = (rw * 0.13).clamp(22.0, 30.0);
    let seg_w = ((rw - long_w - dot_gap * 4.0) / 4.0).max(16.0);
    let filled = t.dots_filled() as usize;
    let active_idx = match t.phase {
        Phase::Focus => (t.done_in_round as usize).min(SESSIONS_PER_ROUND as usize - 1),
        Phase::ShortBreak => (t.done_in_round as usize).min(SESSIONS_PER_ROUND as usize - 1),
        Phase::LongBreak => SESSIONS_PER_ROUND as usize,
    };

    let mut sx = r_left;
    let labels = ["1", "2", "3", "4"];
    for (i, lab) in labels.iter().enumerate() {
        let seg_rect = (sx, seg_y, sx + seg_w, seg_y + seg_h);
        let done = i < filled;
        let is_cur = t.phase == Phase::Focus && i == active_idx;
        let base_col = if done {
            accent
        } else if is_cur {
            Rgba::hex(0xFFFFFF, 0.22)
        } else {
            Rgba::hex(0xFFFFFF, 0.12)
        };
        comp.fill_squircle(seg_rect, seg_h * 0.5, base_col.fade(alpha));
        if is_cur {
            let prog = t.progress(s);
            if prog > 0.01 {
                let fw = (seg_w * prog).max(seg_h);
                comp.fill_squircle((sx, seg_y, sx + fw, seg_y + seg_h), seg_h * 0.5, accent.fade(alpha));
            }
        }
        let lab_col = if is_cur || done { colors::TEXT_PRIMARY } else { colors::TEXT_TERTIARY };
        put_text_tnum(
            comp,
            lab,
            TextStyle::Caption,
            HitRect::new(sx - 2.0, seg_y + 11.0, sx + seg_w + 2.0, seg_y + 26.0),
            lab_col,
            Align::Center,
            alpha,
        );
        // Break dot between sessions.
        let dot_cx = sx + seg_w + dot_gap * 0.5;
        let dot_active = t.phase == Phase::ShortBreak && i + 1 == t.done_in_round as usize;
        let dot_col = if dot_active {
            colors::GREEN
        } else if i + 1 < filled {
            accent.fade(0.65)
        } else {
            Rgba::hex(0xFFFFFF, 0.16)
        };
        fill_circle(comp, dot_cx, seg_y + seg_h * 0.5, 2.0, dot_col, alpha);
        sx += seg_w + dot_gap;
    }

    // "Long" segment (also acts as skip-phase hit target so FocusSkip stays accessible).
    let long_r = HitRect::new(sx, seg_y - 6.0, right, seg_y + 26.0);
    let long_active = t.phase == Phase::LongBreak;
    let long_bg = if long_active { colors::GREEN } else { Rgba::hex(0xFFFFFF, 0.12) };
    comp.fill_squircle((sx, seg_y, right, seg_y + seg_h), seg_h * 0.5, long_bg.fade(alpha));
    put_text(
        comp,
        "Long",
        TextStyle::Caption,
        HitRect::new(sx - 4.0, seg_y + 11.0, right + 2.0, seg_y + 26.0),
        if long_active { colors::TEXT_PRIMARY } else { colors::TEXT_TERTIARY },
        Align::Center,
        alpha,
    );
    hits.page_actions.push((PageAction::FocusSkip, long_r));

    // ---- Footer summary
    let footer_y = y0 + 80.0;
    let footer_text = if f.stats.sessions > 0 {
        format!(
            "{} \u{00B7} {} min today",
            fmt_round_summary(s),
            f.stats.minutes()
        )
    } else {
        fmt_round_summary(s)
    };
    put_text_tnum(
        comp,
        &footer_text,
        TextStyle::Caption,
        HitRect::new(r_left, footer_y, right, (footer_y + 16.0).min(content_bottom - 2.0)),
        colors::TEXT_TERTIARY,
        Align::Leading,
        alpha,
    );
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
