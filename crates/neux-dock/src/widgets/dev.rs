//! Developer widget (local repo, build health, and PR status cards).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// CI / local build status for a repository or pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BuildHealth {
    #[default]
    Passing,
    Running,
    Failing,
    Unknown,
}

impl BuildHealth {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Passing => "Passed",
            Self::Running => "Running",
            Self::Failing => "Failed",
            Self::Unknown => "N/A",
        }
    }

    pub fn rgba(self) -> [f32; 4] {
        match self {
            Self::Passing => [0.22, 0.86, 0.50, 1.0],
            Self::Running => [0.98, 0.76, 0.24, 1.0],
            Self::Failing => [1.0, 0.36, 0.36, 1.0],
            Self::Unknown => [0.64, 0.68, 0.76, 1.0],
        }
    }
}

/// Local git repository card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoStatus {
    pub name: String,
    pub path: PathBuf,
    pub branch: String,
    pub dirty_files: usize,
    pub ahead: usize,
    pub behind: usize,
    pub build_health: BuildHealth,
}

/// Open pull request card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCard {
    pub repo: String,
    pub number: u32,
    pub title: String,
    pub checks: BuildHealth,
    pub url: String,
}

/// Developer status widget showing local repos, builds, and open PRs.
#[derive(Default)]
pub struct DevWidget {
    pub repos: Vec<RepoStatus>,
    pub pull_requests: Vec<PrCard>,
}

impl DevWidget {
    pub fn aggregate_health(&self) -> BuildHealth {
        if self.repos.iter().any(|r| r.build_health == BuildHealth::Failing)
            || self
                .pull_requests
                .iter()
                .any(|p| p.checks == BuildHealth::Failing)
        {
            BuildHealth::Failing
        } else if self.repos.iter().any(|r| r.build_health == BuildHealth::Running)
            || self
                .pull_requests
                .iter()
                .any(|p| p.checks == BuildHealth::Running)
        {
            BuildHealth::Running
        } else if !self.repos.is_empty() || !self.pull_requests.is_empty() {
            BuildHealth::Passing
        } else {
            BuildHealth::Unknown
        }
    }
}

impl DockWidget for DevWidget {
    fn id(&self) -> &'static str {
        "dev"
    }

    fn label(&self) -> &'static str {
        "Developer"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.32).clamp(64.0, 86.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.developer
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
        let health = self.aggregate_health();
        let accent = health.rgba();
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let health = self.aggregate_health();
        let mut model = WidgetPopupModel::new(self.id(), "Developer Status");
        model.subtitle = Some(format!(
            "{} repos · {} open PRs",
            self.repos.len(),
            self.pull_requests.len()
        ));
        model.accent_rgba = health.rgba();
        model.width_logical = 360.0;

        let repo_items = self
            .repos
            .iter()
            .enumerate()
            .map(|(i, repo)| {
                let mut item = PopupItem::new(
                    format!("repo_{i}"),
                    format!("{} ({})", repo.name, repo.branch),
                    WidgetAction::SelectItem(format!("repo:{}", repo.path.to_string_lossy())),
                );
                item.subtitle = Some(format!(
                    "{} modified · ↑{} ↓{}",
                    repo.dirty_files, repo.ahead, repo.behind
                ));
                item.badge = Some(repo.build_health.badge().into());
                item.accent_rgba = Some(repo.build_health.rgba());
                item
            })
            .collect();

        let pr_items = self
            .pull_requests
            .iter()
            .map(|pr| {
                let mut item = PopupItem::new(
                    format!("pr_{}_{}", pr.repo, pr.number),
                    format!("#{} {}", pr.number, pr.title),
                    WidgetAction::SelectItem(format!("url:{}", pr.url)),
                );
                item.subtitle = Some(pr.repo.clone());
                item.badge = Some(pr.checks.badge().into());
                item.accent_rgba = Some(pr.checks.rgba());
                item
            })
            .collect();

        model.sections = vec![
            PopupSection::new(Some("Local Repositories"), repo_items),
            PopupSection::new(Some("Pull Requests"), pr_items),
        ];
        model.footer_actions = vec![PopupButton::new(
            "Open GitHub",
            WidgetAction::Trigger("open_github".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(target) => {
                if let Some(path) = target.strip_prefix("repo:") {
                    WidgetCommand::OpenPath(PathBuf::from(path))
                } else if let Some(url) = target.strip_prefix("url:") {
                    WidgetCommand::OpenUrl(url.to_string())
                } else {
                    WidgetCommand::None
                }
            }
            WidgetAction::Trigger(cmd) if cmd == "open_github" => {
                WidgetCommand::OpenUrl("https://github.com".to_string())
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        if self.pull_requests.is_empty() {
            Some("Dev".into())
        } else {
            Some(self.pull_requests.len().to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_widget_aggregates_health_and_routes_pr_links() {
        let mut dev = DevWidget::default();
        dev.repos.push(RepoStatus {
            name: "neux".into(),
            path: PathBuf::from("D:/XarrIsland"),
            branch: "feat/neux-dock".into(),
            dirty_files: 2,
            ahead: 1,
            behind: 0,
            build_health: BuildHealth::Passing,
        });
        dev.pull_requests.push(PrCard {
            repo: "neuxora/neux".into(),
            number: 42,
            title: "Neux Dock M5".into(),
            checks: BuildHealth::Failing,
            url: "https://github.com/neuxora/neux/pull/42".into(),
        });
        assert_eq!(dev.aggregate_health(), BuildHealth::Failing);

        let cmd = dev.handle_action(&WidgetAction::SelectItem(
            "url:https://github.com/neuxora/neux/pull/42".into(),
        ));
        assert_eq!(
            cmd,
            WidgetCommand::OpenUrl("https://github.com/neuxora/neux/pull/42".into())
        );
    }
}
