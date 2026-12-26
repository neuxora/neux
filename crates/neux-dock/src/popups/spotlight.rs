//! macOS Spotlight Search popup panel.
//!
//! Features:
//! - 440px wide Liquid Glass search palette
//! - Live filtering across indexed apps, files, URLs, built-in math evaluator,
//!   system commands (`Settings`, `Lock`, `Sleep`, `Restart`, `Shutdown`), and web fallback
//! - Keyboard `Up` / `Down` / `Enter` / `Esc` navigation

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use super::{
    relative_luminance, type_scale, with_alpha, PopupAction, PopupDrawList, PopupKey, PopupTheme, PowerAction, Rect,
    TextAlign, TextDrawItem, TextWeight,
};
use crate::sf_icons::SfIconKind;
use crate::DockLiveSettingsEntry;

pub const SPOTLIGHT_WIDTH: f32 = 620.0;
pub const SPOTLIGHT_INPUT_HEIGHT: f32 = 56.0;
pub const SPOTLIGHT_ROW_HEIGHT: f32 = 40.0;
const HEADER_HEIGHT: f32 = 24.0;
const INPUT_TEXT_X: f32 = 54.0;
pub const SPOTLIGHT_MAX_VISIBLE_ROWS: usize = 8;

const PANEL_PAD: f32 = 8.0;
/// The tallest the panel gets: every row under a heading of its own. The window always has this
/// height, because resizing it blanks it until the next frame.
pub const SPOTLIGHT_MAX_HEIGHT: f32 = SPOTLIGHT_INPUT_HEIGHT
    + 1.0
    + PANEL_PAD * 2.0
    + SPOTLIGHT_MAX_VISIBLE_ROWS as f32 * (SPOTLIGHT_ROW_HEIGHT + HEADER_HEIGHT);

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

    fn result(&self) -> SpotlightResult {
        let (badge, kind) = if self.is_dir {
            ("Dir", SpotlightResultKind::Folder(self.path.clone()))
        } else if self.is_file {
            ("File", SpotlightResultKind::File(self.path.clone()))
        } else {
            ("App", SpotlightResultKind::App(self.path.clone()))
        };
        SpotlightResult {
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            badge,
            kind,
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
    /// Source of the row icon; empty when unknown.
    pub exe_path: String,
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
            exe_path: String::new(),
            search_lower,
        }
    }

    /// Whether this is a window of the app called `app_lower`. A browser tab that only mentions
    /// the app is not.
    fn belongs_to(&self, app_lower: &str) -> bool {
        !app_lower.is_empty()
            && (self.app_name.to_lowercase() == app_lower
                || self
                    .title
                    .to_lowercase()
                    .strip_suffix(app_lower)
                    .is_some_and(|rest| rest.is_empty() || rest.ends_with(' ')))
    }
}

/// How often and how recently something was opened from Spotlight.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SpotlightUsage {
    /// Times opened, halved every [`USAGE_HALF_LIFE_SECS`].
    count: f32,
    /// Unix time of the last opening.
    last: u64,
}

const USAGE_HALF_LIFE_SECS: f32 = 14.0 * 86_400.0;
const USAGE_MAX_ENTRIES: usize = 200;

impl SpotlightUsage {
    fn score(&self, now: u64) -> f32 {
        self.count * 0.5f32.powf(now.saturating_sub(self.last) as f32 / USAGE_HALF_LIFE_SECS)
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Category of a live Spotlight search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotlightResultKind {
    Math { expression: String, formatted: String },
    Currency { query: String, formatted: String },
    UnitConversion { query: String, formatted: String },
    Setting { section: String },
    Clipboard(String),
    SystemCommand(SpotlightSystemCommand),
    Url(String),
    Window { hwnd: isize },
    App(String),
    File(String),
    Folder(String),
    WebSearch { query: String, url: String },
    Timer { seconds: u64, label: Option<String> },
    Note(String),
}

/// Built-in system commands exposed directly in Spotlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotlightSystemCommand {
    Settings,
    EmptyRecycleBin,
    Power(PowerAction),
    ToggleMute,
    DarkMode(bool),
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
    /// Order and heading of the group this result is listed under.
    fn section(&self) -> (u8, &'static str) {
        match self.kind {
            SpotlightResultKind::Math { .. } => (0, "Calculator"),
            SpotlightResultKind::Currency { .. } | SpotlightResultKind::UnitConversion { .. } => {
                (1, "Conversion")
            }
            SpotlightResultKind::Url(_) => (2, "Websites"),
            SpotlightResultKind::App(_) => (3, "Applications"),
            SpotlightResultKind::Window { .. } => (4, "Open Windows"),
            SpotlightResultKind::Timer { .. } | SpotlightResultKind::Note(_) => (5, "Neux"),
            SpotlightResultKind::SystemCommand(_) => (5, "System"),
            SpotlightResultKind::Setting { .. } => (6, "Settings"),
            SpotlightResultKind::File(_) => (7, "Documents"),
            SpotlightResultKind::Folder(_) => (8, "Folders"),
            SpotlightResultKind::Clipboard(_) => (9, "Clipboard"),
            SpotlightResultKind::WebSearch { .. } => (10, "Web Search"),
        }
    }

    /// Quiet text at the right end of the row.
    fn detail(&self) -> String {
        match &self.kind {
            SpotlightResultKind::File(p) | SpotlightResultKind::Folder(p) => Path::new(p)
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            SpotlightResultKind::App(_) | SpotlightResultKind::WebSearch { .. } => String::new(),
            _ => self.subtitle.clone(),
        }
    }

    pub fn to_action(&self) -> PopupAction {
        match &self.kind {
            SpotlightResultKind::Math { formatted, .. }
            | SpotlightResultKind::Currency { formatted, .. }
            | SpotlightResultKind::UnitConversion { formatted, .. } => {
                PopupAction::CopyToClipboard(formatted.clone())
            }
            SpotlightResultKind::Setting { section } => PopupAction::OpenSettingsAt {
                section: section.clone(),
            },
            SpotlightResultKind::Clipboard(text) => PopupAction::CopyToClipboard(text.clone()),
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::Settings) => {
                PopupAction::OpenSettings
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::EmptyRecycleBin) => {
                PopupAction::EmptyRecycleBin
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::Power(p)) => {
                PopupAction::PowerCommand(*p)
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::ToggleMute) => {
                PopupAction::ToggleMasterMute
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::DarkMode(on)) => {
                PopupAction::SetDarkMode(*on)
            }
            SpotlightResultKind::Timer { seconds, label } => PopupAction::StartTimer {
                seconds: *seconds,
                label: label.clone(),
            },
            SpotlightResultKind::Note(text) => PopupAction::AddNote(text.clone()),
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
            // Store apps have no file to show.
            SpotlightResultKind::App(p) if crate::apps::is_apps_folder_path(p) => None,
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
    pub headers: Vec<(&'static str, Rect)>,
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
#[derive(Debug, Clone)]
pub struct SpotlightState {
    pub query: String,
    /// Byte position of the caret in `query`.
    pub cursor: usize,
    /// Ctrl+A: the next edit replaces the whole query.
    pub all_selected: bool,
    /// What was opened from Spotlight before, by lowercase path.
    usage: HashMap<String, SpotlightUsage>,
    usage_changed: bool,
    pub indexed_apps: Vec<SpotlightItem>,
    pub indexed_files: Vec<SpotlightItem>,
    pub recent_files: Vec<SpotlightItem>,
    pub clipboard_items: Vec<String>,
    pub settings_entries: Vec<DockLiveSettingsEntry>,
    pub fallback_query: String,
    pub fallback_files: Vec<SpotlightItem>,
    pub running_windows: Vec<SpotlightRunningWindow>,
    pub results: Vec<SpotlightResult>,
    pub selected_index: usize,
    pub hovered_index: Option<usize>,
    /// Smooth spring-gliding Y coordinate for the active selection highlight pill.
    pub selection_y_anim: f32,
    pub selection_y_vel: f32,
    pub selection_anim_initialized: bool,
    /// Subtle list entry spring (`0.0` -> `1.0`) when results appear.
    pub results_anim: f32,
    pub results_vel: f32,
}

impl Default for SpotlightState {
    fn default() -> Self {
        Self {
            query: String::new(),
            cursor: 0,
            all_selected: false,
            usage: HashMap::new(),
            usage_changed: false,
            indexed_apps: Vec::new(),
            indexed_files: Vec::new(),
            recent_files: Vec::new(),
            clipboard_items: Vec::new(),
            settings_entries: Vec::new(),
            fallback_query: String::new(),
            fallback_files: Vec::new(),
            running_windows: Vec::new(),
            results: Vec::new(),
            selected_index: 0,
            hovered_index: None,
            selection_y_anim: 0.0,
            selection_y_vel: 0.0,
            selection_anim_initialized: false,
            results_anim: 1.0,
            results_vel: 0.0,
        }
    }
}

impl SpotlightState {
    pub fn preferred_size(&self) -> [f32; 2] {
        let bounds = self.build_layout().bounds;
        [bounds.width, bounds.height]
    }

    pub fn reset_transient(&mut self) {
        self.query.clear();
        self.cursor = 0;
        self.all_selected = false;
        self.fallback_query.clear();
        self.fallback_files.clear();
        self.results.clear();
        self.selected_index = 0;
        self.hovered_index = None;
        self.selection_y_anim = 0.0;
        self.selection_y_vel = 0.0;
        self.selection_anim_initialized = false;
        self.results_anim = 0.0;
        self.results_vel = 0.0;
        self.recompute_results();
    }

    /// Advance Spotlight spring animations (gliding selection highlight pill + list entry).
    /// Returns `true` while still animating; settles cleanly to `false` (0% CPU).
    pub fn step_anim(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        let mut active = false;
        let layout = self.build_layout();

        // 1. Subtle list entry animation (0.0 -> 1.0)
        if !layout.rows.is_empty() {
            if (1.0 - self.results_anim).abs() > 0.002 || self.results_vel.abs() > 0.01 {
                let k = 340.0;
                let c = 34.0;
                let acc = k * (1.0 - self.results_anim) - c * self.results_vel;
                self.results_vel += acc * dt;
                self.results_anim = (self.results_anim + self.results_vel * dt).clamp(0.0, 1.05);
                if (1.0 - self.results_anim).abs() <= 0.002 && self.results_vel.abs() <= 0.01 {
                    self.results_anim = 1.0;
                    self.results_vel = 0.0;
                } else {
                    active = true;
                }
            } else {
                self.results_anim = 1.0;
                self.results_vel = 0.0;
            }
        } else {
            self.results_anim = 1.0;
            self.results_vel = 0.0;
        }

        // 2. Gliding selection highlight pill
        let target_idx = self.hovered_index.unwrap_or(self.selected_index);
        if let Some((_, row_rect)) = layout.rows.get(target_idx).or_else(|| layout.rows.first()) {
            let target_y = row_rect.y;
            if !self.selection_anim_initialized {
                self.selection_y_anim = target_y;
                self.selection_y_vel = 0.0;
                self.selection_anim_initialized = true;
            } else if (target_y - self.selection_y_anim).abs() > 0.25
                || self.selection_y_vel.abs() > 1.0
            {
                let k = 420.0;
                let c = 38.0;
                let acc = k * (target_y - self.selection_y_anim) - c * self.selection_y_vel;
                self.selection_y_vel += acc * dt;
                self.selection_y_anim += self.selection_y_vel * dt;
                if (target_y - self.selection_y_anim).abs() <= 0.25
                    && self.selection_y_vel.abs() <= 1.0
                {
                    self.selection_y_anim = target_y;
                    self.selection_y_vel = 0.0;
                } else {
                    active = true;
                }
            } else {
                self.selection_y_anim = target_y;
                self.selection_y_vel = 0.0;
            }
        } else {
            self.selection_anim_initialized = false;
            self.selection_y_vel = 0.0;
        }

        active
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.cursor = self.query.len();
        self.all_selected = false;
        self.recompute_results();
    }

    /// Type or paste `text` at the caret.
    fn insert(&mut self, text: &str) {
        self.delete_selection();
        self.query.insert_str(self.cursor, text);
        self.cursor += text.len();
        self.recompute_results();
    }

    /// Paste clipboard text as one line.
    pub fn paste(&mut self, text: &str) {
        let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.insert(&line.chars().take(MAX_PASTE_CHARS).collect::<String>());
    }

    fn delete_selection(&mut self) -> bool {
        if self.all_selected {
            self.query.clear();
            self.cursor = 0;
        }
        std::mem::take(&mut self.all_selected)
    }

    /// Habits saved by [`Self::take_usage_json`]; anything unreadable starts over.
    pub fn load_usage(&mut self, json: &str) {
        self.usage = serde_json::from_str(json).unwrap_or_default();
    }

    /// The habits to save, when they changed since the last call.
    pub fn take_usage_json(&mut self) -> Option<String> {
        std::mem::take(&mut self.usage_changed)
            .then(|| serde_json::to_string(&self.usage).ok())
            .flatten()
    }

    fn record_usage(&mut self, path: &str) {
        let now = unix_now();
        let entry = self.usage.entry(path.to_lowercase()).or_default();
        *entry = SpotlightUsage { count: entry.score(now) + 1.0, last: now };
        if self.usage.len() > USAGE_MAX_ENTRIES {
            let least = self
                .usage
                .iter()
                .min_by(|a, b| a.1.score(now).total_cmp(&b.1.score(now)))
                .map(|(path, _)| path.clone());
            self.usage.remove(&least.unwrap_or_default());
        }
        self.usage_changed = true;
    }

    /// Lift the score of a match that is opened often, but never past an exact name.
    fn with_habit(&self, score: i32, item: &SpotlightItem, now: u64) -> i32 {
        match self.usage.get(&item.path_lower) {
            Some(usage) if score < 1000 => {
                let bonus = ((1.0 + usage.score(now)).log2() * 100.0).min(300.0);
                (score + bonus as i32).min(999)
            }
            _ => score,
        }
    }

    /// Open the result at `idx` and remember it.
    fn activate(&mut self, idx: usize) -> PopupAction {
        let Some(res) = self.results.get(idx).cloned() else {
            return PopupAction::None;
        };
        match &res.kind {
            SpotlightResultKind::App(path) => {
                self.record_usage(path);
                // A suggested app that is already open is switched to, like a searched one.
                let title = res.title.to_lowercase();
                let open = self.running_windows.iter().find(|w| w.belongs_to(&title));
                if let Some(w) = open.filter(|_| self.query.trim().is_empty()) {
                    return PopupAction::FocusWindow(w.hwnd);
                }
            }
            SpotlightResultKind::File(path) | SpotlightResultKind::Folder(path) => {
                self.record_usage(path);
            }
            SpotlightResultKind::Window { hwnd } => {
                let win = self.running_windows.iter().find(|w| w.hwnd == *hwnd);
                let app = win.and_then(|w| {
                    self.indexed_apps.iter().find(|a| w.belongs_to(&a.title_lc()))
                });
                if let Some(path) = app.map(|a| a.path.clone()) {
                    self.record_usage(&path);
                }
            }
            _ => {}
        }
        res.to_action()
    }

    /// Shown before anything is typed: the apps opened most, then recent files.
    fn suggest(&mut self) {
        let now = unix_now();
        let mut apps: Vec<(f32, &SpotlightItem)> = self
            .indexed_apps
            .iter()
            .filter_map(|app| Some((self.usage.get(&app.path_lower)?.score(now), app)))
            .collect();
        apps.sort_by(|a, b| b.0.total_cmp(&a.0));
        let half = SPOTLIGHT_MAX_VISIBLE_ROWS / 2;
        self.results = apps
            .into_iter()
            .map(|(_, app)| app)
            .take(half)
            .chain(self.recent_files.iter().take(half))
            .map(SpotlightItem::result)
            .collect();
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
        let was_empty = self.results.is_empty();
        self.results.clear();
        self.selected_index = 0;
        self.hovered_index = None;

        let trimmed = self.query.trim();
        if trimmed.is_empty() {
            self.suggest();
            return;
        }
        if was_empty {
            self.results_anim = 0.0;
            self.results_vel = 0.0;
        }

        // 1. Quick currency conversion (e.g. "100 usd to idr", "250k idr to usd")
        if let Some((display, copy_val, subtitle)) = evaluate_currency_conversion(trimmed) {
            self.results.push(SpotlightResult {
                title: display,
                subtitle,
                badge: "FX",
                kind: SpotlightResultKind::Currency {
                    query: trimmed.to_string(),
                    formatted: copy_val,
                },
            });
        }

        // 1b. Unit conversion (e.g. "10 km to miles", "100 f to c", "2 gb to mb")
        if let Some((display, copy_val)) = evaluate_unit_conversion(trimmed) {
            self.results.push(SpotlightResult {
                title: display,
                subtitle: "Unit conversion • Enter to copy".to_string(),
                badge: "Unit",
                kind: SpotlightResultKind::UnitConversion {
                    query: trimmed.to_string(),
                    formatted: copy_val,
                },
            });
        }

        // 2. Built-in expression math evaluator (including "15% of 200", "sqrt(144)")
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

        // 3. Direct URL detection
        if let Some(url) = detect_url(trimmed) {
            self.results.push(SpotlightResult {
                title: url.clone(),
                subtitle: "Open URL in default browser".to_string(),
                badge: "URL",
                kind: SpotlightResultKind::Url(url),
            });
        }

        let q_lower = trimmed.to_lowercase();

        // 3b. Quick Clipboard history search (explicit "clip" prefix or substring match)
        let explicit_clip = q_lower == "clip"
            || q_lower == "clipboard"
            || q_lower.starts_with("clip ")
            || q_lower.starts_with("clipboard ");
        if explicit_clip {
            let clip_filter = q_lower
                .strip_prefix("clipboard")
                .or_else(|| q_lower.strip_prefix("clip"))
                .unwrap_or("")
                .trim();
            for entry in &self.clipboard_items {
                if self.results.len() >= SPOTLIGHT_MAX_VISIBLE_ROWS {
                    break;
                }
                if clip_filter.is_empty() || entry.to_lowercase().contains(clip_filter) {
                    self.results.push(SpotlightResult {
                        title: clipboard_preview_title(entry),
                        subtitle: "Copy from Clipboard History".to_string(),
                        badge: "Clip",
                        kind: SpotlightResultKind::Clipboard(entry.clone()),
                    });
                }
            }
        }

        // 4. System commands
        const SYSTEM_CMDS: [(&str, &str, &[&str], SpotlightSystemCommand); 9] = [
            (
                "Neux Settings",
                "Open Neux Dock & Notch preferences",
                &["settings", "preferences", "config", "neux"],
                SpotlightSystemCommand::Settings,
            ),
            (
                "Empty Recycle Bin",
                "Permanently delete items in Windows Recycle Bin",
                &["empty recycle bin", "trash", "recycle"],
                SpotlightSystemCommand::EmptyRecycleBin,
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
            (
                "Mute or Unmute Sound",
                "Master volume",
                &["mute", "unmute", "bisukan", "senyapkan"],
                SpotlightSystemCommand::ToggleMute,
            ),
            (
                "Dark Mode",
                "Windows appearance",
                &["dark mode", "mode gelap", "tema gelap"],
                SpotlightSystemCommand::DarkMode(true),
            ),
            (
                "Light Mode",
                "Windows appearance",
                &["light mode", "mode terang", "tema terang"],
                SpotlightSystemCommand::DarkMode(false),
            ),
        ];

        let mut commands = Vec::new();
        if let Some((site, url, words)) = parse_quick_search(trimmed) {
            commands.push(SpotlightResult {
                title: format!("Search {site} for \"{words}\""),
                subtitle: String::new(),
                badge: "Web",
                kind: SpotlightResultKind::WebSearch {
                    query: words.to_string(),
                    url: format!("{url}{}", url_encode_query(words)),
                },
            });
        }
        if let Some((seconds, label)) = parse_timer_command(trimmed) {
            commands.push(SpotlightResult {
                title: format!("Start a {} Timer", format_duration(seconds)),
                subtitle: label.clone().unwrap_or_default(),
                badge: "Timer",
                kind: SpotlightResultKind::Timer { seconds, label },
            });
        }
        if let Some(text) = parse_note_command(trimmed) {
            commands.push(SpotlightResult {
                title: format!("Add Note \"{}\"", clipboard_preview_title(text)),
                subtitle: "Quick Notes".to_string(),
                badge: "Note",
                kind: SpotlightResultKind::Note(text.to_string()),
            });
        }
        // Whole words only: "commute" is not about "mute".
        let q_words = format!(" {q_lower} ");
        let q_start = format!(" {q_lower}");
        for (title, subtitle, keywords, cmd) in SYSTEM_CMDS {
            if format!(" {}", title.to_lowercase()).contains(&q_start)
                || keywords.iter().any(|&k| {
                    format!(" {k}").contains(&q_start) || q_words.contains(&format!(" {k} "))
                })
            {
                commands.push(SpotlightResult {
                    title: title.to_string(),
                    subtitle: subtitle.to_string(),
                    badge: "Cmd",
                    kind: SpotlightResultKind::SystemCommand(cmd),
                });
            }
        }

        // 4b. Neux Settings search (e.g. "volume step", "prayer", "glass tint")
        let mut settings = Vec::new();
        for entry in match_settings_entries(trimmed, &self.settings_entries)
            .into_iter()
            .take(2)
        {
            settings.push(SpotlightResult {
                title: entry.title.clone(),
                subtitle: format!("Open Neux Settings → {}", entry.section),
                badge: "Setting",
                kind: SpotlightResultKind::Setting {
                    section: entry.section.clone(),
                },
            });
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
        let filter = parse_file_filter(&q_lower);
        let now = unix_now();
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
                Some((self.with_habit(score, item, now), item))
            })
            // "pdf report" asks for files, unless an app is really called that.
            .filter(|(score, _)| filter.is_none() || *score >= 500)
            .collect();
        app_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        // An app that is already open is switched to instead of started again.
        let best_title = app_matches.first().map(|(_, app)| app.title_lc());
        let open_window = best_title
            .and_then(|title| win_matches.iter().position(|(_, w)| w.belongs_to(&title)));
        if let Some(i) = open_window {
            win_matches[..=i].rotate_right(1);
        }
        let best_app = app_matches.first().map_or(0, |(score, _)| *score);
        let mut windows = win_matches.into_iter().take(2).map(|(_, w)| SpotlightResult {
            title: w.title.clone(),
            subtitle: w.app_name.clone(),
            badge: "Win",
            kind: SpotlightResultKind::Window { hwnd: w.hwnd },
        });
        let mut apps = Vec::new();
        if open_window.is_some() {
            apps.extend(windows.next());
        }
        apps.extend(app_matches.into_iter().take(3).map(|(_, item)| item.result()));
        apps.extend(windows);

        // The first result is the top hit: an app whose name contains the query beats commands
        // and settings, a loose letter match does not.
        let named_setting = settings
            .first()
            .is_some_and(|s: &SpotlightResult| s.title.to_lowercase().contains(&q_lower));
        let order = if best_app >= 500 {
            [apps, commands, settings]
        } else if named_setting {
            [commands, settings, apps]
        } else {
            [commands, apps, settings]
        };
        self.results.extend(order.into_iter().flatten());

        // 6. Recent + indexed files & folders (fast in-memory index + hybrid fallback results, fuzzy ranked)
        let mut file_matches: Vec<(i32, &SpotlightItem)> = Vec::new();
        let iter_files = self
            .recent_files
            .iter()
            .chain(self.indexed_files.iter())
            .chain(
                if self.fallback_query.eq_ignore_ascii_case(trimmed) {
                    self.fallback_files.as_slice()
                } else {
                    &[]
                }
                .iter(),
            );
        let name = filter.map_or(q_lower.as_str(), |(_, name)| name);
        for item in iter_files {
            if filter.is_some_and(|(exts, _)| !is_of_type(&item.path_lower, item.is_dir, exts)) {
                continue;
            }
            let score = fuzzy_match_score(name, &item.title_lower)
                .or_else(|| item.path_lower.contains(name).then_some(15));
            if let Some(score) = score {
                file_matches.push((self.with_habit(score, item, now), item));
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
            self.results.push(item.result());
        }

        // 6b. Non-explicit clipboard text matches (when user searches clipboard text directly)
        if !explicit_clip && !self.clipboard_items.is_empty() {
            let mut added_clips = 0usize;
            for entry in &self.clipboard_items {
                if added_clips >= 2 {
                    break;
                }
                if entry.to_lowercase().contains(&q_lower) {
                    self.results.push(SpotlightResult {
                        title: clipboard_preview_title(entry),
                        subtitle: "Copy from Clipboard History".to_string(),
                        badge: "Clip",
                        kind: SpotlightResultKind::Clipboard(entry.clone()),
                    });
                    added_clips += 1;
                }
            }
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

        // Group everything below the top hit, and keep the web search when the list is cut.
        self.results[1..].sort_by_key(|r| r.section().0);
        if self.results.len() > SPOTLIGHT_MAX_VISIBLE_ROWS {
            self.results.drain(SPOTLIGHT_MAX_VISIBLE_ROWS - 1..self.results.len() - 1);
        }
    }

    pub fn build_layout(&self) -> SpotlightLayout {
        let w = SPOTLIGHT_WIDTH;
        let row_w = w - PANEL_PAD * 2.0;
        let mut rows = Vec::new();
        let mut headers = Vec::new();
        let mut y = SPOTLIGHT_INPUT_HEIGHT + 1.0 + PANEL_PAD;
        let mut last = "";
        for (idx, res) in self.results.iter().take(SPOTLIGHT_MAX_VISIBLE_ROWS).enumerate() {
            let is_web = matches!(res.kind, SpotlightResultKind::WebSearch { .. });
            let title = if self.query.trim().is_empty() {
                if matches!(res.kind, SpotlightResultKind::App(_)) { "Suggestions" } else { "Recent" }
            } else if idx == 0 && (!is_web || self.results.len() > 1) {
                "Top Hit"
            } else {
                res.section().1
            };
            if title != last {
                headers.push((title, Rect::new(PANEL_PAD, y, row_w, HEADER_HEIGHT)));
                y += HEADER_HEIGHT;
                last = title;
            }
            rows.push((idx, Rect::new(PANEL_PAD, y, row_w, SPOTLIGHT_ROW_HEIGHT)));
            y += SPOTLIGHT_ROW_HEIGHT;
        }
        let h = if rows.is_empty() { SPOTLIGHT_INPUT_HEIGHT } else { y + PANEL_PAD };

        SpotlightLayout {
            bounds: Rect::new(0.0, 0.0, w, h),
            input_rect: Rect::new(0.0, 0.0, w, SPOTLIGHT_INPUT_HEIGHT),
            rows,
            headers,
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
            return self.activate(idx);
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
            PopupKey::Enter => self.activate(self.selected_index),
            PopupKey::CtrlEnter => self
                .results
                .get(self.selected_index)
                .and_then(SpotlightResult::file_location_path)
                .map(|p| PopupAction::OpenFileLocation(p.to_string()))
                .unwrap_or(PopupAction::None),
            PopupKey::Backspace => {
                if !self.delete_selection() {
                    let before = self.char_before();
                    self.query.replace_range(before..self.cursor, "");
                    self.cursor = before;
                }
                self.recompute_results();
                PopupAction::None
            }
            PopupKey::Delete => {
                if !self.delete_selection() {
                    self.query.replace_range(self.cursor..self.char_after(), "");
                }
                self.recompute_results();
                PopupAction::None
            }
            PopupKey::Left | PopupKey::Right | PopupKey::Home | PopupKey::End => {
                // From a selection, an arrow goes to its end on that side.
                let all = std::mem::take(&mut self.all_selected);
                self.cursor = match key {
                    PopupKey::Left if !all => self.char_before(),
                    PopupKey::Right if !all => self.char_after(),
                    PopupKey::Left | PopupKey::Home => 0,
                    _ => self.query.len(),
                };
                PopupAction::None
            }
            PopupKey::SelectAll => {
                self.all_selected = !self.query.is_empty();
                PopupAction::None
            }
            PopupKey::Tab => {
                if self.completion().is_some() {
                    self.set_query(self.results[0].title.clone());
                }
                PopupAction::None
            }
            PopupKey::Char(ch) if !ch.is_control() => {
                self.insert(ch.encode_utf8(&mut [0; 4]));
                PopupAction::None
            }
            _ => PopupAction::None,
        }
    }

    fn char_before(&self) -> usize {
        self.query[..self.cursor].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn char_after(&self) -> usize {
        self.cursor + self.query[self.cursor..].chars().next().map_or(0, char::len_utf8)
    }

    /// Rest of the top hit's name after what was typed.
    fn completion(&self) -> Option<String> {
        let top = self.results.first()?;
        let named = matches!(
            top.kind,
            SpotlightResultKind::App(_)
                | SpotlightResultKind::Window { .. }
                | SpotlightResultKind::File(_)
                | SpotlightResultKind::Folder(_)
                | SpotlightResultKind::Setting { .. }
                | SpotlightResultKind::SystemCommand(_)
        );
        if !named || self.all_selected || self.cursor < self.query.len() {
            return None;
        }
        let title = &top.title;
        let query = self.query.to_lowercase();
        if query.is_empty() || !title.to_lowercase().starts_with(&query) {
            return None;
        }
        Some(title.chars().skip(self.query.chars().count()).collect())
    }

    /// Caret, selection and completion around the typed text. Only the renderer can measure how
    /// wide the text before the caret is, and the whole of it.
    pub fn push_caret(
        &self,
        dl: &mut PopupDrawList,
        theme: &PopupTheme,
        [before, whole]: [f32; 2],
    ) {
        let end = SPOTLIGHT_WIDTH - 64.0;
        let x = (INPUT_TEXT_X + before).min(end);
        let y = (SPOTLIGHT_INPUT_HEIGHT - 24.0) * 0.5;
        if self.all_selected {
            let width = whole.min(end - INPUT_TEXT_X);
            dl.push_solid(Rect::new(INPUT_TEXT_X, y, width, 24.0), with_alpha(theme.accent, 0.35), 4.0);
            return;
        }
        dl.push_solid(Rect::new(x, y, 2.0, 24.0), theme.accent, 1.0);
        if let Some(rest) = self.completion().filter(|_| end - x > 24.0) {
            dl.push_text(TextDrawItem::new(
                Rect::new(x + 2.0, 0.0, end - x, SPOTLIGHT_INPUT_HEIGHT),
                rest,
                type_scale::LARGE,
                theme.text_muted,
                TextAlign::Left,
                TextWeight::Regular,
            ));
        }
    }

    fn push_result_icon(
        &self,
        dl: &mut PopupDrawList,
        res: &SpotlightResult,
        rect: Rect,
        color: [f32; 4],
    ) {
        let glyph = match &res.kind {
            SpotlightResultKind::App(path) => {
                dl.push_app_icon(rect, res.title.clone(), path.clone(), 7.0);
                return;
            }
            SpotlightResultKind::File(path) => {
                // Files of one type share an icon; shortcuts and programs carry their own.
                let ext = Path::new(path)
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let key = if matches!(ext.as_str(), "lnk" | "exe" | "ico" | "url") {
                    path.clone()
                } else {
                    format!("spotlight:ext:{ext}")
                };
                dl.push_app_icon(rect, key, path.clone(), 0.0);
                return;
            }
            SpotlightResultKind::Folder(path) => {
                dl.push_app_icon(rect, "spotlight:folder", path.clone(), 0.0);
                return;
            }
            SpotlightResultKind::Window { hwnd } => {
                let win = self.running_windows.iter().find(|w| w.hwnd == *hwnd);
                if let Some(w) = win.filter(|w| !w.exe_path.is_empty()) {
                    dl.push_app_icon(rect, w.exe_path.clone(), w.exe_path.clone(), 7.0);
                    return;
                }
                SfIconKind::Monitor
            }
            SpotlightResultKind::Clipboard(_) | SpotlightResultKind::Note(_) => SfIconKind::FileShelf,
            SpotlightResultKind::Timer { .. } => SfIconKind::Clock,
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::ToggleMute) => {
                SfIconKind::VolumeMuted
            }
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::DarkMode(on)) => {
                if *on { SfIconKind::PrayerMoon } else { SfIconKind::WeatherSun }
            }
            SpotlightResultKind::SystemCommand(_) | SpotlightResultKind::Setting { .. } => {
                SfIconKind::Settings
            }
            SpotlightResultKind::Math { .. }
            | SpotlightResultKind::Currency { .. }
            | SpotlightResultKind::UnitConversion { .. }
            | SpotlightResultKind::Url(_)
            | SpotlightResultKind::WebSearch { .. } => SfIconKind::Spotlight,
        };
        dl.push_solid(rect, with_alpha(color, 0.14), rect.width * 0.5);
        dl.push_icon(rect.inset(7.0, 7.0), glyph, color);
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
            theme.corner_radius,
        );

        // Magnifying glass glyph on left of search field
        dl.push_icon(
            Rect::new(20.0, (SPOTLIGHT_INPUT_HEIGHT - 22.0) * 0.5, 22.0, 22.0),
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
            Rect::new(
                INPUT_TEXT_X + if self.query.is_empty() { 5.0 } else { 0.0 },
                0.0,
                layout.bounds.width - 118.0,
                SPOTLIGHT_INPUT_HEIGHT,
            ),
            input_text,
            type_scale::LARGE,
            input_color,
            TextAlign::Left,
            TextWeight::Regular,
        ));

        if !layout.rows.is_empty() {
            // Hairline separator between search field and results
            dl.push_solid(
                Rect::new(20.0, SPOTLIGHT_INPUT_HEIGHT, layout.bounds.width - 40.0, 1.0),
                theme.divider_color,
                0.0,
            );
        }

        let entry_t = self.results_anim.clamp(0.0, 1.0);
        let entry_dy = (1.0 - entry_t) * 8.0;
        let entry_alpha = 0.45 + 0.55 * entry_t;

        // Draw gliding highlight pill behind the active row
        let active_idx = self.hovered_index.unwrap_or(self.selected_index);
        if let Some((_, first_rect)) = layout.rows.first() {
            let pill_y = if self.selection_anim_initialized {
                let min_y = first_rect.y;
                let max_y = layout.rows.last().map(|(_, r)| r.y).unwrap_or(min_y);
                self.selection_y_anim.clamp(min_y, max_y)
            } else {
                layout
                    .rows
                    .get(active_idx)
                    .map(|(_, r)| r.y)
                    .unwrap_or(first_rect.y)
            };
            let pill_rect = Rect::new(
                first_rect.x,
                pill_y + entry_dy,
                first_rect.width,
                first_rect.height,
            );
            dl.push_solid(
                pill_rect,
                with_alpha(theme.accent, entry_alpha),
                // Concentric with the panel corner.
                theme.corner_radius - PANEL_PAD,
            );
        }

        for &(title, rect) in &layout.headers {
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 12.0, rect.y + entry_dy, rect.width - 24.0, rect.height),
                title,
                type_scale::CAPTION,
                theme.text_muted,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
        }

        // Text on the accent-colored selection.
        let on_accent = if relative_luminance(theme.accent) > 0.4 {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        for &(idx, raw_rect) in &layout.rows {
            let rect = Rect::new(raw_rect.x, raw_rect.y + entry_dy, raw_rect.width, raw_rect.height);
            let Some(res) = self.results.get(idx) else {
                continue;
            };
            let (title_color, detail_color) = if idx == active_idx {
                (on_accent, with_alpha(on_accent, 0.85))
            } else {
                (theme.text_primary, theme.text_muted)
            };
            let icon_rect = Rect::new(rect.x + 10.0, rect.y + (rect.height - 28.0) * 0.5, 28.0, 28.0);
            self.push_result_icon(&mut dl, res, icon_rect, title_color);

            let detail = res.detail();
            let detail_w = if detail.is_empty() { 0.0 } else { 210.0 };
            let text_x = icon_rect.right() + 10.0;
            dl.push_text(TextDrawItem::new(
                Rect::new(text_x, rect.y, rect.right() - 20.0 - detail_w - text_x, rect.height),
                res.title.clone(),
                type_scale::LABEL,
                title_color,
                TextAlign::Left,
                TextWeight::Medium,
            ));
            if !detail.is_empty() {
                dl.push_text(TextDrawItem::new(
                    Rect::new(rect.right() - 14.0 - detail_w, rect.y, detail_w, rect.height),
                    detail,
                    type_scale::BODY,
                    detail_color,
                    TextAlign::Right,
                    TextWeight::Regular,
                ));
            }
        }

        // Icon of the active result at the end of the search field.
        if let Some(res) = self.results.get(active_idx) {
            let size = 30.0;
            let pad = (SPOTLIGHT_INPUT_HEIGHT - size) * 0.5;
            let rect = Rect::new(layout.bounds.width - pad - 4.0 - size, pad, size, size);
            self.push_result_icon(&mut dl, res, rect, theme.text_secondary);
        }

        dl
    }
}

const MAX_PASTE_CHARS: usize = 500;
const MAX_TIMER_LABEL_CHARS: usize = 40;

/// First word of a query and the rest, when there is a rest.
fn split_keyword(query: &str) -> Option<(String, &str)> {
    let (word, rest) = query.trim().split_once(char::is_whitespace)?;
    Some((word.to_lowercase(), rest.trim()))
}

/// `yt lagu` -> the site's name, its search URL, and what to look for.
fn parse_quick_search(query: &str) -> Option<(&'static str, &'static str, &str)> {
    let (word, rest) = split_keyword(query)?;
    let (site, url) = match word.as_str() {
        "yt" | "youtube" => ("YouTube", "https://www.youtube.com/results?search_query="),
        "gh" | "github" => ("GitHub", "https://github.com/search?q="),
        "maps" | "peta" => ("Google Maps", "https://www.google.com/maps/search/?api=1&query="),
        _ => return None,
    };
    Some((site, url, rest))
}

/// `pdf skripsi` -> the extensions to keep (none for folders) and the name to look for.
fn parse_file_filter(q_lower: &str) -> Option<(&'static [&'static str], &str)> {
    let (word, rest) = q_lower.trim().split_once(char::is_whitespace)?;
    let exts: &[&str] = match word {
        "pdf" => &["pdf"],
        "word" | "doc" | "docx" => &["doc", "docx", "odt", "rtf"],
        "excel" | "xls" | "xlsx" => &["xls", "xlsx", "csv", "ods"],
        "ppt" | "pptx" | "powerpoint" => &["ppt", "pptx", "odp"],
        "foto" | "gambar" | "photo" | "image" => {
            &["jpg", "jpeg", "png", "webp", "gif", "heic", "bmp", "svg"]
        }
        "video" => &["mp4", "mkv", "mov", "avi", "webm"],
        "musik" | "music" | "audio" => &["mp3", "wav", "flac", "m4a", "ogg"],
        "zip" | "arsip" => &["zip", "rar", "7z"],
        "folder" => &[],
        _ => return None,
    };
    Some((exts, rest.trim()))
}

fn is_of_type(path_lower: &str, is_dir: bool, exts: &[&str]) -> bool {
    if exts.is_empty() || is_dir {
        return is_dir && exts.is_empty();
    }
    path_lower.rsplit_once('.').is_some_and(|(_, ext)| exts.contains(&ext))
}

fn seconds_per(unit: &str) -> Option<u64> {
    match unit {
        "h" | "hr" | "hour" | "hours" | "j" | "jam" => Some(3600),
        "m" | "min" | "mins" | "minute" | "minutes" | "mnt" | "menit" => Some(60),
        "s" | "sec" | "secs" | "second" | "seconds" | "dtk" | "detik" => Some(1),
        _ => None,
    }
}

/// `timer 10 menit teh`, `timer 1h30m`, `timer 5` (minutes) -> seconds and label, up to a day.
fn parse_timer_command(query: &str) -> Option<(u64, Option<String>)> {
    let (_, rest) = split_keyword(query).filter(|(word, _)| word == "timer")?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let mut total = 0u64;
    let mut number = None;
    let mut used = 0;
    for word in &words {
        // One word of numbers and units, such as "10", "menit" or "1h30m".
        let lower = word.to_lowercase();
        let (mut left, mut sum, mut open) = (lower.as_str(), total, number);
        while !left.is_empty() {
            let digits = left.starts_with(|c: char| c.is_ascii_digit());
            let len = left.find(|c: char| c.is_ascii_digit() != digits).unwrap_or(left.len());
            let (run, after) = left.split_at(len);
            if digits && open.is_none() {
                open = run.parse::<u64>().ok();
            } else {
                match open.take().zip(seconds_per(run)) {
                    Some((n, secs)) => sum = sum.checked_add(n.checked_mul(secs)?)?,
                    None => break,
                }
            }
            left = after;
        }
        if !left.is_empty() {
            break;
        }
        (total, number) = (sum, open);
        used += 1;
    }
    let total = total.checked_add(number.unwrap_or(0).checked_mul(60)?)?;
    let label: String = words[used..].join(" ").chars().take(MAX_TIMER_LABEL_CHARS).collect();
    (1..=86_400).contains(&total).then(|| (total, Some(label).filter(|l| !l.is_empty())))
}

/// `catat beli kopi` -> `beli kopi`.
fn parse_note_command(query: &str) -> Option<&str> {
    let (word, rest) = split_keyword(query)?;
    matches!(word.as_str(), "catat" | "catatan" | "note").then_some(rest)
}

fn format_duration(seconds: u64) -> String {
    [(seconds / 3600, "Hour"), (seconds / 60 % 60, "Minute"), (seconds % 60, "Second")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect::<Vec<_>>()
        .join(" ")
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

/// Format a clipboard history item into a clean single-line preview title.
fn clipboard_preview_title(entry: &str) -> String {
    let single: String = entry
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if single.chars().count() > 64 {
        let truncated: String = single.chars().take(63).collect();
        format!("{truncated}…")
    } else {
        single
    }
}

/// Offline fallback currency rates relative to 1 USD.
fn currency_rate_per_usd(code: &str) -> Option<(&'static str, f64, bool)> {
    // Returns (canonical_code, units_per_1_usd, integer_display)
    match code {
        "usd" | "$" => Some(("USD", 1.0, false)),
        "idr" | "rp" => Some(("IDR", 16_200.0, true)),
        "eur" | "€" => Some(("EUR", 0.92, false)),
        "gbp" | "£" => Some(("GBP", 0.79, false)),
        "jpy" | "¥" => Some(("JPY", 154.0, true)),
        "sgd" => Some(("SGD", 1.34, false)),
        "myr" => Some(("MYR", 4.42, false)),
        "aud" => Some(("AUD", 1.53, false)),
        "cad" => Some(("CAD", 1.38, false)),
        "cny" | "rmb" => Some(("CNY", 7.24, false)),
        "krw" => Some(("KRW", 1_380.0, true)),
        "inr" => Some(("INR", 84.0, false)),
        "chf" => Some(("CHF", 0.88, false)),
        "hkd" => Some(("HKD", 7.78, false)),
        "thb" => Some(("THB", 34.5, false)),
        "php" => Some(("PHP", 58.0, false)),
        "vnd" => Some(("VND", 25_400.0, true)),
        "brl" => Some(("BRL", 5.80, false)),
        _ => None,
    }
}

/// Parse a numeric amount with optional `k` / `m` / `b` suffix and commas (e.g. `250k`, `1.5m`, `1,000`).
fn parse_scaled_amount(token: &str) -> Option<f64> {
    let cleaned = token.trim().replace(',', "");
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    let (num_str, mult) = if let Some(s) = lower.strip_suffix('k') {
        (s, 1_000.0)
    } else if let Some(s) = lower.strip_suffix('m') {
        (s, 1_000_000.0)
    } else if let Some(s) = lower.strip_suffix('b') {
        (s, 1_000_000_000.0)
    } else {
        (lower.as_str(), 1.0)
    };
    let val = num_str.parse::<f64>().ok()?;
    let scaled = val * mult;
    (scaled.is_finite() && scaled >= 0.0).then_some(scaled)
}

fn format_with_commas(int_val: i64) -> String {
    let neg = int_val < 0;
    let digits = int_val.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if neg {
        out.push('-');
    }
    out.chars().rev().collect()
}

/// Evaluate quick offline currency conversion queries such as:
/// - `100 usd to idr`
/// - `50 eur to usd`
/// - `250k idr to usd`
/// - `$100 in jpy`
///
/// Returns `(display_title, copy_value, subtitle)`.
pub fn evaluate_currency_conversion(input: &str) -> Option<(String, String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();

    // Supported shapes:
    // 4 tokens: [amount, from, "to"|"in", to]
    // 3 tokens: ["$100" or "100usd", "to"|"in", to]
    let (amount, from_code, to_code) = if tokens.len() == 4
        && (tokens[2] == "to" || tokens[2] == "in")
    {
        let amt = parse_scaled_amount(tokens[0])?;
        (amt, tokens[1], tokens[3])
    } else if tokens.len() == 3 && (tokens[1] == "to" || tokens[1] == "in") {
        let first = tokens[0];
        if let Some(rest) = first.strip_prefix('$') {
            (parse_scaled_amount(rest)?, "usd", tokens[2])
        } else if let Some(rest) = first.strip_prefix('€') {
            (parse_scaled_amount(rest)?, "eur", tokens[2])
        } else if let Some(rest) = first.strip_prefix('£') {
            (parse_scaled_amount(rest)?, "gbp", tokens[2])
        } else if let Some(rest) = first.strip_prefix('¥') {
            (parse_scaled_amount(rest)?, "jpy", tokens[2])
        } else {
            // Split trailing alphabetic currency code (e.g. "100usd")
            let split_idx = first
                .char_indices()
                .rfind(|(_, c)| c.is_ascii_digit() || *c == '.' || *c == ',')
                .map(|(i, c)| i + c.len_utf8())?;
            let (amt_part, cur_part) = first.split_at(split_idx);
            if cur_part.len() < 2 {
                return None;
            }
            (parse_scaled_amount(amt_part)?, cur_part, tokens[2])
        }
    } else {
        return None;
    };

    let (from_sym, from_rate, _) = currency_rate_per_usd(from_code)?;
    let (to_sym, to_rate, int_display) = currency_rate_per_usd(to_code)?;
    if from_sym == to_sym {
        return None;
    }

    let converted = (amount / from_rate) * to_rate;
    if !converted.is_finite() {
        return None;
    }

    let formatted_num = if int_display && converted >= 10.0 {
        format_with_commas(converted.round() as i64)
    } else {
        let rounded = (converted * 100.0).round() / 100.0;
        let int_part = rounded.trunc() as i64;
        let frac = ((rounded.fract().abs()) * 100.0).round() as u32;
        if frac == 0 {
            format_with_commas(int_part)
        } else {
            format!("{}.{:02}", format_with_commas(int_part), frac)
        }
    };

    let copy_value = format!("{formatted_num} {to_sym}");
    let display = format!("= {copy_value}");
    let subtitle = format!(
        "{} {from_sym} -> {to_sym} (offline rate • Enter to copy)",
        format_math_value(amount)
    );
    Some((display, copy_value, subtitle))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitKind {
    Length,
    Mass,
    Temperature,
    Data,
    Time,
}

#[derive(Clone, Copy)]
struct UnitDef {
    kind: UnitKind,
    factor: f64,
    symbol: &'static str,
}

fn is_unit_separator(token: &str) -> bool {
    matches!(token, "to" | "in" | "->" | "=" | "as")
}

fn parse_unit_number(token: &str) -> Option<f64> {
    let cleaned = token.trim().replace(',', "");
    if cleaned.is_empty() {
        return None;
    }
    if !cleaned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '+' | '-'))
    {
        return None;
    }
    let val = cleaned.parse::<f64>().ok()?;
    val.is_finite().then_some(val)
}

fn split_amount_unit(token: &str) -> Option<(f64, &str)> {
    let bytes = token.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut seen_digit = false;
    let mut seen_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            seen_digit = true;
            i += 1;
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
            i += 1;
        } else if b == b',' {
            i += 1;
        } else {
            break;
        }
    }
    if !seen_digit {
        return None;
    }
    let num_part = token[..i].replace(',', "");
    let val = num_part.parse::<f64>().ok()?;
    if !val.is_finite() {
        return None;
    }
    let unit = token[i..].trim();
    if unit.is_empty() {
        return None;
    }
    Some((val, unit))
}

fn lookup_unit(raw: &str) -> Option<UnitDef> {
    let lower = raw.trim().to_lowercase();
    let u = lower.trim_start_matches('°').trim_end_matches('.');
    let def = |kind, factor, symbol| Some(UnitDef { kind, factor, symbol });
    match u {
        // Length (base meter)
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => {
            def(UnitKind::Length, 0.001, "mm")
        }
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => {
            def(UnitKind::Length, 0.01, "cm")
        }
        "m" | "meter" | "meters" | "metre" | "metres" => def(UnitKind::Length, 1.0, "m"),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
            def(UnitKind::Length, 1000.0, "km")
        }
        "in" | "inch" | "inches" => def(UnitKind::Length, 0.0254, "in"),
        "ft" | "foot" | "feet" => def(UnitKind::Length, 0.3048, "ft"),
        "yd" | "yard" | "yards" => def(UnitKind::Length, 0.9144, "yd"),
        "mi" | "mile" | "miles" => def(UnitKind::Length, 1609.344, "mi"),
        // Mass (base gram)
        "mg" | "milligram" | "milligrams" => def(UnitKind::Mass, 0.001, "mg"),
        "g" | "gram" | "grams" => def(UnitKind::Mass, 1.0, "g"),
        "kg" | "kilogram" | "kilograms" => def(UnitKind::Mass, 1000.0, "kg"),
        "oz" | "ounce" | "ounces" => def(UnitKind::Mass, 28.349523125, "oz"),
        "lb" | "lbs" | "pound" | "pounds" => def(UnitKind::Mass, 453.59237, "lb"),
        // Temperature (offset handled in convert_units)
        "c" | "celsius" | "degc" => def(UnitKind::Temperature, 1.0, "°C"),
        "f" | "fahrenheit" | "degf" => def(UnitKind::Temperature, 1.0, "°F"),
        "k" | "kelvin" => def(UnitKind::Temperature, 1.0, "K"),
        // Data (1024-based)
        "b" | "byte" | "bytes" => def(UnitKind::Data, 1.0, "B"),
        "kb" | "kilobyte" | "kilobytes" | "kib" => def(UnitKind::Data, 1024.0, "KB"),
        "mb" | "megabyte" | "megabytes" | "mib" => {
            def(UnitKind::Data, 1024.0 * 1024.0, "MB")
        }
        "gb" | "gigabyte" | "gigabytes" | "gib" => {
            def(UnitKind::Data, 1024.0 * 1024.0 * 1024.0, "GB")
        }
        "tb" | "terabyte" | "terabytes" | "tib" => {
            def(UnitKind::Data, 1024.0 * 1024.0 * 1024.0 * 1024.0, "TB")
        }
        "pb" | "petabyte" | "petabytes" | "pib" => {
            def(UnitKind::Data, 1024.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0, "PB")
        }
        // Time (base second)
        "ms" | "millisecond" | "milliseconds" => def(UnitKind::Time, 0.001, "ms"),
        "s" | "sec" | "secs" | "second" | "seconds" => def(UnitKind::Time, 1.0, "s"),
        "min" | "mins" | "minute" | "minutes" => def(UnitKind::Time, 60.0, "min"),
        "h" | "hr" | "hrs" | "hour" | "hours" => def(UnitKind::Time, 3600.0, "h"),
        "d" | "day" | "days" => def(UnitKind::Time, 86400.0, "day"),
        "w" | "wk" | "week" | "weeks" => def(UnitKind::Time, 604800.0, "week"),
        _ => None,
    }
}

fn convert_units(amount: f64, from: UnitDef, to: UnitDef) -> Option<f64> {
    if from.kind != to.kind {
        return None;
    }
    let result = match from.kind {
        UnitKind::Temperature => {
            let celsius = match from.symbol {
                "°C" => amount,
                "°F" => (amount - 32.0) * 5.0 / 9.0,
                "K" => amount - 273.15,
                _ => return None,
            };
            match to.symbol {
                "°C" => celsius,
                "°F" => celsius * 9.0 / 5.0 + 32.0,
                "K" => celsius + 273.15,
                _ => return None,
            }
        }
        _ => amount * from.factor / to.factor,
    };
    result.is_finite().then_some(result)
}

fn format_scientific(val: f64, sig: usize) -> String {
    let s = format!("{:.*e}", sig.saturating_sub(1), val);
    if let Some((mant, exp)) = s.split_once('e') {
        let mant = mant.trim_end_matches('0').trim_end_matches('.');
        format!("{mant}e{exp}")
    } else {
        s
    }
}

fn format_unit_value(val: f64) -> String {
    if !val.is_finite() {
        return val.to_string();
    }
    let abs = val.abs();
    if abs == 0.0 {
        return "0".to_string();
    }
    let decimals: usize = if abs >= 0.01 {
        4
    } else if abs >= 0.0001 {
        6
    } else if abs >= 0.000001 {
        9
    } else {
        return format_scientific(val, 4);
    };
    let factor = 10f64.powi(decimals as i32);
    let rounded = (val * factor).round() / factor;
    if rounded == 0.0 {
        return format_scientific(val, 4);
    }
    let s = format!("{:.*}", decimals, rounded);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Evaluate natural unit conversion queries such as:
/// - `10 km to miles`, `5 ft in cm`, `2 m to in`
/// - `5 kg to lb`, `10 oz to g`, `2 lb in kg`
/// - `100 f to c`, `37 c to f`, `300 k to c`
/// - `2 gb to mb`, `500 mb to gb`, `1 tb to gb`
/// - `90 min to h`, `2 days to hours`, `3600 s to min`
///
/// Returns `(display_title, copy_value)`.
pub fn evaluate_unit_conversion(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let (amount, from_raw, to_raw) = if tokens.len() == 4 && is_unit_separator(tokens[2]) {
        let amt = parse_unit_number(tokens[0])?;
        (amt, tokens[1], tokens[3])
    } else if tokens.len() == 3 && is_unit_separator(tokens[1]) {
        let (amt, unit) = split_amount_unit(tokens[0])?;
        (amt, unit, tokens[2])
    } else {
        return None;
    };
    let from = lookup_unit(from_raw)?;
    let to = lookup_unit(to_raw)?;
    let converted = convert_units(amount, from, to)?;
    let copy_value = format!("{} {}", format_unit_value(converted), to.symbol);
    let display = format!("= {copy_value}");
    Some((display, copy_value))
}

/// Evaluate a pure arithmetic/scientific expression (`+`, `-`, `*`, `/`, `%`, `^`,
/// parentheses, `pi`, `e`, `sqrt`, `abs`, `sin`, `cos`, `tan`, `ln`, `log`, `floor`, `ceil`, `round`,
/// plus percentage-of queries like `15% of 200` and `200 + 15%`).
/// Returns `None` for plain words or single numbers without operators/functions.
pub fn evaluate_math_expression(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Natural percentage-of syntax: "15% of 200" or "12.5% of 250k"
    let lower = trimmed.to_lowercase();
    if let Some((lhs, rhs)) = lower.split_once(" of ") {
        let lhs_t = lhs.trim();
        if let Some(pct_str) = lhs_t.strip_suffix('%') {
            let pct = pct_str.trim().parse::<f64>().ok()?;
            let base = parse_scaled_amount(rhs.trim())
                .or_else(|| evaluate_math_expression(rhs.trim()))?;
            let res = (pct / 100.0) * base;
            return res.is_finite().then_some(res);
        }
    }

    // Trailing percentage adjustment: "200 + 15%" or "200 - 15%"
    if let Some(without_pct) = lower.strip_suffix('%') {
        let body = without_pct.trim();
        for op in ['+', '-'] {
            if let Some((lhs, rhs)) = body.rsplit_once(op) {
                if !lhs.trim().is_empty() && !rhs.trim().is_empty() {
                    if let (Some(base), Ok(pct)) = (
                        parse_scaled_amount(lhs.trim())
                            .or_else(|| evaluate_math_expression(lhs.trim())),
                        rhs.trim().parse::<f64>(),
                    ) {
                        let delta = base * (pct / 100.0);
                        let res = if op == '+' { base + delta } else { base - delta };
                        return res.is_finite().then_some(res);
                    }
                }
            }
        }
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

    // Pieces of the query (e.g. "vsc" -> "visual studio code", "lap26" -> "laporan_2026.pdf")
    let (query, name) = (query_lower.as_bytes(), candidate_lower.as_bytes());
    let mut rest = name.iter();
    if !query.iter().all(|q| rest.any(|c| c == q)) {
        return None;
    }
    match_pieces(query, name, 0, &mut 400).map(|score| (120 + score).min(450))
}

/// Match `query` as pieces of `name` in order, from byte `from` on. A piece starts at a word; after
/// the first one it may also start inside a word when it is at least two letters long. Loose
/// letters would match nearly any long name. `steps` bounds the work.
fn match_pieces(query: &[u8], name: &[u8], from: usize, steps: &mut u32) -> Option<i32> {
    for at in from..name.len() {
        if name[at] != query[0] {
            continue;
        }
        *steps = steps.checked_sub(1)?;
        let len = query.iter().zip(&name[at..]).take_while(|(q, c)| q == c).count();
        let word_start = at == 0 || (name[at - 1].is_ascii() && !name[at - 1].is_ascii_alphanumeric());
        if !word_start && (from == 0 || len < 2) {
            continue;
        }
        let score = if word_start { 45 } else { 0 } + 30 * (len as i32 - 1)
            - if from == 0 { (at as i32).min(60) } else { 0 };
        if len == query.len() {
            return Some(score);
        }
        if let Some(more) = match_pieces(&query[len..], name, at + len, steps) {
            return Some(score + more);
        }
    }
    None
}

fn settings_entry_score(query_lower: &str, entry: &DockLiveSettingsEntry) -> Option<i32> {
    let q = query_lower.trim();
    if q.is_empty() {
        return None;
    }
    let title_lower = entry.title.to_lowercase();
    let mut haystack = String::with_capacity(title_lower.len() + 64);
    haystack.push_str(&title_lower);
    haystack.push(' ');
    haystack.push_str(&entry.section.to_lowercase());
    for keyword in &entry.keywords {
        haystack.push(' ');
        haystack.push_str(&keyword.to_lowercase());
    }

    let mut best: Option<i32> = None;
    if let Some(score) = fuzzy_match_score(q, &title_lower) {
        best = Some(score + 200);
    }
    if let Some(score) = fuzzy_match_score(q, &haystack) {
        best = Some(best.map_or(score, |b| b.max(score)));
    }

    let words: Vec<&str> = q.split_whitespace().collect();
    if words.len() > 1 {
        let mut total = 0i32;
        let mut all = true;
        for word in &words {
            let score = fuzzy_match_score(word, &title_lower)
                .map(|s| s + 120)
                .or_else(|| fuzzy_match_score(word, &haystack));
            match score {
                Some(s) => total += s,
                None => {
                    all = false;
                    break;
                }
            }
        }
        if all {
            let avg = total / words.len() as i32;
            best = Some(best.map_or(avg, |b| b.max(avg)));
        }
    }
    best
}

/// Rank Settings entries for a Spotlight query, best match first.
pub fn match_settings_entries<'a>(
    query: &str,
    entries: &'a [DockLiveSettingsEntry],
) -> Vec<&'a DockLiveSettingsEntry> {
    let q_lower = query.trim().to_lowercase();
    if q_lower.chars().count() < 2 {
        return Vec::new();
    }
    let mut matches: Vec<(i32, &DockLiveSettingsEntry)> = entries
        .iter()
        .filter_map(|entry| settings_entry_score(&q_lower, entry).map(|score| (score, entry)))
        .collect();
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    matches.into_iter().map(|(_, entry)| entry).collect()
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
    let filter = parse_file_filter(&q_lower);
    let name_lower = filter.map_or(q_lower.as_str(), |(_, name)| name);
    if name_lower.len() < 3 {
        return Vec::new();
    }
    let wanted = |lower: &str, is_dir: bool| {
        filter.is_none_or(|(exts, _)| is_of_type(lower, is_dir, exts))
            && fuzzy_match_score(name_lower, lower).is_some()
    };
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
                if wanted(&lower, true) {
                    out.push(SpotlightItem::folder(name, path.to_string_lossy().to_string()));
                }
                if depth < 3 {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() {
                let lower = name.to_lowercase();
                if wanted(&lower, false) {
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

    #[test]
    fn results_are_grouped_under_a_top_hit() {
        let mut sp = SpotlightState::default();
        sp.settings_entries = sample_settings_entries();
        for name in ["Glass Editor", "Notes"] {
            sp.indexed_apps.push(SpotlightItem::app(name, format!("C:\\{name}.lnk")));
        }
        for i in 0..12 {
            sp.indexed_files.push(SpotlightItem::file(format!("glass{i}.txt"), format!("D:\\a\\glass{i}.txt")));
            sp.indexed_files.push(SpotlightItem::folder(format!("glass{i}"), format!("D:\\a\\glass{i}")));
        }
        sp.set_query("glass");
        // The app beats the "Glass tint" setting, and the web search survives the cut.
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::App(_)));
        assert_eq!(sp.results.len(), SPOTLIGHT_MAX_VISIBLE_ROWS);
        assert!(matches!(sp.results.last().unwrap().kind, SpotlightResultKind::WebSearch { .. }));
        assert_eq!(sp.completion().as_deref(), Some(" Editor"));

        // Every heading appears once, and rows never overlap one.
        let layout = sp.build_layout();
        let mut titles: Vec<_> = layout.headers.iter().map(|h| h.0).collect();
        assert_eq!(titles[0], "Top Hit");
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), layout.headers.len());
        for (_, h) in &layout.headers {
            assert_eq!(layout.hit_test(h.center_x(), h.center_y()), None);
        }

        // Open already: switch to its window.
        sp.running_windows.push(SpotlightRunningWindow::new(7, "a.txt - Glass Editor", "Editor"));
        sp.set_query("glass");
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::Window { hwnd: 7 }));
    }

    #[test]
    fn spotlight_clipboard_recent_files_currency_math_and_recycle_bin() {
        // Enhanced math: sqrt(144), 15% of 200, 200 + 15%
        assert_eq!(evaluate_math_expression("sqrt(144)"), Some(12.0));
        assert_eq!(evaluate_math_expression("15% of 200"), Some(30.0));
        assert_eq!(evaluate_math_expression("200 + 15%"), Some(230.0));
        assert_eq!(evaluate_math_expression("200 - 10%"), Some(180.0));

        // Currency conversions
        let (disp_idr, copy_idr, _) =
            evaluate_currency_conversion("100 usd to idr").expect("100 usd to idr");
        assert_eq!(disp_idr, "= 1,620,000 IDR");
        assert_eq!(copy_idr, "1,620,000 IDR");

        let (disp_usd, _, _) =
            evaluate_currency_conversion("50 eur to usd").expect("50 eur to usd");
        assert!(disp_usd.ends_with("USD"));

        let (disp_k, _, _) =
            evaluate_currency_conversion("250k idr to usd").expect("250k idr to usd");
        assert!(disp_k.ends_with("USD"));

        // An empty query suggests recent files, which are also searchable
        let mut sp = SpotlightState::default();
        sp.recent_files.push(SpotlightItem::file(
            "Quarterly_Report.pdf",
            "C:\\Users\\Demo\\Documents\\Quarterly_Report.pdf",
        ));
        sp.clipboard_items.push("cargo test --workspace".to_string());
        sp.clipboard_items.push("https://neuxora.dev".to_string());

        sp.reset_transient();
        assert_eq!(sp.results.len(), 1);
        assert_eq!(sp.build_layout().headers[0].0, "Recent");
        sp.set_query("quarterly");
        assert_eq!(sp.results[0].title, "Quarterly_Report.pdf");

        // Clipboard search with "clip" prefix + Enter copies to clipboard
        sp.set_query("clip cargo");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Clipboard(ref s) if s == "cargo test --workspace"
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::CopyToClipboard("cargo test --workspace".to_string())
        );

        // Currency query in Spotlight
        sp.set_query("100 usd to idr");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Currency { ref formatted, .. } if formatted == "1,620,000 IDR"
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::CopyToClipboard("1,620,000 IDR".to_string())
        );

        // Empty Recycle Bin system command
        sp.set_query("empty recycle bin");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::EmptyRecycleBin)
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::EmptyRecycleBin
        );

        // Also matches "trash" keyword
        sp.set_query("trash");
        assert!(sp.results.iter().any(|r| matches!(
            r.kind,
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::EmptyRecycleBin)
        )));
    }

    #[test]
    fn a_browser_tab_about_an_app_is_not_its_window() {
        let mut sp = SpotlightState::default();
        sp.indexed_apps.push(SpotlightItem::app("Claude", "C:\\Claude.lnk"));
        sp.running_windows.push(SpotlightRunningWindow::new(1, "claude - Google Search - Brave", "Brave"));
        sp.set_query("claude");
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::App(_)));

        sp.running_windows.push(SpotlightRunningWindow::new(2, "New chat", "Claude"));
        sp.set_query("claude");
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::Window { hwnd: 2 }));

        // Scattered letters are no match, and a long name does not take forever.
        assert!(fuzzy_match_score("claude", "exploring_the_cell_and_a_blue_shade.pdf").is_none());
        assert!(fuzzy_match_score(&format!("{}cc", "ab".repeat(20)), &format!("{}xcxc", "ab_".repeat(80))).is_none());
        assert!(fuzzy_match_score("é", "résumé").is_some());
    }

    #[test]
    fn the_query_is_edited_at_the_caret() {
        let mut sp = SpotlightState::default();
        sp.indexed_apps.push(SpotlightItem::app("Claude", "C:\\Claude.lnk"));
        for c in "clé".chars() {
            sp.handle_key(PopupKey::Char(c));
        }
        sp.handle_key(PopupKey::Backspace);
        // Tab takes the completion.
        assert_eq!(sp.completion().as_deref(), Some("aude"));
        sp.handle_key(PopupKey::Tab);
        assert_eq!((sp.query.as_str(), sp.cursor), ("Claude", 6));

        sp.handle_key(PopupKey::Home);
        sp.handle_key(PopupKey::Delete);
        sp.handle_key(PopupKey::Char('é'));
        sp.handle_key(PopupKey::Right);
        sp.handle_key(PopupKey::Left);
        sp.handle_key(PopupKey::Left);
        assert_eq!((sp.query.as_str(), sp.cursor), ("élaude", 0));
        sp.handle_key(PopupKey::Backspace);
        assert_eq!(sp.query, "élaude");

        sp.handle_key(PopupKey::SelectAll);
        sp.paste("two\r\n lines ");
        assert_eq!((sp.query.as_str(), sp.cursor), ("two lines", 9));
        sp.handle_key(PopupKey::SelectAll);
        sp.handle_key(PopupKey::Backspace);
        assert_eq!((sp.query.as_str(), sp.all_selected), ("", false));
    }

    #[test]
    fn what_is_opened_often_ranks_higher_and_is_suggested() {
        let mut sp = SpotlightState::default();
        for name in ["Paint", "Photoshop"] {
            sp.indexed_apps.push(SpotlightItem::app(name, format!("C:\\{name}.lnk")));
        }
        sp.reset_transient();
        assert!(sp.results.is_empty());
        sp.set_query("p");
        assert_eq!(sp.results[0].title, "Paint");

        sp.set_query("photoshop");
        sp.handle_key(PopupKey::Enter);
        let saved = sp.take_usage_json().unwrap();
        assert!(sp.take_usage_json().is_none());

        let mut next = SpotlightState { indexed_apps: sp.indexed_apps.clone(), ..Default::default() };
        next.load_usage(&saved);
        next.set_query("p");
        assert_eq!(next.results[0].title, "Photoshop");
        next.reset_transient();
        assert_eq!(next.results.len(), 1);
        assert_eq!(next.build_layout().headers[0].0, "Suggestions");
        next.running_windows.push(SpotlightRunningWindow::new(5, "Untitled", "Photoshop"));
        assert_eq!(next.handle_key(PopupKey::Enter), PopupAction::FocusWindow(5));
        next.load_usage("not json");
        assert!(next.usage.is_empty());
    }

    #[test]
    fn quick_searches_file_filters_and_neux_commands() {
        let mut sp = SpotlightState::default();
        sp.set_query("yt lagu Baru");
        assert_eq!(
            sp.results[0].to_action(),
            PopupAction::OpenUrl("https://www.youtube.com/results?search_query=lagu+Baru".into())
        );
        assert_eq!(sp.build_layout().headers[0].0, "Top Hit");

        for path in ["skripsi.pdf", "skripsi.docx"] {
            sp.indexed_files.push(SpotlightItem::file(path, format!("D:\\{path}")));
        }
        sp.indexed_files.push(SpotlightItem::folder("skripsi", "D:\\skripsi"));
        let files = |sp: &mut SpotlightState, q: &str| {
            sp.set_query(q);
            let found = sp.results.iter().filter(|r| r.file_location_path().is_some());
            found.map(|r| r.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(files(&mut sp, "pdf skripsi"), ["skripsi.pdf"]);
        assert_eq!(files(&mut sp, "folder skripsi"), ["skripsi"]);
        assert_eq!(files(&mut sp, "skripsi").len(), 3);

        for (query, seconds, label) in [
            ("timer 10 menit", 600, None),
            ("Timer 1h30m", 5400, None),
            ("timer 1 jam 5 menit Masak Nasi", 3900, Some("Masak Nasi")),
            ("timer 5 teh", 300, Some("teh")),
        ] {
            assert_eq!(parse_timer_command(query), Some((seconds, label.map(String::from))), "{query}");
        }
        for query in ["timer", "timer 0", "timer teh", "timer 25 jam", "timer 99999999999999999999 jam"] {
            assert_eq!(parse_timer_command(query), None, "{query}");
        }
        assert_eq!(format_duration(3900), "1 Hour 5 Minute");

        for (query, action) in [
            ("catat Beli kopi", PopupAction::AddNote("Beli kopi".into())),
            ("mute", PopupAction::ToggleMasterMute),
            ("mode gelap", PopupAction::SetDarkMode(true)),
            ("light mode", PopupAction::SetDarkMode(false)),
        ] {
            sp.set_query(query);
            assert_eq!(sp.handle_key(PopupKey::Enter), action, "{query}");
        }
        sp.set_query("commute");
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::WebSearch { .. }));
    }

    #[test]
    fn spotlight_step_anim_glides_selection_and_converges_to_settled() {
        let mut sp = SpotlightState::default();
        sp.indexed_apps
            .push(SpotlightItem::app("Alpha App", "C:\\Alpha.exe"));
        sp.indexed_apps
            .push(SpotlightItem::app("Alpha Two", "C:\\Alpha2.exe"));
        sp.indexed_apps
            .push(SpotlightItem::app("Alpha Three", "C:\\Alpha3.exe"));

        sp.set_query("alpha");
        assert_eq!(sp.results_anim, 0.0);
        assert!(sp.step_anim(0.016));
        for _ in 0..120 {
            if !sp.step_anim(0.016) {
                break;
            }
        }
        assert!(!sp.step_anim(0.016));
        assert!((sp.results_anim - 1.0).abs() < 0.01);
        let y0 = sp.selection_y_anim;

        // Press Down twice -> selection_y_anim glides smoothly downward and settles
        sp.handle_key(PopupKey::Down);
        sp.handle_key(PopupKey::Down);
        assert!(sp.step_anim(0.016));
        assert!(sp.selection_y_anim > y0);
        for _ in 0..120 {
            if !sp.step_anim(0.016) {
                break;
            }
        }
        assert!(!sp.step_anim(0.016));
        let layout = sp.build_layout();
        assert!((sp.selection_y_anim - layout.rows[2].1.y).abs() < 0.5);
    }

    #[test]
    fn unit_conversion_handles_length_mass_temperature_data_and_time() {
        let conv = |q: &str| evaluate_unit_conversion(q).map(|(_, copy)| copy);

        // Length
        assert_eq!(conv("10 km to miles").as_deref(), Some("6.2137 mi"));
        assert_eq!(conv("5 ft in cm").as_deref(), Some("152.4 cm"));
        assert_eq!(conv("2 m to in").as_deref(), Some("78.7402 in"));
        assert_eq!(conv("1 mi to km").as_deref(), Some("1.6093 km"));
        assert_eq!(conv("100 yd to m").as_deref(), Some("91.44 m"));
        assert_eq!(conv("10km to miles").as_deref(), Some("6.2137 mi"));

        // Mass
        assert_eq!(conv("5 kg to lb").as_deref(), Some("11.0231 lb"));
        assert_eq!(conv("10 oz to g").as_deref(), Some("283.4952 g"));
        assert_eq!(conv("2 lb in kg").as_deref(), Some("0.9072 kg"));

        // Temperature (offset-aware)
        assert_eq!(conv("100 f to c").as_deref(), Some("37.7778 °C"));
        assert_eq!(conv("37 c to f").as_deref(), Some("98.6 °F"));
        assert_eq!(conv("300 k to c").as_deref(), Some("26.85 °C"));
        assert_eq!(conv("-40 c to f").as_deref(), Some("-40 °F"));
        assert_eq!(conv("100f to c").as_deref(), Some("37.7778 °C"));

        // Data (1024-based)
        assert_eq!(conv("2 gb to mb").as_deref(), Some("2048 MB"));
        assert_eq!(conv("500 mb to gb").as_deref(), Some("0.4883 GB"));
        assert_eq!(conv("1 tb to gb").as_deref(), Some("1024 GB"));

        // Time
        assert_eq!(conv("90 min to h").as_deref(), Some("1.5 h"));
        assert_eq!(conv("2 days to hours").as_deref(), Some("48 h"));
        assert_eq!(conv("3600 s to min").as_deref(), Some("60 min"));

        let (display, copy) = evaluate_unit_conversion("10 km to miles").unwrap();
        assert_eq!(display, "= 6.2137 mi");
        assert_eq!(copy, "6.2137 mi");
    }

    #[test]
    fn unit_conversion_rejects_unknown_units_and_invalid_numbers() {
        assert_eq!(evaluate_unit_conversion(""), None);
        assert_eq!(evaluate_unit_conversion("10 km to bananas"), None);
        assert_eq!(evaluate_unit_conversion("abc km to m"), None);
        assert_eq!(evaluate_unit_conversion("10 km to kg"), None);
        assert_eq!(evaluate_unit_conversion("10 km"), None);
        assert_eq!(evaluate_unit_conversion("10 to 20"), None);
        assert_eq!(evaluate_unit_conversion("10 km to"), None);
        assert_eq!(evaluate_unit_conversion("100 usd to idr"), None);
        assert_eq!(evaluate_unit_conversion("12 * 8"), None);
        assert_eq!(evaluate_unit_conversion("sqrt(144)"), None);
    }

    fn sample_settings_entries() -> Vec<DockLiveSettingsEntry> {
        vec![
            DockLiveSettingsEntry {
                title: "Volume key step".into(),
                section: "Notch".into(),
                keywords: vec![
                    "Notch".into(),
                    "HUD & POPUPS".into(),
                    "/hud/volumeStep".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Prayer times".into(),
                section: "Widgets".into(),
                keywords: vec!["Widgets".into(), "PRAYER".into(), "/prayer/enabled".into()],
            },
            DockLiveSettingsEntry {
                title: "Check for updates automatically".into(),
                section: "About".into(),
                keywords: vec!["About".into(), "UPDATES".into(), "/updates/autoCheck".into()],
            },
            DockLiveSettingsEntry {
                title: "Auto-install updates on startup".into(),
                section: "About".into(),
                keywords: vec![
                    "About".into(),
                    "UPDATES".into(),
                    "/updates/autoInstall".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Bar size preset".into(),
                section: "Dock".into(),
                keywords: vec![
                    "Dock".into(),
                    "POSITION & AUTO-HIDE".into(),
                    "/dock/bar_size".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Photo / GIF Dock size".into(),
                section: "Dock".into(),
                keywords: vec![
                    "Dock".into(),
                    "DOCK WIDGETS".into(),
                    "/dock/widgets/photo_gif_aspect".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Glass tint".into(),
                section: "Notch".into(),
                keywords: vec![
                    "Notch".into(),
                    "SHAPE & LIQUID GLASS".into(),
                    "/appearance/glassTint".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Translate from".into(),
                section: "Widgets".into(),
                keywords: vec![
                    "Widgets".into(),
                    "ASK NEUX".into(),
                    "/askXarr/translateFrom".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Translate to".into(),
                section: "Widgets".into(),
                keywords: vec![
                    "Widgets".into(),
                    "ASK NEUX".into(),
                    "/askXarr/translateTo".into(),
                ],
            },
            DockLiveSettingsEntry {
                title: "Export settings (.json)".into(),
                section: "General".into(),
                keywords: vec!["General".into(), "BACKUP & RESTORE".into()],
            },
        ]
    }

    #[test]
    fn settings_search_matches_queries_and_enter_opens_section() {
        let entries = sample_settings_entries();
        let first = |q: &str| {
            match_settings_entries(q, &entries)
                .into_iter()
                .next()
                .map(|e| (e.title.as_str(), e.section.as_str()))
        };

        assert_eq!(first("volume step"), Some(("Volume key step", "Notch")));
        assert_eq!(first("prayer"), Some(("Prayer times", "Widgets")));
        assert_eq!(first("glass tint"), Some(("Glass tint", "Notch")));

        let translate = match_settings_entries("translate", &entries);
        assert!(translate
            .iter()
            .any(|e| e.title == "Translate from" && e.section == "Widgets"));
        assert!(translate
            .iter()
            .any(|e| e.title == "Translate to" && e.section == "Widgets"));

        let auto_update = match_settings_entries("auto update", &entries);
        assert!(auto_update
            .iter()
            .any(|e| e.title == "Check for updates automatically" && e.section == "About"));
        assert!(auto_update
            .iter()
            .any(|e| e.title == "Auto-install updates on startup" && e.section == "About"));

        let dock_size = match_settings_entries("dock size", &entries);
        assert!(dock_size
            .iter()
            .any(|e| e.title == "Photo / GIF Dock size" && e.section == "Dock"));
        assert!(dock_size
            .iter()
            .any(|e| e.title == "Bar size preset" && e.section == "Dock"));

        assert!(match_settings_entries("zzzzzz", &entries).is_empty());
        assert!(match_settings_entries("a", &entries).is_empty());
    }

    #[test]
    fn spotlight_unit_conversion_and_settings_search_actions() {
        let mut sp = SpotlightState::default();
        sp.settings_entries = sample_settings_entries();

        sp.set_query("10 km to miles");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::UnitConversion { ref formatted, .. } if formatted == "6.2137 mi"
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::CopyToClipboard("6.2137 mi".to_string())
        );

        // Existing currency and math parsing remain intact.
        sp.set_query("100 usd to idr");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Currency { .. }
        ));
        assert!(!sp
            .results
            .iter()
            .any(|r| matches!(r.kind, SpotlightResultKind::UnitConversion { .. })));

        sp.set_query("12 * 8");
        assert!(matches!(sp.results[0].kind, SpotlightResultKind::Math { .. }));

        // Settings search result opens the matching section on Enter.
        sp.set_query("volume step");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::Setting { ref section } if section == "Notch"
        ));
        assert_eq!(
            sp.handle_key(PopupKey::Enter),
            PopupAction::OpenSettingsAt {
                section: "Notch".to_string()
            }
        );

        // System command "Neux Settings" still ranks first for the "settings" query.
        sp.set_query("settings");
        assert!(matches!(
            sp.results[0].kind,
            SpotlightResultKind::SystemCommand(SpotlightSystemCommand::Settings)
        ));
        assert!(sp.results.iter().any(|r| matches!(
            r.kind,
            SpotlightResultKind::Setting { ref section } if section == "General"
        )));
    }
}
