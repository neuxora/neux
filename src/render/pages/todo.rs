//! Page 4: To-Do & Calendar. Left: today's `done/total`, Add Task and the Calendar / Tasks toggle.
//! Right: the task list, or the compact week calendar, on a soft group.

use chrono::{Datelike, Duration};

use crate::render::compositor::{Align, NativeCompositor, PillRect};
use crate::render::icons::Icon;
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{
    card, checkbox, draw_text_field, empty_state, fill_circle, icon_button, pill_button, put_text, put_text_tnum,
    rolling_text, row_hover, scroll_window, Ui,
};
use crate::render::pages::{CalView, PageAction};
use crate::render::tokens::{colors, header_layout as hl, page_layout as pl, todo_layout as tl, TextStyle};
use crate::render::ui_expanded::{truncate_chars, ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::todo::{can_toggle, display_order, items_on, week_start, DayItem};

const WEEKDAYS_MON: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const WEEKDAYS_SUN: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];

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
    let ui = Ui::from_vm(vm);
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let l_right = left + (right - left).max(200.0) * 0.44;
    let group = HitRect::new(l_right + 16.0, content_top + 2.0, right, content_bottom - 4.0);
    let y0 = (group.top + group.bottom) * 0.5 - 48.0;

    let (done, total) = vm.pages.todo.progress_today(vm.pages.now_secs);
    let cal_mode = vm.pages.cal.view == CalView::Week && !vm.pages.input_focused;

    rolling_text(
        comp,
        &ui,
        "todo.counter.roll",
        &format!("{done}/{total}"),
        TextStyle::Display,
        HitRect::new(left, y0, l_right, y0 + 34.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );
    put_text(
        comp,
        "Done today",
        TextStyle::Body,
        HitRect::new(left, y0 + 35.0, l_right, y0 + 51.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );

    let bw = (l_right - left - 8.0) * 0.5;
    let add_r = HitRect::new(left, y0 + 68.0, left + bw, y0 + 96.0);
    let view_r = HitRect::new(l_right - bw, add_r.top, l_right, add_r.bottom);
    pill_button(comp, &ui, "todo.addbtn", add_r, Some(Icon::Add), "Add Task", Some(colors::BLUE), alpha);
    hits.page_actions.push((PageAction::TodoField, add_r));
    let (ic, lbl) = if cal_mode { (Icon::CheckboxChecked, "Tasks") } else { (Icon::Calendar, "Calendar") };
    pill_button(comp, &ui, "todo.viewbtn", view_r, Some(ic), lbl, None, alpha);
    hits.page_actions.push((
        if vm.pages.cal.view == CalView::Week { PageAction::CalMonth } else { PageAction::CalWeek },
        view_r,
    ));

    if !cal_mode && vm.pages.todo.tasks().is_empty() && !vm.pages.input_focused {
        empty_state(comp, group, Icon::CheckboxChecked, "No Tasks", "Add one to get started", colors::TEXT_SECONDARY, alpha);
        return;
    }
    card(comp, group, 14.0, 0.0, alpha);
    let (il, ir, it, ib) = (group.left + 10.0, group.right - 10.0, group.top + 7.0, group.bottom - 7.0);
    if cal_mode {
        draw_calendar_card(comp, vm, &ui, alpha, il, ir, it, ib, hits);
    } else {
        draw_tasks_card(comp, vm, &ui, alpha, il, ir, it, ib, hits);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_tasks_card(
    comp: &NativeCompositor,
    vm: &ExpandedViewModel<'_>,
    ui: &Ui<'_>,
    alpha: f32,
    l: f32,
    r: f32,
    top: f32,
    bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let tasks = vm.pages.todo.tasks();
    let ordered = vm.settings.todo.ordered;
    let order = display_order(tasks, ordered);
    let focused = vm.pages.input_focused;

    let field_h = if focused { pl::FIELD_H } else { 0.0 };
    let list_bottom = if focused { bottom - field_h - 6.0 } else { bottom };

    let row_h = 26.0;
    let max_rows = (((list_bottom - top) / row_h).floor().max(1.0) as usize).min(4);
    let shown = order.len().min(max_rows);
    let (start, max) = scroll_window(vm.list_scroll, order.len(), shown);
    hits.scroll_area = Some((HitRect::new(l - 4.0, top, r + 4.0, top + shown as f32 * row_h), max));
    for (row, &ti) in order.iter().skip(start).take(shown).enumerate() {
        let t = &tasks[ti];
        let y = top + row as f32 * row_h;
        let rect = HitRect::new(l - 4.0, y, r + 4.0, y + row_h);
        let h = row_hover(comp, ui, &format!("todo.row{row}"), rect, alpha);
        let locked = !t.done && !can_toggle(tasks, t.id, ordered);
        let dim = if locked { 0.45 } else { 1.0 };
        let cy = y + row_h * 0.5;
        let chk = ui.spring(&format!("todo.chk{}", t.id), t.done as u8 as f32, MotionPreset::Content);
        checkbox(comp, l + 10.0, cy, chk, colors::GREEN, dim, alpha);
        hits.page_actions.push((PageAction::TodoToggle(t.id), HitRect::new(l - 4.0, y, l + 26.0, y + row_h)));

        let time = t.start.map(|s| fmt_hm((s.rem_euclid(86_400) / 60) as u32));
        let text_r = if h > 0.3 { r - 26.0 } else if time.is_some() { r - 44.0 } else { r - 4.0 };
        put_text(
            comp,
            &truncate_chars(&t.title, tl::TITLE_MAX_CHARS + 16),
            TextStyle::Body,
            HitRect::new(l + 24.0, y, text_r, y + row_h),
            if t.done { colors::TEXT_TERTIARY } else { colors::TEXT_PRIMARY },
            Align::Leading,
            alpha * dim,
        );
        if h > 0.3 {
            let x = HitRect::new(r - 22.0, y + 3.0, r, y + row_h - 3.0);
            icon_button(comp, ui, &format!("todo.del{row}"), x, Icon::Close, 11.0, alpha * h);
            hits.page_actions.push((PageAction::TodoDelete(t.id), x));
        } else if let Some(tm) = time {
            put_text_tnum(
                comp,
                &tm,
                TextStyle::Caption,
                HitRect::new(r - 44.0, y, r - 2.0, y + row_h),
                colors::TEXT_TERTIARY,
                Align::Trailing,
                alpha,
            );
        }
    }

    if focused {
        let field = HitRect::new(l, bottom - pl::FIELD_H, r, bottom);
        draw_text_field(
            comp,
            field,
            "Add task, e.g. Call @14:30",
            vm.pages.input,
            true,
            alpha,
        );
        hits.page_actions.push((PageAction::TodoField, field));
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_calendar_card(
    comp: &NativeCompositor,
    vm: &ExpandedViewModel<'_>,
    ui: &Ui<'_>,
    alpha: f32,
    l: f32,
    r: f32,
    top: f32,
    bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let cal = vm.pages.cal;
    let monday = vm.settings.todo.week_monday;
    let today = vm.pages.today;
    let ical = vm.pages.ical;
    let tasks = vm.pages.todo.tasks();

    let first = week_start(cal.anchor, monday);
    let end = first + Duration::days(6);
    let title = format!("{} - {}", first.format("%b %-d"), end.format("%b %-d"));

    // Compact header: week range + < > buttons.
    let nav = 20.0;
    let next_r = HitRect::new(r - nav, top, r, top + nav);
    let prev_r = HitRect::new(r - 2.0 * nav - 2.0, top, r - nav - 2.0, top + nav);
    put_text(
        comp,
        &title,
        TextStyle::Caption,
        HitRect::new(l, top, prev_r.left - 4.0, top + nav),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );
    icon_button(comp, ui, "todo.calprev", prev_r, Icon::ChevronLeft, 10.0, alpha);
    icon_button(comp, ui, "todo.calnext", next_r, Icon::ChevronRight, 10.0, alpha);
    hits.page_actions.push((PageAction::CalPrev, prev_r));
    hits.page_actions.push((PageAction::CalNext, next_r));

    // 7-day strip.
    let strip_y = top + 24.0;
    let cell_w = (r - l) / 7.0;
    let names = if monday { WEEKDAYS_MON } else { WEEKDAYS_SUN };
    for (i, n) in names.iter().enumerate() {
        let date = first + Duration::days(i as i64);
        let x0 = l + i as f32 * cell_w;
        let cx = x0 + cell_w * 0.5;
        let cell = HitRect::new(x0, strip_y, x0 + cell_w, strip_y + 34.0);
        hits.page_actions.push((PageAction::CalDay(date), cell));

        put_text(
            comp,
            n,
            TextStyle::Caption,
            HitRect::new(x0, strip_y, x0 + cell_w, strip_y + 12.0),
            colors::TEXT_TERTIARY,
            Align::Center,
            alpha,
        );

        let num_cy = strip_y + 23.0;
        if date == today {
            fill_circle(comp, cx, num_cy, 10.0, colors::BLUE, alpha);
        } else if date == cal.selected {
            fill_circle(comp, cx, num_cy, 10.0, colors::SEGMENT_ACTIVE, alpha);
        }
        let tc = if date == today || date == cal.selected {
            colors::TEXT_PRIMARY
        } else {
            colors::TEXT_SECONDARY
        };
        let day = || {
            put_text_tnum(
                comp,
                &date.day().to_string(),
                TextStyle::Caption,
                HitRect::new(x0, num_cy - 7.0, x0 + cell_w, num_cy + 7.0),
                tc,
                Align::Center,
                alpha,
            )
        };
        // White on the blue disc in every theme.
        if date == today { comp.with_light_ink_remap(false, day) } else { day() }
        if !items_on(date, tasks, ical).is_empty() && date != today {
            fill_circle(comp, cx, strip_y + 35.5, 1.5, colors::BLUE, alpha);
        }
    }

    // Selected day's first 1-2 items.
    let items = items_on(cal.selected, tasks, ical);
    let ag_y = strip_y + 40.0;
    if items.is_empty() {
        put_text(
            comp,
            "Nothing planned",
            TextStyle::Caption,
            HitRect::new(l, ag_y, r, (ag_y + 16.0).min(bottom)),
            colors::TEXT_TERTIARY,
            Align::Leading,
            alpha,
        );
    } else {
        let room = (((bottom - ag_y) / 16.0).floor() as usize).clamp(1, 2);
        for (i, it) in items.iter().take(room).enumerate() {
            let ry = ag_y + i as f32 * 15.0;
            fill_circle(
                comp,
                l + 4.0,
                ry + 7.5,
                2.5,
                if it.event { colors::BLUE } else { colors::GREEN },
                alpha,
            );
            put_text(
                comp,
                &truncate_chars(&item_line(it), tl::WEEK_TEXT_MAX_CHARS + 16),
                TextStyle::Caption,
                HitRect::new(l + 12.0, ry, r, ry + 15.0),
                colors::TEXT_PRIMARY,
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
