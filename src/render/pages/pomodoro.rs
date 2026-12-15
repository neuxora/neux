//! Page 3: Focus / Pomodoro — clean 2-column split with faint vertical hairline:
//! Left column: phase/session micro-label, bold tabular timer, duration + status, progress track.
//! Right column: "This round" + vibrant purple Start/Pause pill + circular reset button,
//! horizontal segmented round bar (1 · 2 · 3 · 4 · Long), and round duration footer.

use crate::render::compositor::{squircle_path, Align, LayerFx, NativeCompositor, PillRect};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{fill_circle, is_hot, mix, progress_bar, put_text, put_text_tnum, rolling_text, Ui};
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, expanded_layout as el, header_layout as hl, Rgba, TextStyle};
use crate::render::ui_expanded::{ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::focus::{fmt_mmss, phase_ms, Phase, SESSIONS_PER_ROUND};
use crate::services::store::PomodoroSettings;

const FOCUS_PURPLE: Rgba = Rgba::hex(0x8B5CF6, 1.0);
const FOCUS_PURPLE_TEXT: Rgba = Rgba::hex(0xA855F7, 1.0);
const HAIRLINE: Rgba = Rgba::hex(0xFFFFFF, 0.10);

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

fn stroke_squircle(
    comp: &NativeCompositor,
    r: (f32, f32, f32, f32),
    radius: f32,
    col: Rgba,
    alpha: f32,
) {
    let c = col.fade(alpha);
    if c.a <= 0.003 {
        return;
    }
    if let Ok(g) = comp.path_geometry(&squircle_path((r.0 + 0.5, r.1 + 0.5, r.2 - 0.5, r.3 - 0.5), [radius; 4], 0.0)) {
        if let Ok(b) = comp.create_brush(c.to_d2d()) {
            unsafe {
                comp.d2d_ctx.DrawGeometry(&g, &b, 1.0, None);
            }
        }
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
    let total_w = (right - left).max(200.0);
    let h = (content_bottom - content_top).max(88.0);
    let y0 = content_top + ((h - 94.0) * 0.5).max(1.0);

    let div_x = left + total_w * 0.42;
    let l_right = div_x - 12.0;
    let r_left = div_x + 14.0;

    let accent = if t.phase == Phase::Focus { FOCUS_PURPLE } else { colors::GREEN };
    let status_accent = if t.phase == Phase::Focus { FOCUS_PURPLE_TEXT } else { colors::GREEN };

    // Faint 1px vertical hairline divider.
    comp.fill_squircle(
        (div_x, y0 + 2.0, div_x + 1.0, (y0 + 92.0).min(content_bottom - 4.0)),
        0.0,
        HAIRLINE.fade(alpha),
    );

    // ---- Left column: micro-label, big tabular timer, duration + status, progress track
    put_text(
        comp,
        &phase_header(t.phase, t.done_in_round),
        TextStyle::Caption,
        HitRect::new(left, y0, l_right, y0 + 15.0),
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
        HitRect::new(left, y0 + 14.0, l_right, y0 + 50.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );

    let total_phase_ms = phase_ms(t.phase, s);
    let started = t.remaining_ms != total_phase_ms;
    let state_label = if t.running {
        if t.phase == Phase::Focus { "Focusing" } else { "Break" }
    } else if started {
        "Paused"
    } else {
        "Ready"
    };
    let dur_label = format!("{} min", total_phase_ms / 60_000);
    let dur_w = comp.measure_text(&dur_label, TextStyle::Title, true);
    let status_y = y0 + 56.0;
    put_text_tnum(
        comp,
        &dur_label,
        TextStyle::Title,
        HitRect::new(left, status_y, (left + dur_w + 4.0).min(l_right), status_y + 17.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );
    let st_l = (left + dur_w + 6.0).min(l_right - 20.0);
    put_text(
        comp,
        state_label,
        TextStyle::Compact,
        HitRect::new(st_l, status_y + 1.0, l_right, status_y + 17.0),
        status_accent,
        Align::Leading,
        alpha,
    );

    let bar_y = y0 + 82.0;
    progress_bar(comp, left, l_right, bar_y, t.progress(s), accent, alpha);

    // ---- Right column: header + Start/Pause pill + circular reset button
    let btn_h = 24.0;
    let reset_sz = 24.0;
    let reset_r = HitRect::new(right - reset_sz, y0, right, y0 + reset_sz);
    let start_w = 70.0;
    let start_r = HitRect::new(reset_r.left - 6.0 - start_w, y0, reset_r.left - 6.0, y0 + btn_h);

    put_text(
        comp,
        "This round",
        TextStyle::Body,
        HitRect::new(r_left, y0 + 2.0, start_r.left - 4.0, y0 + 22.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );

    // Start / Pause vibrant purple pill button.
    let sh = ui.hover_t("focus.main", start_r);
    let sp = ui.spring("focus.main.p", is_hot(ui.press, start_r) as u8 as f32, MotionPreset::Press);
    let s_scale = 1.0 - (1.0 - el::PRESS_SCALE) * sp.clamp(0.0, 1.2);
    let s_center = ((start_r.left + start_r.right) * 0.5, (start_r.top + start_r.bottom) * 0.5);
    let pill_fill = mix(accent, colors::TEXT_PRIMARY, 0.14 * sh);
    comp.with_layer(LayerFx::new(1.0, s_scale, (0.0, 0.0), 0.0, s_center), |c| {
        c.fill_squircle(
            (start_r.left, start_r.top, start_r.right, start_r.bottom),
            btn_h * 0.5,
            pill_fill.fade(alpha),
        );
        put_text(
            c,
            if t.running { "Pause" } else { "Start" },
            TextStyle::Compact,
            start_r,
            colors::TEXT_PRIMARY,
            Align::Center,
            alpha,
        );
    });
    hits.page_actions.push((PageAction::FocusToggle, start_r));

    // Circular reset icon button.
    let rh = ui.hover_t("focus.reset", reset_r);
    let rp = ui.spring("focus.reset.p", is_hot(ui.press, reset_r) as u8 as f32, MotionPreset::Press);
    let r_scale = 1.0 - (1.0 - el::PRESS_SCALE) * rp.clamp(0.0, 1.2);
    let r_center = ((reset_r.left + reset_r.right) * 0.5, (reset_r.top + reset_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, r_scale, (0.0, 0.0), 0.0, r_center), |c| {
        let bg = mix(Rgba::hex(0xFFFFFF, 0.06), colors::FILL_HOVER, rh);
        c.fill_squircle(
            (reset_r.left, reset_r.top, reset_r.right, reset_r.bottom),
            reset_sz * 0.5,
            bg.fade(alpha),
        );
        stroke_squircle(
            c,
            (reset_r.left, reset_r.top, reset_r.right, reset_r.bottom),
            reset_sz * 0.5,
            HAIRLINE,
            alpha,
        );
        draw_reset_glyph(
            c,
            r_center.0,
            r_center.1,
            5.5,
            mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY, rh),
            alpha,
        );
    });
    hits.page_actions.push((PageAction::FocusReset, reset_r));

    // ---- Segmented round bar: 1 · 2 · 3 · 4 · Long
    let seg_y = y0 + 42.0;
    let seg_h = 5.0;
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
    let footer_y = y0 + 76.0;
    let footer_text = if f.stats.sessions > 0 {
        format!(
            "{} \u{00B7} Today {}m",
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
