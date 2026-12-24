//! macOS Control Center popup panel.
//!
//! Layout:
//! - 400px wide Liquid Glass panel
//! - 2x2 quick toggle tiles: Wi-Fi, Bluetooth, Caffeine, DND
//! - Brightness slider
//! - Master volume slider (with mute button)
//! - Per-app WASAPI mixer rows (mute + volume slider per active audio session)
//! - Audio output device switcher list
//! - Battery / CPU / RAM / Net telemetry strip

use serde::{Deserialize, Serialize};

use crate::os_actions::{BluetoothDeviceInfo, PowerPlanKind, WifiNetworkInfo};
use crate::sf_icons::SfIconKind;
use crate::widgets::MediaControlCmd;

use super::{on_color, type_scale, with_alpha,
    PopupAction, PopupDrawList, PopupKey, PopupTheme, Rect, TextAlign, TextDrawItem, TextWeight,
};

pub const CONTROL_CENTER_WIDTH: f32 = 336.0;
const PANEL_PAD: f32 = 12.0;
const SECTION_GAP: f32 = 10.0;
const CONNECTIVITY_ROW_H: f32 = 44.0;
const EXTRA_ROW_HEIGHT: f32 = 36.0;
const SLIDER_CARD_HEIGHT: f32 = 56.0;
const MEDIA_CARD_HEIGHT: f32 = 58.0;
const SEGMENT_PILL_HEIGHT: f32 = 30.0;
const APP_ROW_HEIGHT: f32 = 32.0;
const OUTPUT_ROW_HEIGHT: f32 = 28.0;
const OUTPUT_ROW_DETAIL_HEIGHT: f32 = 38.0;
const TELEMETRY_HEIGHT: f32 = 32.0;
const SUBPAGE_HEADER_H: f32 = 36.0;
const SUBPAGE_ROW_H: f32 = 38.0;
const SUBPAGE_FOOTER_H: f32 = 32.0;

/// Live media snapshot rendered in Control Center's adaptive Mini Media Player card.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ControlCenterMedia {
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub progress: f32,
}

/// Smart Scenario Profile selector (`Normal` / `Work` / `Gaming`) in Control Center.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ScenarioProfile {
    #[default]
    Normal,
    Work,
    Gaming,
}

impl ScenarioProfile {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Work, Self::Gaming];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Work => "work",
            Self::Gaming => "gaming",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Work => "Work",
            Self::Gaming => "Gaming",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "work" => Self::Work,
            "gaming" => Self::Gaming,
            _ => Self::Normal,
        }
    }
}

/// Active view inside Control Center (root dashboard or drill-down picker).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlCenterPage {
    #[default]
    Main,
    Wifi,
    Bluetooth,
}

/// Active tab inside the Audio Devices card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioDeviceTab {
    #[default]
    Output,
    Input,
}

/// The 4 quick toggle tiles arranged in a 2x2 grid at the top of Control Center.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuickToggleKind {
    Wifi,
    Bluetooth,
    Caffeine,
    Dnd,
}

impl QuickToggleKind {
    pub const GRID: [Self; 4] = [Self::Wifi, Self::Bluetooth, Self::Caffeine, Self::Dnd];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
            Self::Caffeine => "Caffeine",
            Self::Dnd => "Focus",
        }
    }
}

/// Per-application WASAPI mixer session row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppAudioRow {
    pub pid: u32,
    pub name: String,
    #[serde(default)]
    pub exe_path: Option<String>,
    pub volume: f32,
    pub muted: bool,
}

/// Selectable audio output endpoint (speakers, headphones, HDMI, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub detail: Option<String>,
    pub is_default: bool,
}

/// Live system telemetry shown in the bottom strip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SystemTelemetry {
    pub battery_percent: Option<u8>,
    pub on_ac_power: bool,
    pub cpu_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_mbps: f32,
    pub net_up_mbps: f32,
}

impl Default for SystemTelemetry {
    fn default() -> Self {
        Self {
            battery_percent: None,
            on_ac_power: true,
            cpu_percent: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 16.0,
            net_down_mbps: 0.0,
            net_up_mbps: 0.0,
        }
    }
}

/// Interactive hit target inside Control Center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlCenterHitTarget {
    QuickToggle(QuickToggleKind),
    OpenSubPage(ControlCenterPage),
    QuickMuteTile,
    QuickSettingsTile,
    NightLightTile,
    AirplaneModeTile,
    HotspotTile,
    BrightnessTrack,
    MasterMuteButton,
    MasterVolumeTrack,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    AppMuteButton(u32),
    AppVolumeTrack(u32),
    AudioTab(AudioDeviceTab),
    MicMuteButton,
    AudioOutput(String),
    AudioInput(String),
    TrayApp(usize),
    OpenWindowsTray,
    ScenarioProfile(ScenarioProfile),
    PowerPlan(PowerPlanKind),
    // Drill-down sub-page controls
    SubPageBack,
    SubPagePowerToggle,
    SubPageRefresh,
    SubPageOpenWindowsSettings,
    SubPageOpenLocationSettings,
    WifiNetworkRow(usize),
    WifiPasswordConnect,
    WifiPasswordCancel,
    BluetoothDeviceRow(usize),
}

/// Pure computed geometry for every interactive control in Control Center.
#[derive(Debug, Clone)]
pub struct ControlCenterLayout {
    pub bounds: Rect,
    pub page: ControlCenterPage,
    pub audio_tab: AudioDeviceTab,
    pub connectivity_card: Rect,
    pub toggles: Vec<(QuickToggleKind, Rect)>,
    pub quick_mute_tile: Rect,
    pub quick_settings_tile: Rect,
    pub night_light_tile: Rect,
    pub airplane_tile: Rect,
    pub hotspot_tile: Rect,
    pub brightness_card: Rect,
    pub brightness_track: Rect,
    pub master_card: Rect,
    pub master_mute_btn: Rect,
    pub master_track: Rect,
    pub media_card: Option<Rect>,
    pub media_art_rect: Option<Rect>,
    pub media_prev_btn: Option<Rect>,
    pub media_play_btn: Option<Rect>,
    pub media_next_btn: Option<Rect>,
    pub mixer_card: Option<Rect>,
    pub app_rows: Vec<(u32, Rect, Rect, Rect)>, // (pid, row_rect, mute_btn, slider_track)
    pub outputs_card: Option<Rect>,
    pub audio_tab_output: Option<Rect>,
    pub audio_tab_input: Option<Rect>,
    pub mic_mute_btn: Option<Rect>,
    pub mic_level_bar: Option<Rect>,
    pub output_rows: Vec<(String, Rect)>,
    pub tray_card: Option<Rect>,
    pub tray_open_btn: Option<Rect>,
    pub tray_cells: Vec<(usize, Rect)>,
    pub scenario_card: Rect,
    pub scenario_pills: [(ScenarioProfile, Rect); 3],
    pub power_plan_card: Rect,
    pub power_plan_pills: [(PowerPlanKind, Rect); 3],
    pub telemetry_strip: Rect,
    // Sub-page geometry
    pub sub_header: Rect,
    pub sub_back_btn: Rect,
    pub sub_power_btn: Rect,
    pub sub_location_banner: Option<Rect>,
    pub sub_list_card: Rect,
    pub sub_rows: Vec<(usize, Rect)>,
    pub sub_password_card: Option<Rect>,
    pub sub_password_input: Option<Rect>,
    pub sub_password_cancel: Option<Rect>,
    pub sub_password_connect: Option<Rect>,
    pub sub_refresh_btn: Rect,
    pub sub_win_settings_btn: Rect,
}

impl ControlCenterLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<ControlCenterHitTarget> {
        if self.page != ControlCenterPage::Main {
            if self.sub_back_btn.contains(x, y) {
                return Some(ControlCenterHitTarget::SubPageBack);
            }
            if self.sub_power_btn.contains(x, y) {
                return Some(ControlCenterHitTarget::SubPagePowerToggle);
            }
            if let Some(banner) = self.sub_location_banner {
                if banner.contains(x, y) {
                    return Some(ControlCenterHitTarget::SubPageOpenLocationSettings);
                }
            }
            if let Some(btn) = self.sub_password_connect {
                if btn.contains(x, y) {
                    return Some(ControlCenterHitTarget::WifiPasswordConnect);
                }
            }
            if let Some(btn) = self.sub_password_cancel {
                if btn.contains(x, y) {
                    return Some(ControlCenterHitTarget::WifiPasswordCancel);
                }
            }
            for &(idx, rect) in &self.sub_rows {
                if rect.contains(x, y) {
                    return Some(match self.page {
                        ControlCenterPage::Wifi => ControlCenterHitTarget::WifiNetworkRow(idx),
                        ControlCenterPage::Bluetooth => {
                            ControlCenterHitTarget::BluetoothDeviceRow(idx)
                        }
                        ControlCenterPage::Main => unreachable!(),
                    });
                }
            }
            if self.sub_refresh_btn.contains(x, y) {
                return Some(ControlCenterHitTarget::SubPageRefresh);
            }
            if self.sub_win_settings_btn.contains(x, y) {
                return Some(ControlCenterHitTarget::SubPageOpenWindowsSettings);
            }
            return None;
        }

        for &(kind, rect) in &self.toggles {
            if rect.contains(x, y) {
                // For Wi-Fi and Bluetooth: clicking the circular icon badge toggles radio ON/OFF,
                // while clicking the label / chevron area drills down into the picker sub-page.
                if matches!(kind, QuickToggleKind::Wifi | QuickToggleKind::Bluetooth)
                    && x > rect.x + 38.0
                {
                    let sub = if kind == QuickToggleKind::Wifi {
                        ControlCenterPage::Wifi
                    } else {
                        ControlCenterPage::Bluetooth
                    };
                    return Some(ControlCenterHitTarget::OpenSubPage(sub));
                }
                return Some(ControlCenterHitTarget::QuickToggle(kind));
            }
        }
        if self.quick_mute_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::QuickMuteTile);
        }
        if self.quick_settings_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::QuickSettingsTile);
        }
        if self.night_light_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::NightLightTile);
        }
        if self.airplane_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::AirplaneModeTile);
        }
        if self.hotspot_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::HotspotTile);
        }
        if self.brightness_track.contains(x, y) {
            return Some(ControlCenterHitTarget::BrightnessTrack);
        }
        if self.master_mute_btn.contains(x, y) {
            return Some(ControlCenterHitTarget::MasterMuteButton);
        }
        if self.master_track.contains(x, y) {
            return Some(ControlCenterHitTarget::MasterVolumeTrack);
        }
        if let Some(btn) = self.media_prev_btn {
            if btn.contains(x, y) {
                return Some(ControlCenterHitTarget::MediaPrev);
            }
        }
        if let Some(btn) = self.media_play_btn {
            if btn.contains(x, y) {
                return Some(ControlCenterHitTarget::MediaPlayPause);
            }
        }
        if let Some(btn) = self.media_next_btn {
            if btn.contains(x, y) {
                return Some(ControlCenterHitTarget::MediaNext);
            }
        }
        for &(pid, _, mute_btn, track) in &self.app_rows {
            if mute_btn.contains(x, y) {
                return Some(ControlCenterHitTarget::AppMuteButton(pid));
            }
            if track.contains(x, y) {
                return Some(ControlCenterHitTarget::AppVolumeTrack(pid));
            }
        }
        if let Some(tab) = self.audio_tab_output {
            if tab.contains(x, y) {
                return Some(ControlCenterHitTarget::AudioTab(AudioDeviceTab::Output));
            }
        }
        if let Some(tab) = self.audio_tab_input {
            if tab.contains(x, y) {
                return Some(ControlCenterHitTarget::AudioTab(AudioDeviceTab::Input));
            }
        }
        if let Some(btn) = self.mic_mute_btn {
            if btn.contains(x, y) {
                return Some(ControlCenterHitTarget::MicMuteButton);
            }
        }
        for (id, rect) in &self.output_rows {
            if rect.contains(x, y) {
                return Some(match self.audio_tab {
                    AudioDeviceTab::Output => ControlCenterHitTarget::AudioOutput(id.clone()),
                    AudioDeviceTab::Input => ControlCenterHitTarget::AudioInput(id.clone()),
                });
            }
        }
        if let Some(btn) = self.tray_open_btn {
            if btn.contains(x, y) {
                return Some(ControlCenterHitTarget::OpenWindowsTray);
            }
        }
        for &(idx, rect) in &self.tray_cells {
            if rect.contains(x, y) {
                return Some(ControlCenterHitTarget::TrayApp(idx));
            }
        }
        for &(profile, rect) in &self.scenario_pills {
            if rect.contains(x, y) {
                return Some(ControlCenterHitTarget::ScenarioProfile(profile));
            }
        }
        for &(plan, rect) in &self.power_plan_pills {
            if rect.contains(x, y) {
                return Some(ControlCenterHitTarget::PowerPlan(plan));
            }
        }
        None
    }
}

/// Convert a horizontal pointer coordinate into a clamped `0.0..=1.0` slider value.
#[inline]
pub fn slider_value_from_x(track: Rect, x: f32) -> f32 {
    if track.width <= 0.0 {
        return 0.0;
    }
    ((x - track.x) / track.width).clamp(0.0, 1.0)
}

/// State model for the macOS Control Center popup.
#[derive(Debug, Clone)]
pub struct ControlCenterState {
    pub page: ControlCenterPage,
    pub audio_tab: AudioDeviceTab,
    pub wifi_enabled: bool,
    pub wifi_ssid: String,
    pub wifi_networks: Vec<WifiNetworkInfo>,
    pub wifi_scanning: bool,
    pub wifi_needs_location_permission: bool,
    pub wifi_password_ssid: Option<String>,
    pub wifi_password_input: String,
    pub wifi_status_message: Option<String>,
    pub bluetooth_enabled: bool,
    pub bluetooth_devices: Vec<BluetoothDeviceInfo>,
    pub bluetooth_scanning: bool,
    pub caffeine_enabled: bool,
    pub dnd_enabled: bool,
    pub night_light_enabled: bool,
    pub airplane_mode_enabled: bool,
    pub hotspot_enabled: bool,
    pub brightness: f32,
    pub master_volume: f32,
    pub master_muted: bool,
    pub media: ControlCenterMedia,
    pub mic_muted: bool,
    pub mic_level: f32,
    pub power_plan: PowerPlanKind,
    pub scenario_profile: ScenarioProfile,
    pub app_sessions: Vec<AppAudioRow>,
    pub audio_outputs: Vec<AudioOutputDevice>,
    pub audio_inputs: Vec<AudioOutputDevice>,
    pub tray_apps: Vec<crate::tray_apps::TrayAppEntry>,
    pub telemetry: SystemTelemetry,
    pub hovered: Option<ControlCenterHitTarget>,
    pub active_slider: Option<ControlCenterHitTarget>,
    pub scroll_offset: f32,
    pub scroll_target: f32,
    pub page_slide_offset: f32,
    pub page_slide_vel: f32,
}

impl Default for ControlCenterState {
    fn default() -> Self {
        Self {
            page: ControlCenterPage::Main,
            audio_tab: AudioDeviceTab::Output,
            wifi_enabled: true,
            wifi_ssid: "Connected".to_string(),
            wifi_networks: Vec::new(),
            wifi_scanning: false,
            wifi_needs_location_permission: false,
            wifi_password_ssid: None,
            wifi_password_input: String::new(),
            wifi_status_message: None,
            bluetooth_enabled: true,
            bluetooth_devices: Vec::new(),
            bluetooth_scanning: false,
            caffeine_enabled: false,
            dnd_enabled: false,
            night_light_enabled: false,
            airplane_mode_enabled: false,
            hotspot_enabled: false,
            brightness: 0.80,
            master_volume: 0.65,
            master_muted: false,
            media: ControlCenterMedia::default(),
            mic_muted: false,
            mic_level: 0.0,
            power_plan: PowerPlanKind::Balanced,
            scenario_profile: ScenarioProfile::Normal,
            app_sessions: Vec::new(),
            audio_outputs: Vec::new(),
            audio_inputs: Vec::new(),
            tray_apps: Vec::new(),
            telemetry: SystemTelemetry::default(),
            hovered: None,
            active_slider: None,
            scroll_offset: 0.0,
            scroll_target: 0.0,
            page_slide_offset: 0.0,
            page_slide_vel: 0.0,
        }
    }
}

impl ControlCenterState {
    pub fn preferred_size(&self) -> [f32; 2] {
        let layout = self.build_layout();
        [layout.bounds.width, layout.bounds.height]
    }

    /// Logical rect of the 40x40 rounded album art slot in the Mini Media Player card,
    /// shifted by any active horizontal page slide offset. Returns `None` when media is
    /// inactive or a sub-page is open.
    pub fn media_art_rect(&self) -> Option<Rect> {
        let mut r = self.build_layout().media_art_rect?;
        if self.page_slide_offset.abs() > 0.01 {
            r.x += self.page_slide_offset;
        }
        Some(r)
    }

    pub fn is_toggle_active(&self, kind: QuickToggleKind) -> bool {
        match kind {
            QuickToggleKind::Wifi => self.wifi_enabled,
            QuickToggleKind::Bluetooth => self.bluetooth_enabled,
            QuickToggleKind::Caffeine => self.caffeine_enabled,
            QuickToggleKind::Dnd => self.dnd_enabled,
        }
    }

    pub fn toggle_subtitle(&self, kind: QuickToggleKind) -> &str {
        match kind {
            QuickToggleKind::Wifi => {
                if self.wifi_enabled {
                    &self.wifi_ssid
                } else {
                    "Off"
                }
            }
            QuickToggleKind::Bluetooth => {
                if self.bluetooth_enabled {
                    "On"
                } else {
                    "Off"
                }
            }
            QuickToggleKind::Caffeine => {
                if self.caffeine_enabled {
                    "Awake"
                } else {
                    "Off"
                }
            }
            QuickToggleKind::Dnd => {
                if self.dnd_enabled {
                    "Silenced"
                } else {
                    "Off"
                }
            }
        }
    }

    pub fn build_layout(&self) -> ControlCenterLayout {
        let inner_w = CONTROL_CENTER_WIDTH - PANEL_PAD * 2.0;
        let zero = Rect::default();

        if self.page != ControlCenterPage::Main {
            let mut y = PANEL_PAD;
            let sub_header = Rect::new(PANEL_PAD, y, inner_w, SUBPAGE_HEADER_H);
            let sub_back_btn = Rect::new(PANEL_PAD, y + 4.0, 62.0, SUBPAGE_HEADER_H - 8.0);
            let sub_power_btn = Rect::new(
                PANEL_PAD + inner_w - 50.0,
                y + 5.0,
                50.0,
                SUBPAGE_HEADER_H - 10.0,
            );
            y += SUBPAGE_HEADER_H + SECTION_GAP;

            let sub_location_banner =
                if self.page == ControlCenterPage::Wifi && self.wifi_needs_location_permission {
                    let banner = Rect::new(PANEL_PAD, y, inner_w, 30.0);
                    y += 30.0 + SECTION_GAP;
                    Some(banner)
                } else {
                    None
                };

            let (sub_password_card, sub_password_input, sub_password_cancel, sub_password_connect) =
                if self.page == ControlCenterPage::Wifi && self.wifi_password_ssid.is_some() {
                    let card_h = 98.0;
                    let card = Rect::new(PANEL_PAD, y, inner_w, card_h);
                    let input = Rect::new(card.x + 10.0, card.y + 28.0, card.width - 20.0, 28.0);
                    let btn_w = (card.width - 28.0) * 0.5;
                    let cancel = Rect::new(card.x + 10.0, card.y + 64.0, btn_w, 24.0);
                    let connect = Rect::new(card.x + 18.0 + btn_w, card.y + 64.0, btn_w, 24.0);
                    y += card_h + SECTION_GAP;
                    (Some(card), Some(input), Some(cancel), Some(connect))
                } else {
                    (None, None, None, None)
                };

            let item_count = match self.page {
                ControlCenterPage::Wifi => {
                    if self.wifi_enabled {
                        self.wifi_networks.len().min(7)
                    } else {
                        0
                    }
                }
                ControlCenterPage::Bluetooth => {
                    if self.bluetooth_enabled {
                        self.bluetooth_devices.len().min(7)
                    } else {
                        0
                    }
                }
                ControlCenterPage::Main => 0,
            };

            let list_h = if item_count > 0 {
                item_count as f32 * SUBPAGE_ROW_H + 12.0
            } else {
                56.0
            };
            let sub_list_card = Rect::new(PANEL_PAD, y, inner_w, list_h);
            let mut sub_rows = Vec::with_capacity(item_count);
            for i in 0..item_count {
                let ry = y + 6.0 + i as f32 * SUBPAGE_ROW_H;
                sub_rows.push((
                    i,
                    Rect::new(PANEL_PAD + 6.0, ry, inner_w - 12.0, SUBPAGE_ROW_H - 2.0),
                ));
            }
            y += list_h + SECTION_GAP;

            let sub_refresh_btn = Rect::new(PANEL_PAD, y, 88.0, SUBPAGE_FOOTER_H);
            let sub_win_settings_btn =
                Rect::new(PANEL_PAD + 96.0, y, inner_w - 96.0, SUBPAGE_FOOTER_H);
            y += SUBPAGE_FOOTER_H + PANEL_PAD;

            return ControlCenterLayout {
                bounds: Rect::new(0.0, 0.0, CONTROL_CENTER_WIDTH, y),
                page: self.page,
                audio_tab: self.audio_tab,
                connectivity_card: zero,
                toggles: Vec::new(),
                quick_mute_tile: zero,
                quick_settings_tile: zero,
                night_light_tile: zero,
                airplane_tile: zero,
                hotspot_tile: zero,
                brightness_card: zero,
                brightness_track: zero,
                master_card: zero,
                master_mute_btn: zero,
                master_track: zero,
                media_card: None,
                media_art_rect: None,
                media_prev_btn: None,
                media_play_btn: None,
                media_next_btn: None,
                mixer_card: None,
                app_rows: Vec::new(),
                outputs_card: None,
                audio_tab_output: None,
                audio_tab_input: None,
                mic_mute_btn: None,
                mic_level_bar: None,
                output_rows: Vec::new(),
                tray_card: None,
                tray_open_btn: None,
                tray_cells: Vec::new(),
                scenario_card: zero,
                scenario_pills: [
                    (ScenarioProfile::Normal, zero),
                    (ScenarioProfile::Work, zero),
                    (ScenarioProfile::Gaming, zero),
                ],
                power_plan_card: zero,
                power_plan_pills: [
                    (PowerPlanKind::PowerSaver, zero),
                    (PowerPlanKind::Balanced, zero),
                    (PowerPlanKind::Performance, zero),
                ],
                telemetry_strip: zero,
                sub_header,
                sub_back_btn,
                sub_power_btn,
                sub_location_banner,
                sub_list_card,
                sub_rows,
                sub_password_card,
                sub_password_input,
                sub_password_cancel,
                sub_password_connect,
                sub_refresh_btn,
                sub_win_settings_btn,
            };
        }

        let mut y = PANEL_PAD;

        // Asymmetric macOS Sequoia top module grid:
        // Left: 3-row Connectivity card (Wi-Fi, Bluetooth, Focus)
        // Right: Wide Caffeine pill + 2 compact square tiles (Mute, Win Settings)
        let col_gap = 10.0;
        let col_w = (inner_w - col_gap) * 0.5; // 151.0
        let left_h = CONNECTIVITY_ROW_H * 3.0; // 132.0
        let connectivity_card = Rect::new(PANEL_PAD, y, col_w, left_h);

        let mut toggles = Vec::with_capacity(4);
        toggles.push((
            QuickToggleKind::Wifi,
            Rect::new(PANEL_PAD, y, col_w, CONNECTIVITY_ROW_H),
        ));
        toggles.push((
            QuickToggleKind::Bluetooth,
            Rect::new(PANEL_PAD, y + CONNECTIVITY_ROW_H, col_w, CONNECTIVITY_ROW_H),
        ));
        toggles.push((
            QuickToggleKind::Dnd,
            Rect::new(
                PANEL_PAD,
                y + CONNECTIVITY_ROW_H * 2.0,
                col_w,
                CONNECTIVITY_ROW_H,
            ),
        ));

        let right_x = PANEL_PAD + col_w + col_gap;
        let right_top_h = (left_h - col_gap) * 0.5; // 61.0
        toggles.push((
            QuickToggleKind::Caffeine,
            Rect::new(right_x, y, col_w, right_top_h),
        ));

        let mini_y = y + right_top_h + col_gap;
        let mini_w = (col_w - col_gap) * 0.5; // 70.5
        let quick_mute_tile = Rect::new(right_x, mini_y, mini_w, right_top_h);
        let quick_settings_tile = Rect::new(right_x + mini_w + col_gap, mini_y, mini_w, right_top_h);

        y += left_h + SECTION_GAP;

        // Compact 3-pill quick toggles row: Night Light, Airplane, Hotspot
        let pill_gap = 8.0;
        let pill_w = (inner_w - pill_gap * 2.0) / 3.0;
        let night_light_tile = Rect::new(PANEL_PAD, y, pill_w, EXTRA_ROW_HEIGHT);
        let airplane_tile = Rect::new(PANEL_PAD + pill_w + pill_gap, y, pill_w, EXTRA_ROW_HEIGHT);
        let hotspot_tile = Rect::new(
            PANEL_PAD + (pill_w + pill_gap) * 2.0,
            y,
            pill_w,
            EXTRA_ROW_HEIGHT,
        );
        y += EXTRA_ROW_HEIGHT + SECTION_GAP;

        // Display slider card (sleek 6px precision track inside generous 18px hit area)
        let brightness_card = Rect::new(PANEL_PAD, y, inner_w, SLIDER_CARD_HEIGHT);
        let brightness_track = Rect::new(PANEL_PAD + 40.0, y + 28.0, inner_w - 54.0, 18.0);
        y += SLIDER_CARD_HEIGHT + SECTION_GAP;

        // Sound slider card
        let master_card = Rect::new(PANEL_PAD, y, inner_w, SLIDER_CARD_HEIGHT);
        let master_mute_btn = Rect::new(PANEL_PAD + 10.0, y + 25.0, 24.0, 24.0);
        let master_track = Rect::new(PANEL_PAD + 40.0, y + 28.0, inner_w - 54.0, 18.0);
        y += SLIDER_CARD_HEIGHT + SECTION_GAP;

        // Adaptive 58px Mini Media Player card with 40x40 album art slot (only shown when media.active == true)
        let (media_card, media_art_rect, media_prev_btn, media_play_btn, media_next_btn) =
            if self.media.active {
                let card = Rect::new(PANEL_PAD, y, inner_w, MEDIA_CARD_HEIGHT);
                let art_rect = Rect::new(card.x + 8.0, card.y + 6.0, 40.0, 40.0);
                let btn_sz = 24.0;
                let btn_y = card.y + 14.0;
                let next_btn = Rect::new(card.right() - 8.0 - btn_sz, btn_y, btn_sz, btn_sz);
                let play_btn = Rect::new(next_btn.x - 4.0 - btn_sz, btn_y, btn_sz, btn_sz);
                let prev_btn = Rect::new(play_btn.x - 4.0 - btn_sz, btn_y, btn_sz, btn_sz);
                y += MEDIA_CARD_HEIGHT + SECTION_GAP;
                (
                    Some(card),
                    Some(art_rect),
                    Some(prev_btn),
                    Some(play_btn),
                    Some(next_btn),
                )
            } else {
                (None, None, None, None, None)
            };

        // Per-app WASAPI mixer rows (up to 4 visible)
        let mut app_rows = Vec::new();
        let mixer_card = if !self.app_sessions.is_empty() {
            let visible = self.app_sessions.len().min(4);
            let card_h = 26.0 + visible as f32 * APP_ROW_HEIGHT + 8.0;
            let card = Rect::new(PANEL_PAD, y, inner_w, card_h);
            let mut ry = y + 26.0;
            for session in self.app_sessions.iter().take(visible) {
                let row = Rect::new(PANEL_PAD + 10.0, ry, inner_w - 20.0, APP_ROW_HEIGHT - 2.0);
                let mute_btn = Rect::new(row.x, row.y + 5.0, 24.0, 22.0);
                let track = Rect::new(row.x + 124.0, row.y + 10.0, (row.width - 130.0).max(60.0), 12.0);
                app_rows.push((session.pid, row, mute_btn, track));
                ry += APP_ROW_HEIGHT;
            }
            y += card_h + SECTION_GAP;
            Some(card)
        } else {
            None
        };

        // Audio devices card with Output / Input tab switcher (keeps panel compact)
        let mut output_rows = Vec::new();
        let active_devices: &[AudioOutputDevice] = match self.audio_tab {
            AudioDeviceTab::Output => &self.audio_outputs,
            AudioDeviceTab::Input => &self.audio_inputs,
        };
        let (outputs_card, audio_tab_output, audio_tab_input, mic_mute_btn, mic_level_bar) =
            if !self.audio_outputs.is_empty() || !self.audio_inputs.is_empty() {
                let visible = active_devices.len().min(4);
                let rows_total_h: f32 = if visible > 0 {
                    active_devices
                        .iter()
                        .take(visible)
                        .map(|dev| {
                            if dev
                                .detail
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty())
                            {
                                OUTPUT_ROW_DETAIL_HEIGHT
                            } else {
                                OUTPUT_ROW_HEIGHT
                            }
                        })
                        .sum()
                } else {
                    26.0
                };
                let card_h = 30.0 + rows_total_h + 8.0;
                let card = Rect::new(PANEL_PAD, y, inner_w, card_h);
                let tab_out = Rect::new(card.x + 10.0, card.y + 5.0, 62.0, 20.0);
                let tab_in = Rect::new(card.x + 76.0, card.y + 5.0, 56.0, 20.0);
                let (mic_btn, mic_bar) = if self.audio_tab == AudioDeviceTab::Input {
                    let btn = Rect::new(card.x + 140.0, card.y + 5.0, 24.0, 20.0);
                    let bar_x = btn.right() + 6.0;
                    let bar_w = (card.right() - 12.0 - bar_x).max(40.0);
                    let bar = Rect::new(bar_x, card.y + 12.0, bar_w, 6.0);
                    (Some(btn), Some(bar))
                } else {
                    (None, None)
                };
                let mut ry = y + 30.0;
                for dev in active_devices.iter().take(visible) {
                    let row_h = if dev
                        .detail
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                    {
                        OUTPUT_ROW_DETAIL_HEIGHT
                    } else {
                        OUTPUT_ROW_HEIGHT
                    };
                    let row = Rect::new(PANEL_PAD + 8.0, ry, inner_w - 16.0, row_h - 2.0);
                    output_rows.push((dev.id.clone(), row));
                    ry += row_h;
                }
                y += card_h + SECTION_GAP;
                (Some(card), Some(tab_out), Some(tab_in), mic_btn, mic_bar)
            } else {
                (None, None, None, None, None)
            };

        // Compact Windows-style System Tray mini-icon row/grid (up to 18 apps, 9 per row) + Windows ^ button
        let mut tray_cells = Vec::new();
        let (tray_card, tray_open_btn) = {
            let visible = self.tray_apps.len().min(18);
            const COLS: usize = 9;
            let cell_sz = 28.0;
            let gap = 4.5;
            let grid_h = if visible > 0 {
                let rows = visible.div_ceil(COLS);
                rows as f32 * cell_sz + (rows.saturating_sub(1)) as f32 * gap + 10.0
            } else {
                6.0
            };
            let card_h = 26.0 + grid_h;
            let card = Rect::new(PANEL_PAD, y, inner_w, card_h);
            let open_btn = Rect::new(card.right() - 74.0, card.y + 4.0, 64.0, 18.0);
            let start_x = PANEL_PAD + 10.0;
            let start_y = y + 26.0;
            for i in 0..visible {
                let col = i % COLS;
                let row = i / COLS;
                let cx = start_x + col as f32 * (cell_sz + gap);
                let cy = start_y + row as f32 * (cell_sz + gap);
                tray_cells.push((i, Rect::new(cx, cy, cell_sz, cell_sz)));
            }
            y += card_h + SECTION_GAP;
            (Some(card), Some(open_btn))
        };

        // Scenario Profile 3-option segmented pill (Normal / Work / Gaming)
        let scenario_card = Rect::new(PANEL_PAD, y, inner_w, SEGMENT_PILL_HEIGHT);
        let seg_pad = 3.0;
        let seg_gap = 3.0;
        let seg_w = (inner_w - seg_pad * 2.0 - seg_gap * 2.0) / 3.0;
        let seg_h = SEGMENT_PILL_HEIGHT - seg_pad * 2.0;
        let scenario_pills = [
            (
                ScenarioProfile::Normal,
                Rect::new(PANEL_PAD + seg_pad, y + seg_pad, seg_w, seg_h),
            ),
            (
                ScenarioProfile::Work,
                Rect::new(PANEL_PAD + seg_pad + seg_w + seg_gap, y + seg_pad, seg_w, seg_h),
            ),
            (
                ScenarioProfile::Gaming,
                Rect::new(
                    PANEL_PAD + seg_pad + (seg_w + seg_gap) * 2.0,
                    y + seg_pad,
                    seg_w,
                    seg_h,
                ),
            ),
        ];
        y += SEGMENT_PILL_HEIGHT + SECTION_GAP;

        // Power Plan 3-option segmented pill (Power Saver / Balanced / Performance)
        let power_plan_card = Rect::new(PANEL_PAD, y, inner_w, SEGMENT_PILL_HEIGHT);
        let power_plan_pills = [
            (
                PowerPlanKind::PowerSaver,
                Rect::new(PANEL_PAD + seg_pad, y + seg_pad, seg_w, seg_h),
            ),
            (
                PowerPlanKind::Balanced,
                Rect::new(PANEL_PAD + seg_pad + seg_w + seg_gap, y + seg_pad, seg_w, seg_h),
            ),
            (
                PowerPlanKind::Performance,
                Rect::new(
                    PANEL_PAD + seg_pad + (seg_w + seg_gap) * 2.0,
                    y + seg_pad,
                    seg_w,
                    seg_h,
                ),
            ),
        ];
        y += SEGMENT_PILL_HEIGHT + SECTION_GAP;

        // Telemetry strip (Battery / CPU / RAM / Net)
        let telemetry_strip = Rect::new(PANEL_PAD, y, inner_w, TELEMETRY_HEIGHT);
        y += TELEMETRY_HEIGHT + PANEL_PAD;

        ControlCenterLayout {
            bounds: Rect::new(0.0, 0.0, CONTROL_CENTER_WIDTH, y),
            page: self.page,
            audio_tab: self.audio_tab,
            connectivity_card,
            toggles,
            quick_mute_tile,
            quick_settings_tile,
            night_light_tile,
            airplane_tile,
            hotspot_tile,
            brightness_card,
            brightness_track,
            master_card,
            master_mute_btn,
            master_track,
            media_card,
            media_art_rect,
            media_prev_btn,
            media_play_btn,
            media_next_btn,
            mixer_card,
            app_rows,
            outputs_card,
            audio_tab_output,
            audio_tab_input,
            mic_mute_btn,
            mic_level_bar,
            output_rows,
            tray_card,
            tray_open_btn,
            tray_cells,
            scenario_card,
            scenario_pills,
            power_plan_card,
            power_plan_pills,
            telemetry_strip,
            sub_header: zero,
            sub_back_btn: zero,
            sub_power_btn: zero,
            sub_location_banner: None,
            sub_list_card: zero,
            sub_rows: Vec::new(),
            sub_password_card: None,
            sub_password_input: None,
            sub_password_cancel: None,
            sub_password_connect: None,
            sub_refresh_btn: zero,
            sub_win_settings_btn: zero,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let layout = self.build_layout();
        self.hovered = layout.hit_test(x, y);
    }

    /// Begin dragging a slider if `(x, y)` hits a brightness, master volume, or app volume track.
    pub fn begin_slider_drag(&mut self, x: f32, y: f32) -> Option<PopupAction> {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(target @ ControlCenterHitTarget::BrightnessTrack) => {
                self.active_slider = Some(target);
                let val = slider_value_from_x(layout.brightness_track, x);
                self.brightness = val;
                Some(PopupAction::SetBrightness(val))
            }
            Some(target @ ControlCenterHitTarget::MasterVolumeTrack) => {
                self.active_slider = Some(target);
                let val = slider_value_from_x(layout.master_track, x);
                self.master_volume = val;
                self.master_muted = false;
                Some(PopupAction::SetMasterVolume(val))
            }
            Some(target @ ControlCenterHitTarget::AppVolumeTrack(pid)) => {
                self.active_slider = Some(target);
                if let Some(&(_, _, _, track)) = layout.app_rows.iter().find(|r| r.0 == pid) {
                    let val = slider_value_from_x(track, x);
                    if let Some(app) = self.app_sessions.iter_mut().find(|a| a.pid == pid) {
                        app.volume = val;
                        app.muted = false;
                    }
                    Some(PopupAction::SetAppVolume { pid, volume: val })
                } else {
                    None
                }
            }
            _ => {
                self.active_slider = None;
                None
            }
        }
    }

    /// Continue an active slider drag as the cursor moves horizontally.
    pub fn update_slider_drag(&mut self, x: f32) -> Option<PopupAction> {
        let target = self.active_slider.clone()?;
        let layout = self.build_layout();
        match target {
            ControlCenterHitTarget::BrightnessTrack => {
                let val = slider_value_from_x(layout.brightness_track, x);
                self.brightness = val;
                Some(PopupAction::SetBrightness(val))
            }
            ControlCenterHitTarget::MasterVolumeTrack => {
                let val = slider_value_from_x(layout.master_track, x);
                self.master_volume = val;
                self.master_muted = false;
                Some(PopupAction::SetMasterVolume(val))
            }
            ControlCenterHitTarget::AppVolumeTrack(pid) => {
                let &(_, _, _, track) = layout.app_rows.iter().find(|r| r.0 == pid)?;
                let val = slider_value_from_x(track, x);
                if let Some(app) = self.app_sessions.iter_mut().find(|a| a.pid == pid) {
                    app.volume = val;
                    app.muted = false;
                }
                Some(PopupAction::SetAppVolume { pid, volume: val })
            }
            _ => None,
        }
    }

    /// End any active slider drag; returns `true` if a slider was being dragged.
    pub fn end_slider_drag(&mut self) -> bool {
        self.active_slider.take().is_some()
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        self.scroll_target = (self.scroll_target - delta_y * 36.0).max(0.0);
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

    /// Advance horizontal spring slide animation when switching between Main, Wi-Fi, and Bluetooth sub-pages.
    /// Returns `true` while still animating toward `0.0`.
    pub fn step_slide(&mut self, dt: f32) -> bool {
        if self.page_slide_offset.abs() < 0.35 && self.page_slide_vel.abs() < 1.0 {
            let changed = self.page_slide_offset != 0.0 || self.page_slide_vel != 0.0;
            self.page_slide_offset = 0.0;
            self.page_slide_vel = 0.0;
            return changed;
        }
        let dt = dt.clamp(0.001, 0.05);
        // Snappy critically-damped spring (k=340, c=36.8)
        let k = 340.0_f32;
        let c = 36.8_f32;
        let acc = -k * self.page_slide_offset - c * self.page_slide_vel;
        self.page_slide_vel += acc * dt;
        self.page_slide_offset += self.page_slide_vel * dt;
        if self.page_slide_offset.abs() < 0.35 && self.page_slide_vel.abs() < 1.0 {
            self.page_slide_offset = 0.0;
            self.page_slide_vel = 0.0;
        }
        true
    }

    /// Hit-test a popup-local point against the System Tray mini-icon grid (for right-click menus).
    pub fn hit_test_tray_app(&self, x: f32, y: f32) -> Option<&crate::tray_apps::TrayAppEntry> {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(ControlCenterHitTarget::TrayApp(idx)) => self.tray_apps.get(idx),
            _ => None,
        }
    }

    pub fn handle_key(&mut self, key: PopupKey) -> PopupAction {
        if self.page == ControlCenterPage::Wifi {
            if let Some(ssid) = self.wifi_password_ssid.clone() {
                match key {
                    PopupKey::Escape => {
                        self.wifi_password_ssid = None;
                        self.wifi_password_input.clear();
                        return PopupAction::None;
                    }
                    PopupKey::Backspace => {
                        self.wifi_password_input.pop();
                        return PopupAction::None;
                    }
                    PopupKey::Enter => {
                        if !self.wifi_password_input.is_empty() {
                            let pw = std::mem::take(&mut self.wifi_password_input);
                            self.wifi_password_ssid = None;
                            self.wifi_status_message = Some(format!("Connecting to {ssid}..."));
                            return PopupAction::ConnectWifi {
                                ssid,
                                password: Some(pw),
                            };
                        }
                        return PopupAction::None;
                    }
                    PopupKey::Char(ch) if !ch.is_control() => {
                        if self.wifi_password_input.chars().count() < 63 {
                            self.wifi_password_input.push(ch);
                        }
                        return PopupAction::None;
                    }
                    _ => return PopupAction::None,
                }
            }
        }

        if key == PopupKey::Escape {
            if self.page != ControlCenterPage::Main {
                self.page = ControlCenterPage::Main;
                self.page_slide_offset = -CONTROL_CENTER_WIDTH;
                self.page_slide_vel = 0.0;
                self.wifi_password_ssid = None;
                self.wifi_password_input.clear();
                self.hovered = None;
                PopupAction::None
            } else {
                PopupAction::ClosePopup
            }
        } else {
            PopupAction::None
        }
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(ControlCenterHitTarget::SubPageBack) => {
                self.page = ControlCenterPage::Main;
                self.page_slide_offset = -CONTROL_CENTER_WIDTH;
                self.page_slide_vel = 0.0;
                self.wifi_password_ssid = None;
                self.wifi_password_input.clear();
                self.hovered = None;
                PopupAction::None
            }
            Some(ControlCenterHitTarget::SubPagePowerToggle) => match self.page {
                ControlCenterPage::Wifi => {
                    self.wifi_enabled = !self.wifi_enabled;
                    self.wifi_password_ssid = None;
                    self.wifi_password_input.clear();
                    PopupAction::ToggleWifi(self.wifi_enabled)
                }
                ControlCenterPage::Bluetooth => {
                    self.bluetooth_enabled = !self.bluetooth_enabled;
                    PopupAction::ToggleBluetooth(self.bluetooth_enabled)
                }
                ControlCenterPage::Main => PopupAction::None,
            },
            Some(ControlCenterHitTarget::SubPageRefresh) => match self.page {
                ControlCenterPage::Wifi => {
                    self.wifi_scanning = true;
                    PopupAction::RefreshWifiNetworks
                }
                ControlCenterPage::Bluetooth => {
                    self.bluetooth_scanning = true;
                    PopupAction::RefreshBluetoothDevices
                }
                ControlCenterPage::Main => PopupAction::None,
            },
            Some(ControlCenterHitTarget::SubPageOpenWindowsSettings) => match self.page {
                ControlCenterPage::Wifi => {
                    PopupAction::OpenWindowsSettings("ms-settings:network-wifi".to_string())
                }
                ControlCenterPage::Bluetooth => {
                    PopupAction::OpenWindowsSettings("ms-settings:bluetooth".to_string())
                }
                ControlCenterPage::Main => {
                    PopupAction::OpenWindowsSettings("ms-settings:".to_string())
                }
            },
            Some(ControlCenterHitTarget::SubPageOpenLocationSettings) => {
                PopupAction::OpenWindowsSettings("ms-settings:privacy-location".to_string())
            }
            Some(ControlCenterHitTarget::WifiNetworkRow(idx)) => {
                if let Some(net) = self.wifi_networks.get(idx).cloned() {
                    if net.connected {
                        self.wifi_status_message = Some(format!("Disconnecting {}...", net.ssid));
                        PopupAction::DisconnectWifi
                    } else if net.saved || !net.secured {
                        self.wifi_password_ssid = None;
                        self.wifi_password_input.clear();
                        self.wifi_status_message = Some(format!("Connecting to {}...", net.ssid));
                        PopupAction::ConnectWifi {
                            ssid: net.ssid,
                            password: None,
                        }
                    } else {
                        self.wifi_password_ssid = Some(net.ssid);
                        self.wifi_password_input.clear();
                        self.wifi_status_message = None;
                        PopupAction::None
                    }
                } else {
                    PopupAction::None
                }
            }
            Some(ControlCenterHitTarget::WifiPasswordCancel) => {
                self.wifi_password_ssid = None;
                self.wifi_password_input.clear();
                PopupAction::None
            }
            Some(ControlCenterHitTarget::WifiPasswordConnect) => {
                if let Some(ssid) = self.wifi_password_ssid.take() {
                    let pw = std::mem::take(&mut self.wifi_password_input);
                    if !pw.is_empty() {
                        self.wifi_status_message = Some(format!("Connecting to {ssid}..."));
                        return PopupAction::ConnectWifi {
                            ssid,
                            password: Some(pw),
                        };
                    }
                }
                PopupAction::None
            }
            Some(ControlCenterHitTarget::BluetoothDeviceRow(idx)) => {
                if let Some(dev) = self.bluetooth_devices.get_mut(idx) {
                    let next_connect = !dev.connected;
                    dev.connected = next_connect;
                    PopupAction::ToggleBluetoothDevice {
                        id: dev.id.clone(),
                        connect: next_connect,
                    }
                } else {
                    PopupAction::None
                }
            }
            Some(ControlCenterHitTarget::OpenSubPage(sub)) => {
                self.page = sub;
                self.page_slide_offset = CONTROL_CENTER_WIDTH;
                self.page_slide_vel = 0.0;
                self.hovered = None;
                self.scroll_offset = 0.0;
                self.scroll_target = 0.0;
                match sub {
                    ControlCenterPage::Wifi => {
                        self.wifi_scanning = true;
                        PopupAction::RefreshWifiNetworks
                    }
                    ControlCenterPage::Bluetooth => {
                        self.bluetooth_scanning = true;
                        PopupAction::RefreshBluetoothDevices
                    }
                    ControlCenterPage::Main => PopupAction::None,
                }
            }
            Some(ControlCenterHitTarget::QuickToggle(kind)) => match kind {
                QuickToggleKind::Wifi => {
                    self.wifi_enabled = !self.wifi_enabled;
                    PopupAction::ToggleWifi(self.wifi_enabled)
                }
                QuickToggleKind::Bluetooth => {
                    self.bluetooth_enabled = !self.bluetooth_enabled;
                    PopupAction::ToggleBluetooth(self.bluetooth_enabled)
                }
                QuickToggleKind::Caffeine => {
                    self.caffeine_enabled = !self.caffeine_enabled;
                    PopupAction::ToggleCaffeine(self.caffeine_enabled)
                }
                QuickToggleKind::Dnd => {
                    self.dnd_enabled = !self.dnd_enabled;
                    PopupAction::ToggleDnd(self.dnd_enabled)
                }
            },
            Some(ControlCenterHitTarget::QuickMuteTile) => {
                self.master_muted = !self.master_muted;
                PopupAction::ToggleMasterMute
            }
            Some(ControlCenterHitTarget::QuickSettingsTile) => {
                PopupAction::OpenWindowsSettings("ms-settings:".to_string())
            }
            Some(ControlCenterHitTarget::NightLightTile) => {
                self.night_light_enabled = !self.night_light_enabled;
                PopupAction::ToggleNightLight(self.night_light_enabled)
            }
            Some(ControlCenterHitTarget::AirplaneModeTile) => {
                self.airplane_mode_enabled = !self.airplane_mode_enabled;
                if self.airplane_mode_enabled {
                    self.wifi_enabled = false;
                    self.bluetooth_enabled = false;
                }
                PopupAction::ToggleAirplaneMode(self.airplane_mode_enabled)
            }
            Some(ControlCenterHitTarget::HotspotTile) => {
                self.hotspot_enabled = !self.hotspot_enabled;
                PopupAction::ToggleHotspot(self.hotspot_enabled)
            }
            Some(ControlCenterHitTarget::BrightnessTrack) => {
                let val = slider_value_from_x(layout.brightness_track, x);
                self.brightness = val;
                PopupAction::SetBrightness(val)
            }
            Some(ControlCenterHitTarget::MasterMuteButton) => {
                self.master_muted = !self.master_muted;
                PopupAction::ToggleMasterMute
            }
            Some(ControlCenterHitTarget::MasterVolumeTrack) => {
                let val = slider_value_from_x(layout.master_track, x);
                self.master_volume = val;
                self.master_muted = false;
                PopupAction::SetMasterVolume(val)
            }
            Some(ControlCenterHitTarget::MediaPrev) => {
                PopupAction::MediaControl(MediaControlCmd::Previous)
            }
            Some(ControlCenterHitTarget::MediaPlayPause) => {
                self.media.playing = !self.media.playing;
                PopupAction::MediaControl(MediaControlCmd::PlayPause)
            }
            Some(ControlCenterHitTarget::MediaNext) => {
                PopupAction::MediaControl(MediaControlCmd::Next)
            }
            Some(ControlCenterHitTarget::MicMuteButton) => {
                self.mic_muted = !self.mic_muted;
                if self.mic_muted {
                    self.mic_level = 0.0;
                }
                PopupAction::ToggleMicMute
            }
            Some(ControlCenterHitTarget::ScenarioProfile(profile)) => {
                self.scenario_profile = profile;
                PopupAction::SetScenarioProfile(profile)
            }
            Some(ControlCenterHitTarget::PowerPlan(plan)) => {
                self.power_plan = plan;
                PopupAction::SetPowerPlan(plan)
            }
            Some(ControlCenterHitTarget::AppMuteButton(pid)) => {
                if let Some(app) = self.app_sessions.iter_mut().find(|a| a.pid == pid) {
                    app.muted = !app.muted;
                }
                PopupAction::ToggleAppMute(pid)
            }
            Some(ControlCenterHitTarget::AppVolumeTrack(pid)) => {
                if let Some(&(_, _, _, track)) = layout.app_rows.iter().find(|r| r.0 == pid) {
                    let val = slider_value_from_x(track, x);
                    if let Some(app) = self.app_sessions.iter_mut().find(|a| a.pid == pid) {
                        app.volume = val;
                        app.muted = false;
                    }
                    PopupAction::SetAppVolume { pid, volume: val }
                } else {
                    PopupAction::None
                }
            }
            Some(ControlCenterHitTarget::AudioTab(tab)) => {
                self.audio_tab = tab;
                PopupAction::None
            }
            Some(ControlCenterHitTarget::AudioOutput(id)) => {
                for dev in &mut self.audio_outputs {
                    dev.is_default = dev.id == id;
                }
                PopupAction::SelectAudioOutput(id)
            }
            Some(ControlCenterHitTarget::AudioInput(id)) => {
                for dev in &mut self.audio_inputs {
                    dev.is_default = dev.id == id;
                }
                PopupAction::SelectAudioInput(id)
            }
            Some(ControlCenterHitTarget::OpenWindowsTray) => PopupAction::OpenWindowsTray,
            Some(ControlCenterHitTarget::TrayApp(idx)) => {
                if let Some(app) = self.tray_apps.get(idx) {
                    PopupAction::ActivateTrayApp {
                        pid: app.pid,
                        exe_path: app.exe_path.clone(),
                        tray_hwnd: app.tray_hwnd,
                        uid: app.uid,
                        callback_msg: app.callback_msg,
                        version: app.version,
                    }
                } else {
                    PopupAction::None
                }
            }
            None => PopupAction::None,
        }
    }

    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let mut dl = PopupDrawList::new(layout.bounds.width, layout.bounds.height);

        dl.push_bordered(
            layout.bounds,
            theme.surface_bg,
            theme.border_color,
            1.0,
            theme.corner_radius,
        );

        if self.page != ControlCenterPage::Main {
            self.draw_sub_page(&mut dl, &layout, theme);
            apply_horizontal_slide(&mut dl, self.page_slide_offset);
            return dl;
        }

        // Left unified Connectivity module card (Wi-Fi, Bluetooth, Focus) with subtle row hairlines
        dl.push_solid(layout.connectivity_card, theme.card_bg, theme.card_radius);
        for row_idx in 1..=2 {
            let sep_y = layout.connectivity_card.y + row_idx as f32 * CONNECTIVITY_ROW_H;
            dl.push_solid(
                Rect::new(
                    layout.connectivity_card.x + 42.0,
                    sep_y,
                    layout.connectivity_card.width - 52.0,
                    1.0,
                ),
                theme.fill(0.06),
                0.0,
            );
        }

        for &(kind, rect) in &layout.toggles {
            let active = self.is_toggle_active(kind);
            let hovered = self.hovered == Some(ControlCenterHitTarget::QuickToggle(kind));
            let active_accent = match kind {
                QuickToggleKind::Wifi | QuickToggleKind::Bluetooth => theme.accent,
                QuickToggleKind::Dnd => [0.37, 0.36, 0.90, 1.0],
                QuickToggleKind::Caffeine => [1.0, 0.62, 0.04, 1.0],
            };
            if kind == QuickToggleKind::Caffeine {
                let bg = if active {
                    [active_accent[0], active_accent[1], active_accent[2], 0.22]
                } else if hovered {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                };
                dl.push_solid(rect, bg, theme.card_radius);
            } else if hovered {
                dl.push_solid(rect.inset(4.0, 3.0), theme.card_hover_bg, 8.0);
            }

            let badge_color = if active {
                active_accent
            } else {
                theme.fill(0.14)
            };
            let badge_cx = rect.x + 22.0;
            let badge_cy = rect.center_y();
            dl.push_circle(badge_cx, badge_cy, 13.0, badge_color);
            let sf_kind = match kind {
                QuickToggleKind::Wifi => SfIconKind::Wifi,
                QuickToggleKind::Bluetooth => SfIconKind::Bluetooth,
                QuickToggleKind::Caffeine => SfIconKind::Clock,
                QuickToggleKind::Dnd => SfIconKind::Bell,
            };
            let glyph_color = if active {
                on_color(active_accent)
            } else {
                theme.text_secondary
            };
            dl.push_icon(
                Rect::new(badge_cx - 7.0, badge_cy - 7.0, 14.0, 14.0),
                sf_kind,
                glyph_color,
            );

            let title_y = if kind == QuickToggleKind::Caffeine {
                rect.y + 13.0
            } else {
                rect.y + 6.0
            };
            let sub_y = title_y + 17.0;
            let has_chevron = matches!(kind, QuickToggleKind::Wifi | QuickToggleKind::Bluetooth);
            let text_w = if has_chevron {
                rect.width - 62.0
            } else {
                rect.width - 48.0
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 42.0, title_y, text_w, 17.0),
                kind.title(),
                type_scale::LABEL,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 42.0, sub_y, text_w, 15.0),
                self.toggle_subtitle(kind),
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::Regular,
            ));
            if has_chevron {
                let chev_hov = self.hovered
                    == Some(ControlCenterHitTarget::OpenSubPage(if kind == QuickToggleKind::Wifi {
                        ControlCenterPage::Wifi
                    } else {
                        ControlCenterPage::Bluetooth
                    }));
                dl.push_text(TextDrawItem::new(
                    Rect::new(rect.right() - 18.0, rect.y, 14.0, rect.height),
                    "\u{203A}",
                    type_scale::TITLE,
                    if chev_hov {
                        theme.text_primary
                    } else {
                        theme.text_muted
                    },
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
            }
        }

        // Right-bottom 2 compact square macOS quick tiles (Mute + Settings)
        let mute_hov = self.hovered == Some(ControlCenterHitTarget::QuickMuteTile);
        dl.push_solid(
            layout.quick_mute_tile,
            if self.master_muted {
                theme.danger_soft
            } else if mute_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            theme.card_radius,
        );
        dl.push_icon(
            Rect::new(
                layout.quick_mute_tile.center_x() - 9.0,
                layout.quick_mute_tile.y + 12.0,
                18.0,
                18.0,
            ),
            if self.master_muted {
                SfIconKind::VolumeMuted
            } else {
                SfIconKind::VolumeHigh
            },
            if self.master_muted {
                theme.danger
            } else {
                theme.text_primary
            },
        );
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.quick_mute_tile.x + 4.0,
                layout.quick_mute_tile.y + 36.0,
                layout.quick_mute_tile.width - 8.0,
                16.0,
            ),
            if self.master_muted { "Muted" } else { "Mute" },
            type_scale::CAPTION,
            theme.text_secondary,
            TextAlign::Center,
            TextWeight::Medium,
        ));

        let set_hov = self.hovered == Some(ControlCenterHitTarget::QuickSettingsTile);
        dl.push_solid(
            layout.quick_settings_tile,
            if set_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            theme.card_radius,
        );
        dl.push_icon(
            Rect::new(
                layout.quick_settings_tile.center_x() - 9.0,
                layout.quick_settings_tile.y + 12.0,
                18.0,
                18.0,
            ),
            SfIconKind::Settings,
            theme.text_primary,
        );
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.quick_settings_tile.x + 4.0,
                layout.quick_settings_tile.y + 36.0,
                layout.quick_settings_tile.width - 8.0,
                16.0,
            ),
            "Win Set",
            type_scale::CAPTION,
            theme.text_secondary,
            TextAlign::Center,
            TextWeight::Medium,
        ));

        // Compact 3-pill quick toggles row: Night Light, Airplane, Hotspot (with SF icons)
        let extra_pills: [(&str, Rect, bool, ControlCenterHitTarget, SfIconKind, [f32; 4], [f32; 4]); 3] = [
            (
                "Night",
                layout.night_light_tile,
                self.night_light_enabled,
                ControlCenterHitTarget::NightLightTile,
                SfIconKind::PrayerMoon,
                [1.0, 0.62, 0.04, 0.28],
                theme.warning,
            ),
            (
                "Airplane",
                layout.airplane_tile,
                self.airplane_mode_enabled,
                ControlCenterHitTarget::AirplaneModeTile,
                SfIconKind::Airplane,
                [1.0, 0.45, 0.15, 0.28],
                theme.hue([1.0, 0.56, 0.25, 1.0]),
            ),
            (
                "Hotspot",
                layout.hotspot_tile,
                self.hotspot_enabled,
                ControlCenterHitTarget::HotspotTile,
                SfIconKind::Hotspot,
                [0.19, 0.82, 0.35, 0.26],
                theme.success,
            ),
        ];
        for (label, rect, active, target, icon_kind, active_bg, active_icon) in extra_pills {
            let hov = self.hovered.as_ref() == Some(&target);
            let bg = if active {
                active_bg
            } else if hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            };
            dl.push_solid(rect, bg, 10.0);
            dl.push_icon(
                Rect::new(rect.x + 9.0, rect.center_y() - 7.0, 14.0, 14.0),
                icon_kind,
                if active {
                    active_icon
                } else {
                    theme.text_secondary
                },
            );
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 25.0, rect.y, rect.width - 31.0, rect.height),
                label,
                type_scale::CAPTION,
                if active {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
                TextAlign::Center,
                if active {
                    TextWeight::SemiBold
                } else {
                    TextWeight::Medium
                },
            ));
        }

        // Display slider card (authentic macOS Sequoia white-capsule slider)
        dl.push_solid(layout.brightness_card, theme.card_bg, theme.card_radius);
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.brightness_card.x + 14.0,
                layout.brightness_card.y + 6.0,
                160.0,
                16.0,
            ),
            "Display",
            type_scale::BODY,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.brightness_card.right() - 54.0,
                layout.brightness_card.y + 6.0,
                40.0,
                16.0,
            ),
            format!("{}%", (self.brightness * 100.0).round() as u32),
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Right,
            TextWeight::Regular,
        ));
        dl.push_icon(
            Rect::new(
                layout.brightness_card.x + 14.0,
                layout.brightness_card.y + 29.0,
                16.0,
                16.0,
            ),
            SfIconKind::Brightness,
            theme.text_primary,
        );
        draw_slider(
            &mut dl,
            theme,
            layout.brightness_track,
            self.brightness,
        );

        // Sound slider card (matching Display icon & macOS Sequoia white-capsule slider)
        dl.push_solid(layout.master_card, theme.card_bg, theme.card_radius);
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.master_card.x + 14.0,
                layout.master_card.y + 6.0,
                160.0,
                16.0,
            ),
            "Sound",
            type_scale::BODY,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.master_card.right() - 60.0,
                layout.master_card.y + 6.0,
                46.0,
                16.0,
            ),
            if self.master_muted {
                "Muted".to_string()
            } else {
                format!("{}%", (self.master_volume * 100.0).round() as u32)
            },
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Right,
            TextWeight::Regular,
        ));
        if self.master_muted {
            dl.push_solid(layout.master_mute_btn, theme.danger_soft, 8.0);
        }
        dl.push_icon(
            Rect::new(
                layout.master_mute_btn.center_x() - 8.0,
                layout.master_mute_btn.center_y() - 8.0,
                16.0,
                16.0,
            ),
            if self.master_muted {
                SfIconKind::VolumeMuted
            } else {
                SfIconKind::VolumeHigh
            },
            if self.master_muted {
                theme.danger
            } else {
                theme.text_primary
            },
        );
        let eff_vol = if self.master_muted {
            0.0
        } else {
            self.master_volume
        };
        draw_slider(
            &mut dl,
            theme,
            layout.master_track,
            eff_vol,
        );

        // Adaptive Mini Media Player card with 40x40 rounded album art slot (rendered ONLY when media.active == true)
        if let (Some(card), Some(art_rect), Some(prev_btn), Some(play_btn), Some(next_btn)) = (
            layout.media_card,
            layout.media_art_rect,
            layout.media_prev_btn,
            layout.media_play_btn,
            layout.media_next_btn,
        ) {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            // Subtle frosted album art placeholder (runtime composites live cover art over art_rect)
            dl.push_bordered(
                art_rect,
                theme.fill(0.08),
                theme.fill(0.14),
                1.0,
                8.0,
            );
            dl.push_icon(
                Rect::new(art_rect.center_x() - 9.0, art_rect.center_y() - 9.0, 18.0, 18.0),
                SfIconKind::MediaMusic,
                theme.accent,
            );

            let text_x = art_rect.right() + 8.0;
            let text_w = (prev_btn.x - 8.0 - text_x).max(60.0);
            let title = if self.media.title.trim().is_empty() {
                "Now Playing"
            } else {
                self.media.title.as_str()
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(text_x, card.y + 9.0, text_w, 17.0),
                title,
                type_scale::BODY,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            let artist = if self.media.artist.trim().is_empty() {
                if self.media.playing { "Playing" } else { "Paused" }
            } else {
                self.media.artist.as_str()
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(text_x, card.y + 27.0, text_w, 15.0),
                artist,
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::Regular,
            ));

            let media_btns = [
                (prev_btn, SfIconKind::MediaPrev, ControlCenterHitTarget::MediaPrev),
                (
                    play_btn,
                    if self.media.playing {
                        SfIconKind::MediaPause
                    } else {
                        SfIconKind::MediaPlay
                    },
                    ControlCenterHitTarget::MediaPlayPause,
                ),
                (next_btn, SfIconKind::MediaNext, ControlCenterHitTarget::MediaNext),
            ];
            for (btn, icon_kind, target) in media_btns {
                let hov = self.hovered.as_ref() == Some(&target);
                dl.push_solid(
                    btn,
                    if hov {
                        theme.card_hover_bg
                    } else {
                        theme.fill(0.07)
                    },
                    7.0,
                );
                dl.push_icon(
                    Rect::new(btn.center_x() - 6.5, btn.center_y() - 6.5, 13.0, 13.0),
                    icon_kind,
                    theme.text_primary,
                );
            }

            // Bottom progress track (3px capsule)
            let prog_rect = Rect::new(card.x + 8.0, card.bottom() - 7.0, card.width - 16.0, 3.0);
            dl.push_solid(prog_rect, theme.fill(0.14), 1.5);
            let p = self.media.progress.clamp(0.0, 1.0);
            if p > 0.005 {
                dl.push_solid(
                    Rect::new(prog_rect.x, prog_rect.y, (prog_rect.width * p).max(3.0), 3.0),
                    theme.accent,
                    1.5,
                );
            }
        }

        // Per-app WASAPI mixer card (borderless tonal surface)
        if let Some(card) = layout.mixer_card {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            dl.push_text(TextDrawItem::new(
                Rect::new(card.x + 12.0, card.y + 6.0, card.width - 24.0, 16.0),
                "App Mixer",
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            for &(pid, row, mute_btn, track) in &layout.app_rows {
                if let Some(app) = self.app_sessions.iter().find(|a| a.pid == pid) {
                    if app.muted {
                        dl.push_solid(mute_btn, theme.danger_soft, 6.0);
                    }
                    let icon_rect = Rect::new(
                        mute_btn.center_x() - 9.0,
                        mute_btn.center_y() - 9.0,
                        18.0,
                        18.0,
                    );
                    if let Some(exe_path) = app.exe_path.as_deref().filter(|p| !p.is_empty()) {
                        dl.push_app_icon(icon_rect, app.name.clone(), exe_path.to_string(), 4.0);
                    } else {
                        dl.push_icon(
                            mute_btn.inset(4.0, 3.0),
                            if app.muted {
                                SfIconKind::VolumeMuted
                            } else {
                                SfIconKind::VolumeHigh
                            },
                            if app.muted {
                                theme.danger
                            } else {
                                theme.text_primary
                            },
                        );
                    }
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 28.0, row.y + 6.0, 92.0, 18.0),
                        app.name.clone(),
                        type_scale::BODY,
                        if app.muted {
                            theme.text_muted
                        } else {
                            theme.text_primary
                        },
                        TextAlign::Left,
                        TextWeight::Medium,
                    ));
                    draw_slider(
                        &mut dl,
                        theme,
                        track,
                        if app.muted { 0.0 } else { app.volume },
                    );
                }
            }
        }

        // Audio devices card with Output / Input tab switcher
        if let Some(card) = layout.outputs_card {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            if let Some(tab_out) = layout.audio_tab_output {
                let is_sel = self.audio_tab == AudioDeviceTab::Output;
                let hov = self.hovered == Some(ControlCenterHitTarget::AudioTab(AudioDeviceTab::Output));
                if is_sel || hov {
                    dl.push_solid(
                        tab_out,
                        if is_sel {
                            theme.accent_soft
                        } else {
                            theme.card_hover_bg
                        },
                        8.0,
                    );
                }
                dl.push_text(TextDrawItem::new(
                    tab_out,
                    "Output",
                    type_scale::CAPTION,
                    if is_sel {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    },
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
            }
            if let Some(tab_in) = layout.audio_tab_input {
                let is_sel = self.audio_tab == AudioDeviceTab::Input;
                let hov = self.hovered == Some(ControlCenterHitTarget::AudioTab(AudioDeviceTab::Input));
                if is_sel || hov {
                    dl.push_solid(
                        tab_in,
                        if is_sel {
                            theme.accent_soft
                        } else {
                            theme.card_hover_bg
                        },
                        8.0,
                    );
                }
                dl.push_text(TextDrawItem::new(
                    tab_in,
                    "Input",
                    type_scale::CAPTION,
                    if is_sel {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    },
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
            }

            // Mic Mute button + live input level meter in Audio card header when on Input tab
            if let Some(mic_btn) = layout.mic_mute_btn {
                let hov = self.hovered == Some(ControlCenterHitTarget::MicMuteButton);
                dl.push_solid(
                    mic_btn,
                    if self.mic_muted {
                        theme.danger_soft
                    } else if hov {
                        theme.card_hover_bg
                    } else {
                        theme.fill(0.08)
                    },
                    7.0,
                );
                dl.push_icon(
                    Rect::new(mic_btn.center_x() - 6.5, mic_btn.center_y() - 6.5, 13.0, 13.0),
                    if self.mic_muted {
                        SfIconKind::MicMuted
                    } else {
                        SfIconKind::Mic
                    },
                    if self.mic_muted {
                        theme.danger
                    } else {
                        theme.text_primary
                    },
                );
            }
            if let Some(bar) = layout.mic_level_bar {
                dl.push_solid(bar, theme.fill(0.14), 3.0);
                let lvl = if self.mic_muted {
                    0.0
                } else {
                    self.mic_level.clamp(0.0, 1.0)
                };
                if lvl > 0.01 {
                    let fill_col = if lvl > 0.82 {
                        theme.danger
                    } else if lvl > 0.55 {
                        theme.warning
                    } else {
                        theme.success
                    };
                    dl.push_solid(
                        Rect::new(bar.x, bar.y, (bar.width * lvl).max(6.0), bar.height),
                        fill_col,
                        3.0,
                    );
                }
            }

            let active_devices: &[AudioOutputDevice] = match self.audio_tab {
                AudioDeviceTab::Output => &self.audio_outputs,
                AudioDeviceTab::Input => &self.audio_inputs,
            };
            if active_devices.is_empty() {
                dl.push_text(TextDrawItem::new(
                    Rect::new(card.x + 12.0, card.y + 32.0, card.width - 24.0, 20.0),
                    if self.audio_tab == AudioDeviceTab::Input {
                        "No active microphones"
                    } else {
                        "No active audio outputs"
                    },
                    type_scale::CAPTION,
                    theme.text_muted,
                    TextAlign::Left,
                    TextWeight::Regular,
                ));
            }
            for (id, row) in &layout.output_rows {
                if let Some(dev) = active_devices.iter().find(|d| &d.id == id) {
                    let hovered = match self.audio_tab {
                        AudioDeviceTab::Output => {
                            self.hovered.as_ref()
                                == Some(&ControlCenterHitTarget::AudioOutput(id.clone()))
                        }
                        AudioDeviceTab::Input => {
                            self.hovered.as_ref()
                                == Some(&ControlCenterHitTarget::AudioInput(id.clone()))
                        }
                    };
                    if dev.is_default || hovered {
                        dl.push_solid(
                            *row,
                            if dev.is_default {
                                theme.accent_soft
                            } else {
                                theme.card_hover_bg
                            },
                            8.0,
                        );
                    }
                    let dev_icon = if self.audio_tab == AudioDeviceTab::Input {
                        if self.mic_muted && dev.is_default {
                            SfIconKind::MicMuted
                        } else {
                            SfIconKind::Mic
                        }
                    } else {
                        output_device_icon(&dev.name, dev.detail.as_deref())
                    };
                    let icon_col = if dev.is_default {
                        theme.accent
                    } else {
                        theme.text_secondary
                    };
                    dl.push_icon(
                        Rect::new(row.x + 8.0, row.center_y() - 7.5, 15.0, 15.0),
                        dev_icon,
                        icon_col,
                    );
                    let detail_text = dev.detail.as_deref().map(str::trim).filter(|s| !s.is_empty());
                    if let Some(detail) = detail_text {
                        dl.push_text(TextDrawItem::new(
                            Rect::new(row.x + 29.0, row.y + 2.0, (row.width - 46.0).max(60.0), 17.0),
                            dev.name.clone(),
                            type_scale::BODY,
                            theme.text_primary,
                            TextAlign::Left,
                            if dev.is_default {
                                TextWeight::SemiBold
                            } else {
                                TextWeight::Regular
                            },
                        ));
                        dl.push_text(TextDrawItem::new(
                            Rect::new(row.x + 29.0, row.y + 19.0, (row.width - 46.0).max(60.0), 14.0),
                            detail,
                            type_scale::CAPTION,
                            theme.text_muted,
                            TextAlign::Left,
                            TextWeight::Regular,
                        ));
                    } else {
                        dl.push_text(TextDrawItem::new(
                            Rect::new(row.x + 29.0, row.y, (row.width - 46.0).max(60.0), row.height),
                            dev.name.clone(),
                            type_scale::BODY,
                            theme.text_primary,
                            TextAlign::Left,
                            if dev.is_default {
                                TextWeight::SemiBold
                            } else {
                                TextWeight::Regular
                            },
                        ));
                    }
                    if dev.is_default {
                        dl.push_circle(row.right() - 10.0, row.center_y(), 3.2, theme.accent);
                    }
                }
            }
        }

        // Compact Windows-style System Tray mini-icons card
        if let Some(card) = layout.tray_card {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            let hovered_tray_name = match self.hovered {
                Some(ControlCenterHitTarget::TrayApp(idx)) => {
                    self.tray_apps.get(idx).map(|a| a.name.as_str())
                }
                _ => None,
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(card.x + 12.0, card.y + 5.0, card.width - 92.0, 16.0),
                hovered_tray_name.unwrap_or("System Tray"),
                type_scale::CAPTION,
                if hovered_tray_name.is_some() {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            if let Some(btn) = layout.tray_open_btn {
                let hov_btn = self.hovered == Some(ControlCenterHitTarget::OpenWindowsTray);
                dl.push_solid(
                    btn,
                    if hov_btn {
                        theme.card_hover_bg
                    } else {
                        theme.fill(0.08)
                    },
                    9.0,
                );
                dl.push_text(TextDrawItem::new(
                    btn,
                    "Windows ^",
                    type_scale::CAPTION,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
            }
            for &(idx, rect) in &layout.tray_cells {
                if let Some(app) = self.tray_apps.get(idx) {
                    let hov = self.hovered == Some(ControlCenterHitTarget::TrayApp(idx));
                    dl.push_solid(
                        rect,
                        if hov {
                            theme.card_hover_bg
                        } else {
                            theme.fill(0.05)
                        },
                        7.0,
                    );
                    let icon_rect = rect.inset(4.0, 4.0);
                    if !app.exe_path.is_empty() {
                        dl.push_app_icon(
                            icon_rect,
                            format!("tray:{}", app.id),
                            app.exe_path.clone(),
                            4.0,
                        );
                    } else {
                        dl.push_icon(icon_rect, SfIconKind::Settings, theme.text_secondary);
                    }
                }
            }
        }

        // Scenario Profile 3-option segmented pill (Normal / Work / Gaming)
        dl.push_solid(layout.scenario_card, theme.card_bg, 10.0);
        for &(profile, rect) in &layout.scenario_pills {
            let active = self.scenario_profile == profile;
            let hov = self.hovered == Some(ControlCenterHitTarget::ScenarioProfile(profile));
            if active || hov {
                let bg = if active {
                    match profile {
                        ScenarioProfile::Normal => theme.accent_soft,
                        ScenarioProfile::Work => [0.37, 0.36, 0.90, 0.30],
                        ScenarioProfile::Gaming => [0.19, 0.82, 0.35, 0.28],
                    }
                } else {
                    theme.card_hover_bg
                };
                dl.push_solid(rect, bg, 8.0);
            }
            dl.push_text(TextDrawItem::new(
                rect,
                profile.label(),
                type_scale::CAPTION,
                if active {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
                TextAlign::Center,
                if active {
                    TextWeight::SemiBold
                } else {
                    TextWeight::Medium
                },
            ));
        }

        // Power Plan 3-option segmented pill (Power Saver / Balanced / Performance)
        dl.push_solid(layout.power_plan_card, theme.card_bg, 10.0);
        for &(plan, rect) in &layout.power_plan_pills {
            let active = self.power_plan == plan;
            let hov = self.hovered == Some(ControlCenterHitTarget::PowerPlan(plan));
            if active || hov {
                let bg = if active {
                    match plan {
                        PowerPlanKind::PowerSaver => [0.19, 0.82, 0.35, 0.28],
                        PowerPlanKind::Balanced => theme.accent_soft,
                        PowerPlanKind::Performance => [1.0, 0.56, 0.14, 0.30],
                    }
                } else {
                    theme.card_hover_bg
                };
                dl.push_solid(rect, bg, 8.0);
            }
            dl.push_text(TextDrawItem::new(
                rect,
                plan.full_label(),
                type_scale::CAPTION,
                if active {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
                TextAlign::Center,
                if active {
                    TextWeight::SemiBold
                } else {
                    TextWeight::Medium
                },
            ));
        }

        // Telemetry strip (Battery / CPU / RAM / Net) — borderless tonal surface
        dl.push_solid(layout.telemetry_strip, theme.card_bg, theme.card_radius);
        let t = self.telemetry;
        let bat_label = match t.battery_percent {
            Some(pct) if t.on_ac_power => format!("BAT {pct}%+"),
            Some(pct) => format!("BAT {pct}%"),
            None => "AC".to_string(),
        };
        let stats = [
            bat_label,
            format!("CPU {:.0}%", t.cpu_percent),
            format!("RAM {:.1}/{:.0}G", t.ram_used_gb, t.ram_total_gb),
            format!("NET {:.1}M", t.net_down_mbps),
        ];
        let col_w = layout.telemetry_strip.width / 4.0;
        for (i, label) in stats.into_iter().enumerate() {
            dl.push_text(TextDrawItem::new(
                Rect::new(
                    layout.telemetry_strip.x + i as f32 * col_w,
                    layout.telemetry_strip.y,
                    col_w,
                    layout.telemetry_strip.height,
                ),
                label,
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
        }

        // Unified floating hover tooltips for compact tiles
        self.draw_hover_tooltip(&mut dl, &layout, theme);
        apply_horizontal_slide(&mut dl, self.page_slide_offset);

        dl
    }

    fn draw_hover_tooltip(
        &self,
        dl: &mut PopupDrawList,
        layout: &ControlCenterLayout,
        theme: &PopupTheme,
    ) {
        let Some(ref target) = self.hovered else {
            return;
        };
        let (anchor, text): (Rect, &str) = match target {
            ControlCenterHitTarget::QuickMuteTile => (
                layout.quick_mute_tile,
                if self.master_muted {
                    "Unmute Sound"
                } else {
                    "Mute Sound"
                },
            ),
            ControlCenterHitTarget::QuickSettingsTile => {
                (layout.quick_settings_tile, "Windows Settings")
            }
            ControlCenterHitTarget::NightLightTile => (layout.night_light_tile, "Night Light"),
            ControlCenterHitTarget::AirplaneModeTile => (layout.airplane_tile, "Airplane Mode"),
            ControlCenterHitTarget::HotspotTile => (layout.hotspot_tile, "Mobile Hotspot"),
            ControlCenterHitTarget::MicMuteButton => {
                let Some(btn) = layout.mic_mute_btn else {
                    return;
                };
                (
                    btn,
                    if self.mic_muted {
                        "Unmute Microphone"
                    } else {
                        "Mute Microphone"
                    },
                )
            }
            _ => return,
        };

        let tip_w = (text.len() as f32 * 6.4 + 16.0).clamp(72.0, CONTROL_CENTER_WIDTH - 16.0);
        let tip_h = 22.0;
        let tip_x = (anchor.center_x() - tip_w * 0.5)
            .clamp(8.0, (CONTROL_CENTER_WIDTH - 8.0 - tip_w).max(8.0));
        let tip_y = if anchor.y >= tip_h + 10.0 {
            anchor.y - tip_h - 6.0
        } else {
            anchor.bottom() + 6.0
        };
        let tip_rect = Rect::new(tip_x, tip_y, tip_w, tip_h);
        dl.push_overlay_bordered(
            tip_rect,
            theme.overlay_bg,
            theme.border_color,
            1.0,
            7.0,
        );
        dl.push_overlay_text(TextDrawItem::new(
            tip_rect,
            text,
            type_scale::CAPTION,
            theme.text_primary,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    }

    fn draw_sub_page(
        &self,
        dl: &mut PopupDrawList,
        layout: &ControlCenterLayout,
        theme: &PopupTheme,
    ) {
        let is_wifi = self.page == ControlCenterPage::Wifi;
        let power_on = if is_wifi {
            self.wifi_enabled
        } else {
            self.bluetooth_enabled
        };

        // Header: Back button, Title, Power toggle pill
        let back_hov = self.hovered == Some(ControlCenterHitTarget::SubPageBack);
        dl.push_solid(
            layout.sub_back_btn,
            if back_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            9.0,
        );
        dl.push_text(TextDrawItem::new(
            layout.sub_back_btn,
            "\u{2039} Back",
            type_scale::BODY,
            theme.text_primary,
            TextAlign::Center,
            TextWeight::Medium,
        ));

        dl.push_text(TextDrawItem::new(
            layout.sub_header,
            if is_wifi { "Wi-Fi" } else { "Bluetooth" },
            type_scale::LABEL,
            theme.text_primary,
            TextAlign::Center,
            TextWeight::SemiBold,
        ));

        let pwr_hov = self.hovered == Some(ControlCenterHitTarget::SubPagePowerToggle);
        dl.push_solid(
            layout.sub_power_btn,
            if power_on {
                with_alpha(theme.accent, 0.85)
            } else if pwr_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            13.0,
        );
        dl.push_text(TextDrawItem::new(
            layout.sub_power_btn,
            if power_on { "ON" } else { "OFF" },
            type_scale::CAPTION,
            if power_on {
                on_color(theme.accent)
            } else {
                theme.text_secondary
            },
            TextAlign::Center,
            TextWeight::SemiBold,
        ));

        // Windows 11 24H2 Location permission notice banner (clickable -> ms-settings:privacy-location)
        if let Some(banner) = layout.sub_location_banner {
            let hov = self.hovered == Some(ControlCenterHitTarget::SubPageOpenLocationSettings);
            dl.push_solid(
                banner,
                if hov {
                    [1.0, 0.62, 0.04, 0.32]
                } else {
                    [1.0, 0.62, 0.04, 0.20]
                },
                10.0,
            );
            dl.push_text(TextDrawItem::new(
                Rect::new(banner.x + 10.0, banner.y, banner.width - 20.0, banner.height),
                "Enable Windows Location for nearby scan \u{203A}",
                type_scale::CAPTION,
                theme.hue([1.0, 0.86, 0.56, 1.0]),
                TextAlign::Center,
                TextWeight::Medium,
            ));
        }

        // Optional inline Wi-Fi password card
        if let (Some(card), Some(input), Some(cancel), Some(connect), Some(ssid)) = (
            layout.sub_password_card,
            layout.sub_password_input,
            layout.sub_password_cancel,
            layout.sub_password_connect,
            self.wifi_password_ssid.as_deref(),
        ) {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            dl.push_text(TextDrawItem::new(
                Rect::new(card.x + 10.0, card.y + 6.0, card.width - 20.0, 18.0),
                format!("Password for {ssid}"),
                type_scale::BODY,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            dl.push_bordered(
                input,
                theme.input_bg,
                with_alpha(theme.accent, 0.65),
                1.0,
                8.0,
            );
            let masked = if self.wifi_password_input.is_empty() {
                "Type Wi-Fi password...".to_string()
            } else {
                format!(
                    "{}|",
                    "\u{2022}".repeat(self.wifi_password_input.chars().count())
                )
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(input.x + 8.0, input.y, input.width - 16.0, input.height),
                masked,
                type_scale::BODY,
                if self.wifi_password_input.is_empty() {
                    theme.text_muted
                } else {
                    theme.text_primary
                },
                TextAlign::Left,
                TextWeight::Regular,
            ));

            let cancel_hov = self.hovered == Some(ControlCenterHitTarget::WifiPasswordCancel);
            dl.push_solid(
                cancel,
                if cancel_hov {
                    theme.card_hover_bg
                } else {
                    theme.fill(0.08)
                },
                8.0,
            );
            dl.push_text(TextDrawItem::new(
                cancel,
                "Cancel",
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::Medium,
            ));

            let can_connect = !self.wifi_password_input.is_empty();
            dl.push_solid(
                connect,
                if can_connect {
                    with_alpha(theme.accent, 0.88)
                } else {
                    theme.fill(0.06)
                },
                8.0,
            );
            dl.push_text(TextDrawItem::new(
                connect,
                "Connect",
                type_scale::CAPTION,
                if can_connect {
                    on_color(theme.accent)
                } else {
                    theme.text_muted
                },
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
        }

        // List card
        dl.push_solid(layout.sub_list_card, theme.card_bg, theme.card_radius);
        if layout.sub_rows.is_empty() {
            let empty_msg = if is_wifi {
                if !self.wifi_enabled {
                    "Wi-Fi is turned off"
                } else if self.wifi_scanning {
                    "Scanning Wi-Fi networks..."
                } else {
                    "No Wi-Fi networks found"
                }
            } else if !self.bluetooth_enabled {
                "Bluetooth is turned off"
            } else if self.bluetooth_scanning {
                "Scanning Bluetooth devices..."
            } else {
                "No paired Bluetooth devices found"
            };
            dl.push_text(TextDrawItem::new(
                layout.sub_list_card,
                empty_msg,
                type_scale::BODY,
                theme.text_muted,
                TextAlign::Center,
                TextWeight::Regular,
            ));
        } else if is_wifi {
            for &(idx, row) in &layout.sub_rows {
                if let Some(net) = self.wifi_networks.get(idx) {
                    let hov = self.hovered == Some(ControlCenterHitTarget::WifiNetworkRow(idx));
                    if net.connected || hov {
                        dl.push_solid(
                            row,
                            if net.connected {
                                theme.accent_soft
                            } else {
                                theme.card_hover_bg
                            },
                            8.0,
                        );
                    }
                    dl.push_icon(
                        Rect::new(row.x + 8.0, row.center_y() - 7.5, 15.0, 15.0),
                        wifi_signal_icon(net.signal_percent, net.connected),
                        if net.connected {
                            theme.accent
                        } else {
                            theme.text_secondary
                        },
                    );
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 30.0, row.y + 3.0, row.width - 102.0, 16.0),
                        net.ssid.clone(),
                        type_scale::BODY,
                        theme.text_primary,
                        TextAlign::Left,
                        if net.connected {
                            TextWeight::SemiBold
                        } else {
                            TextWeight::Regular
                        },
                    ));
                    let sub = if net.connected {
                        if net.signal_percent > 0 {
                            format!("Connected · {}%", net.signal_percent)
                        } else {
                            "Connected".to_string()
                        }
                    } else if net.saved {
                        if net.signal_percent > 0 {
                            format!("Saved · {}%", net.signal_percent)
                        } else {
                            "Saved Wi-Fi".to_string()
                        }
                    } else if net.secured {
                        format!("Secured · {}%", net.signal_percent)
                    } else {
                        format!("Open · {}%", net.signal_percent)
                    };
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 30.0, row.y + 19.0, row.width - 102.0, 14.0),
                        sub,
                        type_scale::CAPTION,
                        theme.text_muted,
                        TextAlign::Left,
                        TextWeight::Regular,
                    ));
                    let badge_text = if net.connected {
                        "Disconnect"
                    } else if net.saved || !net.secured {
                        "Connect"
                    } else {
                        "Key"
                    };
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.right() - 70.0, row.y, 64.0, row.height),
                        badge_text,
                        type_scale::CAPTION,
                        if net.connected {
                            theme.accent
                        } else {
                            theme.text_secondary
                        },
                        TextAlign::Right,
                        TextWeight::Medium,
                    ));
                }
            }
        } else {
            for &(idx, row) in &layout.sub_rows {
                if let Some(dev) = self.bluetooth_devices.get(idx) {
                    let hov = self.hovered == Some(ControlCenterHitTarget::BluetoothDeviceRow(idx));
                    if dev.connected || hov {
                        dl.push_solid(
                            row,
                            if dev.connected {
                                theme.accent_soft
                            } else {
                                theme.card_hover_bg
                            },
                            8.0,
                        );
                    }
                    let icon = if dev.device_type == "Audio" {
                        SfIconKind::Headphones
                    } else {
                        SfIconKind::Bluetooth
                    };
                    dl.push_icon(
                        Rect::new(row.x + 8.0, row.center_y() - 7.5, 15.0, 15.0),
                        icon,
                        if dev.connected {
                            theme.accent
                        } else {
                            theme.text_secondary
                        },
                    );
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 30.0, row.y + 3.0, row.width - 102.0, 16.0),
                        dev.name.clone(),
                        type_scale::BODY,
                        theme.text_primary,
                        TextAlign::Left,
                        if dev.connected {
                            TextWeight::SemiBold
                        } else {
                            TextWeight::Regular
                        },
                    ));
                    let sub = match (dev.connected, dev.battery_percent) {
                        (true, Some(pct)) => format!("Connected · {} · {pct}%", dev.device_type),
                        (true, None) => format!("Connected · {}", dev.device_type),
                        (false, Some(pct)) => format!("Paired · {} · {pct}%", dev.device_type),
                        (false, None) => format!("Paired · {}", dev.device_type),
                    };
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 30.0, row.y + 19.0, row.width - 102.0, 14.0),
                        sub,
                        type_scale::CAPTION,
                        theme.text_muted,
                        TextAlign::Left,
                        TextWeight::Regular,
                    ));
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.right() - 70.0, row.y, 64.0, row.height),
                        if dev.connected { "Disconnect" } else { "Connect" },
                        type_scale::CAPTION,
                        if dev.connected {
                            theme.accent
                        } else {
                            theme.text_secondary
                        },
                        TextAlign::Right,
                        TextWeight::Medium,
                    ));
                }
            }
        }

        // Footer: Refresh + Windows Settings
        let ref_hov = self.hovered == Some(ControlCenterHitTarget::SubPageRefresh);
        dl.push_solid(
            layout.sub_refresh_btn,
            if ref_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            10.0,
        );
        dl.push_text(TextDrawItem::new(
            layout.sub_refresh_btn,
            if (is_wifi && self.wifi_scanning) || (!is_wifi && self.bluetooth_scanning) {
                "Scanning..."
            } else {
                "Refresh"
            },
            type_scale::CAPTION,
            theme.text_primary,
            TextAlign::Center,
            TextWeight::Medium,
        ));

        let win_hov = self.hovered == Some(ControlCenterHitTarget::SubPageOpenWindowsSettings);
        dl.push_solid(
            layout.sub_win_settings_btn,
            if win_hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            10.0,
        );
        dl.push_text(TextDrawItem::new(
            layout.sub_win_settings_btn,
            if is_wifi {
                "Windows Wi-Fi Settings \u{203A}"
            } else {
                "Windows Bluetooth Settings \u{203A}"
            },
            type_scale::CAPTION,
            theme.text_primary,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    }
}

fn wifi_signal_icon(signal_percent: u8, connected: bool) -> SfIconKind {
    if signal_percent == 0 {
        if connected {
            SfIconKind::Wifi
        } else {
            SfIconKind::WifiMedium
        }
    } else if signal_percent <= 33 {
        SfIconKind::WifiLow
    } else if signal_percent <= 66 {
        SfIconKind::WifiMedium
    } else {
        SfIconKind::Wifi
    }
}

fn apply_horizontal_slide(dl: &mut PopupDrawList, offset_x: f32) {
    if offset_x.abs() < 0.01 {
        return;
    }
    // Keep index 0 (the outer frosted glass shell) stationary while sliding inner content.
    for quad in dl.quads.iter_mut().skip(1) {
        quad.pos[0] += offset_x;
    }
    for text in &mut dl.texts {
        text.rect.x += offset_x;
    }
    for icon in &mut dl.icons {
        icon.rect.x += offset_x;
    }
    for app_icon in &mut dl.app_icons {
        app_icon.rect.x += offset_x;
    }
}

fn output_device_icon(name: &str, detail: Option<&str>) -> SfIconKind {
    let mut lower = name.to_ascii_lowercase();
    if let Some(d) = detail {
        lower.push(' ');
        lower.push_str(&d.to_ascii_lowercase());
    }
    if lower.contains("may")
        || lower.contains("headset")
        || lower.contains("headphone")
        || lower.contains("stereo")
        || lower.contains("bluetooth")
        || lower.contains("hands-free")
        || lower.contains("buds")
        || lower.contains("airpod")
        || lower.contains("earbud")
        || lower.contains("earphone")
        || lower.contains("tws")
        || lower.contains("wh-")
        || lower.contains("wf-")
        || lower.contains("sony")
        || lower.contains("jbl")
        || lower.contains("bose")
        || lower.contains("razer")
        || lower.contains("hyperx")
        || lower.contains("arctis")
        || lower.contains("logitech")
        || lower.contains("usb audio")
    {
        SfIconKind::Headphones
    } else if lower.contains("hdmi")
        || lower.contains("display")
        || lower.contains("monitor")
        || lower.contains("nvidia")
        || lower.contains("amd high")
        || lower.contains("tv")
    {
        SfIconKind::Monitor
    } else {
        SfIconKind::VolumeHigh
    }
}

fn draw_slider(dl: &mut PopupDrawList, theme: &PopupTheme, track: Rect, value: f32) {
    let v = value.clamp(0.0, 1.0);
    // Sleek 6px precision track centered inside the generous drag hit rect + 14px circular thumb
    let bar_h = 6.0_f32.min(track.height);
    let bar_r = bar_h * 0.5;
    let bar_y = track.center_y() - bar_h * 0.5;
    let bar_rect = Rect::new(track.x, bar_y, track.width, bar_h);
    dl.push_solid(bar_rect, theme.fill(0.16), bar_r);
    let fill_w = (track.width * v).max(bar_h);
    if v > 0.002 {
        dl.push_solid(
            Rect::new(track.x, bar_y, fill_w.min(track.width), bar_h),
            theme.text_primary,
            bar_r,
        );
    }
    let knob_r = 7.0;
    let knob_x = (track.x + track.width * v).clamp(track.x + knob_r, track.right() - knob_r);
    dl.push_circle(knob_x, track.center_y(), knob_r, theme.text_primary);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_center_layout_is_336px_wide_and_toggles_work() {
        let mut cc = ControlCenterState::default();
        cc.app_sessions.push(AppAudioRow {
            pid: 4242,
            name: "Spotify".to_string(),
            exe_path: None,
            volume: 0.5,
            muted: false,
        });
        cc.audio_outputs.push(AudioOutputDevice {
            id: "dev-1".to_string(),
            name: "AirPods Pro".to_string(),
            detail: Some("Bluetooth · Stereo".to_string()),
            is_default: false,
        });

        let layout = cc.build_layout();
        assert_eq!(layout.bounds.width, 336.0);
        assert_eq!(layout.toggles.len(), 4);

        // Toggle Caffeine
        let caffeine_rect = layout
            .toggles
            .iter()
            .find(|(k, _)| *k == QuickToggleKind::Caffeine)
            .unwrap()
            .1;
        assert_eq!(
            cc.handle_click(caffeine_rect.center_x(), caffeine_rect.center_y()),
            PopupAction::ToggleCaffeine(true)
        );
        assert!(cc.caffeine_enabled);

        // Brightness slider midpoint -> ~0.5
        let b_action = cc.handle_click(
            layout.brightness_track.center_x(),
            layout.brightness_track.center_y(),
        );
        assert!(matches!(b_action, PopupAction::SetBrightness(v) if (v - 0.5).abs() < 0.01));

        // Per-app volume slider
        let app_track = layout.app_rows[0].3;
        let app_action = cc.handle_click(app_track.x + app_track.width * 0.25, app_track.center_y());
        assert!(
            matches!(app_action, PopupAction::SetAppVolume { pid: 4242, volume } if (volume - 0.25).abs() < 0.02)
        );

        // Audio output selection
        let out_rect = layout.output_rows[0].1;
        assert_eq!(
            cc.handle_click(out_rect.center_x(), out_rect.center_y()),
            PopupAction::SelectAudioOutput("dev-1".to_string())
        );
        assert!(cc.audio_outputs[0].is_default);

        // Live slider drag updates brightness smoothly
        let drag_start = cc.begin_slider_drag(
            layout.brightness_track.x + layout.brightness_track.width * 0.2,
            layout.brightness_track.center_y(),
        );
        assert!(matches!(drag_start, Some(PopupAction::SetBrightness(v)) if (v - 0.2).abs() < 0.02));
        let drag_move = cc.update_slider_drag(
            layout.brightness_track.x + layout.brightness_track.width * 0.85,
        );
        assert!(matches!(drag_move, Some(PopupAction::SetBrightness(v)) if (v - 0.85).abs() < 0.02));
        assert!(cc.end_slider_drag());
        assert!(!cc.end_slider_drag());

        // Draw list emits crisp SF icons for asymmetric toggles, Mute/Settings tiles, Night/Airplane/Hotspot pills, Display, Sound, app mute, and Output device
        let dl = cc.build_draw_list(&PopupTheme::default());
        assert_eq!(dl.icons.len(), 13);
        assert!(dl.texts.iter().any(|t| t.text == "Bluetooth · Stereo"));
    }

    #[test]
    fn output_device_icon_generously_detects_headsets_and_scroll_has_inertia() {
        assert_eq!(
            output_device_icon("Headphones (May)", Some("May · Stereo")),
            SfIconKind::Headphones
        );
        assert_eq!(
            output_device_icon("WH-1000XM5", None),
            SfIconKind::Headphones
        );
        assert_eq!(
            output_device_icon("HyperX Cloud III", Some("USB Audio")),
            SfIconKind::Headphones
        );
        assert_eq!(
            output_device_icon("LG ULTRAGEAR (NVIDIA High Definition Audio)", None),
            SfIconKind::Monitor
        );
        assert_eq!(
            output_device_icon("Speakers (Realtek(R) Audio)", Some("Realtek(R) Audio")),
            SfIconKind::VolumeHigh
        );

        let mut cc = ControlCenterState::default();
        cc.handle_scroll(-2.0);
        assert!(cc.scroll_target > 0.0);
        assert_eq!(cc.scroll_offset, 0.0);
        assert!(cc.step_scroll(0.016));
        assert!(cc.scroll_offset > 0.0 && cc.scroll_offset < cc.scroll_target);
        for _ in 0..80 {
            if !cc.step_scroll(0.016) {
                break;
            }
        }
        assert!((cc.scroll_offset - cc.scroll_target).abs() < 0.01);
    }

    #[test]
    fn control_center_subpages_wifi_password_audio_tabs_and_windows_settings_work() {
        let mut cc = ControlCenterState::default();
        cc.audio_outputs.push(AudioOutputDevice {
            id: "out-1".to_string(),
            name: "Speakers".to_string(),
            detail: None,
            is_default: true,
        });
        cc.audio_inputs.push(AudioOutputDevice {
            id: "mic-1".to_string(),
            name: "Blue Yeti".to_string(),
            detail: Some("USB Mic".to_string()),
            is_default: false,
        });
        cc.wifi_networks.push(WifiNetworkInfo {
            ssid: "NewCafe5G".to_string(),
            signal_percent: 82,
            secured: true,
            connected: false,
            saved: false,
        });

        let main = cc.build_layout();
        // Settings tile opens Windows Settings
        assert_eq!(
            cc.handle_click(
                main.quick_settings_tile.center_x(),
                main.quick_settings_tile.center_y()
            ),
            PopupAction::OpenWindowsSettings("ms-settings:".to_string())
        );

        // Quick extra toggles: Night Light, Airplane, Hotspot
        assert_eq!(
            cc.handle_click(main.night_light_tile.center_x(), main.night_light_tile.center_y()),
            PopupAction::ToggleNightLight(true)
        );
        assert_eq!(
            cc.handle_click(main.hotspot_tile.center_x(), main.hotspot_tile.center_y()),
            PopupAction::ToggleHotspot(true)
        );

        // Switch Audio card to Input tab and pick microphone
        let tab_in = main.audio_tab_input.unwrap();
        assert_eq!(
            cc.handle_click(tab_in.center_x(), tab_in.center_y()),
            PopupAction::None
        );
        assert_eq!(cc.audio_tab, AudioDeviceTab::Input);
        let input_layout = cc.build_layout();
        let mic_row = input_layout.output_rows[0].1;
        assert_eq!(
            cc.handle_click(mic_row.center_x(), mic_row.center_y()),
            PopupAction::SelectAudioInput("mic-1".to_string())
        );

        // Click right side of Wi-Fi row -> drills down into Wi-Fi sub-page
        let wifi_row = main
            .toggles
            .iter()
            .find(|(k, _)| *k == QuickToggleKind::Wifi)
            .unwrap()
            .1;
        assert_eq!(
            cc.handle_click(wifi_row.right() - 12.0, wifi_row.center_y()),
            PopupAction::RefreshWifiNetworks
        );
        assert_eq!(cc.page, ControlCenterPage::Wifi);

        // Click unsaved secured Wi-Fi network -> opens inline password prompt
        let sub_layout = cc.build_layout();
        let net_rect = sub_layout.sub_rows[0].1;
        assert_eq!(
            cc.handle_click(net_rect.center_x(), net_rect.center_y()),
            PopupAction::None
        );
        assert_eq!(cc.wifi_password_ssid.as_deref(), Some("NewCafe5G"));

        // Type password + Enter -> ConnectWifi with password
        for ch in "secret123".chars() {
            assert_eq!(cc.handle_key(PopupKey::Char(ch)), PopupAction::None);
        }
        assert_eq!(
            cc.handle_key(PopupKey::Enter),
            PopupAction::ConnectWifi {
                ssid: "NewCafe5G".to_string(),
                password: Some("secret123".to_string()),
            }
        );

        // Escape on sub-page returns to Main instead of closing popup
        assert_eq!(cc.handle_key(PopupKey::Escape), PopupAction::None);
        assert_eq!(cc.page, ControlCenterPage::Main);
    }

    #[test]
    fn control_center_slide_tooltips_media_mic_power_plan_scenario_and_bt_battery() {
        let mut cc = ControlCenterState::default();
        cc.audio_inputs.push(AudioOutputDevice {
            id: "mic-1".to_string(),
            name: "Studio Mic".to_string(),
            detail: None,
            is_default: true,
        });
        cc.mic_level = 0.65;
        cc.bluetooth_devices.push(BluetoothDeviceInfo {
            id: "bt-1".to_string(),
            name: "AirPods Pro".to_string(),
            connected: true,
            paired: true,
            device_type: "Audio".to_string(),
            battery_percent: Some(82),
        });
        cc.wifi_networks.push(WifiNetworkInfo {
            ssid: "WeakNet".to_string(),
            signal_percent: 24,
            secured: true,
            connected: false,
            saved: true,
        });
        cc.wifi_networks.push(WifiNetworkInfo {
            ssid: "MidNet".to_string(),
            signal_percent: 55,
            secured: true,
            connected: false,
            saved: true,
        });

        // Media card hidden when inactive
        let layout_no_media = cc.build_layout();
        assert!(layout_no_media.media_card.is_none());
        assert!(cc.media_art_rect().is_none());

        // Media card visible (58px with 40x40 album art slot) when active & buttons emit MediaControl
        cc.media = ControlCenterMedia {
            active: true,
            title: "Midnight City".to_string(),
            artist: "M83".to_string(),
            playing: true,
            progress: 0.42,
        };
        let layout = cc.build_layout();
        let media_card = layout.media_card.expect("media card visible");
        assert_eq!(media_card.height, 58.0);
        let art_rect = cc.media_art_rect().expect("40x40 album art slot");
        assert_eq!(art_rect.width, 40.0);
        assert_eq!(art_rect.height, 40.0);
        assert_eq!(layout.media_art_rect, Some(art_rect));
        let prev = layout.media_prev_btn.unwrap();
        let play = layout.media_play_btn.unwrap();
        let next = layout.media_next_btn.unwrap();
        assert_eq!(
            cc.handle_click(prev.center_x(), prev.center_y()),
            PopupAction::MediaControl(MediaControlCmd::Previous)
        );
        assert_eq!(
            cc.handle_click(play.center_x(), play.center_y()),
            PopupAction::MediaControl(MediaControlCmd::PlayPause)
        );
        assert!(!cc.media.playing);
        assert_eq!(
            cc.handle_click(next.center_x(), next.center_y()),
            PopupAction::MediaControl(MediaControlCmd::Next)
        );

        // Hover tooltip on compact tile emits overlay_quads + overlay_texts
        cc.handle_pointer_move(
            layout.night_light_tile.center_x(),
            layout.night_light_tile.center_y(),
        );
        let dl_tip = cc.build_draw_list(&PopupTheme::default());
        assert!(!dl_tip.overlay_quads.is_empty());
        assert!(dl_tip.overlay_texts.iter().any(|t| t.text == "Night Light"));

        // Mic mute button & level bar on Input tab
        let tab_in = layout.audio_tab_input.unwrap();
        cc.handle_click(tab_in.center_x(), tab_in.center_y());
        let in_layout = cc.build_layout();
        let mic_btn = in_layout.mic_mute_btn.expect("mic mute button on Input tab");
        assert!(in_layout.mic_level_bar.is_some());
        assert_eq!(
            cc.handle_click(mic_btn.center_x(), mic_btn.center_y()),
            PopupAction::ToggleMicMute
        );
        assert!(cc.mic_muted);

        // Scenario Profile & Power Plan 3-option pills
        let gaming_rect = in_layout.scenario_pills[2].1;
        assert_eq!(
            cc.handle_click(gaming_rect.center_x(), gaming_rect.center_y()),
            PopupAction::SetScenarioProfile(ScenarioProfile::Gaming)
        );
        assert_eq!(cc.scenario_profile, ScenarioProfile::Gaming);
        assert_eq!(ScenarioProfile::from_str_lossy("gaming"), ScenarioProfile::Gaming);

        let perf_rect = in_layout.power_plan_pills[2].1;
        assert_eq!(
            cc.handle_click(perf_rect.center_x(), perf_rect.center_y()),
            PopupAction::SetPowerPlan(PowerPlanKind::Performance)
        );
        assert_eq!(cc.power_plan, PowerPlanKind::Performance);

        // Slide animation on sub-page transition + BT battery % + Wi-Fi 3-bar icons
        let bt_row = in_layout
            .toggles
            .iter()
            .find(|(k, _)| *k == QuickToggleKind::Bluetooth)
            .unwrap()
            .1;
        assert_eq!(
            cc.handle_click(bt_row.right() - 10.0, bt_row.center_y()),
            PopupAction::RefreshBluetoothDevices
        );
        assert_eq!(cc.page, ControlCenterPage::Bluetooth);
        assert_eq!(cc.page_slide_offset, CONTROL_CENTER_WIDTH);
        let dl_bt = cc.build_draw_list(&PopupTheme::default());
        assert!(dl_bt.texts.iter().any(|t| t.text.contains("82%")));
        assert!(cc.step_slide(0.016));
        assert!(cc.page_slide_offset < CONTROL_CENTER_WIDTH);
        for _ in 0..120 {
            if !cc.step_slide(0.016) {
                break;
            }
        }
        assert_eq!(cc.page_slide_offset, 0.0);

        // Wi-Fi 3-level signal icon mapping
        assert_eq!(wifi_signal_icon(24, false), SfIconKind::WifiLow);
        assert_eq!(wifi_signal_icon(55, false), SfIconKind::WifiMedium);
        assert_eq!(wifi_signal_icon(88, false), SfIconKind::Wifi);
    }
}
