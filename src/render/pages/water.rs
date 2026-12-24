//! Page 5: hydration tracker. A large progress ring on the left; litres, goal and the Drink /
//! Refill / Snooze actions on the right.

use crate::render::compositor::{rect, Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::pages::common::{draw_arc_ring, pill_button, rolling_text, round_button, Glyph, Ui};
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, header_layout as hl, TextStyle};
use crate::render::ui_expanded::{ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::water::{bottle_ml, goal_ml};

/// `1.25 L`
pub fn fmt_litres(ml: u32) -> String {
    format!("{:.2} L", ml as f32 / 1000.0)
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
    let ui = Ui::from_vm(vm);
    let mid = (content_top + content_bottom - 2.0) * 0.5;

    // Ring with the percentage inside.
    let ring_r = 46.0;
    let cx = left + ring_r + 4.0;
    draw_arc_ring(comp, cx, mid, ring_r, 9.0, frac, colors::CYAN, alpha);
    icons::draw(comp, Icon::WaterDrop, (cx, mid - 15.0), 15.0, colors::CYAN, alpha);
    rolling_text(
        comp,
        &ui,
        "water.pct.roll",
        &format!("{}%", (frac * 100.0).round() as u32),
        TextStyle::Large,
        HitRect::new(cx - 36.0, mid - 4.0, cx + 36.0, mid + 20.0),
        colors::TEXT_PRIMARY,
        Align::Center,
        alpha,
    );

    let tx = cx + ring_r + 28.0;
    let y0 = mid - 53.0;
    rolling_text(
        comp,
        &ui,
        "water.litres.roll",
        &fmt_litres(log.intake_ml),
        TextStyle::Display,
        HitRect::new(tx, y0, right, y0 + 34.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );
    comp.text(
        &sub_line(w.enabled, log.intake_ml, goal),
        TextStyle::Body,
        rect(tx, y0 + 35.0, right, y0 + 51.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    let refills = if log.refills == 1 { "1 refill".to_string() } else { format!("{} refills", log.refills) };
    comp.text_tnum(
        &format!("{:02}:00 to {:02}:00, {refills}", w.start_hour % 24, w.end_hour % 24),
        TextStyle::Caption,
        rect(tx, y0 + 51.0, right, y0 + 66.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );

    let (bt, bb) = (y0 + 76.0, y0 + 106.0);
    let drink_r = HitRect::new(tx, bt, tx + 116.0, bb);
    let refill_r = HitRect::new(drink_r.right + 8.0, bt, drink_r.right + 80.0, bb);
    let snooze_r = HitRect::new(refill_r.right + 8.0, bt, refill_r.right + 38.0, bb);
    let drink = format!("Drink {} ml", bottle_ml(w));
    pill_button(comp, &ui, "water.btn0", drink_r, None, &drink, Some(colors::CYAN), alpha);
    pill_button(comp, &ui, "water.btn1", refill_r, None, "Refill", None, alpha);
    round_button(comp, &ui, "water.btn2", snooze_r, Glyph::Icon(Icon::Bell), None, alpha);
    hits.page_actions.push((PageAction::WaterDrink, drink_r));
    hits.page_actions.push((PageAction::WaterRefill, refill_r));
    hits.page_actions.push((PageAction::WaterSnooze, snooze_r));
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
