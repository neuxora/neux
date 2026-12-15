//! Page 4: to-do list (left) and Month / Week calendar with iCal events (right).

use chrono::{Datelike, Duration, NaiveDate};

use crate::render::compositor::{NativeCompositor, PillRect};
use crate::render::pages::common::{draw_text_field, fill_circle, stroke_circle};
use crate::render::pages::{CalView, PageAction};
use crate::render::tokens::{colors, page_layout as pl, todo_layout as tl};
use crate::render::ui_expanded::{
    draw_label, draw_pill_button, fill_rrect, truncate_chars, ExpandedHitTargets,
    ExpandedViewModel, HitRect,
};
use crate::services::todo::{can_toggle, display_order, items_on, month_grid_start, week_start, DayItem};

const WEEKDAYS_MON: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const WEEKDAYS_SUN: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const WEEKDAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// `09:05` from minutes after midnight.
pub fn fmt_hm(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn item_line(i: &DayItem) -> String {
    match i.minute {
        Some(m) => format!("{} {}", fmt_hm(m), i.title),
        None => i.title.clone(),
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
    let left = pill.left + pl::PAD;
    let right = pill.right() - pl::PAD;
    let list_r = left + tl::LIST_W;
    let cal_l = list_r + tl::COL_GAP;
    draw_list(comp, vm, alpha, left, list_r, content_top, content_bottom, hits);
    draw_calendar(comp, vm, alpha, cal_l, right, content_top, content_bottom, hits);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_list(
    comp: &NativeCompositor,
    vm: &ExpandedViewModel<'_>,
    alpha: f32,
    l: f32,
    r: f32,
    top: f32,
    bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let tasks = vm.pages.todo.tasks();
    let ordered = vm.settings.todo.ordered;
    let (done, total) = vm.pages.todo.progress_today(vm.pages.now_secs);
    let hover = vm.hover_logical;

    draw_label(
        comp,
        if ordered { "Tasks (in order)" } else { "Tasks" },
        &comp.formats.expanded_title,
        HitRect::new(l, top + 2.0, r - 50.0, top + 22.0),
        colors::TEXT_PRIMARY,
        alpha,
    );
    draw_label(
        comp,
        &format!("{done}/{total} today"),
        &comp.formats.caption_right,
        HitRect::new(r - 70.0, top + 2.0, r, top + 22.0),
        colors::TEXT_MUTED,
        alpha,
    );

    let field = HitRect::new(l, bottom - pl::FIELD_H - 2.0, r, bottom - 2.0);
    let rows_top = top + 28.0;
    let order = display_order(tasks, ordered);
    if order.is_empty() {
        draw_label(
            comp,
            "No tasks yet. Add one below.",
            &comp.formats.caption_center,
            HitRect::new(l, rows_top, r, rows_top + 40.0),
            colors::TEXT_MUTED,
            alpha,
        );
    }
    for (row, &ti) in order.iter().take(tl::MAX_ROWS).enumerate() {
        let t = &tasks[ti];
        let y = rows_top + row as f32 * pl::ROW_H;
        let rect = HitRect::new(l, y, r, y + pl::ROW_H);
        let hot = hover.is_some_and(|(x, yy)| rect.contains(x, yy));
        if hot {
            fill_rrect(comp, rect, 9.0, colors::SURFACE_ELEVATED, alpha);
        }
        let locked = !t.done && !can_toggle(tasks, t.id, ordered);
        let dim = if locked { 0.45 } else { 1.0 };
        let (cx, cy) = (l + 12.0, y + pl::ROW_H * 0.5);
        if t.done {
            fill_circle(comp, cx, cy, tl::CHECK_R, colors::ACCENT_GREEN, alpha);
            draw_label(
                comp,
                "v",
                &comp.formats.caption_center,
                HitRect::new(cx - 7.0, cy - 8.0, cx + 7.0, cy + 8.0),
                colors::OBSIDIAN_SOLID,
                alpha,
            );
        } else {
            stroke_circle(comp, cx, cy, tl::CHECK_R - 0.5, 1.4, colors::TEXT_SECONDARY, alpha * dim);
        }
        hits.page_actions.push((
            PageAction::TodoToggle(t.id),
            HitRect::new(l, y, l + 26.0, y + pl::ROW_H),
        ));

        let time = t.start.map(|s| fmt_hm((s.rem_euclid(86_400) / 60) as u32));
        let text_r = if hot { r - 24.0 } else if time.is_some() { r - 44.0 } else { r - 4.0 };
        draw_label(
            comp,
            &truncate_chars(&t.title, tl::TITLE_MAX_CHARS),
            &comp.formats.caption,
            HitRect::new(l + 26.0, y, text_r, y + pl::ROW_H),
            if t.done { colors::TEXT_MUTED } else { colors::TEXT_PRIMARY },
            alpha * dim,
        );
        if hot {
            let x = HitRect::new(r - 22.0, y + 3.0, r - 4.0, y + pl::ROW_H - 3.0);
            draw_pill_button(comp, x, "x", hover, alpha, false);
            hits.page_actions.push((PageAction::TodoDelete(t.id), x));
        } else if let Some(tm) = time {
            draw_label(
                comp,
                &tm,
                &comp.formats.caption_right,
                HitRect::new(r - 44.0, y, r - 4.0, y + pl::ROW_H),
                colors::TEXT_MUTED,
                alpha,
            );
        }
    }
    if order.len() > tl::MAX_ROWS {
        draw_label(
            comp,
            &format!("+{} more", order.len() - tl::MAX_ROWS),
            &comp.formats.caption_right,
            HitRect::new(r - 80.0, field.top - 18.0, r, field.top - 2.0),
            colors::TEXT_MUTED,
            alpha,
        );
    }

    draw_text_field(
        comp,
        field,
        "Add task, e.g. Call @14:30",
        vm.pages.input,
        vm.pages.input_focused,
        alpha,
    );
    hits.page_actions.push((PageAction::TodoField, field));
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_calendar(
    comp: &NativeCompositor,
    vm: &ExpandedViewModel<'_>,
    alpha: f32,
    l: f32,
    r: f32,
    top: f32,
    bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let cal = vm.pages.cal;
    let monday = vm.settings.todo.week_monday;
    let hover = vm.hover_logical;
    let week_view = cal.view == CalView::Week;
    let today = vm.pages.today;
    let ical = vm.pages.ical;
    let tasks = vm.pages.todo.tasks();

    // Header: [Month|Week] ... < >
    let seg_w = 44.0;
    let hy = top + 2.0;
    let hh = tl::CAL_HEADER_H;
    let month_r = HitRect::new(l, hy, l + seg_w, hy + hh);
    let week_r = HitRect::new(l + seg_w, hy, l + 2.0 * seg_w, hy + hh);
    fill_rrect(comp, HitRect::new(l, hy, l + 2.0 * seg_w, hy + hh), hh * 0.5, colors::SURFACE_ELEVATED, alpha);
    fill_rrect(comp, if week_view { week_r } else { month_r }, hh * 0.5, colors::SEGMENT_ACTIVE, alpha);
    let col = |active: bool| if active { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY };
    draw_label(comp, "Month", &comp.formats.caption_center, month_r, col(!week_view), alpha);
    draw_label(comp, "Week", &comp.formats.caption_center, week_r, col(week_view), alpha);
    hits.page_actions.push((PageAction::CalMonth, month_r));
    hits.page_actions.push((PageAction::CalWeek, week_r));

    let nav_w = 24.0;
    let next_r = HitRect::new(r - nav_w, hy, r, hy + hh);
    let prev_r = HitRect::new(r - 2.0 * nav_w - 4.0, hy, r - nav_w - 4.0, hy + hh);
    draw_pill_button(comp, prev_r, "<", hover, alpha, false);
    draw_pill_button(comp, next_r, ">", hover, alpha, false);
    hits.page_actions.push((PageAction::CalPrev, prev_r));
    hits.page_actions.push((PageAction::CalNext, next_r));

    // Title line.
    let ty = hy + hh + 4.0;
    let first = if week_view { week_start(cal.anchor, monday) } else { cal.anchor.with_day(1).unwrap_or(cal.anchor) };
    let title = if week_view {
        let end = first + Duration::days(6);
        format!("{} - {}", first.format("%b %-d"), end.format("%b %-d"))
    } else {
        first.format("%B %Y").to_string()
    };
    draw_label(comp, &title, &comp.formats.caption_center, HitRect::new(l, ty, r, ty + 14.0), colors::TEXT_PRIMARY, alpha);

    let cell_w = (r - l) / 7.0;
    let mut y = ty + 16.0;

    let mark = |date: NaiveDate| !items_on(date, tasks, ical).is_empty();

    if !week_view {
        let names = if monday { WEEKDAYS_MON } else { WEEKDAYS_SUN };
        for (i, n) in names.iter().enumerate() {
            let x = l + i as f32 * cell_w;
            draw_label(comp, n, &comp.formats.caption_center, HitRect::new(x, y, x + cell_w, y + 12.0), colors::TEXT_MUTED, alpha);
        }
        y += 13.0;
        let start = month_grid_start(cal.anchor, monday);
        for row in 0..6 {
            for c in 0..7 {
                let date = start + Duration::days((row * 7 + c) as i64);
                let cell = HitRect::new(
                    l + c as f32 * cell_w,
                    y + row as f32 * tl::MONTH_ROW_H,
                    l + (c as f32 + 1.0) * cell_w,
                    y + (row as f32 + 1.0) * tl::MONTH_ROW_H,
                );
                hits.page_actions.push((PageAction::CalDay(date), cell));
                let in_month = date.month() == cal.anchor.month();
                if date == cal.selected {
                    fill_rrect(comp, HitRect::new(cell.left + 2.0, cell.top + 1.0, cell.right - 2.0, cell.bottom - 1.0), 7.0, colors::CAL_SELECTED, alpha);
                }
                if date == today {
                    fill_rrect(comp, HitRect::new(cell.left + 5.0, cell.top + 1.5, cell.right - 5.0, cell.bottom - 1.5), 7.0, colors::CAL_TODAY, alpha * 0.9);
                }
                let tc = if date == today {
                    colors::OBSIDIAN_SOLID
                } else if in_month {
                    colors::TEXT_PRIMARY
                } else {
                    colors::TEXT_MUTED
                };
                draw_label(comp, &date.day().to_string(), &comp.formats.caption_center, cell, tc, alpha);
                if mark(date) {
                    fill_circle(comp, (cell.left + cell.right) * 0.5, cell.bottom - 2.0, 1.4, colors::ACCENT_AMBER, alpha);
                }
            }
        }
        y += 6.0 * tl::MONTH_ROW_H + 4.0;

        // Agenda of the selected day.
        let items = items_on(cal.selected, tasks, ical);
        let head = format!("{} {}", WEEKDAY_NAMES[cal.selected.weekday().num_days_from_monday() as usize], cal.selected.format("%b %-d"));
        draw_label(comp, &head, &comp.formats.caption, HitRect::new(l, y, r, y + 14.0), colors::TEXT_SECONDARY, alpha);
        y += 14.0;
        let room = (((bottom - y) / 14.0).floor() as usize).clamp(0, 3);
        if items.is_empty() {
            draw_label(comp, "Nothing planned", &comp.formats.caption, HitRect::new(l, y, r, y + 14.0), colors::TEXT_MUTED, alpha);
        }
        for (i, it) in items.iter().take(room).enumerate() {
            let c = if it.event { colors::ACCENT_BLUE } else { colors::TEXT_PRIMARY };
            draw_label(
                comp,
                &truncate_chars(&item_line(it), tl::WEEK_TEXT_MAX_CHARS + 6),
                &comp.formats.caption,
                HitRect::new(l, y + i as f32 * 14.0, r, y + (i as f32 + 1.0) * 14.0),
                c,
                alpha,
            );
        }
    } else {
        for d in 0..7 {
            let date = first + Duration::days(d);
            let row = HitRect::new(l, y + d as f32 * tl::WEEK_ROW_H, r, y + (d as f32 + 1.0) * tl::WEEK_ROW_H - 2.0);
            hits.page_actions.push((PageAction::CalDay(date), row));
            if date == cal.selected {
                fill_rrect(comp, row, 8.0, colors::CAL_SELECTED, alpha);
            }
            let is_today = date == today;
            if is_today {
                fill_rrect(comp, HitRect::new(row.left + 2.0, row.top + 2.0, row.left + 40.0, row.bottom - 2.0), 8.0, colors::CAL_TODAY, alpha * 0.9);
            }
            draw_label(
                comp,
                &format!("{} {}", WEEKDAY_NAMES[date.weekday().num_days_from_monday() as usize], date.day()),
                &comp.formats.caption_center,
                HitRect::new(row.left + 2.0, row.top, row.left + 40.0, row.bottom),
                if is_today { colors::OBSIDIAN_SOLID } else { colors::TEXT_SECONDARY },
                alpha,
            );
            let items = items_on(date, tasks, ical);
            let text = match items.len() {
                0 => String::new(),
                1 => item_line(&items[0]),
                n => format!("{} (+{})", item_line(&items[0]), n - 1),
            };
            let c = if items.first().is_some_and(|i| i.event) { colors::ACCENT_BLUE } else { colors::TEXT_PRIMARY };
            draw_label(
                comp,
                &truncate_chars(&text, tl::WEEK_TEXT_MAX_CHARS),
                &comp.formats.caption,
                HitRect::new(row.left + 46.0, row.top, row.right, row.bottom),
                c,
                alpha,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hm_and_lines() {
        assert_eq!(fmt_hm(570), "09:30");
        let it = DayItem { minute: Some(900), title: "Task".into(), event: false };
        assert_eq!(item_line(&it), "15:00 Task");
        let it = DayItem { minute: None, title: "Holiday".into(), event: true };
        assert_eq!(item_line(&it), "Holiday");
    }
}
