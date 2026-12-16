//! Live Windows System Tray applications widget for Neux Dock.

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::tray_apps::{activate_tray_app, list_running_tray_apps, TrayAppEntry};
use crate::{DockWidgetsConfig, UiQuad};

const TRAY_ACCENT_RGBA: [f32; 4] = [0.38, 0.78, 1.0, 1.0];

/// Dock widget displaying live running Windows System Tray applications.
pub struct TrayAppsWidget {
    pub apps: Vec<TrayAppEntry>,
    refresh_accum_secs: f32,
}

impl Default for TrayAppsWidget {
    fn default() -> Self {
        let mut widget = Self {
            apps: Vec::new(),
            refresh_accum_secs: 0.0,
        };
        widget.refresh();
        widget
    }
}

impl TrayAppsWidget {
    /// Construct a `TrayAppsWidget` pre-populated with explicit entries (useful for tests).
    pub fn with_entries(apps: Vec<TrayAppEntry>) -> Self {
        Self {
            apps,
            refresh_accum_secs: 0.0,
        }
    }

    /// Rescan live Windows System Tray apps and reset the refresh timer.
    pub fn refresh(&mut self) {
        self.apps = list_running_tray_apps();
        self.refresh_accum_secs = 0.0;
    }
}

impl DockWidget for TrayAppsWidget {
    fn id(&self) -> &'static str {
        "tray_apps"
    }

    fn label(&self) -> &'static str {
        "System Tray"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.18).clamp(58.0, 78.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.tray_apps
    }

    fn tick(&mut self, _dt_secs: f32) -> bool {
        // Refresh on-click and via Refresh button only (avoid blocking Dock UI thread every 8s)
        false
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        push_pill_chrome(bounds, hovered, pressed, TRAY_ACCENT_RGBA, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "System Tray");
        model.subtitle = Some(match self.apps.len() {
            0 => "No running tray apps detected".to_string(),
            1 => "1 running app".to_string(),
            n => format!("{n} running apps"),
        });
        model.width_logical = 360.0;
        model.max_height_logical = 460.0;
        model.accent_rgba = TRAY_ACCENT_RGBA;

        let items: Vec<PopupItem> = self
            .apps
            .iter()
            .map(|entry| {
                let mut item = PopupItem::new(
                    entry.id.clone(),
                    entry.name.clone(),
                    WidgetAction::SelectItem(entry.id.clone()),
                );
                item.subtitle = Some(entry.exe_path.clone());
                item.value = Some("Open".to_string());
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Running in Tray"), items)];
        model.footer_actions = vec![PopupButton::new(
            "Refresh",
            WidgetAction::Trigger("refresh".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => {
                self.refresh();
                WidgetCommand::OpenPopup("tray_apps")
            }
            WidgetAction::SelectItem(id) => {
                if let Some(entry) = self.apps.iter().find(|e| e.id == *id) {
                    let _ = activate_tray_app(entry.pid, &entry.exe_path);
                }
                WidgetCommand::None
            }
            WidgetAction::Trigger(cmd) if cmd == "refresh" => {
                self.refresh();
                WidgetCommand::Redraw
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(format!("{} tray", self.apps.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<TrayAppEntry> {
        vec![
            TrayAppEntry {
                id: "discord.exe".to_string(),
                name: "Discord".to_string(),
                tooltip: "Discord".to_string(),
                exe_path: r"C:\Users\Alice\AppData\Local\Discord\Discord.exe".to_string(),
                pid: 4100,
                tray_hwnd: 0,
                uid: 0,
                callback_msg: 0,
                version: 0,
            },
            TrayAppEntry {
                id: "steam.exe".to_string(),
                name: "Steam".to_string(),
                tooltip: "Steam".to_string(),
                exe_path: r"C:\Program Files (x86)\Steam\steam.exe".to_string(),
                pid: 2200,
                tray_hwnd: 0,
                uid: 0,
                callback_msg: 0,
                version: 0,
            },
        ]
    }

    #[test]
    fn builds_popup_model_and_handles_actions() {
        let mut widget = TrayAppsWidget::with_entries(sample_entries());
        assert_eq!(widget.id(), "tray_apps");
        assert_eq!(widget.label(), "System Tray");
        assert_eq!(widget.bar_pill_text().as_deref(), Some("2 tray"));
        assert!(widget.bar_width_logical(56.0) >= 56.0);

        let mut quads = Vec::new();
        widget.build_bar_quads(WidgetRect::new(0.0, 0.0, 68.0, 44.0), false, false, &mut quads);
        assert_eq!(quads.len(), 1);

        let popup = widget.build_popup_model().expect("popup model");
        assert_eq!(popup.width_logical, 360.0);
        assert_eq!(popup.sections.len(), 1);
        assert_eq!(popup.sections[0].title.as_deref(), Some("Running in Tray"));
        assert_eq!(popup.sections[0].items.len(), 2);
        assert_eq!(popup.sections[0].items[0].title, "Discord");
        assert_eq!(
            popup.sections[0].items[0].subtitle.as_deref(),
            Some(r"C:\Users\Alice\AppData\Local\Discord\Discord.exe")
        );
        assert_eq!(popup.sections[0].items[0].value.as_deref(), Some("Open"));
        assert_eq!(
            popup.sections[0].items[0].action,
            WidgetAction::SelectItem("discord.exe".to_string())
        );
        assert_eq!(popup.footer_actions.len(), 1);
        assert_eq!(popup.footer_actions[0].label, "Refresh");
        assert_eq!(
            popup.footer_actions[0].action,
            WidgetAction::Trigger("refresh".to_string())
        );

        assert_eq!(
            widget.handle_action(&WidgetAction::Click),
            WidgetCommand::OpenPopup("tray_apps")
        );
        assert_eq!(
            widget.handle_action(&WidgetAction::Trigger("refresh".into())),
            WidgetCommand::Redraw
        );
        assert_eq!(
            widget.handle_action(&WidgetAction::SelectItem("nonexistent.exe".into())),
            WidgetCommand::None
        );
    }

    #[test]
    fn tick_never_blocks_ui_thread_when_idle() {
        let mut widget = TrayAppsWidget::with_entries(sample_entries());
        assert!(!widget.tick(4.0));
        assert!(!widget.tick(8.5));
        assert!(!widget.tick(1.0));
    }
}
