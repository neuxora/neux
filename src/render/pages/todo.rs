//! Page 4: to-do list (left, borderless 32 px rows with a draw-on checkbox) and Month / Week
//! calendar with iCal events (right). Blue accent, no strokes or gray cards.

use chrono::{Datelike, Duration, NaiveDate};

use crate::render::compositor::{Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{
    checkbox, draw_text_field, empty_state, fill_circle, icon_button, put_text, put_text_tnum,
    row_hover, segmented, separator, Ui,
};
use crate::render::pages::{CalView, PageAction};
use crate::render::tokens::{colors, expanded_layout as el, page_layout as pl, todo_layout as tl, TextStyle};
use crate::render::ui_expanded::{truncate_chars, ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::todo::{can_toggle, display_order, items_on, month_grid_start, week_start, DayItem};

const WEEKDAYS_MON: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const WEEKDAYS_SUN: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const WEEKDAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTH_ROW_H: f32 = tl::MONTH_ROW_H;
const WEEK_ROW_H: f32 = 20.0;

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
    let left = pill.left + el::PAD;
    let right = pill.right() - el::PAD;
    let list_r = left + tl::LIST_W;
    let cal_l = list_r + tl::COL_GAP + 8.0;
    let top = content_top + 2.0;
    draw_list(comp, vm, alpha, left, list_r, top, content_bottom, hits);
    draw_calendar(comp, vm, alpha, cal_l, right, top, content_bottom, hits);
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
    let ui = Ui::from_vm(vm);
    let tasks = vm.pages.todo.tasks();
    let ordered = vm.settings.todo.ordered;
    let (done, total) = vm.pages.todo.progress_today(vm.pages.now_secs);
    let order = display_order(tasks, ordered);
    let overflow = order.len().saturating_sub(el::TODO_ROWS);

    // Header: blue icon + title, counter on the right.
    icons::draw(comp, Icon::CheckboxChecked, (l + 8.0, top + 11.0), el::LIST_ICON + 2.0, colors::BLUE, alpha);
    put_text(
        comp,
        if ordered { "In order" } else { "Tasks" },
        TextStyle::Title,
        HitRect::new(l + 22.0, top, r - 80.0, top + 22.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );
    let counter = if overflow > 0 { format!("{done}/{total} \u{00B7} +{overflow}") } else { format!("{done}/{total}") };
    put_text_tnum(comp, &counter, TextStyle::Caption, HitRect::new(r - 80.0, top, r, top + 22.0), colors::TEXT_TERTIARY, Align::Trailing, alpha);

    let field = HitRect::new(l, bottom - pl::FIELD_H - 2.0, r, bottom - 2.0);
    let rows_top = top + 26.0;
    if order.is_empty() {
        empty_state(
            comp,
            HitRect::new(l, rows_top, r, field.top - 4.0),
            Icon::Check,
            "All clear",
            "Add a task below",
            colors::BLUE,
            alpha,
        );
    }
    let shown = order.len().min(el::TODO_ROWS);
    for (row, &ti) in order.iter().take(el::TODO_ROWS).enumerate() {
        let t = &tasks[ti];
        let y = rows_top + row as f32 * el::ROW_H;
        let rect = HitRect::new(l, y, r, y + el::ROW_H);
        let h = row_hover(comp, &ui, &format!("todo.row{row}"), rect, alpha);
        let locked = !t.done && !can_toggle(tasks, t.id, ordered);
        let dim = if locked { 0.45 } else { 1.0 };
        let cy = y + el::ROW_H * 0.5;
        let chk = ui.spring(&format!("todo.chk{}", t.id), t.done as u8 as f32, MotionPreset::Content);
        checkbox(comp, l + 17.0, cy, chk, colors::BLUE, dim, alpha);
        hits.page_actions.push((PageAction::TodoToggle(t.id), HitRect::new(l, y, l + 34.0, y + el::ROW_H)));

        let time = t.start.map(|s| fmt_hm((s.rem_euclid(86_400) / 60) as u32));
        let text_r = if h > 0.3 { r - 32.0 } else if time.is_some() { r - 50.0 } else { r - 8.0 };
        put_text(
            comp,
            &truncate_chars(&t.title, tl::TITLE_MAX_CHARS + 20),
            TextStyle::Body,
            HitRect::new(l + 34.0, y, text_r, y + el::ROW_H),
            if t.done { colors::TEXT_TERTIARY } else { colors::TEXT_PRIMARY },
            Align::Leading,
            alpha * dim,
        );
        if h > 0.3 {
            let x = HitRect::new(r - 28.0, y + 4.0, r - 4.0, y + el::ROW_H - 4.0);
            icon_button(comp, &ui, &format!("todo.del{row}"), x, Icon::Close, 12.0, alpha * h);
            hits.page_actions.push((PageAction::TodoDelete(t.id), x));
        } else if let Some(tm) = time {
            put_text_tnum(
                comp,
                &tm,
                TextStyle::Caption,
                HitRect::new(r - 50.0, y, r - 6.0, y + el::ROW_H),
                colors::TEXT_TERTIARY,
                Align::Trailing,
                alpha,
            );
        }
        if row + 1 < shown {
            separator(comp, l + 34.0, r - 6.0, y + el::ROW_H - 0.5, alpha);
        }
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
    let ui = Ui::from_vm(vm);
    let cal = vm.pages.cal;
    let monday = vm.settings.todo.week_monday;
    let week_view = cal.view == CalView::Week;
    let today = vm.pages.today;
    let ical = vm.pages.ical;
    let tasks = vm.pages.todo.tasks();

    // Header: [Month|Week] ... title ... < >
    let hy = top;
    let hh = tl::CAL_HEADER_H;
    let seg = HitRect::new(l, hy, l + 104.0, hy + hh);
    let cells = segmented(comp, &ui, "todo.calseg", seg, &["Month", "Week"], week_view as usize, alpha);
    hits.page_actions.push((PageAction::CalMonth, cells[0]));
    hits.page_actions.push((PageAction::CalWeek, cells[1]));

    let nav = 24.0;
    let next_r = HitRect::new(r - nav, hy - 1.0, r, hy - 1.0 + nav);
    let prev_r = HitRect::new(r - 2.0 * nav - 2.0, hy - 1.0, r - nav - 2.0, hy - 1.0 + nav);
    icon_button(comp, &ui, "todo.calprev", prev_r, Icon::ChevronLeft, 12.0, alpha);
    icon_button(comp, &ui, "todo.calnext", next_r, Icon::ChevronRight, 12.0, alpha);
    hits.page_actions.push((PageAction::CalPrev, prev_r));
    hits.page_actions.push((PageAction::CalNext, next_r));

    let first = if week_view { week_start(cal.anchor, monday) } else { cal.anchor.with_day(1).unwrap_or(cal.anchor) };
    let title = if week_view {
        let end = first + Duration::days(6);
        format!("{} - {}", first.format("%b %-d"), end.format("%b %-d"))
    } else {
        first.format("%B %Y").to_string()
    };
    put_text(
        comp,
        &title,
        TextStyle::Compact,
        HitRect::new(seg.right + 10.0, hy, prev_r.left - 6.0, hy + hh),
        colors::TEXT_PRIMARY,
        Align::Trailing,
        alpha,
    );

    let cell_w = (r - l) / 7.0;
    let mut y = hy + hh + 6.0;
    let mark = |date: NaiveDate| !items_on(date, tasks, ical).is_empty();

    if !week_view {
        let names = if monday { WEEKDAYS_MON } else { WEEKDAYS_SUN };
        for (i, n) in names.iter().enumerate() {
            let x = l + i as f32 * cell_w;
            put_text(comp, n, TextStyle::Caption, HitRect::new(x, y, x + cell_w, y + 12.0), colors::TEXT_TERTIARY, Align::Center, alpha);
        }
        y += 14.0;
        let start = month_grid_start(cal.anchor, monday);
        for row in 0..6 {
            for c in 0..7 {
                let date = start + Duration::days((row * 7 + c) as i64);
                let cell = HitRect::new(
                    l + c as f32 * cell_w,
                    y + row as f32 * MONTH_ROW_H,
                    l + (c as f32 + 1.0) * cell_w,
                    y + (row as f32 + 1.0) * MONTH_ROW_H,
                );
                hits.page_actions.push((PageAction::CalDay(date), cell));
                let in_month = date.month() == cal.anchor.month();
                let cx = (cell.left + cell.right) * 0.5;
                let disc = HitRect::new(cx - 11.0, cell.top, cx + 11.0, cell.bottom - 1.0);
                if date == today {
                    comp.fill_squircle((disc.left, disc.top, disc.right, disc.bottom), 8.0, colors::BLUE.fade(alpha));
                } else if date == cal.selected {
                    comp.fill_squircle((disc.left, disc.top, disc.right, disc.bottom), 8.0, colors::SEGMENT_ACTIVE.fade(alpha));
                }
                let tc = if in_month || date == today { colors::TEXT_PRIMARY } else { colors::TEXT_TERTIARY };
                put_text_tnum(comp, &date.day().to_string(), TextStyle::Caption, cell, tc, Align::Center, alpha);
                if mark(date) && date != today {
                    fill_circle(comp, cx, cell.bottom - 0.5, 1.3, colors::BLUE, alpha);
                }
            }
        }
        y += 6.0 * MONTH_ROW_H + 6.0;

        // Agenda of the selected day.
        let items = items_on(cal.selected, tasks, ical);
        let head = format!(
            "{} {}",
            WEEKDAY_NAMES[cal.selected.weekday().num_days_from_monday() as usize],
            cal.selected.format("%b %-d")
        );
        put_text(comp, &head, TextStyle::Caption, HitRect::new(l, y, r, y + 14.0), colors::TEXT_SECONDARY, Align::Leading, alpha);
        y += 15.0;
        let room = (((bottom - y) / 14.0).floor() as usize).clamp(0, 3);
        if items.is_empty() {
            put_text(comp, "Nothing planned", TextStyle::Caption, HitRect::new(l, y, r, y + 14.0), colors::TEXT_TERTIARY, Align::Leading, alpha);
        }
        for (i, it) in items.iter().take(room).enumerate() {
            let ry = y + i as f32 * 14.0;
            fill_circle(comp, l + 3.0, ry + 7.0, 2.5, if it.event { colors::BLUE } else { colors::TEXT_TERTIARY }, alpha);
            put_text(
                comp,
                &truncate_chars(&item_line(it), tl::WEEK_TEXT_MAX_CHARS + 30),
                TextStyle::Caption,
                HitRect::new(l + 12.0, ry, r, ry + 14.0),
                colors::TEXT_PRIMARY,
                Align::Leading,
                alpha,
            );
        }
    } else {
        for d in 0..7 {
            let date = first + Duration::days(d);
            let row = HitRect::new(l, y + d as f32 * WEEK_ROW_H, r, y + (d as f32 + 1.0) * WEEK_ROW_H - 1.0);
            hits.page_actions.push((PageAction::CalDay(date), row));
            let is_today = date == today;
            let h = row_hover(comp, &ui, &format!("todo.wk{d}"), row, alpha);
            if date == cal.selected && !is_today && h < 0.01 {
                comp.fill_squircle((row.left, row.top, row.right, row.bottom), el::ROW_RADIUS, colors::SEGMENT_ACTIVE.fade(alpha));
            }
            let badge = HitRect::new(row.left + 4.0, row.top + 2.0, row.left + 54.0, row.bottom - 2.0);
            if is_today {
                comp.fill_squircle((badge.left, badge.top, badge.right, badge.bottom), 8.0, colors::BLUE.fade(alpha));
            }
            put_text_tnum(
                comp,
                &format!("{} {}", WEEKDAY_NAMES[date.weekday().num_days_from_monday() as usize], date.day()),
                TextStyle::Caption,
                badge,
                if is_today { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY },
                Align::Center,
                alpha,
            );
            let items = items_on(date, tasks, ical);
            let text = match items.len() {
                0 => String::new(),
                1 => item_line(&items[0]),
                n => format!("{} (+{})", item_line(&items[0]), n - 1),
            };
            let c = if items.first().is_some_and(|i| i.event) { colors::BLUE } else { colors::TEXT_PRIMARY };
            put_text(
                comp,
                &truncate_chars(&text, tl::WEEK_TEXT_MAX_CHARS + 20),
                TextStyle::Caption,
                HitRect::new(row.left + 62.0, row.top, row.right - 6.0, row.bottom),
                c,
                Align::Leading,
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
