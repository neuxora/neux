use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

pub const CURRENT_SCHEMA_VERSION: u32 = 2;

pub const DEFAULT_PAGE_ORDER: [&str; 10] = [
    "music",
    "shortcuts",
    "shelf",
    "notes",
    "pomodoro",
    "todo",
    "water",
    "today",
    "widgets",
    "prayer",
];

pub const DEFAULT_HIDDEN_PAGES: [&str; 6] = [
    "notes",
    "pomodoro",
    "todo",
    "water",
    "today",
    "prayer",
];

pub const DEFAULT_SHORTCUT_TILES: [&str; 8] = [
    "ask",
    "ocr",
    "color_picker",
    "mirror",
    "caffeine",
    "timer_5m",
    "mute",
    "settings",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsState {
    pub schema_version: u32,
    pub general: GeneralSettings,
    pub display: DisplaySettings,
    pub appearance: AppearanceSettings,
    pub pages: PagesSettings,
    pub shortcuts: ShortcutsSettings,
    pub hud: HudSettings,
    pub music: MusicSettings,
    pub shelf: ShelfSettings,
    pub pomodoro: PomodoroSettings,
    pub todo: TodoSettings,
    pub water: WaterSettings,
    pub today: TodaySettings,
    pub widgets: WidgetsSettings,
    pub prayer: PrayerSettings,
    pub ask_xarr: AskXarrSettings,
    pub updates: UpdatesSettings,
    #[serde(default, alias = "taskbar")]
    pub dock: neux_dock::DockConfig,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            general: GeneralSettings::default(),
            display: DisplaySettings::default(),
            appearance: AppearanceSettings::default(),
            pages: PagesSettings::default(),
            shortcuts: ShortcutsSettings::default(),
            hud: HudSettings::default(),
            music: MusicSettings::default(),
            shelf: ShelfSettings::default(),
            pomodoro: PomodoroSettings::default(),
            todo: TodoSettings::default(),
            water: WaterSettings::default(),
            today: TodaySettings::default(),
            widgets: WidgetsSettings::default(),
            prayer: PrayerSettings::default(),
            ask_xarr: AskXarrSettings::default(),
            updates: UpdatesSettings::default(),
            dock: neux_dock::DockConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneralSettings {
    pub launch_at_startup: bool,
    /// Show the top Dynamic Island notch overlay (independent of Neux Dock).
    pub island_enabled: bool,
    /// Master switch for Notch alerts & reminders (Prayer, Water, To-Do/Meeting, Windows Toast, Focus Summary).
    /// Hardware HUDs (Volume, Brightness, Caps Lock, Battery/Wi-Fi/BT) remain governed by `hud.*`.
    pub notch_alerts: bool,
    pub language: String,
    /// "auto" | "100" | "115" | "130" | "150"
    pub size: String,
    pub minimal: bool,
    /// When idle, display a normal Dynamic Island filled purely with the animated expressive mascot face.
    pub mascot_idle: bool,
    /// Show compact CPU/Net telemetry in the idle pill.
    pub compact_sys_pulse: bool,
    pub mascot: bool,
    /// Show `neux.exe activity ...` progress in the compact island.
    pub live_activities: bool,
    pub show_clock: bool,
    /// "battery" | "water" | "tasks" | "none"
    pub status_ring: String,
    pub sound: bool,
    pub hide_fullscreen: bool,
    /// Exclude Dynamic Island Notch and Dock overlays from screenshots and screen sharing.
    pub hide_from_capture: bool,
    pub fullscreen_allowlist: Vec<String>,
    /// Compact-island gestures: swipe = track skip, middle click, hold = Ask, horizontal wheel.
    pub gestures: bool,
    /// Mic/camera dots, foreground-app focus nudge.
    pub context_aware: bool,
    /// Downloads folder temp files become Live Activities (applies on restart).
    pub download_activities: bool,
    /// Named-pipe Local API `\\.\pipe\neux` (G7, off by default, applies on restart).
    pub local_api: bool,
    /// Custom user display name shown in Launchpad and Settings profile header.
    #[serde(default)]
    pub profile_name: String,
    /// Custom user avatar image path (PNG/JPG/GIF).
    #[serde(default)]
    pub profile_avatar_path: String,
    /// Path to custom Photo or animated GIF for the Dock Photo & GIF widget.
    #[serde(default)]
    pub photo_gif_path: String,
    /// Whether the Dock Photo & GIF widget is enabled.
    #[serde(default)]
    pub photo_gif_enabled: bool,
    /// Automatically sync Notch & Dock themes to Windows Light/Dark mode (`AppsUseLightTheme`).
    #[serde(default)]
    pub follow_windows_theme: bool,
    /// Active smart scenario profile: "normal" | "work" | "gaming".
    #[serde(default)]
    pub scenario_profile: String,
    /// Auto-switch to Gaming profile during fullscreen games and restore when exiting.
    #[serde(default)]
    pub auto_gaming_mode: bool,
    /// Custom global hotkey for Spotlight: "ctrl_space" | "alt_space" | "ctrl_alt_l".
    #[serde(default)]
    pub spotlight_hotkey: String,
    /// First-run onboarding completed or skipped (serde default keeps older settings.json migrating).
    #[serde(default)]
    pub onboarding_done: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            launch_at_startup: false,
            island_enabled: true,
            notch_alerts: true,
            language: "en".to_string(),
            size: "auto".to_string(),
            minimal: true,
            mascot_idle: true,
            compact_sys_pulse: false,
            mascot: true,
            live_activities: true,
            show_clock: true,
            status_ring: "battery".to_string(),
            sound: true,
            hide_fullscreen: true,
            hide_from_capture: true,
            fullscreen_allowlist: Vec::new(),
            gestures: true,
            context_aware: true,
            download_activities: true,
            local_api: false,
            profile_name: String::new(),
            profile_avatar_path: String::new(),
            photo_gif_path: String::new(),
            photo_gif_enabled: false,
            follow_windows_theme: false,
            scenario_profile: "normal".to_string(),
            auto_gaming_mode: false,
            spotlight_hotkey: "ctrl_space".to_string(),
            onboarding_done: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DisplaySettings {
    /// "primary" | "follow_cursor" | "specific"
    pub monitor_mode: String,
    pub specific_monitor_id: Option<String>,
    pub offset_x: i32,
    pub offset_y: i32,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            monitor_mode: "primary".to_string(),
            specific_monitor_id: None,
            offset_x: 0,
            offset_y: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppearanceSettings {
    /// "classic" | "floating"
    pub notch_style: String,
    pub glass: bool,
    /// "regular" | "clear" (iOS 26 Liquid Glass material style)
    pub glass_style: String,
    /// 0..100 opacity percentage for glass tint
    pub glass_tint: u8,
    pub open_click: bool,
    pub page_icons: bool,
    pub fast_animation: bool,
    pub motion_blur: bool,
    /// "obsidian" | "frost" | "midnight" | "custom"
    pub theme_id: String,
    pub accent_color: String,
    pub corner_radius_scale: f32,
    pub reduced_motion: bool,
    /// Draw a 2 px adaptive micro-progress strip along the bottom edge of the minimal idle strip.
    pub idle_progress_strip: bool,
    /// Subtle 1 px context-aware rim glow around the island squircle.
    pub context_rim_glow: bool,
    /// Mascot reacts with moods (sleepy, focus, happy, thirsty, music).
    pub mascot_moods: bool,
    /// F5: faint prayer-day colour wash on the rim and glass tint.
    pub day_tint: bool,
    /// Rim glow, shell breathe and equalizer follow the real audio level while music plays.
    pub music_pulse: bool,
    /// Unified UI font preference across Notch, Dock, and Settings: "geist" | "sf_pro" | "segoe".
    #[serde(default = "default_font_family")]
    pub font_family: String,
}

fn default_font_family() -> String {
    "geist".to_string()
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            notch_style: "classic".to_string(),
            glass: true,
            glass_style: "regular".to_string(),
            glass_tint: 85,
            open_click: false,
            page_icons: true,
            fast_animation: false,
            motion_blur: true,
            theme_id: "obsidian".to_string(),
            accent_color: "#60a5fa".to_string(),
            corner_radius_scale: 1.0,
            reduced_motion: false,
            idle_progress_strip: true,
            context_rim_glow: true,
            mascot_moods: true,
            day_tint: true,
            music_pulse: true,
            font_family: default_font_family(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PagesSettings {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
}

impl Default for PagesSettings {
    fn default() -> Self {
        Self {
            order: DEFAULT_PAGE_ORDER.iter().map(|s| (*s).to_string()).collect(),
            hidden: DEFAULT_HIDDEN_PAGES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutsSettings {
    pub tiles: Vec<String>,
}

impl Default for ShortcutsSettings {
    fn default() -> Self {
        Self {
            tiles: DEFAULT_SHORTCUT_TILES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HudSettings {
    pub volume: bool,
    pub brightness: bool,
    pub caps_lock: bool,
    pub input_language: bool,
    pub popup_battery: bool,
    pub popup_wifi: bool,
    pub popup_bluetooth: bool,
    /// Suppress native Windows volume & brightness OSD flyouts when Neux HUD is active.
    pub hide_windows_osd: bool,
    /// Volume change step in percent (2, 4, or 5) when Neux intercepts hardware volume keys.
    pub volume_step: u8,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            volume: true,
            brightness: true,
            caps_lock: true,
            input_language: true,
            popup_battery: true,
            popup_wifi: true,
            popup_bluetooth: true,
            hide_windows_osd: true,
            volume_step: 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicSettings {
    pub show_lyrics: bool,
    /// Lead offset in seconds: 0.0, 0.3, 0.6, 1.0
    pub lyrics_earlier: f32,
    /// Compact island shows the live lyric line (click toggles) instead of art + equalizer only.
    pub compact_lyrics: bool,
    /// Clicking the speaker icon in Music opens an inline Audio Output device switcher.
    pub audio_switcher: bool,
    /// "original" | "romaji" | "both"
    pub lyrics_display_mode: String,
    pub romanize_japanese: bool,
    pub romanize_korean: bool,
    /// "originalTop" | "romajiTop"
    pub lyrics_line_order: String,
    pub lyrics_offset_ms: i32,
    pub track_offsets: BTreeMap<String, i32>,
    pub strict_duration_match: bool,
    pub duration_tolerance_secs: u32,
    pub unsynced_fallback: bool,
    pub romaji_opacity_pct: u32,
}

impl Default for MusicSettings {
    fn default() -> Self {
        Self {
            show_lyrics: true,
            lyrics_earlier: 0.3,
            compact_lyrics: true,
            audio_switcher: true,
            lyrics_display_mode: "both".to_string(),
            romanize_japanese: true,
            romanize_korean: true,
            lyrics_line_order: "originalTop".to_string(),
            lyrics_offset_ms: 0,
            track_offsets: BTreeMap::new(),
            strict_duration_match: true,
            duration_tolerance_secs: 5,
            unsynced_fallback: true,
            romaji_opacity_pct: 75,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ShelfSettings {
    pub clear_on_startup: bool,
    pub clipboard_enabled: bool,
    pub clipboard_max: u32,
    pub clipboard_keep: bool,
    /// Suggestion pill after copying an amount, expression, URL or time.
    pub smart_clipboard: bool,
    /// G2: pill with Shelf / Text chips when a screenshot lands on the clipboard.
    pub screenshot_pill: bool,
}

impl Default for ShelfSettings {
    fn default() -> Self {
        Self {
            clear_on_startup: false,
            clipboard_enabled: true,
            clipboard_max: 50,
            clipboard_keep: true,
            smart_clipboard: true,
            screenshot_pill: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PomodoroSettings {
    pub focus_min: u32,
    pub short_break_min: u32,
    pub long_break_min: u32,
    /// Enable Smart Flow Mode while a Focus session is actively running.
    pub flow_mode: bool,
    /// Suppress non-critical HUD popups/toasts during Smart Flow Mode.
    pub flow_mute_notifications: bool,
    /// G5: peek with the muted-notification count when a Focus phase ends.
    pub focus_summary: bool,
}

impl Default for PomodoroSettings {
    fn default() -> Self {
        Self {
            focus_min: 25,
            short_break_min: 5,
            long_break_min: 15,
            flow_mode: true,
            flow_mute_notifications: true,
            focus_summary: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TodoSettings {
    pub remind_start: bool,
    pub remind_end: bool,
    pub snooze_min: u32,
    pub ordered: bool,
    pub week_monday: bool,
    pub calendar_week: bool,
    pub calendar_ics_url: String,
    /// G4: peek 5 min before / at the start of timed calendar events.
    pub meeting_countdown: bool,
}

impl Default for TodoSettings {
    fn default() -> Self {
        Self {
            remind_start: true,
            remind_end: true,
            snooze_min: 10,
            ordered: false,
            week_monday: true,
            calendar_week: false,
            calendar_ics_url: String::new(),
            meeting_countdown: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WaterSettings {
    pub enabled: bool,
    pub goal_ml: u32,
    pub bottle_ml: u32,
    pub start_hour: u8,
    pub end_hour: u8,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            goal_ml: 2000,
            bottle_ml: 250,
            start_hour: 8,
            end_hour: 22,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TodaySettings {
    pub notifications: bool,
    pub notification_preview: bool,
}

impl Default for TodaySettings {
    fn default() -> Self {
        Self {
            notifications: true,
            notification_preview: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetsSettings {
    pub left: String,
    pub right: String,
    pub world_clock_cities: Vec<String>,
    pub countdown_event: String,
}

impl Default for WidgetsSettings {
    fn default() -> Self {
        Self {
            left: "weather".to_string(),
            right: "this_week".to_string(),
            world_clock_cities: vec!["America/New_York".to_string(), "Asia/Tokyo".to_string()],
            countdown_event: "new_year".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PrayerAdjustments {
    pub subuh: i32,
    pub dzuhur: i32,
    pub ashar: i32,
    pub maghrib: i32,
    pub isya: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PrayerSettings {
    pub enabled: bool,
    /// "city" | "auto"
    pub location_mode: String,
    pub city: String,
    pub lat: f64,
    pub lon: f64,
    pub method: String,
    pub reminder: bool,
    pub early_reminder: bool,
    pub sound: bool,
    pub pause_media: bool,
    pub adjustments: PrayerAdjustments,
}

impl Default for PrayerSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            location_mode: "city".to_string(),
            city: "Jakarta".to_string(),
            lat: -6.2088,
            lon: 106.8456,
            method: "kemenag".to_string(),
            reminder: true,
            early_reminder: true,
            sound: true,
            pause_media: false,
            adjustments: PrayerAdjustments::default(),
        }
    }
}

fn default_ask_provider() -> String {
    "gemini".to_string()
}

fn default_ollama_url() -> String {
    "http://localhost:11434".to_string()
}

fn default_ollama_model() -> String {
    "llama3.2".to_string()
}

fn default_openai_url() -> String {
    "https://api.openai.com/v1".to_string()
}

fn default_openai_model() -> String {
    "gpt-4o-mini".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AskXarrSettings {
    pub translate_from: String,
    pub translate_to: String,
    pub model: String,
    /// "gemini" | "ollama" | "openai"
    #[serde(default = "default_ask_provider")]
    pub provider: String,
    #[serde(default = "default_ollama_url")]
    pub ollama_url: String,
    #[serde(default = "default_ollama_model")]
    pub ollama_model: String,
    #[serde(default = "default_openai_url")]
    pub openai_url: String,
    #[serde(default = "default_openai_model")]
    pub openai_model: String,
}

impl Default for AskXarrSettings {
    fn default() -> Self {
        Self {
            translate_from: "auto".to_string(),
            translate_to: "en".to_string(),
            model: "gemini-2.5-flash".to_string(),
            provider: default_ask_provider(),
            ollama_url: default_ollama_url(),
            ollama_model: default_ollama_model(),
            openai_url: default_openai_url(),
            openai_model: default_openai_model(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatesSettings {
    pub auto_check: bool,
    pub auto_install: bool,
    pub channel: String,
    #[serde(default)]
    pub skipped_version: String,
}

impl Default for UpdatesSettings {
    fn default() -> Self {
        Self {
            auto_check: true,
            auto_install: false,
            channel: "stable".to_string(),
            skipped_version: String::new(),
        }
    }
}

fn legacy_app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("XarrIsland")
    } else if let Ok(home) = std::env::var("USERPROFILE") {
        PathBuf::from(home)
            .join("AppData")
            .join("Roaming")
            .join("XarrIsland")
    } else {
        PathBuf::from(".xarrisland")
    }
}

fn copy_dir_recursive_missing(src: &Path, dst: &Path) {
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    let _ = fs::create_dir_all(dst);
    for entry in entries.flatten() {
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive_missing(&src_path, &dst_path);
        } else if src_path.is_file() && !dst_path.exists() {
            let _ = fs::copy(&src_path, &dst_path);
        }
    }
}

/// Zero-loss one-time migration from `%APPDATA%\XarrIsland` to `%APPDATA%\Neux`.
/// Copies `settings.json`, `ai.key.bin`, and `data/` recursively without deleting `legacy`.
/// No-op if `target/settings.json` already exists or `legacy` does not exist.
pub fn migrate_legacy_dir(legacy: &Path, target: &Path) {
    if target.join("settings.json").exists() || !legacy.exists() {
        return;
    }
    if fs::create_dir_all(target).is_err() {
        return;
    }
    for file in ["settings.json", "ai.key.bin", "ai.openai.key.bin"] {
        let src = legacy.join(file);
        let dst = target.join(file);
        if src.is_file() && !dst.exists() {
            let _ = fs::copy(&src, &dst);
        }
    }
    let legacy_data = legacy.join("data");
    if legacy_data.is_dir() {
        copy_dir_recursive_missing(&legacy_data, &target.join("data"));
    }
}

/// Resolve `%APPDATA%\Neux` (falling back to current dir if env is unset).
/// Runs a one-time zero-loss migration from `%APPDATA%\XarrIsland` on first call.
pub fn app_data_dir() -> PathBuf {
    let dir = if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("Neux")
    } else if let Ok(home) = std::env::var("USERPROFILE") {
        PathBuf::from(home)
            .join("AppData")
            .join("Roaming")
            .join("Neux")
    } else {
        PathBuf::from(".neux")
    };
    static MIGRATE_ONCE: std::sync::Once = std::sync::Once::new();
    MIGRATE_ONCE.call_once(|| {
        migrate_legacy_dir(&legacy_app_data_dir(), &dir);
    });
    dir
}

/// Resolve `%LOCALAPPDATA%\Neux`.
pub fn local_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("Neux")
    } else if let Ok(home) = std::env::var("USERPROFILE") {
        PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("Neux")
    } else {
        app_data_dir().join("local")
    }
}

/// Atomic JSON write: write to `.tmp` in same directory, then rename into place.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let json =
        serde_json::to_string_pretty(value).map_err(|e| format!("serialize failed: {e}"))?;
    fs::write(&tmp_path, json).map_err(|e| format!("write tmp failed: {e}"))?;
    // On Windows, fs::rename fails if target exists in some cases; handle cleanly.
    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp_path, path)
                .map_err(|e| format!("rename failed after remove: {e} (orig: {rename_err})"))?;
        } else {
            return Err(format!("rename failed: {rename_err}"));
        }
    }
    Ok(())
}

/// Deep-merge `patch` into `base` JSON object.
pub fn merge_json(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                if let Some(existing) = base_map.get_mut(&k) {
                    merge_json(existing, v);
                } else {
                    base_map.insert(k, v);
                }
            }
        }
        (base_slot, patch_val) => {
            *base_slot = patch_val;
        }
    }
}

/// Migrate older or partially populated settings JSON into `SettingsState` v2.
pub fn migrate_settings(mut raw: Value) -> SettingsState {
    let mut base = serde_json::to_value(SettingsState::default()).unwrap_or(Value::Null);
    let raw_schema_ver = raw
        .as_object()
        .and_then(|obj| obj.get("schemaVersion"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if let Some(obj) = raw.as_object_mut() {
        if raw_schema_ver < CURRENT_SCHEMA_VERSION as u64 {
            obj.insert(
                "schemaVersion".to_string(),
                Value::from(CURRENT_SCHEMA_VERSION),
            );
        }
        if !obj.contains_key("dock") {
            if let Some(legacy_tb) = obj.remove("taskbar") {
                obj.insert("dock".to_string(), legacy_tb);
            }
        }
    }
    merge_json(&mut base, raw);
    let mut state: SettingsState = serde_json::from_value(base).unwrap_or_default();
    if raw_schema_ver < 2 && state.pages.hidden.is_empty() {
        state.pages.hidden = DEFAULT_HIDDEN_PAGES
            .iter()
            .map(|s| (*s).to_string())
            .collect();
    }
    sanitize_settings(&mut state);
    state
}

fn sanitize_settings(state: &mut SettingsState) {
    state.schema_version = CURRENT_SCHEMA_VERSION;
    state.general.language = crate::services::i18n::Language::parse(&state.general.language)
        .code()
        .to_string();
    if !matches!(state.general.scenario_profile.as_str(), "normal" | "work" | "gaming") {
        state.general.scenario_profile = "normal".to_string();
    }
    if !matches!(
        state.general.spotlight_hotkey.as_str(),
        "ctrl_space" | "alt_space" | "ctrl_alt_l"
    ) {
        state.general.spotlight_hotkey = "ctrl_space".to_string();
    }
    if !matches!(state.appearance.glass_style.as_str(), "regular" | "clear") {
        state.appearance.glass_style = "regular".to_string();
    }
    let ask = &mut state.ask_xarr;
    ask.provider = ask.provider.trim().to_ascii_lowercase();
    if !matches!(ask.provider.as_str(), "gemini" | "ollama" | "openai") {
        ask.provider = default_ask_provider();
    }
    ask.model = ask.model.trim().to_string();
    if ask.model.is_empty() {
        ask.model = "gemini-2.5-flash".to_string();
    }
    ask.ollama_url = ask.ollama_url.trim().to_string();
    if ask.ollama_url.is_empty() {
        ask.ollama_url = default_ollama_url();
    }
    ask.ollama_model = ask.ollama_model.trim().to_string();
    if ask.ollama_model.is_empty() {
        ask.ollama_model = default_ollama_model();
    }
    ask.openai_url = ask.openai_url.trim().to_string();
    if ask.openai_url.is_empty() {
        ask.openai_url = default_openai_url();
    }
    ask.openai_model = ask.openai_model.trim().to_string();
    if ask.openai_model.is_empty() {
        ask.openai_model = default_openai_model();
    }
    state.appearance.glass_tint = state.appearance.glass_tint.min(100);
    state.appearance.corner_radius_scale = state.appearance.corner_radius_scale.clamp(0.5, 2.0);
    state.shelf.clipboard_max = state.shelf.clipboard_max.clamp(5, 50);
    if !matches!(
        state.music.lyrics_display_mode.as_str(),
        "original" | "romaji" | "both"
    ) {
        state.music.lyrics_display_mode = "both".to_string();
    }
    if !matches!(
        state.music.lyrics_line_order.as_str(),
        "originalTop" | "romajiTop"
    ) {
        state.music.lyrics_line_order = "originalTop".to_string();
    }
    state.music.lyrics_offset_ms = state.music.lyrics_offset_ms.clamp(-3000, 3000);
    state.music.duration_tolerance_secs = state.music.duration_tolerance_secs.clamp(1, 15);
    state.music.romaji_opacity_pct = state.music.romaji_opacity_pct.clamp(30, 100);
    state.music.track_offsets.retain(|k, _| !k.trim().is_empty());
    for value in state.music.track_offsets.values_mut() {
        *value = (*value).clamp(-3000, 3000);
    }
    if state.music.track_offsets.len() > 200 {
        state.music.track_offsets = std::mem::take(&mut state.music.track_offsets)
            .into_iter()
            .take(200)
            .collect();
    }
    state.dock.bar_size = state.dock.bar_size.clamp(36.0, 80.0);
    state.dock.floating_margin = state.dock.floating_margin.clamp(0.0, 32.0);
    state.dock.magnification_scale = state.dock.magnification_scale.clamp(1.0, 2.2);
    state.dock.glass.frost = state.dock.glass.frost.clamp(0.0, 1.0);
    state.dock.glass.refraction = state.dock.glass.refraction.clamp(0.0, 1.0);
    state.dock.glass.clarity = state.dock.glass.clarity.clamp(0.0, 1.0);
    state.dock.glass.rim_intensity = state.dock.glass.rim_intensity.clamp(0.0, 1.0);
    state.dock.glass.vibrancy = state.dock.glass.vibrancy.clamp(0.0, 1.0);
    state.dock.glass.opacity = state.dock.glass.opacity.clamp(0.2, 1.0);
    // Ensure all 10 default pages are present in order without duplicates.
    let mut seen = Vec::with_capacity(DEFAULT_PAGE_ORDER.len());
    for page in &state.pages.order {
        if DEFAULT_PAGE_ORDER.contains(&page.as_str()) && !seen.contains(page) {
            seen.push(page.clone());
        }
    }
    // Auto-migration for existing settings.json: if "shortcuts" is absent from both
    // pages.order and pages.hidden, insert it right after "music" (or at index 0).
    let has_shortcuts_order = seen.iter().any(|p| p == "shortcuts");
    let has_shortcuts_hidden = state.pages.hidden.iter().any(|p| p == "shortcuts");
    if !has_shortcuts_order && !has_shortcuts_hidden {
        let insert_at = seen
            .iter()
            .position(|p| p == "music")
            .map(|i| i + 1)
            .unwrap_or(0);
        seen.insert(insert_at, "shortcuts".to_string());
    }
    for page in DEFAULT_PAGE_ORDER {
        if !seen.iter().any(|p| p == page) {
            seen.push(page.to_string());
        }
    }
    state.pages.order = seen;

    // Ensure shortcuts.tiles always has 8 entries (pad from defaults if shorter).
    if state.shortcuts.tiles.len() < DEFAULT_SHORTCUT_TILES.len() {
        for &def in &DEFAULT_SHORTCUT_TILES {
            if state.shortcuts.tiles.len() >= DEFAULT_SHORTCUT_TILES.len() {
                break;
            }
            if !state.shortcuts.tiles.iter().any(|t| t == def) {
                state.shortcuts.tiles.push(def.to_string());
            }
        }
        while state.shortcuts.tiles.len() < DEFAULT_SHORTCUT_TILES.len() {
            let idx = state.shortcuts.tiles.len();
            state
                .shortcuts
                .tiles
                .push(DEFAULT_SHORTCUT_TILES[idx].to_string());
        }
    } else if state.shortcuts.tiles.len() > DEFAULT_SHORTCUT_TILES.len() {
        state.shortcuts.tiles.truncate(DEFAULT_SHORTCUT_TILES.len());
    }
}

/// Load Ask Neux settings from `%APPDATA%\Neux\settings.json` (defaults when absent/invalid).
/// Background jobs use this so provider changes apply without touching `main.rs`.
pub fn load_ask_settings() -> AskXarrSettings {
    let path = app_data_dir().join("settings.json");
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .map(|v| migrate_settings(v).ask_xarr)
        .unwrap_or_default()
}

/// Thread-safe settings store backed by `%APPDATA%\Neux\settings.json`.
pub struct SettingsStore {
    path: PathBuf,
    state: RwLock<SettingsState>,
}

impl SettingsStore {
    pub fn open_default() -> Self {
        let path = app_data_dir().join("settings.json");
        Self::open_at(path)
    }

    pub fn open_at(path: PathBuf) -> Self {
        let state = if path.exists() {
            match fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            {
                Some(val) => {
                    let raw_ver = val
                        .get("schemaVersion")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let migrated = migrate_settings(val);
                    if raw_ver < CURRENT_SCHEMA_VERSION as u64 {
                        let _ = write_json_atomic(&path, &migrated);
                    }
                    migrated
                }
                None => SettingsState::default(),
            }
        } else {
            let defaults = SettingsState::default();
            let _ = write_json_atomic(&path, &defaults);
            defaults
        };

        Self {
            path,
            state: RwLock::new(state),
        }
    }

    pub fn get(&self) -> SettingsState {
        self.state
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn update_patch(&self, patch: Value) -> Result<SettingsState, String> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| "settings lock poisoned".to_string())?;
        let mut merged =
            serde_json::to_value(&*guard).map_err(|e| format!("serialize current failed: {e}"))?;
        merge_json(&mut merged, patch);
        let mut next: SettingsState =
            serde_json::from_value(merged).map_err(|e| format!("invalid settings patch: {e}"))?;
        sanitize_settings(&mut next);
        write_json_atomic(&self.path, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    pub fn reset(&self) -> Result<SettingsState, String> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| "settings lock poisoned".to_string())?;
        let defaults = SettingsState::default();
        write_json_atomic(&self.path, &defaults)?;
        *guard = defaults.clone();
        Ok(defaults)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Export the current settings snapshot as pretty-printed JSON to `dest`.
    pub fn export_to_path(&self, dest: &Path) -> Result<(), String> {
        let snapshot = self.get();
        write_json_atomic(dest, &snapshot)
    }

    /// Import and migrate settings JSON from `src`, persisting atomically to this store.
    pub fn import_from_path(&self, src: &Path) -> Result<SettingsState, String> {
        let raw_text = fs::read_to_string(src).map_err(|e| format!("read import file failed: {e}"))?;
        let val: Value =
            serde_json::from_str(&raw_text).map_err(|e| format!("invalid JSON file: {e}"))?;
        if !val.is_object() {
            return Err("settings JSON root must be an object".to_string());
        }
        let next = migrate_settings(val);
        self.replace_state(next)
    }

    /// Replace the active settings with an already-migrated state, persisting atomically.
    pub fn replace_state(&self, next: SettingsState) -> Result<SettingsState, String> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| "settings lock poisoned".to_string())?;
        write_json_atomic(&self.path, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    /// Set or remove a per-track lyrics offset override, persisted atomically.
    pub fn set_track_offset(
        &self,
        track_key: &str,
        offset: Option<i32>,
    ) -> Result<SettingsState, String> {
        let key = track_key.trim();
        if key.is_empty() {
            return Err("track key is empty".to_string());
        }
        let mut guard = self
            .state
            .write()
            .map_err(|_| "settings lock poisoned".to_string())?;
        let mut next = guard.clone();
        match offset {
            Some(v) => {
                next.music
                    .track_offsets
                    .insert(key.to_string(), v.clamp(-3000, 3000));
            }
            None => {
                next.music.track_offsets.remove(key);
            }
        }
        sanitize_settings(&mut next);
        write_json_atomic(&self.path, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    /// Apply a portable Dock theme to `dock.glass` only, preserving custom icons and all other
    /// settings. Persists atomically and returns the updated state.
    pub fn apply_theme(
        &self,
        theme: &neux_dock::themes::ThemeFile,
    ) -> Result<SettingsState, String> {
        let patch = serde_json::json!({
            "dock": {
                "glass": {
                    "theme": neux_dock::themes::preset_id(theme.theme),
                    "frost": theme.frost,
                    "refraction": theme.refraction,
                    "clarity": theme.clarity,
                    "rim_intensity": theme.rim_intensity,
                    "vibrancy": theme.vibrancy,
                    "opacity": theme.opacity,
                    "accent_hex": theme.accent_hex.as_str(),
                }
            }
        });
        self.update_patch(patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_settings_has_schema_v2_and_four_active_pages() {
        let s = SettingsState::default();
        assert_eq!(s.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(s.schema_version, 2);
        assert_eq!(s.pages.order.len(), 10);
        assert_eq!(s.pages.order[0], "music");
        assert_eq!(s.pages.order[1], "shortcuts");
        assert_eq!(s.pages.order[3], "notes");
        assert_eq!(s.pages.order[9], "prayer");
        let expected_hidden: Vec<String> = DEFAULT_HIDDEN_PAGES
            .iter()
            .map(|p| (*p).to_string())
            .collect();
        assert_eq!(s.pages.hidden, expected_hidden);
        let visible: Vec<&str> = s
            .pages
            .order
            .iter()
            .map(|p| p.as_str())
            .filter(|p| !s.pages.hidden.iter().any(|h| h == p))
            .collect();
        assert_eq!(visible, vec!["music", "shortcuts", "shelf", "widgets"]);
        assert_eq!(
            s.shortcuts.tiles,
            vec![
                "ask",
                "ocr",
                "color_picker",
                "mirror",
                "caffeine",
                "timer_5m",
                "mute",
                "settings",
            ]
        );
        assert_eq!(s.general.size, "auto");
        assert!(s.general.minimal);
        assert!(!s.general.compact_sys_pulse);
        assert!(s.appearance.idle_progress_strip);
        assert!(s.appearance.context_rim_glow);
        assert!(s.music.audio_switcher);
        assert!(s.pomodoro.flow_mode);
        assert!(s.pomodoro.flow_mute_notifications);
        assert_eq!(s.appearance.notch_style, "classic");
        assert!(s.general.hide_fullscreen);
    }

    #[test]
    fn migrate_settings_fills_missing_fields_and_upgrades_version() {
        let legacy = json!({
            "schemaVersion": 0,
            "general": {
                "minimal": true,
                "size": "115"
            },
            "appearance": {
                "glassTint": 180
            },
            "pages": {
                "order": ["prayer", "music"]
            }
        });
        let migrated = migrate_settings(legacy);
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(migrated.general.minimal);
        assert_eq!(migrated.general.size, "115");
        assert!(migrated.general.hide_fullscreen); // default preserved
        assert_eq!(migrated.appearance.glass_tint, 100); // clamped
        assert_eq!(migrated.pages.order.len(), 10);
        assert_eq!(migrated.pages.order[0], "prayer");
        assert_eq!(migrated.pages.order[1], "music");
        assert_eq!(migrated.pages.order[2], "shortcuts");
    }

    #[test]
    fn onboarding_done_defaults_false_migrates_and_persists() {
        let defaults = SettingsState::default();
        assert!(!defaults.general.onboarding_done);
        assert_eq!(
            serde_json::to_value(&defaults).unwrap()["general"]["onboardingDone"],
            json!(false)
        );

        // Older settings.json without the field migrates to false.
        let legacy = migrate_settings(json!({
            "schemaVersion": 2,
            "general": { "language": "id", "minimal": true }
        }));
        assert!(!legacy.general.onboarding_done);

        // Explicit true survives migration and sanitize.
        let done = migrate_settings(json!({
            "schemaVersion": 2,
            "general": { "onboardingDone": true }
        }));
        assert!(done.general.onboarding_done);

        let tmp = std::env::temp_dir().join(format!(
            "neux_onboarding_flag_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let store = SettingsStore::open_at(tmp.clone());
        assert!(!store.get().general.onboarding_done);
        store
            .update_patch(json!({ "general": { "onboardingDone": true } }))
            .unwrap();
        assert!(store.get().general.onboarding_done);
        let raw: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(raw["general"]["onboardingDone"], json!(true));
        let reopened = SettingsStore::open_at(tmp.clone());
        assert!(reopened.get().general.onboarding_done);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn legacy_settings_auto_inserts_shortcuts_and_pads_tiles() {
        // Legacy 9-page order without "shortcuts" -> inserted right after "music".
        let legacy = json!({
            "schemaVersion": 1,
            "pages": {
                "order": ["music", "shelf", "notes", "pomodoro", "todo", "water", "today", "widgets", "prayer"],
                "hidden": []
            },
            "shortcuts": {
                "tiles": ["ask", "mute"]
            }
        });
        let m = migrate_settings(legacy);
        assert_eq!(m.pages.order.len(), 10);
        assert_eq!(m.pages.order[0], "music");
        assert_eq!(m.pages.order[1], "shortcuts");
        assert_eq!(m.pages.order[2], "shelf");
        assert_eq!(m.shortcuts.tiles.len(), 8);
        assert_eq!(m.shortcuts.tiles[0], "ask");
        assert_eq!(m.shortcuts.tiles[1], "mute");

        // Legacy order without "music" -> "shortcuts" inserted at index 0.
        let no_music = json!({
            "pages": { "order": ["shelf", "notes"], "hidden": [] }
        });
        let m2 = migrate_settings(no_music);
        assert_eq!(m2.pages.order[0], "shortcuts");
        assert_eq!(m2.pages.order[1], "shelf");
    }

    #[test]
    fn atomic_store_roundtrip_patch_and_reset() {
        let tmp = std::env::temp_dir().join(format!(
            "neux_store_test_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);

        let store = SettingsStore::open_at(tmp.clone());
        assert!(tmp.exists());

        let updated = store
            .update_patch(json!({
                "general": { "minimal": true },
                "appearance": { "notchStyle": "floating", "glassTint": 72 },
                "shelf": { "clipboardMax": 25 }
            }))
            .expect("patch should succeed");
        assert!(updated.general.minimal);
        assert_eq!(updated.appearance.notch_style, "floating");
        assert_eq!(updated.appearance.glass_tint, 72);
        assert_eq!(updated.shelf.clipboard_max, 25);

        // Reload from disk
        let reloaded = SettingsStore::open_at(tmp.clone()).get();
        assert_eq!(reloaded, updated);

        // Reset restores defaults
        let reset = store.reset().expect("reset should succeed");
        assert_eq!(reset, SettingsState::default());

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn general_theme_profile_hotkey_defaults_and_sanitization() {
        let s = SettingsState::default();
        assert!(!s.general.follow_windows_theme);
        assert_eq!(s.general.scenario_profile, "normal");
        assert!(!s.general.auto_gaming_mode);
        assert_eq!(s.general.spotlight_hotkey, "ctrl_space");

        let migrated = migrate_settings(json!({
            "general": {
                "followWindowsTheme": true,
                "scenarioProfile": "bogus",
                "autoGamingMode": true,
                "spotlightHotkey": "win_only"
            }
        }));
        assert!(migrated.general.follow_windows_theme);
        assert_eq!(migrated.general.scenario_profile, "normal");
        assert!(migrated.general.auto_gaming_mode);
        assert_eq!(migrated.general.spotlight_hotkey, "ctrl_space");

        let valid = migrate_settings(json!({
            "general": {
                "scenarioProfile": "gaming",
                "spotlightHotkey": "alt_space"
            }
        }));
        assert_eq!(valid.general.scenario_profile, "gaming");
        assert_eq!(valid.general.spotlight_hotkey, "alt_space");
    }

    #[test]
    fn export_and_import_settings_json_roundtrip() {
        let pid = std::process::id();
        let store_path = std::env::temp_dir().join(format!("neux_exp_store_{pid}.json"));
        let backup_path = std::env::temp_dir().join(format!("neux_exp_backup_{pid}.json"));
        let _ = fs::remove_file(&store_path);
        let _ = fs::remove_file(&backup_path);

        let store = SettingsStore::open_at(store_path.clone());
        store
            .update_patch(json!({
                "general": {
                    "followWindowsTheme": true,
                    "scenarioProfile": "work",
                    "autoGamingMode": true,
                    "spotlightHotkey": "ctrl_alt_l"
                }
            }))
            .expect("patch");
        store.export_to_path(&backup_path).expect("export");
        assert!(backup_path.exists());

        store.reset().expect("reset");
        assert_eq!(store.get().general.scenario_profile, "normal");

        let imported = store.import_from_path(&backup_path).expect("import");
        assert!(imported.general.follow_windows_theme);
        assert_eq!(imported.general.scenario_profile, "work");
        assert!(imported.general.auto_gaming_mode);
        assert_eq!(imported.general.spotlight_hotkey, "ctrl_alt_l");
        assert_eq!(store.get(), imported);

        let _ = fs::remove_file(&store_path);
        let _ = fs::remove_file(&backup_path);
    }

    #[test]
    fn music_compact_lyrics_defaults_true_when_absent() {
        let parsed: MusicSettings =
            serde_json::from_str(r#"{"showLyrics":true,"lyricsEarlier":0.6}"#).unwrap();
        assert!(parsed.show_lyrics);
        assert!(parsed.compact_lyrics);
    }

    #[test]
    fn appearance_glass_defaults_and_sanitization() {
        let defaults = AppearanceSettings::default();
        assert!(defaults.glass);
        assert_eq!(defaults.glass_style, "regular");

        // Backward-compatible deserialize when `glassStyle` is missing in legacy JSON.
        let legacy: AppearanceSettings =
            serde_json::from_str(r#"{"notchStyle":"floating","glass":true,"glassTint":70}"#)
                .unwrap();
        assert_eq!(legacy.glass_style, "regular");

        // Valid "clear" persists through migration/sanitization.
        let clear = migrate_settings(json!({
            "appearance": { "glassStyle": "clear" }
        }));
        assert_eq!(clear.appearance.glass_style, "clear");

        // Invalid glassStyle falls back to "regular".
        let invalid = migrate_settings(json!({
            "appearance": { "glassStyle": "frosted_invalid" }
        }));
        assert_eq!(invalid.appearance.glass_style, "regular");
    }

    #[test]
    fn migrate_legacy_dir_copies_files_and_is_noop_when_target_exists() {
        let base = std::env::temp_dir().join(format!("neux_migrate_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let legacy = base.join("XarrIsland");
        let target = base.join("Neux");

        fs::create_dir_all(legacy.join("data").join("shelf")).unwrap();
        fs::write(legacy.join("settings.json"), r#"{"general":{"size":"130"}}"#).unwrap();
        fs::write(legacy.join("ai.key.bin"), b"encrypted-key-bytes").unwrap();
        fs::write(legacy.join("data").join("notes.json"), r#"[{"text":"hi"}]"#).unwrap();
        fs::write(
            legacy.join("data").join("shelf").join("item.neuxtext"),
            "hello",
        )
        .unwrap();

        migrate_legacy_dir(&legacy, &target);

        assert_eq!(
            fs::read_to_string(target.join("settings.json")).unwrap(),
            r#"{"general":{"size":"130"}}"#
        );
        assert_eq!(
            fs::read(target.join("ai.key.bin")).unwrap(),
            b"encrypted-key-bytes"
        );
        assert_eq!(
            fs::read_to_string(target.join("data").join("notes.json")).unwrap(),
            r#"[{"text":"hi"}]"#
        );
        assert_eq!(
            fs::read_to_string(target.join("data").join("shelf").join("item.neuxtext")).unwrap(),
            "hello"
        );
        // Legacy directory must remain intact.
        assert!(legacy.join("settings.json").exists());

        // Second call when target/settings.json already exists must be a no-op.
        fs::write(target.join("settings.json"), r#"{"general":{"size":"150"}}"#).unwrap();
        fs::write(legacy.join("data").join("extra.json"), "should-not-copy").unwrap();
        migrate_legacy_dir(&legacy, &target);
        assert_eq!(
            fs::read_to_string(target.join("settings.json")).unwrap(),
            r#"{"general":{"size":"150"}}"#
        );
        assert!(!target.join("data").join("extra.json").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn schema_v1_to_v2_migration_handles_hidden_pages() {
        let expected_hidden: Vec<String> = DEFAULT_HIDDEN_PAGES
            .iter()
            .map(|p| (*p).to_string())
            .collect();

        // 1) Legacy schemaVersion: 1 with hidden: [] migrates to schemaVersion: 2 + DEFAULT_HIDDEN_PAGES.
        let v1_empty = migrate_settings(json!({
            "schemaVersion": 1,
            "pages": { "hidden": [] }
        }));
        assert_eq!(v1_empty.schema_version, 2);
        assert_eq!(v1_empty.pages.hidden, expected_hidden);

        // 2) Legacy schemaVersion: 1 with custom hidden: ["water"] preserves ["water"] and bumps to 2.
        let v1_custom = migrate_settings(json!({
            "schemaVersion": 1,
            "pages": { "hidden": ["water"] }
        }));
        assert_eq!(v1_custom.schema_version, 2);
        assert_eq!(v1_custom.pages.hidden, vec!["water".to_string()]);

        // 3) schemaVersion: 2 with hidden: [] stays hidden: [].
        let v2_empty = migrate_settings(json!({
            "schemaVersion": 2,
            "pages": { "hidden": [] }
        }));
        assert_eq!(v2_empty.schema_version, 2);
        assert!(v2_empty.pages.hidden.is_empty());

        // 4) SettingsStore::open_at persists v1 -> v2 migration immediately to disk.
        let tmp = std::env::temp_dir().join(format!(
            "neux_store_v1_migrate_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        fs::write(&tmp, r#"{"schemaVersion":1,"pages":{"hidden":[]}}"#).unwrap();
        let store = SettingsStore::open_at(tmp.clone());
        assert_eq!(store.get().schema_version, 2);
        assert_eq!(store.get().pages.hidden, expected_hidden);
        let disk_raw: Value =
            serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(
            disk_raw.get("schemaVersion").and_then(|v| v.as_u64()),
            Some(2)
        );
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn island_enabled_and_dock_config_defaults_and_taskbar_alias() {
        let s = SettingsState::default();
        assert!(s.general.island_enabled);
        assert!(!s.dock.enabled);
        assert_eq!(s.dock.edge, neux_dock::DockEdge::Bottom);
        assert!(!s.dock.alt_tab_switcher);
        assert_eq!(s.dock.bar_size, 52.0);
        assert_eq!(s.dock.floating_margin, 10.0);
        assert!(s.dock.widgets.media_pill);
        assert!(s.dock.widgets.spotlight);
        assert!(s.dock.widgets.audio_wave);
        assert!(s.dock.widgets.detachable_lyrics);
        assert!(!s.dock.widgets.weather);
        assert!(!s.dock.widgets.file_shelf);
        assert!(!s.dock.widgets.calendar_agenda);
        assert!(!s.dock.widgets.ask_neux);
        assert!(!s.dock.widgets.workspaces);

        let migrated = migrate_settings(json!({
            "schemaVersion": 2,
            "general": { "islandEnabled": false },
            "taskbar": {
                "enabled": true,
                "edge": "left",
                "bar_size": 120.0
            }
        }));
        assert!(!migrated.general.island_enabled);
        assert!(migrated.dock.enabled);
        assert_eq!(migrated.dock.edge, neux_dock::DockEdge::Left);
        assert_eq!(migrated.dock.bar_size, 80.0); // clamped
        assert!(!migrated.dock.alt_tab_switcher);
    }

    #[test]
    fn profile_and_photo_gif_fields_default_and_roundtrip() {
        let legacy = migrate_settings(json!({ "schemaVersion": 2, "general": {} }));
        assert_eq!(legacy.general.profile_name, "");
        assert_eq!(legacy.general.profile_avatar_path, "");
        assert_eq!(legacy.general.photo_gif_path, "");
        assert!(!legacy.general.photo_gif_enabled);

        let populated = migrate_settings(json!({
            "schemaVersion": 2,
            "general": {
                "profileName": "Alex",
                "profileAvatarPath": "C:\\Users\\Alex\\avatar.png",
                "photoGifPath": "C:\\Users\\Alex\\cat.gif",
                "photoGifEnabled": true
            }
        }));
        assert_eq!(populated.general.profile_name, "Alex");
        assert_eq!(populated.general.profile_avatar_path, "C:\\Users\\Alex\\avatar.png");
        assert_eq!(populated.general.photo_gif_path, "C:\\Users\\Alex\\cat.gif");
        assert!(populated.general.photo_gif_enabled);
    }

    #[test]
    fn updates_settings_defaults_to_popup_and_persists_skipped_version() {
        let def = UpdatesSettings::default();
        assert!(def.auto_check);
        assert!(!def.auto_install);
        assert_eq!(def.channel, "stable");
        assert_eq!(def.skipped_version, "");

        let migrated = migrate_settings(json!({
            "schemaVersion": 2,
            "updates": {
                "skippedVersion": "1.2.1"
            }
        }));
        assert_eq!(migrated.updates.skipped_version, "1.2.1");
        assert!(!migrated.updates.auto_install);
    }

    #[test]
    fn appearance_font_family_defaults_to_geist_and_roundtrips() {
        let def = AppearanceSettings::default();
        assert_eq!(def.font_family, "geist");

        let legacy = migrate_settings(json!({ "schemaVersion": 2, "appearance": {} }));
        assert_eq!(legacy.appearance.font_family, "geist");

        let custom = migrate_settings(json!({
            "schemaVersion": 2,
            "appearance": { "fontFamily": "sf_pro" }
        }));
        assert_eq!(custom.appearance.font_family, "sf_pro");
    }

    #[test]
    fn ask_settings_provider_fields_default_for_legacy_json() {
        let def = AskXarrSettings::default();
        assert_eq!(def.provider, "gemini");
        assert_eq!(def.ollama_url, "http://localhost:11434");
        assert_eq!(def.ollama_model, "llama3.2");
        assert_eq!(def.openai_url, "https://api.openai.com/v1");
        assert_eq!(def.openai_model, "gpt-4o-mini");

        let legacy = migrate_settings(json!({
            "schemaVersion": 2,
            "askXarr": {
                "translateFrom": "id",
                "translateTo": "en",
                "model": "gemini-2.5-pro"
            }
        }));
        assert_eq!(legacy.ask_xarr.translate_from, "id");
        assert_eq!(legacy.ask_xarr.model, "gemini-2.5-pro");
        assert_eq!(legacy.ask_xarr.provider, "gemini");
        assert_eq!(legacy.ask_xarr.ollama_url, "http://localhost:11434");
        assert_eq!(legacy.ask_xarr.ollama_model, "llama3.2");
        assert_eq!(legacy.ask_xarr.openai_url, "https://api.openai.com/v1");
        assert_eq!(legacy.ask_xarr.openai_model, "gpt-4o-mini");
    }

    #[test]
    fn ask_settings_provider_fields_sanitize_and_roundtrip() {
        let invalid = migrate_settings(json!({
            "schemaVersion": 2,
            "askXarr": {
                "provider": "bogus",
                "model": "  ",
                "ollamaUrl": "  ",
                "ollamaModel": "",
                "openaiUrl": " ",
                "openaiModel": ""
            }
        }));
        assert_eq!(invalid.ask_xarr.provider, "gemini");
        assert_eq!(invalid.ask_xarr.model, "gemini-2.5-flash");
        assert_eq!(invalid.ask_xarr.ollama_url, "http://localhost:11434");
        assert_eq!(invalid.ask_xarr.ollama_model, "llama3.2");
        assert_eq!(invalid.ask_xarr.openai_url, "https://api.openai.com/v1");
        assert_eq!(invalid.ask_xarr.openai_model, "gpt-4o-mini");

        let custom = migrate_settings(json!({
            "schemaVersion": 2,
            "askXarr": {
                "provider": " Ollama ",
                "ollamaUrl": " http://192.168.1.5:11434 ",
                "ollamaModel": " qwen2.5 ",
                "openaiUrl": "http://localhost:1234/v1",
                "openaiModel": "local-model"
            }
        }));
        assert_eq!(custom.ask_xarr.provider, "ollama");
        assert_eq!(custom.ask_xarr.ollama_url, "http://192.168.1.5:11434");
        assert_eq!(custom.ask_xarr.ollama_model, "qwen2.5");
        assert_eq!(custom.ask_xarr.openai_url, "http://localhost:1234/v1");
        assert_eq!(custom.ask_xarr.openai_model, "local-model");

        let json = serde_json::to_value(&custom.ask_xarr).unwrap();
        assert_eq!(json["provider"], "ollama");
        assert_eq!(json["ollamaUrl"], "http://192.168.1.5:11434");
        assert_eq!(json["ollamaModel"], "qwen2.5");
        assert_eq!(json["openaiUrl"], "http://localhost:1234/v1");
        assert_eq!(json["openaiModel"], "local-model");
    }

    #[test]
    fn migrate_settings_handles_corrupt_non_object_and_partial_input() {
        // Non-object roots and wrong field types fall back to defaults without panicking.
        assert_eq!(migrate_settings(Value::Null), SettingsState::default());
        assert_eq!(migrate_settings(json!([1, 2, 3])), SettingsState::default());
        assert_eq!(migrate_settings(json!("not an object")), SettingsState::default());
        assert_eq!(migrate_settings(json!(42)), SettingsState::default());
        assert_eq!(
            migrate_settings(json!({ "schemaVersion": 2, "general": { "minimal": "not-a-bool" } })),
            SettingsState::default()
        );
        assert_eq!(migrate_settings(json!({})), SettingsState::default());

        // Partial objects keep defaults for every missing section/field.
        let partial = migrate_settings(json!({
            "schemaVersion": 2,
            "hud": { "volume": false },
            "water": { "goalMl": 3000 }
        }));
        assert!(!partial.hud.volume);
        assert!(partial.hud.brightness);
        assert_eq!(partial.hud.volume_step, 2);
        assert_eq!(partial.water.goal_ml, 3000);
        assert_eq!(partial.water.bottle_ml, 250);
        assert_eq!(partial.general.size, "auto");
        assert_eq!(partial.pages.order.len(), 10);
        assert_eq!(partial.shortcuts.tiles.len(), 8);
    }

    #[test]
    fn migrate_settings_ignores_unknown_fields() {
        let migrated = migrate_settings(json!({
            "schemaVersion": 2,
            "futureSection": { "enabled": true },
            "general": { "minimal": false, "size": "130", "unknownFlag": true },
            "appearance": { "glassTint": 40, "unknownThing": "x" },
            "dock": {
                "enabled": true,
                "futureDockField": 123,
                "glass": { "frost": 0.5, "futureGlassField": true }
            }
        }));
        assert!(!migrated.general.minimal);
        assert_eq!(migrated.general.size, "130");
        assert_eq!(migrated.appearance.glass_tint, 40);
        assert!(migrated.dock.enabled);
        assert_eq!(migrated.dock.glass.frost, 0.5);
        assert_eq!(migrated.dock.glass.opacity, 0.86);
        assert_eq!(migrated.dock.bar_size, 52.0);
    }

    #[test]
    fn migrate_settings_schema_version_upgrade_edge_cases() {
        let expected_hidden: Vec<String> = DEFAULT_HIDDEN_PAGES
            .iter()
            .map(|p| (*p).to_string())
            .collect();

        // Missing, zero, negative, string and float versions all count as legacy (< 2).
        for raw in [
            json!({ "pages": { "hidden": [] } }),
            json!({ "schemaVersion": 0, "pages": { "hidden": [] } }),
            json!({ "schemaVersion": -1, "pages": { "hidden": [] } }),
            json!({ "schemaVersion": "2", "pages": { "hidden": [] } }),
            json!({ "schemaVersion": 2.5, "pages": { "hidden": [] } }),
            json!({ "schemaVersion": null, "pages": { "hidden": [] } }),
        ] {
            let m = migrate_settings(raw);
            assert_eq!(m.schema_version, CURRENT_SCHEMA_VERSION);
            assert_eq!(m.pages.hidden, expected_hidden);
        }

        // A future schema version is clamped back to the current version and keeps hidden pages.
        let future = migrate_settings(json!({
            "schemaVersion": 99,
            "pages": { "hidden": [] }
        }));
        assert_eq!(future.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(future.pages.hidden.is_empty());
    }

    #[test]
    fn sanitize_settings_clamps_numeric_ranges() {
        let clamped = migrate_settings(json!({
            "schemaVersion": 2,
            "appearance": { "glassTint": 255, "cornerRadiusScale": 9.0 },
            "shelf": { "clipboardMax": 1 },
            "dock": {
                "bar_size": 10.0,
                "floating_margin": 100.0,
                "magnification_scale": 0.5,
                "glass": {
                    "frost": -1.0,
                    "refraction": 2.0,
                    "clarity": 3.0,
                    "rim_intensity": -0.5,
                    "vibrancy": 2.0,
                    "opacity": 0.0
                }
            }
        }));
        assert_eq!(clamped.appearance.glass_tint, 100);
        assert_eq!(clamped.appearance.corner_radius_scale, 2.0);
        assert_eq!(clamped.shelf.clipboard_max, 5);
        assert_eq!(clamped.dock.bar_size, 36.0);
        assert_eq!(clamped.dock.floating_margin, 32.0);
        assert_eq!(clamped.dock.magnification_scale, 1.0);
        assert_eq!(clamped.dock.glass.frost, 0.0);
        assert_eq!(clamped.dock.glass.refraction, 1.0);
        assert_eq!(clamped.dock.glass.clarity, 1.0);
        assert_eq!(clamped.dock.glass.rim_intensity, 0.0);
        assert_eq!(clamped.dock.glass.vibrancy, 1.0);
        assert_eq!(clamped.dock.glass.opacity, 0.2);

        let low = migrate_settings(json!({
            "schemaVersion": 2,
            "appearance": { "glassTint": 0, "cornerRadiusScale": 0.1 },
            "shelf": { "clipboardMax": 100 },
            "dock": {
                "bar_size": 120.0,
                "floating_margin": -5.0,
                "magnification_scale": 3.0,
                "glass": { "opacity": 5.0 }
            }
        }));
        assert_eq!(low.appearance.glass_tint, 0);
        assert_eq!(low.appearance.corner_radius_scale, 0.5);
        assert_eq!(low.shelf.clipboard_max, 50);
        assert_eq!(low.dock.bar_size, 80.0);
        assert_eq!(low.dock.floating_margin, 0.0);
        assert_eq!(low.dock.magnification_scale, 2.2);
        assert_eq!(low.dock.glass.opacity, 1.0);

        let in_range = migrate_settings(json!({
            "schemaVersion": 2,
            "appearance": { "glassTint": 63, "cornerRadiusScale": 1.25 },
            "shelf": { "clipboardMax": 25 },
            "dock": {
                "bar_size": 60.0,
                "floating_margin": 12.0,
                "magnification_scale": 1.6,
                "glass": { "frost": 0.4, "opacity": 0.75 }
            }
        }));
        assert_eq!(in_range.appearance.glass_tint, 63);
        assert_eq!(in_range.appearance.corner_radius_scale, 1.25);
        assert_eq!(in_range.shelf.clipboard_max, 25);
        assert_eq!(in_range.dock.bar_size, 60.0);
        assert_eq!(in_range.dock.floating_margin, 12.0);
        assert_eq!(in_range.dock.magnification_scale, 1.6);
        assert_eq!(in_range.dock.glass.frost, 0.4);
        assert_eq!(in_range.dock.glass.opacity, 0.75);
    }

    #[test]
    fn sanitize_settings_dedupes_pages_and_truncates_tiles() {
        let m = migrate_settings(json!({
            "schemaVersion": 2,
            "pages": {
                "order": ["music", "music", "bogus", "shelf", "shelf"],
                "hidden": ["water"]
            },
            "shortcuts": {
                "tiles": ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]
            }
        }));
        assert_eq!(m.pages.order.len(), 10);
        assert_eq!(m.pages.order[0], "music");
        assert_eq!(m.pages.order[1], "shortcuts");
        assert_eq!(m.pages.order[2], "shelf");
        assert!(!m.pages.order.iter().any(|p| p == "bogus"));
        let mut unique = m.pages.order.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 10);
        assert_eq!(m.pages.hidden, vec!["water".to_string()]);
        assert_eq!(m.shortcuts.tiles, vec!["a", "b", "c", "d", "e", "f", "g", "h"]);

        // "shortcuts" hidden but absent from order is appended at the end, not duplicated.
        let hidden_only = migrate_settings(json!({
            "schemaVersion": 2,
            "pages": {
                "order": ["music", "shelf", "notes", "pomodoro", "todo", "water", "today", "widgets", "prayer"],
                "hidden": ["shortcuts"]
            }
        }));
        assert_eq!(hidden_only.pages.order.len(), 10);
        assert_eq!(hidden_only.pages.order[9], "shortcuts");
        assert_eq!(hidden_only.pages.hidden, vec!["shortcuts".to_string()]);
    }

    #[test]
    fn store_open_at_recovers_from_corrupt_and_non_object_files() {
        let pid = std::process::id();
        let corrupt_path = std::env::temp_dir().join(format!("neux_store_corrupt_{pid}.json"));
        let _ = fs::remove_file(&corrupt_path);
        fs::write(&corrupt_path, "{ this is not valid json").unwrap();

        let store = SettingsStore::open_at(corrupt_path.clone());
        assert_eq!(store.get(), SettingsState::default());
        // Corrupt file is left untouched until the next successful write.
        assert_eq!(fs::read_to_string(&corrupt_path).unwrap(), "{ this is not valid json");
        let recovered = store
            .update_patch(json!({ "general": { "minimal": false } }))
            .expect("patch after corrupt load");
        assert!(!recovered.general.minimal);
        let reloaded = SettingsStore::open_at(corrupt_path.clone()).get();
        assert_eq!(reloaded, recovered);
        let _ = fs::remove_file(&corrupt_path);

        let array_path = std::env::temp_dir().join(format!("neux_store_array_{pid}.json"));
        let _ = fs::remove_file(&array_path);
        fs::write(&array_path, "[1,2,3]").unwrap();
        let array_store = SettingsStore::open_at(array_path.clone());
        assert_eq!(array_store.get(), SettingsState::default());
        let disk: Value = serde_json::from_str(&fs::read_to_string(&array_path).unwrap()).unwrap();
        assert!(disk.is_object());
        assert_eq!(disk.get("schemaVersion").and_then(|v| v.as_u64()), Some(2));
        let _ = fs::remove_file(&array_path);

        let legacy_path = std::env::temp_dir().join(format!("neux_store_legacy_{pid}.json"));
        let _ = fs::remove_file(&legacy_path);
        fs::write(&legacy_path, r#"{"general":{"size":"150"}}"#).unwrap();
        let legacy_store = SettingsStore::open_at(legacy_path.clone());
        assert_eq!(legacy_store.get().schema_version, 2);
        assert_eq!(legacy_store.get().general.size, "150");
        let disk: Value = serde_json::from_str(&fs::read_to_string(&legacy_path).unwrap()).unwrap();
        assert_eq!(disk.get("schemaVersion").and_then(|v| v.as_u64()), Some(2));
        let _ = fs::remove_file(&legacy_path);
    }

    #[test]
    fn store_import_rejects_invalid_files_and_keeps_state() {
        let pid = std::process::id();
        let store_path = std::env::temp_dir().join(format!("neux_store_import_{pid}.json"));
        let bad_json = std::env::temp_dir().join(format!("neux_import_bad_json_{pid}.json"));
        let array_json = std::env::temp_dir().join(format!("neux_import_array_{pid}.json"));
        let partial_json = std::env::temp_dir().join(format!("neux_import_partial_{pid}.json"));
        let legacy_json = std::env::temp_dir().join(format!("neux_import_legacy_{pid}.json"));
        for p in [&store_path, &bad_json, &array_json, &partial_json, &legacy_json] {
            let _ = fs::remove_file(p);
        }

        let store = SettingsStore::open_at(store_path.clone());
        let patched = store
            .update_patch(json!({
                "general": { "scenarioProfile": "work" },
                "appearance": { "glassTint": 42 }
            }))
            .expect("patch");
        assert_eq!(patched.general.scenario_profile, "work");
        assert_eq!(patched.appearance.glass_tint, 42);

        let missing = std::env::temp_dir().join(format!("neux_import_missing_{pid}.json"));
        let _ = fs::remove_file(&missing);
        let err = store.import_from_path(&missing).expect_err("missing file");
        assert!(err.contains("read import file failed"), "{err}");
        assert_eq!(store.get(), patched);

        fs::write(&bad_json, "{ nope").unwrap();
        let err = store.import_from_path(&bad_json).expect_err("invalid json");
        assert!(err.contains("invalid JSON file"), "{err}");
        assert_eq!(store.get(), patched);

        fs::write(&array_json, "[1,2,3]").unwrap();
        let err = store.import_from_path(&array_json).expect_err("array root");
        assert_eq!(err, "settings JSON root must be an object");
        assert_eq!(store.get(), patched);

        fs::write(&partial_json, r#"{"schemaVersion":2,"general":{"profileName":"Imported"}}"#).unwrap();
        let imported = store.import_from_path(&partial_json).expect("partial import");
        assert_eq!(imported.general.profile_name, "Imported");
        assert_eq!(imported.general.scenario_profile, "normal");
        assert_eq!(imported.appearance.glass_tint, 85);
        assert_eq!(store.get(), imported);
        assert_eq!(SettingsStore::open_at(store_path.clone()).get(), imported);

        fs::write(
            &legacy_json,
            r#"{"schemaVersion":0,"appearance":{"glassTint":255,"cornerRadiusScale":9.0},"general":{"scenarioProfile":"bogus","spotlightHotkey":"nope"},"shelf":{"clipboardMax":1},"dock":{"bar_size":5.0,"glass":{"opacity":0.0}}}"#,
        )
        .unwrap();
        let sanitized = store.import_from_path(&legacy_json).expect("legacy import");
        assert_eq!(sanitized.schema_version, 2);
        assert_eq!(sanitized.appearance.glass_tint, 100);
        assert_eq!(sanitized.appearance.corner_radius_scale, 2.0);
        assert_eq!(sanitized.general.scenario_profile, "normal");
        assert_eq!(sanitized.general.spotlight_hotkey, "ctrl_space");
        assert_eq!(sanitized.shelf.clipboard_max, 5);
        assert_eq!(sanitized.dock.bar_size, 36.0);
        assert_eq!(sanitized.dock.glass.opacity, 0.2);
        assert_eq!(sanitized.pages.hidden.len(), DEFAULT_HIDDEN_PAGES.len());
        assert_eq!(SettingsStore::open_at(store_path.clone()).get(), sanitized);

        for p in [&store_path, &bad_json, &array_json, &partial_json, &legacy_json] {
            let _ = fs::remove_file(p);
        }
    }

    #[test]
    fn store_reset_persists_defaults_and_export_creates_parent_dirs() {
        let pid = std::process::id();
        let base = std::env::temp_dir().join(format!("neux_store_reset_{pid}"));
        let _ = fs::remove_dir_all(&base);
        let store_path = base.join("settings.json");
        let export_path = base.join("nested").join("backup").join("settings-export.json");

        let store = SettingsStore::open_at(store_path.clone());
        store
            .update_patch(json!({
                "general": { "minimal": false, "scenarioProfile": "gaming" },
                "appearance": { "glassTint": 30 }
            }))
            .expect("patch");
        store.export_to_path(&export_path).expect("export creates dirs");
        assert!(export_path.exists());
        let exported: SettingsState =
            serde_json::from_str(&fs::read_to_string(&export_path).unwrap()).unwrap();
        assert_eq!(exported, store.get());
        assert!(!exported.general.minimal);
        assert_eq!(exported.general.scenario_profile, "gaming");

        let reset = store.reset().expect("reset");
        assert_eq!(reset, SettingsState::default());
        assert_eq!(store.get(), SettingsState::default());
        assert_eq!(SettingsStore::open_at(store_path.clone()).get(), SettingsState::default());
        let disk: Value = serde_json::from_str(&fs::read_to_string(&store_path).unwrap()).unwrap();
        assert_eq!(disk.get("schemaVersion").and_then(|v| v.as_u64()), Some(2));

        // Reset recreates the settings file if it was removed externally.
        fs::remove_file(&store_path).unwrap();
        assert!(!store_path.exists());
        let reset_again = store.reset().expect("reset recreates file");
        assert_eq!(reset_again, SettingsState::default());
        assert!(store_path.exists());
        assert_eq!(SettingsStore::open_at(store_path.clone()).get(), SettingsState::default());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn export_import_roundtrip_preserves_all_sections() {
        let pid = std::process::id();
        let base = std::env::temp_dir().join(format!("neux_store_full_roundtrip_{pid}"));
        let _ = fs::remove_dir_all(&base);
        let store_path = base.join("settings.json");
        let backup_path = base.join("backup.json");

        let store = SettingsStore::open_at(store_path.clone());
        let patched = store
            .update_patch(json!({
                "general": {
                    "profileName": "V",
                    "scenarioProfile": "work",
                    "spotlightHotkey": "alt_space",
                    "followWindowsTheme": true
                },
                "display": {
                    "monitorMode": "specific",
                    "specificMonitorId": "MON-1",
                    "offsetX": 12,
                    "offsetY": -8
                },
                "appearance": {
                    "glassTint": 55,
                    "cornerRadiusScale": 1.25,
                    "fontFamily": "sf_pro"
                },
                "pages": {
                    "order": ["widgets", "music", "shortcuts", "shelf", "notes", "pomodoro", "todo", "water", "today", "prayer"],
                    "hidden": ["water", "prayer"]
                },
                "shortcuts": {
                    "tiles": ["ask", "ocr", "color_picker", "mirror", "caffeine", "timer_5m", "mute", "settings"]
                },
                "hud": { "volume": false, "volumeStep": 5 },
                "music": { "lyricsEarlier": 1.0, "compactLyrics": false },
                "shelf": { "clipboardMax": 30 },
                "pomodoro": { "focusMin": 50, "shortBreakMin": 10, "longBreakMin": 20 },
                "todo": { "snoozeMin": 15, "calendarIcsUrl": "https://example.com/cal.ics" },
                "water": { "goalMl": 3000, "bottleMl": 500, "startHour": 7, "endHour": 23 },
                "today": { "notifications": false, "notificationPreview": false },
                "widgets": {
                    "left": "clock",
                    "right": "weather",
                    "worldClockCities": ["Asia/Jakarta"],
                    "countdownEvent": "ramadan"
                },
                "prayer": {
                    "city": "Bandung",
                    "lat": -6.9175,
                    "lon": 107.6191,
                    "adjustments": { "subuh": 2, "dzuhur": -1 }
                },
                "askXarr": { "translateFrom": "id", "translateTo": "en", "model": "gemini-2.5-pro" },
                "updates": {
                    "autoCheck": false,
                    "autoInstall": true,
                    "channel": "beta",
                    "skippedVersion": "1.2.0"
                },
                "dock": {
                    "enabled": true,
                    "edge": "left",
                    "bar_size": 64.0,
                    "floating_margin": 16.0,
                    "magnification_scale": 1.8,
                    "glass": { "frost": 0.5, "opacity": 0.9 },
                    "widgets": { "weather": true, "clock_24h": true }
                }
            }))
            .expect("patch all sections");
        assert_eq!(patched.pages.order[0], "widgets");
        assert_eq!(patched.pages.hidden, vec!["water".to_string(), "prayer".to_string()]);
        assert!(patched.dock.enabled);
        assert_eq!(patched.dock.edge, neux_dock::DockEdge::Left);
        assert!(patched.dock.widgets.weather);
        assert!(patched.dock.widgets.clock_24h);
        assert_eq!(patched.prayer.adjustments.subuh, 2);
        assert_eq!(patched.prayer.adjustments.dzuhur, -1);

        store.export_to_path(&backup_path).expect("export");
        store.reset().expect("reset");
        assert_eq!(store.get(), SettingsState::default());

        let imported = store.import_from_path(&backup_path).expect("import");
        assert_eq!(imported, patched);
        assert_eq!(store.get(), patched);
        assert_eq!(SettingsStore::open_at(store_path.clone()).get(), patched);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn apply_theme_updates_only_dock_glass_and_preserves_custom_icons() {
        let tmp = std::env::temp_dir().join(format!(
            "neux_settings_apply_theme_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let store = SettingsStore::open_at(tmp.clone());
        store
            .update_patch(json!({
                "general": {"minimal": false},
                "dock": {
                    "enabled": true,
                    "glass": {
                        "custom_start_icon": "C:\\icons\\start.png",
                        "custom_app_icons": {"notepad": "C:\\icons\\notepad.png"}
                    }
                }
            }))
            .unwrap();

        let theme = neux_dock::themes::parse_theme_file(
            &json!({
                "format": "neux-theme",
                "version": 1,
                "theme": "ocean_glass",
                "frost": 0.3,
                "refraction": 0.4,
                "clarity": 0.5,
                "rim_intensity": 0.6,
                "vibrancy": 0.7,
                "opacity": 0.8,
                "accent_hex": "#aabbcc"
            })
            .to_string(),
        )
        .unwrap();

        let updated = store.apply_theme(&theme).unwrap();
        assert_eq!(updated.dock.glass.theme, neux_dock::DockThemePreset::OceanGlass);
        assert_eq!(updated.dock.glass.frost, 0.3);
        assert_eq!(updated.dock.glass.refraction, 0.4);
        assert_eq!(updated.dock.glass.clarity, 0.5);
        assert_eq!(updated.dock.glass.rim_intensity, 0.6);
        assert_eq!(updated.dock.glass.vibrancy, 0.7);
        assert_eq!(updated.dock.glass.opacity, 0.8);
        assert_eq!(updated.dock.glass.accent_hex, "#AABBCC");
        assert_eq!(
            updated.dock.glass.custom_start_icon.as_deref(),
            Some("C:\\icons\\start.png")
        );
        assert_eq!(
            updated
                .dock
                .glass
                .custom_app_icons
                .get("notepad")
                .map(String::as_str),
            Some("C:\\icons\\notepad.png")
        );
        assert!(updated.dock.enabled);
        assert!(!updated.general.minimal);
        assert_eq!(SettingsStore::open_at(tmp.clone()).get(), updated);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn apply_theme_respects_store_opacity_floor() {
        let tmp = std::env::temp_dir().join(format!(
            "neux_settings_apply_theme_opacity_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let store = SettingsStore::open_at(tmp.clone());
        let mut theme =
            neux_dock::themes::ThemeFile::from_glass(&neux_dock::DockGlassConfig::default(), None);
        theme.opacity = 0.05;
        let updated = store.apply_theme(&theme).unwrap();
        assert_eq!(updated.dock.glass.opacity, 0.2);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn music_lyrics_settings_defaults_legacy_and_sanitize() {
        let defaults = MusicSettings::default();
        assert_eq!(defaults.lyrics_display_mode, "both");
        assert!(defaults.romanize_japanese);
        assert!(defaults.romanize_korean);
        assert_eq!(defaults.lyrics_line_order, "originalTop");
        assert_eq!(defaults.lyrics_offset_ms, 0);
        assert!(defaults.track_offsets.is_empty());
        assert!(defaults.strict_duration_match);
        assert_eq!(defaults.duration_tolerance_secs, 5);
        assert!(defaults.unsynced_fallback);
        assert_eq!(defaults.romaji_opacity_pct, 75);

        let legacy: MusicSettings =
            serde_json::from_str(r#"{"showLyrics":true,"lyricsEarlier":0.6}"#).unwrap();
        assert_eq!(legacy.lyrics_display_mode, "both");
        assert!(legacy.romanize_japanese);
        assert!(legacy.romanize_korean);
        assert_eq!(legacy.lyrics_line_order, "originalTop");
        assert_eq!(legacy.lyrics_offset_ms, 0);
        assert!(legacy.track_offsets.is_empty());
        assert!(legacy.strict_duration_match);
        assert_eq!(legacy.duration_tolerance_secs, 5);
        assert!(legacy.unsynced_fallback);
        assert_eq!(legacy.romaji_opacity_pct, 75);

        let roundtrip: MusicSettings =
            serde_json::from_str(&serde_json::to_string(&defaults).unwrap()).unwrap();
        assert_eq!(roundtrip, defaults);

        let high = migrate_settings(json!({
            "schemaVersion": 2,
            "music": {
                "lyricsDisplayMode": "bogus",
                "lyricsLineOrder": "bogus",
                "lyricsOffsetMs": 99999,
                "durationToleranceSecs": 0,
                "romajiOpacityPct": 999,
                "trackOffsets": { "a": 9000, "b": -9000, "": 5 }
            }
        }));
        assert_eq!(high.music.lyrics_display_mode, "both");
        assert_eq!(high.music.lyrics_line_order, "originalTop");
        assert_eq!(high.music.lyrics_offset_ms, 3000);
        assert_eq!(high.music.duration_tolerance_secs, 1);
        assert_eq!(high.music.romaji_opacity_pct, 100);
        assert_eq!(high.music.track_offsets.get("a"), Some(&3000));
        assert_eq!(high.music.track_offsets.get("b"), Some(&-3000));
        assert!(!high.music.track_offsets.contains_key(""));

        let low = migrate_settings(json!({
            "schemaVersion": 2,
            "music": {
                "lyricsDisplayMode": "romaji",
                "lyricsLineOrder": "romajiTop",
                "lyricsOffsetMs": -99999,
                "durationToleranceSecs": 99,
                "romajiOpacityPct": 5
            }
        }));
        assert_eq!(low.music.lyrics_display_mode, "romaji");
        assert_eq!(low.music.lyrics_line_order, "romajiTop");
        assert_eq!(low.music.lyrics_offset_ms, -3000);
        assert_eq!(low.music.duration_tolerance_secs, 15);
        assert_eq!(low.music.romaji_opacity_pct, 30);

        let mut offsets = serde_json::Map::new();
        for i in 0..205 {
            offsets.insert(format!("track-{i:03}"), json!(i as i32));
        }
        let capped = migrate_settings(json!({
            "schemaVersion": 2,
            "music": { "trackOffsets": Value::Object(offsets) }
        }));
        assert_eq!(capped.music.track_offsets.len(), 200);
    }

    #[test]
    fn set_track_offset_persists_clamps_and_removes() {
        let tmp = std::env::temp_dir().join(format!(
            "neux_settings_track_offset_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let store = SettingsStore::open_at(tmp.clone());
        let updated = store.set_track_offset("track::key::214", Some(150)).unwrap();
        assert_eq!(updated.music.track_offsets.get("track::key::214"), Some(&150));
        assert_eq!(
            SettingsStore::open_at(tmp.clone())
                .get()
                .music
                .track_offsets
                .get("track::key::214"),
            Some(&150)
        );

        let clamped = store.set_track_offset("track::key::214", Some(99999)).unwrap();
        assert_eq!(clamped.music.track_offsets.get("track::key::214"), Some(&3000));
        let clamped = store.set_track_offset("track::key::214", Some(-99999)).unwrap();
        assert_eq!(clamped.music.track_offsets.get("track::key::214"), Some(&-3000));

        let removed = store.set_track_offset("track::key::214", None).unwrap();
        assert!(!removed.music.track_offsets.contains_key("track::key::214"));
        assert!(SettingsStore::open_at(tmp.clone())
            .get()
            .music
            .track_offsets
            .is_empty());
        assert!(store.set_track_offset("   ", Some(10)).is_err());
        let _ = fs::remove_file(&tmp);
    }
}
