//! 1-click Ask Neux AI widget pill triggering Neux's Ask Neux overlay.

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Compact 1-click Ask Neux AI launcher pill.
pub struct AskNeuxWidget {
    pub pulse_phase: f32,
    pub quick_prompts: Vec<String>,
}

impl Default for AskNeuxWidget {
    fn default() -> Self {
        Self {
            pulse_phase: 0.0,
            quick_prompts: vec![
                "Summarize clipboard".into(),
                "Explain selected error".into(),
                "Draft quick reply".into(),
            ],
        }
    }
}

impl DockWidget for AskNeuxWidget {
    fn id(&self) -> &'static str {
        "ask_neux"
    }

    fn label(&self) -> &'static str {
        "Ask Neux"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.45).clamp(72.0, 96.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.ask_neux
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        self.pulse_phase = (self.pulse_phase + dt_secs.clamp(0.0, 0.1) * 1.8) % std::f32::consts::TAU;
        false
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let accent = [0.56, 0.48, 1.0, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Ask Neux AI");
        model.subtitle = Some("Instant assistant overlay".into());
        model.accent_rgba = [0.56, 0.48, 1.0, 1.0];
        model.width_logical = 300.0;

        let items = self
            .quick_prompts
            .iter()
            .enumerate()
            .map(|(i, prompt)| {
                PopupItem::new(
                    format!("prompt_{i}"),
                    prompt.clone(),
                    WidgetAction::Trigger(format!("prompt:{prompt}")),
                )
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Quick Prompts"), items)];
        model.footer_actions = vec![PopupButton::primary(
            "Open Ask Neux",
            WidgetAction::Click,
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenAskNeux,
            WidgetAction::RightClick => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::Trigger(_) => WidgetCommand::OpenAskNeux,
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some("Ask".to_string())
    }
}
