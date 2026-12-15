//! Prayer Times runtime: daily schedule (recomputed at midnight), next-prayer selection,
//! and early / at-time reminder detection. Pure logic on top of `prayer_calc.rs`.

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};

use crate::services::prayer_calc::{calculate_prayer_times, infer_tz_offset_hours, PrayerOffsets};
use crate::services::store::PrayerSettings;

pub const PRAYER_NAMES: [&str; 5] = ["Subuh", "Dzuhur", "Ashar", "Maghrib", "Isya"];
/// Minutes before a prayer for the early reminder.
pub const EARLY_MINUTES: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrayerDay {
    pub date: NaiveDate,
    pub times: [NaiveDateTime; 5],
    pub sunrise: NaiveDateTime,
    pub method: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextPrayer {
    pub idx: usize,
    pub at: NaiveDateTime,
    pub secs: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderKind {
    Early,
    AtTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reminder {
    pub idx: usize,
    pub kind: ReminderKind,
}

fn at_hhmm(date: NaiveDate, hhmm: &str) -> NaiveDateTime {
    let t = NaiveTime::parse_from_str(hhmm, "%H:%M").unwrap_or(NaiveTime::MIN);
    date.and_time(t)
}

pub fn compute_day(s: &PrayerSettings, date: NaiveDate) -> PrayerDay {
    let a = &s.adjustments;
    let offsets = PrayerOffsets {
        subuh: a.subuh,
        dzuhur: a.dzuhur,
        ashar: a.ashar,
        maghrib: a.maghrib,
        isya: a.isya,
    };
    let r = calculate_prayer_times(s.lat, s.lon, date, infer_tz_offset_hours(s.lon), &s.method, &offsets);
    PrayerDay {
        date,
        times: [
            at_hhmm(date, &r.subuh),
            at_hhmm(date, &r.dzuhur),
            at_hhmm(date, &r.ashar),
            at_hhmm(date, &r.maghrib),
            at_hhmm(date, &r.isya),
        ],
        sunrise: at_hhmm(date, &r.sunrise),
        method: r.method,
    }
}

/// First prayer strictly after `now`; after Isya it is tomorrow's Subuh.
pub fn next_prayer(times: &[NaiveDateTime; 5], tomorrow_subuh: NaiveDateTime, now: NaiveDateTime) -> NextPrayer {
    let (idx, at) = times
        .iter()
        .copied()
        .enumerate()
        .find(|(_, t)| *t > now)
        .unwrap_or((0, tomorrow_subuh));
    NextPrayer { idx, at, secs: (at - now).num_seconds().max(0) }
}

/// Reminders whose trigger instant lies in `(prev, now]`.
pub fn reminders_between(
    times: &[NaiveDateTime; 5],
    prev: NaiveDateTime,
    now: NaiveDateTime,
    early: bool,
    at_time: bool,
) -> Vec<Reminder> {
    let mut out = Vec::new();
    for (idx, &t) in times.iter().enumerate() {
        let early_at = t - Duration::minutes(EARLY_MINUTES);
        if early && prev < early_at && early_at <= now {
            out.push(Reminder { idx, kind: ReminderKind::Early });
        }
        if at_time && prev < t && t <= now {
            out.push(Reminder { idx, kind: ReminderKind::AtTime });
        }
    }
    out
}

/// "1h 05m", "12m 05s", "42s".
pub fn fmt_countdown(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        format!("{}h {:02}m", s / 3600, s / 60 % 60)
    } else if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

pub struct PrayerRuntime {
    pub day: PrayerDay,
    tomorrow_subuh: NaiveDateTime,
    last_tick: NaiveDateTime,
}

impl PrayerRuntime {
    pub fn new(s: &PrayerSettings, now: NaiveDateTime) -> Self {
        let day = compute_day(s, now.date());
        let tomorrow_subuh = compute_day(s, now.date() + Duration::days(1)).times[0];
        Self { day, tomorrow_subuh, last_tick: now }
    }

    /// Recompute today's schedule (midnight rollover, settings change).
    pub fn recompute(&mut self, s: &PrayerSettings, now: NaiveDateTime) {
        self.day = compute_day(s, now.date());
        self.tomorrow_subuh = compute_day(s, now.date() + Duration::days(1)).times[0];
    }

    pub fn next(&self, now: NaiveDateTime) -> NextPrayer {
        next_prayer(&self.day.times, self.tomorrow_subuh, now)
    }

    /// Advance the clock; returns reminders that became due since the previous tick.
    pub fn tick(&mut self, s: &PrayerSettings, now: NaiveDateTime) -> Vec<Reminder> {
        if now.date() != self.day.date {
            self.recompute(s, now);
        }
        let prev = std::mem::replace(&mut self.last_tick, now);
        if !s.enabled || (now - prev).num_seconds() > 60 {
            return Vec::new(); // disabled, or the PC slept: do not replay old reminders
        }
        // At-time events are also needed for the optional SMTC auto-pause.
        reminders_between(
            &self.day.times,
            prev,
            now,
            s.reminder && s.early_reminder,
            s.reminder || s.pause_media,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(h: u32, m: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(h, m, s).unwrap()
    }

    fn times() -> [NaiveDateTime; 5] {
        [dt(4, 40, 0), dt(12, 0, 0), dt(15, 15, 0), dt(18, 0, 0), dt(19, 10, 0)]
    }

    #[test]
    fn next_prayer_and_countdown() {
        let tomorrow = dt(4, 41, 0) + Duration::days(1);
        let n = next_prayer(&times(), tomorrow, dt(13, 0, 0));
        assert_eq!((n.idx, n.secs), (2, 2 * 3600 + 15 * 60));
        // Exactly at the prayer time the next one is the following prayer.
        assert_eq!(next_prayer(&times(), tomorrow, dt(12, 0, 0)).idx, 2);
        // Before Subuh.
        assert_eq!(next_prayer(&times(), tomorrow, dt(1, 0, 0)).idx, 0);
        // After Isya -> tomorrow's Subuh.
        let n = next_prayer(&times(), tomorrow, dt(20, 0, 0));
        assert_eq!((n.idx, n.at), (0, tomorrow));
        assert_eq!(n.secs, (tomorrow - dt(20, 0, 0)).num_seconds());
        assert_eq!(fmt_countdown(8100), "2h 15m");
        assert_eq!(fmt_countdown(725), "12m 05s");
        assert_eq!(fmt_countdown(9), "9s");
    }

    #[test]
    fn reminders_fire_once_in_window() {
        let t = times();
        // Early reminder for Ashar at 15:05.
        let r = reminders_between(&t, dt(15, 4, 59), dt(15, 5, 0), true, true);
        assert_eq!(r, vec![Reminder { idx: 2, kind: ReminderKind::Early }]);
        assert!(reminders_between(&t, dt(15, 5, 0), dt(15, 5, 1), true, true).is_empty());
        // At-time.
        let r = reminders_between(&t, dt(15, 14, 59), dt(15, 15, 0), true, true);
        assert_eq!(r, vec![Reminder { idx: 2, kind: ReminderKind::AtTime }]);
        // Flags respected.
        assert!(reminders_between(&t, dt(15, 4, 59), dt(15, 5, 0), false, true).is_empty());
        assert!(reminders_between(&t, dt(15, 14, 59), dt(15, 15, 0), true, false).is_empty());
    }

    #[test]
    fn runtime_recomputes_at_midnight_and_respects_flags() {
        let s = PrayerSettings::default();
        let mut rt = PrayerRuntime::new(&s, dt(23, 59, 58));
        assert_eq!(rt.day.date, dt(0, 0, 0).date());
        let next_day = dt(23, 59, 59) + Duration::seconds(2);
        rt.tick(&s, dt(23, 59, 59));
        rt.tick(&s, next_day);
        assert_eq!(rt.day.date, next_day.date());
        let mut off = s.clone();
        off.enabled = false;
        assert!(rt.tick(&off, next_day + Duration::seconds(1)).is_empty());
        let d = compute_day(&s, dt(0, 0, 0).date());
        assert!(d.times.windows(2).all(|w| w[0] < w[1]));
    }
}
