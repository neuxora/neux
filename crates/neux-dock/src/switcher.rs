//! macOS-style Liquid Glass Alt+Tab Switcher for Neux Dock.
//!
//! Features:
//! - MRU window ordering from foreground history, `EnumWindows` Z-order as fallback.
//! - 70 ms quick-tap instant switch without flashing the overlay.
//! - Responsive multi-row grid scaling thumbnails smoothly within monitor bounds.
//! - Live DWM thumbnails for visible windows + minimized placeholder flag.
//! - 2 px accent selection ring and hover close (`×`) button per tile.

use std::time::{Duration, Instant};

/// Quick-tap threshold in milliseconds: releasing Alt before this duration switches
/// immediately to the MRU next window without ever displaying the overlay.
pub const QUICK_TAP_THRESHOLD_MS: u64 = 70;

/// Accent selection ring thickness in logical pixels around the active tile.
pub const SELECTION_RING_PX: f32 = 2.0;

/// Maximum number of columns in the responsive switcher grid.
pub const MAX_GRID_COLS: usize = 6;

/// Logical margin around the panel inside its window, so the glass drop shadow is not clipped.
pub const WINDOW_PAD: f32 = 18.0;

/// Logical pixel rectangle used for switcher grid layout and hit-testing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SwitcherRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl SwitcherRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// One window entry in the Alt+Tab switcher (ordered most-recently-used first).
#[derive(Debug, Clone, PartialEq)]
pub struct SwitcherItem {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub app_name: String,
    /// Key into the Dock icon cache.
    pub app_id: String,
    pub exe_path: String,
    /// When `true`, render a minimized placeholder icon card instead of a DWM thumbnail.
    pub minimized: bool,
    pub mru_rank: usize,
}

/// Computed layout for a single window tile in the Alt+Tab grid.
#[derive(Debug, Clone, PartialEq)]
pub struct SwitcherTileLayout {
    pub index: usize,
    pub hwnd: isize,
    pub tile_rect: SwitcherRect,
    pub thumb_rect: SwitcherRect,
    pub label_rect: SwitcherRect,
    pub close_rect: SwitcherRect,
    pub selection_ring_px: f32,
    pub minimized: bool,
}

/// Complete responsive grid layout for the Alt+Tab switcher panel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SwitcherGridLayout {
    pub panel_rect: SwitcherRect,
    pub cols: usize,
    pub rows: usize,
    pub tiles: Vec<SwitcherTileLayout>,
}

impl SwitcherGridLayout {
    /// Logical bounds of the overlay window: the panel plus room for its shadow.
    pub fn window_rect(&self) -> SwitcherRect {
        let p = self.panel_rect;
        SwitcherRect::new(
            p.x - WINDOW_PAD,
            p.y - WINDOW_PAD,
            p.w + WINDOW_PAD * 2.0,
            p.h + WINDOW_PAD * 2.0,
        )
    }
}

/// Hit-test result inside the Alt+Tab switcher overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherHit {
    Tile(usize),
    Close(usize),
}

/// Lifecycle state of the Alt+Tab switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherState {
    Idle,
    PendingQuickTap { opened_at: Instant },
    Visible,
}

/// Action returned by `WindowSwitcher` state transitions for the runtime to execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherAction {
    None,
    ShowOverlay,
    QuickSwitch(isize),
    CommitSwitch(isize),
    CloseWindow(isize),
    Cancelled,
}

/// Compute a responsive centered grid layout for `items` that scales smoothly
/// to stay within `monitor` bounds.
pub fn compute_grid_layout(items: &[SwitcherItem], monitor: SwitcherRect) -> SwitcherGridLayout {
    if items.is_empty() || monitor.w <= 0.0 || monitor.h <= 0.0 {
        return SwitcherGridLayout::default();
    }

    const PANEL_PAD: f32 = 20.0;
    const TILE_GAP: f32 = 14.0;
    const LABEL_H: f32 = 24.0;
    const TILE_PAD: f32 = 10.0;
    const CLOSE_SIZE: f32 = 20.0;

    let n = items.len();
    let cols = n.min(MAX_GRID_COLS).max(1);
    let rows = n.div_ceil(cols);

    let max_panel_w = (monitor.w * 0.88).max(260.0);
    let max_panel_h = (monitor.h * 0.78).max(200.0);

    let base_tile_w = 240.0_f32;
    let base_tile_h = 168.0_f32;

    let raw_w = PANEL_PAD * 2.0 + cols as f32 * base_tile_w + (cols - 1) as f32 * TILE_GAP;
    let raw_h = PANEL_PAD * 2.0 + rows as f32 * base_tile_h + (rows - 1) as f32 * TILE_GAP;

    let scale_x = if raw_w > max_panel_w {
        (max_panel_w - PANEL_PAD * 2.0 - (cols - 1) as f32 * TILE_GAP)
            / (cols as f32 * base_tile_w)
    } else {
        1.0
    };
    let scale_y = if raw_h > max_panel_h {
        (max_panel_h - PANEL_PAD * 2.0 - (rows - 1) as f32 * TILE_GAP)
            / (rows as f32 * base_tile_h)
    } else {
        1.0
    };
    let scale = scale_x.min(scale_y).clamp(0.35, 1.0);

    let tile_w = (base_tile_w * scale).max(96.0);
    let tile_h = (base_tile_h * scale).max(76.0);

    let panel_w = (PANEL_PAD * 2.0 + cols as f32 * tile_w + (cols - 1) as f32 * TILE_GAP)
        .min(monitor.w);
    let panel_h = (PANEL_PAD * 2.0 + rows as f32 * tile_h + (rows - 1) as f32 * TILE_GAP)
        .min(monitor.h);

    let panel_x = monitor.x + (monitor.w - panel_w) * 0.5;
    let panel_y = monitor.y + (monitor.h - panel_h) * 0.5;
    let panel_rect = SwitcherRect::new(panel_x, panel_y, panel_w, panel_h);

    let mut tiles = Vec::with_capacity(n);
    for (idx, item) in items.iter().enumerate() {
        let r = idx / cols;
        let c = idx % cols;
        // Center the last row when partially filled.
        let items_in_row = if r + 1 == rows {
            n - r * cols
        } else {
            cols
        };
        let row_w = items_in_row as f32 * tile_w + (items_in_row - 1) as f32 * TILE_GAP;
        let row_x = panel_x + (panel_w - row_w) * 0.5;
        let tx = row_x + c as f32 * (tile_w + TILE_GAP);
        let ty = panel_y + PANEL_PAD + r as f32 * (tile_h + TILE_GAP);

        let tile_rect = SwitcherRect::new(tx, ty, tile_w, tile_h);
        let label_h = (LABEL_H * scale.max(0.75)).min(tile_h * 0.3);
        let pad = (TILE_PAD * scale.max(0.6)).max(4.0);
        let close_sz = (CLOSE_SIZE * scale.max(0.75)).max(14.0);

        let thumb_rect = SwitcherRect::new(
            tile_rect.x + pad,
            tile_rect.y + pad,
            (tile_rect.w - pad * 2.0).max(16.0),
            (tile_rect.h - pad * 2.0 - label_h).max(16.0),
        );
        let label_rect = SwitcherRect::new(
            tile_rect.x + pad,
            tile_rect.bottom() - label_h - pad * 0.5,
            (tile_rect.w - pad * 2.0 - close_sz - 4.0).max(16.0),
            label_h,
        );
        // Sits in the label row because DWM composes live thumbnails over our own drawing.
        let close_rect = SwitcherRect::new(
            tile_rect.right() - pad - close_sz,
            label_rect.y + (label_h - close_sz) * 0.5,
            close_sz,
            close_sz,
        );

        tiles.push(SwitcherTileLayout {
            index: idx,
            hwnd: item.hwnd,
            tile_rect,
            thumb_rect,
            label_rect,
            close_rect,
            selection_ring_px: SELECTION_RING_PX,
            minimized: item.minimized,
        });
    }

    SwitcherGridLayout {
        panel_rect,
        cols,
        rows,
        tiles,
    }
}

/// Stable-sort `items` so windows found in `mru` (most recent first) lead, in that order.
pub fn order_by_mru<T>(items: &mut [T], mru: &[isize], hwnd: impl Fn(&T) -> isize) {
    items.sort_by_key(|it| {
        mru.iter()
            .position(|&h| h == hwnd(it))
            .unwrap_or(usize::MAX)
    });
}

/// Hit-test a logical point inside the switcher panel.
/// The hover close `×` button is hit-tested only on the currently hovered tile.
pub fn hit_test(
    layout: &SwitcherGridLayout,
    x: f32,
    y: f32,
    hovered_tile: Option<usize>,
) -> Option<SwitcherHit> {
    if !layout.panel_rect.contains(x, y) {
        return None;
    }
    for tile in &layout.tiles {
        if hovered_tile == Some(tile.index) && tile.close_rect.contains(x, y) {
            return Some(SwitcherHit::Close(tile.index));
        }
        if tile.tile_rect.contains(x, y) {
            return Some(SwitcherHit::Tile(tile.index));
        }
    }
    None
}

/// macOS-style Liquid Glass Alt+Tab Switcher controller.
pub struct WindowSwitcher {
    items: Vec<SwitcherItem>,
    selected: usize,
    hovered: Option<usize>,
    state: SwitcherState,
    quick_tap_threshold: Duration,
    monitor: SwitcherRect,
    layout: SwitcherGridLayout,
    #[cfg(windows)]
    dwm_handles: Vec<platform::SwitcherDwmThumb>,
}

impl Default for WindowSwitcher {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowSwitcher {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            selected: 0,
            hovered: None,
            state: SwitcherState::Idle,
            quick_tap_threshold: Duration::from_millis(QUICK_TAP_THRESHOLD_MS),
            monitor: SwitcherRect::new(0.0, 0.0, 1920.0, 1080.0),
            layout: SwitcherGridLayout::default(),
            #[cfg(windows)]
            dwm_handles: Vec::new(),
        }
    }

    pub fn state(&self) -> SwitcherState {
        self.state
    }

    pub fn is_visible(&self) -> bool {
        self.state == SwitcherState::Visible
    }

    pub fn is_active(&self) -> bool {
        self.state != SwitcherState::Idle
    }

    pub fn items(&self) -> &[SwitcherItem] {
        &self.items
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_item(&self) -> Option<&SwitcherItem> {
        self.items.get(self.selected)
    }

    pub fn hovered_index(&self) -> Option<usize> {
        self.hovered
    }

    pub fn set_hovered(&mut self, index: Option<usize>) {
        self.hovered = index.filter(|&i| i < self.items.len());
    }

    pub fn layout(&self) -> &SwitcherGridLayout {
        &self.layout
    }

    /// Begin an Alt+Tab session with MRU-ordered `items` (most recent first).
    pub fn begin_alt_tab(
        &mut self,
        mut items: Vec<SwitcherItem>,
        reverse: bool,
        monitor: SwitcherRect,
        now: Instant,
    ) {
        self.clear_dwm_handles();
        items.sort_by_key(|it| it.mru_rank);
        self.items = items;
        self.monitor = monitor;
        self.hovered = None;
        if self.items.is_empty() {
            self.selected = 0;
            self.state = SwitcherState::Idle;
            self.layout = SwitcherGridLayout::default();
            return;
        }
        self.selected = if self.items.len() == 1 {
            0
        } else if reverse {
            self.items.len() - 1
        } else {
            1
        };
        self.layout = compute_grid_layout(&self.items, monitor);
        self.state = SwitcherState::PendingQuickTap { opened_at: now };
    }

    /// Select `index` directly (clamped to the current items).
    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.items.len().saturating_sub(1));
    }

    /// Cycle selection forward (Tab) or backward (Shift+Tab).
    pub fn step_tab(&mut self, reverse: bool) {
        let len = self.items.len();
        if len == 0 {
            return;
        }
        self.selected = if reverse {
            (self.selected + len - 1) % len
        } else {
            (self.selected + 1) % len
        };
    }

    /// Move selection in the 2D grid with arrow keys.
    pub fn move_selection(&mut self, dx: i32, dy: i32) {
        let len = self.items.len();
        if len == 0 || self.layout.cols == 0 {
            return;
        }
        let cols = self.layout.cols as i32;
        let mut idx = self.selected as i32 + dx + dy * cols;
        if idx < 0 {
            idx = (len as i32 - 1).max(0);
        } else if idx >= len as i32 {
            idx = 0;
        }
        self.selected = idx as usize;
    }

    /// Poll quick-tap timer; transitions to `Visible` after 70 ms.
    pub fn tick(&mut self, now: Instant) -> SwitcherAction {
        if let SwitcherState::PendingQuickTap { opened_at } = self.state {
            if now.saturating_duration_since(opened_at) >= self.quick_tap_threshold {
                self.state = SwitcherState::Visible;
                return SwitcherAction::ShowOverlay;
            }
        }
        SwitcherAction::None
    }

    /// Complete the Alt+Tab session when Alt is released.
    /// If released before 70 ms, emits `QuickSwitch` without ever flashing the overlay.
    pub fn release_alt(&mut self, now: Instant) -> SwitcherAction {
        let target = self.selected_item().map(|it| it.hwnd);
        let action = match (self.state, target) {
            (SwitcherState::PendingQuickTap { opened_at }, Some(hwnd)) => {
                if now.saturating_duration_since(opened_at) < self.quick_tap_threshold {
                    SwitcherAction::QuickSwitch(hwnd)
                } else {
                    SwitcherAction::CommitSwitch(hwnd)
                }
            }
            (SwitcherState::Visible, Some(hwnd)) => SwitcherAction::CommitSwitch(hwnd),
            _ => SwitcherAction::None,
        };
        self.reset();
        action
    }

    /// Cancel the switcher (e.g. Escape key) without switching windows.
    pub fn cancel(&mut self) -> SwitcherAction {
        if self.state == SwitcherState::Idle {
            return SwitcherAction::None;
        }
        self.reset();
        SwitcherAction::Cancelled
    }

    /// Close a window tile via its hover close `×` button and recompute the grid.
    pub fn close_item(&mut self, index: usize) -> SwitcherAction {
        if index >= self.items.len() {
            return SwitcherAction::None;
        }
        let removed = self.items.remove(index);
        if self.items.is_empty() {
            self.reset();
        } else {
            if self.selected >= self.items.len() {
                self.selected = self.items.len() - 1;
            }
            if self.hovered == Some(index) {
                self.hovered = None;
            }
            self.layout = compute_grid_layout(&self.items, self.monitor);
        }
        SwitcherAction::CloseWindow(removed.hwnd)
    }

    /// Reset to idle and drop any registered DWM thumbnails.
    pub fn reset(&mut self) {
        self.clear_dwm_handles();
        self.state = SwitcherState::Idle;
        self.hovered = None;
        self.items.clear();
        self.selected = 0;
        self.layout = SwitcherGridLayout::default();
    }

    /// Register/update live DWM thumbnails for all non-minimized tiles in `host_hwnd`.
    pub fn sync_dwm_thumbnails(&mut self, host_hwnd: isize, scale: f32) {
        #[cfg(windows)]
        {
            self.dwm_handles.clear();
            if host_hwnd == 0 || !self.is_visible() {
                return;
            }
            let SwitcherRect { x: ox, y: oy, .. } = self.layout.window_rect();
            for tile in &self.layout.tiles {
                if tile.minimized || tile.hwnd == 0 || tile.hwnd == host_hwnd {
                    continue;
                }
                let local = SwitcherRect::new(
                    tile.thumb_rect.x - ox,
                    tile.thumb_rect.y - oy,
                    tile.thumb_rect.w,
                    tile.thumb_rect.h,
                );
                if let Ok(thumb) = platform::SwitcherDwmThumb::register_and_place(
                    host_hwnd, tile.hwnd, local, scale,
                ) {
                    self.dwm_handles.push(thumb);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (host_hwnd, scale);
        }
    }

    /// Fade the live thumbnails together with the panel.
    pub fn set_thumbnail_opacity(&self, opacity: f32) {
        #[cfg(windows)]
        for thumb in &self.dwm_handles {
            thumb.set_opacity((opacity.clamp(0.0, 1.0) * 255.0) as u8);
        }
        #[cfg(not(windows))]
        let _ = opacity;
    }

    fn clear_dwm_handles(&mut self) {
        #[cfg(windows)]
        {
            self.dwm_handles.clear();
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::preview::{fit_thumbnail_rect, PreviewRect};
    use windows::Win32::Foundation::{BOOL, HWND, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
        DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
        DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsHungAppWindow, IsIconic, IsWindow, SetForegroundWindow, ShowWindow,
        ShowWindowAsync, SwitchToThisWindow, SW_RESTORE,
    };

    pub struct SwitcherDwmThumb {
        id: isize,
    }

    impl SwitcherDwmThumb {
        pub fn register_and_place(
            host_hwnd: isize,
            src_hwnd: isize,
            local: SwitcherRect,
            scale: f32,
        ) -> Result<Self, String> {
            let dest = HWND(host_hwnd as *mut core::ffi::c_void);
            let src = HWND(src_hwnd as *mut core::ffi::c_void);
            let id = unsafe { DwmRegisterThumbnail(dest, src) }
                .map_err(|e| format!("DwmRegisterThumbnail: {e}"))?;
            // Own the handle before anything else so every exit path unregisters it.
            let thumb = Self { id };
            let s = scale.max(1.0);
            let local = match unsafe { DwmQueryThumbnailSourceSize(id) } {
                Ok(sz) => fit_thumbnail_rect(
                    PreviewRect::new(local.x, local.y, local.w, local.h),
                    sz.cx as f32,
                    sz.cy as f32,
                ),
                Err(_) => PreviewRect::new(local.x, local.y, local.w, local.h),
            };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION
                    | DWM_TNP_OPACITY
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: (local.x * s).round() as i32,
                    top: (local.y * s).round() as i32,
                    right: ((local.x + local.w) * s).round() as i32,
                    bottom: ((local.y + local.h) * s).round() as i32,
                },
                rcSource: RECT::default(),
                opacity: 0,
                fVisible: BOOL(1),
                fSourceClientAreaOnly: BOOL(0),
            };
            let _ = unsafe { DwmUpdateThumbnailProperties(id, &props) };
            Ok(thumb)
        }

        pub fn set_opacity(&self, opacity: u8) {
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_OPACITY,
                opacity,
                ..Default::default()
            };
            let _ = unsafe { DwmUpdateThumbnailProperties(self.id, &props) };
        }
    }

    impl Drop for SwitcherDwmThumb {
        fn drop(&mut self) {
            if self.id != 0 {
                unsafe {
                    let _ = DwmUnregisterThumbnail(self.id);
                }
                self.id = 0;
            }
        }
    }

    pub fn foreground_window() -> isize {
        unsafe { GetForegroundWindow().0 as isize }
    }

    /// Restore (if minimized) and focus the chosen window.
    pub fn activate_window(hwnd: isize) {
        let h = HWND(hwnd as *mut core::ffi::c_void);
        unsafe {
            if hwnd == 0 || !IsWindow(h).as_bool() {
                return;
            }
            if IsIconic(h).as_bool() {
                // A hung target would block a synchronous restore, and with it the Dock thread.
                let _ = if IsHungAppWindow(h).as_bool() {
                    ShowWindowAsync(h, SW_RESTORE)
                } else {
                    ShowWindow(h, SW_RESTORE)
                };
            }
            // Windows only lets the process that produced the latest input change the foreground.
            crate::alt_tab::send_neutral_key();
            let _ = SetForegroundWindow(h);
            if GetForegroundWindow() != h {
                SwitchToThisWindow(h, true);
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn foreground_window() -> isize {
        0
    }

    pub fn activate_window(_hwnd: isize) {}
}

pub use platform::{activate_window, foreground_window};

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items(n: usize) -> Vec<SwitcherItem> {
        (0..n)
            .map(|i| SwitcherItem {
                hwnd: (i + 1) as isize * 10,
                pid: 1000 + i as u32,
                title: format!("App Window {}", i + 1),
                app_name: format!("App{}", i + 1),
                app_id: format!("app{}", i + 1),
                exe_path: String::new(),
                minimized: i == 2,
                mru_rank: i,
            })
            .collect()
    }

    #[test]
    fn quick_tap_under_70ms_switches_instantly_without_showing_overlay() {
        let mut sw = WindowSwitcher::new();
        let mon = SwitcherRect::new(0.0, 0.0, 1920.0, 1080.0);
        let t0 = Instant::now();
        sw.begin_alt_tab(sample_items(4), false, mon, t0);

        assert!(!sw.is_visible());
        assert_eq!(sw.selected_index(), 1);
        assert_eq!(sw.tick(t0 + Duration::from_millis(40)), SwitcherAction::None);
        assert!(!sw.is_visible());

        let act = sw.release_alt(t0 + Duration::from_millis(55));
        assert_eq!(act, SwitcherAction::QuickSwitch(20));
        assert!(!sw.is_active());
    }

    #[test]
    fn hold_past_70ms_shows_overlay_and_commits_on_release() {
        let mut sw = WindowSwitcher::new();
        let mon = SwitcherRect::new(0.0, 0.0, 1920.0, 1080.0);
        let t0 = Instant::now();
        sw.begin_alt_tab(sample_items(4), false, mon, t0);

        assert_eq!(
            sw.tick(t0 + Duration::from_millis(QUICK_TAP_THRESHOLD_MS)),
            SwitcherAction::ShowOverlay
        );
        assert!(sw.is_visible());

        sw.step_tab(false);
        assert_eq!(sw.selected_index(), 2);
        assert!(sw.selected_item().unwrap().minimized);

        let act = sw.release_alt(t0 + Duration::from_millis(200));
        assert_eq!(act, SwitcherAction::CommitSwitch(30));
        assert!(!sw.is_visible());
    }

    #[test]
    fn mru_order_beats_z_order_and_keeps_unknown_windows_last() {
        // Z-order lists an always-on-top player (30) first although 10 was used last.
        let mut z_order = vec![30_isize, 10, 40, 20];
        order_by_mru(&mut z_order, &[10, 20, 30], |&h| h);
        assert_eq!(z_order, [10, 20, 30, 40]);
    }

    #[test]
    fn reverse_tab_and_arrow_navigation_wrap_cleanly() {
        let mut sw = WindowSwitcher::new();
        let mon = SwitcherRect::new(0.0, 0.0, 1920.0, 1080.0);
        let t0 = Instant::now();
        sw.begin_alt_tab(sample_items(8), true, mon, t0);
        assert_eq!(sw.selected_index(), 7);

        sw.step_tab(false);
        assert_eq!(sw.selected_index(), 0);

        sw.move_selection(0, 1); // down one row (6 cols) -> index 6
        assert_eq!(sw.selected_index(), 6);
        assert_eq!(sw.cancel(), SwitcherAction::Cancelled);
        assert!(!sw.is_active());
    }

    #[test]
    fn responsive_grid_scales_within_monitor_bounds_with_2px_ring() {
        let mon = SwitcherRect::new(0.0, 0.0, 1366.0, 768.0);
        for count in [1, 4, 12, 24] {
            let grid = compute_grid_layout(&sample_items(count), mon);
            assert_eq!(grid.tiles.len(), count);
            assert!(grid.panel_rect.x >= mon.x - 0.01);
            assert!(grid.panel_rect.y >= mon.y - 0.01);
            assert!(grid.panel_rect.right() <= mon.right() + 0.01);
            assert!(grid.panel_rect.bottom() <= mon.bottom() + 0.01);
            for tile in &grid.tiles {
                assert_eq!(tile.selection_ring_px, SELECTION_RING_PX);
            }
        }
    }

    #[test]
    fn hover_close_button_removes_tile_and_clamps_selection() {
        let mut sw = WindowSwitcher::new();
        let mon = SwitcherRect::new(0.0, 0.0, 1920.0, 1080.0);
        let t0 = Instant::now();
        sw.begin_alt_tab(sample_items(3), true, mon, t0); // selects index 2
        let _ = sw.tick(t0 + Duration::from_millis(80));

        let t2 = &sw.layout().tiles[2];
        // Close button only hits when tile is hovered.
        assert_eq!(
            hit_test(sw.layout(), t2.close_rect.x + 2.0, t2.close_rect.y + 2.0, None),
            Some(SwitcherHit::Tile(2))
        );
        assert_eq!(
            hit_test(sw.layout(), t2.close_rect.x + 2.0, t2.close_rect.y + 2.0, Some(2)),
            Some(SwitcherHit::Close(2))
        );

        assert_eq!(sw.close_item(2), SwitcherAction::CloseWindow(30));
        assert_eq!(sw.items().len(), 2);
        assert_eq!(sw.selected_index(), 1);
    }
}
