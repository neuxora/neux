//! Windows Virtual Desktops / macOS Spaces switcher widget.

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Metadata for a single virtual desktop / space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub window_count: usize,
}

/// Virtual Desktops / Spaces switcher widget.
pub struct WorkspaceWidget {
    pub workspaces: Vec<WorkspaceInfo>,
    pub active_index: usize,
    sync_accum_secs: f32,
}

impl Default for WorkspaceWidget {
    fn default() -> Self {
        let mut w = Self {
            workspaces: Vec::new(),
            active_index: 0,
            sync_accum_secs: 0.0,
        };
        w.sync_from_os();
        w
    }
}

impl WorkspaceWidget {
    /// Sync desktop list and active index from Windows Explorer's real Virtual Desktop registry.
    pub fn sync_from_os(&mut self) -> bool {
        let snap = crate::os_actions::list_virtual_desktops();
        let next: Vec<WorkspaceInfo> = snap
            .names
            .into_iter()
            .enumerate()
            .map(|(index, name)| WorkspaceInfo {
                index,
                id: format!("desktop-{}", index + 1),
                name,
                window_count: 0,
            })
            .collect();
        let changed = self.workspaces != next || self.active_index != snap.active_index;
        self.workspaces = next;
        self.active_index = snap.active_index.min(self.workspaces.len().saturating_sub(1));
        changed
    }
    pub fn active_workspace(&self) -> Option<&WorkspaceInfo> {
        self.workspaces.get(self.active_index)
    }

    pub fn cycle(&mut self, delta: isize) -> usize {
        if self.workspaces.is_empty() {
            return 0;
        }
        let len = self.workspaces.len() as isize;
        self.active_index = ((self.active_index as isize + delta).rem_euclid(len)) as usize;
        self.active_index
    }

    pub fn add_workspace(&mut self, name: Option<String>) -> usize {
        let index = self.workspaces.len();
        self.workspaces.push(WorkspaceInfo {
            index,
            id: format!("desktop-{}", index + 1),
            name: name.unwrap_or_else(|| format!("Desktop {}", index + 1)),
            window_count: 0,
        });
        self.active_index = index;
        index
    }
}

impl DockWidget for WorkspaceWidget {
    fn id(&self) -> &'static str {
        "workspace"
    }

    fn label(&self) -> &'static str {
        "Workspaces"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.25).clamp(58.0, 74.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.workspaces
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        self.sync_accum_secs += dt_secs;
        if self.sync_accum_secs >= 1.2 {
            self.sync_accum_secs = 0.0;
            return self.sync_from_os();
        }
        false
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let accent = [0.46, 0.68, 1.0, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Spaces");
        model.subtitle = self.active_workspace().map(|w| format!("Active: {}", w.name));
        model.width_logical = 280.0;

        let items = self
            .workspaces
            .iter()
            .enumerate()
            .map(|(idx, ws)| {
                let mut item = PopupItem::new(
                    ws.id.clone(),
                    ws.name.clone(),
                    WidgetAction::SelectItem(idx.to_string()),
                );
                item.subtitle = Some(format!("{} windows", ws.window_count));
                if idx == self.active_index {
                    item.badge = Some("ACTIVE".into());
                    item.accent_rgba = Some([0.46, 0.68, 1.0, 1.0]);
                }
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Virtual Desktops"), items)];
        model.footer_actions = vec![PopupButton::primary(
            "+ New Desktop",
            WidgetAction::Trigger("new_desktop".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::Scroll(delta) => {
                let step = if *delta >= 0.0 { -1 } else { 1 };
                let idx = self.cycle(step);
                WidgetCommand::SwitchWorkspace(idx)
            }
            WidgetAction::SelectItem(idx_str) => {
                if let Ok(idx) = idx_str.parse::<usize>() {
                    if idx < self.workspaces.len() {
                        self.active_index = idx;
                        return WidgetCommand::SwitchWorkspace(idx);
                    }
                }
                WidgetCommand::None
            }
            WidgetAction::Trigger(cmd) if cmd == "new_desktop" => {
                self.add_workspace(None);
                WidgetCommand::CreateWorkspace
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(format!("D{}", self.active_index + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_widget_switches_and_creates_desktops() {
        let mut ws = WorkspaceWidget {
            workspaces: vec![
                WorkspaceInfo {
                    index: 0,
                    id: "desktop-1".into(),
                    name: "Desktop 1".into(),
                    window_count: 0,
                },
                WorkspaceInfo {
                    index: 1,
                    id: "desktop-2".into(),
                    name: "Desktop 2".into(),
                    window_count: 0,
                },
            ],
            active_index: 0,
            sync_accum_secs: 0.0,
        };
        assert_eq!(ws.active_index, 0);
        let cmd = ws.handle_action(&WidgetAction::SelectItem("1".into()));
        assert_eq!(cmd, WidgetCommand::SwitchWorkspace(1));
        assert_eq!(ws.active_index, 1);

        let create = ws.handle_action(&WidgetAction::Trigger("new_desktop".into()));
        assert_eq!(create, WidgetCommand::CreateWorkspace);
        assert_eq!(ws.workspaces.len(), 3);
        assert_eq!(ws.active_index, 2);
    }
}
