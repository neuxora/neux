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
    }
}

#[cfg(windows)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    view: &PrayerView,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) {
    use crate::render::tokens::{colors, prayer_layout as pl};
    use crate::render::ui_expanded::{draw_label, fill_rrect, HitRect};

    let pad = 18.0;
    let left = pill.left + pad;
    let right = pill.right() - pad;
    let mut y = content_top + 2.0;
    unsafe {
        if !view.enabled {
            draw_label(
                comp,
                "Prayer times are turned off",
                &comp.formats.caption_center,
                HitRect::new(left, content_top, right, content_bottom),
                colors::TEXT_MUTED,
                alpha,
            );
            return;
        }
        draw_label(
            comp,
            &view.header,
            &comp.formats.caption,
            HitRect::new(left, y, right, y + pl::HEADER_H),
            colors::TEXT_MUTED,
            alpha,
        );
        y += pl::HEADER_H;
        draw_label(
            comp,
            &view.countdown,
            &comp.formats.expanded_title,
            HitRect::new(left, y, right, y + pl::COUNTDOWN_H),
            colors::ACCENT_GREEN,
            alpha,
        );
        y += pl::COUNTDOWN_H + 6.0;
        for (i, (name, time)) in view.rows.iter().enumerate() {
            let r = HitRect::new(left, y, right, y + pl::ROW_H);
            let hot = view.highlight == Some(i);
            fill_rrect(
                comp,
                r,
                pl::ROW_RADIUS,
                if hot { colors::SEGMENT_ACTIVE } else { colors::SURFACE_ELEVATED },
                alpha,
            );
            let col = if hot {
                colors::ACCENT_GREEN
            } else if i < view.past_until {
                colors::TEXT_MUTED
            } else {
                colors::TEXT_PRIMARY
            };
            draw_label(
                comp,
                name,
                &comp.formats.caption,
                HitRect::new(r.left + 14.0, r.top + 4.0, r.left + 160.0, r.bottom - 2.0),
                col,
                alpha,
            );
            draw_label(
                comp,
                time,
                &comp.formats.caption_right,
                HitRect::new(r.right - 90.0, r.top + 4.0, r.right - 14.0, r.bottom - 2.0),
                col,
                alpha,
            );
            y += pl::ROW_H + pl::ROW_GAP;
        }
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
        assert_eq!(v.header, "Jakarta - KEMENAG");

        let late = day.times[4] + Duration::minutes(5);
        let tomorrow = NextPrayer { idx: 0, at: day.times[0] + Duration::days(1), secs: 3600 };
        let v = build_view(&s, &day, &tomorrow, late);
        assert_eq!(v.highlight, None);
        assert!(v.countdown.ends_with("(tomorrow)"));
    }
}
