//! Pomodoro focus timer: pure phase/round state machine + daily stats (`data/focus.json`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::services::store::{app_data_dir, write_json_atomic, PomodoroSettings};

/// G5: counts popups/notifications muted during a Focus phase (importers: main.rs; schema: none, in-memory).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FocusSummary {
    pub muted_popups: u32,
    pub notifications: u32,
}

impl FocusSummary {
    pub fn start(&mut self) {
        *self = Self::default();
    }
    pub fn record_popup(&mut self) {
        self.muted_popups += 1;
    }
    pub fn record_notifications(&mut self, n: u32) {
        self.notifications += n;
    }
    /// Take the totals; `Some(peek title)` when anything was muted.
    pub fn finish(&mut self) -> Option<String> {
        let n = self.muted_popups + self.notifications;
        *self = Self::default();
        (n > 0).then(|| format!("Focus done · {n} notification{}", if n == 1 { "" } else { "s" }))
    }
}

/// Focus sessions per round before a long break.
pub const SESSIONS_PER_ROUND: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Focus => "Focus",
            Phase::ShortBreak => "Short break",
            Phase::LongBreak => "Long break",
        }
    }
}

pub fn phase_ms(phase: Phase, s: &PomodoroSettings) -> u64 {
    let min = match phase {
        Phase::Focus => s.focus_min,
        Phase::ShortBreak => s.short_break_min,
        Phase::LongBreak => s.long_break_min,
    };
    min.clamp(1, 180) as u64 * 60_000
}

/// Result of advancing the timer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Advance {
    /// Milliseconds of focus time that elapsed (for daily stats).
    pub focus_ms: u64,
    /// Phase that just finished, if any.
    pub finished: Option<Phase>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusTimer {
    pub phase: Phase,
    pub remaining_ms: u64,
    pub running: bool,
    /// Focus sessions completed in the current round (0..4).
    pub done_in_round: u8,
}

impl FocusTimer {
    pub fn new(s: &PomodoroSettings) -> Self {
        Self {
            phase: Phase::Focus,
            remaining_ms: phase_ms(Phase::Focus, s),
            running: false,
            done_in_round: 0,
        }
    }

    /// Filled session dots for the round display (a long break shows a full round).
    pub fn dots_filled(&self) -> u8 {
        if self.phase == Phase::LongBreak {
            SESSIONS_PER_ROUND
        } else {
            self.done_in_round
        }
    }

    /// 0..=1 progress through the current phase.
    pub fn progress(&self, s: &PomodoroSettings) -> f32 {
        let total = phase_ms(self.phase, s).max(1) as f32;
        (1.0 - self.remaining_ms as f32 / total).clamp(0.0, 1.0)
    }

    pub fn toggle(&mut self) {
        self.running = !self.running;
    }

    /// Back to the full length of the current phase, stopped.
    pub fn reset(&mut self, s: &PomodoroSettings) {
        self.running = false;
        self.remaining_ms = phase_ms(self.phase, s);
    }

    /// Re-read durations; only touches an idle (stopped, untouched) timer.
    pub fn apply_settings(&mut self, s: &PomodoroSettings) {
        if !self.running {
            self.remaining_ms = phase_ms(self.phase, s);
        }
    }

    fn enter(&mut self, phase: Phase, s: &PomodoroSettings) {
        self.phase = phase;
        self.remaining_ms = phase_ms(phase, s);
        self.running = false;
    }

    /// Phase after `phase` completes normally (counts a focus session).
    fn complete(&mut self, s: &PomodoroSettings) -> Phase {
        let finished = self.phase;
        match finished {
            Phase::Focus => {
                self.done_in_round += 1;
                if self.done_in_round >= SESSIONS_PER_ROUND {
                    self.done_in_round = 0;
                    self.enter(Phase::LongBreak, s);
                } else {
                    self.enter(Phase::ShortBreak, s);
                }
            }
            Phase::ShortBreak | Phase::LongBreak => self.enter(Phase::Focus, s),
        }
        finished
    }

    /// Jump to the next phase without crediting a focus session.
    pub fn skip(&mut self, s: &PomodoroSettings) {
        match self.phase {
            Phase::Focus => self.enter(Phase::ShortBreak, s),
            _ => self.enter(Phase::Focus, s),
        }
    }

    /// Advance by `dt_ms`. Finishing a phase stops the timer on the next phase.
    pub fn advance(&mut self, dt_ms: u64, s: &PomodoroSettings) -> Advance {
        if !self.running {
            return Advance::default();
        }
        let was_focus = self.phase == Phase::Focus;
        if dt_ms < self.remaining_ms {
            self.remaining_ms -= dt_ms;
            return Advance { focus_ms: if was_focus { dt_ms } else { 0 }, finished: None };
        }
        let used = self.remaining_ms;
        let finished = self.complete(s);
        Advance { focus_ms: if was_focus { used } else { 0 }, finished: Some(finished) }
    }
}

/// `mm:ss` for a remaining duration (rounded up so 0:00 only shows at the end).
pub fn fmt_mmss(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct FocusStats {
    /// `YYYY-MM-DD`
    pub date: String,
    pub focus_secs: u64,
    pub sessions: u32,
}

impl FocusStats {
    /// Reset when the calendar day changed. Returns true if reset.
    pub fn roll_day(&mut self, today: &str) -> bool {
        if self.date == today {
            return false;
        }
        self.date = today.to_string();
        self.focus_secs = 0;
        self.sessions = 0;
        true
    }

    pub fn minutes(&self) -> u64 {
        self.focus_secs / 60
    }
}

/// Timer + persisted daily stats.
pub struct FocusService {
    path: Option<PathBuf>,
    pub timer: FocusTimer,
    pub stats: FocusStats,
    /// Unsaved sub-second remainder of focus time.
    carry_ms: u64,
    dirty_secs: u64,
}

impl FocusService {
    pub fn open_default(s: &PomodoroSettings, today: &str) -> Self {
        Self::open_at(app_data_dir().join("data").join("focus.json"), s, today)
    }

    pub fn open_at(path: PathBuf, s: &PomodoroSettings, today: &str) -> Self {
        let mut stats: FocusStats = std::fs::read_to_string(&path)
            .ok()
            .and_then(|r| serde_json::from_str(&r).ok())
            .unwrap_or_default();
        stats.roll_day(today);
        Self { path: Some(path), timer: FocusTimer::new(s), stats, carry_ms: 0, dirty_secs: 0 }
    }

    pub fn save(&mut self) {
        self.dirty_secs = 0;
        if let Some(p) = &self.path {
            let _ = write_json_atomic(p, &self.stats);
        }
    }

    /// Drive the timer. Returns the finished phase (caller plays the chime).
    pub fn tick(&mut self, dt_ms: u64, today: &str, s: &PomodoroSettings) -> Option<Phase> {
        if self.stats.roll_day(today) {
            self.save();
        }
        let adv = self.timer.advance(dt_ms, s);
        self.carry_ms += adv.focus_ms;
        let whole = self.carry_ms / 1000;
        self.carry_ms %= 1000;
        self.stats.focus_secs += whole;
        self.dirty_secs += whole;
        if adv.finished == Some(Phase::Focus) {
            self.stats.sessions += 1;
        }
        if adv.finished.is_some() || self.dirty_secs >= 60 {
            self.save();
        }
        adv.finished
    }

    pub fn toggle(&mut self) {
        self.timer.toggle();
        if !self.timer.running {
            self.save();
        }
    }

    pub fn reset(&mut self, s: &PomodoroSettings) {
        self.timer.reset(s);
        self.save();
    }

    pub fn skip(&mut self, s: &PomodoroSettings) {
        self.timer.skip(s);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s() -> PomodoroSettings {
        PomodoroSettings { focus_min: 25, short_break_min: 5, long_break_min: 15, ..PomodoroSettings::default() }
    }

    #[test]
    fn round_of_four_then_long_break() {
        let s = s();
        let mut t = FocusTimer::new(&s);
        for i in 1..=4u8 {
            t.running = true;
            let a = t.advance(25 * 60_000, &s);
            assert_eq!(a.finished, Some(Phase::Focus));
            assert_eq!(a.focus_ms, 25 * 60_000);
            assert!(!t.running);
            if i < 4 {
                assert_eq!(t.phase, Phase::ShortBreak);
                assert_eq!(t.dots_filled(), i);
                t.running = true;
                assert_eq!(t.advance(5 * 60_000, &s).finished, Some(Phase::ShortBreak));
                assert_eq!(t.phase, Phase::Focus);
            }
        }
        assert_eq!(t.phase, Phase::LongBreak);
        assert_eq!(t.remaining_ms, 15 * 60_000);
        assert_eq!(t.dots_filled(), 4);
        t.running = true;
        t.advance(15 * 60_000, &s);
        assert_eq!((t.phase, t.done_in_round, t.dots_filled()), (Phase::Focus, 0, 0));
    }

    #[test]
    fn partial_advance_skip_reset() {
        let s = s();
        let mut t = FocusTimer::new(&s);
        assert_eq!(t.advance(1000, &s), Advance::default()); // not running
        t.toggle();
        let a = t.advance(60_000, &s);
        assert_eq!((a.focus_ms, a.finished), (60_000, None));
        assert_eq!(t.remaining_ms, 24 * 60_000);
        assert!((t.progress(&s) - 0.04).abs() < 1e-4);
        t.skip(&s); // focus skipped: no credit
        assert_eq!((t.phase, t.done_in_round, t.running), (Phase::ShortBreak, 0, false));
        t.toggle();
        let a = t.advance(1000, &s);
        assert_eq!(a.focus_ms, 0); // break time is not focus time
        t.reset(&s);
        assert_eq!((t.remaining_ms, t.running), (5 * 60_000, false));
    }

    #[test]
    fn focus_summary_counts_and_resets() {
        let mut f = FocusSummary::default();
        assert_eq!(f.finish(), None);
        f.record_popup();
        f.record_notifications(2);
        assert_eq!(f.finish().as_deref(), Some("Focus done · 3 notifications"));
        assert_eq!(f, FocusSummary::default());
        f.record_popup();
        assert_eq!(f.finish().as_deref(), Some("Focus done · 1 notification"));
        f.record_popup();
        f.start();
        assert_eq!(f.finish(), None);
    }

    #[test]
    fn formatting_and_stats_rollover() {
        assert_eq!(fmt_mmss(25 * 60_000), "25:00");
        assert_eq!(fmt_mmss(59_001), "01:00");
        assert_eq!(fmt_mmss(0), "00:00");
        let mut st = FocusStats { date: "2026-01-01".into(), focus_secs: 600, sessions: 2 };
        assert!(!st.roll_day("2026-01-01"));
        assert_eq!(st.minutes(), 10);
        assert!(st.roll_day("2026-01-02"));
        assert_eq!((st.focus_secs, st.sessions), (0, 0));
    }

    #[test]
    fn service_counts_focus_seconds_and_sessions() {
        let s = s();
        let mut f = FocusService {
            path: None,
            timer: FocusTimer::new(&s),
            stats: FocusStats { date: "d".into(), ..Default::default() },
            carry_ms: 0,
            dirty_secs: 0,
        };
        f.timer.running = true;
        assert_eq!(f.tick(1500, "d", &s), None);
        assert_eq!(f.tick(600, "d", &s), None);
        assert_eq!(f.stats.focus_secs, 2);
        assert_eq!(f.tick(25 * 60_000, "d", &s), Some(Phase::Focus));
        assert_eq!(f.stats.sessions, 1);
    }
}
