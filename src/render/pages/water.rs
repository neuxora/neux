//! Page 5: hydration tracker. Row 1: progress ring + large litres / goal / percentage, Row 2: 4 px
//! track, Row 3: round Drink / Refill / Snooze controls (design-spec §6).

use crate::render::compositor::{rect, Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::pages::common::draw_arc_ring;
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, d4_layout as dl, header_layout as hl, icon_size, Rgba, TextStyle};
use crate::render::ui_expanded::{ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::water::{bottle_ml, goal_ml};

/// `1.25 L`
pub fn fmt_litres(ml: u32) -> String {
    format!("{:.2} L", ml as f32 / 1000.0)
}

/// Round icon control (`d` px, FILL / FILL_HOVER; `accent` = filled primary). Returns its hit rect.
pub(crate) fn round_button(
    comp: &NativeCompositor,
    c: (f32, f32),
    d: f32,
    icon: Icon,
    hovered: bool,
    accent: Option<Rgba>,
    alpha: f32,
) -> HitRect {
    let r = d * 0.5;
    let (fill, fg) = match accent {
        Some(a) => (if hovered { a } else { a.fade(0.88) }, colors::ISLAND_BG),
        None => (if hovered { colors::FILL_HOVER } else { colors::FILL }, colors::TEXT_PRIMARY),
    };
    comp.fill_squircle((c.0 - r, c.1 - r, c.0 + r, c.1 + r), r, fill.fade(alpha));
    icons::draw(comp, icon, c, icon_size::BUTTON, fg, alpha);
    HitRect::new(c.0 - r, c.1 - r, c.0 + r, c.1 + r)
}

/// Subtitle under the litres value.
fn sub_line(enabled: bool, intake: u32, goal: u32) -> String {
    if !enabled {
        "Reminders off".to_string()
    } else if intake >= goal {
        "Goal reached".to_string()
    } else {
        format!("of {} goal", fmt_litres(goal))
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
    let w = &vm.settings.water;
    let log = &vm.pages.water.log;
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let frac = log.fraction(w);
    let goal = goal_ml(w);
    let top = content_top + 2.0;
    let hov = |r: HitRect| vm.hover_logical.is_some_and(|(x, y)| r.contains(x, y));

    // Row 1: ring with drop, litres / goal / activity window, big percentage.
    let (cx, cy, ring_r) = (left + 26.0, top + 26.0, 24.0);
    draw_arc_ring(comp, cx, cy, ring_r - 2.5, dl::RING_W, frac, colors::CYAN, alpha);
    icons::draw(comp, Icon::WaterDrop, (cx, cy), icon_size::BUTTON, colors::CYAN, alpha);
    let tx = cx + ring_r + 14.0;
    comp.text_tnum(
        &fmt_litres(log.intake_ml),
        TextStyle::Large,
        rect(tx, top, tx + 200.0, top + 24.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    comp.text(
        &sub_line(w.enabled, log.intake_ml, goal),
        TextStyle::Body,
        rect(tx, top + 24.0, tx + 200.0, top + 40.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    comp.text_tnum(
        &format!("Active {:02}:00-{:02}:00, {} refills today", w.start_hour % 24, w.end_hour % 24, log.refills),
        TextStyle::Caption,
        rect(tx, top + 40.0, right - 120.0, top + 54.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );
    comp.text_tnum(
        &format!("{}%", (frac * 100.0).round() as u32),
        TextStyle::Display,
        rect(right - 120.0, top + 4.0, right, top + 46.0),
        colors::CYAN.fade(alpha),
        Align::Trailing,
    );

    // Row 2: 4 px track + caption times.
    let ty = top + 56.0;
    comp.fill_squircle((left, ty, right, ty + dl::TRACK_H), dl::TRACK_H * 0.5, colors::TRACK_BG.fade(alpha));
    if frac > 0.005 {
        let fw = ((right - left) * frac).max(dl::TRACK_H);
        comp.fill_squircle((left, ty, left + fw, ty + dl::TRACK_H), dl::TRACK_H * 0.5, colors::CYAN.fade(alpha));
    }
    comp.text_tnum("0 L", TextStyle::Caption, rect(left, ty + 6.0, left + 80.0, ty + 20.0), colors::TEXT_TERTIARY.fade(alpha), Align::Leading);
    comp.text_tnum(&fmt_litres(goal), TextStyle::Caption, rect(right - 80.0, ty + 6.0, right, ty + 20.0), colors::TEXT_TERTIARY.fade(alpha), Align::Trailing);

    // Row 3: hint on the left, round controls on the right.
    let cy = content_bottom - dl::CTRL_D * 0.5 - 4.0;
    icons::draw(comp, Icon::WaterDrop, (left + 7.0, cy), icon_size::INLINE, colors::TEXT_SECONDARY, alpha);
    comp.text_tnum(
        &format!("{} ml per drink", bottle_ml(w)),
        TextStyle::Body,
        rect(left + 22.0, cy - 10.0, left + 220.0, cy + 10.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    let step = dl::CTRL_D + dl::CTRL_GAP;
    let c3 = right - dl::CTRL_D * 0.5;
    let spec = [
        (c3 - 2.0 * step, Icon::WaterDrop, PageAction::WaterDrink, Some(colors::CYAN)),
        (c3 - step, Icon::Add, PageAction::WaterRefill, None),
        (c3, Icon::Bell, PageAction::WaterSnooze, None),
    ];
    for (x, icon, action, accent) in spec {
        let probe = HitRect::new(x - dl::CTRL_D * 0.5, cy - dl::CTRL_D * 0.5, x + dl::CTRL_D * 0.5, cy + dl::CTRL_D * 0.5);
        let r = round_button(comp, (x, cy), dl::CTRL_D, icon, hov(probe), accent, alpha);
        hits.page_actions.push((action, r));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn litres_format() {
        assert_eq!(super::fmt_litres(1250), "1.25 L");
        assert_eq!(super::fmt_litres(0), "0.00 L");
    }

    #[test]
    fn sub_line_states() {
        assert_eq!(super::sub_line(false, 0, 2000), "Reminders off");
        assert_eq!(super::sub_line(true, 2000, 2000), "Goal reached");
        assert_eq!(super::sub_line(true, 500, 2000), "of 2.00 L goal");
    }
}
