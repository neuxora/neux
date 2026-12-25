//! Lucent-Obsidian Liquid Glass right-click context menu for Dock apps and the Dock bar.
//!
//! Renders a crisp, compact macOS-style translucent menu with:
//! - App target actions: `Open` / `New Window`, `Pin to Dock` / `Unpin from Dock`,
//!   `Minimize` / `Restore`, and `Close Window` (destructive tint).
//! - Dock bar target actions: `Auto-Hide Dock` (with active indicator), `Dock Settings`,
//!   `Reload Dock`, and `Quit Neux` (destructive tint).

use crate::apps::WindowInfo;
use crate::sf_icons::SfIconKind;

use super::{on_color, type_scale,
    PopupAction, PopupDrawList, PopupKey, PopupTheme, PowerAction, Rect, TextAlign, TextDrawItem,
    TextWeight,
};

pub const CONTEXT_MENU_WIDTH: f32 = 208.0;
/// ponytail: the Window menu lists this many windows and does not scroll.
const MAX_LISTED_WINDOWS: usize = 15;
const MENU_PAD_X: f32 = 6.0;
const MENU_PAD_Y: f32 = 6.0;
const ROW_HEIGHT: f32 = 30.0;
const SEPARATOR_HEIGHT: f32 = 9.0;
const MENU_CORNER_RADIUS: f32 = 16.0;
const ROW_CORNER_RADIUS: f32 = 10.0;

/// What the user right-clicked on the Dock to open the context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextMenuTarget {
    App {
        app_id: String,
        exe_path: String,
        pinned: bool,
        running: bool,
        hwnd: Option<isize>,
        pid: Option<u32>,
    },
    TrayApp {
        pid: u32,
        name: String,
        exe_path: String,
    },
    PhotoGifWidget {
        current_aspect: String,
    },
    DockBar,
}

/// Single interactive row inside a [`ContextMenuState`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContextMenuItem {
    pub label: String,
    pub icon: Option<SfIconKind>,
    pub action: PopupAction,
    pub destructive: bool,
    pub separator_before: bool,
    pub checked: bool,
    pub enabled: bool,
}

impl ContextMenuItem {
    pub fn new(label: impl Into<String>, action: PopupAction) -> Self {
        Self {
            label: label.into(),
            icon: None,
            action,
            destructive: false,
            separator_before: false,
            checked: false,
            enabled: true,
        }
    }

    pub fn with_icon(mut self, icon: SfIconKind) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn with_separator_before(mut self) -> Self {
        self.separator_before = true;
        self
    }

    pub fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// Pure computed geometry for the right-click context menu.
#[derive(Debug, Clone)]
pub struct ContextMenuLayout {
    pub bounds: Rect,
    pub rows: Vec<(usize, Rect)>,
    pub separators: Vec<Rect>,
}

impl ContextMenuLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        for &(idx, rect) in &self.rows {
            if rect.contains(x, y) {
                return Some(idx);
            }
        }
        None
    }
}

/// State model for the Lucent-style Liquid Glass right-click context menu.
#[derive(Debug, Clone, Default)]
pub struct ContextMenuState {
    pub target: Option<ContextMenuTarget>,
    pub items: Vec<ContextMenuItem>,
    pub hovered_index: Option<usize>,
    pub selected_index: Option<usize>,
    pub auto_hide_enabled: bool,
    /// The Restart or Shut Down row that was chosen once and waits for the second time.
    armed: Option<usize>,
}

impl ContextMenuState {
    /// Populate menu items for `target` and reset transient hover/selection state.
    pub fn open_for_target(&mut self, target: ContextMenuTarget) {
        self.items = build_items_for_target(&target, self.auto_hide_enabled);
        self.target = Some(target);
        self.reset_transient();
    }

    /// Show `items` that belong to the menu bar, not to something on the Dock.
    pub fn open_with(&mut self, items: Vec<ContextMenuItem>) {
        self.items = items;
        self.target = None;
        self.reset_transient();
    }

    /// Convenience helper to open the Dock bar context menu with the current auto-hide flag.
    pub fn open_for_dock_bar(&mut self, auto_hide_enabled: bool) {
        self.auto_hide_enabled = auto_hide_enabled;
        self.open_for_target(ContextMenuTarget::DockBar);
    }

    pub fn reset_transient(&mut self) {
        self.hovered_index = None;
        self.selected_index = None;
        self.armed = None;
    }

    /// Choose row `idx`. Restart and Shut Down only arm the first time.
    fn activate(&mut self, idx: usize) -> PopupAction {
        let was_armed = self.armed.take() == Some(idx);
        let Some(item) = self.items.get(idx).filter(|i| i.enabled) else {
            return PopupAction::None;
        };
        let ends_session = matches!(
            item.action,
            PopupAction::PowerCommand(PowerAction::Restart | PowerAction::Shutdown)
        );
        if ends_session && !was_armed {
            self.armed = Some(idx);
            return PopupAction::None;
        }
        item.action.clone()
    }

    pub fn preferred_size(&self) -> [f32; 2] {
        let layout = self.build_layout();
        [layout.bounds.width, layout.bounds.height]
    }

    pub fn build_layout(&self) -> ContextMenuLayout {
        let mut y = MENU_PAD_Y;
        let inner_w = CONTEXT_MENU_WIDTH - MENU_PAD_X * 2.0;
        let mut rows = Vec::with_capacity(self.items.len());
        let mut separators = Vec::new();

        for (idx, item) in self.items.iter().enumerate() {
            if item.separator_before && idx > 0 {
                let sep_y = y + (SEPARATOR_HEIGHT - 1.0) * 0.5;
                separators.push(Rect::new(MENU_PAD_X + 8.0, sep_y, inner_w - 16.0, 1.0));
                y += SEPARATOR_HEIGHT;
            }
            let rect = Rect::new(MENU_PAD_X, y, inner_w, ROW_HEIGHT);
            rows.push((idx, rect));
            y += ROW_HEIGHT;
        }

        let total_h = (y + MENU_PAD_Y).max(ROW_HEIGHT + MENU_PAD_Y * 2.0);
        ContextMenuLayout {
            bounds: Rect::new(0.0, 0.0, CONTEXT_MENU_WIDTH, total_h),
            rows,
            separators,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let layout = self.build_layout();
        self.hovered_index = layout
            .hit_test(x, y)
            .filter(|&idx| self.items.get(idx).is_some_and(|item| item.enabled));
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        let Some(idx) = layout.hit_test(x, y) else {
            return PopupAction::None;
        };
        self.activate(idx)
    }

    pub fn handle_key(&mut self, key: PopupKey) -> PopupAction {
        match key {
            PopupKey::Escape => PopupAction::ClosePopup,
            PopupKey::Down => {
                self.step_selection(1);
                PopupAction::None
            }
            PopupKey::Up => {
                self.step_selection(-1);
                PopupAction::None
            }
            PopupKey::Enter => {
                let idx = self.selected_index.or(self.hovered_index);
                idx.map_or(PopupAction::None, |i| self.activate(i))
            }
            _ => PopupAction::None,
        }
    }

    fn step_selection(&mut self, delta: isize) {
        let len = self.items.len();
        if len == 0 {
            self.selected_index = None;
            return;
        }
        let start = match self.selected_index {
            Some(i) => i as isize,
            None => {
                if delta > 0 {
                    -1
                } else {
                    len as isize
                }
            }
        };
        for step in 1..=len {
            let candidate = (start + delta * step as isize).rem_euclid(len as isize) as usize;
            if self.items[candidate].enabled {
                self.selected_index = Some(candidate);
                self.hovered_index = Some(candidate);
                return;
            }
        }
        self.selected_index = None;
    }

    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let mut dl = PopupDrawList::new(layout.bounds.width, layout.bounds.height);
        dl.quads.reserve(self.items.len() + layout.separators.len() + 2);
        dl.texts.reserve(self.items.len());

        // Lucent-Obsidian translucent smoked glass shell with single 1px rim
        dl.push_bordered(
            layout.bounds,
            theme.surface_bg,
            theme.border_color,
            1.0,
            MENU_CORNER_RADIUS,
        );

        for &sep in &layout.separators {
            dl.push_solid(sep, theme.divider_color, 0.5);
        }

        let active_idx = self.hovered_index.or(self.selected_index);

        for &(idx, rect) in &layout.rows {
            let Some(item) = self.items.get(idx) else {
                continue;
            };
            let is_highlighted = item.enabled && active_idx == Some(idx);
            // Red marks a destructive row through its icon and highlight; red words on clear
            // glass are hard to read.
            let tint = if item.destructive {
                theme.danger
            } else {
                theme.accent
            };
            let fg = if !item.enabled {
                theme.text_muted
            } else if is_highlighted {
                dl.push_solid(rect, tint, ROW_CORNER_RADIUS);
                on_color(tint)
            } else {
                theme.text_primary
            };

            let text_x = if let Some(icon) = item.icon {
                let icon_rect = Rect::new(rect.x + 10.0, rect.center_y() - 7.0, 14.0, 14.0);
                let icon_color = if is_highlighted || !item.enabled {
                    fg
                } else if item.destructive {
                    theme.danger
                } else {
                    theme.text_secondary
                };
                dl.push_icon(icon_rect, icon, icon_color);
                rect.x + 32.0
            } else {
                rect.x + 12.0
            };

            let right_reserve = if item.checked { 24.0 } else { 10.0 };
            let text_w = (rect.right() - text_x - right_reserve).max(40.0);
            let label = match item.action {
                PopupAction::PowerCommand(p) if self.armed == Some(idx) => p.confirm_label().into(),
                _ => item.label.clone(),
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(text_x, rect.y, text_w, rect.height),
                label,
                type_scale::LABEL,
                fg,
                TextAlign::Left,
                TextWeight::Medium,
            ));

            if item.checked {
                let dot = if is_highlighted { fg } else { theme.accent };
                dl.push_circle(rect.right() - 12.0, rect.center_y(), 3.2, dot);
            }
        }

        dl
    }
}

/// The menu under the logo in the menu bar.
pub fn logo_menu() -> Vec<ContextMenuItem> {
    let section = |s: &str| PopupAction::OpenSettingsAt { section: s.to_string() };
    let mut items = vec![
        ContextMenuItem::new("About Neux", section("About")),
        ContextMenuItem::new(
            "Settings...",
            PopupAction::OpenWindowsSettings("ms-settings:".to_string()),
        ),
    ];
    items.extend(PowerAction::ALL.map(|p| ContextMenuItem::new(p.label(), PopupAction::PowerCommand(p))));
    items[2].separator_before = true;
    items.push(ContextMenuItem::new("Quit Neux", PopupAction::QuitApp).with_separator_before());
    items
}

/// The menu under the active app's name. `windows` are all of that app's windows.
pub fn app_menu(name: &str, windows: &[WindowInfo]) -> Vec<ContextMenuItem> {
    let all = windows.iter().map(|w| w.hwnd).collect();
    vec![ContextMenuItem::new(format!("Quit {name}"), PopupAction::CloseAppWindows(all))]
}

/// The Window menu for `windows`, the active one first. `maximized` is `None` when the active
/// window cannot be maximized.
pub fn window_menu(windows: &[WindowInfo], maximized: Option<bool>) -> Vec<ContextMenuItem> {
    let Some(active) = windows.first().map(|w| w.hwnd) else {
        return Vec::new();
    };
    let zoom = if maximized == Some(true) { "Restore" } else { "Maximize" };
    let mut items = vec![
        ContextMenuItem::new("Minimize", PopupAction::ToggleMinimizeWindow(active)),
        ContextMenuItem::new(zoom, PopupAction::ToggleMaximizeWindow(active))
            .with_enabled(maximized.is_some()),
        ContextMenuItem::new("Close", PopupAction::CloseAppWindow(active)),
    ];
    items.extend(windows.iter().take(MAX_LISTED_WINDOWS).map(|w| {
        ContextMenuItem::new(w.title.clone(), PopupAction::FocusWindow(w.hwnd))
            .with_checked(w.hwnd == active)
    }));
    items[3].separator_before = true;
    items
}

fn build_items_for_target(
    target: &ContextMenuTarget,
    auto_hide_enabled: bool,
) -> Vec<ContextMenuItem> {
    match target {
        ContextMenuTarget::App {
            app_id,
            exe_path,
            pinned,
            running,
            hwnd,
            pid,
        } => {
            let mut items = Vec::with_capacity(8);
            let has_exe = !exe_path.trim().is_empty();
            let open_label = if *running { "New Window" } else { "Open" };
            items.push(
                ContextMenuItem::new(
                    open_label,
                    PopupAction::LaunchApp {
                        path: exe_path.clone(),
                        args: None,
                    },
                )
                .with_icon(SfIconKind::PopOut)
                .with_enabled(has_exe),
            );
            items.push(
                ContextMenuItem::new(
                    "Run as Administrator",
                    PopupAction::RunAsAdmin(exe_path.clone()),
                )
                .with_icon(SfIconKind::AskNeux)
                .with_enabled(has_exe),
            );
            items.push(
                ContextMenuItem::new(
                    "Open File Location",
                    PopupAction::OpenFileLocation(exe_path.clone()),
                )
                .with_icon(SfIconKind::FileShelf)
                .with_enabled(has_exe),
            );

            if *pinned {
                items.push(
                    ContextMenuItem::new(
                        "Unpin from Dock",
                        PopupAction::UnpinApp(app_id.clone()),
                    )
                    .with_icon(SfIconKind::Launchpad)
                    .with_separator_before(),
                );
            } else {
                items.push(
                    ContextMenuItem::new("Pin to Dock", PopupAction::PinApp(exe_path.clone()))
                        .with_icon(SfIconKind::Launchpad)
                        .with_separator_before()
                        .with_enabled(has_exe),
                );
            }

            if *running {
                let valid_hwnd = hwnd.filter(|&h| h != 0);
                items.push(
                    ContextMenuItem::new(
                        "Minimize / Restore",
                        valid_hwnd
                            .map(PopupAction::ToggleMinimizeWindow)
                            .unwrap_or(PopupAction::None),
                    )
                    .with_icon(SfIconKind::Monitor)
                    .with_separator_before()
                    .with_enabled(valid_hwnd.is_some()),
                );
                items.push(
                    ContextMenuItem::new(
                        "Close Window",
                        valid_hwnd
                            .map(PopupAction::CloseAppWindow)
                            .unwrap_or(PopupAction::None),
                    )
                    .with_icon(SfIconKind::CloseX)
                    .destructive()
                    .with_enabled(valid_hwnd.is_some()),
                );
                items.push(
                    ContextMenuItem::new(
                        "End Task",
                        PopupAction::EndTask {
                            pid: *pid,
                            exe_path: exe_path.clone(),
                        },
                    )
                    .with_icon(SfIconKind::PowerShutdown)
                    .destructive()
                    .with_enabled(pid.is_some() || has_exe),
                );
            }

            items
        }
        ContextMenuTarget::TrayApp {
            pid,
            name: _,
            exe_path,
        } => {
            let has_exe = !exe_path.trim().is_empty();
            vec![
                ContextMenuItem::new(
                    "Open / Focus",
                    PopupAction::ActivateTrayApp {
                        pid: *pid,
                        exe_path: exe_path.clone(),
                        tray_hwnd: 0,
                        uid: 0,
                        callback_msg: 0,
                        version: 0,
                    },
                )
                .with_icon(SfIconKind::PopOut),
                ContextMenuItem::new(
                    "Open File Location",
                    PopupAction::OpenFileLocation(exe_path.clone()),
                )
                .with_icon(SfIconKind::FileShelf)
                .with_enabled(has_exe),
                ContextMenuItem::new(
                    "End Task",
                    PopupAction::EndTask {
                        pid: Some(*pid),
                        exe_path: exe_path.clone(),
                    },
                )
                .with_icon(SfIconKind::PowerShutdown)
                .with_separator_before()
                .destructive(),
            ]
        }
        ContextMenuTarget::PhotoGifWidget { current_aspect } => {
            let cur = current_aspect.to_ascii_lowercase();
            vec![
                ContextMenuItem::new(
                    "Dock Size: Auto Ratio",
                    PopupAction::SetPhotoGifAspect("auto".to_string()),
                )
                .with_icon(SfIconKind::Monitor)
                .with_checked(cur.is_empty() || cur == "auto"),
                ContextMenuItem::new(
                    "Dock Size: 1:1 Square",
                    PopupAction::SetPhotoGifAspect("square".to_string()),
                )
                .with_icon(SfIconKind::Monitor)
                .with_checked(cur == "square"),
                ContextMenuItem::new(
                    "Dock Size: 4:3 Medium",
                    PopupAction::SetPhotoGifAspect("wide43".to_string()),
                )
                .with_icon(SfIconKind::Monitor)
                .with_checked(cur == "wide43"),
                ContextMenuItem::new(
                    "Dock Size: 16:9 Wide",
                    PopupAction::SetPhotoGifAspect("wide169".to_string()),
                )
                .with_icon(SfIconKind::Monitor)
                .with_checked(cur == "wide169"),
                ContextMenuItem::new("Choose Photo / GIF", PopupAction::ChoosePhotoGif)
                    .with_icon(SfIconKind::FileShelf)
                    .with_separator_before(),
                ContextMenuItem::new("Clear Photo / GIF", PopupAction::ClearPhotoGif)
                    .with_icon(SfIconKind::CloseX)
                    .destructive(),
            ]
        }
        ContextMenuTarget::DockBar => vec![
            ContextMenuItem::new("Auto-Hide Dock", PopupAction::ToggleAutoHide)
                .with_icon(SfIconKind::Monitor)
                .with_checked(auto_hide_enabled),
            ContextMenuItem::new("Dock Settings", PopupAction::OpenSettings)
                .with_icon(SfIconKind::Settings),
            ContextMenuItem::new("Reload Dock", PopupAction::ReloadDock)
                .with_icon(SfIconKind::PowerRestart)
                .with_separator_before(),
            ContextMenuItem::new("Quit Neux", PopupAction::QuitApp)
                .with_icon(SfIconKind::PowerShutdown)
                .destructive(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_context_menu_populates_expected_items_and_actions() {
        let mut menu = ContextMenuState::default();
        menu.open_for_target(ContextMenuTarget::App {
            app_id: "spotify".to_string(),
            exe_path: "C:\\Users\\Test\\Spotify.exe".to_string(),
            pinned: true,
            running: true,
            hwnd: Some(0x1234),
            pid: Some(4242),
        });

        assert_eq!(menu.items.len(), 7);
        assert_eq!(menu.items[0].label, "New Window");
        assert_eq!(menu.items[1].label, "Run as Administrator");
        assert_eq!(menu.items[2].label, "Open File Location");
        assert_eq!(menu.items[3].label, "Unpin from Dock");
        assert_eq!(menu.items[4].label, "Minimize / Restore");
        assert_eq!(menu.items[5].label, "Close Window");
        assert_eq!(menu.items[6].label, "End Task");
        assert!(menu.items[5].destructive);
        assert!(menu.items[6].destructive);

        let layout = menu.build_layout();
        assert_eq!(layout.separators.len(), 2);

        // Click Unpin from Dock
        let unpin_rect = layout.rows[3].1;
        assert_eq!(
            menu.handle_click(unpin_rect.center_x(), unpin_rect.center_y()),
            PopupAction::UnpinApp("spotify".to_string())
        );

        // Click End Task
        let end_rect = layout.rows[6].1;
        assert_eq!(
            menu.handle_click(end_rect.center_x(), end_rect.center_y()),
            PopupAction::EndTask {
                pid: Some(4242),
                exe_path: "C:\\Users\\Test\\Spotify.exe".to_string(),
            }
        );

        let dl = menu.build_draw_list(&PopupTheme::default());
        assert_eq!(dl.texts.len(), 7);
        assert_eq!(dl.icons.len(), 7);
    }

    #[test]
    fn restart_and_shut_down_need_a_second_choice() {
        let mut menu = ContextMenuState::default();
        menu.open_with(logo_menu());
        let row = |menu: &ContextMenuState, label: &str| {
            let idx = menu.items.iter().position(|i| i.label == label).unwrap();
            let r = menu.build_layout().rows[idx].1;
            (r.center_x(), r.center_y())
        };
        let shows = |menu: &ContextMenuState, label: &str| {
            menu.build_draw_list(&PopupTheme::default()).texts.iter().any(|t| t.text == label)
        };
        let (restart, off) = (row(&menu, "Restart"), row(&menu, "Shut Down"));

        assert_eq!(menu.handle_click(off.0, off.1), PopupAction::None);
        assert!(shows(&menu, "Confirm Shut Down?"));
        // Another row takes over the question instead of answering it.
        assert_eq!(menu.handle_click(restart.0, restart.1), PopupAction::None);
        assert!(shows(&menu, "Shut Down") && shows(&menu, "Confirm Restart?"));
        assert_eq!(menu.handle_click(off.0, off.1), PopupAction::None);
        // Opening the menu again forgets the first choice.
        menu.reset_transient();
        assert_eq!(menu.handle_click(off.0, off.1), PopupAction::None);
        assert_eq!(
            menu.handle_click(off.0, off.1),
            PopupAction::PowerCommand(PowerAction::Shutdown)
        );

        // The Enter key asks too; Lock does not need to.
        menu.reset_transient();
        menu.selected_index = Some(4);
        assert_eq!(menu.handle_key(PopupKey::Enter), PopupAction::None);
        assert_eq!(
            menu.handle_key(PopupKey::Enter),
            PopupAction::PowerCommand(PowerAction::Restart)
        );
        let lock = row(&menu, "Lock");
        assert_eq!(
            menu.handle_click(lock.0, lock.1),
            PopupAction::PowerCommand(PowerAction::Lock)
        );
    }

    #[test]
    fn dock_bar_context_menu_supports_keyboard_navigation_and_auto_hide_check() {
        let mut menu = ContextMenuState::default();
        menu.open_for_dock_bar(true);

        assert_eq!(menu.items.len(), 4);
        assert!(menu.items[0].checked);
        assert_eq!(menu.items[0].label, "Auto-Hide Dock");
        assert_eq!(menu.items[1].label, "Dock Settings");
        assert_eq!(menu.items[2].label, "Reload Dock");
        assert_eq!(menu.items[3].label, "Quit Neux");

        // Down twice -> Dock Settings -> Enter -> OpenSettings
        assert_eq!(menu.handle_key(PopupKey::Down), PopupAction::None);
        assert_eq!(menu.selected_index, Some(0));
        assert_eq!(menu.handle_key(PopupKey::Down), PopupAction::None);
        assert_eq!(menu.selected_index, Some(1));
        assert_eq!(menu.handle_key(PopupKey::Enter), PopupAction::OpenSettings);
        assert_eq!(menu.handle_key(PopupKey::Escape), PopupAction::ClosePopup);
    }
}
