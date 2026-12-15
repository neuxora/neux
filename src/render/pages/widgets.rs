//! Page 7 - Widgets Hub: two equal side-by-side 1px-bordered dark cards (r=16, 4% white fill,
//! 10% white border), each showing one of 9 mini-widgets. Upgrades `this_week` (7-day strip +
//! blue today-disc + status) and `next_prayer` (prayer name, time, sky-blue countdown + mini
//! glowing cyan-to-purple sky-arc) to crisp Nusa card density.

use chrono::{DateTime, NaiveDateTime, Utc};

use crate::platform::system_hud::BatteryStatus;
use crate::render::icons::Icon;
use crate::render::tokens::Rgba;
use crate::render::ui_expanded::HitRect;
use crate::services::agenda::AgendaLine;
use crate::services::prayer_runtime::{fmt_countdown, NextPrayer, PRAYER_NAMES};
use crate::services::store::WidgetsSettings;
use crate::services::sys_pulse::{format_rate, SystemPulse};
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
    /// Live CPU / RAM / network telemetry.
    pub sys_pulse: &'a SystemPulse,
}

#[derive(Debug, Clone)]
pub struct WidgetContent {
    pub title: &'static str,
    pub big: String,
    pub sub: String,
    /// Ambient sky glow behind the card (weather).
    pub glow: Option<Rgba>,
    pub icon: Icon,
}

pub struct WidgetsView {
    pub slots: [WidgetContent; 2],
    pub sys_pulse: SystemPulse,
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
        sys_pulse: ctx.sys_pulse.clone(),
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
    let plain = |big: String, sub: String| WidgetContent { title, big, sub, glow: None, icon: widget_icon(id) };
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
                let mut w = plain(format!("{}%", b.percent), state);
                w.icon = Icon::battery(b.percent.min(100) as u8, b.charging);
                w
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
        "system_pulse" => {
            let p = c.sys_pulse;
            WidgetContent {
                title: "System Pulse",
                big: format!("CPU {:.0}%", p.cpu_pct),
                sub: format!(
                    "RAM {:.0}%\n\u{2193} {} \u{00B7} \u{2191} {}",
                    p.ram_pct,
                    format_rate(p.net_down_kbps),
                    format_rate(p.net_up_kbps)
                ),
                glow: None,
                icon: widget_icon(id),
            }
        }
        "weather" => match c.weather {
            Some(w) => {
                let hour = chrono::Timelike::hour(&c.now);
                WidgetContent {
                    title,
                    big: format!("{:.0}\u{00B0}C", w.temp_c),
                    sub: format!("{}\nSunrise {}", w.condition, c.sunrise),
                    glow: Some(sky_glow(&w.sky_tone, hour)),
                    icon: sky_icon(&w.sky_tone, hour),
                }
            }
            None => plain("--".into(), "Fetching weather...".into()),
        },
        _ => plain("--".into(), String::new()),
    }
}

/// Fluent glyph for a widget id.
pub fn widget_icon(id: &str) -> Icon {
    match id {
        "this_week" => Icon::Calendar,
        "next_prayer" => Icon::Moon,
        "water" => Icon::WaterDrop,
        "focus_today" => Icon::Timer,
        "world_clock" => Icon::Globe,
        "battery" => Icon::Battery(10),
        "moon" => Icon::Night,
        "countdown" => Icon::Clock,
        "system_pulse" => Icon::Sparkle,
        _ => Icon::Cloud,
    }
}

/// Weather glyph for a MET-derived `sky_tone`.
pub fn sky_icon(tone: &str, hour: u32) -> Icon {
    let night = !(6..19).contains(&hour);
    match tone {
        "clear-day" if night => Icon::Moon,
        "clear-day" => Icon::Sun,
        "clear-night" => Icon::Moon,
        "rain" => Icon::Rain,
        "storm" => Icon::Storm,
        "snow" => Icon::Snow,
        "fog" => Icon::Fog,
        _ => Icon::Cloud,
    }
}

#[cfg(windows)]
fn draw_this_week_card(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    content: &WidgetContent,
    alpha: f32,
) {
    use crate::render::compositor::{rect, Align};
    use crate::render::pages::common::fill_circle;
    use crate::render::pages::today::draw_week_strip;
    use crate::render::tokens::{colors, TextStyle};

    let il = r.left + 12.0;
    let ir = r.right - 12.0;
    comp.text(
        "THIS WEEK",
        TextStyle::Caption,
        rect(il, r.top + 8.0, ir, r.top + 20.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );

    let today = chrono::Local::now().date_naive();
    unsafe {
        draw_week_strip(comp, il - 2.0, ir + 2.0, r.top + 23.0, today, alpha);
    }

    let status_y = r.bottom - 31.0;
    let clear = content.big == "Clear week";
    let (dot_col, headline, subline) = if clear {
        (colors::GREEN, "All done today", "Nothing timed later")
    } else {
        (
            colors::BLUE,
            content.big.as_str(),
            content.sub.lines().next().unwrap_or("Upcoming schedule"),
        )
    };
    unsafe {
        fill_circle(comp, il + 3.5, status_y + 7.5, 3.5, dot_col, alpha);
    }
    comp.text(
        headline,
        TextStyle::Compact,
        rect(il + 12.0, status_y, ir, status_y + 15.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    comp.text(
        subline,
        TextStyle::Caption,
        rect(il + 12.0, status_y + 15.0, ir, status_y + 29.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );
}

#[cfg(windows)]
fn draw_next_prayer_card(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    content: &WidgetContent,
    alpha: f32,
) {
    use chrono::Timelike;
    use crate::render::compositor::{rect, Align};
    use crate::render::pages::prayer::draw_sky_arc;
    use crate::render::tokens::{colors, Rgba, TextStyle};

    let il = r.left + 12.0;
    let ir = r.right - 12.0;
    let sky_blue = Rgba::hex(0x5AC8FA, 1.0);

    comp.text(
        "NEXT PRAYER",
        TextStyle::Caption,
        rect(il, r.top + 8.0, ir, r.top + 20.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );

    let mut parts = content.big.split_whitespace();
    let name = parts.next().unwrap_or(&content.big);
    let time = parts.next().unwrap_or("");
    let left_r = il + (ir - il) * 0.58;

    comp.text(
        name,
        TextStyle::Large,
        rect(il, r.top + 22.0, left_r, r.top + 45.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    comp.text_tnum(
        time,
        TextStyle::Compact,
        rect(il, r.top + 46.0, left_r, r.top + 60.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
    comp.text_tnum(
        &content.sub,
        TextStyle::Caption,
        rect(il, r.top + 60.0, left_r + 10.0, r.top + 74.0),
        sky_blue.fade(alpha),
        Align::Leading,
    );
    comp.text(
        "Scheduled",
        TextStyle::Caption,
        rect(il, r.bottom - 18.0, left_r, r.bottom - 5.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );

    // Mini glowing cyan-to-purple sky-arc on the right side of the card.
    let now_t = chrono::Local::now().time();
    let now_m = now_t.hour() as f32 * 60.0 + now_t.minute() as f32;
    let orb_u = ((now_m - 270.0) / 900.0).clamp(0.05, 0.96);
    let arc_l = left_r + 2.0;
    let arc_r = ir - 2.0;
    let base_y = r.bottom - 20.0;
    let arc_h = ((r.bottom - r.top) * 0.30).clamp(22.0, 32.0);
    unsafe {
        draw_sky_arc(comp, arc_l, arc_r, base_y, arc_h, orb_u, None, alpha);
    }
}

#[cfg(windows)]
fn draw_system_pulse_card(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    p: &SystemPulse,
    alpha: f32,
) {
    use crate::render::compositor::{rect, Align};
    use crate::render::pages::common::progress_bar;
    use crate::render::tokens::{colors, TextStyle};

    let il = r.left + 12.0;
    let ir = r.right - 12.0;

    comp.text(
        "SYSTEM PULSE",
        TextStyle::Caption,
        rect(il, r.top + 8.0, ir, r.top + 20.0),
        colors::TEXT_TERTIARY.fade(alpha),
        Align::Leading,
    );

    // CPU row + bar
    let cpu_y = r.top + 24.0;
    let cpu_col = if p.cpu_pct >= 80.0 { colors::ORANGE } else { colors::CYAN };
    comp.text(
        "CPU",
        TextStyle::Caption,
        rect(il, cpu_y, il + 44.0, cpu_y + 14.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    comp.text_tnum(
        &format!("{:.0}%", p.cpu_pct.clamp(0.0, 100.0)),
        TextStyle::Compact,
        rect(il + 44.0, cpu_y, ir, cpu_y + 14.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Trailing,
    );
    progress_bar(comp, il, ir, cpu_y + 16.0, (p.cpu_pct / 100.0).clamp(0.0, 1.0), cpu_col, alpha);

    // RAM row + bar
    let ram_y = r.top + 48.0;
    let ram_col = if p.ram_pct >= 85.0 { colors::ORANGE } else { colors::PURPLE };
    comp.text(
        "RAM",
        TextStyle::Caption,
        rect(il, ram_y, il + 40.0, ram_y + 14.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
    let ram_lbl = if p.ram_total_gb > 0.1 {
        format!("{:.0}%  {:.1}/{:.0} GB", p.ram_pct.clamp(0.0, 100.0), p.ram_used_gb, p.ram_total_gb)
    } else {
        format!("{:.0}%", p.ram_pct.clamp(0.0, 100.0))
    };
    comp.text_tnum(
        &ram_lbl,
        TextStyle::Caption,
        rect(il + 40.0, ram_y, ir, ram_y + 14.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Trailing,
    );
    progress_bar(comp, il, ir, ram_y + 16.0, (p.ram_pct / 100.0).clamp(0.0, 1.0), ram_col, alpha);

    // Network throughput footer
    let net_lbl = format!(
        "\u{2193} {} \u{00B7} \u{2191} {}",
        format_rate(p.net_down_kbps),
        format_rate(p.net_up_kbps)
    );
    comp.text_tnum(
        &net_lbl,
        TextStyle::Caption,
        rect(il, r.bottom - 20.0, ir, r.bottom - 6.0),
        colors::TEXT_SECONDARY.fade(alpha),
        Align::Leading,
    );
}

#[cfg(windows)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    view: &WidgetsView,
    ui: &crate::render::pages::common::Ui<'_>,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) -> WidgetsHits {
    use crate::render::compositor::{rect, squircle_path, Align};
    use crate::render::icons;
    use crate::render::tokens::{colors, header_layout as hl, icon_size, widgets_layout as wl, Rgba, TextStyle};

    let mut hits = WidgetsHits::default();
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let gap = 8.0;
    let w = (right - left - gap) * 0.5;
    let top = content_top + 3.0;
    let bottom = content_bottom - 4.0;

    for (i, content) in view.slots.iter().enumerate() {
        let x = left + i as f32 * (w + gap);
        let r = HitRect::new(x, top, x + w, bottom);
        hits.slots[i] = r;
        let h = ui.hover_t(&format!("widgets.slot{i}"), r).clamp(0.0, 1.0);

        // 1px-bordered dark card (r=16, fill ~4% white / ~7% hover, border ~10% white / ~18% hover).
        let sq = (r.left, r.top, r.right, r.bottom);
        let fill = Rgba::hex(0xFFFFFF, 0.04 + 0.03 * h);
        let border = Rgba::hex(0xFFFFFF, 0.10 + 0.08 * h);
        comp.fill_squircle(sq, wl::CARD_RADIUS, fill.fade(alpha));
        if let Some(g) = content.glow {
            comp.fill_squircle(sq, wl::CARD_RADIUS, g.fade(alpha));
        }
        if let Ok(g) = comp.path_geometry(&squircle_path((sq.0 + 0.5, sq.1 + 0.5, sq.2 - 0.5, sq.3 - 0.5), [wl::CARD_RADIUS; 4], 0.0)) {
            if let Ok(b) = comp.create_brush(border.fade(alpha).to_d2d()) {
                unsafe {
                    comp.d2d_ctx.DrawGeometry(&g, &b, 1.0, None);
                }
            }
        }
        // Subtle 1 px top specular hairline on inner dark widget card (Apple HIG dark card).
        comp.fill_squircle(
            (sq.0 + wl::CARD_RADIUS, sq.1 + 0.5, sq.2 - wl::CARD_RADIUS, sq.1 + 1.5),
            0.5,
            colors::GLASS_SPECULAR.with_alpha((0.12 + 0.08 * h) * alpha),
        );

        if content.title == "This Week" {
            draw_this_week_card(comp, r, content, alpha);
        } else if content.title == "Next Prayer" {
            draw_next_prayer_card(comp, r, content, alpha);
        } else if content.title == "System Pulse" {
            draw_system_pulse_card(comp, r, &view.sys_pulse, alpha);
        } else {
            let inner_l = r.left + 12.0;
            let inner_r = r.right - 12.0;
            let (eff, eff_t) = if h > 0.01 {
                match content.icon {
                    Icon::Sun | Icon::Brightness | Icon::Settings => (icons::SymbolEffect::Rotate, h * 0.25),
                    Icon::WaterDrop | Icon::Bell => (icons::SymbolEffect::Bounce, h * 0.18),
                    _ => (icons::SymbolEffect::None, 0.0),
                }
            } else {
                (icons::SymbolEffect::None, 0.0)
            };
            icons::draw_animated(
                comp,
                content.icon,
                (inner_l + 6.0, r.top + 14.0),
                icon_size::INLINE - 1.0,
                colors::TEXT_TERTIARY,
                alpha,
                eff,
                eff_t,
                comp.reduced_motion.get(),
            );
            comp.text(
                &content.title.to_uppercase(),
                TextStyle::Caption,
                rect(inner_l + 18.0, r.top + 8.0, inner_r, r.top + 20.0),
                colors::TEXT_TERTIARY.fade(alpha),
                Align::Leading,
            );
            let mut y = r.top + 24.0;
            if !content.big.is_empty() {
                let big_style = if comp.measure_text(&content.big, TextStyle::Display, true) <= inner_r - inner_l {
                    TextStyle::Display
                } else {
                    TextStyle::Large
                };
                let h = if big_style == TextStyle::Display { 30.0 } else { 22.0 };
                comp.text_tnum(
                    &content.big,
                    big_style,
                    rect(inner_l, y, inner_r, y + h),
                    colors::TEXT_PRIMARY.fade(alpha),
                    Align::Leading,
                );
                y += h + 3.0;
            }
            for line in content.sub.lines().take(2) {
                comp.text_tnum(
                    line,
                    TextStyle::Caption,
                    rect(inner_l, y, inner_r, y + 14.0),
                    colors::TEXT_SECONDARY.fade(alpha),
                    Align::Leading,
                );
                y += 14.0;
            }
            if h > 0.01 {
                icons::draw(comp, icons::Icon::ChevronRight, (inner_r - 5.0, r.bottom - 12.0), icon_size::INLINE - 1.0, colors::TEXT_TERTIARY, alpha * h);
                comp.text(
                    "Tap to change",
                    TextStyle::Caption,
                    rect(inner_l, r.bottom - 19.0, inner_r - 14.0, r.bottom - 5.0),
                    colors::TEXT_TERTIARY.fade(alpha * h),
                    Align::Leading,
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
        pulse: &'a SystemPulse,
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
            sys_pulse: pulse,
        }
    }

    #[test]
    fn widget_contents() {
        let s = WidgetsSettings::default();
        let bat = BatteryStatus { percent: 87, charging: true, has_battery: true, ..BatteryStatus::default() };
        let pulse = SystemPulse { cpu_pct: 42.0, ram_pct: 61.0, ram_used_gb: 9.8, ram_total_gb: 16.0, net_down_kbps: 320.0, net_up_kbps: 45.0 };
        let c = ctx(&s, &[], &bat, None, &pulse);
        let p = widget_content("next_prayer", &c);
        assert_eq!((p.big.as_str(), p.sub.as_str()), ("Ashar 17:15", "in 1h 15m"));
        assert_eq!(widget_content("battery", &c).big, "87%");
        assert_eq!(widget_content("countdown", &c).big, "17 days");
        assert!(widget_content("world_clock", &c).big.starts_with("New York  04:00"));
        assert!(widget_content("moon", &c).sub.contains("lit"));
        assert!(widget_content("weather", &c).glow.is_none());
        assert_eq!(widget_content("system_pulse", &c).big, "CPU 42%");
        let line = AgendaLine { day: "Today".into(), time: "09:00".into(), title: "Standup".into() };
        let week = [line];
        let c = ctx(&s, &week, &bat, None, &pulse);
        assert_eq!(widget_content("this_week", &c).big, "1 upcoming");
    }

    #[test]
    fn every_widget_has_an_icon_and_weather_follows_the_sky() {
        assert_eq!(widget_icon("water"), Icon::WaterDrop);
        assert_eq!(widget_icon("countdown"), Icon::Clock);
        assert_eq!(sky_icon("clear-day", 12), Icon::Sun);
        assert_eq!(sky_icon("clear-day", 23), Icon::Moon);
        assert_eq!(sky_icon("storm", 12), Icon::Storm);
        let s = WidgetsSettings::default();
        let bat = BatteryStatus { percent: 40, charging: true, has_battery: true, ..BatteryStatus::default() };
        let pulse = SystemPulse::default();
        let c = ctx(&s, &[], &bat, None, &pulse);
        assert_eq!(widget_content("battery", &c).icon, Icon::battery(40, true));
    }

    #[test]
    fn sky_glow_changes_with_condition_and_time() {
        let day = sky_glow("clear-day", 12);
        let night = sky_glow("clear-day", 22);
        assert!(day.b != night.b || day.r != night.r);
        assert!(sky_glow("storm", 12).r != sky_glow("rain", 12).r);
    }
}
