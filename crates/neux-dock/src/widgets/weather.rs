//! Weather pill and forecast popup model widget.

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Sky / precipitation condition rendered in the Weather pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WeatherCondition {
    #[default]
    Clear,
    PartlyCloudy,
    Cloudy,
    Rain,
    Storm,
    Snow,
    Fog,
}

impl WeatherCondition {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::PartlyCloudy => "Partly Cloudy",
            Self::Cloudy => "Cloudy",
            Self::Rain => "Rain",
            Self::Storm => "Storm",
            Self::Snow => "Snow",
            Self::Fog => "Fog",
        }
    }

    pub fn accent_rgba(self) -> [f32; 4] {
        match self {
            Self::Clear => [1.0, 0.78, 0.28, 1.0],
            Self::PartlyCloudy => [0.95, 0.82, 0.45, 1.0],
            Self::Cloudy | Self::Fog => [0.72, 0.78, 0.86, 1.0],
            Self::Rain => [0.36, 0.74, 1.0, 1.0],
            Self::Storm => [0.58, 0.48, 0.96, 1.0],
            Self::Snow => [0.85, 0.94, 1.0, 1.0],
        }
    }
}

/// Single day forecast row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastDay {
    pub day_label: String,
    pub condition: WeatherCondition,
    pub high_c: f32,
    pub low_c: f32,
    pub precip_pct: u8,
}

/// Current weather snapshot displayed by [`WeatherWidget`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherSnapshot {
    pub location: String,
    pub temp_c: f32,
    pub feels_like_c: f32,
    pub humidity_pct: u8,
    pub wind_kph: f32,
    pub condition: WeatherCondition,
    pub forecast: Vec<ForecastDay>,
}

impl Default for WeatherSnapshot {
    fn default() -> Self {
        Self {
            location: "Local Weather".into(),
            temp_c: 22.0,
            feels_like_c: 21.0,
            humidity_pct: 48,
            wind_kph: 11.0,
            condition: WeatherCondition::PartlyCloudy,
            forecast: vec![
                ForecastDay {
                    day_label: "Today".into(),
                    condition: WeatherCondition::PartlyCloudy,
                    high_c: 24.0,
                    low_c: 16.0,
                    precip_pct: 10,
                },
                ForecastDay {
                    day_label: "Tomorrow".into(),
                    condition: WeatherCondition::Clear,
                    high_c: 26.0,
                    low_c: 17.0,
                    precip_pct: 0,
                },
                ForecastDay {
                    day_label: "Day 3".into(),
                    condition: WeatherCondition::Rain,
                    high_c: 20.0,
                    low_c: 14.0,
                    precip_pct: 70,
                },
                ForecastDay {
                    day_label: "Day 4".into(),
                    condition: WeatherCondition::Cloudy,
                    high_c: 22.0,
                    low_c: 15.0,
                    precip_pct: 30,
                },
                ForecastDay {
                    day_label: "Day 5".into(),
                    condition: WeatherCondition::Clear,
                    high_c: 27.0,
                    low_c: 18.0,
                    precip_pct: 5,
                },
            ],
        }
    }
}

fn default_hourly_slots() -> Vec<crate::HourlyForecastSlot> {
    vec![
        crate::HourlyForecastSlot {
            hour_label: "Now".into(),
            temp_c: 22.0,
            condition: WeatherCondition::PartlyCloudy,
        },
        crate::HourlyForecastSlot {
            hour_label: "+1h".into(),
            temp_c: 23.0,
            condition: WeatherCondition::PartlyCloudy,
        },
        crate::HourlyForecastSlot {
            hour_label: "+2h".into(),
            temp_c: 24.0,
            condition: WeatherCondition::Clear,
        },
        crate::HourlyForecastSlot {
            hour_label: "+3h".into(),
            temp_c: 24.0,
            condition: WeatherCondition::Clear,
        },
        crate::HourlyForecastSlot {
            hour_label: "+4h".into(),
            temp_c: 22.0,
            condition: WeatherCondition::Cloudy,
        },
        crate::HourlyForecastSlot {
            hour_label: "+5h".into(),
            temp_c: 20.0,
            condition: WeatherCondition::Cloudy,
        },
    ]
}

/// Compact Weather pill and multi-day forecast popup widget.
pub struct WeatherWidget {
    pub snapshot: WeatherSnapshot,
    pub hourly: Vec<crate::HourlyForecastSlot>,
    pub use_fahrenheit: bool,
    unit_overridden: bool,
}

impl Default for WeatherWidget {
    fn default() -> Self {
        Self {
            snapshot: WeatherSnapshot::default(),
            hourly: default_hourly_slots(),
            use_fahrenheit: false,
            unit_overridden: false,
        }
    }
}

impl WeatherWidget {
    pub fn format_temp(&self, celsius: f32) -> String {
        if self.use_fahrenheit {
            format!("{:.0}°F", celsius * 9.0 / 5.0 + 32.0)
        } else {
            format!("{:.0}°C", celsius)
        }
    }
}

impl DockWidget for WeatherWidget {
    fn id(&self) -> &'static str {
        "weather"
    }

    fn label(&self) -> &'static str {
        "Weather"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.45).clamp(72.0, 94.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.weather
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
        let accent = self.snapshot.condition.accent_rgba();
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(
            self.id(),
            format!(
                "{} · {}",
                self.format_temp(self.snapshot.temp_c),
                self.snapshot.condition.label()
            ),
        );
        model.subtitle = Some(format!(
            "{} · Feels {} · {}% humidity · {:.0} km/h",
            self.snapshot.location,
            self.format_temp(self.snapshot.feels_like_c),
            self.snapshot.humidity_pct,
            self.snapshot.wind_kph
        ));
        model.accent_rgba = self.snapshot.condition.accent_rgba();
        model.width_logical = 420.0;
        model.max_height_logical = 500.0;

        let hourly_items: Vec<PopupItem> = self
            .hourly
            .iter()
            .take(6)
            .enumerate()
            .map(|(i, slot)| {
                let temp_str = self.format_temp(slot.temp_c);
                let summary = format!(
                    "{}: {} ({})",
                    slot.hour_label,
                    temp_str,
                    slot.condition.label()
                );
                let mut item = PopupItem::new(
                    format!("hour_{i}"),
                    slot.hour_label.clone(),
                    WidgetAction::SelectItem(summary),
                );
                item.subtitle = Some(slot.condition.label().to_string());
                item.value = Some(temp_str);
                item.accent_rgba = Some(slot.condition.accent_rgba());
                item
            })
            .collect();

        let forecast_items: Vec<PopupItem> = self
            .snapshot
            .forecast
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, day)| {
                let summary = format!(
                    "{}: {} ({} / {})",
                    day.day_label,
                    day.condition.label(),
                    self.format_temp(day.low_c),
                    self.format_temp(day.high_c)
                );
                let mut item = PopupItem::new(
                    format!("day_{i}"),
                    day.day_label.clone(),
                    WidgetAction::SelectItem(summary),
                );
                item.subtitle = Some(format!(
                    "{} · {}% precip",
                    day.condition.label(),
                    day.precip_pct
                ));
                item.value = Some(format!(
                    "{} / {}",
                    self.format_temp(day.low_c),
                    self.format_temp(day.high_c)
                ));
                item.accent_rgba = Some(day.condition.accent_rgba());
                item
            })
            .collect();

        model.sections = vec![
            PopupSection::new(Some("Hourly"), hourly_items),
            PopupSection::new(Some("Forecast"), forecast_items),
        ];
        model.footer_actions = vec![PopupButton::new(
            if self.use_fahrenheit {
                "Switch to °C"
            } else {
                "Switch to °F"
            },
            WidgetAction::Trigger("toggle_unit".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(summary) => WidgetCommand::CopyToClipboard(summary.clone()),
            WidgetAction::Trigger(cmd) if cmd == "toggle_unit" => {
                self.use_fahrenheit = !self.use_fahrenheit;
                self.unit_overridden = true;
                WidgetCommand::Redraw
            }
            _ => WidgetCommand::None,
        }
    }

    fn on_live_data(&mut self, data: &crate::DockLiveData) {
        if let Some(w) = &data.weather {
            self.snapshot.location = w.location.clone();
            self.snapshot.temp_c = w.temp_c;
            self.snapshot.feels_like_c = w.feels_like_c;
            self.snapshot.humidity_pct = w.humidity_pct;
            self.snapshot.wind_kph = w.wind_kph;
            self.snapshot.condition = w.condition;
            if !w.hourly.is_empty() {
                self.hourly = w.hourly.iter().take(6).cloned().collect();
            }
            if !w.daily.is_empty() {
                self.snapshot.forecast = w
                    .daily
                    .iter()
                    .take(7)
                    .map(|d| ForecastDay {
                        day_label: d.day_label.clone(),
                        condition: d.condition,
                        high_c: d.high_c,
                        low_c: d.low_c,
                        precip_pct: d.precip_pct,
                    })
                    .collect();
            }
            if !self.unit_overridden {
                self.use_fahrenheit = w.use_fahrenheit;
            }
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(self.format_temp(self.snapshot.temp_c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_widget_toggles_units_and_builds_hourly_and_forecast_popup() {
        let mut w = WeatherWidget::default();
        assert_eq!(w.format_temp(20.0), "20°C");
        w.handle_action(&WidgetAction::Trigger("toggle_unit".into()));
        assert_eq!(w.format_temp(20.0), "68°F");

        let popup = w.build_popup_model().expect("popup model");
        assert_eq!(popup.sections.len(), 2);
        assert_eq!(popup.sections[0].title.as_deref(), Some("Hourly"));
        assert_eq!(popup.sections[0].items.len(), 6);
        assert_eq!(popup.sections[1].title.as_deref(), Some("Forecast"));
        assert_eq!(popup.sections[1].items.len(), 5);
    }
}
