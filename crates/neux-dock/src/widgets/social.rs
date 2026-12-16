//! Social stats widget (followers, 24h delta, and unread mentions).

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Supported social platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SocialPlatform {
    #[default]
    GitHub,
    X,
    YouTube,
    Discord,
    Custom,
}

impl SocialPlatform {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::X => "X",
            Self::YouTube => "YouTube",
            Self::Discord => "Discord",
            Self::Custom => "Social",
        }
    }
}

/// Connected social account summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocialAccount {
    pub id: String,
    pub platform: SocialPlatform,
    pub handle: String,
    pub followers: u64,
    pub delta_24h: i64,
    pub unread_mentions: u32,
    pub profile_url: String,
}

/// Social stats widget.
#[derive(Default)]
pub struct SocialWidget {
    pub accounts: Vec<SocialAccount>,
}

impl SocialWidget {
    pub fn total_unread(&self) -> u32 {
        self.accounts.iter().map(|a| a.unread_mentions).sum()
    }
}

impl DockWidget for SocialWidget {
    fn id(&self) -> &'static str {
        "social"
    }

    fn label(&self) -> &'static str {
        "Social"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.18).clamp(56.0, 74.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.social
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
        let accent = [0.98, 0.42, 0.62, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Social Stats");
        model.subtitle = Some(format!(
            "{} accounts · {} unread",
            self.accounts.len(),
            self.total_unread()
        ));
        model.accent_rgba = [0.98, 0.42, 0.62, 1.0];
        model.width_logical = 320.0;

        let items = self
            .accounts
            .iter()
            .map(|acct| {
                let mut item = PopupItem::new(
                    acct.id.clone(),
                    format!("{} · {}", acct.platform.label(), acct.handle),
                    WidgetAction::SelectItem(acct.id.clone()),
                );
                item.value = Some(format_compact_count(acct.followers));
                item.subtitle = Some(format!(
                    "{:+} in 24h · {} unread",
                    acct.delta_24h, acct.unread_mentions
                ));
                if acct.unread_mentions > 0 {
                    item.badge = Some(acct.unread_mentions.to_string());
                }
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Channels"), items)];
        model.footer_actions = vec![PopupButton::new(
            "Open GitHub",
            WidgetAction::Trigger("open_github".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(id) => {
                if let Some(acct) = self.accounts.iter().find(|a| a.id == *id) {
                    if !acct.profile_url.is_empty() {
                        return WidgetCommand::OpenUrl(acct.profile_url.clone());
                    }
                }
                WidgetCommand::None
            }
            WidgetAction::Trigger(cmd) if cmd == "open_github" => {
                WidgetCommand::OpenUrl("https://github.com/notifications".to_string())
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(self.total_unread().to_string())
    }
}

fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn social_widget_counts_unread_and_opens_profile_url() {
        let mut sw = SocialWidget::default();
        sw.accounts.push(SocialAccount {
            id: "gh".into(),
            platform: SocialPlatform::GitHub,
            handle: "@neuxora".into(),
            followers: 2_450,
            delta_24h: 18,
            unread_mentions: 3,
            profile_url: "https://github.com/neuxora".into(),
        });
        assert_eq!(sw.total_unread(), 3);
        let cmd = sw.handle_action(&WidgetAction::SelectItem("gh".into()));
        assert_eq!(cmd, WidgetCommand::OpenUrl("https://github.com/neuxora".into()));
    }
}
