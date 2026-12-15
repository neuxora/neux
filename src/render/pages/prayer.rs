//! Page 8 - Prayer Times: five daily prayers, next-prayer highlight + live countdown.

use chrono::NaiveDateTime;

use crate::services::prayer_runtime::{fmt_countdown, NextPrayer, PrayerDay, PRAYER_NAMES};
use crate::services::store::PrayerSettings;

pub struct PrayerView {
    pub enabled: bool,
    /// "Jakarta - KEMENAG"
    pub header: String,
    pub rows: [(String, String); 5],
    /// Row to highlight (None when the next prayer is tomorrow's Subuh).
    pub highlight: Option<usize>,
    pub countdown: String,
    pub past_until: usize,
    /// "Ashar" and "1h 15m" (for the large countdown tile).
    pub next_name: String,
    pub next_in: String,
}

pub fn method_label(id: &str) -> String {
    id.replace('_', " ").to_uppercase()
}

pub fn build_view(s: &PrayerSettings, day: &PrayerDay, next: &NextPrayer, now: NaiveDateTime) -> PrayerView {
    let rows = std::array::from_fn(|i| (PRAYER_NAMES[i].to_string(), day.times[i].format("%H:%M").to_string()));
    let today_next = next.at.date() == day.date;
    PrayerView {
        enabled: s.enabled,
        header: format!("{} - {}", s.city, method_label(&day.method)),
        rows,
        highlight: today_next.then_some(next.idx),
        countdown: format!(
            "{} in {}{}",
            PRAYER_NAMES[next.idx],
            fmt_countdown(next.secs),
            if today_next { "" } else { " (tomorrow)" }
        ),
        past_until: day.times.iter().filter(|t| **t <= now).count(),
        next_name: PRAYER_NAMES[next.idx].to_string(),
        next_in: fmt_countdown(next.secs),
    }
}

/// Fluent glyph per prayer (Subuh, Dzuhur, Ashar, Maghrib, Isya).
pub const PRAYER_ICONS: [crate::render::icons::Icon; 5] = {
    use crate::render::icons::Icon;
    [Icon::Moon, Icon::Sun, Icon::Cloud, Icon::Brightness, Icon::Night]
};

#[cfg(windows)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    view: &PrayerView,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) {
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::{self, Icon};
    use crate::render::pages::today::list_row_bg;
    use crate::render::tokens::{colors, d4_layout as dl, icon_size, TextStyle};
    use crate::render::ui_expanded::HitRect;

    let left = pill.left + dl::INSET;
    let right = pill.right() - dl::INSET;
    let top = content_top + 2.0;
    let green = colors::GREEN;

    if !view.enabled {
        let (cx, cy) = ((left + right) * 0.5, (content_top + content_bottom) * 0.5);
        icons::draw(comp, Icon::Moon, (cx, cy - 14.0), icon_size::LEADING, colors::TEXT_TERTIARY, alpha);
        comp.text(
            "Prayer times are turned off",
            TextStyle::Caption,
            rect(left, cy + 6.0, right, cy + 24.0),
            colors::TEXT_TERTIARY.fade(alpha),
            Align::Center,
        );
        return;
    }

    // Left: leading tile + name, then the LARGE tabular countdown.
    let col_r = left + 210.0;
    let tile = (left, top + 4.0, left + dl::TILE, top + 4.0 + dl::TILE);
    comp.fill_squircle(tile, 14.0, green.fade(0.16 * alpha));
    let icon = view.highlight.map_or(Icon::Moon, |i| PRAYER_ICONS[i.min(4)]);
    icons::draw(comp, icon, (left + dl::TILE * 0.5, top + 4.0 + dl::TILE * 0.5), dl::TILE_ICON, green, alpha);
    let tx = left + dl::TILE + 12.0;
    comp.text(&view.next_name, TextStyle::Title, rect(tx, top + 6.0, col_r, top + 28.0), colors::TEXT_PRIMARY.fade(alpha), Align::Leading);
    comp.text(&view.header, TextStyle::Caption, rect(tx, top + 28.0, col_r, top + 46.0), colors::TEXT_SECONDARY.fade(alpha), Align::Leading);
    comp.text_tnum(&view.next_in, TextStyle::Display, rect(left, top + 68.0, col_r, top + 108.0), green.fade(alpha), Align::Leading);
    comp.text(&view.countdown, TextStyle::Caption, rect(left, top + 110.0, col_r, top + 128.0), colors::TEXT_TERTIARY.fade(alpha), Align::Leading);

    // Right: five 28 px rows, next prayer highlighted.
    let rl = col_r + 16.0;
    let ry = content_top + ((content_bottom - content_top) - dl::ROW_H * 5.0) * 0.5;
    for (i, (name, time)) in view.rows.iter().enumerate() {
        let y = ry + i as f32 * dl::ROW_H;
        let r = HitRect::new(rl, y, right, y + dl::ROW_H);
        let hot = view.highlight == Some(i);
        if hot {
            comp.fill_squircle((r.left, r.top, r.right, r.bottom), dl::ROW_RADIUS, green.fade(0.16 * alpha));
        } else {
            list_row_bg(comp, r, false, i < 4 && view.highlight != Some(i + 1), alpha);
        }
        let col = if hot {
            green
        } else if i < view.past_until {
            colors::TEXT_TERTIARY
        } else {
            colors::TEXT_PRIMARY
        };
        let cy = y + dl::ROW_H * 0.5;
        icons::draw(comp, PRAYER_ICONS[i.min(4)], (r.left + 18.0, cy), dl::ROW_ICON, col, alpha);
        comp.text(name, TextStyle::Body, rect(r.left + 38.0, r.top, r.left + 160.0, r.bottom), col.fade(alpha), Align::Leading);
        comp.text_tnum(time, TextStyle::Compact, rect(r.right - 90.0, r.top, r.right - 14.0, r.bottom), col.fade(alpha), Align::Trailing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::prayer_runtime::compute_day;
    use chrono::{Duration, NaiveDate};

    #[test]
    fn view_highlights_next_and_marks_tomorrow() {
        let s = PrayerSettings::default();
        let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let day = compute_day(&s, date);
        let now = day.times[1] + Duration::minutes(1);
        let next = NextPrayer { idx: 2, at: day.times[2], secs: (day.times[2] - now).num_seconds() };
        let v = build_view(&s, &day, &next, now);
        assert_eq!(v.highlight, Some(2));
        assert_eq!(v.past_until, 2);
        assert!(v.countdown.starts_with("Ashar in "));
        assert_eq!(v.next_name, "Ashar");
        assert_eq!(v.next_in, fmt_countdown(next.secs));
        assert_eq!(v.header, "Jakarta - KEMENAG");

        let late = day.times[4] + Duration::minutes(5);
        let tomorrow = NextPrayer { idx: 0, at: day.times[0] + Duration::days(1), secs: 3600 };
        let v = build_view(&s, &day, &tomorrow, late);
        assert_eq!(v.highlight, None);
        assert!(v.countdown.ends_with("(tomorrow)"));
    }
}
