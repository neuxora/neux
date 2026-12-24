//! Page 6 - Today. Left: Windows notifications (or a caught-up state). Right: the 7-day strip with
//! today on a blue disc, then the next event marked by a calendar-coloured bar.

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

        let num_cy = top + 25.0;
        let is_today = date == today;
        if is_today {
            fill_circle(comp, cx, num_cy, 10.5, colors::BLUE, alpha);
        }
        let num_col = if is_today {
            colors::TEXT_PRIMARY
        } else if date < today {
            colors::TEXT_TERTIARY
        } else {
            colors::TEXT_PRIMARY
        };
        let num = || {
            comp.text_tnum(
                &date.day().to_string(),
                TextStyle::Compact,
                rect(x0, num_cy - 8.0, x1, num_cy + 8.0),
                num_col.fade(alpha),
                Align::Center,
            )
        };
        // White on the blue disc in every theme.
        if is_today { comp.with_light_ink_remap(false, num) } else { num() }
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
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::Icon;
    use crate::render::pages::common::{empty_state, pill_button, row_hover, scroll_window};
    use crate::render::tokens::{colors, header_layout as hl, TextStyle};

    let mut hits = TodayHits::default();
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let l_right = left + (right - left).max(200.0) * 0.49;
    let r_left = l_right + 24.0;
    let y0 = content_top + 4.0;

    let empty = |icon: Icon, title: &str, sub: &str, col| {
        empty_state(comp, HitRect::new(left, content_top, l_right, content_bottom), icon, title, sub, col, alpha);
    };

    if !view.feed_enabled {
        empty(Icon::Bell, "Notifications Off", "Turn them on in Settings", colors::TEXT_SECONDARY);
    } else if view.access_denied {
        empty(Icon::Bell, "Access Needed", "Allow in Windows privacy settings", colors::ORANGE);
    } else if view.notifications.is_empty() {
        empty(Icon::Check, "No Notifications", "You're all caught up", colors::TEXT_SECONDARY);
    } else {
        comp.text(
            "Notifications",
            TextStyle::Body,
            rect(left, y0, l_right - 54.0, y0 + 16.0),
            colors::TEXT_SECONDARY.fade(alpha),
            Align::Leading,
        );
        hits.clear = HitRect::new(l_right - 48.0, y0 - 2.0, l_right, y0 + 18.0);
        pill_button(comp, ui, "today.clear", hits.clear, None, "Clear", None, alpha);

        let body_top = y0 + 23.0;
        let row_h = 36.0;
        let rows = (((content_bottom - body_top) / row_h).floor().max(1.0) as usize).min(3);
        let shown = view.notifications.len().min(rows);
        let (start, max) = scroll_window(scroll, view.notifications.len(), shown);
        hits.scroll_area = Some((HitRect::new(left, body_top, l_right, body_top + shown as f32 * row_h), max));
        for (i, n) in view.notifications.iter().skip(start).take(shown).enumerate() {
            let y = body_top + i as f32 * row_h;
            let r = HitRect::new(left - 6.0, y, l_right, y + row_h);
            row_hover(comp, ui, &format!("today.row{i}"), r, alpha);
            let cy = (r.top + r.bottom) * 0.5;
            let tile = (r.left + 6.0, cy - 12.0, r.left + 30.0, cy + 12.0);
            if let Some(bmp) = comp.resolve_notif_icon(&n.app_name) {
                comp.draw_bitmap_rounded(&bmp, tile, 6.5, alpha);
            } else {
                let bg = app_accent(&n.app_name);
                comp.fill_squircle(tile, 7.0, bg.fade(alpha));
                comp.with_light_ink_remap(false, || {
                    crate::render::icons::draw(
                        comp,
                        crate::render::icons::Icon::Bell,
                        ((tile.0 + tile.2) * 0.5, cy),
                        13.0,
                        crate::render::pages::common::on_fill(bg),
                        alpha,
                    )
                });
            }
            let (a, b) = notif_lines(n);
            let tx = r.left + 39.0;
            comp.text(
                &a,
                TextStyle::Compact,
                rect(tx, r.top + 3.0, r.right - 4.0, r.top + 18.0),
                colors::TEXT_PRIMARY.fade(alpha),
                Align::Leading,
            );
            comp.text(
                &b,
                TextStyle::Caption,
                rect(tx, r.top + 18.0, r.right - 4.0, r.bottom - 3.0),
                colors::TEXT_SECONDARY.fade(alpha),
                Align::Leading,
            );
        }
    }

    // ---- Right column
    comp.text(
        "This week",
        TextStyle::Body,
        rect(r_left, y0, right, y0 + 16.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    let today = chrono::Local::now().date_naive();
    unsafe {
        draw_week_strip(comp, r_left - 5.0, right + 5.0, y0 + 23.0, today, alpha);
    }

    let (bar, headline, subline) = if let Some(first) = view.agenda.first() {
        let extra = view.agenda.len().saturating_sub(1);
        let sub = if extra > 0 {
            format!("{} {}, {} more", first.day, first.time, extra)
        } else {
            format!("{} {}", first.day, first.time)
        };
        (colors::BLUE, first.title.clone(), sub)
    } else {
        (colors::GREEN, "Nothing left today".to_string(), "Enjoy the rest of your day".to_string())
    };
    let et = y0 + 76.0;
    comp.fill_squircle((r_left, et + 1.0, r_left + 3.5, et + 33.0), 1.75, bar.fade(alpha));
    comp.text(
        &headline,
        TextStyle::Compact,
        rect(r_left + 11.0, et, right, et + 17.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    comp.text(
        &subline,
        TextStyle::Caption,
        rect(r_left + 11.0, et + 18.0, right, et + 33.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );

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
