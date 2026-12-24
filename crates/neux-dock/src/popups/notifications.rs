//! macOS Notification Center popup panel.
//!
//! Features:
//! - Grouped notification cards by source application
//! - Multiline body word-wrapping with bounded line count & ellipsis
//! - Single notification dismiss (`PopupAction::DismissNotification`)
//! - Clear All header action (`PopupAction::ClearAllNotifications`)

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{type_scale,
    PopupAction, PopupDrawList, PopupTheme, Rect, TextAlign, TextDrawItem, TextWeight,
};

pub const NOTIFICATIONS_WIDTH: f32 = 380.0;
pub const NOTIFICATIONS_MAX_HEIGHT: f32 = 520.0;

const PANEL_PAD: f32 = 14.0;
const HEADER_HEIGHT: f32 = 32.0;
const GROUP_HEADER_HEIGHT: f32 = 20.0;
const CARD_PAD: f32 = 10.0;
const BODY_LINE_HEIGHT: f32 = 15.0;
const BODY_WRAP_CHARS: usize = 42;
const BODY_MAX_LINES: usize = 3;

/// Single toast/notification entry stored in Notification Center.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationItem {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_label: String,
    pub unread: bool,
}

/// Notifications grouped by application name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationGroup {
    pub app_name: String,
    pub items: Vec<NotificationItem>,
}

/// Interactive hit target inside Notification Center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationsHitTarget {
    ClearAll,
    Dismiss(String),
    Card(String),
}

/// Positioned card geometry including pre-wrapped body lines.
#[derive(Debug, Clone)]
pub struct NotificationCardLayout {
    pub id: String,
    pub card_rect: Rect,
    pub dismiss_btn: Rect,
    pub wrapped_body: Vec<String>,
}

/// Positioned application group header and its notification cards.
#[derive(Debug, Clone)]
pub struct NotificationGroupLayout {
    pub app_name: String,
    pub header_rect: Rect,
    pub cards: Vec<NotificationCardLayout>,
}

/// Pure computed geometry for Notification Center.
#[derive(Debug, Clone)]
pub struct NotificationsLayout {
    pub bounds: Rect,
    pub title_rect: Rect,
    pub clear_all_btn: Option<Rect>,
    pub viewport: Rect,
    pub groups: Vec<NotificationGroupLayout>,
    pub max_scroll: f32,
}

impl NotificationsLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NotificationsHitTarget> {
        if let Some(btn) = self.clear_all_btn {
            if btn.contains(x, y) {
                return Some(NotificationsHitTarget::ClearAll);
            }
        }
        if !self.viewport.contains(x, y) {
            return None;
        }
        for group in &self.groups {
            for card in &group.cards {
                if card.dismiss_btn.contains(x, y) {
                    return Some(NotificationsHitTarget::Dismiss(card.id.clone()));
                }
                if card.card_rect.contains(x, y) {
                    return Some(NotificationsHitTarget::Card(card.id.clone()));
                }
            }
        }
        None
    }
}

/// State model for the macOS Notification Center popup.
#[derive(Debug, Clone, Default)]
pub struct NotificationsState {
    pub items: Vec<NotificationItem>,
    pub scroll_offset: f32,
    pub scroll_target: f32,
    pub hovered: Option<NotificationsHitTarget>,
}

impl NotificationsState {
    pub fn preferred_size(&self) -> [f32; 2] {
        let layout = self.build_layout();
        [layout.bounds.width, layout.bounds.height]
    }

    pub fn push(&mut self, item: NotificationItem) {
        self.items.insert(0, item);
    }

    pub fn dismiss(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.id != id);
        self.items.len() != before
    }

    pub fn clear_all(&mut self) {
        self.items.clear();
        self.scroll_offset = 0.0;
        self.scroll_target = 0.0;
    }

    /// Group notifications by `app_name` while preserving first-seen recency order.
    pub fn grouped(&self) -> Vec<NotificationGroup> {
        let mut order: Vec<String> = Vec::new();
        let mut map: BTreeMap<String, Vec<NotificationItem>> = BTreeMap::new();

        for item in &self.items {
            if !map.contains_key(&item.app_name) {
                order.push(item.app_name.clone());
            }
            map.entry(item.app_name.clone())
                .or_default()
                .push(item.clone());
        }

        order
            .into_iter()
            .filter_map(|app_name| {
                map.remove(&app_name)
                    .map(|items| NotificationGroup { app_name, items })
            })
            .collect()
    }

    pub fn build_layout(&self) -> NotificationsLayout {
        let inner_w = NOTIFICATIONS_WIDTH - PANEL_PAD * 2.0;
        let title_rect = Rect::new(PANEL_PAD, PANEL_PAD, inner_w - 78.0, HEADER_HEIGHT);
        let clear_all_btn = if self.items.is_empty() {
            None
        } else {
            Some(Rect::new(
                NOTIFICATIONS_WIDTH - PANEL_PAD - 72.0,
                PANEL_PAD + 4.0,
                72.0,
                24.0,
            ))
        };

        let viewport_y = PANEL_PAD + HEADER_HEIGHT + 8.0;
        let grouped = self.grouped();

        // First pass: measure content height
        let mut content_h = 0.0;
        let mut measured: Vec<(String, Vec<(NotificationItem, Vec<String>, f32)>)> = Vec::new();
        if grouped.is_empty() {
            content_h = 84.0;
        } else {
            for group in grouped {
                content_h += GROUP_HEADER_HEIGHT + 4.0;
                let mut cards = Vec::with_capacity(group.items.len());
                for item in group.items {
                    let wrapped = wrap_text(&item.body, BODY_WRAP_CHARS, BODY_MAX_LINES);
                    let body_h = (wrapped.len().max(1) as f32) * BODY_LINE_HEIGHT;
                    let card_h = CARD_PAD * 2.0 + 18.0 + 4.0 + body_h;
                    content_h += card_h + 8.0;
                    cards.push((item, wrapped, card_h));
                }
                content_h += 4.0;
                measured.push((group.app_name, cards));
            }
        }

        let desired_h = (viewport_y + content_h + PANEL_PAD).clamp(150.0, NOTIFICATIONS_MAX_HEIGHT);
        let viewport_h = (desired_h - viewport_y - PANEL_PAD).max(60.0);
        let viewport = Rect::new(PANEL_PAD, viewport_y, inner_w, viewport_h);
        let max_scroll = (content_h - viewport_h).max(0.0);
        let scroll = self.scroll_offset.clamp(0.0, max_scroll);

        let mut groups = Vec::with_capacity(measured.len());
        let mut y = viewport.y - scroll;
        for (app_name, cards) in measured {
            let header_rect = Rect::new(viewport.x, y, inner_w, GROUP_HEADER_HEIGHT);
            y += GROUP_HEADER_HEIGHT + 4.0;

            let mut card_layouts = Vec::with_capacity(cards.len());
            for (item, wrapped_body, card_h) in cards {
                let card_rect = Rect::new(viewport.x, y, inner_w, card_h);
                let dismiss_btn = Rect::new(card_rect.right() - 24.0, card_rect.y + 6.0, 18.0, 18.0);
                if card_rect.bottom() >= viewport.y && card_rect.y <= viewport.bottom() {
                    card_layouts.push(NotificationCardLayout {
                        id: item.id,
                        card_rect,
                        dismiss_btn,
                        wrapped_body,
                    });
                }
                y += card_h + 8.0;
            }
            y += 4.0;

            groups.push(NotificationGroupLayout {
                app_name,
                header_rect,
                cards: card_layouts,
            });
        }

        NotificationsLayout {
            bounds: Rect::new(0.0, 0.0, NOTIFICATIONS_WIDTH, desired_h),
            title_rect,
            clear_all_btn,
            viewport,
            groups,
            max_scroll,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let layout = self.build_layout();
        self.hovered = layout.hit_test(x, y);
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        let layout = self.build_layout();
        self.scroll_target = (self.scroll_target - delta_y * 44.0).clamp(0.0, layout.max_scroll);
    }

    /// Advance smooth inertia scrolling toward `scroll_target`.
    /// Returns `true` while still gliding.
    pub fn step_scroll(&mut self, dt: f32) -> bool {
        let diff = self.scroll_target - self.scroll_offset;
        if diff.abs() < 0.25 {
            self.scroll_offset = self.scroll_target;
            return false;
        }
        let dt = dt.clamp(0.001, 0.1);
        let alpha = 1.0 - (-16.0 * dt).exp();
        self.scroll_offset += diff * alpha;
        true
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(NotificationsHitTarget::ClearAll) => {
                self.clear_all();
                PopupAction::ClearAllNotifications
            }
            Some(NotificationsHitTarget::Dismiss(id)) => {
                self.dismiss(&id);
                PopupAction::DismissNotification(id)
            }
            Some(NotificationsHitTarget::Card(id)) => {
                if let Some(item) = self.items.iter_mut().find(|n| n.id == id) {
                    item.unread = false;
                }
                PopupAction::None
            }
            None => PopupAction::None,
        }
    }

    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let mut dl = PopupDrawList::new(layout.bounds.width, layout.bounds.height);

        // Panel shell
        dl.push_bordered(
            layout.bounds,
            theme.surface_bg,
            theme.border_color,
            1.0,
            theme.corner_radius,
        );

        // Header title + Clear All pill
        dl.push_text(TextDrawItem::new(
            layout.title_rect,
            "Notifications",
            type_scale::TITLE,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        if let Some(btn) = layout.clear_all_btn {
            let hovered = self.hovered == Some(NotificationsHitTarget::ClearAll);
            dl.push_solid(
                btn,
                if hovered {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                },
                10.0,
            );
            dl.push_text(TextDrawItem::new(
                btn,
                "Clear All",
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
        }

        if self.items.is_empty() {
            dl.push_text(TextDrawItem::new(
                layout.viewport,
                "No Notifications",
                type_scale::LABEL,
                theme.text_muted,
                TextAlign::Center,
                TextWeight::Medium,
            ));
            return dl;
        }

        for group in &layout.groups {
            if group.header_rect.bottom() >= layout.viewport.y
                && group.header_rect.y <= layout.viewport.bottom()
            {
                dl.push_text(TextDrawItem::new(
                    group.header_rect,
                    group.app_name.clone(),
                    type_scale::BODY,
                    theme.text_secondary,
                    TextAlign::Left,
                    TextWeight::SemiBold,
                ));
            }

            for card in &group.cards {
                let item = self.items.iter().find(|n| n.id == card.id);
                let is_hovered =
                    self.hovered.as_ref() == Some(&NotificationsHitTarget::Card(card.id.clone()));
                dl.push_bordered(
                    card.card_rect,
                    if is_hovered {
                        theme.card_hover_bg
                    } else {
                        theme.card_bg
                    },
                    theme.border_color,
                    1.0,
                    theme.card_radius,
                );

                // Dismiss button
                let dismiss_hovered = self.hovered.as_ref()
                    == Some(&NotificationsHitTarget::Dismiss(card.id.clone()));
                dl.push_solid(
                    card.dismiss_btn,
                    if dismiss_hovered {
                        theme.danger_soft
                    } else {
                        theme.fill(0.10)
                    },
                    9.0,
                );
                dl.push_text(TextDrawItem::new(
                    card.dismiss_btn,
                    "x",
                    type_scale::CAPTION,
                    theme.text_secondary,
                    TextAlign::Center,
                    TextWeight::Bold,
                ));

                if let Some(item) = item {
                    if item.unread {
                        dl.push_circle(
                            card.card_rect.x + 10.0,
                            card.card_rect.y + 18.0,
                            3.0,
                            theme.accent,
                        );
                    }
                    let title_x = if item.unread {
                        card.card_rect.x + 18.0
                    } else {
                        card.card_rect.x + CARD_PAD
                    };
                    let title_w = (card.dismiss_btn.x - title_x - 54.0).max(60.0);
                    dl.push_text(TextDrawItem::new(
                        Rect::new(title_x, card.card_rect.y + CARD_PAD - 2.0, title_w, 18.0),
                        item.title.clone(),
                        type_scale::LABEL,
                        theme.text_primary,
                        TextAlign::Left,
                        TextWeight::SemiBold,
                    ));
                    dl.push_text(TextDrawItem::new(
                        Rect::new(
                            card.dismiss_btn.x - 52.0,
                            card.card_rect.y + CARD_PAD - 1.0,
                            46.0,
                            16.0,
                        ),
                        item.timestamp_label.clone(),
                        type_scale::CAPTION,
                        theme.text_muted,
                        TextAlign::Right,
                        TextWeight::Regular,
                    ));
                }

                // Wrapped multiline body lines
                let body_start_y = card.card_rect.y + CARD_PAD + 20.0;
                for (i, line) in card.wrapped_body.iter().enumerate() {
                    dl.push_text(TextDrawItem::new(
                        Rect::new(
                            card.card_rect.x + CARD_PAD,
                            body_start_y + i as f32 * BODY_LINE_HEIGHT,
                            card.card_rect.width - CARD_PAD * 2.0,
                            BODY_LINE_HEIGHT,
                        ),
                        line.clone(),
                        type_scale::BODY,
                        theme.text_secondary,
                        TextAlign::Left,
                        TextWeight::Regular,
                    ));
                }
            }
        }

        dl
    }
}

/// Word-wrap `text` into at most `max_lines` lines of `max_chars` characters,
/// appending `...` if content is truncated.
pub fn wrap_text(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let width = max_chars.max(4);
    let limit = max_lines.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut truncated = false;

    for raw_line in text.lines() {
        for word in raw_line.split_whitespace() {
            let word_len = word.chars().count();
            let cur_len = current.chars().count();

            if cur_len == 0 {
                if word_len <= width {
                    current.push_str(word);
                } else {
                    // Hard-split an overly long token
                    let chunk: String = word.chars().take(width).collect();
                    current.push_str(&chunk);
                }
            } else if cur_len + 1 + word_len <= width {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(std::mem::take(&mut current));
                if lines.len() == limit {
                    truncated = true;
                    break;
                }
                let chunk: String = word.chars().take(width).collect();
                current.push_str(&chunk);
            }
        }
        if truncated {
            break;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            if lines.len() == limit {
                break;
            }
        }
    }

    if !truncated && !current.is_empty() && lines.len() < limit {
        lines.push(current);
    }

    if truncated {
        if let Some(last) = lines.last_mut() {
            let chars: Vec<char> = last.chars().collect();
            let keep = chars.len().min(width.saturating_sub(3));
            *last = format!("{}...", chars[..keep].iter().collect::<String>());
        }
    }

    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_text_breaks_lines_and_truncates_with_ellipsis() {
        let lines = wrap_text(
            "One two three four five six seven eight nine ten eleven twelve",
            16,
            2,
        );
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with("..."));
    }

    #[test]
    fn notification_grouping_single_dismiss_and_clear_all() {
        let mut nc = NotificationsState::default();
        nc.push(NotificationItem {
            id: "n1".to_string(),
            app_name: "Slack".to_string(),
            title: "Design Review".to_string(),
            body: "Liquid Glass popup specs look great!".to_string(),
            timestamp_label: "2m".to_string(),
            unread: true,
        });
        nc.push(NotificationItem {
            id: "n2".to_string(),
            app_name: "Mail".to_string(),
            title: "Build Passed".to_string(),
            body: "Release v1.1.0-beta.1 is green.".to_string(),
            timestamp_label: "5m".to_string(),
            unread: true,
        });
        nc.push(NotificationItem {
            id: "n3".to_string(),
            app_name: "Slack".to_string(),
            title: "Standup".to_string(),
            body: "Starting in 5 minutes.".to_string(),
            timestamp_label: "now".to_string(),
            unread: true,
        });

        let groups = nc.grouped();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].app_name, "Slack");
        assert_eq!(groups[0].items.len(), 2);
        assert_eq!(groups[1].app_name, "Mail");

        let layout = nc.build_layout();
        let first_dismiss = layout.groups[0].cards[0].dismiss_btn;
        let first_id = layout.groups[0].cards[0].id.clone();
        assert_eq!(
            nc.handle_click(first_dismiss.center_x(), first_dismiss.center_y()),
            PopupAction::DismissNotification(first_id)
        );
        assert_eq!(nc.items.len(), 2);

        let clear_btn = nc.build_layout().clear_all_btn.unwrap();
        assert_eq!(
            nc.handle_click(clear_btn.center_x(), clear_btn.center_y()),
            PopupAction::ClearAllNotifications
        );
        assert!(nc.items.is_empty());
    }
}
