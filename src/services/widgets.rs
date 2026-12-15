//! Widgets Hub logic: slot cycling, moon phase, world clock, countdown targets, weather cache.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Utc, Weekday};

use crate::platform::events::{AppEvent, EventBus};
use crate::services::weather::{fetch_met_weather, WeatherResult};

pub const WIDGET_IDS: [&str; 9] = [
    "this_week",
    "next_prayer",
    "water",
    "focus_today",
    "world_clock",
    "battery",
    "moon",
    "countdown",
    "weather",
];

pub fn widget_label(id: &str) -> &'static str {
    match id {
        "this_week" => "This Week",
        "next_prayer" => "Next Prayer",
        "water" => "Water",
        "focus_today" => "Focus Today",
        "world_clock" => "World Clock",
        "battery" => "Battery",
        "moon" => "Moon",
        "countdown" => "Countdown",
        "weather" => "Weather",
        _ => "Widget",
    }
}

/// Next widget type after `current`, skipping the type already in the other slot.
pub fn next_widget(current: &str, other: &str) -> &'static str {
    let start = WIDGET_IDS.iter().position(|w| *w == current).unwrap_or(0);
    (1..=WIDGET_IDS.len())
        .map(|step| WIDGET_IDS[(start + step) % WIDGET_IDS.len()])
        .find(|w| *w != other)
        .unwrap_or(WIDGET_IDS[0])
}

// ---------------------------------------------------------------- moon

const SYNODIC_DAYS: f64 = 29.530_588_853;
/// Reference new moon: 2000-01-06 18:14 UTC (JD).
const NEW_MOON_JD: f64 = 2_451_550.1;

#[derive(Debug, Clone, PartialEq)]
pub struct MoonInfo {
    pub age_days: f64,
    /// 0.0 ..= 1.0 illuminated fraction.
    pub lit: f64,
    pub name: &'static str,
    pub days_to_full: f64,
}

pub fn moon_info(now: DateTime<Utc>) -> MoonInfo {
    let jd = now.timestamp() as f64 / 86_400.0 + 2_440_587.5;
    let age = (jd - NEW_MOON_JD).rem_euclid(SYNODIC_DAYS);
    let lit = (1.0 - (std::f64::consts::TAU * age / SYNODIC_DAYS).cos()) / 2.0;
    let name = match age {
        a if a < 1.84566 => "New Moon",
        a if a < 5.53699 => "Waxing Crescent",
        a if a < 9.22831 => "First Quarter",
        a if a < 12.91963 => "Waxing Gibbous",
        a if a < 16.61096 => "Full Moon",
        a if a < 20.30228 => "Waning Gibbous",
        a if a < 23.99361 => "Last Quarter",
        a if a < 27.68493 => "Waning Crescent",
        _ => "New Moon",
    };
    MoonInfo {
        age_days: age,
        lit,
        name,
        days_to_full: (SYNODIC_DAYS / 2.0 - age).rem_euclid(SYNODIC_DAYS),
    }
}

// ---------------------------------------------------------------- world clock

#[derive(Clone, Copy, PartialEq)]
enum Dst {
    None,
    Us,
    Eu,
}

// ponytail: fixed table (northern-hemisphere DST only); swap for a tz database if more zones are needed.
const ZONES: &[(&str, i32, Dst)] = &[
    ("UTC", 0, Dst::None),
    ("America/New_York", -300, Dst::Us),
    ("America/Chicago", -360, Dst::Us),
    ("America/Denver", -420, Dst::Us),
    ("America/Los_Angeles", -480, Dst::Us),
    ("America/Sao_Paulo", -180, Dst::None),
    ("Europe/London", 0, Dst::Eu),
    ("Europe/Paris", 60, Dst::Eu),
    ("Europe/Berlin", 60, Dst::Eu),
    ("Europe/Istanbul", 180, Dst::None),
    ("Europe/Moscow", 180, Dst::None),
    ("Africa/Cairo", 120, Dst::None),
    ("Asia/Dubai", 240, Dst::None),
    ("Asia/Karachi", 300, Dst::None),
    ("Asia/Kolkata", 330, Dst::None),
    ("Asia/Dhaka", 360, Dst::None),
    ("Asia/Jakarta", 420, Dst::None),
    ("Asia/Bangkok", 420, Dst::None),
    ("Asia/Singapore", 480, Dst::None),
    ("Asia/Kuala_Lumpur", 480, Dst::None),
    ("Asia/Shanghai", 480, Dst::None),
    ("Asia/Tokyo", 540, Dst::None),
    ("Asia/Seoul", 540, Dst::None),
    ("Australia/Brisbane", 600, Dst::None),
    ("Pacific/Auckland", 720, Dst::None),
];

fn nth_sunday(year: i32, month: u32, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    let to_sun = (7 + Weekday::Sun.num_days_from_monday() as i64
        - first.weekday().num_days_from_monday() as i64)
        % 7;
    first + Duration::days(to_sun + 7 * (n as i64 - 1))
}

fn last_sunday(year: i32, month: u32) -> NaiveDate {
    let mut d = nth_sunday(year, month, 5);
    if d.month() != month {
        d -= Duration::days(7);
    }
    d
}

fn in_dst(rule: Dst, utc: NaiveDateTime, std_min: i32) -> bool {
    let y = utc.year();
    match rule {
        Dst::None => false,
        Dst::Us => {
            let start = nth_sunday(y, 3, 2).and_hms_opt(2, 0, 0).unwrap() - Duration::minutes(std_min as i64);
            let end = nth_sunday(y, 11, 1).and_hms_opt(2, 0, 0).unwrap() - Duration::minutes(std_min as i64 + 60);
            utc >= start && utc < end
        }
        Dst::Eu => {
            let start = last_sunday(y, 3).and_hms_opt(1, 0, 0).unwrap();
            let end = last_sunday(y, 10).and_hms_opt(1, 0, 0).unwrap();
            utc >= start && utc < end
        }
    }
}

/// Wall-clock time in IANA zone `name` (unknown zones fall back to UTC).
pub fn zone_time(now: DateTime<Utc>, name: &str) -> NaiveDateTime {
    let (std_min, rule) = ZONES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|&(_, o, r)| (o, r))
        .unwrap_or((0, Dst::None));
    let utc = now.naive_utc();
    let off = std_min + if in_dst(rule, utc, std_min) { 60 } else { 0 };
    utc + Duration::minutes(off as i64)
}

/// "America/New_York" -> "New York".
pub fn city_label(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).replace('_', " ")
}

// ---------------------------------------------------------------- countdown

pub fn countdown_label(id: &str) -> &'static str {
    match id {
        "ramadan" => "Ramadan",
        "eid_fitr" => "Eid al-Fitr",
        "eid_adha" => "Eid al-Adha",
        "independence_day" => "Independence Day",
        "christmas" => "Christmas",
        _ => "New Year",
    }
}

fn jdn(d: NaiveDate) -> i64 {
    d.num_days_from_ce() as i64 + 1_721_425
}

/// Tabular Islamic calendar -> Julian Day Number.
fn hijri_jdn(y: i64, m: i64, d: i64) -> i64 {
    d + (59 * (m - 1) + 1) / 2 + (y - 1) * 354 + (3 + 11 * y) / 30 + 1_948_439
}

fn hijri_target(today: NaiveDate, m: i64, d: i64) -> NaiveDate {
    let approx = ((today.year() as i64 - 622) * 33) / 32;
    let today_jdn = jdn(today);
    (approx - 1..=approx + 2)
        .map(|y| hijri_jdn(y, m, d))
        .find(|j| *j >= today_jdn)
        .map(|j| today + Duration::days(j - today_jdn))
        .unwrap_or(today)
}

fn fixed_target(today: NaiveDate, month: u32, day: u32) -> NaiveDate {
    let this = NaiveDate::from_ymd_opt(today.year(), month, day).unwrap();
    if this >= today {
        this
    } else {
        NaiveDate::from_ymd_opt(today.year() + 1, month, day).unwrap()
    }
}

/// Next occurrence (today counts) of the countdown event. Islamic dates use the tabular calendar (+-1 day).
pub fn countdown_target(id: &str, today: NaiveDate) -> NaiveDate {
    match id {
        "ramadan" => hijri_target(today, 9, 1),
        "eid_fitr" => hijri_target(today, 10, 1),
        "eid_adha" => hijri_target(today, 12, 10),
        "independence_day" => fixed_target(today, 8, 17),
        "christmas" => fixed_target(today, 12, 25),
        _ => NaiveDate::from_ymd_opt(today.year() + 1, 1, 1).unwrap(),
    }
}

// ---------------------------------------------------------------- weather cache

const WEATHER_REFRESH: StdDuration = StdDuration::from_secs(30 * 60);

/// Latest MET Norway reading, refreshed in the background (disk-cached 6h by `weather.rs`).
pub struct WeatherStore {
    latest: Mutex<Option<WeatherResult>>,
    last_try: Mutex<Option<Instant>>,
    inflight: AtomicBool,
}

impl WeatherStore {
    pub fn new() -> Self {
        Self {
            latest: Mutex::new(None),
            last_try: Mutex::new(None),
            inflight: AtomicBool::new(false),
        }
    }

    pub fn get(&self) -> Option<WeatherResult> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }

    pub fn refresh_if_due(self: &Arc<Self>, rt: &tokio::runtime::Runtime, bus: &EventBus, lat: f64, lon: f64) {
        let due = self
            .last_try
            .lock()
            .ok()
            .map(|g| g.map_or(true, |t| t.elapsed() >= WEATHER_REFRESH))
            .unwrap_or(false);
        if !due || self.inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(mut t) = self.last_try.lock() {
            *t = Some(Instant::now());
        }
        let me = Arc::clone(self);
        let bus = bus.clone();
        rt.spawn(async move {
            if let Ok(w) = fetch_met_weather(lat, lon).await {
                if let Ok(mut l) = me.latest.lock() {
                    *l = Some(w);
                }
            }
            me.inflight.store(false, Ordering::SeqCst);
            bus.emit(AppEvent::DataRefreshed);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn slot_cycling_wraps_and_skips_other_slot() {
        assert_eq!(next_widget("weather", "x"), "this_week");
        assert_eq!(next_widget("this_week", "x"), "next_prayer");
        assert_eq!(next_widget("this_week", "next_prayer"), "water");
        assert_eq!(next_widget("bogus", "x"), "next_prayer");
        // Full loop visits all 9 types.
        let mut cur = "this_week";
        let mut seen = std::collections::HashSet::new();
        for _ in 0..9 {
            cur = next_widget(cur, "");
            seen.insert(cur);
        }
        assert_eq!(seen.len(), 9);
    }

    #[test]
    fn moon_phase_known_dates() {
        let new = moon_info(Utc.with_ymd_and_hms(2000, 1, 6, 18, 14, 0).unwrap());
        assert_eq!(new.name, "New Moon");
        assert!(new.lit < 0.01);
        // Full moon / lunar eclipse 2000-01-21 04:40 UTC.
        let full = moon_info(Utc.with_ymd_and_hms(2000, 1, 21, 4, 40, 0).unwrap());
        assert_eq!(full.name, "Full Moon");
        assert!(full.lit > 0.99, "lit={}", full.lit);
        // First quarter ~ a week after new.
        let q = moon_info(Utc.with_ymd_and_hms(2000, 1, 14, 3, 10, 0).unwrap());
        assert_eq!(q.name, "First Quarter");
        assert!((q.lit - 0.5).abs() < 0.05);
        assert!(new.days_to_full > 14.0 && new.days_to_full < 15.5);
    }

    #[test]
    fn world_clock_offsets_and_dst() {
        let jan = Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).unwrap();
        let jul = Utc.with_ymd_and_hms(2026, 7, 15, 12, 0, 0).unwrap();
        assert_eq!(zone_time(jan, "Asia/Tokyo").format("%H:%M").to_string(), "21:00");
        assert_eq!(zone_time(jan, "America/New_York").format("%H:%M").to_string(), "07:00");
        assert_eq!(zone_time(jul, "America/New_York").format("%H:%M").to_string(), "08:00");
        assert_eq!(zone_time(jan, "Europe/Paris").format("%H:%M").to_string(), "13:00");
        assert_eq!(zone_time(jul, "Europe/Paris").format("%H:%M").to_string(), "14:00");
        assert_eq!(zone_time(jan, "Nowhere/Land").format("%H:%M").to_string(), "12:00");
        assert_eq!(city_label("America/New_York"), "New York");
    }

    #[test]
    fn countdown_targets() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        assert_eq!(countdown_target("christmas", today), NaiveDate::from_ymd_opt(2026, 12, 25).unwrap());
        assert_eq!(countdown_target("new_year", today), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        assert_eq!(countdown_target("independence_day", today), NaiveDate::from_ymd_opt(2027, 8, 17).unwrap());
        let ramadan = countdown_target("ramadan", NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert!(ramadan >= NaiveDate::from_ymd_opt(2026, 2, 17).unwrap()
            && ramadan <= NaiveDate::from_ymd_opt(2026, 2, 20).unwrap(), "{ramadan}");
        let eid = countdown_target("eid_fitr", NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert!(eid >= NaiveDate::from_ymd_opt(2026, 3, 19).unwrap()
            && eid <= NaiveDate::from_ymd_opt(2026, 3, 22).unwrap(), "{eid}");
        assert!(countdown_target("eid_adha", today) > today);
    }
}
