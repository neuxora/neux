//! Mascot moods (Milestone F8): pure mood selection + water-pace math.

use crate::services::water::in_active_hours;

/// Idle time after which the mascot falls asleep.
pub const SLEEPY_AFTER_SECS: u64 = 10 * 60;
/// How long the happy bounce lasts.
pub const HAPPY_SECS: f32 = 6.0;
/// Thirsty below this share of the expected linear pace.
pub const THIRSTY_PACE: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Sleepy,
    Focus,
    Happy,
    Thirsty,
    Music,
}

impl Mood {
    pub const ALL: [Mood; 6] = [Mood::Idle, Mood::Sleepy, Mood::Focus, Mood::Happy, Mood::Thirsty, Mood::Music];
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MoodInputs {
    pub happy: bool,
    pub idle_secs: u64,
    pub focus_running: bool,
    pub thirsty: bool,
    pub music: bool,
}

/// Priority: Happy > Sleepy > Focus > Thirsty > Music > Idle.
pub fn pick_mood(i: &MoodInputs) -> Mood {
    if i.happy {
        Mood::Happy
    } else if i.idle_secs > SLEEPY_AFTER_SECS {
        Mood::Sleepy
    } else if i.focus_running {
        Mood::Focus
    } else if i.thirsty {
        Mood::Thirsty
    } else if i.music {
        Mood::Music
    } else {
        Mood::Idle
    }
}

/// True when, inside the active window, intake is below 60 % of the linear pace to `goal_ml`.
/// `hour_f` is the local time as fractional hours (e.g. 14.5).
pub fn water_behind_pace(intake_ml: u32, goal_ml: u32, hour_f: f32, start: u8, end: u8) -> bool {
    if !in_active_hours(hour_f as u32, start, end) {
        return false;
    }
    let (s, e) = (start as f32 % 24.0, end as f32 % 24.0);
    let total = if (s - e).abs() < f32::EPSILON { 24.0 } else { (e - s).rem_euclid(24.0) };
    let elapsed = (hour_f - s).rem_euclid(24.0);
    let expected = goal_ml as f32 * (elapsed / total).clamp(0.0, 1.0);
    (intake_ml as f32) < expected * THIRSTY_PACE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_branch() {
        let b = MoodInputs::default();
        assert_eq!(pick_mood(&b), Mood::Idle);
        assert_eq!(pick_mood(&MoodInputs { music: true, ..b }), Mood::Music);
        assert_eq!(pick_mood(&MoodInputs { thirsty: true, ..b }), Mood::Thirsty);
        assert_eq!(pick_mood(&MoodInputs { focus_running: true, ..b }), Mood::Focus);
        assert_eq!(pick_mood(&MoodInputs { idle_secs: SLEEPY_AFTER_SECS + 1, ..b }), Mood::Sleepy);
        assert_eq!(pick_mood(&MoodInputs { idle_secs: SLEEPY_AFTER_SECS, ..b }), Mood::Idle);
        assert_eq!(pick_mood(&MoodInputs { happy: true, ..b }), Mood::Happy);
    }

    #[test]
    fn priority_order() {
        let all = MoodInputs { happy: true, idle_secs: 9999, focus_running: true, thirsty: true, music: true };
        assert_eq!(pick_mood(&all), Mood::Happy);
        assert_eq!(pick_mood(&MoodInputs { happy: false, ..all }), Mood::Sleepy);
        assert_eq!(pick_mood(&MoodInputs { happy: false, idle_secs: 0, ..all }), Mood::Focus);
        assert_eq!(pick_mood(&MoodInputs { happy: false, idle_secs: 0, focus_running: false, ..all }), Mood::Thirsty);
        assert_eq!(
            pick_mood(&MoodInputs { happy: false, idle_secs: 0, focus_running: false, thirsty: false, ..all }),
            Mood::Music
        );
    }

    #[test]
    fn water_pace() {
        // 8..22 window, goal 2000: at 15:00 half the day -> expected 1000, threshold 600.
        assert!(water_behind_pace(500, 2000, 15.0, 8, 22));
        assert!(!water_behind_pace(600, 2000, 15.0, 8, 22));
        assert!(!water_behind_pace(0, 2000, 8.0, 8, 22)); // nothing expected yet
        assert!(!water_behind_pace(0, 2000, 23.0, 8, 22)); // outside active hours
        // Overnight window 20..6: at 01:00 elapsed 5 of 10 h.
        assert!(water_behind_pace(100, 2000, 1.0, 20, 6));
        assert!(!water_behind_pace(700, 2000, 1.0, 20, 6));
    }
}
