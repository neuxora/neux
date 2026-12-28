//! Modular `DockWidget` trait and built-in Neux Dock widget ecosystem.
//!
//! Every widget in Neux Dock implements [`DockWidget`] and is hosted in a
//! [`WidgetRegistry`], allowing new widgets to be added or reordered without
//! modifying core Dock rendering or windowing code.

pub mod ask_neux;
pub mod automations;
pub mod clipboard;
pub mod dev;
pub mod games;
pub mod media;
pub mod photo_gif;
pub mod prayer;
pub mod revenue;
pub mod shelf;
pub mod social;
pub mod sys_pulse;
pub mod tray_apps;
pub mod battery;
pub mod weather;
pub mod workspace;

use crate::tray_apps::TrayAppEntry;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{DockWidgetsConfig, UiQuad};

pub use ask_neux::AskNeuxWidget;
pub use automations::{AutomationRule, AutomationsWidget};
pub use clipboard::{ClipboardEntry, ClipboardKind, ClipboardWidget};
pub use dev::{BuildHealth, DevWidget, PrCard, RepoStatus};
pub use games::{GameEntry, GamePlatform, GamesWidget};
pub use media::{
    extract_ambient_palette, parse_lrc, AmbientPalette, DetachedPlayerState, DragMode, LyricLine,
    MediaTrack, MediaWidget, PALETTE_CROSSFADE_SECS,
};
pub use photo_gif::{PhotoGifFrame, PhotoGifWidget, PHOTO_GIF_TEX_NAMESPACE};
pub use prayer::{PrayerEntry, PrayerSchedule, PrayerWidget};
pub use revenue::{RevenueMetric, RevenuePeriod, RevenueWidget};
pub use shelf::{FolderEntry, FolderSortMode, PinnedFolderStack, ShelfItem, ShelfWidget};
pub use social::{SocialAccount, SocialPlatform, SocialWidget};
pub use sys_pulse::{SysPulseSample, SysPulseWidget};
pub use tray_apps::TrayAppsWidget;
pub use battery::BatteryWidget;
pub use weather::{ForecastDay, WeatherCondition, WeatherSnapshot, WeatherWidget};
pub use workspace::{WorkspaceInfo, WorkspaceWidget};

/// Axis-aligned rectangle in logical Dock coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WidgetRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl WidgetRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }
}

/// Media transport commands emitted by [`MediaWidget`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MediaControlCmd {
    PlayPause,
    Next,
    Previous,
    SeekRatio(f32),
}

/// User interaction routed to a [`DockWidget`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WidgetAction {
    Click,
    RightClick,
    Scroll(f32),
    SelectItem(String),
    ToggleItem(String),
    RemoveItem(String),
    Trigger(String),
    Seek(f32),
    DropFiles(Vec<PathBuf>),
    Custom { name: String, payload: String },
}

/// Side-effect command returned by a widget for the Dock runtime host to execute.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum WidgetCommand {
    #[default]
    None,
    Redraw,
    OpenPopup(&'static str),
    ClosePopup,
    OpenAskNeux,
    OpenPath(PathBuf),
    LaunchExecutable {
        path: PathBuf,
        args: Vec<String>,
    },
    OpenUrl(String),
    CopyToClipboard(String),
    PasteText(String),
    SwitchWorkspace(usize),
    CreateWorkspace,
    MediaControl(MediaControlCmd),
    DetachLyricsPlayer,
    ClearRam,
    RunAutomation(String),
    /// Let the user pick the picture of the Photo & GIF widget.
    ChoosePhotoGif,
    /// The user changed that picture; empty when cleared.
    SavePhotoGif(String),
    /// Left click on an icon of the system tray.
    ClickTrayIcon(TrayAppEntry),
    /// Right click on an icon of the system tray.
    OpenTrayIconMenu(TrayAppEntry),
    Batch(Vec<WidgetCommand>),
}

/// Interactive button displayed in a widget popup item or footer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopupButton {
    pub label: String,
    pub action: WidgetAction,
    pub primary: bool,
}

impl PopupButton {
    pub fn new(label: impl Into<String>, action: WidgetAction) -> Self {
        Self {
            label: label.into(),
            action,
            primary: false,
        }
    }

    pub fn primary(label: impl Into<String>, action: WidgetAction) -> Self {
        Self {
            label: label.into(),
            action,
            primary: true,
        }
    }
}

/// A single row or card inside a [`PopupSection`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopupItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub badge: Option<String>,
    pub value: Option<String>,
    pub progress: Option<f32>,
    pub sparkline: Vec<f32>,
    pub toggled: Option<bool>,
    pub pinned: bool,
    pub accent_rgba: Option<[f32; 4]>,
    pub action: WidgetAction,
    pub secondary_action: Option<PopupButton>,
}

impl PopupItem {
    pub fn new(id: impl Into<String>, title: impl Into<String>, action: WidgetAction) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            badge: None,
            value: None,
            progress: None,
            sparkline: Vec::new(),
            toggled: None,
            pinned: false,
            accent_rgba: None,
            action,
            secondary_action: None,
        }
    }
}

/// Logical grouping of items inside a widget popup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopupSection {
    pub title: Option<String>,
    pub items: Vec<PopupItem>,
}

impl PopupSection {
    pub fn new(title: Option<impl Into<String>>, items: Vec<PopupItem>) -> Self {
        Self {
            title: title.map(Into::into),
            items,
        }
    }
}

/// Declarative Liquid Glass popup view model built by a [`DockWidget`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetPopupModel {
    pub widget_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub width_logical: f32,
    pub max_height_logical: f32,
    pub accent_rgba: [f32; 4],
    pub sections: Vec<PopupSection>,
    pub footer_actions: Vec<PopupButton>,
}

impl WidgetPopupModel {
    pub fn new(widget_id: &'static str, title: impl Into<String>) -> Self {
        Self {
            widget_id: widget_id.to_string(),
            title: title.into(),
            subtitle: None,
            width_logical: 320.0,
            max_height_logical: 420.0,
            accent_rgba: [0.35, 0.78, 0.98, 1.0],
            sections: Vec::new(),
            footer_actions: Vec::new(),
        }
    }
}

/// Shared helper to emit a standard macOS Liquid Glass widget pill background quad.
pub(crate) fn push_pill_chrome(
    bounds: WidgetRect,
    hovered: bool,
    pressed: bool,
    accent: [f32; 4],
    out: &mut Vec<UiQuad>,
) {
    let alpha = if pressed {
        0.26
    } else if hovered {
        0.19
    } else {
        0.12
    };
    let mut quad = UiQuad::solid(
        [bounds.x, bounds.y],
        [bounds.width, bounds.height],
        [
            0.14 * 0.75 + accent[0] * 0.25,
            0.16 * 0.75 + accent[1] * 0.25,
            0.20 * 0.75 + accent[2] * 0.25,
            alpha,
        ],
        (bounds.height * 0.44).clamp(10.0, 18.0),
    );
    quad.border_width = 1.0;
    quad.border_color = if hovered || pressed {
        [1.0, 1.0, 1.0, 0.28]
    } else {
        [1.0, 1.0, 1.0, 0.14]
    };
    quad.glow_strength = if hovered { 0.25 } else { 0.0 };
    out.push(quad);
}

/// Core extensibility trait implemented by every Neux Dock widget.
pub trait DockWidget: Send {
    /// Stable machine identifier (e.g. `"media"`, `"shelf"`, `"weather"`).
    fn id(&self) -> &'static str;

    /// Human-readable widget name shown in tooltips and settings.
    fn label(&self) -> &'static str;

    /// Preferred logical width of the widget pill on a horizontal dock bar.
    fn bar_width_logical(&self, bar_height: f32) -> f32;

    /// Whether this widget should currently appear on the dock bar.
    fn is_visible(&self, config: &DockWidgetsConfig) -> bool;

    /// Advance animations and periodic transitions. Returns `true` if a redraw is needed.
    fn tick(&mut self, dt_secs: f32) -> bool;

    /// Emit instanced GPU quads representing this widget's pill on the dock bar.
    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    );

    /// Build the declarative popup model shown when this widget is clicked, if any.
    fn build_popup_model(&self) -> Option<WidgetPopupModel>;

    /// Handle a user action and return a host command.
    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand;

    /// Receive live host data updates pushed from `DockRuntime::update_live_data`.
    fn on_live_data(&mut self, _data: &crate::DockLiveData) {}

    /// Optional concise text rendered inside the compact Dock bar pill (e.g. track title, temp, count).
    fn bar_pill_text(&self) -> Option<String> {
        None
    }

    /// Optional live premultiplied BGRA8 frame `(tex_id, width, height, pixels_bgra)`
    /// for widgets that display dynamic raster imagery (such as `PhotoGifWidget`).
    fn live_frame_bgra(&self) -> Option<(u64, u32, u32, &[u8])> {
        None
    }

    /// Loudness of the music now playing (`0.0..=1.0`) and the heights of its 3 equalizer bars.
    fn audio_wave(&self) -> Option<(f32, [f32; 3])> {
        None
    }
}

/// Ordered registry of installed [`DockWidget`] instances.
pub struct WidgetRegistry {
    widgets: Vec<Box<dyn DockWidget>>,
}

impl Default for WidgetRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl WidgetRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            widgets: Vec::new(),
        }
    }

    /// Create a registry pre-populated with all built-in Neux Dock widgets in canonical order.
    pub fn with_defaults() -> Self {
        let mut reg = Self::new();
        reg.register(Box::new(MediaWidget::default()));
        reg.register(Box::new(ShelfWidget::default()));
        reg.register(Box::new(WorkspaceWidget::default()));
        reg.register(Box::new(AskNeuxWidget::default()));
        reg.register(Box::new(WeatherWidget::default()));
        reg.register(Box::new(PrayerWidget::default()));
        reg.register(Box::new(ClipboardWidget::default()));
        reg.register(Box::new(SysPulseWidget::default()));
        reg.register(Box::new(GamesWidget::default()));
        reg.register(Box::new(DevWidget::default()));
        reg.register(Box::new(RevenueWidget::default()));
        reg.register(Box::new(SocialWidget::default()));
        reg.register(Box::new(AutomationsWidget::default()));
        reg.register(Box::new(PhotoGifWidget::default()));
        reg.register(Box::new(TrayAppsWidget::default()));
        reg.register(Box::new(BatteryWidget));
        reg
    }

    /// Register a widget, replacing any existing widget with the same `id`.
    pub fn register(&mut self, widget: Box<dyn DockWidget>) {
        if let Some(slot) = self.widgets.iter_mut().find(|w| w.id() == widget.id()) {
            *slot = widget;
        } else {
            self.widgets.push(widget);
        }
    }

    /// Remove a widget by id. Returns `true` if a widget was removed.
    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.widgets.len();
        self.widgets.retain(|w| w.id() != id);
        self.widgets.len() < before
    }

    /// Reorder registered widgets according to `ordered_ids`; unspecified widgets keep relative order.
    pub fn reorder(&mut self, ordered_ids: &[&str]) {
        let mut remaining = std::mem::take(&mut self.widgets);
        let mut sorted = Vec::with_capacity(remaining.len());

        for target_id in ordered_ids {
            if let Some(pos) = remaining.iter().position(|w| w.id() == *target_id) {
                sorted.push(remaining.remove(pos));
            }
        }
        sorted.extend(remaining);
        self.widgets = sorted;
    }

    pub fn len(&self) -> usize {
        self.widgets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty()
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.widgets.iter().map(|w| w.id()).collect()
    }

    pub fn get(&self, id: &str) -> Option<&dyn DockWidget> {
        self.widgets
            .iter()
            .find(|w| w.id() == id)
            .map(|w| w.as_ref())
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut (dyn DockWidget + 'static)> {
        for w in &mut self.widgets {
            if w.id() == id {
                return Some(w.as_mut());
            }
        }
        None
    }

    /// Return all currently visible widgets in display order for the given configuration.
    pub fn visible_widgets<'a>(&'a self, config: &DockWidgetsConfig) -> Vec<&'a dyn DockWidget> {
        self.widgets
            .iter()
            .filter(|w| w.is_visible(config))
            .map(|w| w.as_ref())
            .collect()
    }

    /// Compute total logical width occupied by all visible widgets plus inter-widget gaps.
    pub fn total_bar_width(&self, config: &DockWidgetsConfig, bar_height: f32, gap: f32) -> f32 {
        let visible = self.visible_widgets(config);
        if visible.is_empty() {
            return 0.0;
        }
        let widths: f32 = visible.iter().map(|w| w.bar_width_logical(bar_height)).sum();
        widths + gap * (visible.len().saturating_sub(1) as f32)
    }

    /// Tick all visible widgets. Returns `true` if any widget requested a redraw.
    pub fn tick_all(&mut self, config: &DockWidgetsConfig, dt_secs: f32) -> bool {
        let mut dirty = false;
        for w in &mut self.widgets {
            if w.is_visible(config) && w.tick(dt_secs) {
                dirty = true;
            }
        }
        dirty
    }

    /// Lay out visible widgets horizontally from `origin` and emit all bar quads.
    /// Returns hit-test rectangles keyed by widget id.
    #[allow(clippy::too_many_arguments)]
    pub fn build_bar_quads(
        &self,
        config: &DockWidgetsConfig,
        origin: [f32; 2],
        bar_height: f32,
        gap: f32,
        hovered_id: Option<&str>,
        pressed_id: Option<&str>,
        out: &mut Vec<UiQuad>,
    ) -> Vec<(&'static str, WidgetRect)> {
        let mut cursor_x = origin[0];
        let pill_h = (bar_height - 12.0).max(24.0);
        let pill_y = origin[1] + (bar_height - pill_h) * 0.5;
        let mut rects = Vec::new();

        for w in &self.widgets {
            if !w.is_visible(config) {
                continue;
            }
            let width = w.bar_width_logical(bar_height);
            let rect = WidgetRect::new(cursor_x, pill_y, width, pill_h);
            let id = w.id();
            w.build_bar_quads(rect, hovered_id == Some(id), pressed_id == Some(id), out);
            rects.push((id, rect));
            cursor_x += width + gap;
        }

        rects
    }

    /// Build the popup model for the specified widget id.
    pub fn build_popup(&self, id: &str) -> Option<WidgetPopupModel> {
        self.get(id).and_then(|w| w.build_popup_model())
    }

    /// Dispatch a user action to the specified widget id.
    pub fn dispatch_action(&mut self, id: &str, action: &WidgetAction) -> WidgetCommand {
        match self.get_mut(id) {
            Some(widget) => widget.handle_action(action),
            None => WidgetCommand::None,
        }
    }

    /// Broadcast live host data to every registered widget.
    pub fn apply_live_data(&mut self, data: &crate::DockLiveData) {
        for w in &mut self.widgets {
            w.on_live_data(data);
        }
    }

    /// Return the current live BGRA8 frame from the `photo_gif` widget, if loaded.
    pub fn photo_gif_frame(&self) -> Option<(u64, u32, u32, &[u8])> {
        self.get("photo_gif").and_then(|w| w.live_frame_bgra())
    }

    /// The music to draw on the Dock, `None` while nothing plays or it is switched off.
    pub fn audio_wave(&self, config: &DockWidgetsConfig) -> Option<(f32, [f32; 3])> {
        self.get("media")
            .filter(|w| config.audio_wave && w.is_visible(config))
            .and_then(|w| w.audio_wave())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_registers_all_builtin_widgets() {
        let reg = WidgetRegistry::with_defaults();
        assert_eq!(reg.len(), 16);
        assert_eq!(
            reg.ids(),
            vec![
                "media",
                "shelf",
                "workspace",
                "ask_neux",
                "weather",
                "prayer",
                "clipboard",
                "sys_pulse",
                "games",
                "dev",
                "revenue",
                "social",
                "automations",
                "photo_gif",
                "tray_apps",
                "battery",
            ]
        );
    }

    #[test]
    fn registry_respects_config_visibility_and_reordering() {
        let mut reg = WidgetRegistry::with_defaults();
        let default_cfg = DockWidgetsConfig::default();
        let default_visible: Vec<&str> = reg
            .visible_widgets(&default_cfg)
            .iter()
            .map(|w| w.id())
            .collect();
        // Under Balanced Tahoe defaults, file_shelf/weather/ask_neux/sys_stats are opt-in.
        assert!(!default_visible.contains(&"shelf"));
        assert!(!default_visible.contains(&"weather"));

        let mut cfg = default_cfg;
        cfg.file_shelf = true;
        cfg.weather = true;
        cfg.ask_neux = true;
        cfg.sys_stats = true;

        let visible_ids: Vec<&str> = reg.visible_widgets(&cfg).iter().map(|w| w.id()).collect();
        // Media is only visible when a track is active; shelf, ask_neux, weather, sys_pulse are visible.
        assert!(visible_ids.contains(&"shelf"));
        assert!(visible_ids.contains(&"ask_neux"));
        assert!(visible_ids.contains(&"weather"));
        assert!(visible_ids.contains(&"sys_pulse"));
        assert!(!visible_ids.contains(&"games"));

        reg.reorder(&["sys_pulse", "weather", "shelf"]);
        let ids = reg.ids();
        assert_eq!(&ids[0..3], &["sys_pulse", "weather", "shelf"]);

        let mut quads = Vec::new();
        let rects = reg.build_bar_quads(&cfg, [100.0, 10.0], 56.0, 8.0, Some("weather"), None, &mut quads);
        assert_eq!(rects.len(), visible_ids.len());
        assert!(!quads.is_empty());
        assert!(reg.total_bar_width(&cfg, 56.0, 8.0) > 0.0);
    }

    #[test]
    fn registry_dispatches_actions_and_unregister() {
        let mut reg = WidgetRegistry::with_defaults();
        let cmd = reg.dispatch_action("ask_neux", &WidgetAction::Click);
        assert_eq!(cmd, WidgetCommand::OpenAskNeux);

        assert!(reg.unregister("social"));
        assert!(!reg.unregister("social"));
        assert_eq!(reg.len(), 15);
    }

    #[test]
    fn all_widgets_emit_clean_pill_chrome_and_compact_bar_text() {
        let reg = WidgetRegistry::with_defaults();
        let bounds = WidgetRect::new(0.0, 0.0, 80.0, 40.0);
        for id in reg.ids() {
            let w = reg.get(id).expect("registered widget");
            let mut quads = Vec::new();
            w.build_bar_quads(bounds, false, false, &mut quads);
            if id == "media" {
                assert!(quads.len() >= 5, "media pill should emit chrome, sheen, art, and 3 EQ bars");
                let popup = w.build_popup_model().expect("media popup");
                let labels: Vec<&str> = popup.footer_actions.iter().map(|b| b.label.as_str()).collect();
                assert_eq!(labels, vec!["Prev", "Play", "Next", "Lyrics"]);
            } else {
                assert_eq!(
                    quads.len(),
                    1,
                    "widget '{id}' must only emit pill chrome in build_bar_quads (no placeholder blobs)"
                );
                let text = w
                    .bar_pill_text()
                    .unwrap_or_else(|| panic!("widget '{id}' must provide compact bar_pill_text"));
                assert!(!text.is_empty(), "widget '{id}' bar_pill_text must not be empty");
                assert!(
                    w.bar_width_logical(56.0) >= 56.0,
                    "widget '{id}' bar width too narrow for icon + text"
                );
            }
        }
    }

    #[test]
    fn all_widget_popup_items_and_buttons_produce_real_commands() {
        let mut reg = WidgetRegistry::with_defaults();
        for id in reg.ids() {
            if id == "tray_apps" {
                continue;
            }
            let popup = reg
                .build_popup(id)
                .unwrap_or_else(|| panic!("widget '{id}' should build a popup model"));
            for section in &popup.sections {
                for item in &section.items {
                    let cmd = reg.dispatch_action(id, &item.action);
                    assert_ne!(
                        cmd,
                        WidgetCommand::None,
                        "widget '{id}' item '{}' action {:?} returned WidgetCommand::None",
                        item.id,
                        item.action
                    );
                    if let Some(sec) = &item.secondary_action {
                        let sec_cmd = reg.dispatch_action(id, &sec.action);
                        assert_ne!(
                            sec_cmd,
                            WidgetCommand::None,
                            "widget '{id}' secondary '{}' action {:?} returned WidgetCommand::None",
                            sec.label,
                            sec.action
                        );
                    }
                }
            }
            for btn in &popup.footer_actions {
                let cmd = reg.dispatch_action(id, &btn.action);
                assert_ne!(
                    cmd,
                    WidgetCommand::None,
                    "widget '{id}' footer button '{}' action {:?} returned WidgetCommand::None",
                    btn.label,
                    btn.action
                );
            }
        }
    }
}
