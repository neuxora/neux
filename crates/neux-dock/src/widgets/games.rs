//! Gaming Hub launcher widget (scans Steam / Epic / local games + quick launch).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Game launcher platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GamePlatform {
    Steam,
    Epic,
    #[default]
    Local,
}

impl GamePlatform {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Steam => "STEAM",
            Self::Epic => "EPIC",
            Self::Local => "LOCAL",
        }
    }
}

/// Discovered or manually added game entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameEntry {
    pub id: String,
    pub title: String,
    pub platform: GamePlatform,
    pub install_path: Option<PathBuf>,
    pub executable: Option<PathBuf>,
    #[serde(default)]
    pub icon_path: Option<PathBuf>,
    pub launch_uri: Option<String>,
}

/// Parse a Steam `appmanifest_<appid>.acf` file into a [`GameEntry`].
pub fn parse_steam_acf(content: &str, steamapps_dir: &Path) -> Option<GameEntry> {
    let appid = extract_vdf_key(content, "appid")?;
    let name = extract_vdf_key(content, "name")?;
    let installdir = extract_vdf_key(content, "installdir");
    let install_path = installdir.map(|d| steamapps_dir.join("common").join(d));
    let (icon_path, executable) =
        crate::os_actions::resolve_steam_game_media(steamapps_dir, &appid, install_path.as_deref());

    Some(GameEntry {
        id: format!("steam_{appid}"),
        title: name,
        platform: GamePlatform::Steam,
        install_path,
        executable,
        icon_path,
        launch_uri: Some(format!("steam://rungameid/{appid}")),
    })
}

fn extract_vdf_key(content: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&needle) {
            let rest = rest.trim();
            if let Some(stripped) = rest.strip_prefix('"') {
                if let Some(end) = stripped.find('"') {
                    return Some(stripped[..end].to_string());
                }
            }
        }
    }
    None
}

/// Parse an Epic Games Launcher `.item` JSON manifest into a [`GameEntry`].
pub fn parse_epic_manifest(content: &str) -> Option<GameEntry> {
    let value: serde_json::Value = serde_json::from_str(content).ok()?;
    let title = value.get("DisplayName")?.as_str()?.to_string();
    let app_name = value.get("AppName")?.as_str()?;
    let install_location = value
        .get("InstallLocation")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    let launch_exe = value
        .get("LaunchExecutable")
        .and_then(|v| v.as_str())
        .and_then(|exe| install_location.as_ref().map(|dir| dir.join(exe)));

    let icon_path = launch_exe
        .clone()
        .filter(|p| p.is_file())
        .or_else(|| {
            install_location
                .as_deref()
                .and_then(crate::os_actions::find_largest_game_exe)
        })
        .or_else(|| launch_exe.clone());

    Some(GameEntry {
        id: format!("epic_{app_name}"),
        title,
        platform: GamePlatform::Epic,
        install_path: install_location,
        executable: launch_exe,
        icon_path,
        launch_uri: Some(format!(
            "com.epicgames.launcher://apps/{app_name}?action=launch&silent=true"
        )),
    })
}

/// Gaming Hub launcher widget.
pub struct GamesWidget {
    pub games: Vec<GameEntry>,
}

impl Default for GamesWidget {
    fn default() -> Self {
        let mut widget = Self { games: Vec::new() };
        widget.rescan_local_games();
        widget
    }
}

impl GamesWidget {
    /// Scan real local Steam and Epic Games manifests via [`crate::os_actions::scan_installed_games`].
    pub fn rescan_local_games(&mut self) {
        let discovered = crate::os_actions::scan_installed_games();
        for scanned in discovered {
            let platform = if scanned.id.starts_with("steam_") {
                GamePlatform::Steam
            } else if scanned.id.starts_with("epic_") {
                GamePlatform::Epic
            } else {
                GamePlatform::Local
            };
            let (launch_uri, executable) = if scanned.launch_target.contains("://") {
                (Some(scanned.launch_target), scanned.executable)
            } else {
                (
                    None,
                    scanned
                        .executable
                        .or_else(|| Some(PathBuf::from(scanned.launch_target))),
                )
            };
            self.upsert_game(GameEntry {
                id: scanned.id,
                title: scanned.title,
                platform,
                install_path: scanned.install_path,
                executable,
                icon_path: scanned.icon_path,
                launch_uri,
            });
        }
        self.games
            .sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    }
    /// Scan a Steam `steamapps` directory and Epic `Manifests` directory for installed games.
    pub fn scan_directories(&mut self, steamapps_dir: Option<&Path>, epic_manifests_dir: Option<&Path>) {
        if let Some(dir) = steamapps_dir {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("acf") {
                        if let Ok(content) = fs::read_to_string(&path) {
                            if let Some(game) = parse_steam_acf(&content, dir) {
                                self.upsert_game(game);
                            }
                        }
                    }
                }
            }
        }

        if let Some(dir) = epic_manifests_dir {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("item") {
                        if let Ok(content) = fs::read_to_string(&path) {
                            if let Some(game) = parse_epic_manifest(&content) {
                                self.upsert_game(game);
                            }
                        }
                    }
                }
            }
        }

        self.games
            .sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    }

    pub fn upsert_game(&mut self, game: GameEntry) {
        if let Some(existing) = self.games.iter_mut().find(|g| g.id == game.id) {
            *existing = game;
        } else {
            self.games.push(game);
        }
    }
}

impl DockWidget for GamesWidget {
    fn id(&self) -> &'static str {
        "games"
    }

    fn label(&self) -> &'static str {
        "Gaming Hub"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.35).clamp(66.0, 88.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.gaming_hub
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
        let accent = [0.68, 0.42, 1.0, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Gaming Hub");
        model.subtitle = Some(format!("{} installed games", self.games.len()));
        model.accent_rgba = [0.68, 0.42, 1.0, 1.0];
        model.width_logical = 340.0;

        let items = self
            .games
            .iter()
            .map(|g| {
                let mut item = PopupItem::new(
                    g.id.clone(),
                    g.title.clone(),
                    WidgetAction::SelectItem(g.id.clone()),
                );
                item.badge = Some(g.platform.badge().into());
                item.subtitle = g
                    .icon_path
                    .as_ref()
                    .or(g.executable.as_ref())
                    .or(g.install_path.as_ref())
                    .map(|p| p.to_string_lossy().into_owned());
                item
            })
            .collect();

        model.sections = vec![PopupSection::new(Some("Library"), items)];
        model.footer_actions = vec![PopupButton::new(
            "Rescan Library",
            WidgetAction::Trigger("rescan".into()),
        )];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::SelectItem(id) => {
                if let Some(game) = self.games.iter().find(|g| g.id == *id) {
                    if let Some(uri) = &game.launch_uri {
                        return WidgetCommand::OpenUrl(uri.clone());
                    }
                    if let Some(exe) = &game.executable {
                        return WidgetCommand::LaunchExecutable {
                            path: exe.clone(),
                            args: Vec::new(),
                        };
                    }
                }
                WidgetCommand::None
            }
            WidgetAction::Trigger(cmd) if cmd == "rescan" => {
                self.rescan_local_games();
                WidgetCommand::Redraw
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        if self.games.is_empty() {
            Some("Play".into())
        } else {
            Some(self.games.len().to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steam_acf_and_epic_item_manifests() {
        let acf = r#"
"AppState"
{
    "appid"     "1091500"
    "name"      "Cyberpunk 2077"
    "installdir"    "Cyberpunk 2077"
}
"#;
        let steam = parse_steam_acf(acf, Path::new("C:/Steam/steamapps")).expect("steam");
        assert_eq!(steam.title, "Cyberpunk 2077");
        assert_eq!(steam.launch_uri.as_deref(), Some("steam://rungameid/1091500"));

        let epic_json = r#"{
            "DisplayName": "Alan Wake 2",
            "AppName": "AlanWake2",
            "InstallLocation": "C:/Games/AW2",
            "LaunchExecutable": "AlanWake2.exe"
        }"#;
        let epic = parse_epic_manifest(epic_json).expect("epic");
        assert_eq!(epic.platform, GamePlatform::Epic);
        assert_eq!(epic.title, "Alan Wake 2");

        let mut widget = GamesWidget::default();
        widget.upsert_game(steam);
        widget.upsert_game(epic);
        let cmd = widget.handle_action(&WidgetAction::SelectItem("steam_1091500".into()));
        assert_eq!(
            cmd,
            WidgetCommand::OpenUrl("steam://rungameid/1091500".into())
        );
    }
}
