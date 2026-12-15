//! Page 6 - Today: Windows notifications feed (privacy-aware) + "This Week" agenda.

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
    hovered: bool,
    separator: bool,
    alpha: f32,
) {
    use crate::render::tokens::{colors, d4_layout as dl};
    if hovered {
        comp.fill_squircle((r.left, r.top, r.right, r.bottom), dl::ROW_RADIUS, colors::FILL.fade(alpha));
    } else if separator {
        comp.fill_squircle(
            (r.left + dl::ROW_RADIUS, r.bottom - 1.0, r.right - dl::ROW_RADIUS, r.bottom),
            0.0,
            colors::SEPARATOR.fade(alpha),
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
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::{self, Icon};
    use crate::render::tokens::{colors, d4_layout as dl, icon_size, today_layout as tl, TextStyle};

    let mut hits = TodayHits::default();
    let left = pill.left + dl::INSET;
    let right = pill.right() - dl::INSET;
    let col_w = (right - left - tl::COL_GAP) * 0.5;
    let top = content_top + tl::TOP_PAD;
    let lcol = (left, left + col_w);
    let rcol = (right - col_w, right);
    let body_top = top + 30.0;
    let rows = (((content_bottom - body_top) / dl::ROW_H).floor().max(1.0) as usize).min(dl::MAX_ROWS);
    let hot = |r: HitRect| hover.is_some_and(|(x, y)| r.contains(x, y));
    let row_rect = |c: (f32, f32), i: usize| {
        let y = body_top + i as f32 * dl::ROW_H;
        HitRect::new(c.0, y, c.1, y + dl::ROW_H)
    };
    // Centered empty / status message with a glyph above it.
    let empty = |c: (f32, f32), icon: Icon, msg: &str, col: crate::render::tokens::Rgba| {
        let cx = (c.0 + c.1) * 0.5;
        let cy = (body_top + content_bottom) * 0.5 - 8.0;
        icons::draw(comp, icon, (cx, cy - 14.0), icon_size::LEADING, col, alpha);
        comp.text(msg, TextStyle::Caption, rect(c.0, cy + 6.0, c.1, cy + 24.0), col.fade(alpha), Align::Center);
    };
    let header = |c: (f32, f32), icon: Icon, title: &str, right_pad: f32| {
        icons::draw(comp, icon, (c.0 + 7.0, top + 12.0), icon_size::INLINE, colors::TEXT_SECONDARY, alpha);
        comp.text(title, TextStyle::Title, rect(c.0 + 22.0, top, c.1 - right_pad, top + 24.0), colors::TEXT_PRIMARY.fade(alpha), Align::Leading);
    };

    // --- Notifications column
    header(lcol, Icon::Bell, "Notifications", 70.0);
    if view.feed_enabled && !view.notifications.is_empty() {
        let c = HitRect::new(lcol.1 - 62.0, top + 1.0, lcol.1, top + 23.0);
        hits.clear = c;
        let fill = if hot(c) { colors::FILL_HOVER } else { colors::FILL };
        comp.fill_squircle((c.left, c.top, c.right, c.bottom), 11.0, fill.fade(alpha));
        icons::draw(comp, Icon::Delete, (c.left + 14.0, top + 12.0), 12.0, colors::TEXT_SECONDARY, alpha);
        comp.text("Clear", TextStyle::Caption, rect(c.left + 24.0, c.top, c.right - 4.0, c.bottom), colors::TEXT_SECONDARY.fade(alpha), Align::Leading);
    }
    if !view.feed_enabled {
        empty(lcol, Icon::Bell, "Notifications are turned off", colors::TEXT_TERTIARY);
    } else if view.access_denied {
        empty(lcol, Icon::Bell, "Allow in Windows Settings > Privacy > Notifications", colors::ORANGE);
    } else if view.notifications.is_empty() {
        empty(lcol, Icon::Bell, "No new notifications", colors::TEXT_TERTIARY);
    } else {
        for (i, n) in view.notifications.iter().take(rows).enumerate() {
            let r = row_rect(lcol, i);
            list_row_bg(comp, r, hot(r), i + 1 < rows.min(view.notifications.len()), alpha);
            let cy = (r.top + r.bottom) * 0.5;
            let tile = (r.left + 8.0, cy - 11.0, r.left + 30.0, cy + 11.0);
            comp.fill_squircle(tile, 7.0, app_accent(&n.app_name).fade(0.9 * alpha));
            comp.text(
                &app_initial(&n.app_name),
                TextStyle::Caption,
                rect(tile.0, tile.1, tile.2, tile.3),
                colors::ISLAND_BG.fade(alpha),
                Align::Center,
            );
            let (a, b) = notif_lines(n);
            let tx = r.left + 40.0;
            comp.text(&a, TextStyle::Body, rect(tx, r.top + 1.0, r.right - 8.0, r.top + 17.0), colors::TEXT_PRIMARY.fade(alpha), Align::Leading);
            comp.text(&b, TextStyle::Caption, rect(tx, r.top + 16.0, r.right - 8.0, r.bottom - 1.0), colors::TEXT_TERTIARY.fade(alpha), Align::Leading);
        }
    }

    // --- This Week column
    header(rcol, Icon::Calendar, "This Week", 0.0);
    if view.agenda.is_empty() {
        empty(rcol, Icon::Calendar, "Nothing scheduled", colors::TEXT_TERTIARY);
    } else {
        for (i, l) in view.agenda.iter().take(rows).enumerate() {
            let r = row_rect(rcol, i);
            list_row_bg(comp, r, hot(r), i + 1 < rows.min(view.agenda.len()), alpha);
            let cy = (r.top + r.bottom) * 0.5;
            icons::draw(comp, Icon::Calendar, (r.left + 16.0, cy), dl::ROW_ICON, colors::TEXT_SECONDARY, alpha);
            comp.text(&l.title, TextStyle::Body, rect(r.left + 34.0, r.top, r.right - 112.0, r.bottom), colors::TEXT_PRIMARY.fade(alpha), Align::Leading);
            comp.text_tnum(
                &format!("{} {}", l.day, l.time),
                TextStyle::Caption,
                rect(r.right - 108.0, r.top, r.right - 10.0, r.bottom),
                colors::TEXT_SECONDARY.fade(alpha),
                Align::Trailing,
            );
        }
    }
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
    fn app_tile_glyph_and_accent_are_stable() {
        assert_eq!(app_initial("mail"), "M");
        assert_eq!(app_initial("  \u{1F4E7}x"), "X");
        assert_eq!(app_initial(""), "?");
        let (a, b) = (app_accent("Mail"), app_accent("Mail"));
        assert_eq!((a.r, a.g, a.b), (b.r, b.g, b.b));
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
