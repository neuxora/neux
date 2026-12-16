//! macOS Tahoe / Lucent-Obsidian Launchpad & Start Menu popup panel.
//!
//! Layout (`600x540`, `18px` outer padding):
//! - Clean `42px` Search pill at top with `SfIconKind::Search` icon
//! - Section header with `Pinned` / `All Apps` segmented pill toggle on the right
//! - Spacious 6x3 Pinned grid (`88x86` cells, `42px` app icon centered above `11px` label)
//!   OR scrollable A-Z All Apps list filling the viewport
//! - Clean `52px` bottom bar: Settings pill on left, crisp Lock / Sleep / Restart / Shut Down
//!   pills on right (with 2-click confirmation highlight for Restart / Shut Down)
//! - Recursive Start Menu `.lnk` indexer

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sf_icons::SfIconKind;

use super::{
    PopupAction, PopupDrawList, PopupKey, PopupTheme, PowerAction, Rect, TextAlign, TextDrawItem,
    TextWeight,
};

pub const LAUNCHPAD_WIDTH: f32 = 600.0;
pub const LAUNCHPAD_HEIGHT: f32 = 540.0;
pub const SEARCH_BOX_HEIGHT: f32 = 42.0;
pub const PINNED_COLS: usize = 6;
pub const PINNED_ROWS: usize = 3;
pub const PINNED_MAX_ITEMS: usize = PINNED_COLS * PINNED_ROWS;
pub const PINNED_CELL_WIDTH: f32 = 88.0;
pub const PINNED_CELL_HEIGHT: f32 = 86.0;
pub const PINNED_ICON_SIZE: f32 = 42.0;
pub const ALL_APPS_ROW_HEIGHT: f32 = 40.0;
pub const BOTTOM_BAR_HEIGHT: f32 = 52.0;

const PANEL_PAD: f32 = 18.0;

/// Active view mode inside Launchpad (toggled via the header segmented pill).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchpadViewMode {
    #[default]
    Pinned,
    AllApps,
}

/// Metadata for an application entry in Launchpad (pinned or Start Menu indexed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadApp {
    pub name: String,
    pub path: String,
    pub category: String,
    pub icon_key: Option<String>,
}

impl LaunchpadApp {
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            path: path.into(),
            category: "Apps".to_string(),
            icon_key: None,
        }
    }
}

/// Interactive hit target inside the Launchpad layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchpadHitTarget {
    SearchBox,
    TogglePinned,
    ToggleAllApps,
    PinnedApp(usize),
    AllAppRow(usize),
    SettingsButton,
    PowerButton(PowerAction),
}

/// Pure computed geometry for every interactive element in Launchpad.
#[derive(Debug, Clone)]
pub struct LaunchpadLayout {
    pub bounds: Rect,
    pub search_box: Rect,
    pub section_header: Rect,
    pub segment_track: Rect,
    pub segment_pinned: Rect,
    pub segment_all_apps: Rect,
    pub active_view: LaunchpadViewMode,
    pub pinned_cells: Vec<(usize, Rect, Rect)>, // (index, cell_rect, icon_rect)
    pub all_apps_viewport: Rect,
    pub all_apps_rows: Vec<(usize, Rect)>, // (filtered_index, row_rect)
    pub max_scroll: f32,
    pub bottom_bar: Rect,
    pub settings_button: Rect,
    pub power_buttons: Vec<(PowerAction, Rect)>,
}

impl LaunchpadLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<LaunchpadHitTarget> {
        if self.search_box.contains(x, y) {
            return Some(LaunchpadHitTarget::SearchBox);
        }
        if self.segment_pinned.contains(x, y) {
            return Some(LaunchpadHitTarget::TogglePinned);
        }
        if self.segment_all_apps.contains(x, y) {
            return Some(LaunchpadHitTarget::ToggleAllApps);
        }
        match self.active_view {
            LaunchpadViewMode::Pinned => {
                for &(idx, cell, _) in &self.pinned_cells {
                    if cell.contains(x, y) {
                        return Some(LaunchpadHitTarget::PinnedApp(idx));
                    }
                }
            }
            LaunchpadViewMode::AllApps => {
                if self.all_apps_viewport.contains(x, y) {
                    for &(idx, row) in &self.all_apps_rows {
                        if row.contains(x, y) {
                            return Some(LaunchpadHitTarget::AllAppRow(idx));
                        }
                    }
                }
            }
        }
        if self.settings_button.contains(x, y) {
            return Some(LaunchpadHitTarget::SettingsButton);
        }
        for &(action, rect) in &self.power_buttons {
            if rect.contains(x, y) {
                return Some(LaunchpadHitTarget::PowerButton(action));
            }
        }
        None
    }
}

/// Which section currently owns keyboard focus in Launchpad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchpadFocusZone {
    #[default]
    PinnedGrid,
    AllAppsList,
}

/// State model for the Launchpad / Start Menu popup.
#[derive(Debug, Clone)]
pub struct LaunchpadState {
    pub query: String,
    pub pinned_apps: Vec<LaunchpadApp>,
    pub all_apps: Vec<LaunchpadApp>,
    pub view_mode: LaunchpadViewMode,
    pub scroll_offset: f32,
    pub scroll_target: f32,
    pub selected_zone: LaunchpadFocusZone,
    pub selected_index: usize,
    pub hovered: Option<LaunchpadHitTarget>,
    pub pending_power_confirm: Option<PowerAction>,
    pub user_display_name: Option<String>,
    pub user_avatar_path: Option<String>,
}

impl Default for LaunchpadState {
    fn default() -> Self {
        Self {
            query: String::new(),
            pinned_apps: Vec::new(),
            all_apps: Vec::new(),
            view_mode: LaunchpadViewMode::Pinned,
            scroll_offset: 0.0,
            scroll_target: 0.0,
            selected_zone: LaunchpadFocusZone::PinnedGrid,
            selected_index: 0,
            hovered: None,
            pending_power_confirm: None,
            user_display_name: None,
            user_avatar_path: None,
        }
    }
}

impl LaunchpadState {
    pub fn preferred_size(&self) -> [f32; 2] {
        [LAUNCHPAD_WIDTH, LAUNCHPAD_HEIGHT]
    }

    pub fn reset_transient(&mut self) {
        self.query.clear();
        self.scroll_offset = 0.0;
        self.scroll_target = 0.0;
        if self.pinned_apps.is_empty() && !self.all_apps.is_empty() {
            self.view_mode = LaunchpadViewMode::AllApps;
            self.selected_zone = LaunchpadFocusZone::AllAppsList;
        } else {
            self.view_mode = LaunchpadViewMode::Pinned;
            self.selected_zone = LaunchpadFocusZone::PinnedGrid;
        }
        self.selected_index = 0;
        self.hovered = None;
        self.pending_power_confirm = None;
    }

    /// Populate `all_apps` by scanning the standard Windows Start Menu `.lnk` folders.
    pub fn refresh_start_menu_index(&mut self) {
        self.all_apps = index_start_menu_apps();
    }

    /// Return filtered pinned apps (at most 18 for the 6x3 grid).
    pub fn visible_pinned(&self) -> Vec<&LaunchpadApp> {
        let q = self.query.trim().to_lowercase();
        self.pinned_apps
            .iter()
            .filter(|app| q.is_empty() || app.name.to_lowercase().contains(&q))
            .take(PINNED_MAX_ITEMS)
            .collect()
    }

    /// Return filtered All Apps entries sorted alphabetically (A-Z).
    pub fn visible_all_apps(&self) -> Vec<&LaunchpadApp> {
        let q = self.query.trim().to_lowercase();
        let mut list: Vec<&LaunchpadApp> = self
            .all_apps
            .iter()
            .filter(|app| {
                q.is_empty()
                    || app.name.to_lowercase().contains(&q)
                    || app.category.to_lowercase().contains(&q)
            })
            .collect();
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        list
    }

    /// Resolve which view is currently rendered (auto-switching to AllApps when a search query
    /// matches All Apps but not Pinned).
    pub fn effective_view_mode(&self) -> LaunchpadViewMode {
        if !self.query.trim().is_empty()
            && self.view_mode == LaunchpadViewMode::Pinned
            && self.visible_pinned().is_empty()
            && !self.visible_all_apps().is_empty()
        {
            return LaunchpadViewMode::AllApps;
        }
        self.view_mode
    }

    /// Compute pure Launchpad layout geometry.
    pub fn build_layout(&self) -> LaunchpadLayout {
        let bounds = Rect::new(0.0, 0.0, LAUNCHPAD_WIDTH, LAUNCHPAD_HEIGHT);
        let inner_w = LAUNCHPAD_WIDTH - PANEL_PAD * 2.0; // 564.0

        // 42px Search pill at top
        let search_box = Rect::new(PANEL_PAD, PANEL_PAD, inner_w, SEARCH_BOX_HEIGHT);

        // Section header + Pinned / All Apps segmented pill toggle on right
        let header_y = search_box.bottom() + 14.0; // 74.0
        let header_h = 30.0;
        let seg_w = 172.0;
        let seg_h = 28.0;
        let segment_track = Rect::new(
            LAUNCHPAD_WIDTH - PANEL_PAD - seg_w,
            header_y + 1.0,
            seg_w,
            seg_h,
        );
        let seg_inner_w = (seg_w - 6.0) * 0.5;
        let segment_pinned = Rect::new(
            segment_track.x + 3.0,
            segment_track.y + 2.0,
            seg_inner_w,
            seg_h - 4.0,
        );
        let segment_all_apps = Rect::new(
            segment_pinned.right(),
            segment_track.y + 2.0,
            seg_inner_w,
            seg_h - 4.0,
        );
        let section_header = Rect::new(
            PANEL_PAD + 2.0,
            header_y,
            (segment_track.x - PANEL_PAD - 12.0).max(120.0),
            header_h,
        );

        // Bottom bar (52px tall at bottom of panel)
        let bottom_bar_y = LAUNCHPAD_HEIGHT - PANEL_PAD - BOTTOM_BAR_HEIGHT; // 470.0
        let bottom_bar = Rect::new(PANEL_PAD, bottom_bar_y, inner_w, BOTTOM_BAR_HEIGHT);

        // Content viewport between section header and bottom bar
        let content_top = header_y + header_h + 12.0; // 116.0
        let content_h = (bottom_bar_y - 12.0 - content_top).max(120.0); // 342.0
        let all_apps_viewport = Rect::new(PANEL_PAD, content_top, inner_w, content_h);

        let active_view = self.effective_view_mode();

        // Spacious 6x3 Pinned grid: 88x86 cells, 42px icon centered above 11px label
        // 6 * 88 = 528, remaining 36px across 5 gaps = 7.2px horizontal gap
        let cell_gap_x = (inner_w - PINNED_COLS as f32 * PINNED_CELL_WIDTH)
            / (PINNED_COLS as f32 - 1.0);
        let cell_gap_y = 14.0;
        let grid_total_h =
            PINNED_ROWS as f32 * PINNED_CELL_HEIGHT + (PINNED_ROWS as f32 - 1.0) * cell_gap_y;
        let grid_start_y = content_top + ((content_h - grid_total_h).max(0.0) * 0.25);

        let visible_pinned = self.visible_pinned();
        let mut pinned_cells = Vec::with_capacity(visible_pinned.len());
        if active_view == LaunchpadViewMode::Pinned {
            for idx in 0..visible_pinned.len() {
                let row = idx / PINNED_COLS;
                let col = idx % PINNED_COLS;
                let cx = PANEL_PAD + col as f32 * (PINNED_CELL_WIDTH + cell_gap_x);
                let cy = grid_start_y + row as f32 * (PINNED_CELL_HEIGHT + cell_gap_y);
                let cell = Rect::new(cx, cy, PINNED_CELL_WIDTH, PINNED_CELL_HEIGHT);
                let icon = Rect::new(
                    cx + (PINNED_CELL_WIDTH - PINNED_ICON_SIZE) * 0.5,
                    cy + 10.0,
                    PINNED_ICON_SIZE,
                    PINNED_ICON_SIZE,
                );
                pinned_cells.push((idx, cell, icon));
            }
        }

        // Scrollable A-Z All Apps list
        let visible_all = self.visible_all_apps();
        let total_content_h = visible_all.len() as f32 * ALL_APPS_ROW_HEIGHT;
        let max_scroll = (total_content_h - all_apps_viewport.height).max(0.0);
        let scroll = self.scroll_offset.clamp(0.0, max_scroll);

        let mut all_apps_rows = Vec::new();
        if active_view == LaunchpadViewMode::AllApps {
            for idx in 0..visible_all.len() {
                let ry = all_apps_viewport.y + idx as f32 * ALL_APPS_ROW_HEIGHT - scroll;
                let row = Rect::new(
                    all_apps_viewport.x,
                    ry,
                    all_apps_viewport.width,
                    ALL_APPS_ROW_HEIGHT - 4.0,
                );
                if row.y >= all_apps_viewport.y - 1.0
                    && row.bottom() <= all_apps_viewport.bottom() + 1.0
                {
                    all_apps_rows.push((idx, row));
                }
            }
        }

        // Bottom bar controls: User Account + Settings pill left, 4 circular Power icon buttons right
        let pill_h = 36.0;
        let pill_y = bottom_bar.y + (BOTTOM_BAR_HEIGHT - pill_h) * 0.5;
        let settings_button = Rect::new(bottom_bar.x, pill_y, 176.0, pill_h);

        let btn_size = 36.0;
        let power_gap = 8.0;
        let power_actions = [
            PowerAction::Lock,
            PowerAction::Sleep,
            PowerAction::Restart,
            PowerAction::Shutdown,
        ];
        let total_power_w = btn_size * 4.0 + power_gap * 3.0;
        let mut px = bottom_bar.right() - total_power_w;
        let mut power_buttons = Vec::with_capacity(4);
        for action in power_actions {
            power_buttons.push((action, Rect::new(px, pill_y, btn_size, pill_h)));
            px += btn_size + power_gap;
        }

        LaunchpadLayout {
            bounds,
            search_box,
            section_header,
            segment_track,
            segment_pinned,
            segment_all_apps,
            active_view,
            pinned_cells,
            all_apps_viewport,
            all_apps_rows,
            max_scroll,
            bottom_bar,
            settings_button,
            power_buttons,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let layout = self.build_layout();
        self.hovered = layout.hit_test(x, y);
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        let layout = self.build_layout();
        if layout.active_view == LaunchpadViewMode::AllApps {
            self.scroll_target = (self.scroll_target - delta_y * 48.0).clamp(0.0, layout.max_scroll);
        }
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
            Some(LaunchpadHitTarget::TogglePinned) => {
                self.pending_power_confirm = None;
                self.view_mode = LaunchpadViewMode::Pinned;
                self.selected_zone = LaunchpadFocusZone::PinnedGrid;
                self.selected_index = 0;
                PopupAction::None
            }
            Some(LaunchpadHitTarget::ToggleAllApps) => {
                self.pending_power_confirm = None;
                self.view_mode = LaunchpadViewMode::AllApps;
                self.selected_zone = LaunchpadFocusZone::AllAppsList;
                self.selected_index = 0;
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                PopupAction::None
            }
            Some(LaunchpadHitTarget::PinnedApp(idx)) => {
                self.pending_power_confirm = None;
                self.visible_pinned()
                    .get(idx)
                    .map(|app| PopupAction::LaunchApp {
                        path: app.path.clone(),
                        args: None,
                    })
                    .unwrap_or(PopupAction::None)
            }
            Some(LaunchpadHitTarget::AllAppRow(idx)) => {
                self.pending_power_confirm = None;
                self.visible_all_apps()
                    .get(idx)
                    .map(|app| PopupAction::LaunchApp {
                        path: app.path.clone(),
                        args: None,
                    })
                    .unwrap_or(PopupAction::None)
            }
            Some(LaunchpadHitTarget::SettingsButton) => {
                self.pending_power_confirm = None;
                PopupAction::OpenSettings
            }
            Some(LaunchpadHitTarget::PowerButton(action)) => {
                let requires_confirm = matches!(action, PowerAction::Restart | PowerAction::Shutdown);
                if !requires_confirm {
                    self.pending_power_confirm = None;
                    PopupAction::PowerCommand(action)
                } else if self.pending_power_confirm == Some(action) {
                    self.pending_power_confirm = None;
                    PopupAction::PowerCommand(action)
                } else {
                    self.pending_power_confirm = Some(action);
                    PopupAction::None
                }
            }
            Some(LaunchpadHitTarget::SearchBox) | None => {
                self.pending_power_confirm = None;
                PopupAction::None
            }
        }
    }

    pub fn handle_key(&mut self, key: PopupKey) -> PopupAction {
        let pinned_len = self.visible_pinned().len();
        let all_len = self.visible_all_apps().len();

        match key {
            PopupKey::Escape => {
                if self.pending_power_confirm.is_some() {
                    self.pending_power_confirm = None;
                    PopupAction::None
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.scroll_offset = 0.0;
                    self.scroll_target = 0.0;
                    self.selected_index = 0;
                    self.clamp_selection();
                    PopupAction::None
                } else {
                    PopupAction::ClosePopup
                }
            }
            PopupKey::Backspace => {
                self.query.pop();
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                self.clamp_selection();
                PopupAction::None
            }
            PopupKey::Char(ch) if !ch.is_control() => {
                self.query.push(ch);
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                self.pending_power_confirm = None;
                self.clamp_selection();
                PopupAction::None
            }
            PopupKey::Left => {
                if self.selected_zone == LaunchpadFocusZone::PinnedGrid && pinned_len > 0 {
                    self.selected_index = self.selected_index.saturating_sub(1);
                }
                PopupAction::None
            }
            PopupKey::Right => {
                if self.selected_zone == LaunchpadFocusZone::PinnedGrid && pinned_len > 0 {
                    self.selected_index = (self.selected_index + 1).min(pinned_len - 1);
                }
                PopupAction::None
            }
            PopupKey::Down => {
                match self.selected_zone {
                    LaunchpadFocusZone::PinnedGrid => {
                        if pinned_len > 0 && self.selected_index + PINNED_COLS < pinned_len {
                            self.selected_index += PINNED_COLS;
                        } else if all_len > 0 {
                            self.view_mode = LaunchpadViewMode::AllApps;
                            self.selected_zone = LaunchpadFocusZone::AllAppsList;
                            self.selected_index = 0;
                        }
                    }
                    LaunchpadFocusZone::AllAppsList => {
                        if all_len > 0 {
                            self.selected_index = (self.selected_index + 1).min(all_len - 1);
                            self.ensure_selected_all_app_visible();
                        }
                    }
                }
                PopupAction::None
            }
            PopupKey::Up => {
                match self.selected_zone {
                    LaunchpadFocusZone::PinnedGrid => {
                        if self.selected_index >= PINNED_COLS {
                            self.selected_index -= PINNED_COLS;
                        }
                    }
                    LaunchpadFocusZone::AllAppsList => {
                        if self.selected_index > 0 {
                            self.selected_index -= 1;
                            self.ensure_selected_all_app_visible();
                        } else if pinned_len > 0 {
                            self.view_mode = LaunchpadViewMode::Pinned;
                            self.selected_zone = LaunchpadFocusZone::PinnedGrid;
                            self.selected_index = pinned_len - 1;
                        }
                    }
                }
                PopupAction::None
            }
            PopupKey::Enter => {
                let target = match self.selected_zone {
                    LaunchpadFocusZone::PinnedGrid => {
                        self.visible_pinned().get(self.selected_index).cloned()
                    }
                    LaunchpadFocusZone::AllAppsList => {
                        self.visible_all_apps().get(self.selected_index).cloned()
                    }
                };
                if let Some(app) = target {
                    PopupAction::LaunchApp {
                        path: app.path.clone(),
                        args: None,
                    }
                } else {
                    PopupAction::None
                }
            }
            PopupKey::Tab => {
                if self.view_mode == LaunchpadViewMode::Pinned && all_len > 0 {
                    self.view_mode = LaunchpadViewMode::AllApps;
                    self.selected_zone = LaunchpadFocusZone::AllAppsList;
                    self.selected_index = 0;
                    self.scroll_offset = 0.0;
                    self.scroll_target = 0.0;
                } else if pinned_len > 0 {
                    self.view_mode = LaunchpadViewMode::Pinned;
                    self.selected_zone = LaunchpadFocusZone::PinnedGrid;
                    self.selected_index = 0;
                }
                PopupAction::None
            }
            PopupKey::Char(_) => PopupAction::None,
        }
    }

    fn clamp_selection(&mut self) {
        let pinned_len = self.visible_pinned().len();
        let all_len = self.visible_all_apps().len();
        if self.view_mode == LaunchpadViewMode::Pinned && pinned_len > 0 {
            self.selected_zone = LaunchpadFocusZone::PinnedGrid;
            self.selected_index = self.selected_index.min(pinned_len - 1);
        } else if all_len > 0 {
            self.selected_zone = LaunchpadFocusZone::AllAppsList;
            self.selected_index = self.selected_index.min(all_len - 1);
        } else if pinned_len > 0 {
            self.selected_zone = LaunchpadFocusZone::PinnedGrid;
            self.selected_index = self.selected_index.min(pinned_len - 1);
        } else {
            self.selected_index = 0;
        }
    }

    fn ensure_selected_all_app_visible(&mut self) {
        let layout = self.build_layout();
        let row_top = self.selected_index as f32 * ALL_APPS_ROW_HEIGHT;
        let row_bottom = row_top + ALL_APPS_ROW_HEIGHT;
        if row_top < self.scroll_offset {
            self.scroll_offset = row_top;
            self.scroll_target = row_top;
        } else if row_bottom > self.scroll_offset + layout.all_apps_viewport.height {
            let next =
                (row_bottom - layout.all_apps_viewport.height).clamp(0.0, layout.max_scroll);
            self.scroll_offset = next;
            self.scroll_target = next;
        }
    }

    /// Emit `UiQuad` + `TextDrawItem` + `PopupIconItem` + `PopupAppIconItem` commands.
    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let mut dl = PopupDrawList::new(LAUNCHPAD_WIDTH, LAUNCHPAD_HEIGHT);

        // Translucent smoked obsidian shell with single razor-thin 1.0px outer rim
        dl.push_bordered(
            layout.bounds,
            theme.surface_bg,
            theme.border_color,
            1.0,
            theme.corner_radius,
        );

        // 42px borderless Search pill at top with SfIconKind::Search
        let search_hov = self.hovered == Some(LaunchpadHitTarget::SearchBox);
        dl.push_solid(
            layout.search_box,
            if search_hov || !self.query.is_empty() {
                theme.card_hover_bg
            } else {
                theme.input_bg
            },
            layout.search_box.height * 0.5,
        );
        let search_icon = Rect::new(
            layout.search_box.x + 15.0,
            layout.search_box.center_y() - 8.0,
            16.0,
            16.0,
        );
        dl.push_icon(search_icon, SfIconKind::Search, theme.text_secondary);

        let search_text = if self.query.is_empty() {
            "Search apps...".to_string()
        } else {
            self.query.clone()
        };
        let search_color = if self.query.is_empty() {
            theme.text_muted
        } else {
            theme.text_primary
        };
        dl.push_text(TextDrawItem::new(
            Rect::new(
                search_icon.right() + 10.0,
                layout.search_box.y,
                layout.search_box.width - 54.0,
                layout.search_box.height,
            ),
            search_text,
            14.0,
            search_color,
            TextAlign::Left,
            TextWeight::Regular,
        ));

        // Section header title
        let header_title = match layout.active_view {
            LaunchpadViewMode::Pinned => "Pinned".to_string(),
            LaunchpadViewMode::AllApps => format!("All Apps ({})", self.visible_all_apps().len()),
        };
        dl.push_text(TextDrawItem::new(
            layout.section_header,
            header_title,
            14.0,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        // Pinned / All Apps borderless segmented pill toggle on right
        dl.push_solid(
            layout.segment_track,
            [0.0, 0.0, 0.0, 0.24],
            layout.segment_track.height * 0.5,
        );
        for (mode, rect, label, hit_target) in [
            (
                LaunchpadViewMode::Pinned,
                layout.segment_pinned,
                "Pinned",
                LaunchpadHitTarget::TogglePinned,
            ),
            (
                LaunchpadViewMode::AllApps,
                layout.segment_all_apps,
                "All Apps",
                LaunchpadHitTarget::ToggleAllApps,
            ),
        ] {
            let is_active = layout.active_view == mode;
            let is_hov = self.hovered.as_ref() == Some(&hit_target);
            if is_active {
                dl.push_solid(rect, theme.accent_soft, rect.height * 0.5);
            } else if is_hov {
                dl.push_solid(rect, theme.card_hover_bg, rect.height * 0.5);
            }
            dl.push_text(TextDrawItem::new(
                rect,
                label,
                11.5,
                if is_active {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
                TextAlign::Center,
                if is_active {
                    TextWeight::SemiBold
                } else {
                    TextWeight::Medium
                },
            ));
        }

        // Main content: Pinned 6x3 grid OR Scrollable A-Z All Apps list
        match layout.active_view {
            LaunchpadViewMode::Pinned => {
                let visible_pinned = self.visible_pinned();
                if visible_pinned.is_empty() {
                    dl.push_text(TextDrawItem::new(
                        layout.all_apps_viewport,
                        "No pinned apps match your search",
                        13.0,
                        theme.text_muted,
                        TextAlign::Center,
                        TextWeight::Regular,
                    ));
                } else {
                    for &(idx, cell, icon) in &layout.pinned_cells {
                        let is_selected = self.selected_zone == LaunchpadFocusZone::PinnedGrid
                            && self.selected_index == idx;
                        let is_hovered =
                            self.hovered == Some(LaunchpadHitTarget::PinnedApp(idx));

                        if is_selected {
                            dl.push_solid(cell, theme.accent_soft, 14.0);
                        } else if is_hovered {
                            dl.push_solid(cell, theme.card_hover_bg, 14.0);
                        }

                        if let Some(app) = visible_pinned.get(idx) {
                            dl.push_app_icon(icon, app.path.clone(), app.path.clone(), 10.0);
                            if !Path::new(&app.path).exists() {
                                dl.push_solid(icon, theme.card_bg, 11.0);
                                let monogram = app
                                    .name
                                    .chars()
                                    .find(|c| c.is_alphanumeric())
                                    .map(|c| c.to_ascii_uppercase().to_string())
                                    .unwrap_or_else(|| "•".to_string());
                                dl.push_text(TextDrawItem::new(
                                    icon,
                                    monogram,
                                    18.0,
                                    [1.0, 1.0, 1.0, 0.96],
                                    TextAlign::Center,
                                    TextWeight::Bold,
                                ));
                            }
                            let label_rect = Rect::new(
                                cell.x + 6.0,
                                icon.bottom() + 6.0,
                                cell.width - 12.0,
                                20.0,
                            );
                            dl.push_text(TextDrawItem::new(
                                label_rect,
                                app.name.clone(),
                                11.0,
                                theme.text_primary,
                                TextAlign::Center,
                                TextWeight::Medium,
                            ));
                        }
                    }
                }
            }
            LaunchpadViewMode::AllApps => {
                let visible_all = self.visible_all_apps();
                if visible_all.is_empty() {
                    dl.push_text(TextDrawItem::new(
                        layout.all_apps_viewport,
                        "No apps found",
                        13.0,
                        theme.text_muted,
                        TextAlign::Center,
                        TextWeight::Regular,
                    ));
                } else {
                    for &(idx, row) in &layout.all_apps_rows {
                        let is_selected = self.selected_zone == LaunchpadFocusZone::AllAppsList
                            && self.selected_index == idx;
                        let is_hovered =
                            self.hovered == Some(LaunchpadHitTarget::AllAppRow(idx));
                        if is_selected {
                            dl.push_solid(row, theme.accent_soft, 10.0);
                        } else if is_hovered {
                            dl.push_solid(row, theme.card_hover_bg, 10.0);
                        }
                        if let Some(app) = visible_all.get(idx) {
                            let row_icon = Rect::new(
                                row.x + 10.0,
                                row.y + (row.height - 24.0) * 0.5,
                                24.0,
                                24.0,
                            );
                            dl.push_app_icon(row_icon, app.path.clone(), app.path.clone(), 6.0);
                            if !Path::new(&app.path).exists() {
                                let monogram = app
                                    .name
                                    .chars()
                                    .find(|c| c.is_alphanumeric())
                                    .map(|c| c.to_ascii_uppercase().to_string())
                                    .unwrap_or_else(|| "•".to_string());
                                dl.push_text(TextDrawItem::new(
                                    row_icon,
                                    monogram,
                                    12.0,
                                    [1.0, 1.0, 1.0, 0.96],
                                    TextAlign::Center,
                                    TextWeight::Bold,
                                ));
                            }
                            dl.push_text(TextDrawItem::new(
                                Rect::new(
                                    row_icon.right() + 12.0,
                                    row.y,
                                    (row.width - 148.0).max(80.0),
                                    row.height,
                                ),
                                app.name.clone(),
                                13.0,
                                theme.text_primary,
                                TextAlign::Left,
                                TextWeight::Medium,
                            ));
                            dl.push_text(TextDrawItem::new(
                                Rect::new(row.right() - 104.0, row.y, 92.0, row.height),
                                app.category.clone(),
                                11.0,
                                theme.text_muted,
                                TextAlign::Right,
                                TextWeight::Regular,
                            ));
                        }
                    }
                }
            }
        }

        // Bottom bar divider
        dl.push_solid(
            Rect::new(
                PANEL_PAD,
                layout.bottom_bar.y - 4.0,
                LAUNCHPAD_WIDTH - PANEL_PAD * 2.0,
                1.0,
            ),
            theme.divider_color,
            0.5,
        );

        // Windows User Account pill on bottom-left (avatar initial + username + settings gear)
        let settings_hov = self.hovered == Some(LaunchpadHitTarget::SettingsButton);
        dl.push_solid(
            layout.settings_button,
            if settings_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            layout.settings_button.height * 0.5,
        );
        let username = self
            .user_display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                std::env::var("USERNAME")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| "User".to_string());
        let avatar_cx = layout.settings_button.x + 18.0;
        let avatar_cy = layout.settings_button.center_y();
        let avatar_rect = Rect::new(avatar_cx - 12.0, avatar_cy - 12.0, 24.0, 24.0);
        if let Some(avatar_path) = self
            .user_avatar_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty() && Path::new(p).exists())
        {
            dl.push_app_icon(
                avatar_rect,
                format!("user-avatar:{avatar_path}"),
                avatar_path.to_string(),
                12.0,
            );
        } else {
            let initial = username
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "U".to_string());
            dl.push_circle(avatar_cx, avatar_cy, 12.0, [0.04, 0.52, 1.0, 0.92]);
            dl.push_text(TextDrawItem::new(
                Rect::new(avatar_cx - 12.0, avatar_cy - 10.0, 24.0, 20.0),
                initial,
                12.0,
                [1.0, 1.0, 1.0, 1.0],
                TextAlign::Center,
                TextWeight::Bold,
            ));
        }
        dl.push_text(TextDrawItem::new(
            Rect::new(
                avatar_cx + 18.0,
                layout.settings_button.y,
                (layout.settings_button.width - 66.0).max(60.0),
                layout.settings_button.height,
            ),
            username,
            12.5,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        dl.push_icon(
            Rect::new(
                layout.settings_button.right() - 25.0,
                layout.settings_button.center_y() - 7.5,
                15.0,
                15.0,
            ),
            SfIconKind::Settings,
            theme.text_secondary,
        );

        // 4 crisp circular Power icon buttons on bottom-right (Lock / Sleep / Restart / Shut Down)
        for &(action, rect) in &layout.power_buttons {
            let is_armed = self.pending_power_confirm == Some(action);
            let is_hovered = self.hovered == Some(LaunchpadHitTarget::PowerButton(action));
            let (bg, icon_color) = if is_armed {
                (theme.danger_soft, theme.danger)
            } else if is_hovered {
                (
                    theme.card_hover_bg,
                    if action == PowerAction::Shutdown {
                        theme.danger
                    } else {
                        theme.text_primary
                    },
                )
            } else {
                (theme.card_bg, theme.text_secondary)
            };
            dl.push_solid(rect, bg, rect.height * 0.5);
            let sf_kind = match action {
                PowerAction::Lock => SfIconKind::PowerLock,
                PowerAction::Sleep => SfIconKind::PowerSleep,
                PowerAction::Restart => SfIconKind::PowerRestart,
                PowerAction::Shutdown => SfIconKind::PowerShutdown,
            };
            dl.push_icon(
                Rect::new(rect.center_x() - 8.0, rect.center_y() - 8.0, 16.0, 16.0),
                sf_kind,
                icon_color,
            );
        }

        dl
    }
}

/// Scan standard Windows Start Menu `Programs` directories for `.lnk` shortcuts.
pub fn index_start_menu_apps() -> Vec<LaunchpadApp> {
    let mut dirs = Vec::new();
    if let Ok(program_data) = std::env::var("ProgramData") {
        dirs.push(
            PathBuf::from(program_data)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        dirs.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    index_lnk_files_in_dirs(&dirs)
}

/// Recursively index `.lnk` files across `dirs`, skipping uninstall/help links,
/// deduplicating by lowercase name, and sorting alphabetically.
pub fn index_lnk_files_in_dirs(dirs: &[PathBuf]) -> Vec<LaunchpadApp> {
    let mut dedup: BTreeMap<String, LaunchpadApp> = BTreeMap::new();
    for dir in dirs {
        if dir.is_dir() {
            walk_lnk_dir(dir, dir, &mut dedup);
        }
    }
    dedup.into_values().collect()
}

fn walk_lnk_dir(root: &Path, current: &Path, out: &mut BTreeMap<String, LaunchpadApp>) {
    let Ok(entries) = std::fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_lnk_dir(root, &path, out);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_lowercase();
        if lower.contains("uninstall") || lower.contains("readme") || lower.contains("help") {
            continue;
        }

        let category = current
            .strip_prefix(root)
            .ok()
            .and_then(|rel| rel.components().next())
            .and_then(|c| c.as_os_str().to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Apps")
            .to_string();

        out.entry(lower).or_insert_with(|| LaunchpadApp {
            name: stem.to_string(),
            path: path.to_string_lossy().to_string(),
            category,
            icon_key: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_launchpad() -> LaunchpadState {
        let mut lp = LaunchpadState::default();
        for i in 0..20 {
            lp.pinned_apps.push(LaunchpadApp::new(
                format!("Pinned {i:02}"),
                format!("C:\\Apps\\pinned_{i}.exe"),
            ));
        }
        lp.all_apps = vec![
            LaunchpadApp::new("Terminal", "C:\\Windows\\wt.exe"),
            LaunchpadApp::new("Calculator", "C:\\Windows\\calc.exe"),
            LaunchpadApp::new("Notepad", "C:\\Windows\\notepad.exe"),
        ];
        lp
    }

    #[test]
    fn layout_enforces_600x540_42px_search_and_spacious_6x3_pinned_grid() {
        let lp = sample_launchpad();
        let layout = lp.build_layout();
        assert_eq!(layout.bounds.width, 600.0);
        assert_eq!(layout.bounds.height, 540.0);
        assert_eq!(layout.search_box.height, 42.0);
        assert_eq!(layout.pinned_cells.len(), 18); // 6x3 cap
        assert_eq!(layout.pinned_cells[0].1.width, 88.0);
        assert_eq!(layout.pinned_cells[0].1.height, 86.0);
        assert_eq!(layout.pinned_cells[0].2.width, 42.0);
        assert_eq!(layout.pinned_cells[0].2.height, 42.0);
        assert_eq!(layout.power_buttons.len(), 4);

        let dl = lp.build_draw_list(&PopupTheme::default());
        assert_eq!(dl.app_icons.len(), 18);
        assert!(dl.icons.iter().any(|i| i.kind == SfIconKind::Search));
        assert!(dl.icons.iter().any(|i| i.kind == SfIconKind::Settings));
    }

    #[test]
    fn segmented_toggle_switches_between_pinned_and_all_apps_and_settings_works() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        assert_eq!(layout.active_view, LaunchpadViewMode::Pinned);

        // Click "All Apps" segment
        lp.handle_click(
            layout.segment_all_apps.center_x(),
            layout.segment_all_apps.center_y(),
        );
        assert_eq!(lp.view_mode, LaunchpadViewMode::AllApps);
        let all_layout = lp.build_layout();
        assert_eq!(all_layout.active_view, LaunchpadViewMode::AllApps);
        assert!(all_layout.pinned_cells.is_empty());
        assert_eq!(all_layout.all_apps_rows.len(), 3);

        // Verify A-Z sorting in All Apps
        let visible = lp.visible_all_apps();
        assert_eq!(visible[0].name, "Calculator");
        assert_eq!(visible[1].name, "Notepad");
        assert_eq!(visible[2].name, "Terminal");

        // Click Settings pill on bottom-left
        let action = lp.handle_click(
            all_layout.settings_button.center_x(),
            all_layout.settings_button.center_y(),
        );
        assert_eq!(action, PopupAction::OpenSettings);

        // Switch back to Pinned
        lp.handle_click(
            all_layout.segment_pinned.center_x(),
            all_layout.segment_pinned.center_y(),
        );
        assert_eq!(lp.view_mode, LaunchpadViewMode::Pinned);
    }

    #[test]
    fn power_row_requires_two_click_confirmation_for_restart_and_shutdown() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        let shutdown_rect = layout
            .power_buttons
            .iter()
            .find(|(a, _)| *a == PowerAction::Shutdown)
            .unwrap()
            .1;

        // First click arms confirmation
        let first = lp.handle_click(shutdown_rect.center_x(), shutdown_rect.center_y());
        assert_eq!(first, PopupAction::None);
        assert_eq!(lp.pending_power_confirm, Some(PowerAction::Shutdown));

        // Second click executes
        let second = lp.handle_click(shutdown_rect.center_x(), shutdown_rect.center_y());
        assert_eq!(second, PopupAction::PowerCommand(PowerAction::Shutdown));
        assert_eq!(lp.pending_power_confirm, None);
    }

    #[test]
    fn keyboard_navigation_and_search_filtering() {
        let mut lp = sample_launchpad();
        lp.handle_key(PopupKey::Right);
        assert_eq!(lp.selected_index, 1);
        lp.handle_key(PopupKey::Down);
        assert_eq!(lp.selected_index, 1 + PINNED_COLS);

        // Type "term" to filter down to Terminal in All Apps
        for ch in "term".chars() {
            lp.handle_key(PopupKey::Char(ch));
        }
        assert_eq!(lp.selected_zone, LaunchpadFocusZone::AllAppsList);
        assert_eq!(lp.effective_view_mode(), LaunchpadViewMode::AllApps);
        assert_eq!(lp.visible_all_apps().len(), 1);

        let action = lp.handle_key(PopupKey::Enter);
        assert_eq!(
            action,
            PopupAction::LaunchApp {
                path: "C:\\Windows\\wt.exe".to_string(),
                args: None,
            }
        );
    }

    #[test]
    fn lnk_indexer_filters_uninstallers_and_sorts() {
        let base = std::env::temp_dir().join(format!(
            "neux_dock_lnk_test_{}",
            std::process::id()
        ));
        let sub = base.join("Tools");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(base.join("Zebra.lnk"), b"").unwrap();
        std::fs::write(base.join("Uninstall Zebra.lnk"), b"").unwrap();
        std::fs::write(sub.join("Alpha.lnk"), b"").unwrap();
        std::fs::write(sub.join("notes.txt"), b"").unwrap();

        let indexed = index_lnk_files_in_dirs(&[base.clone()]);
        let _ = std::fs::remove_dir_all(&base);

        assert_eq!(indexed.len(), 2);
        assert_eq!(indexed[0].name, "Alpha");
        assert_eq!(indexed[0].category, "Tools");
        assert_eq!(indexed[1].name, "Zebra");
    }

    #[test]
    fn custom_user_profile_and_smooth_scroll_work() {
        let mut lp = sample_launchpad();
        lp.user_display_name = Some("Ada Lovelace".to_string());
        let avatar_file = std::env::temp_dir().join(format!(
            "neux_dock_avatar_test_{}.png",
            std::process::id()
        ));
        std::fs::write(&avatar_file, b"png").unwrap();
        lp.user_avatar_path = Some(avatar_file.to_string_lossy().to_string());

        let dl = lp.build_draw_list(&PopupTheme::default());
        let _ = std::fs::remove_file(&avatar_file);
        assert!(dl.texts.iter().any(|t| t.text == "Ada Lovelace"));
        assert!(dl
            .app_icons
            .iter()
            .any(|icon| icon.app_key.starts_with("user-avatar:")));

        // Add enough all_apps to scroll smoothly
        for i in 0..20 {
            lp.all_apps
                .push(LaunchpadApp::new(format!("App {i:02}"), format!("C:\\App{i}.exe")));
        }
        lp.view_mode = LaunchpadViewMode::AllApps;
        lp.handle_scroll(-2.0);
        assert!(lp.scroll_target > 0.0);
        assert_eq!(lp.scroll_offset, 0.0);
        assert!(lp.step_scroll(0.016));
        assert!(lp.scroll_offset > 0.0 && lp.scroll_offset < lp.scroll_target);
        for _ in 0..80 {
            if !lp.step_scroll(0.016) {
                break;
            }
        }
        assert!((lp.scroll_offset - lp.scroll_target).abs() < 0.01);
        assert!(!lp.step_scroll(0.016));
    }
}
