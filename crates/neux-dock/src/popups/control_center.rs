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

use crate::sf_icons::SfIconKind;

use super::{
    PopupAction, PopupDrawList, PopupTheme, Rect, TextAlign, TextDrawItem, TextWeight,
};

pub const CONTROL_CENTER_WIDTH: f32 = 336.0;
const PANEL_PAD: f32 = 12.0;
const SECTION_GAP: f32 = 10.0;
const CONNECTIVITY_ROW_H: f32 = 44.0;
const SLIDER_CARD_HEIGHT: f32 = 56.0;
const APP_ROW_HEIGHT: f32 = 32.0;
const OUTPUT_ROW_HEIGHT: f32 = 28.0;
const OUTPUT_ROW_DETAIL_HEIGHT: f32 = 38.0;
const TELEMETRY_HEIGHT: f32 = 32.0;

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
    QuickMuteTile,
    QuickSettingsTile,
    BrightnessTrack,
    MasterMuteButton,
    MasterVolumeTrack,
    AppMuteButton(u32),
    AppVolumeTrack(u32),
    AudioOutput(String),
    TrayApp(usize),
    OpenWindowsTray,
}

/// Pure computed geometry for every interactive control in Control Center.
#[derive(Debug, Clone)]
pub struct ControlCenterLayout {
    pub bounds: Rect,
    pub connectivity_card: Rect,
    pub toggles: Vec<(QuickToggleKind, Rect)>,
    pub quick_mute_tile: Rect,
    pub quick_settings_tile: Rect,
    pub brightness_card: Rect,
    pub brightness_track: Rect,
    pub master_card: Rect,
    pub master_mute_btn: Rect,
    pub master_track: Rect,
    pub mixer_card: Option<Rect>,
    pub app_rows: Vec<(u32, Rect, Rect, Rect)>, // (pid, row_rect, mute_btn, slider_track)
    pub outputs_card: Option<Rect>,
    pub output_rows: Vec<(String, Rect)>,
    pub tray_card: Option<Rect>,
    pub tray_open_btn: Option<Rect>,
    pub tray_cells: Vec<(usize, Rect)>,
    pub telemetry_strip: Rect,
}

impl ControlCenterLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<ControlCenterHitTarget> {
        for &(kind, rect) in &self.toggles {
            if rect.contains(x, y) {
                return Some(ControlCenterHitTarget::QuickToggle(kind));
            }
        }
        if self.quick_mute_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::QuickMuteTile);
        }
        if self.quick_settings_tile.contains(x, y) {
            return Some(ControlCenterHitTarget::QuickSettingsTile);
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
        for &(pid, _, mute_btn, track) in &self.app_rows {
            if mute_btn.contains(x, y) {
                return Some(ControlCenterHitTarget::AppMuteButton(pid));
            }
            if track.contains(x, y) {
                return Some(ControlCenterHitTarget::AppVolumeTrack(pid));
            }
        }
        for (id, rect) in &self.output_rows {
            if rect.contains(x, y) {
                return Some(ControlCenterHitTarget::AudioOutput(id.clone()));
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
    pub wifi_enabled: bool,
    pub wifi_ssid: String,
    pub bluetooth_enabled: bool,
    pub caffeine_enabled: bool,
    pub dnd_enabled: bool,
    pub brightness: f32,
    pub master_volume: f32,
    pub master_muted: bool,
    pub app_sessions: Vec<AppAudioRow>,
    pub audio_outputs: Vec<AudioOutputDevice>,
    pub tray_apps: Vec<crate::tray_apps::TrayAppEntry>,
    pub telemetry: SystemTelemetry,
    pub hovered: Option<ControlCenterHitTarget>,
    pub active_slider: Option<ControlCenterHitTarget>,
    pub scroll_offset: f32,
    pub scroll_target: f32,
}

impl Default for ControlCenterState {
    fn default() -> Self {
        Self {
            wifi_enabled: true,
            wifi_ssid: "Connected".to_string(),
            bluetooth_enabled: true,
            caffeine_enabled: false,
            dnd_enabled: false,
            brightness: 0.80,
            master_volume: 0.65,
            master_muted: false,
            app_sessions: Vec::new(),
            audio_outputs: Vec::new(),
            tray_apps: Vec::new(),
            telemetry: SystemTelemetry::default(),
            hovered: None,
            active_slider: None,
            scroll_offset: 0.0,
            scroll_target: 0.0,
        }
    }
}

impl ControlCenterState {
    pub fn preferred_size(&self) -> [f32; 2] {
        let layout = self.build_layout();
        [layout.bounds.width, layout.bounds.height]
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
        let mut y = PANEL_PAD;

        // Asymmetric macOS Sequoia top module grid:
        // Left: 3-row Connectivity card (Wi-Fi, Bluetooth, Focus)
        // Right: Wide Caffeine pill + 2 compact square tiles (Mute, Settings)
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

        // Display slider card (sleek 6px precision track inside generous 18px hit area)
        let brightness_card = Rect::new(PANEL_PAD, y, inner_w, SLIDER_CARD_HEIGHT);
        let brightness_track = Rect::new(PANEL_PAD + 40.0, y + 28.0, inner_w - 54.0, 18.0);
        y += SLIDER_CARD_HEIGHT + SECTION_GAP;

        // Sound slider card
        let master_card = Rect::new(PANEL_PAD, y, inner_w, SLIDER_CARD_HEIGHT);
        let master_mute_btn = Rect::new(PANEL_PAD + 10.0, y + 25.0, 24.0, 24.0);
        let master_track = Rect::new(PANEL_PAD + 40.0, y + 28.0, inner_w - 54.0, 18.0);
        y += SLIDER_CARD_HEIGHT + SECTION_GAP;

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

        // Audio output device list (up to 4 visible)
        let mut output_rows = Vec::new();
        let outputs_card = if !self.audio_outputs.is_empty() {
            let visible = self.audio_outputs.len().min(4);
            let rows_total_h: f32 = self
                .audio_outputs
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
                .sum();
            let card_h = 26.0 + rows_total_h + 8.0;
            let card = Rect::new(PANEL_PAD, y, inner_w, card_h);
            let mut ry = y + 26.0;
            for dev in self.audio_outputs.iter().take(visible) {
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
            Some(card)
        } else {
            None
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

        // Telemetry strip (Battery / CPU / RAM / Net)
        let telemetry_strip = Rect::new(PANEL_PAD, y, inner_w, TELEMETRY_HEIGHT);
        y += TELEMETRY_HEIGHT + PANEL_PAD;

        ControlCenterLayout {
            bounds: Rect::new(0.0, 0.0, CONTROL_CENTER_WIDTH, y),
            connectivity_card,
            toggles,
            quick_mute_tile,
            quick_settings_tile,
            brightness_card,
            brightness_track,
            master_card,
            master_mute_btn,
            master_track,
            mixer_card,
            app_rows,
            outputs_card,
            output_rows,
            tray_card,
            tray_open_btn,
            tray_cells,
            telemetry_strip,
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

    /// Hit-test a popup-local point against the System Tray mini-icon grid (for right-click menus).
    pub fn hit_test_tray_app(&self, x: f32, y: f32) -> Option<&crate::tray_apps::TrayAppEntry> {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(ControlCenterHitTarget::TrayApp(idx)) => self.tray_apps.get(idx),
            _ => None,
        }
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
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
            Some(ControlCenterHitTarget::QuickSettingsTile) => PopupAction::OpenSettings,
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
            Some(ControlCenterHitTarget::AudioOutput(id)) => {
                for dev in &mut self.audio_outputs {
                    dev.is_default = dev.id == id;
                }
                PopupAction::SelectAudioOutput(id)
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
                [1.0, 1.0, 1.0, 0.06],
                0.0,
            );
        }

        for &(kind, rect) in &layout.toggles {
            let active = self.is_toggle_active(kind);
            let hovered = self.hovered == Some(ControlCenterHitTarget::QuickToggle(kind));
            let active_accent = match kind {
                QuickToggleKind::Wifi | QuickToggleKind::Bluetooth => [0.04, 0.52, 1.0, 1.0],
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
                [1.0, 1.0, 1.0, 0.14]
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
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.84, 0.87, 0.92, 0.92]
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
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 42.0, title_y, rect.width - 48.0, 17.0),
                kind.title(),
                12.5,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 42.0, sub_y, rect.width - 48.0, 15.0),
                self.toggle_subtitle(kind),
                10.5,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::Regular,
            ));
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
            10.5,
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
            "Settings",
            10.5,
            theme.text_secondary,
            TextAlign::Center,
            TextWeight::Medium,
        ));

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
            12.0,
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
            11.5,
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
            layout.brightness_track,
            self.brightness,
            [0.96, 0.97, 0.99, 0.95],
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
            12.0,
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
            11.5,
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
            layout.master_track,
            eff_vol,
            [0.96, 0.97, 0.99, 0.95],
        );

        // Per-app WASAPI mixer card (borderless tonal surface)
        if let Some(card) = layout.mixer_card {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            dl.push_text(TextDrawItem::new(
                Rect::new(card.x + 12.0, card.y + 6.0, card.width - 24.0, 16.0),
                "App Mixer",
                11.0,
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
                        12.0,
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
                        track,
                        if app.muted { 0.0 } else { app.volume },
                        [0.96, 0.97, 0.99, 0.94],
                    );
                }
            }
        }

        // Audio output device list with smart Speaker / Headphones / Monitor icons
        if let Some(card) = layout.outputs_card {
            dl.push_solid(card, theme.card_bg, theme.card_radius);
            dl.push_text(TextDrawItem::new(
                Rect::new(card.x + 12.0, card.y + 6.0, card.width - 24.0, 16.0),
                "Output",
                12.0,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            for (id, row) in &layout.output_rows {
                if let Some(dev) = self.audio_outputs.iter().find(|d| &d.id == id) {
                    let hovered = self.hovered.as_ref()
                        == Some(&ControlCenterHitTarget::AudioOutput(id.clone()));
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
                    let dev_icon = output_device_icon(&dev.name, dev.detail.as_deref());
                    let icon_col = if dev.is_default {
                        [0.04, 0.52, 1.0, 1.0]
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
                            12.0,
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
                            10.0,
                            theme.text_muted,
                            TextAlign::Left,
                            TextWeight::Regular,
                        ));
                    } else {
                        dl.push_text(TextDrawItem::new(
                            Rect::new(row.x + 29.0, row.y, (row.width - 46.0).max(60.0), row.height),
                            dev.name.clone(),
                            12.0,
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
                        dl.push_circle(row.right() - 10.0, row.center_y(), 3.2, [0.04, 0.52, 1.0, 1.0]);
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
                11.0,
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
                        [1.0, 1.0, 1.0, 0.08]
                    },
                    9.0,
                );
                dl.push_text(TextDrawItem::new(
                    btn,
                    "Windows ^",
                    9.5,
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
                            [1.0, 1.0, 1.0, 0.05]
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
                11.0,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
        }

        dl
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

fn draw_slider(dl: &mut PopupDrawList, track: Rect, value: f32, fill_color: [f32; 4]) {
    let v = value.clamp(0.0, 1.0);
    // Sleek 6px precision track centered inside the generous drag hit rect + 14px circular thumb
    let bar_h = 6.0_f32.min(track.height);
    let bar_r = bar_h * 0.5;
    let bar_y = track.center_y() - bar_h * 0.5;
    let bar_rect = Rect::new(track.x, bar_y, track.width, bar_h);
    dl.push_solid(bar_rect, [1.0, 1.0, 1.0, 0.16], bar_r);
    let fill_w = (track.width * v).max(bar_h);
    if v > 0.002 {
        dl.push_solid(
            Rect::new(track.x, bar_y, fill_w.min(track.width), bar_h),
            fill_color,
            bar_r,
        );
    }
    let knob_r = 7.0;
    let knob_x = (track.x + track.width * v).clamp(track.x + knob_r, track.right() - knob_r);
    dl.push_circle(knob_x, track.center_y(), knob_r, [1.0, 1.0, 1.0, 1.0]);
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

        // Draw list emits crisp SF icons for asymmetric toggles, Mute/Settings tiles, Display, Sound, app mute, and Output device
        let dl = cc.build_draw_list(&PopupTheme::default());
        assert_eq!(dl.icons.len(), 10);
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
}
