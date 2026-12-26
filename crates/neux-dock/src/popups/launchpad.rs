//! macOS-style full-screen Launchpad.
//!
//! - Search field on top, account and quick folders to its left, refresh / quit / power to its right
//! - One grid of every app, in pages: folders first, then pinned apps, then the rest A-Z
//! - Page dots above the space kept free for the Dock
//! - Index of Start Menu `.lnk` files and Store apps

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::sf_icons::SfIconKind;

use super::{on_color, type_scale, with_alpha,
    PopupAction, PopupDrawList, PopupKey, PopupTheme, PowerAction, Rect, TextAlign, TextDrawItem,
    TextWeight,
};

/// Top row, below the Dynamic Island and the menu bar.
const TOP_ROW_Y: f32 = 60.0;
const TOP_ROW_HEIGHT: f32 = 36.0;
const SEARCH_WIDTH: f32 = 280.0;
/// How long a typed letter takes to appear, and how long the caret stays on or off.
const LETTER_SECS: f32 = 0.16;
const CARET_BLINK_MS: u128 = 500;
const GRID_TOP: f32 = TOP_ROW_Y + TOP_ROW_HEIGHT + 28.0;
/// Space under the grid for the page dots and the Dock.
const GRID_BOTTOM_RESERVE: f32 = 136.0;
const DOTS_BOTTOM: f32 = 122.0;
const DOT_STEP: f32 = 18.0;
const FOLDER_CELL: [f32; 2] = [120.0, 112.0];
const FOLDER_ICON_SIZE: f32 = 64.0;
const CTX_MENU_WIDTH: f32 = 214.0;
const CTX_MENU_ROW_H: f32 = 30.0;
const CTX_MENU_PAD: f32 = 6.0;
const EDGE_PAD: f32 = 18.0;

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
    /// Size of the Launchpad the menu must stay inside.
    pub bounds: [f32; 2],
    pub items: Vec<(LaunchpadMenuAction, String)>,
    pub hovered_idx: Option<usize>,
}

impl LaunchpadContextMenu {
    pub fn menu_rect(&self) -> Rect {
        let h = CTX_MENU_PAD * 2.0 + self.items.len() as f32 * CTX_MENU_ROW_H;
        let x = self
            .anchor[0]
            .clamp(EDGE_PAD, (self.bounds[0] - EDGE_PAD - CTX_MENU_WIDTH).max(EDGE_PAD));
        let y = self
            .anchor[1]
            .clamp(EDGE_PAD, (self.bounds[1] - EDGE_PAD - h).max(EDGE_PAD));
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

/// User-created folder grouping apps in Launchpad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadFolder {
    pub id: String,
    pub name: String,
    pub app_paths: Vec<String>,
}

/// One place in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridSlot {
    /// Index into `LaunchpadState::folders`.
    Folder(usize),
    /// Index into `LaunchpadState::pinned_apps`.
    Pinned(usize),
    /// Index into `LaunchpadState::all_apps`.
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

/// An app being dragged onto another app or a folder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchpadDragState {
    pub src: GridSlot,
    pub start_pos: [f32; 2],
    pub pos: [f32; 2],
    pub moved: bool,
    /// What a drop would act on right now.
    pub target: Option<GridSlot>,
    /// Over the middle of `target`: the drop groups. Over its edge: the drop reorders.
    pub center_overlap: bool,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchpadHitTarget {
    SearchBox,
    RefreshIndex,
    Slot(GridSlot),
    PageDot(usize),
    FolderApp(usize),
    FolderAppRemove(usize),
    FolderClose,
    FolderCardBackground,
    FolderBackdrop,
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
    pub grid: Rect,
    pub cols: usize,
    pub per_page: usize,
    pub pages: usize,
    pub slots: Vec<GridSlot>,
    /// `(slot_index, cell_rect, icon_rect)` of the cells on screen.
    pub cells: Vec<(usize, Rect, Rect)>,
    /// Empty when everything fits on one page.
    pub page_dots: Vec<Rect>,
    pub folder_overlay: Option<FolderOverlayLayout>,
    pub max_scroll: f32,
    pub settings_button: Rect,
    /// Empty on narrow screens.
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
        for &(slot_idx, cell, _) in &self.cells {
            if cell.contains(x, y) {
                return Some(LaunchpadHitTarget::Slot(self.slots[slot_idx]));
            }
        }
        for (page, rect) in self.page_dots.iter().enumerate() {
            if rect.contains(x, y) {
                return Some(LaunchpadHitTarget::PageDot(page));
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

/// State model for the Launchpad popup.
#[derive(Debug, Clone)]
pub struct LaunchpadState {
    /// Logical size of the monitor it covers.
    pub size: [f32; 2],
    /// Physical pixels per logical one. Pages slide by whole physical pixels, so that labels and
    /// icons move as one.
    pub px_scale: f32,
    /// Pinned, foldered and avatar files that were not on disk when Launchpad opened.
    gone: HashSet<String>,
    pub query: String,
    pub pinned_apps: Vec<LaunchpadApp>,
    pub folders: Vec<LaunchpadFolder>,
    pub open_folder_id: Option<String>,
    /// Every indexed app, A-Z.
    pub all_apps: Vec<LaunchpadApp>,
    pub dock_pinned_paths: Vec<String>,
    /// Horizontal scroll in logical px; every page is one screen wide.
    pub scroll_offset: f32,
    pub scroll_target: f32,
    /// Wheel movement that has not turned a page yet.
    wheel: f32,
    pub selected_index: usize,
    /// True only after active keyboard navigation (arrow keys / non-empty search).
    /// Reset to `false` on open and on pointer movement so cell 0 has no stuck background box.
    pub keyboard_nav_active: bool,
    pub hovered: Option<LaunchpadHitTarget>,
    pub pending_power_confirm: Option<PowerAction>,
    pub pending_quit_confirm: bool,
    pub context_menu: Option<LaunchpadContextMenu>,
    pub drag_state: Option<LaunchpadDragState>,
    pub user_display_name: Option<String>,
    pub user_avatar_path: Option<String>,
    /// Smooth zoom/fade progress (`0.0` -> `1.0`) for the folder card.
    pub folder_anim: f32,
    pub folder_vel: f32,
    /// Width of the query without its last letter, and of all of it. Only the renderer can measure.
    pub query_widths: [f32; 2],
    /// Fade-in of the last typed letter (`0.0` -> `1.0`).
    letter_anim: f32,
    letter_is_new: bool,
    caret_x: f32,
    caret_on: bool,
    typed_at: Instant,
}

impl Default for LaunchpadState {
    fn default() -> Self {
        Self {
            size: [1920.0, 1080.0],
            px_scale: 1.0,
            gone: HashSet::new(),
            query: String::new(),
            pinned_apps: Vec::new(),
            folders: Vec::new(),
            open_folder_id: None,
            all_apps: Vec::new(),
            dock_pinned_paths: Vec::new(),
            scroll_offset: 0.0,
            scroll_target: 0.0,
            wheel: 0.0,
            selected_index: 0,
            keyboard_nav_active: false,
            hovered: None,
            pending_power_confirm: None,
            pending_quit_confirm: false,
            context_menu: None,
            drag_state: None,
            user_display_name: None,
            user_avatar_path: None,
            folder_anim: 0.0,
            folder_vel: 0.0,
            query_widths: [0.0; 2],
            letter_anim: 1.0,
            letter_is_new: false,
            caret_x: 0.0,
            caret_on: true,
            typed_at: Instant::now(),
        }
    }
}

impl LaunchpadState {
    pub fn reset_transient(&mut self) {
        self.query.clear();
        self.scroll_offset = 0.0;
        self.scroll_target = 0.0;
        self.wheel = 0.0;
        self.selected_index = 0;
        self.keyboard_nav_active = false;
        self.hovered = None;
        self.pending_power_confirm = None;
        self.pending_quit_confirm = false;
        self.context_menu = None;
        self.drag_state = None;
        self.open_folder_id = None;
        self.folder_anim = 0.0;
        self.folder_vel = 0.0;
        self.query_widths = [0.0; 2];
        self.letter_anim = 1.0;
        self.caret_x = 0.0;
        self.caret_on = true;
        self.typed_at = Instant::now();
        // Checked here and not while drawing, where every look at the disk costs frames.
        self.gone = self
            .pinned_apps
            .iter()
            .map(|a| &a.path)
            .chain(self.folders.iter().flat_map(|f| &f.app_paths))
            .chain(&self.user_avatar_path)
            .filter(|p| {
                !crate::apps::is_apps_folder_path(p.trim()) && !Path::new(p.trim()).exists()
            })
            .cloned()
            .collect();
    }

    /// Files whose icons Launchpad can show, about in the order of the grid.
    pub fn icon_paths(&self) -> impl Iterator<Item = &String> {
        self.folders
            .iter()
            .flat_map(|f| &f.app_paths)
            .chain(self.pinned_apps.iter().chain(&self.all_apps).map(|a| &a.path))
    }

    /// Populate `all_apps` from the Start Menu and the installed Store apps.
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

    /// What the grid shows: folders, then pinned apps, then every other app A-Z. An app inside a
    /// folder shows up on its own only while searching.
    pub fn visible_slots(&self) -> Vec<GridSlot> {
        let q = self.query.trim().to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let loose = |path: &str| !q.is_empty() || !self.is_path_in_any_folder(path);
        let folders = self
            .folders
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.app_paths.is_empty() && hit(&f.name))
            .map(|(i, _)| GridSlot::Folder(i));
        let pinned = self
            .pinned_apps
            .iter()
            .enumerate()
            .filter(|(_, a)| hit(&a.name) && loose(&a.path))
            .map(|(i, _)| GridSlot::Pinned(i));
        let rest = self
            .all_apps
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                (hit(&a.name) || hit(&a.category))
                    && loose(&a.path)
                    && !self.is_pinned_in_start(&a.path)
            })
            .map(|(i, _)| GridSlot::App(i));
        folders.chain(pinned).chain(rest).collect()
    }

    /// The app in `slot`, or `None` for a folder.
    pub fn slot_app(&self, slot: GridSlot) -> Option<&LaunchpadApp> {
        match slot {
            GridSlot::Folder(_) => None,
            GridSlot::Pinned(i) => self.pinned_apps.get(i),
            GridSlot::App(i) => self.all_apps.get(i),
        }
    }

    /// Create a new folder combining two apps.
    pub fn create_folder_from_apps(
        &mut self,
        target_app: &LaunchpadApp,
        src_app: &LaunchpadApp,
    ) -> Option<Vec<LaunchpadFolder>> {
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

    /// Compute pure Launchpad layout geometry.
    pub fn build_layout(&self) -> LaunchpadLayout {
        let [width, height] = self.size;
        let bounds = Rect::new(0.0, 0.0, width, height);
        let side = (width * 0.09).max(60.0);
        let grid = Rect::new(
            side,
            GRID_TOP,
            (width - side * 2.0).max(1.0),
            (height - GRID_TOP - GRID_BOTTOM_RESERVE).max(1.0),
        );

        // Top row: account and folders on the left, refresh, quit and power on the right. The
        // buttons of a group sit 3px inside its shared capsule.
        let btn = TOP_ROW_HEIGHT - 6.0;
        let step = btn + 2.0;
        let btn_y = TOP_ROW_Y + 3.0;
        let settings_button = Rect::new(32.0, TOP_ROW_Y, 132.0, TOP_ROW_HEIGHT);
        let mut left_end = settings_button.right();
        let mut quick_folders = Vec::new();
        if width >= 960.0 {
            let x = left_end + 13.0;
            quick_folders.extend(
                QuickFolderKind::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, &f)| (f, Rect::new(x + i as f32 * step, btn_y, btn, btn))),
            );
            left_end = x + step * 4.0 + 1.0;
        }
        let power_x = width - 32.0 - 3.0 - (step * 4.0 - 2.0);
        let power_buttons = [
            PowerAction::Lock,
            PowerAction::Sleep,
            PowerAction::Restart,
            PowerAction::Shutdown,
        ]
        .iter()
        .enumerate()
        .map(|(i, &a)| (a, Rect::new(power_x + i as f32 * step, btn_y, btn, btn)))
        .collect();
        let quit_w = 96.0;
        let quit_neux_button =
            Rect::new(power_x - 13.0 - quit_w, TOP_ROW_Y, quit_w, TOP_ROW_HEIGHT);
        let refresh_button = Rect::new(
            quit_neux_button.x - 10.0 - TOP_ROW_HEIGHT,
            TOP_ROW_Y,
            TOP_ROW_HEIGHT,
            TOP_ROW_HEIGHT,
        );

        // Search sits in the middle of the screen, or of the room left on narrow ones.
        let room = [left_end + 12.0, refresh_button.x - 12.0];
        let search_w = SEARCH_WIDTH.min(room[1] - room[0]).max(80.0);
        let search_x = ((width - search_w) * 0.5).min(room[1] - search_w).max(room[0]);
        let search_box = Rect::new(search_x, TOP_ROW_Y, search_w, TOP_ROW_HEIGHT);

        // Pages of the grid, side by side
        let cols = ((grid.width / 120.0) as usize).clamp(4, 7);
        let rows = ((grid.height / 105.0) as usize).clamp(3, 5);
        let per_page = cols * rows;
        let slots = self.visible_slots();
        let pages = slots.len().div_ceil(per_page).max(1);
        let max_scroll = (pages - 1) as f32 * width;
        let px = self.px_scale.max(0.1);
        let scroll = (self.scroll_offset.clamp(0.0, max_scroll) * px).round() / px;
        let (cell_w, cell_h) = (grid.width / cols as f32, grid.height / rows as f32);
        let icon_size = (cell_h * 0.56).min(cell_w * 0.6).min(96.0);
        let mut cells = Vec::with_capacity(per_page);
        for idx in 0..slots.len() {
            let (page, at) = (idx / per_page, idx % per_page);
            let page_x = page as f32 * width - scroll;
            if page_x.abs() >= width {
                continue;
            }
            // The highlight hugs icon and label, so wide screens do not get wide boxes.
            let w = cell_w.min(icon_size + 64.0);
            let h = icon_size + 40.0;
            let cell = Rect::new(
                page_x + grid.x + (at % cols) as f32 * cell_w + (cell_w - w) * 0.5,
                grid.y + (at / cols) as f32 * cell_h + (cell_h - h).max(0.0) * 0.5,
                w,
                h.min(cell_h),
            );
            let icon = Rect::new(
                cell.center_x() - icon_size * 0.5,
                cell.y + 8.0,
                icon_size,
                icon_size,
            );
            cells.push((idx, cell, icon));
        }

        let page_dots = if pages > 1 {
            // Many pages squeeze closer together rather than leave the screen.
            let step = DOT_STEP.min(grid.width / pages as f32);
            let x = (width - pages as f32 * step) * 0.5;
            (0..pages)
                .map(|p| Rect::new(x + p as f32 * step, height - DOTS_BOTTOM - 12.0, step, 24.0))
                .collect()
        } else {
            Vec::new()
        };

        // Open folder: a card in the middle of the screen, as tall as its rows
        let folder_overlay = self.open_folder_id.as_deref().and_then(|fid| {
            let folder = self.folders.iter().find(|f| f.id == fid)?;
            let [cell_w, cell_h] = FOLDER_CELL;
            let (head, foot, gap) = (58.0, 38.0, 8.0);
            let fcols = (((width - 80.0) / (cell_w + gap)) as usize).clamp(3, 5);
            let max_rows = (((height - 120.0 - head - foot) / (cell_h + gap)) as usize).max(1);
            // ponytail: a folder taller than the screen hides the rest; page it if that happens.
            let shown = folder.app_paths.len().min(fcols * max_rows);
            let frows = shown.div_ceil(fcols).max(1);
            let card_w = fcols as f32 * (cell_w + gap) - gap + 32.0;
            let card_h = head + frows as f32 * (cell_h + gap) - gap + foot;
            let card_rect = Rect::new(
                (width - card_w) * 0.5,
                (height - card_h) * 0.5,
                card_w,
                card_h,
            );
            let header_rect =
                Rect::new(card_rect.x + 18.0, card_rect.y + 10.0, card_w - 68.0, 32.0);
            let close_button =
                Rect::new(card_rect.right() - 40.0, card_rect.y + 13.0, 26.0, 26.0);
            let app_cells = (0..shown)
                .map(|idx| {
                    let cell = Rect::new(
                        card_rect.x + 16.0 + (idx % fcols) as f32 * (cell_w + gap),
                        card_rect.y + head + (idx / fcols) as f32 * (cell_h + gap),
                        cell_w,
                        cell_h,
                    );
                    let icon = Rect::new(
                        cell.center_x() - FOLDER_ICON_SIZE * 0.5,
                        cell.y + 10.0,
                        FOLDER_ICON_SIZE,
                        FOLDER_ICON_SIZE,
                    );
                    let remove = Rect::new(cell.right() - 22.0, cell.y + 4.0, 18.0, 18.0);
                    (idx, cell, icon, remove)
                })
                .collect();

            Some(FolderOverlayLayout {
                folder_id: folder.id.clone(),
                folder_name: folder.name.clone(),
                card_rect,
                header_rect,
                close_button,
                app_cells,
            })
        });

        LaunchpadLayout {
            bounds,
            search_box,
            refresh_button,
            grid,
            cols,
            per_page,
            pages,
            slots,
            cells,
            page_dots,
            folder_overlay,
            max_scroll,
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
        if let Some(LaunchpadHitTarget::Slot(src @ (GridSlot::Pinned(_) | GridSlot::App(_)))) =
            self.build_layout().hit_test(x, y)
        {
            self.drag_state = Some(LaunchpadDragState {
                src,
                start_pos: [x, y],
                pos: [x, y],
                moved: false,
                target: None,
                center_overlap: false,
            });
        }
    }

    pub fn end_drag(&mut self) -> Option<PopupAction> {
        let drag = self.drag_state.take()?;
        if !drag.moved {
            return None;
        }
        let action = self.drop_on_target(drag);
        self.clamp_selection();
        Some(action.unwrap_or(PopupAction::None))
    }

    fn drop_on_target(&mut self, drag: LaunchpadDragState) -> Option<PopupAction> {
        let src = self.slot_app(drag.src)?.clone();
        match drag.target? {
            GridSlot::Folder(fi) => self
                .add_app_to_folder(fi, &src.path)
                .map(PopupAction::SaveLaunchpadFolders),
            target if drag.center_overlap => {
                let target = self.slot_app(target)?.clone();
                self.create_folder_from_apps(&target, &src)
                    .map(PopupAction::SaveLaunchpadFolders)
            }
            // Only pinned apps have an order of their own; dropping another app there pins it.
            GridSlot::Pinned(dst) => {
                if let GridSlot::Pinned(from) = drag.src {
                    self.pinned_apps.remove(from);
                }
                self.pinned_apps.insert(dst.min(self.pinned_apps.len()), src);
                Some(PopupAction::SaveLaunchpadPins(self.pinned_paths()))
            }
            GridSlot::App(_) => None,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        self.keyboard_nav_active = false;
        if let Some(menu) = self.context_menu.as_mut() {
            menu.hovered_idx = menu.hit_test(x, y);
            return;
        }
        let layout = self.build_layout();
        self.hovered = layout.hit_test(x, y);
        let Some(drag) = self.drag_state.as_mut() else {
            return;
        };
        drag.pos = [x, y];
        drag.moved |= (x - drag.start_pos[0]).hypot(y - drag.start_pos[1]) >= 8.0;
        if !drag.moved {
            return;
        }
        drag.target = None;
        drag.center_overlap = false;
        let Some(&(idx, cell, icon)) = layout.cells.iter().find(|c| c.1.contains(x, y)) else {
            return;
        };
        let slot = layout.slots[idx];
        if slot == drag.src {
            return;
        }
        let inset = icon.width * 0.12;
        let center = match slot {
            GridSlot::Folder(_) => cell,
            _ => icon.inset(inset, inset),
        };
        drag.center_overlap = center.contains(x, y);
        if drag.center_overlap || matches!(slot, GridSlot::Pinned(_)) {
            drag.target = Some(slot);
        }
    }

    /// Turn to `page`, sliding there.
    fn go_to_page(&mut self, page: usize) {
        let layout = self.build_layout();
        let page = page.min(layout.pages - 1);
        self.scroll_target = page as f32 * self.size[0];
        // Arrow keys continue from the page on screen.
        self.selected_index = page * layout.per_page;
    }

    fn page(&self) -> usize {
        (self.scroll_target / self.size[0]).round().max(0.0) as usize
    }

    /// One wheel notch turns one page. Touchpads send fractions, which add up to a notch.
    pub fn handle_scroll(&mut self, delta_y: f32) {
        if self.context_menu.is_some() || self.open_folder_id.is_some() {
            return;
        }
        // The tail of a swipe must not turn more pages while this one still slides.
        if (self.scroll_target - self.scroll_offset).abs() > self.size[0] * 0.5 {
            self.wheel = 0.0;
            return;
        }
        self.wheel -= delta_y;
        if self.wheel.abs() < 1.0 {
            return;
        }
        let page = self.page();
        self.go_to_page(if self.wheel > 0.0 { page + 1 } else { page.saturating_sub(1) });
        self.wheel = 0.0;
    }

    /// Advance the page slide toward `scroll_target`.
    /// Returns `true` while still gliding.
    pub fn step_scroll(&mut self, dt: f32) -> bool {
        let diff = self.scroll_target - self.scroll_offset;
        if diff.abs() < 0.25 {
            self.scroll_offset = self.scroll_target;
            return false;
        }
        let dt = dt.clamp(0.001, 0.1);
        let alpha = 1.0 - (-13.0 * dt).exp();
        self.scroll_offset += diff * alpha;
        true
    }

    /// Advance the folder card and the search field. Returns `true` while either still moves.
    pub fn step_anim(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        let typing = self.step_typing(dt);
        self.step_folder(dt) || typing
    }

    /// Fade in the last letter, glide the caret behind it, and blink the caret at rest.
    fn step_typing(&mut self, dt: f32) -> bool {
        let mut active = self.letter_anim < 1.0;
        self.letter_anim = (self.letter_anim + dt / LETTER_SECS).min(1.0);
        let diff = self.query_widths[1] - self.caret_x;
        if diff != 0.0 {
            self.caret_x += if diff.abs() < 0.3 { diff } else { diff * (1.0 - (-28.0 * dt).exp()) };
            active = true;
        }
        let on = (self.typed_at.elapsed().as_millis() / CARET_BLINK_MS) % 2 == 0;
        active |= on != self.caret_on;
        self.caret_on = on;
        active
    }

    /// The query without its last letter, and that letter.
    pub fn split_query(&self) -> (&str, &str) {
        let at = self.query.char_indices().next_back().map_or(0, |(i, _)| i);
        self.query.split_at(at)
    }

    fn step_folder(&mut self, dt: f32) -> bool {
        let target = if self.open_folder_id.is_some() { 1.0 } else { 0.0 };
        if (target - self.folder_anim).abs() > 0.002 || self.folder_vel.abs() > 0.01 {
            let acc = 380.0 * (target - self.folder_anim) - 36.0 * self.folder_vel;
            self.folder_vel += acc * dt;
            self.folder_anim = (self.folder_anim + self.folder_vel * dt).clamp(0.0, 1.05);
            if (target - self.folder_anim).abs() > 0.002 || self.folder_vel.abs() > 0.01 {
                return true;
            }
        }
        self.folder_anim = target;
        self.folder_vel = 0.0;
        false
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
            Some(LaunchpadHitTarget::Slot(slot)) => self.slot_app(slot).cloned(),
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
                    "Unpin from Front".to_string()
                } else {
                    "Pin to Front".to_string()
                },
            ),
        ];
        if in_start && !is_top_pin {
            items.push((LaunchpadMenuAction::MoveToTop, "Move to First".to_string()));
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
        if crate::apps::is_apps_folder_path(&app.path) {
            // These need a file. The Dock also matches its pins to running windows by file name.
            items.retain(|(action, _)| {
                !matches!(
                    action,
                    LaunchpadMenuAction::RunAsAdmin
                        | LaunchpadMenuAction::TogglePinDock
                        | LaunchpadMenuAction::OpenFileLocation
                        | LaunchpadMenuAction::Properties
                )
            });
        }

        self.context_menu = Some(LaunchpadContextMenu {
            app,
            anchor: [x, y],
            bounds: self.size,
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
            Some(LaunchpadHitTarget::PageDot(page)) => {
                self.go_to_page(page);
                PopupAction::None
            }
            Some(LaunchpadHitTarget::Slot(slot)) => {
                self.pending_power_confirm = None;
                self.pending_quit_confirm = false;
                self.open_slot(slot)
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
            Some(LaunchpadHitTarget::SearchBox) => {
                self.pending_power_confirm = None;
                self.pending_quit_confirm = false;
                PopupAction::None
            }
            // A click beside the apps closes Launchpad, unless it takes back a pending confirm.
            None => {
                let pending = self.pending_power_confirm.take().is_some();
                if std::mem::take(&mut self.pending_quit_confirm) || pending {
                    PopupAction::None
                } else {
                    PopupAction::ClosePopup
                }
            }
        }
    }

    /// Launch the app in `slot`, or open the folder.
    fn open_slot(&mut self, slot: GridSlot) -> PopupAction {
        if let GridSlot::Folder(fi) = slot {
            self.open_folder_id = self.folders.get(fi).map(|f| f.id.clone());
            self.folder_anim = 0.0;
            self.folder_vel = 0.0;
            return PopupAction::None;
        }
        self.slot_app(slot).map_or(PopupAction::None, |app| PopupAction::LaunchApp {
            path: app.path.clone(),
            args: None,
        })
    }

    /// Back to the first page after the search text changed.
    fn query_changed(&mut self) {
        self.scroll_offset = 0.0;
        self.scroll_target = 0.0;
        self.selected_index = 0;
        self.keyboard_nav_active = !self.query.trim().is_empty();
        // Also after a deletion, so that frames keep coming while the caret glides back.
        self.letter_anim = 0.0;
        self.letter_is_new = false;
        self.caret_on = true;
        self.typed_at = Instant::now();
    }

    /// Move the selection by `delta` places, turning the page when it leaves this one.
    fn move_selection(&mut self, delta: isize) {
        self.keyboard_nav_active = true;
        let layout = self.build_layout();
        if let Some(next) = self
            .selected_index
            .checked_add_signed(delta)
            .filter(|&i| i < layout.slots.len())
        {
            self.selected_index = next;
            self.scroll_target = (next / layout.per_page) as f32 * self.size[0];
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
        match key {
            PopupKey::Escape => {
                if self.pending_power_confirm.is_some() || self.pending_quit_confirm {
                    self.pending_power_confirm = None;
                    self.pending_quit_confirm = false;
                    PopupAction::None
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.query_changed();
                    PopupAction::None
                } else {
                    PopupAction::ClosePopup
                }
            }
            // Behind an open folder nothing can be typed or picked.
            _ if self.open_folder_id.is_some() => PopupAction::None,
            PopupKey::Backspace => {
                self.query.pop();
                self.query_changed();
                PopupAction::None
            }
            PopupKey::Char(ch) if !ch.is_control() => {
                self.query.push(ch);
                self.pending_power_confirm = None;
                self.query_changed();
                self.letter_is_new = true;
                PopupAction::None
            }
            PopupKey::Left | PopupKey::Right | PopupKey::Up | PopupKey::Down => {
                let cols = self.build_layout().cols as isize;
                self.move_selection(match key {
                    PopupKey::Left => -1,
                    PopupKey::Right => 1,
                    PopupKey::Up => -cols,
                    _ => cols,
                });
                PopupAction::None
            }
            PopupKey::Enter => match self.visible_slots().get(self.selected_index) {
                Some(&slot) => self.open_slot(slot),
                None => PopupAction::None,
            },
            _ => PopupAction::None,
        }
    }

    /// Keep selection and page inside the grid after it got shorter.
    fn clamp_selection(&mut self) {
        let layout = self.build_layout();
        self.selected_index = self.selected_index.min(layout.slots.len().saturating_sub(1));
        self.scroll_target = self.scroll_target.min(layout.max_scroll);
    }

    /// Emit `UiQuad` + `TextDrawItem` + `PopupIconItem` + `PopupAppIconItem` commands.
    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let mut dl = PopupDrawList::new(self.size[0], self.size[1]);

        // The renderer draws this one as glass.
        dl.push_solid(layout.bounds, theme.surface_bg, 0.0);
        // A veil over the blurred desktop, so labels stay readable without a card behind them
        let veil = if theme.is_light { [1.0, 1.0, 1.0, 0.22] } else { [0.0, 0.0, 0.0, 0.26] };
        dl.push_solid(layout.bounds, veil, 0.0);

        // Search capsule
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

        let text_x = search_icon.right() + 10.0;
        let text_w = layout.search_box.width - 54.0;
        let search_text = |x: f32, y: f32, text: &str, color: [f32; 4]| {
            TextDrawItem::new(
                Rect::new(
                    text_x + x,
                    layout.search_box.y + y,
                    text_w - x,
                    layout.search_box.height,
                ),
                text,
                type_scale::LABEL,
                color,
                TextAlign::Left,
                TextWeight::Regular,
            )
        };
        let [before, full] = self.query_widths;
        if self.query.is_empty() {
            dl.push_text(search_text(4.0, 0.0, "Search", theme.text_muted));
        } else if self.letter_is_new && self.letter_anim < 1.0 && full < text_w {
            // The new letter rises into its place.
            let (rest, letter) = self.split_query();
            let t = 1.0 - (1.0 - self.letter_anim).powi(3);
            if !rest.is_empty() {
                dl.push_text(search_text(0.0, 0.0, rest, theme.text_primary));
            }
            let mut item = search_text(before, (1.0 - t) * 7.0, letter, theme.text_primary);
            item.alpha = t;
            dl.push_text(item);
        } else {
            dl.push_text(search_text(0.0, 0.0, &self.query, theme.text_primary));
        }
        // Nothing can be typed behind an open folder.
        if self.caret_on && self.open_folder_id.is_none() {
            let caret = Rect::new(
                text_x + self.caret_x.min(text_w),
                layout.search_box.center_y() - 8.0,
                2.0,
                16.0,
            );
            dl.push_solid(caret, theme.accent, 1.0);
        }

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

        // An open folder takes the place of the grid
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
                24.0,
            );
            dl.glass_card = Some((dl.quads.len() - 1, alpha_mul));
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
                    dl.push_solid(cell, theme.card_hover_bg, 20.0);
                }
                if let Some(path) = folder_app_paths.get(idx) {
                    let app_name = self.display_name_for_path(path);
                    dl.push_app_icon(icon, path.clone(), path.clone(), icon.width * 0.24);
                    if self.gone.contains(path) {
                        dl.push_solid(icon, theme.card_bg, icon.width * 0.24);
                        dl.push_text(TextDrawItem::new(
                            icon,
                            monogram(&app_name),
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
                Rect::new(card.x + 12.0, card.bottom() - 27.0, card.width - 24.0, 18.0),
                "Click app to launch  •  Right-click or × to remove  •  Esc to close",
                type_scale::CAPTION,
                theme.text_muted,
                TextAlign::Center,
                TextWeight::Regular,
            ));
        } else {
            self.push_grid(&mut dl, &layout, theme);
        }

        // Shared capsules behind the folder and power buttons
        for group in [
            layout.quick_folders.first().zip(layout.quick_folders.last()).map(|(a, b)| (a.1, b.1)),
            layout.power_buttons.first().zip(layout.power_buttons.last()).map(|(a, b)| (a.1, b.1)),
        ]
        .into_iter()
        .flatten()
        {
            let (first, last) = group;
            let capsule = Rect::new(first.x, first.y, last.right() - first.x, first.height)
                .inset(-3.0, -3.0);
            dl.push_solid(capsule, theme.card_bg, capsule.height * 0.5);
        }

        // Windows User Account pill (avatar initial + username + settings gear)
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
            .filter(|p| !p.is_empty() && !self.gone.contains(*p))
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

        // 4 Quick Folder circular icon buttons (Explorer, Documents, Downloads, Pictures)
        for &(folder, rect) in &layout.quick_folders {
            let is_hov = self.hovered == Some(LaunchpadHitTarget::QuickFolder(folder));
            if is_hov {
                dl.push_solid(rect, theme.thumb(), rect.height * 0.5);
            }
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
                push_launchpad_tooltip(&mut dl, rect, folder.label(), true, theme);
            }
        }

        // "Quit Neux" pill to the left of the Power icons; red only while it asks for the second click
        {
            let qr = layout.quit_neux_button;
            let is_armed = self.pending_quit_confirm;
            let is_hov = self.hovered == Some(LaunchpadHitTarget::QuitNeuxButton);
            let bg = if is_armed {
                with_alpha(theme.danger, 0.38)
            } else if is_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            };
            dl.push_solid(qr, bg, qr.height * 0.5);
            dl.push_icon(
                Rect::new(qr.x + 11.0, qr.center_y() - 6.0, 12.0, 12.0),
                SfIconKind::CloseX,
                if is_armed { theme.danger } else { theme.text_secondary },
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
                push_launchpad_tooltip(&mut dl, qr, tip_label, true, theme);
            }
        }

        // 4 crisp circular Power icon buttons (Lock / Sleep / Restart / Shut Down)
        for &(action, rect) in &layout.power_buttons {
            let is_armed = self.pending_power_confirm == Some(action);
            let is_hovered = self.hovered == Some(LaunchpadHitTarget::PowerButton(action));
            let (bg, icon_color) = if is_armed {
                (theme.danger_soft, theme.danger)
            } else if is_hovered {
                (
                    theme.thumb(),
                    if action == PowerAction::Shutdown {
                        theme.danger
                    } else {
                        theme.text_primary
                    },
                )
            } else {
                (theme.fill(0.0), theme.text_secondary)
            };
            if is_armed || is_hovered {
                dl.push_solid(rect, bg, rect.height * 0.5);
            }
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
                push_launchpad_tooltip(&mut dl, rect, tip_label, true, theme);
            }
        }

        // Floating right-click context menu overlay (drawn in overlay layer above all icons/text)
        if let Some(menu) = &self.context_menu {
            let mr = menu.menu_rect();
            dl.push_overlay_solid(
                Rect::new(mr.x + 2.0, mr.y + 4.0, mr.width, mr.height),
                super::MENU_SHADOW,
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

    /// The page of apps on screen, its dots, and the app being dragged.
    fn push_grid(&self, dl: &mut PopupDrawList, layout: &LaunchpadLayout, theme: &PopupTheme) {
        if layout.slots.is_empty() {
            dl.push_text(TextDrawItem::new(
                layout.grid,
                "No Results",
                type_scale::LARGE,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
        }
        let drag = self.drag_state.filter(|d| d.moved);
        for &(slot_idx, cell, icon) in &layout.cells {
            let slot = layout.slots[slot_idx];
            if drag.is_some_and(|d| d.target == Some(slot)) {
                dl.push_bordered(cell, theme.accent_soft, theme.accent, 1.5, 20.0);
                if drag.is_some_and(|d| d.center_overlap) {
                    let tip = match slot {
                        GridSlot::Folder(_) => "Add to Folder",
                        _ => "Create Folder",
                    };
                    push_launchpad_tooltip(dl, cell, tip, false, theme);
                }
            } else if self.keyboard_nav_active && self.selected_index == slot_idx {
                dl.push_solid(cell, theme.accent_soft, 20.0);
            } else if drag.is_none() && self.hovered == Some(LaunchpadHitTarget::Slot(slot)) {
                dl.push_solid(cell, theme.card_hover_bg, 20.0);
            }
            if drag.is_some_and(|d| d.src == slot) {
                continue; // It hangs on the pointer instead.
            }

            let label = if let GridSlot::Folder(fi) = slot {
                let folder = &self.folders[fi];
                let radius = icon.width * 0.24;
                if theme.glass_rims {
                    dl.push_solid(icon, theme.card_bg, radius); // `add_glass_rims` lights its edge
                } else {
                    dl.push_bordered(icon, theme.fill(0.11), theme.fill(0.22), 1.0, radius);
                }
                let (mini, gap) = (icon.width * 0.35, icon.width * 0.07);
                let pad = (icon.width - mini * 2.0 - gap) * 0.5;
                for (i, path) in folder.app_paths.iter().take(4).enumerate() {
                    let at = Rect::new(
                        icon.x + pad + (i % 2) as f32 * (mini + gap),
                        icon.y + pad + (i / 2) as f32 * (mini + gap),
                        mini,
                        mini,
                    );
                    self.push_app(dl, at, path, &self.display_name_for_path(path), type_scale::BODY, theme);
                }
                folder.name.clone()
            } else if let Some(app) = self.slot_app(slot) {
                self.push_app(dl, icon, &app.path, &app.name, type_scale::DISPLAY, theme);
                app.name.clone()
            } else {
                continue;
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(cell.x + 4.0, icon.bottom() + 6.0, cell.width - 8.0, 20.0),
                label,
                type_scale::LABEL,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
        }

        for (page, rect) in layout.page_dots.iter().enumerate() {
            let hovered = self.hovered == Some(LaunchpadHitTarget::PageDot(page));
            let alpha = match (page == self.page(), hovered) {
                (true, _) => 0.95,
                (_, true) => 0.6,
                _ => 0.32,
            };
            let color = with_alpha(theme.text_primary, alpha);
            dl.push_circle(rect.center_x(), rect.center_y(), 3.5, color);
        }

        if let Some((d, app)) = drag.and_then(|d| Some((d, self.slot_app(d.src)?))) {
            let size = layout.cells.first().map_or(FOLDER_ICON_SIZE, |c| c.2.width);
            let at = Rect::new(d.pos[0] - size * 0.5, d.pos[1] - size * 0.5, size, size);
            self.push_app(dl, at, &app.path, &app.name, type_scale::DISPLAY, theme);
        }
    }

    /// An app icon, with the initial of its name on top when the app is gone from disk.
    fn push_app(
        &self,
        dl: &mut PopupDrawList,
        rect: Rect,
        path: &str,
        name: &str,
        font_size: f32,
        theme: &PopupTheme,
    ) {
        let radius = rect.width * 0.24;
        dl.push_app_icon(rect, path, path, radius);
        if self.gone.contains(path) {
            dl.push_solid(rect, theme.card_bg, radius);
            dl.push_text(TextDrawItem::new(
                rect,
                monogram(name),
                font_size,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::Bold,
            ));
        }
    }
}

fn monogram(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "•".to_string(), |c| c.to_ascii_uppercase().to_string())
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
        .clamp(EDGE_PAD, (dl.size[0] - EDGE_PAD - tip_w).max(EDGE_PAD));
    let tip_y = if place_below {
        (anchor.bottom() + 6.0).min(dl.size[1] - EDGE_PAD - tip_h)
    } else {
        (anchor.y - tip_h - 4.0).max(EDGE_PAD)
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

/// Every app in the Start Menu, A-Z: `.lnk` shortcuts plus Store apps, which have none. Listing
/// the Store apps and reading every shortcut is slow, so call this off the UI thread.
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
    with_store_apps(index_lnk_files_in_dirs(&dirs), crate::apps::store_apps())
}

/// Add `(name, path)` Store apps to `apps`, keeping it A-Z. A shortcut of the same name wins.
fn with_store_apps(apps: Vec<LaunchpadApp>, store: Vec<(String, String)>) -> Vec<LaunchpadApp> {
    let mut by_name: BTreeMap<String, LaunchpadApp> =
        apps.into_iter().map(|a| (a.name.to_lowercase(), a)).collect();
    for (name, path) in store {
        by_name
            .entry(name.to_lowercase())
            .or_insert_with(|| LaunchpadApp::new(name, path));
    }
    by_name.into_values().collect()
}

/// Recursively index `.lnk` files across `dirs`, skipping uninstall/help links and links to
/// documents, web pages and folders,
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
        if !crate::apps::shortcut_opens_app(&path) {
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

    /// 40 pinned apps and 3 others: two pages at 1920x1080.
    fn sample_launchpad() -> LaunchpadState {
        let mut lp = LaunchpadState::default();
        for i in 0..40 {
            lp.pinned_apps.push(LaunchpadApp::new(
                format!("Pinned {i:02}"),
                format!("C:\\Apps\\pinned_{i}.exe"),
            ));
        }
        lp.all_apps = vec![
            LaunchpadApp::new("Calculator", "C:\\Windows\\calc.exe"),
            LaunchpadApp::new("Notepad", "C:\\Windows\\notepad.exe"),
            LaunchpadApp::new("Terminal", "C:\\Windows\\wt.exe"),
        ];
        lp
    }

    fn settle(lp: &mut LaunchpadState) {
        while lp.step_scroll(0.016) {}
    }

    #[test]
    fn layout_fills_the_monitor_without_overlaps_at_every_size() {
        for size in [[1920.0, 1080.0], [2560.0, 1440.0], [1366.0, 768.0], [1080.0, 1920.0], [800.0, 600.0]] {
            let lp = LaunchpadState { size, ..sample_launchpad() };
            let layout = lp.build_layout();
            assert_eq!([layout.bounds.width, layout.bounds.height], size);
            // Top row, left to right
            let mut row = vec![layout.settings_button];
            row.extend(layout.quick_folders.iter().map(|f| f.1));
            row.extend([layout.search_box, layout.refresh_button, layout.quit_neux_button]);
            row.extend(layout.power_buttons.iter().map(|p| p.1));
            assert!(row.windows(2).all(|w| w[0].right() < w[1].x), "{size:?} {row:?}");
            assert!(row.last().unwrap().right() < size[0]);
            // The grid and its dots stay between the top row and the Dock.
            assert_eq!(layout.cells.len(), layout.per_page.min(layout.slots.len()));
            for &(_, cell, icon) in &layout.cells {
                assert!(cell.y >= layout.grid.y && cell.bottom() <= layout.grid.bottom() + 0.5);
                assert!(icon.width >= 48.0 && icon.bottom() + 26.0 <= cell.bottom() + 6.5);
            }
            assert!(layout.page_dots.iter().all(|d| {
                d.center_y() > layout.grid.bottom() && d.center_y() < size[1] - 110.0
            }));
        }
    }

    #[test]
    fn grid_holds_every_app_once_folders_then_pins_then_the_rest() {
        let mut lp = sample_launchpad();
        // Also indexed, so it must not show twice.
        lp.pinned_apps.push(LaunchpadApp::new("Notepad", "c:\\windows\\NOTEPAD.exe"));
        let (a, b) = (lp.pinned_apps[0].clone(), lp.all_apps[0].clone());
        lp.create_folder_from_apps(&a, &b);
        let slots = lp.visible_slots();
        assert_eq!(slots.len(), 1 + 40 + 1);
        assert_eq!(slots[0], GridSlot::Folder(0));
        assert_eq!(slots[1], GridSlot::Pinned(1));
        assert_eq!(slots[41], GridSlot::App(2));
        // Searching finds apps inside folders too.
        lp.query = "calc".to_string();
        assert_eq!(lp.visible_slots(), vec![GridSlot::App(0)]);
    }

    #[test]
    fn wheel_dots_and_arrow_keys_turn_pages() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        assert_eq!((layout.cols, layout.per_page, layout.pages), (7, 35, 2));

        // A touchpad's fractions add up to one page, and its tail does not turn another.
        lp.handle_scroll(-0.5);
        assert_eq!(lp.scroll_target, 0.0);
        lp.handle_scroll(-0.5);
        assert_eq!(lp.scroll_target, 1920.0);
        assert!(lp.step_scroll(0.016));
        assert!(lp.scroll_offset > 0.0 && lp.scroll_offset < 1920.0);
        lp.handle_scroll(1.0);
        assert_eq!(lp.scroll_target, 1920.0);
        settle(&mut lp);
        assert_eq!(lp.build_layout().cells[0].0, 35);
        lp.handle_scroll(-1.0);
        assert_eq!(lp.scroll_target, 1920.0, "no page after the last");

        let dot = layout.page_dots[0];
        lp.handle_click(dot.center_x(), dot.center_y());
        settle(&mut lp);
        assert_eq!(lp.scroll_offset, 0.0);

        lp.handle_key(PopupKey::Right);
        assert_eq!(lp.selected_index, 1);
        for _ in 0..5 {
            lp.handle_key(PopupKey::Down);
        }
        assert_eq!((lp.selected_index, lp.scroll_target), (36, 1920.0));
        lp.handle_key(PopupKey::Up);
        assert_eq!((lp.selected_index, lp.scroll_target), (29, 0.0));
    }

    #[test]
    fn typing_filters_enter_launches_and_escape_clears_before_closing() {
        let mut lp = sample_launchpad();
        lp.handle_scroll(-1.0);
        for ch in "term".chars() {
            lp.handle_key(PopupKey::Char(ch));
        }
        assert_eq!((lp.scroll_offset, lp.scroll_target), (0.0, 0.0));
        assert_eq!(
            lp.handle_key(PopupKey::Enter),
            PopupAction::LaunchApp { path: "C:\\Windows\\wt.exe".to_string(), args: None }
        );
        lp.handle_key(PopupKey::Char('x'));
        assert_eq!(lp.handle_key(PopupKey::Enter), PopupAction::None);
        let dl = lp.build_draw_list(&PopupTheme::default());
        assert!(dl.texts.iter().any(|t| t.text == "No Results"));
        assert_eq!(lp.handle_key(PopupKey::Escape), PopupAction::None);
        assert!(lp.query.is_empty());
        assert_eq!(lp.handle_key(PopupKey::Escape), PopupAction::ClosePopup);
    }

    #[test]
    fn a_click_beside_the_apps_closes_and_the_buttons_still_work() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        assert_eq!(lp.handle_click(10.0, 500.0), PopupAction::ClosePopup);
        assert_eq!(
            lp.handle_click(layout.search_box.center_x(), layout.search_box.center_y()),
            PopupAction::None
        );
        assert_eq!(
            lp.handle_click(layout.settings_button.center_x(), layout.settings_button.center_y()),
            PopupAction::OpenSettings
        );
        assert_eq!(
            lp.handle_click(layout.refresh_button.center_x(), layout.refresh_button.center_y()),
            PopupAction::RefreshLaunchpadIndex
        );
        let explorer = layout.quick_folders[0].1;
        assert!(matches!(
            lp.handle_click(explorer.center_x(), explorer.center_y()),
            PopupAction::OpenPath(_)
        ));

        // Shut down asks for a second click; a click elsewhere only takes that back.
        let shutdown = layout.power_buttons[3].1;
        let click = |lp: &mut LaunchpadState| {
            lp.handle_click(shutdown.center_x(), shutdown.center_y())
        };
        assert_eq!(click(&mut lp), PopupAction::None);
        assert_eq!(lp.handle_click(10.0, 500.0), PopupAction::None);
        assert_eq!(lp.pending_power_confirm, None);
        assert_eq!(click(&mut lp), PopupAction::None);
        assert_eq!(click(&mut lp), PopupAction::PowerCommand(PowerAction::Shutdown));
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
    fn store_apps_join_the_index_and_shortcuts_win() {
        let claude = "shell:AppsFolder\\Claude_x!Claude";
        let apps = with_store_apps(
            vec![
                LaunchpadApp::new("Alpha", "C:\\Alpha.lnk"),
                LaunchpadApp::new("Zebra", "C:\\Zebra.lnk"),
            ],
            vec![
                ("Claude".into(), claude.into()),
                ("ZEBRA".into(), "shell:AppsFolder\\Zebra_x!App".into()),
            ],
        );
        let paths: Vec<_> = apps.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, ["C:\\Alpha.lnk", claude, "C:\\Zebra.lnk"]);

        // Pinned, it does not count as a deleted file, and its menu has no file actions.
        let mut lp = LaunchpadState { pinned_apps: vec![apps[1].clone()], ..Default::default() };
        lp.reset_transient();
        assert!(lp.gone.is_empty());
        let cell = lp.build_layout().cells[0].1;
        lp.handle_right_click(cell.center_x(), cell.center_y());
        let actions: Vec<_> = lp.context_menu.unwrap().items.iter().map(|(a, _)| *a).collect();
        assert_eq!(
            actions,
            [
                LaunchpadMenuAction::Open,
                LaunchpadMenuAction::TogglePinStart,
                LaunchpadMenuAction::CopyPath,
                LaunchpadMenuAction::Uninstall,
            ]
        );
    }

    /// Reads the apps of this PC: `cargo test -p neux-dock live_store_apps -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_store_apps_have_icons() {
        let start = std::time::Instant::now();
        let store = crate::apps::store_apps();
        println!("{} Store apps in {:?}", store.len(), start.elapsed());
        assert!(!store.is_empty());
        let start = std::time::Instant::now();
        let index = index_start_menu_apps();
        println!("{} apps in {:?}", index.len(), start.elapsed());
        for app in &index {
            println!("  {}", app.name);
        }
        for (name, path) in &store {
            let icon = crate::icons::extract_app_icon_64(path, None).is_some();
            let listed = index.iter().any(|a| a.name.eq_ignore_ascii_case(name));
            println!("{name} | {path} | icon={icon} listed={listed}");
            assert!(listed, "{name} is not in Launchpad");
        }
    }

    #[test]
    fn custom_user_profile_is_shown() {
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
    }

    #[test]
    fn right_click_context_menu_supports_unpin_move_to_first_dock_pin_and_actions() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        let (_, cell2, _) = layout.cells[2];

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

        // Click Move to First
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

        // Right-click top app and unpin
        let layout2 = lp.build_layout();
        let (_, cell0, _) = layout2.cells[0];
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
    fn dragging_reorders_pins_and_pins_other_apps() {
        let mut lp = sample_launchpad();
        lp.pinned_apps.truncate(3);
        let layout = lp.build_layout();
        let (c0, c2) = (layout.cells[0].1, layout.cells[2].1);

        // Onto the edge of the third pin
        lp.begin_drag(c0.center_x(), c0.center_y());
        lp.handle_pointer_move(c2.x + 4.0, c2.center_y());
        assert!(matches!(lp.end_drag(), Some(PopupAction::SaveLaunchpadPins(_))));
        assert_eq!(lp.pinned_apps[2].name, "Pinned 00");

        // An app that is not pinned gets pinned where it is dropped.
        let calc = layout.cells[3].1;
        lp.begin_drag(calc.center_x(), calc.center_y());
        lp.handle_pointer_move(c0.x + 4.0, c0.center_y());
        assert!(matches!(lp.end_drag(), Some(PopupAction::SaveLaunchpadPins(_))));
        assert_eq!(lp.pinned_apps[0].name, "Calculator");
        assert_eq!(lp.visible_slots().len(), 6);

        // Between the other apps there is no order to change.
        let (notepad, terminal) = (layout.cells[4].1, layout.cells[5].1);
        lp.begin_drag(notepad.center_x(), notepad.center_y());
        lp.handle_pointer_move(terminal.x + 4.0, terminal.center_y());
        assert_eq!(lp.end_drag(), Some(PopupAction::None));

        // A press that never moved is a click.
        lp.begin_drag(c0.center_x(), c0.center_y());
        assert_eq!(lp.end_drag(), None);
    }

    #[test]
    fn launchpad_app_folders_create_add_open_launch_and_unfolder() {
        let mut lp = sample_launchpad();
        let layout = lp.build_layout();
        let (_, c0, _) = layout.cells[0];
        let (_, _, i1) = layout.cells[1];
        let app0_path = lp.pinned_apps[0].path.clone();
        let app1_path = lp.pinned_apps[1].path.clone();
        let app2_path = lp.pinned_apps[2].path.clone();

        // 1. Drag app 0 onto the CENTER of app 1 -> creates a new folder
        lp.begin_drag(c0.center_x(), c0.center_y());
        lp.handle_pointer_move(i1.center_x(), i1.center_y());
        assert!(lp.drag_state.unwrap().center_overlap);
        let action = lp.end_drag();
        assert!(matches!(action, Some(PopupAction::SaveLaunchpadFolders(ref f)) if f.len() == 1));
        assert_eq!(lp.folders.len(), 1);
        assert_eq!(lp.folders[0].app_paths, vec![app1_path.clone(), app0_path.clone()]);

        // 2. Folder renders as 2x2 preview in slot 0; drag app 2 onto folder to add it
        let layout2 = lp.build_layout();
        assert!(matches!(layout2.slots[0], GridSlot::Folder(0)));
        let (_, folder_cell, _) = layout2.cells[0];
        let (_, app2_cell, _) = layout2.cells[1]; // app 2 is now first loose app
        lp.begin_drag(app2_cell.center_x(), app2_cell.center_y());
        lp.handle_pointer_move(folder_cell.center_x(), folder_cell.center_y());
        let add_action = lp.end_drag();
        assert!(matches!(add_action, Some(PopupAction::SaveLaunchpadFolders(_))));
        assert_eq!(lp.folders[0].app_paths.len(), 3);
        assert!(lp.folders[0].app_paths.contains(&app2_path));

        // 3. Click folder -> opens inline overlay grid
        let layout3 = lp.build_layout();
        let (_, fcell, _) = layout3.cells[0];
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
    fn typed_letter_fades_in_and_the_caret_follows() {
        let theme = PopupTheme::default();
        let mut lp = sample_launchpad();
        lp.handle_key(PopupKey::Char('a'));
        lp.handle_key(PopupKey::Char('\u{e9}'));
        assert_eq!(lp.split_query(), ("a", "\u{e9}"));
        lp.query_widths = [8.0, 16.0];
        assert!(lp.step_anim(0.016));
        let faded = |lp: &LaunchpadState| {
            lp.build_draw_list(&theme).texts.iter().any(|t| t.text == "\u{e9}" && t.alpha < 1.0)
        };
        assert!(faded(&lp) && lp.caret_x > 0.0 && lp.caret_x < 16.0);
        for _ in 0..60 {
            lp.step_anim(0.016);
        }
        assert_eq!(lp.caret_x, 16.0);
        assert!(lp.build_draw_list(&theme).texts.iter().any(|t| t.text == "a\u{e9}"));
        // Deleting a letter must not fade in the one before it.
        lp.handle_key(PopupKey::Backspace);
        assert!(lp.build_draw_list(&theme).texts.iter().any(|t| t.text == "a" && t.alpha == 1.0));
    }

    #[test]
    fn folder_card_zooms_in_and_settles() {
        let mut lp = sample_launchpad();
        assert!(!lp.step_anim(0.016));
        let (a, b) = (lp.pinned_apps[0].clone(), lp.pinned_apps[1].clone());
        lp.create_folder_from_apps(&a, &b);
        lp.open_folder_id = Some(lp.folders[0].id.clone());
        assert!(lp.step_anim(0.016));
        assert!(lp.folder_anim > 0.0);
        for _ in 0..120 {
            lp.step_anim(0.016);
        }
        assert!(!lp.step_anim(0.016));
        assert_eq!(lp.folder_anim, 1.0);
    }

    #[test]
    fn launchpad_has_no_stuck_background_on_first_app_until_hover_or_keyboard_nav() {
        let mut lp = sample_launchpad();
        lp.reset_transient();
        let theme = PopupTheme::default();
        let layout = lp.build_layout();
        let (_, cell0, _) = layout.cells[0];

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
        let (_, cell1, _) = layout.cells[1];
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
