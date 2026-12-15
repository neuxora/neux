//! Page 8 - Prayer Times: 2-column split with faint vertical hairline:
//! Left column: "Next" / "Next, tomorrow" + sky-blue city, bold prayer name, time + sky-blue countdown, progress bar.
//! Right column: glowing cyan-to-purple sky-arc curve with soft under-glow & glowing sun/moon orb
//! + all 5 prayers horizontally below the baseline.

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
fn parse_hhmm_mins(s: &str) -> Option<f32> {
    let mut parts = s.split(':');
    let h: f32 = parts.next()?.trim().parse().ok()?;
    let m: f32 = parts.next()?.trim().parse().ok()?;
    Some(h * 60.0 + m)
}

#[cfg(windows)]
fn parse_countdown_mins(s: &str) -> f32 {
    let mut total = 0.0f32;
    for tok in s.split_whitespace() {
        if let Some(h) = tok.strip_suffix('h') {
            total += h.parse::<f32>().unwrap_or(0.0) * 60.0;
        } else if let Some(m) = tok.strip_suffix('m') {
            total += m.parse::<f32>().unwrap_or(0.0);
        } else if let Some(sec) = tok.strip_suffix('s') {
            total += sec.parse::<f32>().unwrap_or(0.0) / 60.0;
        }
    }
    total
}

#[cfg(windows)]
fn arc_color(u: f32) -> crate::render::tokens::Rgba {
    use crate::render::pages::common::mix;
    use crate::render::tokens::Rgba;
    let cyan = Rgba::hex(0x38BDF8, 1.0);
    let blue = Rgba::hex(0x3B82F6, 1.0);
    let purple = Rgba::hex(0xA855F7, 1.0);
    let u = u.clamp(0.0, 1.0);
    if u < 0.5 {
        mix(cyan, blue, u * 2.0)
    } else {
        mix(blue, purple, (u - 0.5) * 2.0)
    }
}

/// Reusable glowing cyan-to-purple sky-arc with soft under-glow, optional prayer dots, and glowing sun/moon orb.
/// Used by both the Prayer page and the Widgets Next-Prayer card.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_sky_arc(
    comp: &crate::render::compositor::NativeCompositor,
    left: f32,
    right: f32,
    base_y: f32,
    arc_h: f32,
    orb_u: f32,
    prayer_us: Option<&[f32; 5]>,
    alpha: f32,
) {
    use crate::render::pages::common::fill_circle;
    use crate::render::tokens::Rgba;

    let w = (right - left).max(20.0);
    let y_at = |u: f32| base_y - arc_h * (std::f32::consts::PI * u.clamp(0.0, 1.0)).sin();

    // Soft translucent under-glow built from layered vertical slices under the arch.
    let slices = 20usize;
    let bands: [(f32, f32, f32); 3] = [
        (0.0, 0.38, 0.14),
        (0.38, 0.72, 0.08),
        (0.72, 1.0, 0.03),
    ];
    for i in 0..slices {
        let u0 = i as f32 / slices as f32;
        let u1 = (i + 1) as f32 / slices as f32;
        let x0 = left + u0 * w;
        let x1 = left + u1 * w;
        let yt0 = y_at(u0);
        let yt1 = y_at(u1);
        let c = arc_color((u0 + u1) * 0.5);
        for &(b0, b1, a) in &bands {
            let y0a = yt0 + (base_y - yt0) * b0;
            let y1a = yt1 + (base_y - yt1) * b0;
            let y0b = yt0 + (base_y - yt0) * b1;
            let y1b = yt1 + (base_y - yt1) * b1;
            let poly = [(x0, y0a), (x1, y1a), (x1, y1b), (x0, y0b)];
            comp.fill_polygon(&poly, c.with_alpha(a * alpha), 0.0);
        }
    }

    // Faint horizon baseline.
    comp.fill_squircle(
        (left - 2.0, base_y, right + 2.0, base_y + 1.0),
        0.0,
        Rgba::hex(0xFFFFFF, 0.12 * alpha),
    );

    // Anti-aliased cyan-to-purple arc segments.
    let segs = 28usize;
    for i in 0..segs {
        let u0 = i as f32 / segs as f32;
        let u1 = (i + 1) as f32 / segs as f32;
        let p0 = (left + u0 * w, y_at(u0));
        let p1 = (left + u1 * w, y_at(u1));
        let col = arc_color((u0 + u1) * 0.5).fade(alpha);
        comp.stroke_polyline(&[p0, p1], 2.2, col, false);
    }

    // Prayer markers along the arc.
    if let Some(us) = prayer_us {
        for &u in us {
            let px = left + u.clamp(0.0, 1.0) * w;
            let py = y_at(u);
            fill_circle(comp, px, py, 2.2, Rgba::hex(0xE0F2FE, 0.90), alpha);
        }
    }

    // Glowing sun/moon orb at current time along the arc.
    let ou = orb_u.clamp(0.02, 0.98);
    let ox = left + ou * w;
    let oy = y_at(ou);
    let glow = Rgba::hex(0xFDE68A, 1.0);
    fill_circle(comp, ox, oy, 11.5, glow.with_alpha(0.12), alpha);
    fill_circle(comp, ox, oy, 7.5, glow.with_alpha(0.28), alpha);
    fill_circle(comp, ox, oy, 4.6, Rgba::hex(0xFEF3C7, 0.68), alpha);
    fill_circle(comp, ox, oy, 2.8, Rgba::hex(0xFFFFFF, 1.0), alpha);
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
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::progress_bar;
    use crate::render::tokens::{colors, header_layout as hl, icon_size, Rgba, TextStyle};

    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let h = (content_bottom - content_top).max(96.0);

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

    let sky_blue = Rgba::hex(0x5AC8FA, 1.0);
    let hairline = Rgba::hex(0xFFFFFF, 0.10);
    let total_w = (right - left).max(200.0);
    let y0 = content_top + ((h - 94.0) * 0.5).max(1.0);

    let div_x = left + total_w * 0.41;
    let l_right = div_x - 12.0;
    let r_left = div_x + 12.0;

    // Faint vertical hairline divider.
    comp.fill_squircle(
        (div_x, y0 + 2.0, div_x + 1.0, (y0 + 92.0).min(content_bottom - 4.0)),
        0.0,
        hairline.fade(alpha),
    );

    // Derive city, next time, interval progress, and sky-arc positions from PrayerView.
    let city = view.header.split(" - ").next().unwrap_or(&view.header).trim();
    let is_tomorrow = view.highlight.is_none();
    let next_idx = view.highlight.unwrap_or(0).min(4);
    let next_time = &view.rows[next_idx].1;

    let mins: [f32; 5] = std::array::from_fn(|i| {
        parse_hhmm_mins(&view.rows[i].1).unwrap_or(270.0 + i as f32 * 220.0)
    });
    let rem_mins = parse_countdown_mins(&view.next_in);
    let (interval_prog, orb_u) = if is_tomorrow {
        let span = ((mins[0] + 1440.0) - mins[4]).max(60.0);
        let prog = (1.0 - rem_mins / span).clamp(0.06, 0.96);
        (prog, 0.96)
    } else {
        let prev = if next_idx > 0 { mins[next_idx - 1] } else { mins[4] - 1440.0 };
        let span = (mins[next_idx] - prev).max(30.0);
        let prog = (1.0 - rem_mins / span).clamp(0.06, 0.96);
        let now_m = mins[next_idx] - rem_mins;
        let day_span = (mins[4] - mins[0]).max(60.0);
        let u = ((now_m - mins[0]) / day_span).clamp(0.03, 0.97);
        (prog, u)
    };

    // ---- Left column: Next label + sky-blue city, big bold prayer name, time + countdown, bar
    let next_label = if is_tomorrow { "Next, tomorrow" } else { "Next" };
    let next_w = comp.measure_text(next_label, TextStyle::Caption, false);
    comp.text(
        next_label,
        TextStyle::Caption,
        rect(left, y0, (left + next_w + 4.0).min(l_right), y0 + 15.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    comp.text(
        city,
        TextStyle::Caption,
        rect((left + next_w + 5.0).min(l_right - 20.0), y0, l_right, y0 + 15.0),
        sky_blue.fade(alpha),
        Align::Leading,
    );

    comp.text(
        &view.next_name,
        TextStyle::Display,
        rect(left, y0 + 15.0, l_right, y0 + 51.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );

    let time_y = y0 + 55.0;
    let time_w = comp.measure_text(next_time, TextStyle::Title, true);
    comp.text_tnum(
        next_time,
        TextStyle::Title,
        rect(left, time_y, (left + time_w + 4.0).min(l_right), time_y + 17.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    let in_text = format!("in {}", view.next_in);
    comp.text_tnum(
        &in_text,
        TextStyle::Compact,
        rect((left + time_w + 6.0).min(l_right - 24.0), time_y + 1.0, l_right, time_y + 17.0),
        sky_blue.fade(alpha),
        Align::Leading,
    );

    progress_bar(comp, left, l_right, y0 + 82.0, interval_prog, sky_blue, alpha);

    // ---- Right column: glowing cyan-to-purple sky-arc + 5 prayers horizontally below baseline
    let arc_l = r_left + 6.0;
    let arc_r = right - 6.0;
    let base_y = y0 + 58.0;
    let arc_h = 41.0;
    let day_span = (mins[4] - mins[0]).max(60.0);
    let prayer_us: [f32; 5] = std::array::from_fn(|i| {
        ((mins[i] - mins[0]) / day_span).clamp(0.02, 0.94)
    });
    unsafe {
        draw_sky_arc(comp, arc_l, arc_r, base_y, arc_h, orb_u, Some(&prayer_us), alpha);
    }

    // 5 prayers horizontally below baseline.
    let strip_l = r_left - 2.0;
    let strip_r = right + 2.0;
    let col_w = (strip_r - strip_l) / 5.0;
    let name_y = base_y + 6.0;
    let tm_y = name_y + 13.0;
    for (i, (name, time)) in view.rows.iter().enumerate() {
        let cx0 = strip_l + i as f32 * col_w;
        let cx1 = cx0 + col_w;
        let hot = view.highlight == Some(i);
        let name_col = if hot {
            sky_blue
        } else if i < view.past_until {
            colors::TEXT_TERTIARY
        } else {
            colors::TEXT_SECONDARY
        };
        let time_col = if hot {
            colors::TEXT_PRIMARY
        } else if i < view.past_until {
            colors::TEXT_TERTIARY
        } else {
            colors::TEXT_SECONDARY
        };
        comp.text(
            name,
            TextStyle::Caption,
            rect(cx0, name_y, cx1, name_y + 14.0),
            name_col.fade(alpha),
            Align::Center,
        );
        comp.text_tnum(
            time,
            TextStyle::Caption,
            rect(cx0, tm_y, cx1, tm_y + 14.0),
            time_col.fade(alpha),
            Align::Center,
        );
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
