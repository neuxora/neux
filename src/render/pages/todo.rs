//! Page 4: To-do & Calendar — clean 2-column split:
//! Left column: big bold `done/total` counter + circular calendar view-toggle button +
//! "Task Done Today" subtitle + 2 crisp pill buttons (`+ Add Task`, `Calendar` / `Tasks`).
//! Right column: subtle 1px-bordered dark card (`r=14`, fill ~4% white, border ~10% white)
//! listing tasks cleanly (or centered muted "No tasks."), or compact Calendar Week view when toggled.

use chrono::{Datelike, Duration};

use crate::render::compositor::{squircle_path, Align, LayerFx, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{
    checkbox, draw_text_field, fill_circle, icon_button, is_hot, mix, put_text, put_text_tnum,
    rolling_text, row_hover, scroll_window, separator, Ui,
};
use crate::render::pages::{CalView, PageAction};
use crate::render::tokens::{colors, expanded_layout as el, header_layout as hl, page_layout as pl, todo_layout as tl, Rgba, TextStyle};
use crate::render::ui_expanded::{truncate_chars, ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::todo::{can_toggle, display_order, items_on, week_start, DayItem};

const WEEKDAYS_MON: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const WEEKDAYS_SUN: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const CARD_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.04);
const CARD_BORDER: Rgba = Rgba::hex(0xFFFFFF, 0.10);
const PILL_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.05);
const PILL_BORDER: Rgba = Rgba::hex(0xFFFFFF, 0.14);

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

fn draw_bordered_card(
    comp: &NativeCompositor,
    r: (f32, f32, f32, f32),
    radius: f32,
    fill: Rgba,
    border: Rgba,
    alpha: f32,
) {
    comp.fill_squircle(r, radius, fill.fade(alpha));
    let bc = border.fade(alpha);
    if bc.a > 0.003 {
        if let Ok(g) = comp.path_geometry(&squircle_path((r.0 + 0.5, r.1 + 0.5, r.2 - 0.5, r.3 - 0.5), [radius; 4], 0.0)) {
            if let Ok(b) = comp.create_brush(bc.to_d2d()) {
                unsafe {
                    comp.d2d_ctx.DrawGeometry(&g, &b, 1.0, None);
                }
            }
        }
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
    let total_w = (right - left).max(200.0);
    let h = (content_bottom - content_top).max(96.0);

    let split_x = left + total_w * 0.45;
    let l_right = split_x - 8.0;
    let card_l = split_x + 2.0;
    let card_top = content_top + 4.0;
    let card_bottom = content_bottom - 5.0;

    let (done, total) = vm.pages.todo.progress_today(vm.pages.now_secs);
    let cal_mode = vm.pages.cal.view == CalView::Week && !vm.pages.input_focused;

    // ---- Left column: big bold done/total + circular calendar toggle, subtitle, 2 crisp pills
    let y0 = content_top + ((h - 90.0) * 0.5).max(2.0);
    let counter = format!("{done}/{total}");
    let counter_w = comp.measure_text(&counter, TextStyle::Display, true);
    rolling_text(
        comp,
        &ui,
        "todo.counter.roll",
        &counter,
        TextStyle::Display,
        HitRect::new(left, y0 - 2.0, (left + counter_w + 8.0).min(l_right - 30.0), y0 + 34.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        alpha,
    );

    // Circular calendar view-toggle button beside done/total.
    let cal_sz = 26.0;
    let cal_x = (left + counter_w + 12.0).min(l_right - cal_sz);
    let cal_r = HitRect::new(cal_x, y0 + 3.0, cal_x + cal_sz, y0 + 3.0 + cal_sz);
    let ch = ui.hover_t("todo.calbtn", cal_r);
    let cp = ui.spring("todo.calbtn.p", is_hot(ui.press, cal_r) as u8 as f32, MotionPreset::Press);
    let c_scale = 1.0 - (1.0 - el::PRESS_SCALE) * cp.clamp(0.0, 1.2);
    let c_center = ((cal_r.left + cal_r.right) * 0.5, (cal_r.top + cal_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, c_scale, (0.0, 0.0), 0.0, c_center), |c| {
        let bg = if cal_mode {
            colors::BLUE.with_alpha(0.24)
        } else {
            mix(PILL_FILL, colors::FILL_HOVER, ch)
        };
        let bd = if cal_mode { colors::BLUE.with_alpha(0.65) } else { PILL_BORDER };
        draw_bordered_card(c, (cal_r.left, cal_r.top, cal_r.right, cal_r.bottom), cal_sz * 0.5, bg, bd, alpha);
        icons::draw(
            c,
            Icon::Calendar,
            c_center,
            13.0,
            if cal_mode { colors::BLUE } else { mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY, ch) },
            alpha,
        );
    });
    let cal_toggle_action = if vm.pages.cal.view == CalView::Week {
        PageAction::CalMonth
    } else {
        PageAction::CalWeek
    };
    hits.page_actions.push((cal_toggle_action, cal_r));

    // Subtitle: "Task Done Today"
    put_text(
        comp,
        "Task Done Today",
        TextStyle::Body,
        HitRect::new(left, y0 + 36.0, l_right, y0 + 52.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );

    // 2 crisp pill buttons: [+ Add Task] [Calendar / Tasks]
    let btn_y = y0 + 60.0;
    let btn_h = 26.0;
    let gap = 6.0;
    let bw = ((l_right - left - gap) * 0.5).max(74.0);
    let add_r = HitRect::new(left, btn_y, left + bw, btn_y + btn_h);
    let view_r = HitRect::new(add_r.right + gap, btn_y, (add_r.right + gap + bw).min(l_right), btn_y + btn_h);

    // Pill 1: + Add Task
    let ah = ui.hover_t("todo.addbtn", add_r);
    let ap = ui.spring("todo.addbtn.p", is_hot(ui.press, add_r) as u8 as f32, MotionPreset::Press);
    let a_scale = 1.0 - (1.0 - el::PRESS_SCALE) * ap.clamp(0.0, 1.2);
    let a_center = ((add_r.left + add_r.right) * 0.5, (add_r.top + add_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, a_scale, (0.0, 0.0), 0.0, a_center), |c| {
        let bg = if vm.pages.input_focused {
            colors::BLUE.with_alpha(0.22)
        } else {
            mix(PILL_FILL, colors::FILL_HOVER, ah)
        };
        let bd = if vm.pages.input_focused { colors::BLUE.with_alpha(0.65) } else { PILL_BORDER };
        draw_bordered_card(c, (add_r.left, add_r.top, add_r.right, add_r.bottom), btn_h * 0.5, bg, bd, alpha);
        unsafe {
            fill_circle(c, add_r.left + 12.0, a_center.1, 6.0, colors::TEXT_PRIMARY, alpha);
        }
        icons::draw(c, Icon::Add, (add_r.left + 12.0, a_center.1), 8.5, colors::ISLAND_BG, alpha);
        put_text(
            c,
            "Add Task",
            TextStyle::Caption,
            HitRect::new(add_r.left + 21.0, add_r.top, add_r.right - 4.0, add_r.bottom),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha,
        );
    });
    hits.page_actions.push((PageAction::TodoField, add_r));

    // Pill 2: Calendar / Tasks view toggle
    let vh = ui.hover_t("todo.viewbtn", view_r);
    let vp = ui.spring("todo.viewbtn.p", is_hot(ui.press, view_r) as u8 as f32, MotionPreset::Press);
    let v_scale = 1.0 - (1.0 - el::PRESS_SCALE) * vp.clamp(0.0, 1.2);
    let v_center = ((view_r.left + view_r.right) * 0.5, (view_r.top + view_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, v_scale, (0.0, 0.0), 0.0, v_center), |c| {
        let bg = if cal_mode {
            colors::FILL_HOVER
        } else {
            mix(PILL_FILL, colors::FILL_HOVER, vh)
        };
        draw_bordered_card(c, (view_r.left, view_r.top, view_r.right, view_r.bottom), btn_h * 0.5, bg, PILL_BORDER, alpha);
        let ic = if cal_mode { Icon::CheckboxChecked } else { Icon::Calendar };
        let lbl = if cal_mode { "Tasks" } else { "Calendar" };
        let ink = if cal_mode { colors::TEXT_PRIMARY } else { mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY, vh) };
        icons::draw(c, ic, (view_r.left + 12.0, v_center.1), 10.5, ink, alpha);
        put_text(
            c,
            lbl,
            TextStyle::Caption,
            HitRect::new(view_r.left + 21.0, view_r.top, view_r.right - 4.0, view_r.bottom),
            ink,
            Align::Leading,
            alpha,
        );
    });
    hits.page_actions.push((cal_toggle_action, view_r));

    // ---- Right column: subtle 1px-bordered dark card (r=14, 4% white fill, 10% white border)
    draw_bordered_card(comp, (card_l, card_top, right, card_bottom), 14.0, CARD_FILL, CARD_BORDER, alpha);

    let pad = 10.0;
    let il = card_l + pad;
    let ir = right - pad;
    let it = card_top + 8.0;
    let ib = card_bottom - 8.0;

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

    if order.is_empty() && !focused {
        let cx = (l + r) * 0.5;
        let cy = (top + bottom) * 0.5;
        comp.fill_squircle((cx - 17.0, cy - 26.0, cx + 17.0, cy + 8.0), 9.0, Rgba::hex(0xFFFFFF, 0.14 * alpha));
        icons::draw(comp, Icon::CheckboxChecked, (cx, cy - 9.0), 17.0, colors::ISLAND_BG.with_alpha(0.75), alpha);
        put_text(
            comp,
            "No tasks.",
            TextStyle::Body,
            HitRect::new(l, cy + 12.0, r, cy + 30.0),
            colors::TEXT_TERTIARY,
            Align::Center,
            alpha,
        );
        return;
    }

    let row_h = 24.0;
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
        if row + 1 < shown {
            separator(comp, l + 24.0, r - 2.0, y + row_h - 0.5, alpha);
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
        put_text_tnum(
            comp,
            &date.day().to_string(),
            TextStyle::Caption,
            HitRect::new(x0, num_cy - 7.0, x0 + cell_w, num_cy + 7.0),
            tc,
            Align::Center,
            alpha,
        );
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
