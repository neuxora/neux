//! Desktop Automations widget (rule/trigger cards with enable toggle & run-now action).

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// A lightweight desktop automation rule displayed in [`AutomationsWidget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRule {
    pub id: String,
    pub name: String,
    pub trigger_summary: String,
    pub action_summary: String,
    pub enabled: bool,
    pub run_count: u32,
}

/// Desktop Automations widget with per-rule enable toggle and Run Now trigger.
pub struct AutomationsWidget {
    pub rules: Vec<AutomationRule>,
}

impl Default for AutomationsWidget {
    fn default() -> Self {
        Self {
            rules: vec![
                AutomationRule {
                    id: "focus_mode".into(),
                    name: "Focus Workspace".into(),
                    trigger_summary: "Manual / Shortcut".into(),
                    action_summary: "Mute notifications & enable Caffeine".into(),
                    enabled: true,
                    run_count: 0,
                },
                AutomationRule {
                    id: "clean_downloads".into(),
                    name: "Sort Downloads".into(),
                    trigger_summary: "Daily 21:00".into(),
                    action_summary: "Group installers & archives by date".into(),
                    enabled: false,
                    run_count: 0,
                },
            ],
        }
    }
}

impl AutomationsWidget {
    pub fn enabled_count(&self) -> usize {
        self.rules.iter().filter(|r| r.enabled).count()
    }

    pub fn toggle_rule(&mut self, id: &str) -> bool {
        if let Some(rule) = self.rules.iter_mut().find(|r| r.id == id) {
            rule.enabled = !rule.enabled;
            return true;
        }
        false
    }
}

impl DockWidget for AutomationsWidget {
    fn id(&self) -> &'static str {
        "automations"
    }

    fn label(&self) -> &'static str {
        "Automations"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.35).clamp(66.0, 88.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.automations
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
        let accent = [1.0, 0.62, 0.24, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Desktop Automations");
        model.subtitle = Some(format!(
            "{} / {} rules active",
            self.enabled_count(),
            self.rules.len()
        ));
        model.accent_rgba = [1.0, 0.62, 0.24, 1.0];
        model.width_logical = 350.0;

        let items = self
            .rules
            .iter()
            .map(|rule| {
                let mut item = PopupItem::new(
                    rule.id.clone(),
                    rule.name.clone(),
                    WidgetAction::ToggleItem(rule.id.clone()),
                );
                item.subtitle = Some(format!(
                    "{} → {}",
                    rule.trigger_summary, rule.action_summary
                ));
                item.toggled = Some(rule.enabled);
                item.badge = Some(if rule.enabled { "ON" } else { "OFF" }.into());
                item.secondary_action = Some(PopupButton::primary(
                    "Run Now",
                    WidgetAction::Trigger(format!("run:{}", rule.id)),
                ));
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Rules & Triggers"), items)];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::ToggleItem(id) => {
                if self.toggle_rule(id) {
                    WidgetCommand::Redraw
                } else {
                    WidgetCommand::None
                }
            }
            WidgetAction::Trigger(cmd) => {
                if let Some(id) = cmd.strip_prefix("run:") {
                    if let Some(rule) = self.rules.iter_mut().find(|r| r.id == id) {
                        rule.run_count += 1;
                        return WidgetCommand::RunAutomation(rule.id.clone());
                    }
                }
                WidgetCommand::None
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        let active = self.enabled_count();
        if active > 0 {
            Some(active.to_string())
        } else {
            Some("Auto".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automations_widget_toggles_rules_and_runs_now() {
        let mut auto = AutomationsWidget::default();
        assert_eq!(auto.enabled_count(), 1);

        let toggle = auto.handle_action(&WidgetAction::ToggleItem("clean_downloads".into()));
        assert_eq!(toggle, WidgetCommand::Redraw);
        assert_eq!(auto.enabled_count(), 2);

        let run = auto.handle_action(&WidgetAction::Trigger("run:focus_mode".into()));
        assert_eq!(run, WidgetCommand::RunAutomation("focus_mode".into()));
        assert_eq!(auto.rules[0].run_count, 1);
    }
}
