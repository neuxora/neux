//! Page 7 - Widgets Hub: two card slots, each showing one of 9 mini-widgets.

use chrono::{DateTime, NaiveDateTime, Utc};

use crate::platform::system_hud::BatteryStatus;
use crate::render::tokens::Rgba;
use crate::render::ui_expanded::HitRect;
use crate::services::agenda::AgendaLine;
use crate::services::prayer_runtime::{fmt_countdown, NextPrayer, PRAYER_NAMES};
use crate::services::store::WidgetsSettings;
use crate::services::weather::WeatherResult;
use crate::services::widgets::{
    city_label, countdown_label, countdown_target, moon_info, widget_label, zone_time,
};

/// Everything a widget may need; built once per frame.
pub struct WidgetCtx<'a> {
    pub now: NaiveDateTime,
    pub now_utc: DateTime<Utc>,
    pub settings: &'a WidgetsSettings,
    pub next_prayer: NextPrayer,
    /// Today's sunrise as "HH:MM" (from the prayer calculation).
    pub sunrise: String,
    pub week: &'a [AgendaLine],
    pub battery: &'a BatteryStatus,
    pub weather: Option<&'a WeatherResult>,
    /// Today's water (intake ml, goal ml) from the Water store.
    pub water_ml: (u32, u32),
    /// Today's focus (minutes, completed sessions) from the Pomodoro store.
    pub focus: (u64, u32),
}

#[derive(Debug, Clone)]
pub struct WidgetContent {
    pub title: &'static str,
    pub big: String,
    pub sub: String,
    /// Ambient sky glow behind the card (weather).
    pub glow: Option<Rgba>,
}

pub struct WidgetsView {
    pub slots: [WidgetContent; 2],
}

#[derive(Debug, Clone, Default)]
pub struct WidgetsHits {
    pub slots: [HitRect; 2],
}

pub fn build_view(ctx: &WidgetCtx<'_>) -> WidgetsView {
    WidgetsView {
        slots: [
            widget_content(&ctx.settings.left, ctx),
            widget_content(&ctx.settings.right, ctx),
        ],
    }
}

/// Sky-colored ambient glow for a MET-derived `sky_tone`; clear-day turns to night outside 06-19h.
pub fn sky_glow(tone: &str, hour: u32) -> Rgba {
    let night = !(6..19).contains(&hour);
    match tone {
        "clear-day" if night => Rgba::hex(0x4338CA, 0.32),
        "clear-day" => Rgba::hex(0x38BDF8, 0.30),
        "clear-night" => Rgba::hex(0x4338CA, 0.32),
        "cloudy" => Rgba::hex(0x94A3B8, 0.24),
        "rain" => Rgba::hex(0x3B82F6, 0.28),
        "storm" => Rgba::hex(0x7C3AED, 0.32),
        "snow" => Rgba::hex(0xE0F2FE, 0.22),
        "fog" => Rgba::hex(0xCBD5E1, 0.20),
        _ => Rgba::hex(0x60A5FA, 0.16),
    }
}

pub fn widget_content(id: &str, c: &WidgetCtx<'_>) -> WidgetContent {
    let title = widget_label(id);
    let plain = |big: String, sub: String| WidgetContent { title, big, sub, glow: None };
    match id {
        "this_week" => {
            if c.week.is_empty() {
                plain("Clear week".into(), "No events scheduled\nAdd an iCal URL in Settings".into())
            } else {
                let sub = c
                    .week
                    .iter()
                    .take(3)
                    .map(|l| format!("{} {}  {}", l.day, l.time, l.title))
                    .collect::<Vec<_>>()
                    .join("\n");
                plain(format!("{} upcoming", c.week.len()), sub)
            }
        }
        "next_prayer" => {
            let n = &c.next_prayer;
            plain(
                format!("{} {}", PRAYER_NAMES[n.idx], n.at.format("%H:%M")),
                format!("in {}", fmt_countdown(n.secs)),
            )
        }
        "water" => {
            let (ml, goal) = c.water_ml;
            plain(format!("{ml} ml"), format!("of {goal} ml goal"))
        }
        "focus_today" => {
            let (min, n) = c.focus;
            plain(format!("{min} min"), format!("{n} session{}", if n == 1 { "" } else { "s" }))
        }
        "world_clock" => {
            let line = |i: usize| {
                c.settings.world_clock_cities.get(i).map(|z| {
                    format!("{}  {}", city_label(z), zone_time(c.now_utc, z).format("%H:%M"))
                })
            };
            let big = line(0).unwrap_or_else(|| "No city".into());
            plain(big, line(1).unwrap_or_default())
        }
        "battery" => {
            let b = c.battery;
            if !b.has_battery {
                plain("No battery".into(), "Desktop power".into())
            } else {
                let state = if b.charging {
                    "Charging".to_string()
                } else if b.plugged_in {
                    "Plugged in".to_string()
                } else {
                    match b.remaining_secs {
                        Some(s) => format!("{}h {:02}m left", s / 3600, s / 60 % 60),
                        None => "On battery".to_string(),
                    }
                };
                plain(format!("{}%", b.percent), state)
            }
        }
        "moon" => {
            let m = moon_info(c.now_utc);
            plain(
                m.name.to_string(),
                format!("{:.0}% lit\nFull moon in {:.0} days", m.lit * 100.0, m.days_to_full),
            )
        }
        "countdown" => {
            let ev = c.settings.countdown_event.as_str();
            let target = countdown_target(ev, c.now.date());
            let days = (target - c.now.date()).num_days();
            let big = match days {
                0 => "Today!".to_string(),
                1 => "1 day".to_string(),
                d => format!("{d} days"),
            };
            plain(big, format!("{}\n{}", countdown_label(ev), target.format("%d %b %Y")))
        }
        "weather" => match c.weather {
            Some(w) => WidgetContent {
                title,
                big: format!("{:.0}\u{00B0}C", w.temp_c),
                sub: format!("{}\nSunrise {}", w.condition, c.sunrise),
                glow: Some(sky_glow(&w.sky_tone, chrono::Timelike::hour(&c.now))),
            },
            None => plain("--".into(), "Fetching weather...".into()),
        },
        _ => plain("--".into(), String::new()),
    }
}

#[cfg(windows)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    view: &WidgetsView,
    hover: Option<(f32, f32)>,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) -> WidgetsHits {
    use crate::render::tokens::{colors, widgets_layout as wl};
    use crate::render::ui_expanded::{draw_label, fill_rrect};

    let mut hits = WidgetsHits::default();
    let pad = 18.0;
    let left = pill.left + pad;
    let right = pill.right() - pad;
    let w = (right - left - wl::SLOT_GAP) * 0.5;
    let top = content_top + 4.0;
    let bottom = content_bottom - 4.0;

    for (i, content) in view.slots.iter().enumerate() {
        let x = left + i as f32 * (w + wl::SLOT_GAP);
        let r = HitRect::new(x, top, x + w, bottom);
        hits.slots[i] = r;
        let hot = hover.is_some_and(|(hx, hy)| r.contains(hx, hy));
        let base = if hot { colors::SURFACE_ELEVATED_HOVER } else { colors::SURFACE_ELEVATED };
        unsafe {
            fill_rrect(comp, r, wl::CARD_RADIUS, base, alpha);
            if let Some(g) = content.glow {
                fill_rrect(comp, r, wl::CARD_RADIUS, g, alpha);
            }
            let inner_l = r.left + wl::CARD_PAD;
            let inner_r = r.right - wl::CARD_PAD;
            draw_label(
                comp,
                content.title,
                &comp.formats.caption,
                HitRect::new(inner_l, r.top + 10.0, inner_r, r.top + 28.0),
                colors::TEXT_SECONDARY,
                alpha,
            );
            let mut y = r.top + 34.0;
            if !content.big.is_empty() {
                draw_label(
                    comp,
                    &content.big,
                    &comp.formats.expanded_title,
                    HitRect::new(inner_l, y, inner_r, y + wl::BIG_H),
                    colors::TEXT_PRIMARY,
                    alpha,
                );
                y += wl::BIG_H + 4.0;
            }
            draw_label(
                comp,
                &content.sub,
                &comp.formats.caption,
                HitRect::new(inner_l, y, inner_r, r.bottom - 26.0),
                colors::TEXT_SECONDARY,
                alpha,
            );
            if hot {
                draw_label(
                    comp,
                    "Tap to change",
                    &comp.formats.caption_center,
                    HitRect::new(r.left, r.bottom - 22.0, r.right, r.bottom - 6.0),
                    colors::TEXT_MUTED,
                    alpha,
                );
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone};

    fn ctx<'a>(
        s: &'a WidgetsSettings,
        week: &'a [AgendaLine],
        bat: &'a BatteryStatus,
        weather: Option<&'a WeatherResult>,
    ) -> WidgetCtx<'a> {
        let now_utc = Utc.with_ymd_and_hms(2026, 12, 15, 9, 0, 0).unwrap();
        let now = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(16, 0, 0).unwrap();
        WidgetCtx {
            now,
            now_utc,
            settings: s,
            next_prayer: NextPrayer { idx: 2, at: now + chrono::Duration::minutes(75), secs: 4500 },
            sunrise: "05:57".into(),
            week,
            battery: bat,
            weather,
            water_ml: (750, 2000),
            focus: (50, 2),
        }
    }

    #[test]
    fn widget_contents() {
        let s = WidgetsSettings::default();
        let bat = BatteryStatus { percent: 87, charging: true, has_battery: true, ..BatteryStatus::default() };
        let c = ctx(&s, &[], &bat, None);
        let p = widget_content("next_prayer", &c);
        assert_eq!((p.big.as_str(), p.sub.as_str()), ("Ashar 17:15", "in 1h 15m"));
        assert_eq!(widget_content("battery", &c).big, "87%");
        assert_eq!(widget_content("countdown", &c).big, "17 days");
        assert!(widget_content("world_clock", &c).big.starts_with("New York  04:00"));
        assert!(widget_content("moon", &c).sub.contains("lit"));
        assert!(widget_content("weather", &c).glow.is_none());
        let line = AgendaLine { day: "Today".into(), time: "09:00".into(), title: "Standup".into() };
        let week = [line];
        let c = ctx(&s, &week, &bat, None);
        assert_eq!(widget_content("this_week", &c).big, "1 upcoming");
    }

    #[test]
    fn sky_glow_changes_with_condition_and_time() {
        let day = sky_glow("clear-day", 12);
        let night = sky_glow("clear-day", 22);
        assert!(day.b != night.b || day.r != night.r);
        assert!(sky_glow("storm", 12).r != sky_glow("rain", 12).r);
    }
}
