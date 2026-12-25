//! Battery popup of the menu bar.

use super::{
    push_pill_chrome, DockWidget, PopupItem, PopupSection, WidgetAction, WidgetCommand,
    WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

const GREEN: [f32; 4] = [0.20, 0.78, 0.35, 1.0];
const YELLOW: [f32; 4] = [1.0, 0.80, 0.0, 1.0];
const RED: [f32; 4] = [1.0, 0.27, 0.23, 1.0];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Power {
    percent: Option<u8>,
    plugged: bool,
    charging: bool,
    saver: bool,
    secs_left: Option<u32>,
}

impl Power {
    #[cfg(windows)]
    fn now() -> Self {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s = SYSTEM_POWER_STATUS::default();
        // 128: no battery. 255 and u32::MAX: unknown.
        if unsafe { GetSystemPowerStatus(&mut s) }.is_err() || s.BatteryFlag & 128 != 0 {
            return Self::default();
        }
        Self {
            percent: (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent),
            plugged: s.ACLineStatus == 1,
            charging: s.BatteryFlag & 8 != 0,
            saver: s.SystemStatusFlag == 1,
            secs_left: (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime),
        }
    }

    #[cfg(not(windows))]
    fn now() -> Self {
        Self::default()
    }

    /// Label and value of the last row.
    fn status(&self) -> (&'static str, String) {
        if self.plugged {
            let text = match self.percent {
                _ if self.charging => "Charging",
                Some(100) => "Fully charged",
                _ => "Not charging",
            };
            return ("Status", text.to_string());
        }
        let left = match self.secs_left.map(|s| (s / 3600, s % 3600 / 60)) {
            None => "Calculating...".to_string(),
            Some((0, m)) => format!("{m} min"),
            Some((h, m)) => format!("{h} h {m} min"),
        };
        ("Time left", left)
    }

    fn color(&self) -> [f32; 4] {
        match self.percent {
            _ if self.plugged => GREEN,
            _ if self.saver => YELLOW,
            Some(0..=20) => RED,
            _ => GREEN,
        }
    }

    fn model(&self) -> WidgetPopupModel {
        let mut model = WidgetPopupModel::new("battery", "Battery");
        model.subtitle = Some(self.percent.map_or("--".to_string(), |p| format!("{p}%")));
        model.accent_rgba = self.color();
        let row = |id: &str, title: &str, value: String| {
            let mut item = PopupItem::new(id, title, WidgetAction::Click);
            item.value = Some(value);
            item
        };
        let source = if self.plugged { "Power adapter" } else { "Battery" };
        let mut first = row("source", "Power source", source.to_string());
        first.progress = Some(self.percent.unwrap_or(0) as f32 / 100.0);
        let (label, value) = self.status();
        model.sections = vec![PopupSection::new(None::<String>, vec![first, row("status", label, value)])];
        model
    }
}

/// Only opens from the menu bar; it has no pill on the Dock.
pub struct BatteryWidget;

impl DockWidget for BatteryWidget {
    fn id(&self) -> &'static str {
        "battery"
    }

    fn label(&self) -> &'static str {
        "Battery"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        bar_height.max(56.0)
    }

    fn is_visible(&self, _config: &DockWidgetsConfig) -> bool {
        false
    }

    fn tick(&mut self, _dt_secs: f32) -> bool {
        false
    }

    fn build_bar_quads(&self, bounds: WidgetRect, hovered: bool, pressed: bool, out: &mut Vec<UiQuad>) {
        push_pill_chrome(bounds, hovered, pressed, GREEN, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        Some(Power::now().model())
    }

    fn handle_action(&mut self, _action: &WidgetAction) -> WidgetCommand {
        WidgetCommand::OpenPopup("battery")
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some("Battery".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_the_battery_lasts_or_how_it_charges() {
        let on = |percent, plugged, charging, secs_left| Power {
            percent: Some(percent),
            plugged,
            charging,
            secs_left,
            saver: false,
        };
        assert_eq!(on(82, false, false, Some(7_500)).status(), ("Time left", "2 h 5 min".into()));
        assert_eq!(on(9, false, false, Some(1_500)).status().1, "25 min");
        assert_eq!(on(82, false, false, None).status().1, "Calculating...");
        assert_eq!(on(82, true, true, None).status(), ("Status", "Charging".into()));
        assert_eq!(on(100, true, false, None).status().1, "Fully charged");
        assert_eq!(on(80, true, false, None).status().1, "Not charging");
        assert_eq!(on(15, false, false, None).color(), RED);
        assert_eq!(on(15, true, true, None).color(), GREEN);

        let model = on(82, false, false, None).model();
        assert_eq!(model.subtitle.as_deref(), Some("82%"));
        assert_eq!(model.sections[0].items[0].progress, Some(0.82));
    }
}
