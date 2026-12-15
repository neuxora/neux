//! Page 5: hydration tracker (progress bottle, amount, Drink / Refill / Snooze).

use crate::render::compositor::{NativeCompositor, PillRect};
use crate::render::pages::PageAction;
use crate::render::tokens::{colors, page_layout as pl, water_layout as wl};
use crate::render::ui_expanded::{
    draw_label, draw_pill_button, fill_rrect, ExpandedHitTargets, ExpandedViewModel, HitRect,
};
use crate::services::water::{bottle_ml, goal_ml};

/// `1.25 L`
pub fn fmt_litres(ml: u32) -> String {
    format!("{:.2} L", ml as f32 / 1000.0)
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
    let left = pill.left + pl::PAD;
    let right = pill.right() - pl::PAD;
    let frac = log.fraction(w);

    // Vertical "bottle" progress bar.
    let bar_l = left + 24.0;
    let bar_t = content_top + 18.0;
    let bar = HitRect::new(bar_l, bar_t, bar_l + wl::BAR_W, bar_t + wl::BAR_H);
    fill_rrect(comp, bar, 16.0, colors::TRACK_BG, alpha);
    if frac > 0.01 {
        let fill_h = (wl::BAR_H * frac).max(14.0);
        fill_rrect(
            comp,
            HitRect::new(bar.left, bar.bottom - fill_h, bar.right, bar.bottom),
            16.0,
            colors::WATER_FILL,
            alpha * 0.9,
        );
    }
    draw_label(
        comp,
        &format!("{}%", (frac * 100.0).round() as u32),
        &comp.formats.caption_center,
        bar,
        colors::TEXT_PRIMARY,
        alpha,
    );

    // Amount + goal.
    let col_l = bar.right + 28.0;
    draw_label(
        comp,
        &fmt_litres(log.intake_ml),
        &comp.formats.display,
        HitRect::new(col_l - 4.0, content_top + 10.0, right, content_top + 50.0),
        colors::TEXT_PRIMARY,
        alpha,
    );
    // `display` is centered; keep the caption lines aligned to the same column.
    let sub = if !w.enabled {
        "Reminders off".to_string()
    } else if log.intake_ml >= goal_ml(w) {
        "Goal reached".to_string()
    } else {
        format!("of {} goal", fmt_litres(goal_ml(w)))
    };
    draw_label(
        comp,
        &sub,
        &comp.formats.expanded_subtitle,
        HitRect::new(col_l - 4.0, content_top + 50.0, right, content_top + 70.0),
        colors::TEXT_SECONDARY,
        alpha,
    );
    draw_label(
        comp,
        &format!(
            "Active {:02}:00-{:02}:00, {} refills today",
            w.start_hour % 24,
            w.end_hour % 24,
            log.refills
        ),
        &comp.formats.caption,
        HitRect::new(col_l - 4.0, content_top + 78.0, right, content_top + 94.0),
        colors::TEXT_MUTED,
        alpha,
    );

    // Actions.
    let by = content_bottom - wl::BTN_H - 14.0;
    let gap = 8.0;
    let b = |i: f32, w_: f32| HitRect::new(col_l + i, by, col_l + i + w_, by + wl::BTN_H);
    let drink = b(0.0, wl::BTN_W + 20.0);
    let refill = b(wl::BTN_W + 20.0 + gap, 62.0);
    let snooze = b(wl::BTN_W + 20.0 + gap + 62.0 + gap, 66.0);
    draw_pill_button(comp, drink, &format!("Drink +{} ml", bottle_ml(w)), vm.hover_logical, alpha, true);
    draw_pill_button(comp, refill, "Refill", vm.hover_logical, alpha, false);
    draw_pill_button(comp, snooze, "Snooze", vm.hover_logical, alpha, false);
    hits.page_actions.push((PageAction::WaterDrink, drink));
    hits.page_actions.push((PageAction::WaterRefill, refill));
    hits.page_actions.push((PageAction::WaterSnooze, snooze));
}

#[cfg(test)]
mod tests {
    #[test]
    fn litres_format() {
        assert_eq!(super::fmt_litres(1250), "1.25 L");
        assert_eq!(super::fmt_litres(0), "0.00 L");
    }
}
