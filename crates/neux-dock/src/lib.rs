//! Clean-room macOS Tahoe Liquid Glass Dock runtime for Neux.

pub mod alt_tab;
pub mod apps;
pub mod audio;
pub mod dnd;
pub mod genie;
pub mod icons;
pub mod ios_icons;
pub mod layout;
pub mod memory;
pub mod os_actions;
pub mod popups;
pub mod preview;
mod runtime;
pub mod sf_icons;
pub mod shell;
pub mod switcher;
pub mod text;
pub mod themes;
pub mod tray_apps;
pub mod tray_host;
pub mod widgets;
mod win32_window;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use neux_glass_wgpu::{
    set_window_exclude_from_capture, write_rgba_png, GenieFrame, GlassError, GlassParams, GpuContext, UiQuad,
};
pub use runtime::DockRuntime;

/// Screen edge where Neux Dock is anchored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DockEdge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

/// Which monitors display a Neux Dock bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DockMonitorMode {
    #[default]
    Primary,
    All,
    Cursor,
}

/// The 14 built-in visual theme swatches (Glass, Stone, and Solid categories).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DockThemePreset {
    // Glass themes
    /// iOS-style lens glass.
    LiquidGlass,
    #[default]
    TahoeClear,
    TahoeFrosted,
    ObsidianGlass,
    AuroraGlass,
    SakuraGlass,
    OceanGlass,
    // Stone themes
    WarmStone,
    SlateStone,
    Sandstone,
    // Solid themes
    GraphiteSolid,
    MidnightSolid,
    SnowSolid,
    NordSolid,
}

impl DockThemePreset {
    /// Whether this theme bends the desktop behind it like a real lens.
    pub const fn is_lens(self) -> bool {
        matches!(self, Self::LiquidGlass)
    }
}

/// Configuration backing the "Dock Glass" Settings tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockGlassConfig {
    pub theme: DockThemePreset,
    pub frost: f32,
    pub refraction: f32,
    pub clarity: f32,
    pub rim_intensity: f32,
    pub vibrancy: f32,
    pub opacity: f32,
    pub accent_hex: String,
    pub custom_start_icon: Option<String>,
    pub custom_app_icons: BTreeMap<String, String>,
    /// Lens glass takes its appearance from what lies behind it: dark ink over a bright desktop,
    /// white ink over a dark one. Set per surface at runtime, never stored.
    #[serde(skip)]
    pub over_light: bool,
}

impl DockGlassConfig {
    /// Whether text on this glass is dark.
    pub fn is_light(&self) -> bool {
        themes::palette_for(self.theme).is_light || (self.theme.is_lens() && self.over_light)
    }

    /// The same glass over a bright (`true`) or dark backdrop.
    pub fn over(&self, over_light: bool) -> Self {
        Self { over_light, ..self.clone() }
    }
}

impl Default for DockGlassConfig {
    fn default() -> Self {
        Self {
            theme: DockThemePreset::TahoeClear,
            frost: 0.65,
            refraction: 0.45,
            clarity: 0.72,
            rim_intensity: 0.55,
            vibrancy: 0.60,
            opacity: 0.86,
            accent_hex: themes::DEFAULT_ACCENT_HEX.to_string(),
            custom_start_icon: None,
            custom_app_icons: BTreeMap::new(),
            over_light: false,
        }
    }
}

/// Configuration backing the "Dock Widgets" Settings tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockWidgetsConfig {
    pub spotlight: bool,
    pub media_pill: bool,
    pub audio_wave: bool,
    pub detachable_lyrics: bool,
    pub file_shelf: bool,
    pub calendar_agenda: bool,
    /// The Calendar icon at the end of the Dock.
    pub calendar: bool,
    /// The Control Center icon at the end of the Dock.
    pub control_center: bool,
    pub weather: bool,
    pub prayer_times: bool,
    pub sys_stats: bool,
    pub clipboard: bool,
    pub notifications: bool,
    pub workspaces: bool,
    pub ask_neux: bool,
    pub gaming_hub: bool,
    pub developer: bool,
    pub revenue: bool,
    pub social: bool,
    pub automations: bool,
    pub photo_gif: bool,
    pub photo_gif_aspect: String,
    pub tray_apps: bool,
    pub clock_24h: bool,
    pub clock_seconds: bool,
}

impl Default for DockWidgetsConfig {
    fn default() -> Self {
        Self {
            spotlight: true,
            media_pill: true,
            audio_wave: true,
            detachable_lyrics: true,
            file_shelf: false,
            calendar_agenda: false,
            calendar: true,
            control_center: true,
            weather: false,
            prayer_times: false,
            sys_stats: false,
            clipboard: false,
            notifications: true,
            workspaces: false,
            ask_neux: false,
            gaming_hub: false,
            developer: false,
            revenue: false,
            social: false,
            automations: false,
            photo_gif: true,
            photo_gif_aspect: "auto".to_string(),
            tray_apps: false,
            clock_24h: false,
            clock_seconds: false,
        }
    }
}

fn default_font_family() -> String {
    "geist".to_string()
}

/// macOS-style menu bar along the top edge. Font, clock format, monitors and capture privacy
/// follow the Dock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuBarConfig {
    pub enabled: bool,
    /// Wear the Dock's theme instead of `theme`.
    pub follow_dock_theme: bool,
    pub theme: DockThemePreset,
    /// Only shows on a PC with a battery.
    pub show_battery: bool,
    pub show_wifi: bool,
    pub show_tray: bool,
    pub show_spotlight: bool,
}

impl Default for MenuBarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            follow_dock_theme: true,
            theme: DockThemePreset::default(),
            show_battery: true,
            show_wifi: true,
            show_tray: true,
            show_spotlight: true,
        }
    }
}

/// Complete Neux Dock configuration covering the Dock, Dock Glass, and Dock Widgets tabs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub enabled: bool,
    pub hide_windows_taskbar: bool,
    pub hide_from_capture: bool,
    pub edge: DockEdge,
    pub monitors: DockMonitorMode,
    pub auto_hide: bool,
    pub bar_size: f32,
    pub floating_margin: f32,
    pub hover_magnification: bool,
    pub magnification_scale: f32,
    pub launch_bounce: bool,
    pub alt_tab_switcher: bool,
    pub genie_minimize: bool,
    pub per_app_scroll_volume: bool,
    pub hover_live_previews: bool,
    pub pinned_apps: Vec<String>,
    pub launchpad_pinned: Option<Vec<String>>,
    #[serde(default)]
    pub launchpad_folders: Vec<crate::popups::launchpad::LaunchpadFolder>,
    pub widget_order: Vec<String>,
    pub item_order: Vec<String>,
    #[serde(default = "default_font_family")]
    pub font_family: String,
    pub glass: DockGlassConfig,
    pub widgets: DockWidgetsConfig,
    pub menu_bar: MenuBarConfig,
}

impl DockConfig {
    /// Whether the Dock runtime has anything to do.
    pub fn active(&self) -> bool {
        self.has_bar() || self.alt_tab_switcher
    }

    /// Whether the Dock or the menu bar is on screen. Both show the system tray.
    pub fn has_bar(&self) -> bool {
        self.enabled || self.menu_bar.enabled
    }

    /// The Dock's glass in the menu bar's theme.
    pub fn menu_bar_glass(&self) -> DockGlassConfig {
        let mut glass = self.glass.clone();
        if !self.menu_bar.follow_dock_theme {
            glass.theme = self.menu_bar.theme;
        }
        glass
    }

    /// The menu bar owns the top edge, so a Dock there moves to the bottom.
    pub fn normalize(&mut self) {
        if self.menu_bar.enabled && self.edge == DockEdge::Top {
            self.edge = DockEdge::Bottom;
        }
    }
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hide_windows_taskbar: true,
            hide_from_capture: true,
            edge: DockEdge::Bottom,
            monitors: DockMonitorMode::Primary,
            auto_hide: false,
            bar_size: 52.0,
            floating_margin: 10.0,
            hover_magnification: true,
            magnification_scale: 1.45,
            launch_bounce: true,
            alt_tab_switcher: false,
            genie_minimize: true,
            per_app_scroll_volume: true,
            hover_live_previews: true,
            pinned_apps: Vec::new(),
            launchpad_pinned: None,
            launchpad_folders: Vec::new(),
            widget_order: Vec::new(),
            item_order: Vec::new(),
            font_family: default_font_family(),
            glass: DockGlassConfig::default(),
            widgets: DockWidgetsConfig::default(),
            menu_bar: MenuBarConfig::default(),
        }
    }
}

/// Live media state bridged from Neux's SMTC & audio pulse services.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DockLiveMedia {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub audio_level: f32,
    /// Optional album art as `(width, height, rgba8_pixels)`.
    pub album_art_rgba: Option<(u32, u32, Vec<u8>)>,
    pub lrc_lyrics: Option<String>,
}

/// Single hourly forecast slot bridged from Open-Meteo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourlyForecastSlot {
    pub hour_label: String,
    pub temp_c: f32,
    pub condition: widgets::WeatherCondition,
}

/// Single daily forecast slot bridged from Open-Meteo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyForecastSlot {
    pub day_label: String,
    pub condition: widgets::WeatherCondition,
    pub high_c: f32,
    pub low_c: f32,
    pub precip_pct: u8,
}

/// Live weather snapshot bridged from Neux's weather service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockLiveWeather {
    pub location: String,
    pub temp_c: f32,
    pub feels_like_c: f32,
    pub humidity_pct: u8,
    pub wind_kph: f32,
    pub condition: widgets::WeatherCondition,
    pub use_fahrenheit: bool,
    #[serde(default)]
    pub hourly: Vec<HourlyForecastSlot>,
    #[serde(default)]
    pub daily: Vec<DailyForecastSlot>,
}

/// Live calendar agenda event bridged from Neux's calendar/iCal service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockLiveCalendarEvent {
    pub id: String,
    pub title: String,
    /// `(year, month, day)` in local calendar coordinates.
    pub date_ymd: (i32, u32, u32),
    pub start_time: String,
    pub end_time: String,
    pub location: Option<String>,
}

/// Live audio output device bridged from Neux's audio device manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockLiveAudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Searchable Neux Settings row bridged from the host app for Spotlight settings search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockLiveSettingsEntry {
    pub title: String,
    pub section: String,
    pub keywords: Vec<String>,
}

/// Live notification item bridged from Neux's notification listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockLiveNotification {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_label: String,
}

/// Live system telemetry snapshot bridged from Neux's sys_pulse service.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DockLiveSysStats {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_mbps: f32,
    pub net_up_mbps: f32,
    pub battery_percent: Option<u8>,
    pub on_ac_power: bool,
}

/// Screen space the compact Notch can take, in physical pixels. A width of 0 means no Notch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DockLiveNotch {
    pub center_x: i32,
    pub top: i32,
    pub width: i32,
}

/// Aggregated live host data pushed from `src/main.rs` into [`DockRuntime::update_live_data`].
/// Any `None` field leaves that subsystem's current state unchanged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DockLiveData {
    pub media: Option<DockLiveMedia>,
    pub media_audio_level: Option<f32>,
    pub media_progress: Option<f32>,
    pub weather: Option<DockLiveWeather>,
    pub shelf_paths: Option<Vec<std::path::PathBuf>>,
    pub calendar_events: Option<Vec<DockLiveCalendarEvent>>,
    pub audio_devices: Option<Vec<DockLiveAudioDevice>>,
    pub notifications: Option<Vec<DockLiveNotification>>,
    pub sys_stats: Option<DockLiveSysStats>,
    pub master_volume: Option<f32>,
    pub master_muted: Option<bool>,
    pub clipboard_items: Option<Vec<String>>,
    pub settings_entries: Option<Vec<DockLiveSettingsEntry>>,
    pub prayer_schedule: Option<Vec<(String, String, bool)>>,
    pub user_profile_name: Option<String>,
    pub user_profile_avatar: Option<String>,
    pub photo_gif_path: Option<String>,
    pub dnd_enabled: Option<bool>,
    pub scenario_profile: Option<String>,
    pub notch: Option<DockLiveNotch>,
}

/// Host application callbacks invoked by the Dock runtime.
#[derive(Default, Clone)]
pub struct DockCallbacks {
    pub on_open_settings: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Fired when Spotlight selects a Settings search result; receives the target section title.
    pub on_open_settings_at: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_open_ask_neux: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_toggle_notch: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_config_changed: Option<Arc<dyn Fn(DockConfig) + Send + Sync>>,
    pub on_emergency_restore: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Fired whenever the Dock changes master volume or mute so Dynamic Island HUD stays in sync.
    pub on_volume_changed: Option<Arc<dyn Fn(f32, bool) + Send + Sync>>,
    /// Fired when the user selects "Quit Neux" from the Dock right-click context menu.
    pub on_quit_app: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Fired when Control Center toggles Do Not Disturb / Focus so Notch Alerts stay in two-way sync.
    pub on_dnd_changed: Option<Arc<dyn Fn(bool) + Send + Sync>>,
    /// Fired when Control Center switches Scenario Profile (`"normal"`, `"work"`, `"gaming"`).
    pub on_scenario_profile_changed: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// Fired when Spotlight starts a timer; receives its seconds and label.
    pub on_start_timer: Option<Arc<dyn Fn(u64, Option<String>) + Send + Sync>>,
    /// Fired when Spotlight adds a note.
    pub on_add_note: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// Fired when the user picks, drops or clears (empty path) the picture of the Photo & GIF widget.
    pub on_photo_gif_changed: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_bar_defaults_off_and_moves_a_top_dock_down() {
        let mut cfg: DockConfig = serde_json::from_str(r#"{"edge":"top"}"#).unwrap();
        assert!(!cfg.active());
        cfg.normalize();
        assert_eq!(cfg.edge, DockEdge::Top);
        // Settings saved before the items existed show all of them.
        cfg.menu_bar = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(cfg.menu_bar, MenuBarConfig { enabled: true, ..Default::default() });
        assert!(cfg.menu_bar.show_battery && cfg.menu_bar.show_wifi);
        assert!(cfg.menu_bar.show_tray && cfg.menu_bar.show_spotlight);
        cfg.normalize();
        assert!(cfg.active());
        assert_eq!(cfg.edge, DockEdge::Bottom);
    }

    #[test]
    fn menu_bar_wears_the_dock_theme_until_it_gets_its_own() {
        let mut cfg: DockConfig = serde_json::from_str(
            r#"{"glass":{"theme":"nord_solid"},"menu_bar":{"enabled":true}}"#,
        )
        .unwrap();
        assert_eq!(cfg.menu_bar_glass(), cfg.glass);
        cfg.menu_bar.follow_dock_theme = false;
        cfg.menu_bar.theme = DockThemePreset::SnowSolid;
        assert_eq!(cfg.menu_bar_glass().theme, DockThemePreset::SnowSolid);
        assert_eq!(cfg.glass.theme, DockThemePreset::NordSolid);
    }

    #[test]
    fn alt_tab_alone_runs_the_runtime_without_a_bar() {
        let cfg = DockConfig { alt_tab_switcher: true, ..Default::default() };
        assert!(cfg.active());
        assert!(!cfg.has_bar());
    }

    #[test]
    fn dock_config_roundtrips_with_serde_defaults() {
        let cfg: DockConfig = serde_json::from_str("{}").expect("empty json deserializes");
        assert!(!cfg.enabled);
        assert_eq!(cfg.edge, DockEdge::Bottom);
        assert_eq!(cfg.glass.theme, DockThemePreset::TahoeClear);
        assert_eq!(cfg.bar_size, 52.0);
        assert_eq!(cfg.floating_margin, 10.0);
        assert!(!cfg.alt_tab_switcher);
        assert!(cfg.widgets.spotlight);
        assert!(cfg.widgets.media_pill);
        assert!(cfg.widgets.audio_wave);
        assert!(cfg.widgets.detachable_lyrics);
        assert!(!cfg.widgets.file_shelf);
        assert!(!cfg.widgets.calendar_agenda);
        assert!(cfg.widgets.calendar && cfg.widgets.control_center);
        assert!(!cfg.widgets.weather);
        assert!(!cfg.widgets.ask_neux);
        assert!(!cfg.widgets.workspaces);
        assert!(cfg.launchpad_folders.is_empty());
        assert_eq!(cfg.font_family, "geist");

        let serialized = serde_json::to_string(&cfg).expect("serializes");
        let parsed: DockConfig = serde_json::from_str(&serialized).expect("roundtrips");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn dock_runtime_lifecycle_updates_and_shuts_down_cleanly() {
        // Keep `enabled: false` in unit tests so we never hide the user's taskbar.
        let mut rt =
            DockRuntime::start(DockConfig::default(), DockCallbacks::default()).expect("starts");
        assert!(rt.is_running());

        let mut next = DockConfig::default();
        next.edge = DockEdge::Right;
        next.bar_size = 64.0;
        rt.update_config(next.clone());
        assert_eq!(rt.current_config(), next);

        rt.update_live_data(DockLiveData {
            master_volume: Some(0.65),
            master_muted: Some(false),
            ..DockLiveData::default()
        });

        rt.shutdown();
        assert!(!rt.is_running());
    }
}
