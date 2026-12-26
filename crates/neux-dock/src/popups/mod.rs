//! Unified macOS Liquid Glass popup host and panel modules for Neux Dock.
//!
//! All popup panels emit pure, renderer-agnostic [`PopupDrawList`] payloads
//! (`Vec<UiQuad>` + `Vec<TextDrawItem>`) and provide deterministic hit-testing
//! and keyboard navigation so they can be driven by the `wgpu` compositor and
//! verified by unit tests without requiring a live GPU window.

pub mod calendar;
pub mod context_menu;
pub mod control_center;
pub mod launchpad;
pub mod notifications;
pub mod spotlight;
pub mod widget_bento;

use std::time::{Duration, Instant};

use neux_glass_wgpu::{quad_flags, GpuContext, UiQuad};
use serde::{Deserialize, Serialize};

use crate::{DockEdge, DockGlassConfig};

pub use crate::os_actions::PowerPlanKind;
pub use calendar::{CalendarEvent, CalendarState, WorldClockEntry};
pub use context_menu::{ContextMenuItem, ContextMenuState, ContextMenuTarget};
pub use control_center::{
    AppAudioRow, AudioDeviceTab, AudioOutputDevice, ControlCenterMedia, ControlCenterPage,
    ControlCenterState, QuickToggleKind, ScenarioProfile, SystemTelemetry,
};
pub use launchpad::{LaunchpadApp, LaunchpadFolder, LaunchpadState};
pub use notifications::{NotificationGroup, NotificationItem, NotificationsState};
pub use spotlight::{SpotlightItem, SpotlightResult, SpotlightResultKind, SpotlightState};
pub use widget_bento::{
    build_detached_media_layout, build_widget_bento_layout, build_widget_bento_layout_scrolled,
    hit_test_widget_bento, WidgetHitTarget, WidgetPopupLayout,
};

/// Default debounce duration (in milliseconds) preventing rapid double-toggle flicker
/// when clicking a dock trigger button that also dismisses via `WM_ACTIVATE(WA_INACTIVE)`.
pub const TOGGLE_DEBOUNCE_MS: u64 = 180;

/// Default gap (in logical pixels) between the dock edge and an anchored popup.
pub const DEFAULT_POPUP_GAP: f32 = 12.0;

/// Default minimum inset (in logical pixels) between a popup and monitor screen bounds.
pub const DEFAULT_MONITOR_MARGIN: f32 = 12.0;

/// Win32 `WM_ACTIVATE` window message identifier.
pub const WM_ACTIVATE: u32 = 0x0006;

/// Win32 `WA_INACTIVE` low-word `wParam` value indicating loss of activation/focus.
pub const WA_INACTIVE: usize = 0;

/// Returns `true` when a Win32 `WM_ACTIVATE` `wParam` represents `WA_INACTIVE`
/// (i.e., the popup lost focus because the user clicked outside or switched apps).
#[inline]
pub fn is_wm_activate_inactive(wparam: usize) -> bool {
    (wparam & 0xFFFF) == WA_INACTIVE
}

/// Logical-pixel axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    #[inline]
    pub fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }

    #[inline]
    pub fn center_y(self) -> f32 {
        self.y + self.height * 0.5
    }

    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    #[inline]
    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            width: (self.width - dx * 2.0).max(0.0),
            height: (self.height - dy * 2.0).max(0.0),
        }
    }
}

/// Horizontal text alignment within a [`TextDrawItem`] bounding rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Font weight hint for the DirectWrite/glyph-atlas text renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextWeight {
    #[default]
    Regular,
    Medium,
    SemiBold,
    Bold,
}

/// Pure text draw command emitted alongside [`UiQuad`] geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct TextDrawItem {
    pub rect: Rect,
    pub text: String,
    pub font_size: f32,
    pub color: [f32; 4],
    pub align: TextAlign,
    pub weight: TextWeight,
    pub max_lines: u8,
    pub ellipsis: bool,
    /// Opacity applied on the GPU, so a fade does not rasterize the text again. Main layer only.
    pub alpha: f32,
}

impl TextDrawItem {
    pub fn new(
        rect: Rect,
        text: impl Into<String>,
        font_size: f32,
        color: [f32; 4],
        align: TextAlign,
        weight: TextWeight,
    ) -> Self {
        Self {
            rect,
            text: text.into(),
            font_size,
            color,
            align,
            weight,
            max_lines: 1,
            ellipsis: true,
            alpha: 1.0,
        }
    }

    pub fn with_max_lines(mut self, max_lines: u8) -> Self {
        self.max_lines = max_lines.max(1);
        self
    }
}

/// Vector SF-Symbol icon draw command emitted alongside [`UiQuad`] geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct PopupIconItem {
    pub rect: Rect,
    pub kind: crate::sf_icons::SfIconKind,
    pub color: [f32; 4],
}

/// Extracted Windows application icon draw command emitted by Launchpad cells/rows.
#[derive(Debug, Clone, PartialEq)]
pub struct PopupAppIconItem {
    pub rect: Rect,
    pub app_key: String,
    pub exe_path: String,
    pub corner_radius: f32,
}

/// Shadow quad under a floating menu. Left out where the menu is glass, which casts its own.
pub const MENU_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.48];

/// Complete batched draw payload for a single popup frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PopupDrawList {
    pub size: [f32; 2],
    pub quads: Vec<UiQuad>,
    pub texts: Vec<TextDrawItem>,
    pub icons: Vec<PopupIconItem>,
    pub app_icons: Vec<PopupAppIconItem>,
    /// Index and opacity of the quad that is a glass panel of its own where popups are glass.
    /// Quads before it lie under it.
    pub glass_card: Option<(usize, f32)>,
    /// Floating overlay quads drawn strictly on top of app icons, SF icons, and text (e.g. context menus, tooltips).
    pub overlay_quads: Vec<UiQuad>,
    /// Floating overlay text drawn strictly on top of `overlay_quads`.
    pub overlay_texts: Vec<TextDrawItem>,
}

impl PopupDrawList {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            size: [width, height],
            quads: Vec::new(),
            texts: Vec::new(),
            icons: Vec::new(),
            app_icons: Vec::new(),
            glass_card: None,
            overlay_quads: Vec::new(),
            overlay_texts: Vec::new(),
        }
    }

    pub fn push_quad(&mut self, quad: UiQuad) {
        self.quads.push(quad);
    }

    pub fn push_solid(&mut self, rect: Rect, color: [f32; 4], corner_radius: f32) {
        self.quads.push(UiQuad::solid(
            [rect.x, rect.y],
            [rect.width, rect.height],
            color,
            corner_radius,
        ));
    }

    pub fn push_overlay_solid(&mut self, rect: Rect, color: [f32; 4], corner_radius: f32) {
        self.overlay_quads.push(UiQuad::solid(
            [rect.x, rect.y],
            [rect.width, rect.height],
            color,
            corner_radius,
        ));
    }

    pub fn push_overlay_bordered(
        &mut self,
        rect: Rect,
        color: [f32; 4],
        border_color: [f32; 4],
        border_width: f32,
        corner_radius: f32,
    ) {
        self.overlay_quads.push(UiQuad {
            pos: [rect.x, rect.y],
            size: [rect.width, rect.height],
            color,
            corner_radius,
            border_width,
            border_color,
            flags: quad_flags::SOLID,
            ..UiQuad::default()
        });
    }

    pub fn push_overlay_text(&mut self, item: TextDrawItem) {
        self.overlay_texts.push(item);
    }

    pub fn push_bordered(
        &mut self,
        rect: Rect,
        color: [f32; 4],
        border_color: [f32; 4],
        border_width: f32,
        corner_radius: f32,
    ) {
        self.quads.push(UiQuad {
            pos: [rect.x, rect.y],
            size: [rect.width, rect.height],
            color,
            corner_radius,
            border_width,
            border_color,
            flags: quad_flags::SOLID,
            ..UiQuad::default()
        });
    }

    /// Gives every resting or hovered card the lens theme's lit edge. Quad 0 is the panel itself.
    pub fn add_glass_rims(&mut self, theme: &PopupTheme) {
        if !theme.glass_rims {
            return;
        }
        let cards = [theme.card_bg, theme.card_hover_bg, theme.input_bg, theme.thumb()];
        for q in self.quads.iter_mut().skip(1) {
            if q.border_width == 0.0 && q.size[1] >= 18.0 && cards.contains(&q.color) {
                q.border_width = 1.0;
                q.border_color = [1.0, 1.0, 1.0, 0.46];
                q.flags |= quad_flags::GLASS_RIM;
            }
        }
    }

    pub fn push_circle(&mut self, cx: f32, cy: f32, radius: f32, color: [f32; 4]) {
        self.quads.push(UiQuad {
            pos: [cx - radius, cy - radius],
            size: [radius * 2.0, radius * 2.0],
            color,
            corner_radius: radius,
            flags: quad_flags::SDF_CIRCLE,
            ..UiQuad::default()
        });
    }

    pub fn push_text(&mut self, item: TextDrawItem) {
        self.texts.push(item);
    }

    pub fn push_icon(&mut self, rect: Rect, kind: crate::sf_icons::SfIconKind, color: [f32; 4]) {
        self.icons.push(PopupIconItem { rect, kind, color });
    }

    pub fn push_app_icon(
        &mut self,
        rect: Rect,
        app_key: impl Into<String>,
        exe_path: impl Into<String>,
        corner_radius: f32,
    ) {
        self.app_icons.push(PopupAppIconItem {
            rect,
            app_key: app_key.into(),
            exe_path: exe_path.into(),
            corner_radius,
        });
    }
}

/// The six text sizes (logical px) every popup uses.
pub mod type_scale {
    /// Badges, hints, timestamps.
    pub const CAPTION: f32 = 11.0;
    /// Secondary row text and buttons.
    pub const BODY: f32 = 12.0;
    /// Row titles.
    pub const LABEL: f32 = 13.0;
    /// Popup and section titles.
    pub const TITLE: f32 = 16.0;
    /// Search input and large figures.
    pub const LARGE: f32 = 19.0;
    /// The single hero figure of a popup.
    pub const DISPLAY: f32 = 28.0;
}

/// `color` with its alpha replaced.
pub(crate) fn with_alpha(color: [f32; 4], alpha: f32) -> [f32; 4] {
    [color[0], color[1], color[2], alpha.clamp(0.0, 1.0)]
}

/// WCAG relative luminance of an sRGB color.
pub(crate) fn relative_luminance(c: [f32; 4]) -> f32 {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// Readable text or glyph color on top of a filled `color`.
pub(crate) fn on_color(color: [f32; 4]) -> [f32; 4] {
    if relative_luminance(color) > 0.30 {
        [0.05, 0.07, 0.10, 1.0]
    } else {
        [1.0, 1.0, 1.0, 1.0]
    }
}

/// Visual tokens shared by every popup, derived from the active Dock theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupTheme {
    pub is_light: bool,
    /// Cards and buttons catch the light on their edges like the lens glass around them.
    pub glass_rims: bool,
    pub surface_bg: [f32; 4],
    /// Surface of tooltips and menus floating above a popup. An overlay quad in this color is
    /// drawn as glass where popups are glass.
    pub overlay_bg: [f32; 4],
    pub card_bg: [f32; 4],
    pub card_hover_bg: [f32; 4],
    pub card_border: [f32; 4],
    pub input_bg: [f32; 4],
    pub border_color: [f32; 4],
    pub divider_color: [f32; 4],
    pub text_primary: [f32; 4],
    pub text_secondary: [f32; 4],
    pub text_muted: [f32; 4],
    pub accent: [f32; 4],
    pub accent_soft: [f32; 4],
    pub danger: [f32; 4],
    pub danger_soft: [f32; 4],
    pub success: [f32; 4],
    pub warning: [f32; 4],
    pub corner_radius: f32,
    pub card_radius: f32,
}

impl Default for PopupTheme {
    fn default() -> Self {
        Self::from_glass_config(&DockGlassConfig::default())
    }
}

/// Translucent wash that lifts off the surface: white on dark themes, ink on light ones.
fn wash(is_light: bool, alpha: f32) -> [f32; 4] {
    if is_light {
        [0.08, 0.10, 0.14, alpha]
    } else {
        [1.0, 1.0, 1.0, alpha]
    }
}

/// Pastel hues are tuned for dark glass; on light surfaces they need depth to stay readable.
fn hue_on(is_light: bool, c: [f32; 4]) -> [f32; 4] {
    if is_light {
        // Drop the pastel's white, then darken: plain darkening turns orange and red to mud.
        let white = c[0].min(c[1]).min(c[2]) * 0.9;
        let peak = (c[0].max(c[1]).max(c[2]) - white).max(0.01);
        let v = [0, 1, 2].map(|i| (c[i] - white) / peak);
        let k = (0.16 / relative_luminance([v[0], v[1], v[2], 1.0]).max(0.001))
            .powf(1.0 / 2.4)
            .min(1.0);
        [v[0] * k, v[1] * k, v[2] * k, c[3]]
    } else {
        c
    }
}

impl PopupTheme {
    /// Derive the popup tokens from the active [`DockGlassConfig`].
    pub fn from_glass_config(cfg: &DockGlassConfig) -> Self {
        let is_light = cfg.is_light();
        let lens = cfg.theme.is_lens();
        let surface = crate::themes::popup_surface_rgb(cfg);
        let hue = |c| hue_on(is_light, c);
        let accent = hue(parse_hex_rgba(&cfg.accent_hex).unwrap_or([0.04, 0.52, 1.0, 1.0]));
        let danger = hue([1.0, 0.36, 0.33, 1.0]);
        let (text_primary, text_secondary, text_muted) = if is_light {
            (
                [0.07, 0.08, 0.11, 1.0],
                [0.16, 0.18, 0.23, 0.94],
                [0.24, 0.27, 0.33, 0.90],
            )
        } else if lens {
            // Clear glass lets more light through, so quieter text cannot be as dim.
            (
                [1.0, 1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0, 0.90],
                [1.0, 1.0, 1.0, 0.76],
            )
        } else {
            (
                [0.98, 0.98, 0.99, 1.0],
                [0.85, 0.87, 0.91, 0.94],
                [0.74, 0.77, 0.82, 0.90],
            )
        };
        Self {
            is_light,
            glass_rims: lens,
            surface_bg: with_alpha(surface, 0.94),
            overlay_bg: with_alpha(surface, 0.97),
            // Bright lens glass raises its cards with light, never with grey.
            card_bg: match (lens, is_light) {
                (true, true) => [1.0, 1.0, 1.0, 0.34],
                (true, false) => wash(false, 0.10),
                _ => wash(is_light, 0.065),
            },
            card_hover_bg: if lens && is_light {
                [1.0, 1.0, 1.0, 0.56]
            } else {
                wash(is_light, if lens { 0.17 } else { 0.12 })
            },
            card_border: wash(is_light, 0.0),
            input_bg: if is_light {
                [1.0, 1.0, 1.0, 0.42]
            } else {
                [0.0, 0.0, 0.0, 0.24]
            },
            border_color: wash(is_light, 0.16),
            divider_color: wash(is_light, 0.10),
            text_primary,
            text_secondary,
            text_muted,
            accent,
            accent_soft: with_alpha(accent, 0.24),
            danger,
            danger_soft: with_alpha(danger, 0.22),
            success: hue([0.24, 0.84, 0.44, 1.0]),
            warning: hue([1.0, 0.72, 0.22, 1.0]),
            corner_radius: 26.0,
            card_radius: 18.0,
        }
    }

    /// Neutral translucent fill for tracks, badges and quiet buttons.
    pub fn fill(&self, alpha: f32) -> [f32; 4] {
        wash(self.is_light, alpha)
    }

    /// Raised thumb of a segmented control or selected row.
    pub fn thumb(&self) -> [f32; 4] {
        if self.is_light {
            [1.0, 1.0, 1.0, 0.85]
        } else {
            self.fill(0.20)
        }
    }

    /// Adapt a pastel hue used for text or glyphs to this theme's surface.
    pub fn hue(&self, color: [f32; 4]) -> [f32; 4] {
        hue_on(self.is_light, color)
    }
}

/// Parse a `#RRGGBB` or `#RRGGBBAA` hex string into normalized linear-ish RGBA floats.
pub fn parse_hex_rgba(hex: &str) -> Option<[f32; 4]> {
    let trimmed = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if !trimmed.is_ascii() {
        return None;
    }
    match trimmed.len() {
        6 => {
            let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
            let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
            let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
            Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0])
        }
        8 => {
            let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
            let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
            let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
            let a = u8::from_str_radix(&trimmed[6..8], 16).ok()?;
            Some([
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ])
        }
        _ => None,
    }
}

/// Keyboard events routed to the currently focused popup panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    CtrlEnter,
    Escape,
    Backspace,
    Delete,
    Home,
    End,
    Tab,
    /// Ctrl+A
    SelectAll,
    /// Ctrl+V
    Paste,
    Char(char),
}

/// System power commands shared by Launchpad and Spotlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerAction {
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

impl PowerAction {
    pub const ALL: [Self; 4] = [Self::Lock, Self::Sleep, Self::Restart, Self::Shutdown];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Sleep => "Sleep",
            Self::Restart => "Restart",
            Self::Shutdown => "Shut Down",
        }
    }

    pub const fn confirm_label(self) -> &'static str {
        match self {
            Self::Lock => "Confirm Lock?",
            Self::Sleep => "Confirm Sleep?",
            Self::Restart => "Confirm Restart?",
            Self::Shutdown => "Confirm Shut Down?",
        }
    }
}

/// Unified identifier for every Neux Dock Liquid Glass popup panel.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PopupKind {
    Launchpad,
    Spotlight,
    ControlCenter,
    Calendar,
    Notifications,
    ContextMenu,
    Widget(String),
}

/// Actions emitted by popup panels to be executed by the Dock runtime or host app.
#[derive(Debug, Clone, PartialEq)]
pub enum PopupAction {
    None,
    ClosePopup,
    LaunchApp {
        path: String,
        args: Option<String>,
    },
    OpenPath(String),
    OpenUrl(String),
    OpenSettings,
    OpenSettingsAt {
        section: String,
    },
    OpenWindowsSettings(String),
    PowerCommand(PowerAction),
    CopyToClipboard(String),
    ToggleWifi(bool),
    ToggleBluetooth(bool),
    ToggleCaffeine(bool),
    ToggleDnd(bool),
    ToggleNightLight(bool),
    ToggleAirplaneMode(bool),
    ToggleHotspot(bool),
    RefreshWifiNetworks,
    ConnectWifi {
        ssid: String,
        password: Option<String>,
    },
    DisconnectWifi,
    RefreshBluetoothDevices,
    ToggleBluetoothDevice {
        id: String,
        connect: bool,
    },
    SetBrightness(f32),
    SetMasterVolume(f32),
    ToggleMasterMute,
    SetDarkMode(bool),
    StartTimer {
        seconds: u64,
        label: Option<String>,
    },
    AddNote(String),
    SetAppVolume {
        pid: u32,
        volume: f32,
    },
    ToggleAppMute(u32),
    SelectAudioOutput(String),
    SelectAudioInput(String),
    SelectCalendarDate {
        year: i32,
        month: u32,
        day: u32,
    },
    DismissNotification(String),
    ClearAllNotifications,
    PinApp(String),
    UnpinApp(String),
    ToggleMinimizeWindow(isize),
    FocusWindow(isize),
    CloseAppWindow(isize),
    CloseAppWindows(Vec<isize>),
    ToggleMaximizeWindow(isize),
    ToggleAutoHide,
    ReloadDock,
    QuitApp,
    ActivateTrayApp {
        pid: u32,
        exe_path: String,
        tray_hwnd: isize,
        uid: u32,
        callback_msg: u32,
        version: u32,
    },
    EndTask {
        pid: Option<u32>,
        exe_path: String,
    },
    OpenFileLocation(String),
    RunAsAdmin(String),
    ShowFileProperties(String),
    SaveLaunchpadPins(Vec<String>),
    SaveLaunchpadFolders(Vec<crate::popups::launchpad::LaunchpadFolder>),
    TogglePinToDockByPath(String),
    RefreshLaunchpadIndex,
    MediaControl(crate::widgets::MediaControlCmd),
    ToggleMicMute,
    SetPowerPlan(crate::os_actions::PowerPlanKind),
    SetScenarioProfile(ScenarioProfile),
    EmptyRecycleBin,
    SetPhotoGifAspect(String),
    ChoosePhotoGif,
    ClearPhotoGif,
    WidgetAction {
        widget_id: String,
        command: String,
    },
}

/// Computed screen placement for an anchored popup, clamped to its monitor bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupPlacement {
    pub rect: Rect,
    pub edge: DockEdge,
    pub anchor: Rect,
    pub monitor: Rect,
}

impl PopupPlacement {
    /// Compute 4-edge anchored popup coordinates and clamp strictly inside `monitor`
    /// with `margin` padding.
    pub fn compute(
        edge: DockEdge,
        anchor: Rect,
        monitor: Rect,
        popup_size: [f32; 2],
        gap: f32,
        margin: f32,
    ) -> Self {
        let max_w = (monitor.width - margin * 2.0).max(1.0);
        let max_h = (monitor.height - margin * 2.0).max(1.0);
        let width = popup_size[0].min(max_w);
        let height = popup_size[1].min(max_h);

        let (raw_x, raw_y) = match edge {
            DockEdge::Bottom => (anchor.center_x() - width * 0.5, anchor.y - gap - height),
            DockEdge::Top => (anchor.center_x() - width * 0.5, anchor.bottom() + gap),
            DockEdge::Left => (anchor.right() + gap, anchor.center_y() - height * 0.5),
            DockEdge::Right => (anchor.x - gap - width, anchor.center_y() - height * 0.5),
        };

        let min_x = monitor.x + margin;
        let max_x = (monitor.right() - margin - width).max(min_x);
        let min_y = monitor.y + margin;
        let max_y = (monitor.bottom() - margin - height).max(min_y);

        let rect = Rect::new(
            raw_x.clamp(min_x, max_x),
            raw_y.clamp(min_y, max_y),
            width,
            height,
        );

        Self {
            rect,
            edge,
            anchor,
            monitor,
        }
    }

    /// Compute top-center floating placement right below the Dynamic Island (macOS Spotlight style).
    pub fn compute_top_center(
        edge: DockEdge,
        anchor: Rect,
        monitor: Rect,
        popup_size: [f32; 2],
        top_offset: f32,
        margin: f32,
    ) -> Self {
        let max_w = (monitor.width - margin * 2.0).max(1.0);
        let max_h = (monitor.height - margin * 2.0).max(1.0);
        let width = popup_size[0].min(max_w);
        let height = popup_size[1].min(max_h);

        let min_x = monitor.x + margin;
        let max_x = (monitor.right() - margin - width).max(min_x);
        let min_y = monitor.y + margin;
        let max_y = (monitor.bottom() - margin - height).max(min_y);

        let raw_x = monitor.x + (monitor.width - width) * 0.5;
        let raw_y = monitor.y + top_offset;

        Self {
            rect: Rect::new(
                raw_x.clamp(min_x, max_x),
                raw_y.clamp(min_y, max_y),
                width,
                height,
            ),
            edge,
            anchor,
            monitor,
        }
    }
}

/// Spotlight's distance from the top of the monitor: the upper third, clear of the Dynamic Island.
fn spotlight_top(monitor: Rect) -> f32 {
    (monitor.height * 0.2).max(84.0)
}

/// Aggregate state for the active popup and all built-in panel models.
#[derive(Debug, Clone)]
pub struct PopupState {
    pub active: Option<PopupKind>,
    pub placement: Option<PopupPlacement>,
    pub launchpad: LaunchpadState,
    pub spotlight: SpotlightState,
    pub control_center: ControlCenterState,
    pub calendar: CalendarState,
    pub notifications: NotificationsState,
    pub context_menu: ContextMenuState,
    pub widget_size: [f32; 2],
    pub widget_scroll: f32,
    pub widget_scroll_target: f32,
    pub widget_max_scroll: f32,
    pub hover_pos: Option<[f32; 2]>,
    pub needs_vram_trim: bool,
}

impl Default for PopupState {
    fn default() -> Self {
        Self {
            active: None,
            placement: None,
            launchpad: LaunchpadState::default(),
            spotlight: SpotlightState::default(),
            control_center: ControlCenterState::default(),
            calendar: CalendarState::default(),
            notifications: NotificationsState::default(),
            context_menu: ContextMenuState::default(),
            widget_size: [380.0, 340.0],
            widget_scroll: 0.0,
            widget_scroll_target: 0.0,
            widget_max_scroll: 0.0,
            hover_pos: None,
            needs_vram_trim: false,
        }
    }
}

impl PopupState {
    /// Preferred logical `[width, height]` for a given [`PopupKind`].
    pub fn preferred_size(&self, kind: &PopupKind) -> [f32; 2] {
        match kind {
            PopupKind::Launchpad => self.launchpad.size,
            PopupKind::Spotlight => self.spotlight.preferred_size(),
            PopupKind::ControlCenter => self.control_center.preferred_size(),
            PopupKind::Calendar => self.calendar.preferred_size(),
            PopupKind::Notifications => self.notifications.preferred_size(),
            PopupKind::ContextMenu => self.context_menu.preferred_size(),
            PopupKind::Widget(_) => self.widget_size,
        }
    }
}

/// Unified Liquid Glass popup lifecycle controller: anchoring, 180ms toggle debounce,
/// focus/`WM_ACTIVATE(WA_INACTIVE)`/Esc/outside-click dismissal, input routing, and VRAM trim.
#[derive(Debug, Clone)]
pub struct PopupHost {
    state: PopupState,
    debounce: Duration,
    last_toggle_at: Option<Instant>,
    last_closed_kind: Option<PopupKind>,
    gap: f32,
    margin: f32,
}

impl Default for PopupHost {
    fn default() -> Self {
        Self::new()
    }
}

impl PopupHost {
    pub fn new() -> Self {
        Self {
            state: PopupState::default(),
            debounce: Duration::from_millis(TOGGLE_DEBOUNCE_MS),
            last_toggle_at: None,
            last_closed_kind: None,
            gap: DEFAULT_POPUP_GAP,
            margin: DEFAULT_MONITOR_MARGIN,
        }
    }

    pub fn with_debounce(mut self, debounce: Duration) -> Self {
        self.debounce = debounce;
        self
    }

    pub fn state(&self) -> &PopupState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut PopupState {
        &mut self.state
    }

    pub fn active_kind(&self) -> Option<&PopupKind> {
        self.state.active.as_ref()
    }

    pub fn placement(&self) -> Option<PopupPlacement> {
        self.state.placement
    }

    pub fn is_open(&self) -> bool {
        self.state.active.is_some()
    }

    /// Current pointer hover coordinates in popup-local logical pixels, if any.
    pub fn hover_pos(&self) -> Option<[f32; 2]> {
        self.state.hover_pos
    }

    /// Toggle `kind` anchored to `anchor` on `monitor`, enforcing the 180ms toggle debounce
    /// so clicking a dock icon right after `WM_ACTIVATE(WA_INACTIVE)` does not immediately reopen.
    /// Returns `true` if a popup is now open.
    pub fn toggle(
        &mut self,
        kind: PopupKind,
        edge: DockEdge,
        anchor: Rect,
        monitor: Rect,
        now: Instant,
    ) -> bool {
        // If the same popup is currently open, close it.
        if self.state.active.as_ref() == Some(&kind) {
            self.close_at(now);
            return false;
        }

        // If this same popup was just dismissed within the debounce window, swallow the reopen.
        if self.state.active.is_none()
            && self.last_closed_kind.as_ref() == Some(&kind)
            && self
                .last_toggle_at
                .is_some_and(|prev| now.saturating_duration_since(prev) < self.debounce)
        {
            return false;
        }

        self.open_at(kind, edge, anchor, monitor, now);
        true
    }

    /// Open (or switch to) `kind` immediately at `now`.
    pub fn open_at(
        &mut self,
        kind: PopupKind,
        edge: DockEdge,
        anchor: Rect,
        monitor: Rect,
        now: Instant,
    ) {
        match &kind {
            PopupKind::Launchpad => {
                self.state.launchpad.reset_transient();
                self.state.launchpad.size = [monitor.width, monitor.height];
            }
            PopupKind::Spotlight => {
                self.state.spotlight.reset_transient();
            }
            PopupKind::ContextMenu => {
                self.state.context_menu.reset_transient();
            }
            PopupKind::Widget(_) => {
                self.state.widget_scroll = 0.0;
                self.state.widget_scroll_target = 0.0;
                self.state.widget_max_scroll = 0.0;
            }
            _ => {}
        }

        let size = self.state.preferred_size(&kind);
        let placement = if kind == PopupKind::Launchpad {
            PopupPlacement { rect: monitor, edge, anchor, monitor }
        } else if kind == PopupKind::Spotlight {
            PopupPlacement::compute_top_center(edge, anchor, monitor, size, spotlight_top(monitor), self.margin)
        } else {
            PopupPlacement::compute(edge, anchor, monitor, size, self.gap, self.margin)
        };

        self.state.active = Some(kind);
        self.state.placement = Some(placement);
        self.state.hover_pos = None;
        self.last_toggle_at = Some(now);
        self.last_closed_kind = None;
    }

    /// Close the active popup and schedule a GPU VRAM trim.
    pub fn close_at(&mut self, now: Instant) -> bool {
        if let Some(prev) = self.state.active.take() {
            self.state.placement = None;
            self.state.hover_pos = None;
            self.state.launchpad.pending_power_confirm = None;
            self.state.needs_vram_trim = true;
            self.last_toggle_at = Some(now);
            self.last_closed_kind = Some(prev);
            true
        } else {
            false
        }
    }

    /// Close the active popup using `Instant::now()`.
    pub fn close(&mut self) -> bool {
        self.close_at(Instant::now())
    }

    /// Handle a Win32 `WM_ACTIVATE` message (`wparam`). Dismisses on `WA_INACTIVE`.
    pub fn handle_wm_activate(&mut self, wparam: usize, now: Instant) -> bool {
        if is_wm_activate_inactive(wparam) {
            self.close_at(now)
        } else {
            false
        }
    }

    /// Handle a global pointer click in screen coordinates. Dismisses if outside the popup rect.
    pub fn handle_outside_click(&mut self, screen_x: f32, screen_y: f32, now: Instant) -> bool {
        if let Some(placement) = self.state.placement {
            if !placement.rect.contains(screen_x, screen_y) {
                return self.close_at(now);
            }
        }
        false
    }

    /// Consume the pending VRAM trim flag and invoke `GpuContext::trim()` when a GPU handle is present.
    pub fn trim_vram_if_needed(&mut self, gpu: Option<&GpuContext>) -> bool {
        if self.state.needs_vram_trim {
            self.state.needs_vram_trim = false;
            if let Some(ctx) = gpu {
                ctx.trim();
            }
            true
        } else {
            false
        }
    }

    /// Fit Spotlight's panel to its results, with its top edge in place.
    pub fn fit_spotlight(&mut self) {
        if self.state.active != Some(PopupKind::Spotlight) {
            return;
        }
        if let Some(prev) = self.state.placement {
            let size = self.state.spotlight.preferred_size();
            self.state.placement = Some(PopupPlacement::compute_top_center(
                prev.edge,
                prev.anchor,
                prev.monitor,
                size,
                spotlight_top(prev.monitor),
                self.margin,
            ));
        }
    }

    /// Update pointer hover coordinates in popup-local logical pixels.
    pub fn handle_pointer_move(&mut self, local_x: f32, local_y: f32) {
        self.state.hover_pos = Some([local_x, local_y]);
        match self.state.active {
            Some(PopupKind::Launchpad) => {
                self.state.launchpad.handle_pointer_move(local_x, local_y);
            }
            Some(PopupKind::Spotlight) => {
                self.state.spotlight.handle_pointer_move(local_x, local_y);
            }
            Some(PopupKind::ControlCenter) => {
                self.state
                    .control_center
                    .handle_pointer_move(local_x, local_y);
            }
            Some(PopupKind::Calendar) => {
                self.state.calendar.handle_pointer_move(local_x, local_y);
            }
            Some(PopupKind::Notifications) => {
                self.state
                    .notifications
                    .handle_pointer_move(local_x, local_y);
            }
            Some(PopupKind::ContextMenu) => {
                self.state
                    .context_menu
                    .handle_pointer_move(local_x, local_y);
            }
            _ => {}
        }
    }

    /// Route a primary pointer click in popup-local logical pixels to the active panel.
    pub fn handle_pointer_down(&mut self, local_x: f32, local_y: f32, now: Instant) -> PopupAction {
        let action = match self.state.active.clone() {
            Some(PopupKind::Launchpad) => self.state.launchpad.handle_click(local_x, local_y),
            Some(PopupKind::Spotlight) => self.state.spotlight.handle_click(local_x, local_y),
            Some(PopupKind::ControlCenter) => {
                self.state.control_center.handle_click(local_x, local_y)
            }
            Some(PopupKind::Calendar) => self.state.calendar.handle_click(local_x, local_y),
            Some(PopupKind::Notifications) => {
                self.state.notifications.handle_click(local_x, local_y)
            }
            Some(PopupKind::ContextMenu) => {
                self.state.context_menu.handle_click(local_x, local_y)
            }
            Some(PopupKind::Widget(id)) => PopupAction::WidgetAction {
                widget_id: id,
                command: format!("click:{local_x:.1},{local_y:.1}"),
            },
            None => PopupAction::None,
        };

        self.apply_post_action(&action, now);
        self.fit_spotlight();
        if self.state.active == Some(PopupKind::ControlCenter) {
            if let Some(prev) = self.state.placement {
                let size = self.state.control_center.preferred_size();
                self.state.placement = Some(PopupPlacement::compute(
                    prev.edge,
                    prev.anchor,
                    prev.monitor,
                    size,
                    self.gap,
                    self.margin,
                ));
            }
        }
        action
    }

    /// Route a mouse wheel scroll delta (positive = scroll up, negative = scroll down).
    pub fn handle_scroll(&mut self, delta_y: f32) {
        match self.state.active {
            Some(PopupKind::Launchpad) => self.state.launchpad.handle_scroll(delta_y),
            Some(PopupKind::Calendar) => self.state.calendar.handle_scroll(delta_y),
            Some(PopupKind::Notifications) => self.state.notifications.handle_scroll(delta_y),
            Some(PopupKind::ControlCenter) => self.state.control_center.handle_scroll(delta_y),
            Some(PopupKind::Widget(_)) => {
                if !delta_y.is_finite() || delta_y.abs() < 1e-4 {
                    return;
                }
                self.state.widget_scroll_target = (self.state.widget_scroll_target
                    - delta_y * 42.0)
                    .clamp(0.0, self.state.widget_max_scroll.max(0.0));
            }
            _ => {}
        }
    }

    /// Advance smooth inertia scrolling for the active popup.
    /// Returns `true` while the scroll offset is still gliding toward its target.
    pub fn step_scroll(&mut self, dt: f32) -> bool {
        match self.state.active {
            Some(PopupKind::Launchpad) => self.state.launchpad.step_scroll(dt),
            Some(PopupKind::Calendar) => self.state.calendar.step_scroll(dt),
            Some(PopupKind::Notifications) => self.state.notifications.step_scroll(dt),
            Some(PopupKind::ControlCenter) => self.state.control_center.step_scroll(dt),
            Some(PopupKind::Widget(_)) => {
                let max_s = self.state.widget_max_scroll.max(0.0);
                self.state.widget_scroll_target =
                    self.state.widget_scroll_target.clamp(0.0, max_s);
                let diff = self.state.widget_scroll_target - self.state.widget_scroll;
                if diff.abs() < 0.35 {
                    let changed = diff.abs() > 1e-4;
                    self.state.widget_scroll = self.state.widget_scroll_target;
                    return changed;
                }
                let alpha = 1.0 - (-18.0 * dt.clamp(0.001, 0.05)).exp();
                self.state.widget_scroll += diff * alpha;
                true
            }
            _ => false,
        }
    }

    /// Advance horizontal page slide animations for the active popup (e.g. Control Center sub-pages).
    /// Returns `true` while still animating.
    pub fn step_slide(&mut self, dt: f32) -> bool {
        match self.state.active {
            Some(PopupKind::ControlCenter) => self.state.control_center.step_slide(dt),
            _ => false,
        }
    }

    /// Advance spring/damped UI animations for the active popup (Control Center sub-page slide,
    /// Launchpad segmented pill / view slide / folder zoom, Spotlight selection glide & entry).
    /// Returns `true` while any animation is still in motion; returns `false` when settled (0% CPU).
    pub fn step_anim(&mut self, dt: f32) -> bool {
        match self.state.active {
            Some(PopupKind::ControlCenter) => self.state.control_center.step_slide(dt),
            Some(PopupKind::Launchpad) => self.state.launchpad.step_anim(dt),
            Some(PopupKind::Spotlight) => self.state.spotlight.step_anim(dt),
            _ => false,
        }
    }

    /// Route a keyboard event to the active panel. `Escape` always dismisses unless
    /// a panel first clears its active search query.
    pub fn handle_key(&mut self, key: PopupKey, now: Instant) -> PopupAction {
        let action = match self.state.active.clone() {
            Some(PopupKind::Launchpad) => self.state.launchpad.handle_key(key),
            Some(PopupKind::Spotlight) => self.state.spotlight.handle_key(key),
            Some(PopupKind::ControlCenter) => self.state.control_center.handle_key(key),
            Some(PopupKind::Calendar) => self.state.calendar.handle_key(key),
            Some(PopupKind::Notifications) => {
                if key == PopupKey::Escape {
                    PopupAction::ClosePopup
                } else {
                    PopupAction::None
                }
            }
            Some(PopupKind::ContextMenu) => self.state.context_menu.handle_key(key),
            Some(PopupKind::Widget(_)) => {
                if key == PopupKey::Escape {
                    PopupAction::ClosePopup
                } else {
                    PopupAction::None
                }
            }
            None => PopupAction::None,
        };

        self.apply_post_action(&action, now);
        self.fit_spotlight();
        if self.state.active == Some(PopupKind::ControlCenter) {
            if let Some(prev) = self.state.placement {
                let size = self.state.control_center.preferred_size();
                self.state.placement = Some(PopupPlacement::compute(
                    prev.edge,
                    prev.anchor,
                    prev.monitor,
                    size,
                    self.gap,
                    self.margin,
                ));
            }
        }
        action
    }

    fn apply_post_action(&mut self, action: &PopupAction, now: Instant) {
        match action {
            PopupAction::ClosePopup
            | PopupAction::LaunchApp { .. }
            | PopupAction::OpenPath(_)
            | PopupAction::OpenUrl(_)
            | PopupAction::OpenSettings
            | PopupAction::OpenSettingsAt { .. }
            | PopupAction::OpenWindowsSettings(_)
            | PopupAction::PowerCommand(_)
            | PopupAction::PinApp(_)
            | PopupAction::UnpinApp(_)
            | PopupAction::ToggleMinimizeWindow(_)
            | PopupAction::FocusWindow(_)
            | PopupAction::CloseAppWindow(_)
            | PopupAction::CloseAppWindows(_)
            | PopupAction::ToggleMaximizeWindow(_)
            | PopupAction::ToggleAutoHide
            | PopupAction::ReloadDock
            | PopupAction::QuitApp
            | PopupAction::ActivateTrayApp { .. }
            | PopupAction::EndTask { .. }
            | PopupAction::OpenFileLocation(_)
            | PopupAction::RunAsAdmin(_)
            | PopupAction::ShowFileProperties(_)
            | PopupAction::EmptyRecycleBin
            | PopupAction::SetDarkMode(_)
            | PopupAction::StartTimer { .. }
            | PopupAction::AddNote(_)
            | PopupAction::SetPhotoGifAspect(_)
            | PopupAction::ChoosePhotoGif
            | PopupAction::ClearPhotoGif => {
                self.close_at(now);
            }
            // Control Center stays open for it.
            PopupAction::ToggleMasterMute if self.state.active == Some(PopupKind::Spotlight) => {
                self.close_at(now);
            }
            _ => {}
        }
    }

    /// Build the batched [`PopupDrawList`] (`UiQuad` + `TextDrawItem`) for the active popup.
    pub fn build_draw_list(&self, theme: &PopupTheme) -> Option<PopupDrawList> {
        let kind = self.state.active.as_ref()?;
        let draw_list = match kind {
            PopupKind::Launchpad => self.state.launchpad.build_draw_list(theme),
            PopupKind::Spotlight => self.state.spotlight.build_draw_list(theme),
            PopupKind::ControlCenter => self.state.control_center.build_draw_list(theme),
            PopupKind::Calendar => self.state.calendar.build_draw_list(theme),
            PopupKind::Notifications => self.state.notifications.build_draw_list(theme),
            PopupKind::ContextMenu => self.state.context_menu.build_draw_list(theme),
            PopupKind::Widget(id) => {
                let [w, h] = self.state.widget_size;
                let mut dl = PopupDrawList::new(w, h);
                dl.push_bordered(
                    Rect::new(0.0, 0.0, w, h),
                    theme.surface_bg,
                    theme.border_color,
                    1.0,
                    theme.corner_radius,
                );
                dl.push_text(TextDrawItem::new(
                    Rect::new(16.0, 14.0, w - 32.0, 24.0),
                    id.clone(),
                    type_scale::LABEL,
                    theme.text_primary,
                    TextAlign::Left,
                    TextWeight::SemiBold,
                ));
                dl
            }
        };
        Some(draw_list)
    }

    /// Build the interactive Apple iOS 26 Bento layout (draw list, icons, hit targets, and
    /// live hover highlights) for a [`crate::widgets::WidgetPopupModel`].
    pub fn build_widget_bento_layout(
        &self,
        model: &crate::widgets::WidgetPopupModel,
        theme: &PopupTheme,
    ) -> WidgetPopupLayout {
        build_widget_bento_layout(model, theme, self.state.hover_pos)
    }

    /// Build a rich Liquid Glass [`PopupDrawList`] from a [`crate::widgets::WidgetPopupModel`].
    pub fn build_widget_popup_draw_list(
        model: &crate::widgets::WidgetPopupModel,
        theme: &PopupTheme,
    ) -> PopupDrawList {
        build_widget_bento_layout(model, theme, None).draw_list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_rgba_rejects_non_ascii_without_panicking() {
        assert!(parse_hex_rgba("€€").is_none());
        assert!(parse_hex_rgba("#€€ab").is_none());
        assert!(parse_hex_rgba("#FF8000").is_some());
    }

    #[test]
    fn placement_anchors_all_four_edges_and_clamps_to_monitor() {
        let monitor = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let size = [400.0, 300.0];

        // Bottom edge centered
        let anchor_bottom = Rect::new(930.0, 1012.0, 60.0, 56.0);
        let p_bottom = PopupPlacement::compute(
            DockEdge::Bottom,
            anchor_bottom,
            monitor,
            size,
            DEFAULT_POPUP_GAP,
            DEFAULT_MONITOR_MARGIN,
        );
        assert_eq!(p_bottom.rect.x, 760.0);
        assert_eq!(p_bottom.rect.y, 1012.0 - 12.0 - 300.0);

        // Top edge near left corner clamps to monitor margin
        let anchor_top_left = Rect::new(10.0, 10.0, 48.0, 56.0);
        let p_top = PopupPlacement::compute(
            DockEdge::Top,
            anchor_top_left,
            monitor,
            size,
            DEFAULT_POPUP_GAP,
            DEFAULT_MONITOR_MARGIN,
        );
        assert_eq!(p_top.rect.x, DEFAULT_MONITOR_MARGIN);
        assert_eq!(p_top.rect.y, 10.0 + 56.0 + 12.0);

        // Left edge anchors to the right of the dock
        let anchor_left = Rect::new(10.0, 500.0, 56.0, 48.0);
        let p_left = PopupPlacement::compute(
            DockEdge::Left,
            anchor_left,
            monitor,
            size,
            DEFAULT_POPUP_GAP,
            DEFAULT_MONITOR_MARGIN,
        );
        assert_eq!(p_left.rect.x, 10.0 + 56.0 + 12.0);
        assert_eq!(p_left.rect.y, 524.0 - 150.0);

        // Right edge near bottom clamps vertically inside monitor
        let anchor_right = Rect::new(1854.0, 1000.0, 56.0, 60.0);
        let p_right = PopupPlacement::compute(
            DockEdge::Right,
            anchor_right,
            monitor,
            size,
            DEFAULT_POPUP_GAP,
            DEFAULT_MONITOR_MARGIN,
        );
        assert_eq!(p_right.rect.x, 1854.0 - 12.0 - 400.0);
        assert_eq!(p_right.rect.bottom(), 1080.0 - DEFAULT_MONITOR_MARGIN);
    }

    #[test]
    fn toggle_debounce_and_wm_activate_vram_trim() {
        let mut host = PopupHost::new();
        let monitor = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let anchor = Rect::new(900.0, 1012.0, 56.0, 56.0);
        let t0 = Instant::now();

        assert!(host.toggle(
            PopupKind::ControlCenter,
            DockEdge::Bottom,
            anchor,
            monitor,
            t0
        ));
        assert!(host.is_open());

        // WM_ACTIVATE with WA_INACTIVE dismisses and flags VRAM trim.
        let t1 = t0 + Duration::from_millis(50);
        assert!(host.handle_wm_activate(WA_INACTIVE, t1));
        assert!(!host.is_open());
        assert!(host.trim_vram_if_needed(None));
        assert!(!host.trim_vram_if_needed(None));

        // Clicking same trigger within 180ms is debounced.
        let t2 = t1 + Duration::from_millis(100);
        assert!(!host.toggle(
            PopupKind::ControlCenter,
            DockEdge::Bottom,
            anchor,
            monitor,
            t2
        ));
        assert!(!host.is_open());

        // After 180ms, clicking reopens cleanly.
        let t3 = t1 + Duration::from_millis(200);
        assert!(host.toggle(
            PopupKind::ControlCenter,
            DockEdge::Bottom,
            anchor,
            monitor,
            t3
        ));
        assert!(host.is_open());

        // Outside click dismisses.
        let t4 = t3 + Duration::from_millis(50);
        assert!(host.handle_outside_click(5.0, 5.0, t4));
        assert!(!host.is_open());
    }

    #[test]
    fn escape_key_closes_popup_and_draw_list_emits_geometry() {
        let mut host = PopupHost::new();
        let monitor = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let anchor = Rect::new(900.0, 1012.0, 56.0, 56.0);
        let t0 = Instant::now();

        host.open_at(PopupKind::Calendar, DockEdge::Bottom, anchor, monitor, t0);
        let dl = host
            .build_draw_list(&PopupTheme::default())
            .expect("calendar draw list");
        assert!(!dl.quads.is_empty());
        assert!(!dl.texts.is_empty());

        let action = host.handle_key(PopupKey::Escape, t0 + Duration::from_millis(20));
        assert_eq!(action, PopupAction::ClosePopup);
        assert!(!host.is_open());
    }

    #[test]
    fn context_menu_routes_through_popup_host_and_closes_on_action() {
        let mut host = PopupHost::new();
        let monitor = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let anchor = Rect::new(900.0, 1012.0, 56.0, 56.0);
        let t0 = Instant::now();

        host.state_mut().context_menu.open_for_dock_bar(false);
        host.open_at(PopupKind::ContextMenu, DockEdge::Bottom, anchor, monitor, t0);
        assert!(host.is_open());

        let dl = host
            .build_draw_list(&PopupTheme::default())
            .expect("context menu draw list");
        assert!(!dl.quads.is_empty());
        assert_eq!(dl.texts.len(), 4);

        let first_row = host.state().context_menu.build_layout().rows[0].1;
        let action = host.handle_pointer_down(
            first_row.center_x(),
            first_row.center_y(),
            t0 + Duration::from_millis(20),
        );
        assert_eq!(action, PopupAction::ToggleAutoHide);
        assert!(!host.is_open());
    }
}
