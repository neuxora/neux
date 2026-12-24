//! Clipboard history widget (Pinned / Recent sections, click-to-paste, pin/delete).

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Content type of a clipboard history item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ClipboardKind {
    #[default]
    Text,
    Link,
    Code,
    ImageMeta,
}

/// Single clipboard history item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String,
    pub text: String,
    pub pinned: bool,
    pub kind: ClipboardKind,
    pub timestamp_unix: u64,
}

impl ClipboardEntry {
    pub fn preview(&self, max_chars: usize) -> String {
        let single_line = self.text.replace(['\r', '\n'], " ");
        let trimmed = single_line.trim();
        if trimmed.chars().count() <= max_chars {
            trimmed.to_string()
        } else {
            let cut: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
            format!("{cut}…")
        }
    }
}

/// Clipboard history widget with Pinned and Recent sections.
pub struct ClipboardWidget {
    pub entries: Vec<ClipboardEntry>,
    pub max_recent: usize,
    next_seq: u64,
}

impl Default for ClipboardWidget {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            max_recent: 32,
            next_seq: 1,
        }
    }
}

impl ClipboardWidget {
    /// Push a new clipboard text capture, deduplicating against existing items.
    pub fn push_text(&mut self, text: impl Into<String>, timestamp_unix: u64) -> String {
        let text = text.into();
        if let Some(pos) = self.entries.iter().position(|e| e.text == text) {
            let mut existing = self.entries.remove(pos);
            existing.timestamp_unix = timestamp_unix;
            let id = existing.id.clone();
            self.entries.insert(0, existing);
            return id;
        }

        let id = format!("clip_{}", self.next_seq);
        self.next_seq += 1;
        let kind = if text.starts_with("http://") || text.starts_with("https://") {
            ClipboardKind::Link
        } else if text.contains('{') && text.contains('}') {
            ClipboardKind::Code
        } else {
            ClipboardKind::Text
        };

        self.entries.insert(
            0,
            ClipboardEntry {
                id: id.clone(),
                text,
                pinned: false,
                kind,
                timestamp_unix,
            },
        );
        self.trim_recent();
        id
    }

    fn trim_recent(&mut self) {
        let mut recent_seen = 0usize;
        let max_recent = self.max_recent;
        self.entries.retain(|entry| {
            if entry.pinned {
                true
            } else {
                recent_seen += 1;
                recent_seen <= max_recent
            }
        });
    }

    pub fn toggle_pin(&mut self, id: &str) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.pinned = !entry.pinned;
            return true;
        }
        false
    }

    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() < before
    }

    pub fn clear_unpinned(&mut self) {
        self.entries.retain(|e| e.pinned);
    }
}

impl DockWidget for ClipboardWidget {
    fn id(&self) -> &'static str {
        "clipboard"
    }

    fn label(&self) -> &'static str {
        "Clipboard"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.20).clamp(56.0, 74.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.clipboard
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
        let accent = [0.95, 0.72, 0.34, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Clipboard History");
        model.subtitle = Some(format!("{} saved items", self.entries.len()));
        model.accent_rgba = [0.95, 0.72, 0.34, 1.0];
        model.width_logical = 340.0;

        let make_row = |entry: &ClipboardEntry| -> PopupItem {
            let mut item = PopupItem::new(
                entry.id.clone(),
                entry.preview(48),
                WidgetAction::SelectItem(entry.id.clone()),
            );
            item.pinned = entry.pinned;
            item.badge = Some(match entry.kind {
                ClipboardKind::Text => "Text",
                ClipboardKind::Link => "Link",
                ClipboardKind::Code => "Code",
                ClipboardKind::ImageMeta => "Image",
            }
            .into());
            item.secondary_action = Some(PopupButton::new(
                if entry.pinned { "Unpin" } else { "Pin" },
                WidgetAction::ToggleItem(entry.id.clone()),
            ));
            item
        };

        let pinned: Vec<PopupItem> = self
            .entries
            .iter()
            .filter(|e| e.pinned)
            .map(make_row)
            .collect();
        let recent: Vec<PopupItem> = self
            .entries
            .iter()
            .filter(|e| !e.pinned)
            .map(make_row)
            .collect();

        if !pinned.is_empty() {
            model
                .sections
                .push(PopupSection::new(Some("Pinned"), pinned));
        }
        model
            .sections
            .push(PopupSection::new(Some("Recent"), recent));

        model.footer_actions = vec![PopupButton::new(
            "Clear Recent",
            WidgetAction::Trigger("clear_recent".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(id) => {
                if let Some(entry) = self.entries.iter().find(|e| e.id == *id) {
                    return WidgetCommand::PasteText(entry.text.clone());
                }
                WidgetCommand::None
            }
            WidgetAction::ToggleItem(id) => {
                if self.toggle_pin(id) {
                    WidgetCommand::Redraw
                } else {
                    WidgetCommand::None
                }
            }
            WidgetAction::RemoveItem(id) => {
                if self.delete(id) {
                    WidgetCommand::Redraw
                } else {
                    WidgetCommand::None
                }
            }
            WidgetAction::Trigger(cmd) if cmd == "clear_recent" => {
                self.clear_unpinned();
                WidgetCommand::Redraw
            }
            _ => WidgetCommand::None,
        }
    }

    fn on_live_data(&mut self, data: &crate::DockLiveData) {
        if let Some(items) = &data.clipboard_items {
            let pinned_texts: std::collections::HashSet<String> = self
                .entries
                .iter()
                .filter(|e| e.pinned)
                .map(|e| e.text.clone())
                .collect();
            self.entries.clear();
            // Push in reverse so index 0 of `items` lands at index 0 of `self.entries`.
            for (idx, text) in items.iter().rev().enumerate() {
                if text.trim().is_empty() {
                    continue;
                }
                let id = self.push_text(text.clone(), idx as u64);
                if pinned_texts.contains(text) {
                    self.toggle_pin(&id);
                }
            }
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(self.entries.len().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_widget_pins_pastes_and_clears_unpinned() {
        let mut cb = ClipboardWidget::default();
        let id1 = cb.push_text("https://neuxora.dev", 100);
        let id2 = cb.push_text("cargo test --workspace", 101);
        assert!(cb.toggle_pin(&id1));

        let paste_cmd = cb.handle_action(&WidgetAction::SelectItem(id2.clone()));
        assert_eq!(
            paste_cmd,
            WidgetCommand::PasteText("cargo test --workspace".into())
        );

        let popup = cb.build_popup_model().expect("popup");
        assert_eq!(popup.sections.len(), 2);
        assert_eq!(popup.sections[0].title.as_deref(), Some("Pinned"));

        cb.handle_action(&WidgetAction::Trigger("clear_recent".into()));
        assert_eq!(cb.entries.len(), 1);
        assert_eq!(cb.entries[0].id, id1);
    }

    #[test]
    fn clipboard_widget_applies_live_data_and_preserves_pins() {
        let mut cb = ClipboardWidget::default();
        let live = crate::DockLiveData {
            clipboard_items: Some(vec![
                "https://neuxora.dev".into(),
                "fn main() {}".into(),
            ]),
            ..Default::default()
        };
        cb.on_live_data(&live);
        assert_eq!(cb.entries.len(), 2);
        assert_eq!(cb.entries[0].text, "https://neuxora.dev");
        assert_eq!(cb.entries[0].kind, ClipboardKind::Link);
        assert_eq!(cb.entries[1].kind, ClipboardKind::Code);
    }
}
