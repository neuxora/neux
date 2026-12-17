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
pub const ALL_APPS_HEADER_HEIGHT: f32 = 24.0;
pub const ALL_APPS_ROW_HEIGHT: f32 = 40.0;
pub const BOTTOM_BAR_HEIGHT: f32 = 52.0;
const CTX_MENU_WIDTH: f32 = 214.0;
const CTX_MENU_ROW_H: f32 = 30.0;
const CTX_MENU_PAD: f32 = 6.0;

/// Quick-access Windows folders pinned to the Launchpad bottom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFolderKind {
    Explorer,
    Documents,
    Downloads,
    Pictures,
}

impl QuickFolderKind {
    pub const ALL: [Self; 4] = [
        Self::Explorer,
        Self::Documents,
        Self::Downloads,
        Self::Pictures,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Explorer => "Explorer",
            Self::Documents => "Documents",
            Self::Downloads => "Downloads",
            Self::Pictures => "Pictures",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Explorer => "EX",
            Self::Documents => "DO",
            Self::Downloads => "DL",
            Self::Pictures => "PI",
        }
    }

    pub fn icon(self) -> SfIconKind {
        match self {
            Self::Explorer => SfIconKind::FileShelf,
            Self::Documents => SfIconKind::Workspaces,
            Self::Downloads => SfIconKind::PopOut,
            Self::Pictures => SfIconKind::Monitor,
        }
    }

    pub fn resolve_target(self) -> String {
        let profile = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string());
        match self {
            Self::Explorer => "explorer.exe".to_string(),
            Self::Documents => PathBuf::from(profile)
                .join("Documents")
                .to_string_lossy()
                .to_string(),
            Self::Downloads => PathBuf::from(profile)
                .join("Downloads")
                .to_string_lossy()
                .to_string(),
            Self::Pictures => PathBuf::from(profile)
                .join("Pictures")
                .to_string_lossy()
                .to_string(),
        }
    }
}

/// Actions available in the Launchpad floating right-click context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchpadMenuAction {
    Open,
    RunAsAdmin,
    TogglePinStart,
    MoveToTop,
    TogglePinDock,
    OpenFileLocation,
    CopyPath,
    Properties,
    Uninstall,
}

/// Floating right-click context menu rendered inside the Launchpad popup.
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchpadContextMenu {
    pub app: LaunchpadApp,
    pub anchor: [f32; 2],
    pub items: Vec<(LaunchpadMenuAction, String)>,
    pub hovered_idx: Option<usize>,
}

impl LaunchpadContextMenu {
    pub fn menu_rect(&self) -> Rect {
        let h = CTX_MENU_PAD * 2.0 + self.items.len() as f32 * CTX_MENU_ROW_H;
        let x = self
            .anchor[0]
            .clamp(PANEL_PAD, (LAUNCHPAD_WIDTH - PANEL_PAD - CTX_MENU_WIDTH).max(PANEL_PAD));
        let y = self
            .anchor[1]
            .clamp(PANEL_PAD, (LAUNCHPAD_HEIGHT - PANEL_PAD - h).max(PANEL_PAD));
        Rect::new(x, y, CTX_MENU_WIDTH, h)
    }

    pub fn item_rects(&self) -> Vec<(usize, Rect)> {
        let mr = self.menu_rect();
        (0..self.items.len())
            .map(|i| {
                (
                    i,
                    Rect::new(
                        mr.x + 4.0,
                        mr.y + CTX_MENU_PAD + i as f32 * CTX_MENU_ROW_H,
                        mr.width - 8.0,
                        CTX_MENU_ROW_H - 2.0,
                    ),
                )
            })
            .collect()
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        for (idx, rect) in self.item_rects() {
            if rect.contains(x, y) {
                return Some(idx);
            }
        }
        None
    }
}

/// Active drag-to-reorder state for Pinned apps in Launchpad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchpadDragState {
    pub src_idx: usize,
    pub start_pos: [f32; 2],
    pub moved: bool,
    pub target_idx: Option<usize>,
}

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
    RefreshIndex,
    TogglePinned,
    ToggleAllApps,
    PinnedApp(usize),
    AllAppRow(usize),
    AllAppQuickPin(usize),
    SettingsButton,
    QuickFolder(QuickFolderKind),
    PowerButton(PowerAction),
}

/// Pure computed geometry for every interactive element in Launchpad.
#[derive(Debug, Clone)]
pub struct LaunchpadLayout {
    pub bounds: Rect,
    pub search_box: Rect,
    pub refresh_button: Rect,
    pub section_header: Rect,
    pub segment_track: Rect,
    pub segment_pinned: Rect,
    pub segment_all_apps: Rect,
    pub active_view: LaunchpadViewMode,
    pub pinned_cells: Vec<(usize, Rect, Rect)>, // (index, cell_rect, icon_rect)
    pub all_apps_viewport: Rect,
    pub all_apps_headers: Vec<(char, Rect)>,
    pub all_apps_rows: Vec<(usize, Rect, Rect)>, // (filtered_index, row_rect, quick_pin_rect)
    pub max_scroll: f32,
    pub bottom_bar: Rect,
    pub settings_button: Rect,
    pub quick_folders: Vec<(QuickFolderKind, Rect)>,
    pub power_buttons: Vec<(PowerAction, Rect)>,
}

impl LaunchpadLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<LaunchpadHitTarget> {
        if self.search_box.contains(x, y) {
            return Some(LaunchpadHitTarget::SearchBox);
        }
        if self.refresh_button.contains(x, y) {
            return Some(LaunchpadHitTarget::RefreshIndex);
        }
        if self.segment_pinned.contains(x, y) {
            return Some(LaunchpadHitTarget::TogglePinned);
        }
        if self.segment_all_apps.contains(x, y) {
            return Some(LaunchpadHitTarget::ToggleAllApps);
        }
        match self.active_view {
            LaunchpadViewMode::Pinned => {
                if self.all_apps_viewport.contains(x, y) {
                    for &(idx, cell, _) in &self.pinned_cells {
                        if cell.contains(x, y) {
                            return Some(LaunchpadHitTarget::PinnedApp(idx));
                        }
                    }
                }
            }
            LaunchpadViewMode::AllApps => {
                if self.all_apps_viewport.contains(x, y) {
                    for &(idx, row, pin_rect) in &self.all_apps_rows {
                        if pin_rect.contains(x, y) {
                            return Some(LaunchpadHitTarget::AllAppQuickPin(idx));
                        }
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
        for &(folder, rect) in &self.quick_folders {
            if rect.contains(x, y) {
                return Some(LaunchpadHitTarget::QuickFolder(folder));
            }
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
    pub dock_pinned_paths: Vec<String>,
    pub view_mode: LaunchpadViewMode,
    pub scroll_offset: f32,
    pub scroll_target: f32,
    pub selected_zone: LaunchpadFocusZone,
    pub selected_index: usize,
    pub hovered: Option<LaunchpadHitTarget>,
    pub pending_power_confirm: Option<PowerAction>,
    pub context_menu: Option<LaunchpadContextMenu>,
    pub drag_state: Option<LaunchpadDragState>,
    pub user_display_name: Option<String>,
    pub user_avatar_path: Option<String>,
}

impl Default for LaunchpadState {
    fn default() -> Self {
        Self {
            query: String::new(),
            pinned_apps: Vec::new(),
            all_apps: Vec::new(),
            dock_pinned_paths: Vec::new(),
            view_mode: LaunchpadViewMode::Pinned,
            scroll_offset: 0.0,
            scroll_target: 0.0,
            selected_zone: LaunchpadFocusZone::PinnedGrid,
            selected_index: 0,
            hovered: None,
            pending_power_confirm: None,
            context_menu: None,
            drag_state: None,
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
        self.context_menu = None;
        self.drag_state = None;
    }

    /// Populate `all_apps` by scanning the standard Windows Start Menu `.lnk` folders.
    pub fn refresh_start_menu_index(&mut self) {
        self.all_apps = index_start_menu_apps();
    }

    pub fn is_pinned_in_start(&self, path: &str) -> bool {
        self.pinned_apps
            .iter()
            .any(|a| a.path.eq_ignore_ascii_case(path))
    }

    pub fn is_pinned_in_dock(&self, path: &str) -> bool {
        let target_id = crate::apps::normalize_app_id(path);
        self.dock_pinned_paths.iter().any(|p| {
            p.eq_ignore_ascii_case(path)
                || crate::apps::normalize_app_id(p).eq_ignore_ascii_case(&target_id)
        })
    }

    pub fn pinned_paths(&self) -> Vec<String> {
        self.pinned_apps.iter().map(|a| a.path.clone()).collect()
    }

    pub fn toggle_pin_in_start(&mut self, app: LaunchpadApp) -> Vec<String> {
        if let Some(pos) = self
            .pinned_apps
            .iter()
            .position(|a| a.path.eq_ignore_ascii_case(&app.path))
        {
            self.pinned_apps.remove(pos);
        } else {
            self.pinned_apps.push(app);
        }
        self.clamp_selection();
        self.pinned_paths()
    }

    pub fn move_pinned_to_top(&mut self, path: &str) -> Option<Vec<String>> {
        let pos = self
            .pinned_apps
            .iter()
            .position(|a| a.path.eq_ignore_ascii_case(path))?;
        if pos == 0 {
            return None;
        }
        let app = self.pinned_apps.remove(pos);
        self.pinned_apps.insert(0, app);
        self.selected_index = 0;
        Some(self.pinned_paths())
    }

    /// Return filtered pinned apps (unlimited, smoothly scrollable).
    pub fn visible_pinned(&self) -> Vec<&LaunchpadApp> {
        let q = self.query.trim().to_lowercase();
        self.pinned_apps
            .iter()
            .filter(|app| q.is_empty() || app.name.to_lowercase().contains(&q))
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

        // 42px Search pill at top + 38px Refresh Index button on right
        let refresh_w = 38.0;
        let refresh_gap = 8.0;
        let search_box = Rect::new(
            PANEL_PAD,
            PANEL_PAD,
            inner_w - refresh_w - refresh_gap,
            SEARCH_BOX_HEIGHT,
        );
        let refresh_button = Rect::new(
            search_box.right() + refresh_gap,
            PANEL_PAD,
            refresh_w,
            SEARCH_BOX_HEIGHT,
        );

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

        // Unlimited smooth-scrolling Pinned grid (6 columns, 88x86 cells)
        let cell_gap_x = (inner_w - PINNED_COLS as f32 * PINNED_CELL_WIDTH)
            / (PINNED_COLS as f32 - 1.0);
        let cell_gap_y = 14.0;
        let visible_pinned = self.visible_pinned();
        let pinned_rows_count = visible_pinned.len().div_ceil(PINNED_COLS);
        let pinned_total_h = if pinned_rows_count == 0 {
            0.0
        } else {
            pinned_rows_count as f32 * PINNED_CELL_HEIGHT
                + (pinned_rows_count.saturating_sub(1)) as f32 * cell_gap_y
        };
        let pinned_max_scroll = (pinned_total_h - content_h).max(0.0);

        let mut pinned_cells = Vec::with_capacity(visible_pinned.len());
        if active_view == LaunchpadViewMode::Pinned {
            let scroll = self.scroll_offset.clamp(0.0, pinned_max_scroll);
            let grid_start_y = if pinned_max_scroll <= 0.5 {
                content_top + ((content_h - pinned_total_h).max(0.0) * 0.15)
            } else {
                content_top - scroll
            };
            for idx in 0..visible_pinned.len() {
                let row = idx / PINNED_COLS;
                let col = idx % PINNED_COLS;
                let cx = PANEL_PAD + col as f32 * (PINNED_CELL_WIDTH + cell_gap_x);
                let cy = grid_start_y + row as f32 * (PINNED_CELL_HEIGHT + cell_gap_y);
                let cell = Rect::new(cx, cy, PINNED_CELL_WIDTH, PINNED_CELL_HEIGHT);
                if cell.bottom() >= all_apps_viewport.y - 2.0
                    && cell.y <= all_apps_viewport.bottom() + 2.0
                {
                    let icon = Rect::new(
                        cx + (PINNED_CELL_WIDTH - PINNED_ICON_SIZE) * 0.5,
                        cy + 10.0,
                        PINNED_ICON_SIZE,
                        PINNED_ICON_SIZE,
                    );
                    pinned_cells.push((idx, cell, icon));
                }
            }
        }

        // Scrollable A-Z All Apps list with alphabetical section headers & quick-pin buttons
        let visible_all = self.visible_all_apps();
        let mut all_entries: Vec<(f32, Result<usize, char>)> = Vec::new();
        let mut cur_y = 0.0f32;
        let mut last_letter: Option<char> = None;
        for (idx, app) in visible_all.iter().enumerate() {
            let first = app
                .name
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| {
                    let up = c.to_ascii_uppercase();
                    if up.is_ascii_alphabetic() {
                        up
                    } else {
                        '#'
                    }
                })
                .unwrap_or('#');
            if last_letter != Some(first) {
                all_entries.push((cur_y, Err(first)));
                cur_y += ALL_APPS_HEADER_HEIGHT;
                last_letter = Some(first);
            }
            all_entries.push((cur_y, Ok(idx)));
            cur_y += ALL_APPS_ROW_HEIGHT;
        }
        let all_max_scroll = (cur_y - all_apps_viewport.height).max(0.0);
        let max_scroll = match active_view {
            LaunchpadViewMode::Pinned => pinned_max_scroll,
            LaunchpadViewMode::AllApps => all_max_scroll,
        };
        let scroll = self.scroll_offset.clamp(0.0, max_scroll);

        let mut all_apps_headers = Vec::new();
        let mut all_apps_rows = Vec::new();
        if active_view == LaunchpadViewMode::AllApps {
            for (y_off, entry) in all_entries {
                match entry {
                    Err(ch) => {
                        let hr = Rect::new(
                            all_apps_viewport.x + 8.0,
                            all_apps_viewport.y + y_off - scroll,
                            all_apps_viewport.width - 16.0,
                            ALL_APPS_HEADER_HEIGHT,
                        );
                        if hr.y >= all_apps_viewport.y - 2.0
                            && hr.bottom() <= all_apps_viewport.bottom() + 2.0
                        {
                            all_apps_headers.push((ch, hr));
                        }
                    }
                    Ok(idx) => {
                        let ry = all_apps_viewport.y + y_off - scroll;
                        let row = Rect::new(
                            all_apps_viewport.x,
                            ry,
                            all_apps_viewport.width,
                            ALL_APPS_ROW_HEIGHT - 4.0,
                        );
                        if row.y >= all_apps_viewport.y - 1.0
                            && row.bottom() <= all_apps_viewport.bottom() + 1.0
                        {
                            let pin_w = 60.0;
                            let pin_h = 24.0;
                            let pin_rect = Rect::new(
                                row.right() - pin_w - 8.0,
                                row.y + (row.height - pin_h) * 0.5,
                                pin_w,
                                pin_h,
                            );
                            all_apps_rows.push((idx, row, pin_rect));
                        }
                    }
                }
            }
        }

        // Bottom bar controls: User Account + Settings pill left, 4 Quick Folders middle, 4 Power icons right
        let pill_h = 36.0;
        let pill_y = bottom_bar.y + (BOTTOM_BAR_HEIGHT - pill_h) * 0.5;
        let settings_button = Rect::new(bottom_bar.x, pill_y, 152.0, pill_h);

        let folder_size = 34.0;
        let folder_gap = 6.0;
        let folder_y = bottom_bar.y + (BOTTOM_BAR_HEIGHT - folder_size) * 0.5;
        let mut fx = settings_button.right() + 10.0;
        let mut quick_folders = Vec::with_capacity(QuickFolderKind::ALL.len());
        for folder in QuickFolderKind::ALL {
            quick_folders.push((folder, Rect::new(fx, folder_y, folder_size, folder_size)));
            fx += folder_size + folder_gap;
        }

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
            refresh_button,
            section_header,
            segment_track,
            segment_pinned,
            segment_all_apps,
            active_view,
            pinned_cells,
            all_apps_viewport,
            all_apps_headers,
            all_apps_rows,
            max_scroll,
            bottom_bar,
            settings_button,
            quick_folders,
            power_buttons,
        }
    }

    pub fn begin_drag(&mut self, x: f32, y: f32) {
        if self.context_menu.is_some() || !self.query.trim().is_empty() {
            return;
        }
        let layout = self.build_layout();
        if layout.active_view == LaunchpadViewMode::Pinned {
            if let Some(LaunchpadHitTarget::PinnedApp(idx)) = layout.hit_test(x, y) {
                self.drag_state = Some(LaunchpadDragState {
                    src_idx: idx,
                    start_pos: [x, y],
                    moved: false,
                    target_idx: Some(idx),
                });
            }
        }
    }

    pub fn end_drag(&mut self) -> Option<PopupAction> {
        let drag = self.drag_state.take()?;
        if !drag.moved {
            return None;
        }
        if let Some(dst) = drag.target_idx {
            if dst != drag.src_idx
                && drag.src_idx < self.pinned_apps.len()
                && dst < self.pinned_apps.len()
            {
                let item = self.pinned_apps.remove(drag.src_idx);
                self.pinned_apps.insert(dst, item);
                self.selected_index = dst;
                return Some(PopupAction::SaveLaunchpadPins(self.pinned_paths()));
            }
        }
        Some(PopupAction::None)
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        if let Some(menu) = self.context_menu.as_mut() {
            menu.hovered_idx = menu.hit_test(x, y);
            return;
        }
        let layout = self.build_layout();
        self.hovered = layout.hit_test(x, y);
        if let Some(drag) = self.drag_state.as_mut() {
            let dist = ((x - drag.start_pos[0]).powi(2) + (y - drag.start_pos[1]).powi(2)).sqrt();
            if dist >= 8.0 {
                drag.moved = true;
            }
            if drag.moved {
                if let Some(LaunchpadHitTarget::PinnedApp(idx)) = self.hovered {
                    drag.target_idx = Some(idx);
                }
            }
        }
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        if self.context_menu.is_some() {
            return;
        }
        let layout = self.build_layout();
        self.scroll_target = (self.scroll_target - delta_y * 48.0).clamp(0.0, layout.max_scroll);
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

    /// Open a floating right-click context menu for an app inside Launchpad.
    pub fn handle_right_click(&mut self, x: f32, y: f32) -> PopupAction {
        self.drag_state = None;
        self.pending_power_confirm = None;
        let layout = self.build_layout();
        let app_opt = match layout.hit_test(x, y) {
            Some(LaunchpadHitTarget::PinnedApp(idx)) => {
                self.visible_pinned().get(idx).copied().cloned()
            }
            Some(LaunchpadHitTarget::AllAppRow(idx))
            | Some(LaunchpadHitTarget::AllAppQuickPin(idx)) => {
                self.visible_all_apps().get(idx).copied().cloned()
            }
            _ => None,
        };
        let Some(app) = app_opt else {
            self.context_menu = None;
            return PopupAction::None;
        };

        let in_start = self.is_pinned_in_start(&app.path);
        let is_top_pin = self
            .pinned_apps
            .first()
            .is_some_and(|first| first.path.eq_ignore_ascii_case(&app.path));
        let in_dock = self.is_pinned_in_dock(&app.path);

        let mut items = vec![
            (LaunchpadMenuAction::Open, "Open".to_string()),
            (
                LaunchpadMenuAction::RunAsAdmin,
                "Run as Administrator".to_string(),
            ),
            (
                LaunchpadMenuAction::TogglePinStart,
                if in_start {
                    "Unpin from Start".to_string()
                } else {
                    "Pin to Start".to_string()
                },
            ),
        ];
        if in_start && !is_top_pin {
            items.push((LaunchpadMenuAction::MoveToTop, "Move to Top".to_string()));
        }
        items.push((
            LaunchpadMenuAction::TogglePinDock,
            if in_dock {
                "Unpin from Dock".to_string()
            } else {
                "Pin to Dock".to_string()
            },
        ));
        items.push((
            LaunchpadMenuAction::OpenFileLocation,
            "Open File Location".to_string(),
        ));
        items.push((LaunchpadMenuAction::CopyPath, "Copy Path".to_string()));
        items.push((LaunchpadMenuAction::Properties, "Properties".to_string()));
        items.push((LaunchpadMenuAction::Uninstall, "Uninstall".to_string()));

        self.context_menu = Some(LaunchpadContextMenu {
            app,
            anchor: [x, y],
            items,
            hovered_idx: None,
        });
        PopupAction::None
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        if let Some(menu) = self.context_menu.take() {
            if let Some(idx) = menu.hit_test(x, y) {
                if let Some((menu_action, _)) = menu.items.get(idx) {
                    return match menu_action {
                        LaunchpadMenuAction::Open => PopupAction::LaunchApp {
                            path: menu.app.path,
                            args: None,
                        },
                        LaunchpadMenuAction::RunAsAdmin => {
                            PopupAction::RunAsAdmin(menu.app.path)
                        }
                        LaunchpadMenuAction::TogglePinStart => {
                            let paths = self.toggle_pin_in_start(menu.app);
                            PopupAction::SaveLaunchpadPins(paths)
                        }
                        LaunchpadMenuAction::MoveToTop => {
                            if let Some(paths) = self.move_pinned_to_top(&menu.app.path) {
                                PopupAction::SaveLaunchpadPins(paths)
                            } else {
                                PopupAction::None
                            }
                        }
                        LaunchpadMenuAction::TogglePinDock => {
                            PopupAction::TogglePinToDockByPath(menu.app.path)
                        }
                        LaunchpadMenuAction::OpenFileLocation => {
                            PopupAction::OpenFileLocation(menu.app.path)
                        }
                        LaunchpadMenuAction::CopyPath => {
                            PopupAction::CopyToClipboard(menu.app.path)
                        }
                        LaunchpadMenuAction::Properties => {
                            PopupAction::ShowFileProperties(menu.app.path)
                        }
                        LaunchpadMenuAction::Uninstall => {
                            PopupAction::OpenUrl("ms-settings:appsfeatures".to_string())
                        }
                    };
                }
            }
            return PopupAction::None;
        }

        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(LaunchpadHitTarget::RefreshIndex) => {
                self.pending_power_confirm = None;
                PopupAction::RefreshLaunchpadIndex
            }
            Some(LaunchpadHitTarget::TogglePinned) => {
                self.pending_power_confirm = None;
                self.view_mode = LaunchpadViewMode::Pinned;
                self.selected_zone = LaunchpadFocusZone::PinnedGrid;
                self.selected_index = 0;
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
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
            Some(LaunchpadHitTarget::AllAppQuickPin(idx)) => {
                self.pending_power_confirm = None;
                if let Some(app) = self.visible_all_apps().get(idx).copied().cloned() {
                    let paths = self.toggle_pin_in_start(app);
                    PopupAction::SaveLaunchpadPins(paths)
                } else {
                    PopupAction::None
                }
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
            Some(LaunchpadHitTarget::QuickFolder(folder)) => {
                self.pending_power_confirm = None;
                PopupAction::OpenPath(folder.resolve_target())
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
        if self.context_menu.is_some() && matches!(key, PopupKey::Escape) {
            self.context_menu = None;
            return PopupAction::None;
        }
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
            PopupKey::Char(_) | PopupKey::CtrlEnter => PopupAction::None,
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

        // Refresh Index icon button next to search pill
        let refresh_hov = self.hovered == Some(LaunchpadHitTarget::RefreshIndex);
        dl.push_solid(
            layout.refresh_button,
            if refresh_hov {
                theme.card_hover_bg
            } else {
                theme.input_bg
            },
            layout.refresh_button.height * 0.5,
        );
        dl.push_icon(
            Rect::new(
                layout.refresh_button.center_x() - 7.5,
                layout.refresh_button.center_y() - 7.5,
                15.0,
                15.0,
            ),
            SfIconKind::PowerRestart,
            if refresh_hov {
                theme.text_primary
            } else {
                theme.text_secondary
            },
        );

        // Section header title
        let header_title = match layout.active_view {
            LaunchpadViewMode::Pinned => format!("Pinned ({})", self.visible_pinned().len()),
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
                        let is_drag_target = self
                            .drag_state
                            .is_some_and(|d| d.moved && d.target_idx == Some(idx) && d.src_idx != idx);

                        if is_drag_target {
                            dl.push_bordered(cell, theme.accent_soft, theme.accent, 1.5, 14.0);
                        } else if is_selected {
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
                    for &(letter, hrect) in &layout.all_apps_headers {
                        dl.push_text(TextDrawItem::new(
                            hrect,
                            letter.to_string(),
                            11.0,
                            theme.accent,
                            TextAlign::Left,
                            TextWeight::Bold,
                        ));
                    }
                    for &(idx, row, pin_rect) in &layout.all_apps_rows {
                        let is_selected = self.selected_zone == LaunchpadFocusZone::AllAppsList
                            && self.selected_index == idx;
                        let is_row_hovered =
                            self.hovered == Some(LaunchpadHitTarget::AllAppRow(idx));
                        let is_pin_hovered =
                            self.hovered == Some(LaunchpadHitTarget::AllAppQuickPin(idx));
                        if is_selected {
                            dl.push_solid(row, theme.accent_soft, 10.0);
                        } else if is_row_hovered || is_pin_hovered {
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
                                    (row.width - 172.0).max(80.0),
                                    row.height,
                                ),
                                app.name.clone(),
                                13.0,
                                theme.text_primary,
                                TextAlign::Left,
                                TextWeight::Medium,
                            ));
                            let pinned = self.is_pinned_in_start(&app.path);
                            if is_row_hovered || is_pin_hovered || pinned {
                                let pin_bg = if is_pin_hovered {
                                    theme.accent
                                } else if pinned {
                                    theme.accent_soft
                                } else {
                                    theme.card_bg
                                };
                                dl.push_solid(pin_rect, pin_bg, pin_rect.height * 0.5);
                                dl.push_text(TextDrawItem::new(
                                    pin_rect,
                                    if pinned { "Pinned" } else { "+ Pin" },
                                    10.5,
                                    if is_pin_hovered || pinned {
                                        theme.text_primary
                                    } else {
                                        theme.text_secondary
                                    },
                                    TextAlign::Center,
                                    TextWeight::SemiBold,
                                ));
                            } else {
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

        // 4 Quick Folder circular icon buttons in bottom bar (Explorer, Documents, Downloads, Pictures)
        for &(folder, rect) in &layout.quick_folders {
            let is_hov = self.hovered == Some(LaunchpadHitTarget::QuickFolder(folder));
            dl.push_solid(
                rect,
                if is_hov {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                },
                rect.height * 0.5,
            );
            dl.push_icon(
                Rect::new(rect.center_x() - 7.5, rect.center_y() - 7.5, 15.0, 15.0),
                folder.icon(),
                if is_hov {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
            );
            if is_hov {
                let tip = Rect::new(rect.center_x() - 36.0, rect.y - 24.0, 72.0, 20.0);
                dl.push_overlay_solid(tip, [0.06, 0.07, 0.10, 0.92], 6.0);
                dl.push_overlay_text(TextDrawItem::new(
                    tip,
                    folder.label(),
                    10.0,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::Medium,
                ));
            }
        }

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

        // Floating right-click context menu overlay (drawn in overlay layer above all icons/text)
        if let Some(menu) = &self.context_menu {
            let mr = menu.menu_rect();
            dl.push_overlay_solid(
                Rect::new(mr.x + 2.0, mr.y + 4.0, mr.width, mr.height),
                [0.0, 0.0, 0.0, 0.48],
                12.0,
            );
            dl.push_overlay_bordered(
                mr,
                [0.09, 0.10, 0.14, 0.97],
                theme.border_color,
                1.0,
                12.0,
            );
            for (idx, item_rect) in menu.item_rects() {
                if let Some((action, label)) = menu.items.get(idx) {
                    let is_hov = menu.hovered_idx == Some(idx);
                    let is_danger = *action == LaunchpadMenuAction::Uninstall;
                    if is_hov {
                        dl.push_overlay_solid(
                            item_rect,
                            if is_danger {
                                theme.danger_soft
                            } else {
                                theme.accent_soft
                            },
                            8.0,
                        );
                    }
                    dl.push_overlay_text(TextDrawItem::new(
                        Rect::new(
                            item_rect.x + 10.0,
                            item_rect.y,
                            item_rect.width - 20.0,
                            item_rect.height,
                        ),
                        label.clone(),
                        12.0,
                        if is_danger && is_hov {
                            theme.danger
                        } else {
                            theme.text_primary
                        },
                        TextAlign::Left,
                        TextWeight::Medium,
                    ));
                }
            }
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
        assert_eq!(lp.visible_pinned().len(), 20); // unlimited scrollable pinned grid
        assert_eq!(layout.pinned_cells.len(), 20);
        assert!(layout.max_scroll > 0.0);
        assert_eq!(layout.pinned_cells[0].1.width, 88.0);
        assert_eq!(layout.pinned_cells[0].1.height, 86.0);
        assert_eq!(layout.pinned_cells[0].2.width, 42.0);
        assert_eq!(layout.pinned_cells[0].2.height, 42.0);
        assert_eq!(layout.power_buttons.len(), 4);

        let dl = lp.build_draw_list(&PopupTheme::default());
        assert_eq!(dl.app_icons.len(), 20);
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

    #[test]
    fn right_click_context_menu_supports_unpin_move_to_top_dock_pin_and_actions() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        let (_, cell2, _) = layout.pinned_cells[2];

        // Right-click 3rd pinned app opens floating context menu
        lp.handle_right_click(cell2.center_x(), cell2.center_y());
        let menu = lp.context_menu.clone().expect("context menu should open");
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::TogglePinStart));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::MoveToTop));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::TogglePinDock));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::RunAsAdmin));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::OpenFileLocation));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::CopyPath));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::Properties));
        assert!(menu.items.iter().any(|(a, _)| *a == LaunchpadMenuAction::Uninstall));

        // Click Move to Top
        let move_idx = menu
            .items
            .iter()
            .position(|(a, _)| *a == LaunchpadMenuAction::MoveToTop)
            .unwrap();
        let move_rect = menu.item_rects()[move_idx].1;
        let action = lp.handle_click(move_rect.center_x(), move_rect.center_y());
        assert!(matches!(action, PopupAction::SaveLaunchpadPins(_)));
        assert_eq!(lp.pinned_apps[0].name, "Pinned 02");
        assert!(lp.context_menu.is_none());

        // Right-click top app and Unpin from Start
        let layout2 = lp.build_layout();
        let (_, cell0, _) = layout2.pinned_cells[0];
        lp.handle_right_click(cell0.center_x(), cell0.center_y());
        let menu2 = lp.context_menu.clone().unwrap();
        let unpin_idx = menu2
            .items
            .iter()
            .position(|(a, _)| *a == LaunchpadMenuAction::TogglePinStart)
            .unwrap();
        let unpin_rect = menu2.item_rects()[unpin_idx].1;
        let count_before = lp.pinned_apps.len();
        let unpin_action = lp.handle_click(unpin_rect.center_x(), unpin_rect.center_y());
        assert!(matches!(unpin_action, PopupAction::SaveLaunchpadPins(_)));
        assert_eq!(lp.pinned_apps.len(), count_before - 1);
    }

    #[test]
    fn unlimited_pinned_scroll_drag_reorder_quick_pin_and_folders_work() {
        let mut lp = sample_launchpad();
        for i in 10..26 {
            lp.pinned_apps
                .push(LaunchpadApp::new(format!("Extra {i}"), format!("C:\\Extra{i}.exe")));
        }
        let layout = lp.build_layout();
        assert!(layout.max_scroll > 0.0);

        // Drag pinned app 0 onto pinned app 2
        let (_, c0, _) = layout.pinned_cells[0];
        let (_, c2, _) = layout.pinned_cells[2];
        let first_name = lp.pinned_apps[0].name.clone();
        lp.begin_drag(c0.center_x(), c0.center_y());
        lp.handle_pointer_move(c2.center_x(), c2.center_y());
        let drag_action = lp.end_drag();
        assert!(matches!(drag_action, Some(PopupAction::SaveLaunchpadPins(_))));
        assert_eq!(lp.pinned_apps[2].name, first_name);

        // Switch to All Apps: verify A-Z headers and quick-pin toggle
        lp.view_mode = LaunchpadViewMode::AllApps;
        let all_layout = lp.build_layout();
        assert!(!all_layout.all_apps_headers.is_empty());
        let (_, _, pin_rect) = all_layout.all_apps_rows[0];
        let pin_action = lp.handle_click(pin_rect.center_x(), pin_rect.center_y());
        assert!(matches!(pin_action, PopupAction::SaveLaunchpadPins(_)));

        // Quick folder & refresh index buttons
        let (_, explorer_rect) = all_layout.quick_folders[0];
        assert!(matches!(
            lp.handle_click(explorer_rect.center_x(), explorer_rect.center_y()),
            PopupAction::OpenPath(_)
        ));
        assert_eq!(
            lp.handle_click(
                all_layout.refresh_button.center_x(),
                all_layout.refresh_button.center_y()
            ),
            PopupAction::RefreshLaunchpadIndex
        );
    }
}
