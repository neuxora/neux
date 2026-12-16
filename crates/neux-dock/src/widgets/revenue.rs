//! Revenue / Metrics tracker widget.

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Reporting window toggled inside the Revenue popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RevenuePeriod {
    Today,
    SevenDays,
    #[default]
    ThirtyDays,
}

impl RevenuePeriod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::SevenDays => "7d",
            Self::ThirtyDays => "30d",
        }
    }
}

/// Single KPI / revenue metric card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RevenueMetric {
    pub id: String,
    pub label: String,
    pub value_cents: i64,
    pub currency_symbol: String,
    pub delta_pct: f32,
    pub sparkline: Vec<f32>,
}

impl RevenueMetric {
    pub fn formatted_value(&self) -> String {
        let dollars = self.value_cents as f64 / 100.0;
        format!("{}{:.2}", self.currency_symbol, dollars)
    }

    pub fn formatted_compact_value(&self) -> String {
        let dollars = self.value_cents as f64 / 100.0;
        let abs = dollars.abs();
        let sign = if dollars < 0.0 { "-" } else { "" };
        if abs >= 1_000_000.0 {
            format!("{sign}{}{:.1}M", self.currency_symbol, abs / 1_000_000.0)
        } else if abs >= 1_000.0 {
            format!("{sign}{}{:.1}k", self.currency_symbol, abs / 1_000.0)
        } else {
            format!("{sign}{}{:.0}", self.currency_symbol, abs)
        }
    }

    pub fn formatted_delta(&self) -> String {
        if self.delta_pct >= 0.0 {
            format!("+{:.1}%", self.delta_pct)
        } else {
            format!("{:.1}%", self.delta_pct)
        }
    }
}

/// Revenue and SaaS/store metrics tracker widget.
pub struct RevenueWidget {
    pub period: RevenuePeriod,
    pub metrics: Vec<RevenueMetric>,
}

impl Default for RevenueWidget {
    fn default() -> Self {
        Self {
            period: RevenuePeriod::ThirtyDays,
            metrics: vec![
                RevenueMetric {
                    id: "mrr".into(),
                    label: "MRR".into(),
                    value_cents: 0,
                    currency_symbol: "$".into(),
                    delta_pct: 0.0,
                    sparkline: vec![0.2, 0.3, 0.45, 0.5, 0.7, 0.85],
                },
                RevenueMetric {
                    id: "today".into(),
                    label: "Net Volume".into(),
                    value_cents: 0,
                    currency_symbol: "$".into(),
                    delta_pct: 0.0,
                    sparkline: vec![0.3, 0.25, 0.4, 0.6, 0.55, 0.8],
                },
            ],
        }
    }
}

impl RevenueWidget {
    pub fn headline(&self) -> Option<&RevenueMetric> {
        self.metrics.first()
    }
}

impl DockWidget for RevenueWidget {
    fn id(&self) -> &'static str {
        "revenue"
    }

    fn label(&self) -> &'static str {
        "Revenue"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.35).clamp(66.0, 92.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.revenue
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
        let positive = self.headline().map(|m| m.delta_pct >= 0.0).unwrap_or(true);
        let accent = if positive {
            [0.20, 0.86, 0.54, 1.0]
        } else {
            [1.0, 0.38, 0.38, 1.0]
        };
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Revenue & Metrics");
        model.subtitle = Some(format!("Window: {}", self.period.label()));
        model.accent_rgba = [0.20, 0.86, 0.54, 1.0];
        model.width_logical = 320.0;

        let items = self
            .metrics
            .iter()
            .map(|m| {
                let mut item = PopupItem::new(
                    m.id.clone(),
                    m.label.clone(),
                    WidgetAction::SelectItem(m.id.clone()),
                );
                item.value = Some(m.formatted_value());
                item.badge = Some(m.formatted_delta());
                item.sparkline = m.sparkline.clone();
                item.accent_rgba = Some(if m.delta_pct >= 0.0 {
                    [0.20, 0.86, 0.54, 1.0]
                } else {
                    [1.0, 0.38, 0.38, 1.0]
                });
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Key Metrics"), items)];
        model.footer_actions = vec![
            PopupButton::new("Today", WidgetAction::Trigger("period:today".into())),
            PopupButton::new("7d", WidgetAction::Trigger("period:7d".into())),
            PopupButton::new("30d", WidgetAction::Trigger("period:30d".into())),
        ];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(id) => {
                if let Some(m) = self.metrics.iter().find(|m| m.id == *id) {
                    return WidgetCommand::CopyToClipboard(format!(
                        "{}: {} ({})",
                        m.label,
                        m.formatted_value(),
                        m.formatted_delta()
                    ));
                }
                WidgetCommand::None
            }
            WidgetAction::Trigger(cmd) => match cmd.as_str() {
                "period:today" => {
                    self.period = RevenuePeriod::Today;
                    WidgetCommand::Redraw
                }
                "period:7d" => {
                    self.period = RevenuePeriod::SevenDays;
                    WidgetCommand::Redraw
                }
                "period:30d" => {
                    self.period = RevenuePeriod::ThirtyDays;
                    WidgetCommand::Redraw
                }
                _ => WidgetCommand::None,
            },
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(
            self.headline()
                .map(RevenueMetric::formatted_compact_value)
                .unwrap_or_else(|| "$0".into()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revenue_widget_formats_metrics_and_switches_periods() {
        let mut rev = RevenueWidget::default();
        rev.metrics[0].value_cents = 123_450;
        rev.metrics[0].delta_pct = 12.5;
        assert_eq!(rev.metrics[0].formatted_value(), "$1234.50");
        assert_eq!(rev.metrics[0].formatted_delta(), "+12.5%");

        rev.handle_action(&WidgetAction::Trigger("period:7d".into()));
        assert_eq!(rev.period, RevenuePeriod::SevenDays);
    }
}
