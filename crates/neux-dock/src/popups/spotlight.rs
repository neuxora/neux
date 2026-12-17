//! macOS Spotlight Search popup panel.
//!
//! Features:
//! - 440px wide Liquid Glass search palette
//! - Live filtering across indexed apps, files, URLs, built-in math evaluator,
//!   system commands (`Settings`, `Lock`, `Sleep`, `Restart`, `Shutdown`), and web fallback
//! - Keyboard `Up` / `Down` / `Enter` / `Esc` navigation

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{
    PopupAction, PopupDrawList, PopupKey, PopupTheme, PowerAction, Rect, TextAlign, TextDrawItem,
    TextWeight,
};
use crate::sf_icons::SfIconKind;

pub const SPOTLIGHT_WIDTH: f32 = 620.0;
pub const SPOTLIGHT_INPUT_HEIGHT: f32 = 56.0;
pub const SPOTLIGHT_ROW_HEIGHT: f32 = 42.0;
pub const SPOTLIGHT_MAX_VISIBLE_ROWS: usize = 8;

const PANEL_PAD: f32 = 8.0;

/// Indexed app, file, or folder record searchable by Spotlight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotlightItem {
    pub title: String,
    pub subtitle: String,
    pub path: String,
    pub is_file: bool,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(skip)]
    pub title_lower: String,
    #[serde(skip)]
    pub path_lower: String,
}

impl SpotlightItem {
    pub fn app(title: impl Into<String>, path: impl Into<String>) -> Self {
        let t = title.into();
        let p = path.into();
        let title_lower = t.to_lowercase();
        let path_lower = p.to_lowercase();
        Self {
            title: t,
            subtitle: "Application".to_string(),
            path: p,
            is_file: false,
            is_dir: false,
            title_lower,
            path_lower,
        }
    }

    pub fn file(title: impl Into<String>, path: impl Into<String>) -> Self {
        let t = title.into();
        let p = path.into();
        let title_lower = t.to_lowercase();
        let path_lower = p.to_lowercase();
        Self {
            title: t,
            subtitle: p.clone(),
            path: p,
            is_file: true,
            is_dir: false,
            title_lower,
            path_lower,
        }
    }

    pub fn folder(title: impl Into<String>, path: impl Into<String>) -> Self {
        let t = title.into();
        let p = path.into();
        let title_lower = t.to_lowercase();
        let path_lower = p.to_lowercase();
        Self {
            title: t,
            subtitle: p.clone(),
            path: p,
            is_file: true,
            is_dir: true,
            title_lower,
            path_lower,
        }
    }

    fn title_lc(&self) -> String {
        if !self.title_lower.is_empty() {
            self.title_lower.clone()
        } else {
            self.title.to_lowercase()
        }
    }
}

/// Live running top-level window searchable by Spotlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotlightRunningWindow {
    pub hwnd: isize,
    pub title: String,
    pub app_name: String,
    pub search_lower: String,
}

impl SpotlightRunningWindow {
    pub fn new(hwnd: isize, title: impl Into<String>, app_name: impl Into<String>) -> Self {
        let t = title.into();
        let a = app_name.into();
        let search_lower = format!("{} {}", t.to_lowercase(), a.to_lowercase());
        Self {
            hwnd,
            title: t,
            app_name: a,
            search_lower,
        }
    }
}

/// Category of a live Spotlight search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotlightResultKind {
    Math { expression: String, formatted: String },
    SystemCommand(SpotlightSystemCommand),
    Url(String),
    Window { hwnd: isize },
    App(String),
    File(String),
    Folder(String),
    WebSearch { query: String, url: String },
}

/// Built-in system commands exposed directly in Spotlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotlightSystemCommand {
    Settings,
    Power(PowerAction),
}

/// Single rendered row in Spotlight's live results list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotlightResult {
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
    pub kind: SpotlightResultKind,
}

impl SpotlightResult {
    pub fn to_action(&self) -> PopupAction {
        match &self.kind {
            SpotlightResultKind::Math { formatted, .. } => {
                PopupAction::CopyToClipboard(formatted.clone())
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::Settings) => {
                PopupAction::OpenSettings
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::Power(p)) => {
                PopupAction::PowerCommand(*p)
            }
            SpotlightResultKind::Url(url) => PopupAction::OpenUrl(url.clone()),
            SpotlightResultKind::Window { hwnd } => PopupAction::FocusWindow(*hwnd),
            SpotlightResultKind::App(path) => PopupAction::LaunchApp {
                path: path.clone(),
                args: None,
            },
            SpotlightResultKind::File(path) | SpotlightResultKind::Folder(path) => {
                PopupAction::OpenPath(path.clone())
            }
            SpotlightResultKind::WebSearch { url, .. } => PopupAction::OpenUrl(url.clone()),
        }
    }

    /// Return the filesystem path if this result supports Open File Location (right-click / Ctrl+Enter).
    pub fn file_location_path(&self) -> Option<&str> {
        match &self.kind {
            SpotlightResultKind::App(p)
            | SpotlightResultKind::File(p)
            | SpotlightResultKind::Folder(p) => Some(p.as_str()),
            _ => None,
        }
    }
}

/// Pure computed geometry for Spotlight.
#[derive(Debug, Clone)]
pub struct SpotlightLayout {
    pub bounds: Rect,
    pub input_rect: Rect,
    pub rows: Vec<(usize, Rect)>,
}

impl SpotlightLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        for &(idx, rect) in &self.rows {
            if rect.contains(x, y) {
                return Some(idx);
            }
        }
        None
    }
}

/// State model for the Spotlight Search popup.
#[derive(Debug, Clone, Default)]
pub struct SpotlightState {
    pub query: String,
    pub indexed_apps: Vec<SpotlightItem>,
    pub indexed_files: Vec<SpotlightItem>,
    pub fallback_query: String,
    pub fallback_files: Vec<SpotlightItem>,
    pub running_windows: Vec<SpotlightRunningWindow>,
    pub results: Vec<SpotlightResult>,
    pub selected_index: usize,
    pub hovered_index: Option<usize>,
}

impl SpotlightState {
    pub fn preferred_size(&self) -> [f32; 2] {
        let rows = self.results.len().min(SPOTLIGHT_MAX_VISIBLE_ROWS);
        let extra = if rows > 0 {
            1.0 + PANEL_PAD + rows as f32 * SPOTLIGHT_ROW_HEIGHT + PANEL_PAD
        } else {
            0.0
        };
        [SPOTLIGHT_WIDTH, SPOTLIGHT_INPUT_HEIGHT + extra]
    }

    pub fn reset_transient(&mut self) {
        self.query.clear();
        self.fallback_query.clear();
        self.fallback_files.clear();
        self.results.clear();
        self.selected_index = 0;
        self.hovered_index = None;
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.recompute_results();
    }

    pub fn set_fallback_results(&mut self, query: String, items: Vec<SpotlightItem>) {
        if self.query.trim().eq_ignore_ascii_case(query.trim()) {
            self.fallback_query = query;
            self.fallback_files = items;
            self.recompute_results();
        }
    }

    /// True when the current query is >=3 chars and the fast in-memory index found <3 file/folder hits.
    pub fn needs_fallback_search(&self) -> bool {
        let q = self.query.trim();
        if q.len() < 3 || self.fallback_query.eq_ignore_ascii_case(q) {
            return false;
        }
        let local_file_hits = self
            .results
            .iter()
            .filter(|r| {
                matches!(
                    r.kind,
                    SpotlightResultKind::File(_) | SpotlightResultKind::Folder(_)
                )
            })
            .count();
        local_file_hits < 3
    }

    /// Re-run live filtering across math, URLs, system commands, apps, files, and web fallback.
    pub fn recompute_results(&mut self) {
        self.results.clear();
        self.selected_index = 0;
        self.hovered_index = None;

        let trimmed = self.query.trim();
        if trimmed.is_empty() {
            return;
        }

        // 1. Built-in expression math evaluator
        if let Some(val) = evaluate_math_expression(trimmed) {
            let formatted = format_math_value(val);
            self.results.push(SpotlightResult {
                title: format!("= {formatted}"),
                subtitle: format!("Copy result of {trimmed}"),
                badge: "Calc",
                kind: SpotlightResultKind::Math {
                    expression: trimmed.to_string(),
                    formatted,
                },
            });
        }

        // 2. Direct URL detection
        if let Some(url) = detect_url(trimmed) {
            self.results.push(SpotlightResult {
                title: url.clone(),
                subtitle: "Open URL in default browser".to_string(),
                badge: "URL",
                kind: SpotlightResultKind::Url(url),
            });
        }

        let q_lower = trimmed.to_lowercase();

        // 3. System commands
        const SYSTEM_CMDS: [(&str, &str, &[&str], SpotlightSystemCommand); 5] = [
            (
                "Neux Settings",
                "Open Neux Dock & Notch preferences",
                &["settings", "preferences", "config", "neux"],
                SpotlightSystemCommand::Settings,
            ),
            (
                "Lock Screen",
                "Lock Windows workstation",
                &["lock", "lock screen"],
                SpotlightSystemCommand::Power(PowerAction::Lock),
            ),
            (
                "Sleep",
                "Put computer to sleep",
                &["sleep", "suspend"],
                SpotlightSystemCommand::Power(PowerAction::Sleep),
            ),
            (
                "Restart",
                "Restart Windows",
                &["restart", "reboot"],
                SpotlightSystemCommand::Power(PowerAction::Restart),
            ),
            (
                "Shut Down",
                "Power off computer",
                &["shutdown", "shut down", "power off"],
                SpotlightSystemCommand::Power(PowerAction::Shutdown),
            ),
        ];

        for (title, subtitle, keywords, cmd) in SYSTEM_CMDS {
            if title.to_lowercase().contains(&q_lower)
                || keywords
                    .iter()
                    .any(|&k| k.contains(&q_lower) || q_lower.contains(k))
            {
                self.results.push(SpotlightResult {
                    title: title.to_string(),
                    subtitle: subtitle.to_string(),
                    badge: "Cmd",
                    kind: SpotlightResultKind::SystemCommand(cmd),
                });
            }
        }

        // 4. Running windows (fuzzy matched — selecting focuses existing window without relaunching)
        let mut win_matches: Vec<(i32, &SpotlightRunningWindow)> = self
            .running_windows
            .iter()
            .filter_map(|w| {
                let score = fuzzy_match_score(&q_lower, &w.search_lower)?;
                Some((score, w))
            })
            .collect();
        win_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        for (_, w) in win_matches.into_iter().take(2) {
            self.results.push(SpotlightResult {
                title: w.title.clone(),
                subtitle: format!("Switch to {}", w.app_name),
                badge: "Win",
                kind: SpotlightResultKind::Window { hwnd: w.hwnd },
            });
        }

        // 5. Indexed apps (fuzzy + prefix/acronym ranked)
        let mut app_matches: Vec<(i32, &SpotlightItem)> = self
            .indexed_apps
            .iter()
            .filter_map(|item| {
                let lower = if !item.title_lower.is_empty() {
                    item.title_lower.as_str()
                } else {
                    ""
                };
                let score = if !lower.is_empty() {
                    fuzzy_match_score(&q_lower, lower)?
                } else {
                    fuzzy_match_score(&q_lower, &item.title_lc())?
                };
                Some((score, item))
            })
            .collect();
        app_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        for (_, item) in app_matches.into_iter().take(3) {
            self.results.push(SpotlightResult {
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                badge: "App",
                kind: SpotlightResultKind::App(item.path.clone()),
            });
        }

        // 6. Indexed files & folders (fast in-memory index + hybrid fallback results, fuzzy ranked)
        let mut file_matches: Vec<(i32, &SpotlightItem)> = Vec::new();
        let iter_files = self.indexed_files.iter().chain(
            if self.fallback_query.eq_ignore_ascii_case(trimmed) {
                self.fallback_files.as_slice()
            } else {
                &[]
            }
            .iter(),
        );
        for item in iter_files {
            let score = if !item.title_lower.is_empty() {
                fuzzy_match_score(&q_lower, &item.title_lower)
                    .or_else(|| {
                        if item.path_lower.contains(&q_lower) {
                            Some(15)
                        } else {
                            None
                        }
                    })
            } else {
                let tl = item.title.to_lowercase();
                fuzzy_match_score(&q_lower, &tl).or_else(|| {
                    if item.path.to_lowercase().contains(&q_lower) {
                        Some(15)
                    } else {
                        None
                    }
                })
            };
            if let Some(s) = score {
                file_matches.push((s, item));
            }
        }
        file_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        let mut seen_paths: Vec<&str> = Vec::new();
        let file_slots = (SPOTLIGHT_MAX_VISIBLE_ROWS.saturating_sub(self.results.len() + 1)).max(3);
        for (_, item) in file_matches {
            if seen_paths.len() >= file_slots {
                break;
            }
            if seen_paths
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&item.path))
            {
                continue;
            }
            seen_paths.push(item.path.as_str());
            let (badge, kind) = if item.is_dir {
                ("Dir", SpotlightResultKind::Folder(item.path.clone()))
            } else {
                ("File", SpotlightResultKind::File(item.path.clone()))
            };
            self.results.push(SpotlightResult {
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                badge,
                kind,
            });
        }

        // 7. Web search fallback (always available for non-empty query)
        let encoded = url_encode_query(trimmed);
        self.results.push(SpotlightResult {
            title: format!("Search the web for \"{trimmed}\""),
            subtitle: "Open default browser search".to_string(),
            badge: "Web",
            kind: SpotlightResultKind::WebSearch {
                query: trimmed.to_string(),
                url: format!("https://www.google.com/search?q={encoded}"),
            },
        });
    }

    pub fn build_layout(&self) -> SpotlightLayout {
        let [w, h] = self.preferred_size();
        let bounds = Rect::new(0.0, 0.0, w, h);
        let input_rect = Rect::new(0.0, 0.0, w, SPOTLIGHT_INPUT_HEIGHT);

        let visible_count = self.results.len().min(SPOTLIGHT_MAX_VISIBLE_ROWS);
        let mut rows = Vec::with_capacity(visible_count);
        let start_y = SPOTLIGHT_INPUT_HEIGHT + 1.0 + PANEL_PAD;
        for idx in 0..visible_count {
            let rect = Rect::new(
                PANEL_PAD,
                start_y + idx as f32 * SPOTLIGHT_ROW_HEIGHT,
                w - PANEL_PAD * 2.0,
                SPOTLIGHT_ROW_HEIGHT - 2.0,
            );
            rows.push((idx, rect));
        }

        SpotlightLayout {
            bounds,
            input_rect,
            rows,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let layout = self.build_layout();
        self.hovered_index = layout.hit_test(x, y);
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        if let Some(idx) = layout.hit_test(x, y) {
            self.selected_index = idx;
            if let Some(res) = self.results.get(idx) {
                return res.to_action();
            }
        }
        PopupAction::None
    }

    /// Right-clicking a file, folder, or app result opens its location in Explorer.
    pub fn handle_right_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        if let Some(idx) = layout.hit_test(x, y) {
            self.selected_index = idx;
            if let Some(path) = self
                .results
                .get(idx)
                .and_then(SpotlightResult::file_location_path)
            {
                return PopupAction::OpenFileLocation(path.to_string());
            }
        }
        PopupAction::None
    }

    pub fn handle_key(&mut self, key: PopupKey) -> PopupAction {
        let visible_len = self.results.len().min(SPOTLIGHT_MAX_VISIBLE_ROWS);
        match key {
            PopupKey::Escape => PopupAction::ClosePopup,
            PopupKey::Up => {
                if visible_len > 0 {
                    self.selected_index = if self.selected_index == 0 {
                        visible_len - 1
                    } else {
                        self.selected_index - 1
                    };
                }
                PopupAction::None
            }
            PopupKey::Down => {
                if visible_len > 0 {
                    self.selected_index = (self.selected_index + 1) % visible_len;
                }
                PopupAction::None
            }
            PopupKey::Enter => self
                .results
                .get(self.selected_index)
                .map(SpotlightResult::to_action)
                .unwrap_or(PopupAction::None),
            PopupKey::CtrlEnter => self
                .results
                .get(self.selected_index)
                .and_then(SpotlightResult::file_location_path)
                .map(|p| PopupAction::OpenFileLocation(p.to_string()))
                .unwrap_or(PopupAction::None),
            PopupKey::Backspace => {
                self.query.pop();
                self.recompute_results();
                PopupAction::None
            }
            PopupKey::Char(ch) if !ch.is_control() => {
                self.query.push(ch);
                self.recompute_results();
                PopupAction::None
            }
            _ => PopupAction::None,
        }
    }

    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let mut dl = PopupDrawList::new(layout.bounds.width, layout.bounds.height);

        // Unified macOS Sequoia Spotlight glass shell (zero nested input box)
        dl.push_bordered(
            layout.bounds,
            theme.surface_bg,
            theme.border_color,
            1.0,
            16.0,
        );

        // Magnifying glass glyph on left of search field
        dl.push_icon(
            Rect::new(18.0, (SPOTLIGHT_INPUT_HEIGHT - 20.0) * 0.5, 20.0, 20.0),
            SfIconKind::Spotlight,
            theme.text_secondary,
        );

        // macOS Sequoia 20pt SF Pro Display search input
        let (input_text, input_color) = if self.query.is_empty() {
            ("Spotlight Search".to_string(), theme.text_muted)
        } else {
            (self.query.clone(), theme.text_primary)
        };
        dl.push_text(TextDrawItem::new(
            Rect::new(50.0, 0.0, layout.bounds.width - 110.0, SPOTLIGHT_INPUT_HEIGHT),
            input_text,
            20.0,
            input_color,
            TextAlign::Left,
            TextWeight::Regular,
        ));

        if self.query.is_empty() {
            dl.push_text(TextDrawItem::new(
                Rect::new(layout.bounds.width - 54.0, 0.0, 38.0, SPOTLIGHT_INPUT_HEIGHT),
                "Esc",
                11.5,
                theme.text_muted,
                TextAlign::Right,
                TextWeight::Regular,
            ));
        }

        if !layout.rows.is_empty() {
            // Hairline separator between search field and results
            dl.push_solid(
                Rect::new(0.0, SPOTLIGHT_INPUT_HEIGHT, layout.bounds.width, 1.0),
                theme.divider_color,
                0.0,
            );
        }

        for &(idx, rect) in &layout.rows {
            let is_selected = idx == self.selected_index;
            let is_hovered = self.hovered_index == Some(idx);
            if is_selected {
                // Authentic macOS Sequoia system blue row highlight
                dl.push_solid(rect, [0.04, 0.52, 1.0, 0.90], 8.0);
            } else if is_hovered {
                dl.push_solid(rect, theme.card_hover_bg, 8.0);
            }

            if let Some(res) = self.results.get(idx) {
                let icon_rect = Rect::new(rect.x + 10.0, rect.y + (rect.height - 24.0) * 0.5, 24.0, 24.0);
                let glyph_color = if is_selected {
                    [1.0, 1.0, 1.0, 0.98]
                } else {
                    theme.text_secondary
                };
                match &res.kind {
                    SpotlightResultKind::App(exe_path) => {
                        dl.push_app_icon(icon_rect, res.title.clone(), exe_path.clone(), 5.0);
                    }
                    SpotlightResultKind::Window { .. } => {
                        dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::Monitor, glyph_color);
                    }
                    SpotlightResultKind::File(_) => {
                        dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::FileShelf, glyph_color);
                    }
                    SpotlightResultKind::Folder(_) => {
                        dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::Workspaces, glyph_color);
                    }
                    SpotlightResultKind::SystemCommand(_) => {
                        dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::Settings, glyph_color);
                    }
                    SpotlightResultKind::Math { .. }
                    | SpotlightResultKind::Url(_)
                    | SpotlightResultKind::WebSearch { .. } => {
                        dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::Spotlight, glyph_color);
                    }
                }

                let category = match &res.kind {
                    SpotlightResultKind::Window { .. } => "Window",
                    SpotlightResultKind::App(_) => "Application",
                    SpotlightResultKind::File(_) => "File",
                    SpotlightResultKind::Folder(_) => "Folder",
                    SpotlightResultKind::Math { .. } => "Calculator",
                    SpotlightResultKind::SystemCommand(_) => "System",
                    SpotlightResultKind::Url(_) => "Website",
                    SpotlightResultKind::WebSearch { .. } => "Web Search",
                };
                let cat_w = 88.0;
                let cat_color = if is_selected {
                    [1.0, 1.0, 1.0, 0.80]
                } else {
                    theme.text_muted
                };
                dl.push_text(TextDrawItem::new(
                    Rect::new(rect.right() - cat_w - 12.0, rect.y, cat_w, rect.height),
                    category,
                    11.5,
                    cat_color,
                    TextAlign::Right,
                    TextWeight::Regular,
                ));

                let text_x = icon_rect.right() + 10.0;
                let text_w = (rect.right() - cat_w - 18.0 - text_x).max(60.0);
                let title_color = if is_selected {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    theme.text_primary
                };
                dl.push_text(TextDrawItem::new(
                    Rect::new(text_x, rect.y + 4.0, text_w, 18.0),
                    res.title.clone(),
                    13.5,
                    title_color,
                    TextAlign::Left,
                    TextWeight::Medium,
                ));
                let sub_color = if is_selected {
                    [1.0, 1.0, 1.0, 0.78]
                } else {
                    theme.text_muted
                };
                dl.push_text(TextDrawItem::new(
                    Rect::new(text_x, rect.y + 22.0, text_w, 15.0),
                    res.subtitle.clone(),
                    11.0,
                    sub_color,
                    TextAlign::Left,
                    TextWeight::Regular,
                ));
            }
        }

        dl
    }
}

/// Detect whether `query` looks like a URL or domain and normalize it with `https://`.
pub fn detect_url(query: &str) -> Option<String> {
    let q = query.trim();
    if q.is_empty() || q.contains(' ') {
        return None;
    }
    if q.starts_with("http://") || q.starts_with("https://") {
        return Some(q.to_string());
    }
    if let Some((host, tld)) = q.split_once('.') {
        let valid_host = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let tld_part = tld.split('/').next().unwrap_or("");
        let valid_tld = tld_part.len() >= 2 && tld_part.chars().all(|c| c.is_ascii_alphabetic());
        if valid_host && valid_tld {
            return Some(format!("https://{q}"));
        }
    }
    None
}

fn url_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

/// Format a floating-point calculation result cleanly without trailing `.0`.
pub fn format_math_value(val: f64) -> String {
    if !val.is_finite() {
        return val.to_string();
    }
    let rounded = (val * 1_000_000_000.0).round() / 1_000_000_000.0;
    if (rounded.fract()).abs() < 1e-9 && rounded.abs() < 1e15 {
        format!("{}", rounded as i64)
    } else {
        let s = format!("{rounded:.8}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Evaluate a pure arithmetic/scientific expression (`+`, `-`, `*`, `/`, `%`, `^`,
/// parentheses, `pi`, `e`, `sqrt`, `abs`, `sin`, `cos`, `tan`, `ln`, `log`, `floor`, `ceil`, `round`).
/// Returns `None` for plain words or single numbers without operators/functions.
pub fn evaluate_math_expression(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_op_or_fn = trimmed
        .chars()
        .any(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '^' | '('));
    if !has_op_or_fn {
        return None;
    }

    let mut parser = MathParser::new(trimmed);
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos == parser.src.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

struct MathParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> MathParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            src: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    lhs += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_power()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_power()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs /= rhs;
                }
                Some(b'%') => {
                    self.pos += 1;
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs %= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let exp = self.parse_power()?;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(b'-') => {
                self.pos += 1;
                Some(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'(' => {
                self.pos += 1;
                let val = self.parse_expr()?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.pos += 1;
                Some(val)
            }
            b'0'..=b'9' | b'.' => self.parse_number(),
            b'a'..=b'z' | b'A'..=b'Z' => self.parse_ident(),
            _ => None,
        }
    }

    fn parse_number(&mut self) -> Option<f64> {
        self.skip_ws();
        let start = self.pos;
        let mut seen_dot = false;
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if b.is_ascii_digit() {
                self.pos += 1;
            } else if b == b'.' && !seen_dot {
                seen_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.src[start..self.pos])
            .ok()?
            .parse::<f64>()
            .ok()
    }

    fn parse_ident(&mut self) -> Option<f64> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_alphabetic() {
            self.pos += 1;
        }
        let name = std::str::from_utf8(&self.src[start..self.pos])
            .ok()?
            .to_lowercase();

        match name.as_str() {
            "pi" => return Some(std::f64::consts::PI),
            "e" => return Some(std::f64::consts::E),
            _ => {}
        }

        if self.peek() != Some(b'(') {
            return None;
        }
        self.pos += 1;
        let arg = self.parse_expr()?;
        if self.peek() != Some(b')') {
            return None;
        }
        self.pos += 1;

        match name.as_str() {
            "sqrt" => (arg >= 0.0).then(|| arg.sqrt()),
            "abs" => Some(arg.abs()),
            "sin" => Some(arg.sin()),
            "cos" => Some(arg.cos()),
            "tan" => Some(arg.tan()),
            "ln" => (arg > 0.0).then(|| arg.ln()),
            "log" => (arg > 0.0).then(|| arg.log10()),
            "floor" => Some(arg.floor()),
            "ceil" => Some(arg.ceil()),
            "round" => Some(arg.round()),
            _ => None,
        }
    }
}

/// Fast allocation-free fuzzy/subsequence matcher operating on pre-lowercased strings.
/// Rewards exact > prefix > word-boundary/acronym ("vsc" -> "Visual Studio Code") > substring > subsequence.
pub fn fuzzy_match_score(query_lower: &str, candidate_lower: &str) -> Option<i32> {
    if query_lower.is_empty() || candidate_lower.is_empty() {
        return None;
    }
    if candidate_lower == query_lower {
        return Some(1000);
    }
    if candidate_lower.starts_with(query_lower) {
        return Some(850 - (candidate_lower.len() as i32).min(200));
    }
    if let Some(pos) = candidate_lower.find(query_lower) {
        let boundary_bonus = if pos == 0
            || matches!(
                candidate_lower.as_bytes().get(pos.saturating_sub(1)),
                Some(b' ' | b'_' | b'-' | b'.' | b'\\')
            ) {
            140
        } else {
            0
        };
        return Some(500 + boundary_bonus - (pos as i32).min(120));
    }

    // Subsequence fuzzy match (e.g. "vsc" -> "visual studio code", "lap26" -> "laporan_2026.pdf")
    let mut q_iter = query_lower.chars().peekable();
    let mut score: i32 = 120;
    let mut prev_matched = false;
    let mut prev_boundary = true;
    let mut first_match_idx: Option<usize> = None;

    for (idx, ch) in candidate_lower.chars().enumerate() {
        if let Some(&qch) = q_iter.peek() {
            if ch == qch {
                if first_match_idx.is_none() {
                    first_match_idx = Some(idx);
                }
                if prev_boundary {
                    score += 45;
                }
                if prev_matched {
                    score += 30;
                }
                prev_matched = true;
                q_iter.next();
            } else {
                prev_matched = false;
            }
        }
        prev_boundary = matches!(ch, ' ' | '_' | '-' | '.' | '\\' | '/');
    }

    if q_iter.peek().is_none() {
        let start_penalty = first_match_idx.unwrap_or(0) as i32;
        Some((score - start_penalty.min(60)).max(1))
    } else {
        None
    }
}

fn is_noise_dir_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "node_modules"
            | ".git"
            | ".hg"
            | ".svn"
            | "target"
            | "appdata"
            | "$recycle.bin"
            | "system volume information"
            | "windows"
            | "programdata"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".cache"
            | "cache"
            | "dist"
            | "build"
            | ".next"
    ) || lower.starts_with('.')
}

/// Fast background user-folder indexer (Desktop, Documents, Downloads, Pictures, Videos, Music, OneDrive).
/// Indexes both files and folders up to depth 4 (capped at 12,000 entries) so keystroke filtering is <1ms.
pub fn index_user_files_and_folders() -> Vec<SpotlightItem> {
    let mut roots = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let base = PathBuf::from(&profile);
        for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "OneDrive"] {
            let p = base.join(sub);
            if p.is_dir() {
                roots.push(p);
            }
        }
    }
    if let Ok(od) = std::env::var("OneDrive") {
        let p = PathBuf::from(od);
        if p.is_dir() && !roots.iter().any(|r| r.eq_ignore_ascii_case(&p)) {
            roots.push(p);
        }
    }
    index_files_in_dirs(&roots, 4, 12_000)
}

/// Pure testable recursive file & folder indexer with depth and entry caps.
pub fn index_files_in_dirs(roots: &[PathBuf], max_depth: usize, max_items: usize) -> Vec<SpotlightItem> {
    let mut out = Vec::with_capacity(512);
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().cloned().map(|p| (p, 0)).collect();

    while let Some((dir, depth)) = stack.pop() {
        if out.len() >= max_items {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.len() >= max_items {
                break;
            }
            let path = entry.path();
            let Some(name_os) = path.file_name() else {
                continue;
            };
            let name = name_os.to_string_lossy().to_string();
            if name.is_empty() || name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if is_noise_dir_name(&name) {
                    continue;
                }
                let path_str = path.to_string_lossy().to_string();
                out.push(SpotlightItem::folder(name, path_str));
                if depth < max_depth {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() {
                let path_str = path.to_string_lossy().to_string();
                out.push(SpotlightItem::file(name, path_str));
            }
        }
    }
    out
}

/// Time-budgeted hybrid fallback search across secondary drives (`D:`..`Z:`) and shallow user root
/// when the fast in-memory user-folder index has fewer than 3 file/folder matches.
pub fn search_fallback_drives(query: &str, max_results: usize, budget_ms: u64) -> Vec<SpotlightItem> {
    let q_lower = query.trim().to_lowercase();
    if q_lower.len() < 3 {
        return Vec::new();
    }
    let deadline = Instant::now() + Duration::from_millis(budget_ms.max(20));
    let mut roots = Vec::new();
    for letter in b'D'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", letter as char));
        if drive.is_dir() {
            roots.push(drive);
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        if p.is_dir() {
            roots.push(p);
        }
    }

    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().map(|p| (p, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        if out.len() >= max_results || Instant::now() >= deadline {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.len() >= max_results || Instant::now() >= deadline {
                break;
            }
            let path = entry.path();
            let Some(name_os) = path.file_name() else {
                continue;
            };
            let name = name_os.to_string_lossy().to_string();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if is_noise_dir_name(&name) {
                    continue;
                }
                let lower = name.to_lowercase();
                if fuzzy_match_score(&q_lower, &lower).is_some() {
                    out.push(SpotlightItem::folder(name, path.to_string_lossy().to_string()));
                }
                if depth < 3 {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() {
                let lower = name.to_lowercase();
                if fuzzy_match_score(&q_lower, &lower).is_some() {
                    out.push(SpotlightItem::file(name, path.to_string_lossy().to_string()));
                }
            }
        }
    }
    out
}

trait PathEqAscii {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool;
}

impl PathEqAscii for PathBuf {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool {
        self.to_string_lossy()
            .eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_evaluator_handles_precedence_power_and_functions() {
        assert_eq!(evaluate_math_expression("2 + 3 * 4"), Some(14.0));
        assert_eq!(evaluate_math_expression("(2 + 3) * 4"), Some(20.0));
        assert_eq!(evaluate_math_expression("2^3^2"), Some(512.0));
        assert_eq!(evaluate_math_expression("sqrt(81) + abs(-5)"), Some(14.0));
        assert_eq!(evaluate_math_expression("10 / 0"), None);
        assert_eq!(evaluate_math_expression("hello"), None);
        assert_eq!(format_math_value(14.0), "14");
        assert_eq!(format_math_value(3.5), "3.5");
    }

    #[test]
    fn spotlight_filters_apps_files_urls_commands_and_web_fallback() {
        let mut sp = SpotlightState::default();
        sp.indexed_apps.push(SpotlightItem::app(
            "Visual Studio Code",
            "C:\\Apps\\Code.exe",
        ));
        sp.indexed_files
            .push(SpotlightItem::file("notes.md", "D:\\Docs\\notes.md"));

        // Math query
        sp.set_query("12 * 8");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Math { ref formatted, .. } if formatted == "96"
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::CopyToClipboard("96".to_string())
        );

        // URL query
        sp.set_query("github.com/neuxora/neux");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Url(ref u) if u == "https://github.com/neuxora/neux"
        ));

        // System command query
        sp.set_query("sleep");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::Power(PowerAction::Sleep))
        ));

        // App + keyboard navigation + web fallback
        sp.set_query("visual");
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::App(_)));
        assert!(matches!(
            sp.results.last().unwrap().kind,
            SpotlightResultKind::WebSearch { .. }
        ));
        sp.handle_key(PopupKey::Down);
        assert_eq!(sp.selected_index, 1);
    }

    #[test]
    fn spotlight_width_is_620px_and_hit_tests_rows() {
        let mut sp = SpotlightState::default();
        sp.set_query("settings");
        let layout = sp.build_layout();
        assert_eq!(layout.bounds.width, 620.0);
        assert!(!layout.rows.is_empty());

        let first_row = layout.rows[0].1;
        assert_eq!(layout.hit_test(first_row.center_x(), first_row.center_y()), Some(0));
        assert_eq!(
            sp.handle_click(first_row.center_x(), first_row.center_y()),
            PopupAction::OpenSettings
        );
    }

    #[test]
    fn fuzzy_matching_folders_running_windows_and_open_location_work() {
        assert!(fuzzy_match_score("vsc", "visual studio code").is_some());
        assert!(fuzzy_match_score("lap26", "laporan_2026.pdf").is_some());
        assert!(
            fuzzy_match_score("code", "code").unwrap()
                > fuzzy_match_score("code", "visual studio code").unwrap()
        );

        let mut sp = SpotlightState::default();
        sp.indexed_apps
            .push(SpotlightItem::app("Visual Studio Code", "C:\\Apps\\Code.exe"));
        sp.indexed_files
            .push(SpotlightItem::file("Laporan_2026.pdf", "D:\\Docs\\Laporan_2026.pdf"));
        sp.indexed_files
            .push(SpotlightItem::folder("Projects", "D:\\Projects"));
        sp.running_windows.push(SpotlightRunningWindow::new(
            0x1234,
            "Neux - Visual Studio Code",
            "Code",
        ));

        sp.set_query("vsc");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Window { hwnd: 0x1234 }
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::FocusWindow(0x1234)
        );

        sp.set_query("lap26");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::File(ref p) if p.ends_with("Laporan_2026.pdf")
        ));
        assert_eq!(
            sp.handle_key(PopupKey::CtrlEnter),
            PopupAction::OpenFileLocation("D:\\Docs\\Laporan_2026.pdf".to_string())
        );

        let layout = sp.build_layout();
        let r0 = layout.rows[0].1;
        assert_eq!(
            sp.handle_right_click(r0.center_x(), r0.center_y()),
            PopupAction::OpenFileLocation("D:\\Docs\\Laporan_2026.pdf".to_string())
        );
    }
}
