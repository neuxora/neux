//! Hydration tracker: daily intake, active-hours reminder schedule (`data/water.json`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::services::store::{app_data_dir, write_json_atomic, WaterSettings};

pub const GOAL_MIN_ML: u32 = 1500;
pub const GOAL_MAX_ML: u32 = 3000;
/// Snooze length for the water reminder.
pub const SNOOZE_SECS: i64 = 15 * 60;
const MIN_INTERVAL_SECS: i64 = 20 * 60;
const MAX_INTERVAL_SECS: i64 = 2 * 3600;

pub fn goal_ml(s: &WaterSettings) -> u32 {
    s.goal_ml.clamp(GOAL_MIN_ML, GOAL_MAX_ML)
}

pub fn bottle_ml(s: &WaterSettings) -> u32 {
    s.bottle_ml.clamp(50, 2000)
}

/// `start` inclusive, `end` exclusive; overnight windows wrap; equal hours mean all day.
pub fn in_active_hours(hour: u32, start: u8, end: u8) -> bool {
    let (h, s, e) = (hour % 24, start as u32 % 24, end as u32 % 24);
    match s.cmp(&e) {
        std::cmp::Ordering::Equal => true,
        std::cmp::Ordering::Less => h >= s && h < e,
        std::cmp::Ordering::Greater => h >= s || h < e,
    }
}

/// Reminder spacing: active window split across the bottles needed for the goal.
pub fn reminder_interval_secs(s: &WaterSettings) -> i64 {
    let (st, en) = (s.start_hour as i64 % 24, s.end_hour as i64 % 24);
    let active_h = match st.cmp(&en) {
        std::cmp::Ordering::Equal => 24,
        std::cmp::Ordering::Less => en - st,
        std::cmp::Ordering::Greater => 24 - st + en,
    };
    let drinks = goal_ml(s).div_ceil(bottle_ml(s)).max(1) as i64;
    (active_h * 3600 / drinks).clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct WaterLog {
    /// `YYYY-MM-DD`
    pub date: String,
    pub intake_ml: u32,
    pub refills: u32,
    /// Intake per hour of day (hourly log).
    pub hourly: Vec<u32>,
    /// Naive-local secs of the next reminder (0 = not scheduled yet).
    pub next_remind: i64,
}

impl Default for WaterLog {
    fn default() -> Self {
        Self { date: String::new(), intake_ml: 0, refills: 0, hourly: vec![0; 24], next_remind: 0 }
    }
}

impl WaterLog {
    /// Reset on a new calendar day. Returns true if reset.
    pub fn roll_day(&mut self, today: &str) -> bool {
        if self.date == today {
            return false;
        }
        *self = Self { date: today.to_string(), ..Default::default() };
        true
    }

    pub fn fraction(&self, s: &WaterSettings) -> f32 {
        (self.intake_ml as f32 / goal_ml(s) as f32).clamp(0.0, 1.0)
    }
}

pub struct WaterService {
    path: Option<PathBuf>,
    pub log: WaterLog,
}

impl WaterService {
    pub fn open_default(today: &str) -> Self {
        Self::open_at(app_data_dir().join("data").join("water.json"), today)
    }

    pub fn open_at(path: PathBuf, today: &str) -> Self {
        let mut log: WaterLog = std::fs::read_to_string(&path)
            .ok()
            .and_then(|r| serde_json::from_str(&r).ok())
            .unwrap_or_default();
        log.hourly.resize(24, 0);
        log.roll_day(today);
        Self { path: Some(path), log }
    }

    pub fn save(&self) {
        if let Some(p) = &self.path {
            let _ = write_json_atomic(p, &self.log);
        }
    }

    pub fn roll_day(&mut self, today: &str) {
        if self.log.roll_day(today) {
            self.save();
        }
    }

    /// Log one bottle and push the next reminder out by a full interval.
    pub fn drink(&mut self, s: &WaterSettings, now: i64, hour: u32) {
        let ml = bottle_ml(s);
        self.log.intake_ml = self.log.intake_ml.saturating_add(ml);
        let h = (hour % 24) as usize;
        self.log.hourly[h] = self.log.hourly[h].saturating_add(ml);
        self.log.next_remind = now + reminder_interval_secs(s);
        self.save();
    }

    pub fn refill(&mut self) {
        self.log.refills += 1;
        self.save();
    }

    pub fn snooze(&mut self, now: i64) {
        self.log.next_remind = now + SNOOZE_SECS;
        self.save();
    }

    /// True when a reminder peek should show now (and schedules the following one).
    pub fn take_due(&mut self, s: &WaterSettings, now: i64, hour: u32) -> bool {
        if !s.enabled {
            return false;
        }
        if self.log.next_remind == 0 {
            self.log.next_remind = now + reminder_interval_secs(s);
            return false;
        }
        if now < self.log.next_remind
            || !in_active_hours(hour, s.start_hour, s.end_hour)
            || self.log.intake_ml >= goal_ml(s)
        {
            return false;
        }
        self.log.next_remind = now + reminder_interval_secs(s);
        self.save();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> WaterSettings {
        WaterSettings { enabled: true, goal_ml: 2000, bottle_ml: 500, start_hour: 8, end_hour: 22 }
    }

    #[test]
    fn active_hours_window() {
        assert!(in_active_hours(8, 8, 22) && in_active_hours(21, 8, 22));
        assert!(!in_active_hours(22, 8, 22) && !in_active_hours(7, 8, 22));
        // Overnight wrap and all-day.
        assert!(in_active_hours(23, 20, 6) && in_active_hours(5, 20, 6) && !in_active_hours(12, 20, 6));
        assert!(in_active_hours(3, 0, 0));
    }

    #[test]
    fn interval_spreads_goal_across_hours() {
        // 14h window / 4 bottles = 3.5h -> clamped to 2h.
        assert_eq!(reminder_interval_secs(&ws()), 2 * 3600);
        let s = WaterSettings { bottle_ml: 250, ..ws() }; // 8 drinks -> 105 min
        assert_eq!(reminder_interval_secs(&s), 105 * 60);
        let s = WaterSettings { goal_ml: 3000, bottle_ml: 50, ..ws() }; // 60 drinks -> min clamp
        assert_eq!(reminder_interval_secs(&s), 20 * 60);
        assert_eq!(goal_ml(&WaterSettings { goal_ml: 100, ..ws() }), GOAL_MIN_ML);
    }

    #[test]
    fn day_rollover_resets_intake() {
        let mut w = WaterService { path: None, log: WaterLog { date: "d1".into(), ..Default::default() } };
        w.drink(&ws(), 1000, 9);
        w.refill();
        assert_eq!((w.log.intake_ml, w.log.hourly[9], w.log.refills), (500, 500, 1));
        assert!((w.log.fraction(&ws()) - 0.25).abs() < 1e-6);
        w.roll_day("d1");
        assert_eq!(w.log.intake_ml, 500);
        w.roll_day("d2");
        assert_eq!((w.log.intake_ml, w.log.refills, w.log.next_remind, w.log.date.as_str()), (0, 0, 0, "d2"));
    }

    #[test]
    fn reminder_schedule_snooze_and_goal() {
        let s = ws();
        let mut w = WaterService { path: None, log: WaterLog { date: "d".into(), ..Default::default() } };
        assert!(!w.take_due(&s, 1000, 10)); // first call just schedules
        let at = w.log.next_remind;
        assert_eq!(at, 1000 + 2 * 3600);
        assert!(!w.take_due(&s, at - 1, 10));
        assert!(!w.take_due(&s, at, 23)); // outside active hours: held
        assert!(w.take_due(&s, at + 5, 10));
        assert!(!w.take_due(&s, at + 6, 10)); // rescheduled
        w.snooze(5000);
        assert_eq!(w.log.next_remind, 5000 + SNOOZE_SECS);
        assert!(w.take_due(&s, 5000 + SNOOZE_SECS, 10));
        // Goal reached: silent. Disabled: silent.
        w.log.intake_ml = 2000;
        w.log.next_remind = 1;
        assert!(!w.take_due(&s, 99999, 10));
        w.log.intake_ml = 0;
        assert!(!w.take_due(&WaterSettings { enabled: false, ..s }, 99999, 10));
    }
}
