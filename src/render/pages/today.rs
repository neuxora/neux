//! Page 6 - Today: Windows notifications feed (privacy-aware) + "This Week" agenda.

use chrono::NaiveDate;

use crate::platform::notifications::{redact, NotificationItem, ACCESS_DENIED};
use crate::render::ui_expanded::{truncate_chars, HitRect};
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

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    view: &TodayView,
    hover: Option<(f32, f32)>,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) -> TodayHits {
    use crate::render::tokens::{colors, today_layout as tl};
    use crate::render::ui_expanded::{draw_label, draw_pill_button, fill_rrect};

    let mut hits = TodayHits::default();
    let pad = 18.0;
    let left = pill.left + pad;
    let right = pill.right() - pad;
    let col_w = (right - left - tl::COL_GAP) * 0.5;
    let top = content_top + tl::TOP_PAD;
    let lcol = (left, left + col_w);
    let rcol = (right - col_w, right);
    let body_top = top + tl::HEADER_H + 6.0;
    let rows = (((content_bottom - body_top) + tl::ROW_GAP) / (tl::ROW_H + tl::ROW_GAP)).floor().max(1.0) as usize;
    let body_rect = |c: (f32, f32)| HitRect::new(c.0, body_top, c.1, content_bottom);

    unsafe {
        // --- Notifications column
        draw_label(
            comp,
            "Notifications",
            &comp.formats.expanded_subtitle,
            HitRect::new(lcol.0, top, lcol.1 - tl::CLEAR_W, top + tl::HEADER_H),
            colors::TEXT_PRIMARY,
            alpha,
        );
        if view.feed_enabled && !view.notifications.is_empty() {
            hits.clear = HitRect::new(lcol.1 - tl::CLEAR_W, top, lcol.1, top + tl::HEADER_H);
            draw_pill_button(comp, hits.clear, "Clear", hover, alpha, false);
        }

        if !view.feed_enabled {
            draw_label(comp, "Notifications are turned off", &comp.formats.caption_center, body_rect(lcol), colors::TEXT_MUTED, alpha);
        } else if view.access_denied {
            draw_label(
                comp,
                "Access denied.\nAllow in Windows Settings > Privacy > Notifications.",
                &comp.formats.caption_center,
                body_rect(lcol),
                colors::ACCENT_AMBER,
                alpha,
            );
        } else if view.notifications.is_empty() {
            draw_label(comp, "No new notifications", &comp.formats.caption_center, body_rect(lcol), colors::TEXT_MUTED, alpha);
        } else {
            for (i, n) in view.notifications.iter().take(rows).enumerate() {
                let y = body_top + i as f32 * (tl::ROW_H + tl::ROW_GAP);
                let r = HitRect::new(lcol.0, y, lcol.1, y + tl::ROW_H);
                fill_rrect(comp, r, tl::ROW_RADIUS, colors::SURFACE_ELEVATED, alpha);
                let (a, b) = notif_lines(n);
                two_lines(comp, r, &truncate_chars(&a, tl::TEXT_MAX_CHARS), &truncate_chars(&b, tl::TEXT_MAX_CHARS), alpha);
            }
        }

        // --- This Week column
        draw_label(
            comp,
            "This Week",
            &comp.formats.expanded_subtitle,
            HitRect::new(rcol.0, top, rcol.1, top + tl::HEADER_H),
            colors::TEXT_PRIMARY,
            alpha,
        );
        if view.agenda.is_empty() {
            draw_label(comp, "Nothing scheduled", &comp.formats.caption_center, body_rect(rcol), colors::TEXT_MUTED, alpha);
        } else {
            for (i, l) in view.agenda.iter().take(rows).enumerate() {
                let y = body_top + i as f32 * (tl::ROW_H + tl::ROW_GAP);
                let r = HitRect::new(rcol.0, y, rcol.1, y + tl::ROW_H);
                fill_rrect(comp, r, tl::ROW_RADIUS, colors::SURFACE_ELEVATED, alpha);
                two_lines(
                    comp,
                    r,
                    &truncate_chars(&l.title, tl::TEXT_MAX_CHARS),
                    &format!("{} - {}", l.day, l.time),
                    alpha,
                );
            }
        }
    }
    hits
}

#[cfg(windows)]
unsafe fn two_lines(comp: &crate::render::compositor::NativeCompositor, r: HitRect, a: &str, b: &str, alpha: f32) {
    use crate::render::tokens::colors;
    use crate::render::ui_expanded::draw_label;
    draw_label(
        comp,
        a,
        &comp.formats.caption,
        HitRect::new(r.left + 10.0, r.top + 3.0, r.right - 8.0, r.top + 18.0),
        colors::TEXT_PRIMARY,
        alpha,
    );
    draw_label(
        comp,
        b,
        &comp.formats.caption,
        HitRect::new(r.left + 10.0, r.top + 18.0, r.right - 8.0, r.bottom - 2.0),
        colors::TEXT_MUTED,
        alpha,
    );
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
    fn privacy_toggle_hides_content_in_view() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let mut s = TodaySettings::default();
        let v = build_view(&[n("hi")], &s, 1, vec![], today);
        assert_eq!(notif_lines(&v.notifications[0]), ("Mail - Boss".to_string(), "hi".to_string()));
        s.notification_preview = false;
        let v = build_view(&[n("hi")], &s, 1, vec![], today);
        assert_eq!(notif_lines(&v.notifications[0]), ("Mail".to_string(), "Content hidden".to_string()));
        assert!(!v.access_denied);
        assert!(build_view(&[], &s, ACCESS_DENIED, vec![], today).access_denied);
    }
}
