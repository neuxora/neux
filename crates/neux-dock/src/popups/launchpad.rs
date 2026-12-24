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

use super::{on_color, type_scale, with_alpha,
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

/// User-created folder grouping multiple pinned apps in Launchpad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadFolder {
    pub id: String,
    pub name: String,
    pub app_paths: Vec<String>,
}

/// Slot in the Pinned grid: either a user folder or a standalone pinned app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinnedGridSlot {
    /// Index into `LaunchpadState::folders`.
    Folder(usize),
    /// Index into `LaunchpadState::pinned_apps`.
    App(usize),
}

/// Pure computed geometry for the inline expanded folder overlay inside Launchpad.
#[derive(Debug, Clone)]
pub struct FolderOverlayLayout {
    pub folder_id: String,
    pub folder_name: String,
    pub card_rect: Rect,
    pub header_rect: Rect,
    pub close_button: Rect,
    /// `(app_index_in_folder, cell_rect, icon_rect, remove_button_rect)`
    pub app_cells: Vec<(usize, Rect, Rect, Rect)>,
}

/// Active drag-to-reorder / drag-to-folder state for Pinned apps in Launchpad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchpadDragState {
    pub src_idx: usize,
    pub start_pos: [f32; 2],
    pub moved: bool,
    pub target_idx: Option<usize>,
    pub target_folder_idx: Option<usize>,
    pub center_overlap: bool,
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
    PinnedFolder(usize),
    FolderApp(usize),
    FolderAppRemove(usize),
    FolderClose,
    FolderCardBackground,
    FolderBackdrop,
    AllAppRow(usize),
    AllAppQuickPin(usize),
    SettingsButton,
    QuickFolder(QuickFolderKind),
    QuitNeuxButton,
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
    pub pinned_slots: Vec<PinnedGridSlot>,
    pub pinned_cells: Vec<(usize, Rect, Rect)>, // (slot_index, cell_rect, icon_rect)
    pub folder_overlay: Option<FolderOverlayLayout>,
    pub all_apps_viewport: Rect,
    pub all_apps_headers: Vec<(char, Rect)>,
    pub all_apps_rows: Vec<(usize, Rect, Rect)>, // (filtered_index, row_rect, quick_pin_rect)
    pub max_scroll: f32,
    pub bottom_bar: Rect,
    pub settings_button: Rect,
    pub quick_folders: Vec<(QuickFolderKind, Rect)>,
    pub quit_neux_button: Rect,
    pub power_buttons: Vec<(PowerAction, Rect)>,
}

impl LaunchpadLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<LaunchpadHitTarget> {
        if let Some(ov) = &self.folder_overlay {
            if ov.close_button.contains(x, y) {
                return Some(LaunchpadHitTarget::FolderClose);
            }
            for &(idx, cell, _, remove_rect) in &ov.app_cells {
                if remove_rect.contains(x, y) {
                    return Some(LaunchpadHitTarget::FolderAppRemove(idx));
                }
                if cell.contains(x, y) {
                    return Some(LaunchpadHitTarget::FolderApp(idx));
                }
            }
            if ov.card_rect.contains(x, y) {
                return Some(LaunchpadHitTarget::FolderCardBackground);
            }
            if self.bounds.contains(x, y) {
                return Some(LaunchpadHitTarget::FolderBackdrop);
            }
            return None;
        }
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
                    for &(slot_idx, cell, _) in &self.pinned_cells {
                        if cell.contains(x, y) {
                            return match self.pinned_slots.get(slot_idx) {
                                Some(PinnedGridSlot::Folder(fi)) => {
                                    Some(LaunchpadHitTarget::PinnedFolder(*fi))
                                }
                                Some(PinnedGridSlot::App(ai)) => {
                                    Some(LaunchpadHitTarget::PinnedApp(*ai))
                                }
                                None => None,
                            };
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
        if self.quit_neux_button.contains(x, y) {
            return Some(LaunchpadHitTarget::QuitNeuxButton);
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
    pub folders: Vec<LaunchpadFolder>,
    pub open_folder_id: Option<String>,
    pub all_apps: Vec<LaunchpadApp>,
    pub dock_pinned_paths: Vec<String>,
    pub view_mode: LaunchpadViewMode,
    pub scroll_offset: f32,
    pub scroll_target: f32,
    pub selected_zone: LaunchpadFocusZone,
    pub selected_index: usize,
    /// True only after active keyboard navigation (arrow keys / Tab / non-empty search).
    /// Reset to `false` on open and on pointer movement so cell 0 has no stuck background box.
    pub keyboard_nav_active: bool,
    pub hovered: Option<LaunchpadHitTarget>,
    pub pending_power_confirm: Option<PowerAction>,
    pub pending_quit_confirm: bool,
    pub context_menu: Option<LaunchpadContextMenu>,
    pub drag_state: Option<LaunchpadDragState>,
    pub user_display_name: Option<String>,
    pub user_avatar_path: Option<String>,
    /// Smooth sliding segmented-control pill progress (`0.0` = Pinned, `1.0` = All Apps).
    pub segment_anim: f32,
    pub segment_vel: f32,
    /// Horizontal view slide offset (logical px) when switching between Pinned and All Apps.
    pub view_slide_offset: f32,
    pub view_slide_vel: f32,
    /// Smooth zoom/fade progress (`0.0` -> `1.0`) for the inline folder overlay.
    pub folder_anim: f32,
    pub folder_vel: f32,
    /// Smoothly gliding hover/selection highlight rectangle in Pinned / All Apps.
    pub hover_highlight_rect: Option<Rect>,
}

impl Default for LaunchpadState {
    fn default() -> Self {
        Self {
            query: String::new(),
            pinned_apps: Vec::new(),
            folders: Vec::new(),
            open_folder_id: None,
            all_apps: Vec::new(),
            dock_pinned_paths: Vec::new(),
            view_mode: LaunchpadViewMode::Pinned,
            scroll_offset: 0.0,
            scroll_target: 0.0,
            selected_zone: LaunchpadFocusZone::PinnedGrid,
            selected_index: 0,
            keyboard_nav_active: false,
            hovered: None,
            pending_power_confirm: None,
            pending_quit_confirm: false,
            context_menu: None,
            drag_state: None,
            user_display_name: None,
            user_avatar_path: None,
            segment_anim: 0.0,
            segment_vel: 0.0,
            view_slide_offset: 0.0,
            view_slide_vel: 0.0,
            folder_anim: 0.0,
            folder_vel: 0.0,
            hover_highlight_rect: None,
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
        self.keyboard_nav_active = false;
        self.hovered = None;
        self.pending_power_confirm = None;
        self.pending_quit_confirm = false;
        self.context_menu = None;
        self.drag_state = None;
        self.open_folder_id = None;
        self.segment_anim = if self.view_mode == LaunchpadViewMode::AllApps {
            1.0
        } else {
            0.0
        };
        self.segment_vel = 0.0;
        self.view_slide_offset = 0.0;
        self.view_slide_vel = 0.0;
        self.folder_anim = 0.0;
        self.folder_vel = 0.0;
        self.hover_highlight_rect = None;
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

    /// True if `path` currently belongs to any user folder in `self.folders`.
    pub fn is_path_in_any_folder(&self, path: &str) -> bool {
        self.folders.iter().any(|f| {
            f.app_paths
                .iter()
                .any(|p| p.eq_ignore_ascii_case(path))
        })
    }

    /// Look up app metadata by path across pinned and all indexed apps.
    pub fn app_for_path(&self, path: &str) -> Option<&LaunchpadApp> {
        self.pinned_apps
            .iter()
            .find(|a| a.path.eq_ignore_ascii_case(path))
            .or_else(|| {
                self.all_apps
                    .iter()
                    .find(|a| a.path.eq_ignore_ascii_case(path))
            })
    }

    /// Display name for a path stored in a folder (falls back to file stem).
    pub fn display_name_for_path(&self, path: &str) -> String {
        if let Some(app) = self.app_for_path(path) {
            return app.name.clone();
        }
        Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(path)
            .to_string()
    }

    /// Ordered slots rendered in the Pinned grid: user folders first, followed by
    /// standalone pinned apps not inside any folder (or all matching apps during search).
    pub fn visible_pinned_slots(&self) -> Vec<PinnedGridSlot> {
        let q = self.query.trim().to_lowercase();
        let mut slots = Vec::with_capacity(self.folders.len() + self.pinned_apps.len());
        if q.is_empty() {
            for (fi, folder) in self.folders.iter().enumerate() {
                if !folder.app_paths.is_empty() {
                    slots.push(PinnedGridSlot::Folder(fi));
                }
            }
            for (ai, app) in self.pinned_apps.iter().enumerate() {
                if !self.is_path_in_any_folder(&app.path) {
                    slots.push(PinnedGridSlot::App(ai));
                }
            }
        } else {
            for (fi, folder) in self.folders.iter().enumerate() {
                if !folder.app_paths.is_empty() && folder.name.to_lowercase().contains(&q) {
                    slots.push(PinnedGridSlot::Folder(fi));
                }
            }
            for (ai, app) in self.pinned_apps.iter().enumerate() {
                if app.name.to_lowercase().contains(&q) {
                    slots.push(PinnedGridSlot::App(ai));
                }
            }
        }
        slots
    }

    /// Create a new folder combining `target_app_idx` and `src_app_idx` from `self.pinned_apps`.
    pub fn create_folder_from_apps(
        &mut self,
        target_app_idx: usize,
        src_app_idx: usize,
    ) -> Option<Vec<LaunchpadFolder>> {
        if target_app_idx == src_app_idx
            || target_app_idx >= self.pinned_apps.len()
            || src_app_idx >= self.pinned_apps.len()
        {
            return None;
        }
        let target_app = &self.pinned_apps[target_app_idx];
        let src_app = &self.pinned_apps[src_app_idx];
        if target_app.path.eq_ignore_ascii_case(&src_app.path) {
            return None;
        }

        // Derive a clean default folder name (shared non-generic category, else "Folder" / "Folder N")
        let base_name = if !target_app.category.eq_ignore_ascii_case("Apps")
            && target_app.category.eq_ignore_ascii_case(&src_app.category)
        {
            target_app.category.clone()
        } else {
            "Folder".to_string()
        };
        let mut name = base_name.clone();
        let mut suffix = 2usize;
        while self
            .folders
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&name))
        {
            name = format!("{base_name} {suffix}");
            suffix += 1;
        }

        let mut id_num = self.folders.len() + 1;
        let mut id = format!("folder-{id_num}");
        while self.folders.iter().any(|f| f.id == id) {
            id_num += 1;
            id = format!("folder-{id_num}");
        }

        let target_path = target_app.path.clone();
        let src_path = src_app.path.clone();
        self.folders.push(LaunchpadFolder {
            id,
            name,
            app_paths: vec![target_path, src_path],
        });
        self.clamp_selection();
        Some(self.folders.clone())
    }

    /// Add an app path to an existing folder (deduplicated).
    pub fn add_app_to_folder(
        &mut self,
        folder_idx: usize,
        app_path: &str,
    ) -> Option<Vec<LaunchpadFolder>> {
        let folder = self.folders.get_mut(folder_idx)?;
        if folder
            .app_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(app_path))
        {
            return None;
        }
        folder.app_paths.push(app_path.to_string());
        self.clamp_selection();
        Some(self.folders.clone())
    }

    /// Remove an app from a folder. Auto-dissolves the folder when <= 1 app remains.
    pub fn remove_app_from_folder(
        &mut self,
        folder_id: &str,
        app_path: &str,
    ) -> Option<Vec<LaunchpadFolder>> {
        let fi = self.folders.iter().position(|f| f.id == folder_id)?;
        let before = self.folders[fi].app_paths.len();
        self.folders[fi]
            .app_paths
            .retain(|p| !p.eq_ignore_ascii_case(app_path));
        if self.folders[fi].app_paths.len() == before {
            return None;
        }
        if self.folders[fi].app_paths.len() <= 1 {
            self.folders.remove(fi);
            if self.open_folder_id.as_deref() == Some(folder_id) {
                self.open_folder_id = None;
            }
        }
        self.clamp_selection();
        Some(self.folders.clone())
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
        let pinned_slots = self.visible_pinned_slots();
        let pinned_rows_count = pinned_slots.len().div_ceil(PINNED_COLS);
        let pinned_total_h = if pinned_rows_count == 0 {
            0.0
        } else {
            pinned_rows_count as f32 * PINNED_CELL_HEIGHT
                + (pinned_rows_count.saturating_sub(1)) as f32 * cell_gap_y
        };
        let pinned_max_scroll = (pinned_total_h - content_h).max(0.0);

        let mut pinned_cells = Vec::with_capacity(pinned_slots.len());
        if active_view == LaunchpadViewMode::Pinned {
            let scroll = self.scroll_offset.clamp(0.0, pinned_max_scroll);
            let grid_start_y = if pinned_max_scroll <= 0.5 {
                content_top + ((content_h - pinned_total_h).max(0.0) * 0.15)
            } else {
                content_top - scroll
            };
            for idx in 0..pinned_slots.len() {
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

        // Inline expanded folder overlay geometry (centered inside content viewport)
        let folder_overlay = self.open_folder_id.as_deref().and_then(|fid| {
            let folder = self.folders.iter().find(|f| f.id == fid)?;
            let card_rect = all_apps_viewport.inset(24.0, 6.0);
            let header_rect = Rect::new(card_rect.x + 16.0, card_rect.y + 10.0, card_rect.width - 66.0, 32.0);
            let close_button = Rect::new(card_rect.right() - 40.0, card_rect.y + 13.0, 26.0, 26.0);

            let cols = 4usize;
            let cell_w = 104.0;
            let cell_h = 88.0;
            let grid_inner_w = card_rect.width - 32.0;
            let gap_x = ((grid_inner_w - cols as f32 * cell_w) / (cols as f32 - 1.0)).max(6.0);
            let gap_y = 10.0;
            let start_x = card_rect.x + 16.0;
            let start_y = header_rect.bottom() + 10.0;
            let max_y = card_rect.bottom() - 28.0;

            let mut app_cells = Vec::with_capacity(folder.app_paths.len());
            for (idx, _) in folder.app_paths.iter().enumerate() {
                let row = idx / cols;
                let col = idx % cols;
                let cx = start_x + col as f32 * (cell_w + gap_x);
                let cy = start_y + row as f32 * (cell_h + gap_y);
                let cell = Rect::new(cx, cy, cell_w, cell_h);
                if cell.bottom() <= max_y + 4.0 {
                    let icon = Rect::new(
                        cx + (cell_w - PINNED_ICON_SIZE) * 0.5,
                        cy + 10.0,
                        PINNED_ICON_SIZE,
                        PINNED_ICON_SIZE,
                    );
                    let remove_rect = Rect::new(cell.right() - 22.0, cell.y + 4.0, 18.0, 18.0);
                    app_cells.push((idx, cell, icon, remove_rect));
                }
            }

            Some(FolderOverlayLayout {
                folder_id: folder.id.clone(),
                folder_name: folder.name.clone(),
                card_rect,
                header_rect,
                close_button,
                app_cells,
            })
        });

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

        // Bottom bar controls (564px inner width):
        // Left: User Account + Settings pill (132px), 4 Quick Folders (143px),
        // Right: Quit Neux pill (92px) + 4 Power icons (154px), with 23px breathing gap.
        let pill_h = 34.0;
        let pill_y = bottom_bar.y + (BOTTOM_BAR_HEIGHT - pill_h) * 0.5;
        let settings_button = Rect::new(bottom_bar.x, pill_y, 132.0, pill_h);

        let folder_size = 32.0;
        let folder_gap = 5.0;
        let folder_y = bottom_bar.y + (BOTTOM_BAR_HEIGHT - folder_size) * 0.5;
        let mut fx = settings_button.right() + 10.0;
        let mut quick_folders = Vec::with_capacity(QuickFolderKind::ALL.len());
        for folder in QuickFolderKind::ALL {
            quick_folders.push((folder, Rect::new(fx, folder_y, folder_size, folder_size)));
            fx += folder_size + folder_gap;
        }

        let btn_size = 34.0;
        let power_gap = 6.0;
        let power_actions = [
            PowerAction::Lock,
            PowerAction::Sleep,
            PowerAction::Restart,
            PowerAction::Shutdown,
        ];
        let total_power_w = btn_size * 4.0 + power_gap * 3.0;
        let mut px = bottom_bar.right() - total_power_w;
        let quit_w = 92.0;
        let quit_neux_button = Rect::new(px - 10.0 - quit_w, pill_y, quit_w, pill_h);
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
            pinned_slots,
            pinned_cells,
            folder_overlay,
            all_apps_viewport,
            all_apps_headers,
            all_apps_rows,
            max_scroll,
            bottom_bar,
            settings_button,
            quick_folders,
            quit_neux_button,
            power_buttons,
        }
    }

    pub fn begin_drag(&mut self, x: f32, y: f32) {
        if self.context_menu.is_some()
            || self.open_folder_id.is_some()
            || !self.query.trim().is_empty()
        {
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
                    target_folder_idx: None,
                    center_overlap: false,
                });
            }
        }
    }

    pub fn end_drag(&mut self) -> Option<PopupAction> {
        let drag = self.drag_state.take()?;
        if !drag.moved {
            return None;
        }
        // Drop onto existing folder -> add app to that folder
        if let Some(fi) = drag.target_folder_idx {
            if let Some(app_path) = self.pinned_apps.get(drag.src_idx).map(|a| a.path.clone()) {
                if let Some(folders) = self.add_app_to_folder(fi, &app_path) {
                    return Some(PopupAction::SaveLaunchpadFolders(folders));
                }
            }
            return Some(PopupAction::None);
        }
        // Drop onto another pinned app
        if let Some(dst) = drag.target_idx {
            if dst != drag.src_idx
                && drag.src_idx < self.pinned_apps.len()
                && dst < self.pinned_apps.len()
            {
                if drag.center_overlap {
                    if let Some(folders) = self.create_folder_from_apps(dst, drag.src_idx) {
                        return Some(PopupAction::SaveLaunchpadFolders(folders));
                    }
                    return Some(PopupAction::None);
                }
                let item = self.pinned_apps.remove(drag.src_idx);
                self.pinned_apps.insert(dst, item);
                self.selected_index = dst;
                return Some(PopupAction::SaveLaunchpadPins(self.pinned_paths()));
            }
        }
        Some(PopupAction::None)
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        self.keyboard_nav_active = false;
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
                drag.target_folder_idx = None;
                drag.center_overlap = false;
                for &(slot_idx, cell, _) in &layout.pinned_cells {
                    if cell.contains(x, y) {
                        match layout.pinned_slots.get(slot_idx) {
                            Some(PinnedGridSlot::Folder(fi)) => {
                                drag.target_folder_idx = Some(*fi);
                                drag.target_idx = None;
                                drag.center_overlap = true;
                            }
                            Some(PinnedGridSlot::App(ai)) => {
                                drag.target_idx = Some(*ai);
                                drag.target_folder_idx = None;
                                let center_zone = cell.inset(20.0, 18.0);
                                drag.center_overlap =
                                    *ai != drag.src_idx && center_zone.contains(x, y);
                            }
                            None => {}
                        }
                        break;
                    }
                }
            }
        }
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        if self.context_menu.is_some() || self.open_folder_id.is_some() {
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

    /// Advance Launchpad spring animations (segmented pill slide, Pinned/All Apps horizontal
    /// view slide, folder overlay zoom/fade, and smooth hover/selection highlight glide).
    /// Returns `true` while any animation is still active; settles cleanly to `false` (0% CPU).
    pub fn step_anim(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        let mut active = false;

        // 1. Sliding segmented pill (0.0 = Pinned, 1.0 = All Apps)
        let seg_target = if self.effective_view_mode() == LaunchpadViewMode::AllApps {
            1.0
        } else {
            0.0
        };
        if (seg_target - self.segment_anim).abs() > 0.002 || self.segment_vel.abs() > 0.01 {
            let k = 360.0;
            let c = 38.0;
            let acc = k * (seg_target - self.segment_anim) - c * self.segment_vel;
            self.segment_vel += acc * dt;
            self.segment_anim += self.segment_vel * dt;
            if (seg_target - self.segment_anim).abs() <= 0.002 && self.segment_vel.abs() <= 0.01 {
                self.segment_anim = seg_target;
                self.segment_vel = 0.0;
            } else {
                active = true;
            }
        } else {
            self.segment_anim = seg_target;
            self.segment_vel = 0.0;
        }

        // 2. Horizontal view slide transition (decays to 0.0)
        if self.view_slide_offset.abs() > 0.35 || self.view_slide_vel.abs() > 1.0 {
            let k = 320.0;
            let c = 36.0;
            let acc = -k * self.view_slide_offset - c * self.view_slide_vel;
            self.view_slide_vel += acc * dt;
            self.view_slide_offset += self.view_slide_vel * dt;
            if self.view_slide_offset.abs() <= 0.35 && self.view_slide_vel.abs() <= 1.0 {
                self.view_slide_offset = 0.0;
                self.view_slide_vel = 0.0;
            } else {
                active = true;
            }
        } else {
            self.view_slide_offset = 0.0;
            self.view_slide_vel = 0.0;
        }

        // 3. Inline folder overlay zoom + fade spring (0.0 -> 1.0)
        let folder_target = if self.open_folder_id.is_some() {
            1.0
        } else {
            0.0
        };
        if (folder_target - self.folder_anim).abs() > 0.002 || self.folder_vel.abs() > 0.01 {
            let k = 380.0;
            let c = 36.0;
            let acc = k * (folder_target - self.folder_anim) - c * self.folder_vel;
            self.folder_vel += acc * dt;
            self.folder_anim = (self.folder_anim + self.folder_vel * dt).clamp(0.0, 1.05);
            if (folder_target - self.folder_anim).abs() <= 0.002 && self.folder_vel.abs() <= 0.01 {
                self.folder_anim = folder_target;
                self.folder_vel = 0.0;
            } else {
                active = true;
            }
        } else {
            self.folder_anim = folder_target;
            self.folder_vel = 0.0;
        }

        // 4. Smooth hover highlight glide across Pinned cells / All Apps rows
        let target_hover_rect = if self.open_folder_id.is_none() && self.drag_state.is_none() {
            let layout = self.build_layout();
            match (&self.hovered, layout.active_view) {
                (Some(LaunchpadHitTarget::PinnedApp(ai)), LaunchpadViewMode::Pinned) => layout
                    .pinned_cells
                    .iter()
                    .find(|&&(si, _, _)| {
                        layout.pinned_slots.get(si) == Some(&PinnedGridSlot::App(*ai))
                    })
                    .map(|&(_, cell, _)| cell),
                (Some(LaunchpadHitTarget::PinnedFolder(fi)), LaunchpadViewMode::Pinned) => layout
                    .pinned_cells
                    .iter()
                    .find(|&&(si, _, _)| {
                        layout.pinned_slots.get(si) == Some(&PinnedGridSlot::Folder(*fi))
                    })
                    .map(|&(_, cell, _)| cell),
                (
                    Some(LaunchpadHitTarget::AllAppRow(idx))
                    | Some(LaunchpadHitTarget::AllAppQuickPin(idx)),
                    LaunchpadViewMode::AllApps,
                ) => layout
                    .all_apps_rows
                    .iter()
                    .find(|&&(ri, _, _)| ri == *idx)
                    .map(|&(_, row, _)| row),
                _ => None,
            }
        } else {
            None
        };

        match (self.hover_highlight_rect, target_hover_rect) {
            (Some(cur), Some(tgt)) => {
                let alpha = 1.0 - (-24.0 * dt).exp();
                let next = Rect::new(
                    cur.x + (tgt.x - cur.x) * alpha,
                    cur.y + (tgt.y - cur.y) * alpha,
                    cur.width + (tgt.width - cur.width) * alpha,
                    cur.height + (tgt.height - cur.height) * alpha,
                );
                let settled = (next.x - tgt.x).abs() < 0.35
                    && (next.y - tgt.y).abs() < 0.35
                    && (next.width - tgt.width).abs() < 0.35
                    && (next.height - tgt.height).abs() < 0.35;
                if settled {
                    self.hover_highlight_rect = Some(tgt);
                } else {
                    self.hover_highlight_rect = Some(next);
                    active = true;
                }
            }
            (None, Some(tgt)) => {
                self.hover_highlight_rect = Some(tgt);
            }
            (_, None) => {
                self.hover_highlight_rect = None;
            }
        }

        active
    }

    /// Open a floating right-click context menu for an app inside Launchpad,
    /// or remove an app from an open folder overlay on right-click.
    pub fn handle_right_click(&mut self, x: f32, y: f32) -> PopupAction {
        self.drag_state = None;
        self.pending_power_confirm = None;
        let layout = self.build_layout();
        if let Some(ov) = &layout.folder_overlay {
            match layout.hit_test(x, y) {
                Some(LaunchpadHitTarget::FolderApp(idx))
                | Some(LaunchpadHitTarget::FolderAppRemove(idx)) => {
                    let path_opt = self
                        .folders
                        .iter()
                        .find(|f| f.id == ov.folder_id)
                        .and_then(|f| f.app_paths.get(idx))
                        .cloned();
                    if let Some(path) = path_opt {
                        if let Some(folders) = self.remove_app_from_folder(&ov.folder_id, &path) {
                            return PopupAction::SaveLaunchpadFolders(folders);
                        }
                    }
                }
                Some(LaunchpadHitTarget::FolderBackdrop) | Some(LaunchpadHitTarget::FolderClose) => {
                    self.open_folder_id = None;
                }
                _ => {}
            }
            return PopupAction::None;
        }
        let app_opt = match layout.hit_test(x, y) {
            Some(LaunchpadHitTarget::PinnedApp(idx)) => self.pinned_apps.get(idx).cloned(),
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
                if self.view_mode != LaunchpadViewMode::Pinned {
                    self.view_slide_offset = -44.0;
                    self.view_slide_vel = 0.0;
                    self.hover_highlight_rect = None;
                }
                self.view_mode = LaunchpadViewMode::Pinned;
                self.selected_zone = LaunchpadFocusZone::PinnedGrid;
                self.selected_index = 0;
                self.keyboard_nav_active = false;
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                PopupAction::None
            }
            Some(LaunchpadHitTarget::ToggleAllApps) => {
                self.pending_power_confirm = None;
                if self.view_mode != LaunchpadViewMode::AllApps {
                    self.view_slide_offset = 44.0;
                    self.view_slide_vel = 0.0;
                    self.hover_highlight_rect = None;
                }
                self.view_mode = LaunchpadViewMode::AllApps;
                self.selected_zone = LaunchpadFocusZone::AllAppsList;
                self.selected_index = 0;
                self.keyboard_nav_active = false;
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                PopupAction::None
            }
            Some(LaunchpadHitTarget::PinnedFolder(fi)) => {
                self.pending_power_confirm = None;
                self.pending_quit_confirm = false;
                if let Some(folder) = self.folders.get(fi) {
                    self.open_folder_id = Some(folder.id.clone());
                    self.folder_anim = 0.0;
                    self.folder_vel = 0.0;
                }
                PopupAction::None
            }
            Some(LaunchpadHitTarget::FolderApp(idx)) => {
                self.pending_power_confirm = None;
                let path_opt = self
                    .open_folder_id
                    .as_deref()
                    .and_then(|fid| self.folders.iter().find(|f| f.id == fid))
                    .and_then(|f| f.app_paths.get(idx))
                    .cloned();
                self.open_folder_id = None;
                path_opt
                    .map(|path| PopupAction::LaunchApp { path, args: None })
                    .unwrap_or(PopupAction::None)
            }
            Some(LaunchpadHitTarget::FolderAppRemove(idx)) => {
                self.pending_power_confirm = None;
                if let Some(fid) = self.open_folder_id.clone() {
                    let path_opt = self
                        .folders
                        .iter()
                        .find(|f| f.id == fid)
                        .and_then(|f| f.app_paths.get(idx))
                        .cloned();
                    if let Some(path) = path_opt {
                        if let Some(folders) = self.remove_app_from_folder(&fid, &path) {
                            return PopupAction::SaveLaunchpadFolders(folders);
                        }
                    }
                }
                PopupAction::None
            }
            Some(LaunchpadHitTarget::FolderClose) | Some(LaunchpadHitTarget::FolderBackdrop) => {
                self.open_folder_id = None;
                PopupAction::None
            }
            Some(LaunchpadHitTarget::FolderCardBackground) => PopupAction::None,
            Some(LaunchpadHitTarget::PinnedApp(idx)) => {
                self.pending_power_confirm = None;
                self.pinned_apps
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
                self.pending_quit_confirm = false;
                PopupAction::OpenPath(folder.resolve_target())
            }
            Some(LaunchpadHitTarget::QuitNeuxButton) => {
                self.pending_power_confirm = None;
                if self.pending_quit_confirm {
                    self.pending_quit_confirm = false;
                    PopupAction::QuitApp
                } else {
                    self.pending_quit_confirm = true;
                    PopupAction::None
                }
            }
            Some(LaunchpadHitTarget::PowerButton(action)) => {
                self.pending_quit_confirm = false;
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
                self.pending_quit_confirm = false;
                PopupAction::None
            }
        }
    }

    pub fn handle_key(&mut self, key: PopupKey) -> PopupAction {
        if self.context_menu.is_some() && matches!(key, PopupKey::Escape) {
            self.context_menu = None;
            return PopupAction::None;
        }
        if self.open_folder_id.is_some() && matches!(key, PopupKey::Escape) {
            self.open_folder_id = None;
            return PopupAction::None;
        }
        let pinned_slots = self.visible_pinned_slots();
        let pinned_len = pinned_slots.len();
        let all_len = self.visible_all_apps().len();

        match key {
            PopupKey::Escape => {
                if self.pending_power_confirm.is_some() || self.pending_quit_confirm {
                    self.pending_power_confirm = None;
                    self.pending_quit_confirm = false;
                    PopupAction::None
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.scroll_offset = 0.0;
                    self.scroll_target = 0.0;
                    self.selected_index = 0;
                    self.keyboard_nav_active = false;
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
                self.keyboard_nav_active = !self.query.trim().is_empty();
                self.clamp_selection();
                PopupAction::None
            }
            PopupKey::Char(ch) if !ch.is_control() => {
                self.query.push(ch);
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                self.pending_power_confirm = None;
                self.keyboard_nav_active = !self.query.trim().is_empty();
                self.clamp_selection();
                PopupAction::None
            }
            PopupKey::Left => {
                self.keyboard_nav_active = true;
                if self.selected_zone == LaunchpadFocusZone::PinnedGrid && pinned_len > 0 {
                    self.selected_index = self.selected_index.saturating_sub(1);
                }
                PopupAction::None
            }
            PopupKey::Right => {
                self.keyboard_nav_active = true;
                if self.selected_zone == LaunchpadFocusZone::PinnedGrid && pinned_len > 0 {
                    self.selected_index = (self.selected_index + 1).min(pinned_len - 1);
                }
                PopupAction::None
            }
            PopupKey::Down => {
                self.keyboard_nav_active = true;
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
                self.keyboard_nav_active = true;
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
            PopupKey::Enter => match self.selected_zone {
                LaunchpadFocusZone::PinnedGrid => match pinned_slots.get(self.selected_index) {
                    Some(PinnedGridSlot::Folder(fi)) => {
                        if let Some(folder) = self.folders.get(*fi) {
                            self.open_folder_id = Some(folder.id.clone());
                        }
                        PopupAction::None
                    }
                    Some(PinnedGridSlot::App(ai)) => self
                        .pinned_apps
                        .get(*ai)
                        .map(|app| PopupAction::LaunchApp {
                            path: app.path.clone(),
                            args: None,
                        })
                        .unwrap_or(PopupAction::None),
                    None => PopupAction::None,
                },
                LaunchpadFocusZone::AllAppsList => self
                    .visible_all_apps()
                    .get(self.selected_index)
                    .map(|app| PopupAction::LaunchApp {
                        path: app.path.clone(),
                        args: None,
                    })
                    .unwrap_or(PopupAction::None),
            },
            PopupKey::Tab => {
                if self.view_mode == LaunchpadViewMode::Pinned && all_len > 0 {
                    self.view_mode = LaunchpadViewMode::AllApps;
                    self.view_slide_offset = 44.0;
                    self.view_slide_vel = 0.0;
                    self.hover_highlight_rect = None;
                    self.selected_zone = LaunchpadFocusZone::AllAppsList;
                    self.selected_index = 0;
                    self.scroll_offset = 0.0;
                    self.scroll_target = 0.0;
                } else if pinned_len > 0 {
                    self.view_mode = LaunchpadViewMode::Pinned;
                    self.view_slide_offset = -44.0;
                    self.view_slide_vel = 0.0;
                    self.hover_highlight_rect = None;
                    self.selected_zone = LaunchpadFocusZone::PinnedGrid;
                    self.selected_index = 0;
                }
                PopupAction::None
            }
            PopupKey::Char(_) | PopupKey::CtrlEnter => PopupAction::None,
        }
    }

    fn clamp_selection(&mut self) {
        let pinned_len = self.visible_pinned_slots().len();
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
            type_scale::LABEL,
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
        if refresh_hov && self.context_menu.is_none() {
            push_launchpad_tooltip(&mut dl, layout.refresh_button, "Refresh Apps", true, theme);
        }

        // Section header title
        let header_title = match layout.active_view {
            LaunchpadViewMode::Pinned => format!("Pinned ({})", self.visible_pinned().len()),
            LaunchpadViewMode::AllApps => format!("All Apps ({})", self.visible_all_apps().len()),
        };
        dl.push_text(TextDrawItem::new(
            layout.section_header,
            header_title,
            type_scale::LABEL,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        // Pinned / All Apps borderless segmented pill toggle on right with smooth sliding indicator
        dl.push_solid(
            layout.segment_track,
            theme.input_bg,
            layout.segment_track.height * 0.5,
        );
        let seg_t = self.segment_anim.clamp(0.0, 1.0);
        let active_pill_x = layout.segment_pinned.x
            + (layout.segment_all_apps.x - layout.segment_pinned.x) * seg_t;
        let active_pill = Rect::new(
            active_pill_x,
            layout.segment_pinned.y,
            layout.segment_pinned.width,
            layout.segment_pinned.height,
        );
        dl.push_solid(active_pill, theme.accent_soft, active_pill.height * 0.5);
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
            if !is_active && is_hov {
                dl.push_solid(rect, theme.card_hover_bg, rect.height * 0.5);
            }
            dl.push_text(TextDrawItem::new(
                rect,
                label,
                type_scale::BODY,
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

        // Main content: Inline Folder Overlay OR Pinned 6x3 grid OR Scrollable A-Z All Apps list
        if let Some(ov) = &layout.folder_overlay {
            let f_t = self.folder_anim.clamp(0.0, 1.0);
            let scale = 0.90 + 0.10 * f_t;
            let alpha_mul = 0.35 + 0.65 * f_t;
            let cx = ov.card_rect.center_x();
            let cy = ov.card_rect.center_y();
            let scale_rect = |r: Rect| -> Rect {
                let w = r.width * scale;
                let h = r.height * scale;
                let x = cx + (r.x - cx) * scale;
                let y = cy + (r.y - cy) * scale;
                Rect::new(x, y, w, h)
            };
            let card = scale_rect(ov.card_rect);
            let header_rect = scale_rect(ov.header_rect);
            let close_button = scale_rect(ov.close_button);
            dl.push_bordered(
                card,
                with_alpha(theme.overlay_bg, theme.overlay_bg[3] * alpha_mul),
                [
                    theme.border_color[0],
                    theme.border_color[1],
                    theme.border_color[2],
                    theme.border_color[3] * alpha_mul,
                ],
                1.0,
                18.0,
            );
            let folder_app_paths: Vec<String> = self
                .folders
                .iter()
                .find(|f| f.id == ov.folder_id)
                .map(|f| f.app_paths.clone())
                .unwrap_or_default();

            // Folder header title + app count
            let title_text = format!("{} ({})", ov.folder_name, folder_app_paths.len());
            dl.push_text(TextDrawItem::new(
                header_rect,
                title_text,
                type_scale::TITLE,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));

            // Close button (top-right of folder card)
            let close_hov = self.hovered == Some(LaunchpadHitTarget::FolderClose);
            dl.push_solid(
                close_button,
                if close_hov {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                },
                close_button.height * 0.5,
            );
            dl.push_icon(
                Rect::new(
                    close_button.center_x() - 5.5,
                    close_button.center_y() - 5.5,
                    11.0,
                    11.0,
                ),
                SfIconKind::CloseX,
                if close_hov {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
            );

            // Hairline header divider
            dl.push_solid(
                Rect::new(
                    card.x + 14.0,
                    header_rect.bottom() + 2.0,
                    card.width - 28.0,
                    1.0,
                ),
                theme.divider_color,
                0.5,
            );

            for &(idx, raw_cell, raw_icon, raw_remove_rect) in &ov.app_cells {
                let cell = scale_rect(raw_cell);
                let icon = scale_rect(raw_icon);
                let remove_rect = scale_rect(raw_remove_rect);
                let is_hov = self.hovered == Some(LaunchpadHitTarget::FolderApp(idx))
                    || self.hovered == Some(LaunchpadHitTarget::FolderAppRemove(idx));
                let is_rem_hov = self.hovered == Some(LaunchpadHitTarget::FolderAppRemove(idx));
                if is_hov {
                    dl.push_solid(cell, theme.card_hover_bg, 14.0);
                }
                if let Some(path) = folder_app_paths.get(idx) {
                    let app_name = self.display_name_for_path(path);
                    dl.push_app_icon(icon, path.clone(), path.clone(), 10.0);
                    if !Path::new(path).exists() {
                        dl.push_solid(icon, theme.card_bg, 11.0);
                        let monogram = app_name
                            .chars()
                            .find(|c| c.is_alphanumeric())
                            .map(|c| c.to_ascii_uppercase().to_string())
                            .unwrap_or_else(|| "•".to_string());
                        dl.push_text(TextDrawItem::new(
                            icon,
                            monogram,
                            type_scale::LARGE,
                            theme.text_primary,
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
                        app_name,
                        type_scale::CAPTION,
                        theme.text_primary,
                        TextAlign::Center,
                        TextWeight::Medium,
                    ));

                    // Compact "×" un-folder button in top-right of cell (always clickable, highlighted on hover)
                    if is_hov {
                        dl.push_solid(
                            remove_rect,
                            if is_rem_hov {
                                theme.danger
                            } else {
                                theme.fill(0.16)
                            },
                            remove_rect.height * 0.5,
                        );
                        dl.push_icon(
                            Rect::new(
                                remove_rect.center_x() - 4.5,
                                remove_rect.center_y() - 4.5,
                                9.0,
                                9.0,
                            ),
                            SfIconKind::CloseX,
                            theme.text_primary,
                        );
                    }
                }
            }

            // Subtle footer hint
            dl.push_text(TextDrawItem::new(
                Rect::new(card.x + 12.0, card.bottom() - 24.0, card.width - 24.0, 18.0),
                "Click app to launch  •  Right-click or × to remove  •  Esc to close",
                type_scale::CAPTION,
                theme.text_muted,
                TextAlign::Center,
                TextWeight::Regular,
            ));
        } else {
            let sx = self.view_slide_offset;
            let shift_x = |r: Rect| -> Rect { Rect::new(r.x + sx, r.y, r.width, r.height) };
            // Smooth gliding hover highlight pill drawn behind cells/rows
            if let Some(hr) = self.hover_highlight_rect {
                let radius = match layout.active_view {
                    LaunchpadViewMode::Pinned => 14.0,
                    LaunchpadViewMode::AllApps => 10.0,
                };
                dl.push_solid(shift_x(hr), theme.card_hover_bg, radius);
            }
            match layout.active_view {
                LaunchpadViewMode::Pinned => {
                    if layout.pinned_slots.is_empty() {
                        dl.push_text(TextDrawItem::new(
                            layout.all_apps_viewport,
                            "No pinned apps match your search",
                            type_scale::LABEL,
                            theme.text_muted,
                            TextAlign::Center,
                            TextWeight::Regular,
                        ));
                    } else {
                        for &(slot_idx, raw_cell, raw_icon) in &layout.pinned_cells {
                            let cell = shift_x(raw_cell);
                            let icon = shift_x(raw_icon);
                            let is_selected = self.keyboard_nav_active
                                && self.selected_zone == LaunchpadFocusZone::PinnedGrid
                                && self.selected_index == slot_idx;
                            match layout.pinned_slots.get(slot_idx) {
                                Some(PinnedGridSlot::Folder(fi)) => {
                                    let is_hovered =
                                        self.hovered == Some(LaunchpadHitTarget::PinnedFolder(*fi));
                                    let is_drag_target = self.drag_state.is_some_and(|d| {
                                        d.moved && d.target_folder_idx == Some(*fi)
                                    });
                                    if is_drag_target {
                                        dl.push_bordered(
                                            cell,
                                            theme.accent_soft,
                                            theme.accent,
                                            1.5,
                                            14.0,
                                        );
                                        push_launchpad_tooltip(
                                            &mut dl,
                                            cell,
                                            "Add to Folder",
                                            false,
                                            theme,
                                        );
                                    } else if is_selected {
                                        dl.push_solid(cell, theme.accent_soft, 14.0);
                                    } else if is_hovered && self.hover_highlight_rect.is_none() {
                                        dl.push_solid(cell, theme.card_hover_bg, 14.0);
                                    }

                                    if let Some(folder) = self.folders.get(*fi) {
                                        // Sleek frosted 2x2 mini-icon preview container
                                        dl.push_bordered(
                                            icon,
                                            theme.fill(0.11),
                                            theme.fill(0.22),
                                            1.0,
                                            11.0,
                                        );
                                        let mini_size = 15.0;
                                        let mini_gap = 2.0;
                                        let mini_pad = (icon.width - (mini_size * 2.0 + mini_gap)) * 0.5;
                                        for (mi, app_path) in
                                            folder.app_paths.iter().take(4).enumerate()
                                        {
                                            let mrow = mi / 2;
                                            let mcol = mi % 2;
                                            let mr = Rect::new(
                                                icon.x + mini_pad + mcol as f32 * (mini_size + mini_gap),
                                                icon.y + mini_pad + mrow as f32 * (mini_size + mini_gap),
                                                mini_size,
                                                mini_size,
                                            );
                                            dl.push_app_icon(
                                                mr,
                                                app_path.clone(),
                                                app_path.clone(),
                                                4.0,
                                            );
                                            if !Path::new(app_path).exists() {
                                                dl.push_solid(mr, theme.fill(0.16), 4.0);
                                                let mini_name =
                                                    self.display_name_for_path(app_path);
                                                let monogram = mini_name
                                                    .chars()
                                                    .find(|c| c.is_alphanumeric())
                                                    .map(|c| c.to_ascii_uppercase().to_string())
                                                    .unwrap_or_else(|| "•".to_string());
                                                dl.push_text(TextDrawItem::new(
                                                    mr,
                                                    monogram,
                                                    type_scale::CAPTION,
                                                    theme.text_primary,
                                                    TextAlign::Center,
                                                    TextWeight::Bold,
                                                ));
                                            }
                                        }
                                        let label_rect = Rect::new(
                                            cell.x + 6.0,
                                            icon.bottom() + 6.0,
                                            cell.width - 12.0,
                                            20.0,
                                        );
                                        dl.push_text(TextDrawItem::new(
                                            label_rect,
                                            folder.name.clone(),
                                            type_scale::CAPTION,
                                            theme.text_primary,
                                            TextAlign::Center,
                                            TextWeight::Medium,
                                        ));
                                    }
                                }
                                Some(PinnedGridSlot::App(ai)) => {
                                    let is_hovered =
                                        self.hovered == Some(LaunchpadHitTarget::PinnedApp(*ai));
                                    let is_drag_target = self.drag_state.is_some_and(|d| {
                                        d.moved && d.target_idx == Some(*ai) && d.src_idx != *ai
                                    });
                                    let is_create_folder_target = is_drag_target
                                        && self
                                            .drag_state
                                            .is_some_and(|d| d.center_overlap);

                                    if is_drag_target {
                                        dl.push_bordered(
                                            cell,
                                            theme.accent_soft,
                                            theme.accent,
                                            1.5,
                                            14.0,
                                        );
                                        if is_create_folder_target {
                                            push_launchpad_tooltip(
                                                &mut dl,
                                                cell,
                                                "Create Folder",
                                                false,
                                                theme,
                                            );
                                        }
                                    } else if is_selected {
                                        dl.push_solid(cell, theme.accent_soft, 14.0);
                                    } else if is_hovered && self.hover_highlight_rect.is_none() {
                                        dl.push_solid(cell, theme.card_hover_bg, 14.0);
                                    }

                                    if let Some(app) = self.pinned_apps.get(*ai) {
                                        dl.push_app_icon(
                                            icon,
                                            app.path.clone(),
                                            app.path.clone(),
                                            10.0,
                                        );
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
                                                type_scale::LARGE,
                                                theme.text_primary,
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
                                            type_scale::CAPTION,
                                            theme.text_primary,
                                            TextAlign::Center,
                                            TextWeight::Medium,
                                        ));
                                    }
                                }
                                None => {}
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
                            type_scale::LABEL,
                            theme.text_muted,
                            TextAlign::Center,
                            TextWeight::Regular,
                        ));
                    } else {
                        for &(letter, raw_hrect) in &layout.all_apps_headers {
                            let hrect = shift_x(raw_hrect);
                            dl.push_text(TextDrawItem::new(
                                hrect,
                                letter.to_string(),
                                type_scale::CAPTION,
                                theme.accent,
                                TextAlign::Left,
                                TextWeight::Bold,
                            ));
                        }
                        for &(idx, raw_row, raw_pin_rect) in &layout.all_apps_rows {
                            let row = shift_x(raw_row);
                            let pin_rect = shift_x(raw_pin_rect);
                            let is_selected = self.keyboard_nav_active
                                && self.selected_zone == LaunchpadFocusZone::AllAppsList
                                && self.selected_index == idx;
                            let is_row_hovered =
                                self.hovered == Some(LaunchpadHitTarget::AllAppRow(idx));
                            let is_pin_hovered =
                                self.hovered == Some(LaunchpadHitTarget::AllAppQuickPin(idx));
                            if is_selected {
                                dl.push_solid(row, theme.accent_soft, 10.0);
                            } else if (is_row_hovered || is_pin_hovered)
                                && self.hover_highlight_rect.is_none()
                            {
                                dl.push_solid(row, theme.card_hover_bg, 10.0);
                            }
                            if let Some(app) = visible_all.get(idx) {
                                let row_icon = Rect::new(
                                    row.x + 10.0,
                                    row.y + (row.height - 24.0) * 0.5,
                                    24.0,
                                    24.0,
                                );
                                dl.push_app_icon(
                                    row_icon,
                                    app.path.clone(),
                                    app.path.clone(),
                                    6.0,
                                );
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
                                        type_scale::BODY,
                                        theme.text_primary,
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
                                    type_scale::LABEL,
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
                                        type_scale::CAPTION,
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
                                        type_scale::CAPTION,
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
            dl.push_circle(avatar_cx, avatar_cy, 12.0, theme.accent);
            dl.push_text(TextDrawItem::new(
                Rect::new(avatar_cx - 12.0, avatar_cy - 10.0, 24.0, 20.0),
                initial,
                type_scale::BODY,
                on_color(theme.accent),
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
            type_scale::LABEL,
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
            if is_hov && self.context_menu.is_none() {
                push_launchpad_tooltip(&mut dl, rect, folder.label(), false, theme);
            }
        }

        // Soft red "Quit Neux" pill button to the left of Power icons (2-click confirm)
        {
            let qr = layout.quit_neux_button;
            let is_armed = self.pending_quit_confirm;
            let is_hov = self.hovered == Some(LaunchpadHitTarget::QuitNeuxButton);
            let bg = if is_armed {
                with_alpha(theme.danger, 0.38)
            } else if is_hov {
                with_alpha(theme.danger, 0.24)
            } else {
                with_alpha(theme.danger, 0.14)
            };
            dl.push_solid(qr, bg, qr.height * 0.5);
            dl.push_icon(
                Rect::new(qr.x + 11.0, qr.center_y() - 6.0, 12.0, 12.0),
                SfIconKind::CloseX,
                theme.danger,
            );
            dl.push_text(TextDrawItem::new(
                Rect::new(qr.x + 25.0, qr.y, qr.width - 31.0, qr.height),
                if is_armed { "Confirm?" } else { "Quit Neux" },
                type_scale::CAPTION,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
            if is_hov && self.context_menu.is_none() {
                let tip_label = if is_armed {
                    "Click again to Quit Neux"
                } else {
                    "Quit Neux & Restore Taskbar"
                };
                push_launchpad_tooltip(&mut dl, qr, tip_label, false, theme);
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
            if is_hovered && self.context_menu.is_none() {
                let tip_label = match (action, is_armed) {
                    (PowerAction::Lock, _) => "Lock",
                    (PowerAction::Sleep, _) => "Sleep",
                    (PowerAction::Restart, false) => "Restart",
                    (PowerAction::Restart, true) => "Confirm Restart?",
                    (PowerAction::Shutdown, false) => "Shut Down",
                    (PowerAction::Shutdown, true) => "Confirm Shut Down?",
                };
                push_launchpad_tooltip(&mut dl, rect, tip_label, false, theme);
            }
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
                theme.overlay_bg,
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
                        type_scale::BODY,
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

/// Draw a crisp floating overlay tooltip clamped within the Launchpad horizontal bounds.
fn push_launchpad_tooltip(
    dl: &mut PopupDrawList,
    anchor: Rect,
    text: &str,
    place_below: bool,
    theme: &PopupTheme,
) {
    let tip_w = (text.len() as f32 * 6.2 + 18.0).clamp(52.0, 210.0);
    let tip_h = 22.0;
    let tip_x = (anchor.center_x() - tip_w * 0.5)
        .clamp(PANEL_PAD, (LAUNCHPAD_WIDTH - PANEL_PAD - tip_w).max(PANEL_PAD));
    let tip_y = if place_below {
        (anchor.bottom() + 6.0).min(LAUNCHPAD_HEIGHT - PANEL_PAD - tip_h)
    } else {
        (anchor.y - tip_h - 4.0).max(PANEL_PAD)
    };
    let tip = Rect::new(tip_x, tip_y, tip_w, tip_h);
    dl.push_overlay_solid(tip, theme.overlay_bg, 6.0);
    dl.push_overlay_text(TextDrawItem::new(
        tip,
        text.to_string(),
        type_scale::CAPTION,
        theme.text_primary,
        TextAlign::Center,
        TextWeight::Medium,
    ));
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

        // Drag pinned app 0 onto the left edge of pinned app 2 to reorder
        let (_, c0, _) = layout.pinned_cells[0];
        let (_, c2, _) = layout.pinned_cells[2];
        let first_name = lp.pinned_apps[0].name.clone();
        lp.begin_drag(c0.center_x(), c0.center_y());
        lp.handle_pointer_move(c2.x + 6.0, c2.center_y());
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

    #[test]
    fn launchpad_app_folders_create_add_open_launch_and_unfolder() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        let (_, c0, _) = layout.pinned_cells[0];
        let (_, c1, _) = layout.pinned_cells[1];
        let app0_path = lp.pinned_apps[0].path.clone();
        let app1_path = lp.pinned_apps[1].path.clone();
        let app2_path = lp.pinned_apps[2].path.clone();

        // 1. Drag app 0 onto the CENTER of app 1 -> creates a new folder
        lp.begin_drag(c0.center_x(), c0.center_y());
        lp.handle_pointer_move(c1.center_x(), c1.center_y());
        assert!(lp.drag_state.unwrap().center_overlap);
        let action = lp.end_drag();
        assert!(matches!(action, Some(PopupAction::SaveLaunchpadFolders(ref f)) if f.len() == 1));
        assert_eq!(lp.folders.len(), 1);
        assert_eq!(lp.folders[0].app_paths, vec![app1_path.clone(), app0_path.clone()]);

        // 2. Folder renders as 2x2 preview in slot 0; drag app 2 onto folder to add it
        let layout2 = lp.build_layout();
        assert!(matches!(layout2.pinned_slots[0], PinnedGridSlot::Folder(0)));
        let (_, folder_cell, _) = layout2.pinned_cells[0];
        let (_, app2_cell, _) = layout2.pinned_cells[1]; // app 2 is now first loose app
        lp.begin_drag(app2_cell.center_x(), app2_cell.center_y());
        lp.handle_pointer_move(folder_cell.center_x(), folder_cell.center_y());
        let add_action = lp.end_drag();
        assert!(matches!(add_action, Some(PopupAction::SaveLaunchpadFolders(_))));
        assert_eq!(lp.folders[0].app_paths.len(), 3);
        assert!(lp.folders[0].app_paths.contains(&app2_path));

        // 3. Click folder -> opens inline overlay grid
        let layout3 = lp.build_layout();
        let (_, fcell, _) = layout3.pinned_cells[0];
        assert_eq!(lp.handle_click(fcell.center_x(), fcell.center_y()), PopupAction::None);
        assert_eq!(lp.open_folder_id.as_deref(), Some(lp.folders[0].id.as_str()));

        // Verify draw list renders folder apps inside overlay
        let dl = lp.build_draw_list(&PopupTheme::default());
        assert_eq!(dl.app_icons.len(), 3);

        // 4. Right-click 3rd app inside folder overlay -> un-folders it (2 remain)
        let ov = lp.build_layout().folder_overlay.expect("folder overlay open");
        assert_eq!(ov.app_cells.len(), 3);
        let (_, cell_in_folder, _, _) = ov.app_cells[2];
        let rem_action = lp.handle_right_click(cell_in_folder.center_x(), cell_in_folder.center_y());
        assert!(matches!(rem_action, PopupAction::SaveLaunchpadFolders(_)));
        assert_eq!(lp.folders[0].app_paths.len(), 2);

        // 5. Click app inside folder overlay -> launches app and closes overlay
        let ov2 = lp.build_layout().folder_overlay.unwrap();
        let (_, cell0_in_folder, _, _) = ov2.app_cells[0];
        let launch_action = lp.handle_click(cell0_in_folder.center_x(), cell0_in_folder.center_y());
        assert_eq!(
            launch_action,
            PopupAction::LaunchApp {
                path: app1_path,
                args: None,
            }
        );
        assert!(lp.open_folder_id.is_none());

        // 6. Re-open folder and click Escape -> closes overlay without closing Launchpad
        lp.open_folder_id = Some(lp.folders[0].id.clone());
        assert_eq!(lp.handle_key(PopupKey::Escape), PopupAction::None);
        assert!(lp.open_folder_id.is_none());

        // 7. Re-open folder and click Remove button -> dissolves folder when <= 1 app remains
        lp.open_folder_id = Some(lp.folders[0].id.clone());
        let ov3 = lp.build_layout().folder_overlay.unwrap();
        let (_, _, _, rem_btn) = ov3.app_cells[0];
        let dissolve_action = lp.handle_click(rem_btn.center_x(), rem_btn.center_y());
        assert!(matches!(dissolve_action, PopupAction::SaveLaunchpadFolders(ref f) if f.is_empty()));
        assert!(lp.folders.is_empty());
        assert!(lp.open_folder_id.is_none());
    }

    #[test]
    fn launchpad_hover_tooltips_render_for_refresh_quit_and_power_buttons() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        let theme = PopupTheme::default();

        // Refresh button tooltip
        lp.handle_pointer_move(
            layout.refresh_button.center_x(),
            layout.refresh_button.center_y(),
        );
        let dl_refresh = lp.build_draw_list(&theme);
        assert!(dl_refresh.overlay_texts.iter().any(|t| t.text == "Refresh Apps"));
        assert!(!dl_refresh.overlay_quads.is_empty());

        // Quit Neux button tooltip
        lp.handle_pointer_move(
            layout.quit_neux_button.center_x(),
            layout.quit_neux_button.center_y(),
        );
        let dl_quit = lp.build_draw_list(&theme);
        assert!(dl_quit
            .overlay_texts
            .iter()
            .any(|t| t.text == "Quit Neux & Restore Taskbar"));

        // Power buttons tooltips (normal & armed confirm)
        for (action, expected) in [
            (PowerAction::Lock, "Lock"),
            (PowerAction::Sleep, "Sleep"),
            (PowerAction::Restart, "Restart"),
            (PowerAction::Shutdown, "Shut Down"),
        ] {
            let rect = layout
                .power_buttons
                .iter()
                .find(|(a, _)| *a == action)
                .unwrap()
                .1;
            lp.handle_pointer_move(rect.center_x(), rect.center_y());
            let dl_p = lp.build_draw_list(&theme);
            assert!(
                dl_p.overlay_texts.iter().any(|t| t.text == expected),
                "missing tooltip {expected}"
            );
        }

        // Arm Shutdown -> tooltip changes to "Confirm Shut Down?"
        let sd_rect = layout
            .power_buttons
            .iter()
            .find(|(a, _)| *a == PowerAction::Shutdown)
            .unwrap()
            .1;
        lp.pending_power_confirm = Some(PowerAction::Shutdown);
        lp.handle_pointer_move(sd_rect.center_x(), sd_rect.center_y());
        let dl_armed = lp.build_draw_list(&theme);
        assert!(dl_armed
            .overlay_texts
            .iter()
            .any(|t| t.text == "Confirm Shut Down?"));
    }

    #[test]
    fn launchpad_step_anim_converges_cleanly_for_segment_view_folder_and_hover() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();

        // Initially settled
        assert!(!lp.step_anim(0.016));

        // Switch Pinned -> All Apps triggers segment_anim + view_slide_offset
        lp.handle_click(
            layout.segment_all_apps.center_x(),
            layout.segment_all_apps.center_y(),
        );
        assert!(lp.view_slide_offset > 0.0);
        assert!(lp.step_anim(0.016));
        for _ in 0..120 {
            if !lp.step_anim(0.016) {
                break;
            }
        }
        assert!(!lp.step_anim(0.016));
        assert!((lp.segment_anim - 1.0).abs() < 0.01);
        assert_eq!(lp.view_slide_offset, 0.0);

        // Create and open a folder -> folder_anim zooms smoothly 0.0 -> 1.0 and settles
        lp.view_mode = LaunchpadViewMode::Pinned;
        lp.create_folder_from_apps(0, 1);
        lp.open_folder_id = Some(lp.folders[0].id.clone());
        lp.folder_anim = 0.0;
        assert!(lp.step_anim(0.016));
        assert!(lp.folder_anim > 0.0);
        for _ in 0..120 {
            if !lp.step_anim(0.016) {
                break;
            }
        }
        assert!(!lp.step_anim(0.016));
        assert!((lp.folder_anim - 1.0).abs() < 0.01);
    }

    #[test]
    fn launchpad_has_no_stuck_background_on_first_app_until_hover_or_keyboard_nav() {
        let mut lp = sample_launchpad();
        lp.reset_transient();
        let theme = PopupTheme::default();
        let layout = lp.build_layout();
        let (_, cell0, _) = layout.pinned_cells[0];

        // On initial open (no hover, no keyboard nav): cell 0 has NO background quad
        let dl_idle = lp.build_draw_list(&theme);
        let cell0_has_bg = dl_idle.quads.iter().any(|q| {
            (q.pos[0] - cell0.x).abs() < 0.5
                && (q.pos[1] - cell0.y).abs() < 0.5
                && (q.size[0] - cell0.width).abs() < 0.5
                && (q.size[1] - cell0.height).abs() < 0.5
        });
        assert!(
            !cell0_has_bg,
            "first pinned app must not have a stuck background box on open"
        );

        // Keyboard arrow navigation enables selection highlight
        lp.handle_key(PopupKey::Right);
        assert!(lp.keyboard_nav_active);
        let (_, cell1, _) = layout.pinned_cells[1];
        let dl_kb = lp.build_draw_list(&theme);
        let cell1_has_bg = dl_kb.quads.iter().any(|q| {
            (q.pos[0] - cell1.x).abs() < 0.5
                && (q.pos[1] - cell1.y).abs() < 0.5
                && (q.size[0] - cell1.width).abs() < 0.5
                && (q.size[1] - cell1.height).abs() < 0.5
                && q.color == theme.accent_soft
        });
        assert!(cell1_has_bg, "keyboard navigation should highlight selected cell");

        // Moving mouse clears keyboard_nav_active
        lp.handle_pointer_move(0.0, 0.0);
        assert!(!lp.keyboard_nav_active);
    }
}
