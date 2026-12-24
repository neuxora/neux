//! Prayer times pill (next prayer countdown) and 5-prayer schedule popup model.

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Single daily prayer entry with minute-of-day timestamp (`0..1440`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrayerEntry {
    pub name: String,
    pub minute_of_day: u16,
}

impl PrayerEntry {
    pub fn formatted_time(&self) -> String {
        format!("{:02}:{:02}", self.minute_of_day / 60, self.minute_of_day % 60)
    }
}

/// Complete 5-prayer daily schedule for a location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrayerSchedule {
    pub location: String,
    pub method: String,
    pub prayers: Vec<PrayerEntry>,
}

impl Default for PrayerSchedule {
    fn default() -> Self {
        Self {
            location: "Local".into(),
            method: "MWL".into(),
            prayers: vec![
                PrayerEntry { name: "Fajr".into(), minute_of_day: 5 * 60 + 10 },
                PrayerEntry { name: "Dhuhr".into(), minute_of_day: 12 * 60 + 30 },
                PrayerEntry { name: "Asr".into(), minute_of_day: 15 * 60 + 45 },
                PrayerEntry { name: "Maghrib".into(), minute_of_day: 18 * 60 + 20 },
                PrayerEntry { name: "Isha".into(), minute_of_day: 19 * 60 + 45 },
            ],
        }
    }
}

/// Prayer times pill and 5-prayer schedule popup widget.
pub struct PrayerWidget {
    pub schedule: PrayerSchedule,
    /// Current minute of day (`0..1440`) updated by the runtime clock.
    pub current_minute_of_day: u16,
}

impl Default for PrayerWidget {
    fn default() -> Self {
        Self {
            schedule: PrayerSchedule::default(),
            current_minute_of_day: 11 * 60 + 15,
        }
    }
}

impl PrayerWidget {
    /// Return `(index, &PrayerEntry, minutes_until)` for the next upcoming prayer.
    pub fn next_prayer(&self) -> Option<(usize, &PrayerEntry, u16)> {
        if self.schedule.prayers.is_empty() {
            return None;
        }
        for (idx, entry) in self.schedule.prayers.iter().enumerate() {
            if entry.minute_of_day > self.current_minute_of_day {
                return Some((idx, entry, entry.minute_of_day - self.current_minute_of_day));
            }
        }
        // Wrap around to tomorrow's Fajr
        let first = &self.schedule.prayers[0];
        let mins = (24 * 60 - self.current_minute_of_day) + first.minute_of_day;
        Some((0, first, mins))
    }

    pub fn countdown_label(&self) -> String {
        match self.next_prayer() {
            Some((_, entry, mins)) => {
                let h = mins / 60;
                let m = mins % 60;
                if h > 0 {
                    format!("{} in {}h {}m", entry.name, h, m)
                } else {
                    format!("{} in {}m", entry.name, m)
                }
            }
            None => "Prayer".into(),
        }
    }
}

impl DockWidget for PrayerWidget {
    fn id(&self) -> &'static str {
        "prayer"
    }

    fn label(&self) -> &'static str {
        "Prayer Times"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.55).clamp(76.0, 102.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.prayer_times
    }

    fn tick(&mut self, _dt_secs: f32) -> bool {
        false
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let accent = [0.30, 0.84, 0.66, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let next_idx = self.next_prayer().map(|(i, _, _)| i);
        let mut model = WidgetPopupModel::new(self.id(), self.countdown_label());
        model.subtitle = Some(format!(
            "{} · {}",
            self.schedule.location, self.schedule.method
        ));
        model.accent_rgba = [0.30, 0.84, 0.66, 1.0];
        model.width_logical = 300.0;

        let items = self
            .schedule
            .prayers
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let time_str = p.formatted_time();
                let mut item = PopupItem::new(
                    format!("prayer_{idx}"),
                    p.name.clone(),
                    WidgetAction::SelectItem(format!("{} · {}", p.name, time_str)),
                );
                item.value = Some(time_str);
                if next_idx == Some(idx) {
                    item.badge = Some("Next".into());
                    item.accent_rgba = Some([0.30, 0.84, 0.66, 1.0]);
                } else if p.minute_of_day <= self.current_minute_of_day {
                    item.subtitle = Some("Passed".into());
                }
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Daily Schedule"), items)];
        model.footer_actions = vec![PopupButton::new(
            "Refresh",
            WidgetAction::Trigger("refresh".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(text) => WidgetCommand::CopyToClipboard(text.clone()),
            WidgetAction::Trigger(cmd) if cmd == "refresh" => {
                use chrono::Timelike;
                let now = chrono::Local::now();
                self.current_minute_of_day = (now.hour() * 60 + now.minute()) as u16;
                WidgetCommand::Redraw
            }
            _ => WidgetCommand::None,
        }
    }

    fn on_live_data(&mut self, data: &crate::DockLiveData) {
        if let Some(entries) = &data.prayer_schedule {
            let parsed: Vec<PrayerEntry> = entries
                .iter()
                .filter_map(|(name, hhmm, _is_next)| {
                    let (h_str, m_str) = hhmm.split_once(':')?;
                    let h: u16 = h_str.trim().parse().ok()?;
                    let m: u16 = m_str.trim().parse().ok()?;
                    if h < 24 && m < 60 {
                        Some(PrayerEntry {
                            name: name.clone(),
                            minute_of_day: h * 60 + m,
                        })
                    } else {
                        None
                    }
                })
                .collect();
            if !parsed.is_empty() {
                self.schedule.prayers = parsed;
            }
            use chrono::Timelike;
            let now = chrono::Local::now();
            self.current_minute_of_day = (now.hour() * 60 + now.minute()) as u16;
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        match self.next_prayer() {
            Some((_, entry, _)) => Some(entry.formatted_time()),
            None => Some("Prayer".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prayer_widget_computes_next_prayer_and_wraparound() {
        let mut pw = PrayerWidget::default();
        pw.current_minute_of_day = 12 * 60; // 12:00 -> Dhuhr at 12:30 (30m)
        let (idx, entry, mins) = pw.next_prayer().expect("next prayer");
        assert_eq!(idx, 1);
        assert_eq!(entry.name, "Dhuhr");
        assert_eq!(mins, 30);

        pw.current_minute_of_day = 23 * 60; // 23:00 -> wraps to Fajr at 05:10 (370m)
        let (idx, entry, mins) = pw.next_prayer().expect("wraparound");
        assert_eq!(idx, 0);
        assert_eq!(entry.name, "Fajr");
        assert_eq!(mins, 60 + 5 * 60 + 10);
    }

    #[test]
    fn prayer_widget_applies_live_schedule_and_copies_on_select() {
        let mut pw = PrayerWidget::default();
        let live = crate::DockLiveData {
            prayer_schedule: Some(vec![
                ("Subuh".into(), "04:38".into(), false),
                ("Dzuhur".into(), "11:55".into(), true),
                ("Ashar".into(), "15:14".into(), false),
                ("Maghrib".into(), "17:52".into(), false),
                ("Isya".into(), "19:02".into(), false),
            ]),
            ..Default::default()
        };
        pw.on_live_data(&live);
        assert_eq!(pw.schedule.prayers.len(), 5);
        assert_eq!(pw.schedule.prayers[0].name, "Subuh");
        assert_eq!(pw.schedule.prayers[0].formatted_time(), "04:38");

        let cmd = pw.handle_action(&WidgetAction::SelectItem("Maghrib · 17:52".into()));
        assert_eq!(cmd, WidgetCommand::CopyToClipboard("Maghrib · 17:52".into()));
    }
}
