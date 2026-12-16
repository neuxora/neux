//! macOS Spotlight Search popup panel.
//!
//! Features:
//! - 440px wide Liquid Glass search palette
//! - Live filtering across indexed apps, files, URLs, built-in math evaluator,
//!   system commands (`Settings`, `Lock`, `Sleep`, `Restart`, `Shutdown`), and web fallback
//! - Keyboard `Up` / `Down` / `Enter` / `Esc` navigation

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

/// Indexed app or file record searchable by Spotlight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotlightItem {
    pub title: String,
    pub subtitle: String,
    pub path: String,
    pub is_file: bool,
}

impl SpotlightItem {
    pub fn app(title: impl Into<String>, path: impl Into<String>) -> Self {
        let p = path.into();
        Self {
            title: title.into(),
            subtitle: "Application".to_string(),
            path: p,
            is_file: false,
        }
    }

    pub fn file(title: impl Into<String>, path: impl Into<String>) -> Self {
        let p = path.into();
        Self {
            title: title.into(),
            subtitle: p.clone(),
            path: p,
            is_file: true,
        }
    }
}

/// Category of a live Spotlight search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotlightResultKind {
    Math { expression: String, formatted: String },
    SystemCommand(SpotlightSystemCommand),
    Url(String),
    App(String),
    File(String),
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
            SpotlightResultKind::App(path) => PopupAction::LaunchApp {
                path: path.clone(),
                args: None,
            },
            SpotlightResultKind::File(path) => PopupAction::OpenPath(path.clone()),
            SpotlightResultKind::WebSearch { url, .. } => PopupAction::OpenUrl(url.clone()),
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
        self.results.clear();
        self.selected_index = 0;
        self.hovered_index = None;
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.recompute_results();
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

        // 4. Indexed apps (prefix matches prioritized)
        let mut app_matches: Vec<(u8, &SpotlightItem)> = self
            .indexed_apps
            .iter()
            .filter_map(|item| {
                let lower = item.title.to_lowercase();
                if lower.starts_with(&q_lower) {
                    Some((0, item))
                } else if lower.contains(&q_lower) {
                    Some((1, item))
                } else {
                    None
                }
            })
            .collect();
        app_matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)));
        for (_, item) in app_matches.into_iter().take(4) {
            self.results.push(SpotlightResult {
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                badge: "App",
                kind: SpotlightResultKind::App(item.path.clone()),
            });
        }

        // 5. Indexed files
        for item in self
            .indexed_files
            .iter()
            .filter(|f| {
                f.title.to_lowercase().contains(&q_lower)
                    || f.path.to_lowercase().contains(&q_lower)
            })
            .take(3)
        {
            self.results.push(SpotlightResult {
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                badge: "File",
                kind: SpotlightResultKind::File(item.path.clone()),
            });
        }

        // 6. Web search fallback (always available for non-empty query)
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
                    SpotlightResultKind::File(_) => {
                        dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::FileShelf, glyph_color);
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
                    SpotlightResultKind::App(_) => "Application",
                    SpotlightResultKind::File(_) => "Document",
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
}
