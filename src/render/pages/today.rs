//! Page 6 - Today: clean 2-column split with faint vertical hairline:
//! Left column: Windows notifications feed (or centered check circle + "No new notifications").
//! Right column: "THIS WEEK" uppercase micro-header + 7-day strip (today in solid blue circle) +
//! subtle 1px-bordered dark summary card.

use chrono::NaiveDate;

use crate::platform::notifications::{redact, NotificationItem, ACCESS_DENIED};
use crate::render::ui_expanded::HitRect;
use crate::services::agenda::{bucket_week, week_lines, AgendaItem, AgendaLine};
use crate::services::store::TodaySettings;

pub struct TodayView {
    /// Already privacy-redacted.
    pub notifications: Vec<NotificationItem>,
    pub feed_enabled: bool,
    pub access_denied: bool,
    pub agenda: Vec<AgendaLine>,
}

#[derive(Debug, Clone, Default)]
pub struct TodayHits {
    pub clear: HitRect,
    /// Notifications list: (area, max scroll).
    pub scroll_area: Option<(HitRect, usize)>,
}

pub fn build_view(
    notifs: &[NotificationItem],
    settings: &TodaySettings,
    access: u8,
    agenda_items: Vec<AgendaItem>,
    today: NaiveDate,
) -> TodayView {
    use crate::render::tokens::today_layout::AGENDA_MAX_LINES;
    TodayView {
        notifications: notifs
            .iter()
            .map(|n| redact(n, settings.notification_preview))
            .collect(),
        feed_enabled: settings.notifications,
        access_denied: access == ACCESS_DENIED,
        agenda: week_lines(&bucket_week(agenda_items, today), today, AGENDA_MAX_LINES),
    }
}

/// (primary, secondary) lines for one (already redacted) notification row.
pub fn notif_lines(item: &NotificationItem) -> (String, String) {
    if item.body.is_empty() {
        // Redacted: show only the app name.
        (item.app_name.clone(), "Content hidden".to_string())
    } else {
        (format!("{} - {}", item.app_name, item.title), item.body.clone())
    }
}

/// Borderless list row background (design-spec §6): hover = FILL r=10, otherwise a 0.08 separator
/// along the bottom edge.
#[cfg(windows)]
pub(crate) fn list_row_bg(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    hover_t: f32,
    separator: bool,
    alpha: f32,
) {
    use crate::render::tokens::{colors, d4_layout as dl};
    let h = hover_t.clamp(0.0, 1.0);
    if h > 0.01 {
        comp.fill_squircle((r.left, r.top, r.right, r.bottom), dl::ROW_RADIUS, colors::FILL.fade(alpha * h));
    }
    if separator && h < 0.99 {
        comp.fill_squircle(
            (r.left + dl::ROW_RADIUS, r.bottom - 1.0, r.right - dl::ROW_RADIUS, r.bottom),
            0.0,
            colors::SEPARATOR.fade(alpha * (1.0 - h)),
        );
    }
}

/// Stable accent for an app name (notification tile color).
pub fn app_accent(name: &str) -> crate::render::tokens::Rgba {
    use crate::render::tokens::colors as c;
    let palette = [c::BLUE, c::GREEN, c::ORANGE, c::PINK, c::PURPLE, c::CYAN, c::YELLOW];
    let h = name.bytes().fold(5381u32, |a, b| a.wrapping_mul(33) ^ b as u32);
    palette[h as usize % palette.len()]
}

/// Upper-case first letter of an app name (tile glyph), `?` when empty.
pub fn app_initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map_or("?".to_string(), |c| c.to_uppercase().to_string())
}

/// Shared 7-day Monday..Sunday strip with today in a solid blue disc (reused by Widgets `This Week`).
#[cfg(windows)]
pub(crate) unsafe fn draw_week_strip(
    comp: &crate::render::compositor::NativeCompositor,
    left: f32,
    right: f32,
    top: f32,
    today: NaiveDate,
    alpha: f32,
) {
    use chrono::{Datelike, Duration};
    use crate::render::compositor::{rect, Align};
    use crate::render::pages::common::fill_circle;
    use crate::render::tokens::{colors, TextStyle};

    const DAYS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
    let offset = today.weekday().num_days_from_monday() as i64;
    let monday = today - Duration::days(offset);
    let cell_w = (right - left) / 7.0;

    for (i, label) in DAYS.iter().enumerate() {
        let date = monday + Duration::days(i as i64);
        let x0 = left + i as f32 * cell_w;
        let x1 = x0 + cell_w;
        let cx = (x0 + x1) * 0.5;

        comp.text(
            label,
            TextStyle::Caption,
            rect(x0, top, x1, top + 13.0),
            colors::TEXT_TERTIARY.fade(alpha),
            Align::Center,
        );

        let num_cy = top + 22.0;
        let is_today = date == today;
        if is_today {
            fill_circle(comp, cx, num_cy, 9.5, colors::BLUE, alpha);
        }
        let num_col = if is_today {
            colors::TEXT_PRIMARY
        } else if date < today {
            colors::TEXT_TERTIARY
        } else {
            colors::TEXT_PRIMARY
        };
        comp.text_tnum(
            &date.day().to_string(),
            TextStyle::Compact,
            rect(x0, num_cy - 8.0, x1, num_cy + 8.0),
            num_col.fade(alpha),
            Align::Center,
        );
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    view: &TodayView,
    ui: &crate::render::pages::common::Ui<'_>,
    scroll: usize,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) -> TodayHits {
    use crate::render::compositor::{rect, squircle_path, Align};
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::{fill_circle, stroke_circle};
    use crate::render::tokens::{colors, d4_layout as dl, header_layout as hl, Rgba, TextStyle};

    let mut hits = TodayHits::default();
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let total_w = (right - left).max(200.0);
    let h = (content_bottom - content_top).max(88.0);
    let y0 = content_top + ((h - 94.0) * 0.5).max(1.0);

    let div_x = left + total_w * 0.48;
    let l_right = div_x - 10.0;
    let r_left = div_x + 12.0;

    // Faint 1px vertical hairline divider.
    comp.fill_squircle(
        (div_x, y0 + 2.0, div_x + 1.0, (y0 + 92.0).min(content_bottom - 4.0)),
        0.0,
        Rgba::hex(0xFFFFFF, 0.10 * alpha),
    );

    // ---- Left column: Notifications feed or centered caught-up state
    let draw_empty_left = |icon_check: bool, title: &str, sub: &str, col: Rgba| {
        let cx = (left + l_right) * 0.5;
        let cy = content_top + h * 0.5;
        if icon_check {
            unsafe {
                stroke_circle(comp, cx, cy - 22.0, 12.0, 1.4, colors::TEXT_TERTIARY, alpha);
            }
            icons::check(comp, (cx, cy - 22.0), 11.0, 1.0, colors::TEXT_SECONDARY, alpha);
        } else {
            icons::draw(comp, Icon::Bell, (cx, cy - 22.0), 20.0, col, alpha);
        }
        comp.text(
            title,
            TextStyle::Title,
            rect(left, cy - 2.0, l_right, cy + 16.0),
            colors::TEXT_PRIMARY.fade(alpha),
            Align::Center,
        );
        comp.text(
            sub,
            TextStyle::Caption,
            rect(left, cy + 16.0, l_right, cy + 32.0),
            colors::TEXT_TERTIARY.fade(alpha),
            Align::Center,
        );
    };

    if !view.feed_enabled {
        draw_empty_left(false, "Notifications off", "Enable in Settings", colors::TEXT_TERTIARY);
    } else if view.access_denied {
        draw_empty_left(false, "Access needed", "Allow in Windows Privacy Settings", colors::ORANGE);
    } else if view.notifications.is_empty() {
        draw_empty_left(true, "No new notifications", "You're all caught up", colors::TEXT_TERTIARY);
    } else {
        comp.text(
            "NOTIFICATIONS",
            TextStyle::Caption,
            rect(left, y0, l_right - 54.0, y0 + 16.0),
            colors::TEXT_TERTIARY.fade(alpha),
            Align::Leading,
        );
        let c = HitRect::new(l_right - 52.0, y0 - 2.0, l_right, y0 + 18.0);
        hits.clear = c;
        let fill = crate::render::pages::common::mix(colors::FILL, colors::FILL_HOVER, ui.hover_t("today.clear", c));
        comp.fill_squircle((c.left, c.top, c.right, c.bottom), 9.0, fill.fade(alpha));
        comp.text(
            "Clear",
            TextStyle::Caption,
            rect(c.left, c.top, c.right, c.bottom),
            colors::TEXT_SECONDARY.fade(alpha),
            Align::Center,
        );

        let body_top = y0 + 20.0;
        let row_h = 24.0;
        let rows = (((content_bottom - 4.0 - body_top) / row_h).floor().max(1.0) as usize).min(3);
        let shown = view.notifications.len().min(rows);
        let (start, max) = crate::render::pages::common::scroll_window(scroll, view.notifications.len(), shown);
        hits.scroll_area = Some((HitRect::new(left, body_top, l_right, body_top + shown as f32 * row_h), max));
        for (i, n) in view.notifications.iter().skip(start).take(shown).enumerate() {
            let y = body_top + i as f32 * row_h;
            let r = HitRect::new(left, y, l_right, y + row_h);
            list_row_bg(comp, r, ui.hover_t(&format!("today.row{i}"), r), i + 1 < shown, alpha);
            let cy = (r.top + r.bottom) * 0.5;
            let tile = (r.left + 6.0, cy - 9.0, r.left + 24.0, cy + 9.0);
            if let Some(bmp) = comp.resolve_notif_icon(&n.app_name) {
                comp.draw_bitmap_rounded(&bmp, tile, 5.0, alpha);
            } else {
                comp.fill_squircle(tile, 6.0, app_accent(&n.app_name).fade(0.9 * alpha));
                crate::render::icons::draw(
                    comp,
                    crate::render::icons::Icon::Bell,
                    ((tile.0 + tile.2) * 0.5, cy),
                    11.0,
                    colors::TEXT_PRIMARY,
                    alpha,
                );
            }
            let (a, b) = notif_lines(n);
            let tx = r.left + 32.0;
            comp.text(
                &a,
                TextStyle::Caption,
                rect(tx, r.top + 1.0, r.right - 4.0, r.top + 14.0),
                colors::TEXT_PRIMARY.fade(alpha),
                Align::Leading,
            );
            comp.text(
                &b,
                TextStyle::Caption,
                rect(tx, r.top + 13.0, r.right - 4.0, r.bottom - 1.0),
                colors::TEXT_TERTIARY.fade(alpha),
                Align::Leading,
            );
        }
    }

    // ---- Right column: THIS WEEK + 7-day strip + subtle 1px-bordered dark summary card
    comp.text(
        "THIS WEEK",
        TextStyle::Caption,
        rect(r_left, y0, right, y0 + 14.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );

    let today = chrono::Local::now().date_naive();
    unsafe {
        draw_week_strip(comp, r_left - 2.0, right + 2.0, y0 + 16.0, today, alpha);
    }

    // Bottom summary card (r=12, 4% white fill, 10% white border).
    let card_t = y0 + 54.0;
    let card_b = (y0 + 94.0).min(content_bottom - 4.0);
    let card_r = (r_left, card_t, right, card_b);
    comp.fill_squircle(card_r, 12.0, Rgba::hex(0xFFFFFF, 0.04 * alpha));
    if let Ok(g) = comp.path_geometry(&squircle_path((card_r.0 + 0.5, card_r.1 + 0.5, card_r.2 - 0.5, card_r.3 - 0.5), [12.0; 4], 0.0)) {
        if let Ok(b) = comp.create_brush(Rgba::hex(0xFFFFFF, 0.10 * alpha).to_d2d()) {
            unsafe {
                comp.d2d_ctx.DrawGeometry(&g, &b, 1.0, None);
            }
        }
    }

    let (dot_col, headline, subline) = if let Some(first) = view.agenda.first() {
        let extra = view.agenda.len().saturating_sub(1);
        let sub = if extra > 0 {
            format!("{} {} \u{00B7} +{} more", first.day, first.time, extra)
        } else {
            format!("{} {}", first.day, first.time)
        };
        (colors::BLUE, first.title.clone(), sub)
    } else {
        (colors::GREEN, "No tasks left today".to_string(), "Enjoy the rest of your day".to_string())
    };

    let text_l = r_left + 12.0;
    let text_r = right - 22.0;
    let mid_y = (card_t + card_b) * 0.5;
    unsafe {
        fill_circle(comp, text_l + 3.5, card_t + 13.5, 3.5, dot_col, alpha);
    }
    comp.text(
        &headline,
        TextStyle::Compact,
        rect(text_l + 12.0, card_t + 5.0, text_r, card_t + 22.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    comp.text(
        &subline,
        TextStyle::Caption,
        rect(text_l, card_t + 22.0, text_r, card_b - 4.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );
    icons::draw(comp, Icon::ChevronRight, (right - 12.0, mid_y), dl::ROW_ICON - 4.0, colors::TEXT_TERTIARY, alpha);

    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(body: &str) -> NotificationItem {
        NotificationItem {
            id: "1".into(),
            app_name: "Mail".into(),
            title: "Boss".into(),
            body: body.into(),
            timestamp: 0,
        }
    }

    #[test]
    fn privacy_redaction_and_lines() {
        let mut s = TodaySettings::default();
        s.notification_preview = false;
        let v = build_view(&[n("secret")], &s, 0, Vec::new(), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
        assert_eq!(notif_lines(&v.notifications[0]), ("Mail".to_string(), "Content hidden".to_string()));
        s.notification_preview = true;
        let v = build_view(&[n("hi")], &s, 0, Vec::new(), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
        assert_eq!(notif_lines(&v.notifications[0]), ("Mail - Boss".to_string(), "hi".to_string()));
    }

    #[test]
    fn app_initial_and_accent() {
        assert_eq!(app_initial("Slack"), "S");
        assert_eq!(app_initial("  1Password"), "1");
        assert_eq!(app_initial(""), "?");
        let a = app_accent("Mail");
        let b = app_accent("Mail");
        assert_eq!((a.r, a.g, a.b), (b.r, b.g, b.b));
    }
}
