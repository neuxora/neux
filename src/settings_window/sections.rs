//! Settings sections: declarative row tables, layout, hit-testing and JSON patch construction.
//!
//! Every control addresses a field of `SettingsState` by its JSON-pointer path (camelCase), so
//! reading and writing share one generic code path (`json_at` / `build_patch`).

use serde_json::{Map, Value};

use super::controls::{popup_option_at, popup_rect, seg_index_at, Rect};
use crate::platform::events::PreviewKind;
use crate::render::icons::Icon;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    General,
    Pages,
    Shortcuts,
    Appearance,
    Preview,
    Display,
    Hud,
    Music,
    Shelf,
    Pomodoro,
    Todo,
    Water,
    Today,
    Widgets,
    Prayer,
    AskNeux,
    About,
}

pub const SECTIONS: [Section; 17] = [
    Section::General,
    Section::Pages,
    Section::Shortcuts,
    Section::Appearance,
    Section::Preview,
    Section::Display,
    Section::Hud,
    Section::Music,
    Section::Shelf,
    Section::Pomodoro,
    Section::Todo,
    Section::Water,
    Section::Today,
    Section::Widgets,
    Section::Prayer,
    Section::AskNeux,
    Section::About,
];

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Pages => "Pages",
            Section::Shortcuts => "Shortcuts",
            Section::Appearance => "Appearance",
            Section::Preview => "Preview",
            Section::Display => "Display",
            Section::Hud => "HUD & Popups",
            Section::Music => "Music & Lyrics",
            Section::Shelf => "Shelf & Clipboard",
            Section::Pomodoro => "Pomodoro",
            Section::Todo => "To-do & Calendar",
            Section::Water => "Water",
            Section::Today => "Notifications",
            Section::Widgets => "Widgets",
            Section::Prayer => "Prayer",
            Section::AskNeux => "Ask Neux",
            Section::About => "About",
        }
    }

    /// Sidebar SF-style Direct2D vector icon.
    pub fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Settings,
            Section::Pages => Icon::Copy,
            Section::Shortcuts => Icon::Sparkle,
            Section::Appearance => Icon::Sparkle,
            Section::Preview => Icon::Play,
            Section::Display => Icon::Scan,
            Section::Hud => Icon::Volume,
            Section::Music => Icon::MusicNote,
            Section::Shelf => Icon::Folder,
            Section::Pomodoro => Icon::Timer,
            Section::Todo => Icon::CheckboxChecked,
            Section::Water => Icon::WaterDrop,
            Section::Today => Icon::Bell,
            Section::Widgets => Icon::Cloud,
            Section::Prayer => Icon::Moon,
            Section::AskNeux => Icon::Search,
            Section::About => Icon::Document,
        }
    }

    /// iOS Settings colored squircle badge background for each section.
    pub fn badge_color(self) -> Rgba {
        match self {
            Section::General => Rgba::hex(0x8E8E93, 1.0),
            Section::Pages => Rgba::hex(0x30D158, 1.0),
            Section::Shortcuts => Rgba::hex(0x30B0C7, 1.0),
            Section::Appearance => Rgba::hex(0xBF5AF2, 1.0),
            Section::Preview => Rgba::hex(0x5E5CE6, 1.0),
            Section::Display => Rgba::hex(0x0A84FF, 1.0),
            Section::Hud => Rgba::hex(0x63E6E2, 1.0),
            Section::Music => Rgba::hex(0xFF375F, 1.0),
            Section::Shelf => Rgba::hex(0x5E5CE6, 1.0),
            Section::Pomodoro => Rgba::hex(0xFF9F0A, 1.0),
            Section::Todo => Rgba::hex(0xFF453A, 1.0),
            Section::Water => Rgba::hex(0x64D2FF, 1.0),
            Section::Today => Rgba::hex(0xFF3B30, 1.0),
            Section::Widgets => Rgba::hex(0x40C8E0, 1.0),
            Section::Prayer => Rgba::hex(0xFFD60A, 1.0),
            Section::AskNeux => Rgba::hex(0x0A84FF, 1.0),
            Section::About => Rgba::hex(0x636366, 1.0),
        }
    }
}

pub type Opts = &'static [(&'static str, &'static str)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    CheckUpdates,
    InstallUpdate,
    Preview(PreviewKind),
}

/// Interactive compact-state preview modes inside the Appearance Live Liquid Glass Preview Card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PreviewMode {
    #[default]
    Idle,
    Music,
    Hud,
    Popup,
    Activity,
}

pub const PREVIEW_MODES: [PreviewMode; 5] = [
    PreviewMode::Idle,
    PreviewMode::Music,
    PreviewMode::Hud,
    PreviewMode::Popup,
    PreviewMode::Activity,
];

impl PreviewMode {
    pub fn label(self) -> &'static str {
        match self {
            PreviewMode::Idle => "Idle",
            PreviewMode::Music => "Music",
            PreviewMode::Hud => "HUD",
            PreviewMode::Popup => "Popup",
            PreviewMode::Activity => "Activity",
        }
    }

    pub fn index(self) -> usize {
        match self {
            PreviewMode::Idle => 0,
            PreviewMode::Music => 1,
            PreviewMode::Hud => 2,
            PreviewMode::Popup => 3,
            PreviewMode::Activity => 4,
        }
    }

    pub fn from_index(idx: usize) -> Option<Self> {
        PREVIEW_MODES.get(idx).copied()
    }

    /// Target `(width, height)` in logical px for the live preview island shell.
    pub fn shell_size(self) -> (f32, f32) {
        match self {
            PreviewMode::Idle => (168.0, 28.0),
            PreviewMode::Music => (216.0, 30.0),
            PreviewMode::Hud => (208.0, 30.0),
            PreviewMode::Popup => (232.0, 38.0),
            PreviewMode::Activity => (224.0, 30.0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Ctl {
    Toggle(&'static str),
    Slider {
        path: &'static str,
        min: f32,
        max: f32,
        step: f32,
        suffix: &'static str,
    },
    Seg(&'static str, Opts),
    Drop(&'static str, Opts),
    Text(&'static str, &'static str),
    /// Specific-monitor dropdown (options come from `enumerate_monitors`).
    Monitor,
    /// Drag-reorder + visibility list of the 8 pages.
    Pages,
    /// Masked Gemini API key (DPAPI only).
    ApiKey,
    /// Plain caption line (the row label is the text).
    Info,
    /// Read-only two-column key/value row inside a grouped card (label left, value right).
    KeyValue(&'static str),
    Version,
    Button(&'static str, Action),
    /// Tiny live preview of the island shape (Notch / Pill) with the glass tint.
    ShapePreview,
}

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub label: &'static str,
    pub ctl: Ctl,
    /// When `Some`, starts a new iOS Inset Grouped List card with this uppercase header
    /// (empty string starts a new card without a header).
    pub group: Option<&'static str>,
    /// Optional iOS colored squircle icon badge drawn on the left of the row label.
    pub badge: Option<(Icon, Rgba)>,
}

const fn row(label: &'static str, ctl: Ctl) -> Row {
    Row { label, ctl, group: None, badge: None }
}

const fn group_row(group: &'static str, label: &'static str, ctl: Ctl) -> Row {
    Row { label, ctl, group: Some(group), badge: None }
}

const fn badged_preview_row(
    group: Option<&'static str>,
    label: &'static str,
    btn: &'static str,
    kind: PreviewKind,
    icon: Icon,
    color: Rgba,
) -> Row {
    Row {
        label,
        ctl: Ctl::Button(btn, Action::Preview(kind)),
        group,
        badge: Some((icon, color)),
    }
}

const fn toggle(label: &'static str, path: &'static str) -> Row {
    row(label, Ctl::Toggle(path))
}

const fn group_toggle(group: &'static str, label: &'static str, path: &'static str) -> Row {
    group_row(group, label, Ctl::Toggle(path))
}

const fn slider(label: &'static str, path: &'static str, min: f32, max: f32, step: f32, suffix: &'static str) -> Row {
    row(label, Ctl::Slider { path, min, max, step, suffix })
}

const fn group_slider(
    group: &'static str,
    label: &'static str,
    path: &'static str,
    min: f32,
    max: f32,
    step: f32,
    suffix: &'static str,
) -> Row {
    group_row(group, label, Ctl::Slider { path, min, max, step, suffix })
}

pub const SIZE_OPTS: Opts = &[
    ("Auto", "auto"),
    ("Small (100%)", "100"),
    ("Medium (115%)", "115"),
    ("Large (130%)", "130"),
    ("Extra large (150%)", "150"),
];
const RING_OPTS: Opts = &[("Battery", "battery"), ("Water", "water"), ("Tasks", "tasks"), ("None", "none")];
const STYLE_OPTS: Opts = &[("Notch", "classic"), ("Pill", "floating")];
const GLASS_STYLE_OPTS: Opts = &[("Regular", "regular"), ("Clear", "clear")];
const THEME_OPTS: Opts = &[
    ("Obsidian", "obsidian"),
    ("Frost", "frost"),
    ("Midnight", "midnight"),
    ("Custom", "custom"),
];
const OPEN_OPTS: Opts = &[("Hover", "false"), ("Click", "true")];
const SPEED_OPTS: Opts = &[("Normal", "false"), ("Fast", "true")];
pub const MODE_OPTS: Opts = &[
    ("Main display", "primary"),
    ("Follow cursor", "follow_cursor"),
    ("Specific", "specific"),
];
const LEAD_OPTS: Opts = &[("Off", "0.0"), ("0.3 s", "0.3"), ("0.6 s", "0.6"), ("1 s", "1.0")];
const SNOOZE_OPTS: Opts = &[("5 min", "5"), ("10 min", "10"), ("15 min", "15")];
const WEEK_OPTS: Opts = &[("Sunday", "false"), ("Monday", "true")];
const VIEW_OPTS: Opts = &[("Month", "false"), ("Week", "true")];
const LOC_OPTS: Opts = &[("City", "city"), ("My location", "auto")];
const WIDGET_OPTS: Opts = &[
    ("This week", "this_week"),
    ("Next prayer", "next_prayer"),
    ("System Pulse", "system_pulse"),
    ("Water", "water"),
    ("Focus today", "focus_today"),
    ("World clock", "world_clock"),
    ("Battery", "battery"),
    ("Moon", "moon"),
    ("Countdown", "countdown"),
    ("Weather", "weather"),
];
const CITY_OPTS: Opts = &[
    ("New York", "America/New_York"),
    ("Los Angeles", "America/Los_Angeles"),
    ("London", "Europe/London"),
    ("Paris", "Europe/Paris"),
    ("Dubai", "Asia/Dubai"),
    ("Jakarta", "Asia/Jakarta"),
    ("Tokyo", "Asia/Tokyo"),
    ("Sydney", "Australia/Sydney"),
];
const EVENT_OPTS: Opts = &[
    ("New Year", "new_year"),
    ("Ramadan", "ramadan"),
    ("Eid al-Fitr", "eid_fitr"),
    ("Eid al-Adha", "eid_adha"),
    ("Independence Day", "independence_day"),
    ("Christmas", "christmas"),
];
const METHOD_OPTS: Opts = &[
    ("Kemenag (Indonesia)", "kemenag"),
    ("JAKIM (Malaysia)", "jakim"),
    ("MUIS (Singapore)", "muis"),
    ("Umm al-Qura", "umm_al_qura"),
    ("Gulf", "gulf"),
    ("Dubai", "dubai"),
    ("Egyptian", "egyptian"),
    ("Diyanet (Turkey)", "diyanet"),
    ("Karachi (Hanafi)", "karachi_hanafi"),
    ("Karachi (Shafi'i)", "karachi_shafii"),
];
const MODEL_OPTS: Opts = &[
    ("Gemini 2.5 Flash", "gemini-2.5-flash"),
    ("Gemini 2.5 Pro", "gemini-2.5-pro"),
    ("Gemini 2.0 Flash", "gemini-2.0-flash"),
];
const LANG_FROM_OPTS: Opts = &[
    ("Auto-detect", "auto"),
    ("English", "en"),
    ("Indonesian", "id"),
    ("Spanish", "es"),
    ("French", "fr"),
    ("German", "de"),
    ("Japanese", "ja"),
    ("Chinese", "zh"),
];
const LANG_TO_OPTS: Opts = &[
    ("English", "en"),
    ("Indonesian", "id"),
    ("Spanish", "es"),
    ("French", "fr"),
    ("German", "de"),
    ("Japanese", "ja"),
    ("Chinese", "zh"),
];
const CHANNEL_OPTS: Opts = &[("Stable", "stable"), ("Beta", "beta")];
const SHORTCUT_OPTS: Opts = &[
    ("Ask Neux", "ask"),
    ("Smart OCR", "ocr"),
    ("Color Picker", "color_picker"),
    ("Quick Mirror", "mirror"),
    ("Caffeine", "caffeine"),
    ("5m Timer", "timer_5m"),
    ("Mute Audio", "mute"),
    ("Settings", "settings"),
    ("Focus", "focus_toggle"),
    ("+Water", "water_drink"),
    ("Quick Note", "new_note"),
    ("QR Share", "qr_latest"),
];

pub fn rows(section: Section) -> Vec<Row> {
    match section {
        Section::General => vec![
            group_toggle("STARTUP & SIZE", "Start with Windows", "/general/launchAtStartup"),
            row("Notch size", Ctl::Drop("/general/size", SIZE_OPTS)),
            toggle("Minimal idle strip", "/general/minimal"),
            toggle("Compact System Pulse", "/general/compactSysPulse"),
            group_toggle("EXPERIENCE", "Neux mascot", "/general/mascot"),
            toggle("Live Activities", "/general/liveActivities"),
            toggle("Downloads as activities (restart)", "/general/downloadActivities"),
            toggle("Local API (restart)", "/general/localApi"),
            group_toggle("CLOCK & INTERACTION", "Date & time", "/general/showClock"),
            row("Ring next to the clock", Ctl::Drop("/general/statusRing", RING_OPTS)),
            toggle("Reminder sounds", "/general/sound"),
            toggle("Island gestures", "/general/gestures"),
            toggle("Context awareness", "/general/contextAware"),
            toggle("Hide in full screen", "/general/hideFullscreen"),
        ],
        Section::Pages => vec![
            row("Drag a page to reorder it. Use the switch to show or hide it.", Ctl::Info),
            group_row("VISIBLE PAGES", "Pages", Ctl::Pages),
        ],
        Section::Shortcuts => vec![
            group_row("CONTROL CENTER TILES", "Slot 1", Ctl::Drop("/shortcuts/tiles/0", SHORTCUT_OPTS)),
            row("Slot 2", Ctl::Drop("/shortcuts/tiles/1", SHORTCUT_OPTS)),
            row("Slot 3", Ctl::Drop("/shortcuts/tiles/2", SHORTCUT_OPTS)),
            row("Slot 4", Ctl::Drop("/shortcuts/tiles/3", SHORTCUT_OPTS)),
            row("Slot 5", Ctl::Drop("/shortcuts/tiles/4", SHORTCUT_OPTS)),
            row("Slot 6", Ctl::Drop("/shortcuts/tiles/5", SHORTCUT_OPTS)),
            row("Slot 7", Ctl::Drop("/shortcuts/tiles/6", SHORTCUT_OPTS)),
            row("Slot 8", Ctl::Drop("/shortcuts/tiles/7", SHORTCUT_OPTS)),
            group_row("KEYBOARD & GESTURES", "Ask Neux", Ctl::KeyValue("Ctrl + Alt + Space")),
            row("Smart OCR", Ctl::KeyValue("Ctrl + Alt + T")),
            row("Play / Pause", Ctl::KeyValue("Middle Click")),
            row("Prev / Next Track", Ctl::KeyValue("Swipe Left / Right")),
            row("Ask Neux (Hold)", Ctl::KeyValue("Hold 550 ms")),
            row("Switch Pages", Ctl::KeyValue("Scroll Wheel")),
        ],
        Section::Appearance => vec![
            group_row("SHAPE & LIQUID GLASS", "Shape", Ctl::Seg("/appearance/notchStyle", STYLE_OPTS)),
            toggle("Glass", "/appearance/glass"),
            row("Glass style", Ctl::Seg("/appearance/glassStyle", GLASS_STYLE_OPTS)),
            slider("Glass tint", "/appearance/glassTint", 0.0, 100.0, 1.0, "%"),
            group_row("", "", Ctl::ShapePreview),
            group_row("THEME & STYLE", "Theme", Ctl::Seg("/appearance/themeId", THEME_OPTS)),
            row("Accent color", Ctl::Text("/appearance/accentColor", "#RRGGBB")),
            slider("Corner radius", "/appearance/cornerRadiusScale", 0.5, 2.0, 0.05, "x"),
            row("Open the notch", Ctl::Seg("/appearance/openClick", OPEN_OPTS)),
            group_toggle("VISUAL EFFECTS", "Page icons", "/appearance/pageIcons"),
            toggle("Idle micro-progress strip", "/appearance/idleProgressStrip"),
            toggle("Context rim glow", "/appearance/contextRimGlow"),
            toggle("Mascot moods", "/appearance/mascotMoods"),
            toggle("Day tint", "/appearance/dayTint"),
            toggle("Music pulse", "/appearance/musicPulse"),
            group_row("MOTION", "Animation speed", Ctl::Seg("/appearance/fastAnimation", SPEED_OPTS)),
            toggle("Motion blur", "/appearance/motionBlur"),
            toggle("Reduce motion", "/appearance/reducedMotion"),
        ],
        Section::Preview => vec![
            group_row("LIVE ISLAND STUDIO", "", Ctl::ShapePreview),
            badged_preview_row(Some("HUD & SYSTEM"), "Volume HUD", "Preview", PreviewKind::VolumeHud, Icon::Volume, Rgba::hex(0x0A84FF, 1.0)),
            badged_preview_row(None, "Bluetooth Device Card", "Preview", PreviewKind::BluetoothCard, Icon::Bluetooth, Rgba::hex(0x5E5CE6, 1.0)),
            badged_preview_row(None, "MagSafe Charging Card", "Preview", PreviewKind::ChargingCard, Icon::Storm, Rgba::hex(0x30D158, 1.0)),
            badged_preview_row(None, "Download Live Activity", "Preview", PreviewKind::DownloadActivity, Icon::External, Rgba::hex(0x64D2FF, 1.0)),
            badged_preview_row(Some("ALERTS & PRAYER"), "Prayer Time Card", "Preview", PreviewKind::PrayerCard, Icon::Moon, Rgba::hex(0xFFD60A, 1.0)),
            badged_preview_row(None, "Notification Banner", "Preview", PreviewKind::Notification, Icon::Bell, Rgba::hex(0xFF453A, 1.0)),
            badged_preview_row(None, "Focus Summary Peek", "Preview", PreviewKind::FocusSummary, Icon::Timer, Rgba::hex(0xFF9F0A, 1.0)),
            badged_preview_row(Some("QUICK TOOLS"), "Color Picker (Eyedropper)", "Pick", PreviewKind::ColorPicker, Icon::WaterDrop, Rgba::hex(0xFF375F, 1.0)),
            badged_preview_row(None, "Quick Mirror (Webcam)", "Toggle", PreviewKind::QuickMirror, Icon::Camera, Rgba::hex(0x30D158, 1.0)),
            badged_preview_row(None, "Caffeine (Keep Awake)", "Toggle", PreviewKind::CaffeineToggle, Icon::Sun, Rgba::hex(0xFF9F0A, 1.0)),
        ],
        Section::Display => vec![
            group_row("MONITOR", "Notch screen", Ctl::Seg("/display/monitorMode", MODE_OPTS)),
            row("Monitor", Ctl::Monitor),
        ],
        Section::Hud => vec![
            group_toggle("SYSTEM HUD", "Volume", "/hud/volume"),
            toggle("Brightness", "/hud/brightness"),
            toggle("Caps Lock", "/hud/capsLock"),
            toggle("Input language", "/hud/inputLanguage"),
            group_toggle("STATUS POPUPS", "Battery popup", "/hud/popupBattery"),
            toggle("Wi-Fi popup", "/hud/popupWifi"),
            toggle("Bluetooth popup", "/hud/popupBluetooth"),
        ],
        Section::Music => vec![
            group_toggle("PLAYBACK & LYRICS", "Show lyrics", "/music/showLyrics"),
            toggle("Compact lyrics", "/music/compactLyrics"),
            toggle("Audio output switcher", "/music/audioSwitcher"),
            row("Show lyrics earlier by", Ctl::Seg("/music/lyricsEarlier", LEAD_OPTS)),
        ],
        Section::Shelf => vec![
            group_toggle("FILE SHELF", "Clear shelf on startup", "/shelf/clearOnStartup"),
            group_toggle("CLIPBOARD HISTORY", "Clipboard history", "/shelf/clipboardEnabled"),
            slider("Max clipboard items", "/shelf/clipboardMax", 5.0, 50.0, 1.0, ""),
            toggle("Keep history after restart", "/shelf/clipboardKeep"),
            toggle("Smart clipboard suggestions", "/shelf/smartClipboard"),
            group_toggle("CAPTURE", "Screenshot pill", "/shelf/screenshotPill"),
        ],
        Section::Pomodoro => vec![
            group_slider("DURATIONS", "Focus", "/pomodoro/focusMin", 5.0, 90.0, 5.0, " min"),
            slider("Short break", "/pomodoro/shortBreakMin", 1.0, 30.0, 1.0, " min"),
            slider("Long break", "/pomodoro/longBreakMin", 5.0, 60.0, 5.0, " min"),
            group_toggle("FLOW MODE", "Smart Flow Mode", "/pomodoro/flowMode"),
            toggle("Mute popups in Flow", "/pomodoro/flowMuteNotifications"),
            toggle("Focus summary", "/pomodoro/focusSummary"),
        ],
        Section::Todo => vec![
            group_toggle("TASKS & REMINDERS", "Remind at start", "/todo/remindStart"),
            toggle("Remind at end", "/todo/remindEnd"),
            row("Snooze", Ctl::Seg("/todo/snoozeMin", SNOOZE_OPTS)),
            toggle("Ordered tasks", "/todo/ordered"),
            group_row("CALENDAR", "Week starts on", Ctl::Seg("/todo/weekMonday", WEEK_OPTS)),
            row("Default calendar view", Ctl::Seg("/todo/calendarWeek", VIEW_OPTS)),
            row("Calendar (.ics) link", Ctl::Text("/todo/calendarIcsUrl", "https://\u{2026}")),
            toggle("Meeting countdown", "/todo/meetingCountdown"),
        ],
        Section::Water => vec![
            group_toggle("HYDRATION", "Water reminders", "/water/enabled"),
            slider("Daily goal", "/water/goalMl", 1000.0, 4000.0, 250.0, " ml"),
            slider("Bottle size", "/water/bottleMl", 100.0, 1000.0, 50.0, " ml"),
            group_slider("SCHEDULE", "Active from", "/water/startHour", 0.0, 23.0, 1.0, " h"),
            slider("Active until", "/water/endHour", 0.0, 23.0, 1.0, " h"),
        ],
        Section::Today => vec![
            group_toggle("NOTIFICATIONS", "Show notifications", "/today/notifications"),
            toggle("Show message preview", "/today/notificationPreview"),
        ],
        Section::Widgets => vec![
            group_row("WIDGET SLOTS", "Left widget", Ctl::Drop("/widgets/left", WIDGET_OPTS)),
            row("Right widget", Ctl::Drop("/widgets/right", WIDGET_OPTS)),
            group_row("WIDGET OPTIONS", "World clock city 1", Ctl::Drop("/widgets/worldClockCities/0", CITY_OPTS)),
            row("World clock city 2", Ctl::Drop("/widgets/worldClockCities/1", CITY_OPTS)),
            row("Countdown event", Ctl::Drop("/widgets/countdownEvent", EVENT_OPTS)),
        ],
        Section::Prayer => vec![
            group_toggle("LOCATION & METHOD", "Prayer times", "/prayer/enabled"),
            row("Location", Ctl::Seg("/prayer/locationMode", LOC_OPTS)),
            row("City", Ctl::Text("/prayer/city", "Jakarta")),
            row("Calculation method", Ctl::Drop("/prayer/method", METHOD_OPTS)),
            group_toggle("REMINDERS", "Remind at prayer time", "/prayer/reminder"),
            toggle("Remind 10 minutes early", "/prayer/earlyReminder"),
            toggle("Reminder sound", "/prayer/sound"),
            toggle("Pause media", "/prayer/pauseMedia"),
            group_slider("TIME ADJUSTMENTS", "Subuh adjustment", "/prayer/adjustments/subuh", -30.0, 30.0, 1.0, " min"),
            slider("Dzuhur adjustment", "/prayer/adjustments/dzuhur", -30.0, 30.0, 1.0, " min"),
            slider("Ashar adjustment", "/prayer/adjustments/ashar", -30.0, 30.0, 1.0, " min"),
            slider("Maghrib adjustment", "/prayer/adjustments/maghrib", -30.0, 30.0, 1.0, " min"),
            slider("Isya adjustment", "/prayer/adjustments/isya", -30.0, 30.0, 1.0, " min"),
        ],
        Section::AskNeux => vec![
            group_row("GEMINI API", "Gemini API key", Ctl::ApiKey),
            row("Model", Ctl::Drop("/askXarr/model", MODEL_OPTS)),
            group_row("TRANSLATION", "Translate from", Ctl::Drop("/askXarr/translateFrom", LANG_FROM_OPTS)),
            row("Translate to", Ctl::Drop("/askXarr/translateTo", LANG_TO_OPTS)),
            row("Shortcut: Ctrl + Alt + Space opens Ask Neux", Ctl::Info),
            row("The key is encrypted with Windows DPAPI and never stored in settings.json.", Ctl::Info),
        ],
        Section::About => vec![
            group_row("NEUX", "", Ctl::Version),
            row("Pure native Rust notch overlay for Windows.", Ctl::Info),
            group_toggle("UPDATES", "Check for updates automatically", "/updates/autoCheck"),
            row("Update channel", Ctl::Seg("/updates/channel", CHANNEL_OPTS)),
            row("Check for updates", Ctl::Button("Check now", Action::CheckUpdates)),
            row("Install update", Ctl::Button("Install update", Action::InstallUpdate)),
        ],
    }
}

// ---------------------------------------------------------------------------------------------
// JSON access / patch construction
// ---------------------------------------------------------------------------------------------

pub fn json_at<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    root.pointer(path)
}

/// Does `current` correspond to option value string `opt`?
pub fn opt_matches(current: &Value, opt: &str) -> bool {
    match current {
        Value::String(s) => s == opt,
        Value::Bool(b) => (opt == "true") == *b,
        Value::Number(n) => match (n.as_f64(), opt.parse::<f64>()) {
            (Some(a), Ok(b)) => (a - b).abs() < 1e-6,
            _ => false,
        },
        _ => false,
    }
}

/// Number JSON value matching the integer/float kind of the existing field.
pub fn number_like(existing: Option<&Value>, v: f64) -> Value {
    let is_int = existing.map(|e| e.is_i64() || e.is_u64()).unwrap_or(false);
    if is_int {
        Value::from(v.round() as i64)
    } else {
        Value::from(((v * 1000.0).round()) / 1000.0)
    }
}

/// Convert an option string into a JSON value of the same kind as `existing`.
pub fn coerce(existing: Option<&Value>, s: &str) -> Value {
    match existing {
        Some(Value::Bool(_)) => Value::Bool(s == "true"),
        Some(Value::Number(_)) => number_like(existing, s.parse::<f64>().unwrap_or(0.0)),
        _ => Value::String(s.to_string()),
    }
}

/// Build a `SettingsStore::update_patch` object that sets `path` to `new`.
/// Array elements (e.g. `/widgets/worldClockCities/1`) send the whole updated array because
/// the store's merge replaces arrays wholesale.
pub fn build_patch(root: &Value, path: &str, new: Value) -> Value {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let mut cur = root;
    let mut cut = segs.len();
    let mut leaf = new.clone();
    for (i, seg) in segs.iter().enumerate() {
        if let Value::Array(a) = cur {
            if let Ok(idx) = seg.parse::<usize>() {
                let mut arr = a.clone();
                if idx < arr.len() {
                    arr[idx] = new.clone();
                } else {
                    arr.push(new.clone());
                }
                leaf = Value::Array(arr);
                cut = i;
            }
            break;
        }
        match cur.get(*seg) {
            Some(next) => cur = next,
            None => break,
        }
    }
    for seg in segs[..cut].iter().rev() {
        let mut m = Map::new();
        m.insert((*seg).to_string(), leaf);
        leaf = Value::Object(m);
    }
    leaf
}

pub fn pages_patch(order: &[String], hidden: &[String]) -> Value {
    serde_json::json!({ "pages": { "order": order, "hidden": hidden } })
}

pub fn page_label(id: &str) -> &'static str {
    match id {
        "music" => "Music",
        "shortcuts" => "Shortcuts",
        "shelf" => "Shelf & Clipboard",
        "notes" => "Quick Notes",
        "pomodoro" => "Pomodoro",
        "todo" => "To-do & Calendar",
        "water" => "Water",
        "today" => "Today",
        "widgets" => "Widgets",
        "prayer" => "Prayer",
        _ => "Page",
    }
}

// ---------------------------------------------------------------------------------------------
// Layout & hit-testing (content space: x in window logical px, y from the top of the content)
// ---------------------------------------------------------------------------------------------

pub const PAGE_COUNT: usize = 10;
/// Horizontal inner padding inside an iOS Inset Grouped List card.
pub const CARD_PAD_X: f32 = 16.0;
/// Corner radius of iOS Inset Grouped List cards.
pub const CARD_RADIUS: f32 = 16.0;
/// Vertical gap before a new card with an uppercase group header.
const GROUP_HEADER_GAP: f32 = 32.0;
/// Vertical gap before a new card without a header (e.g. live preview card).
const CARD_GAP: f32 = 14.0;
/// Height of the enhanced Liquid Glass live preview card.
pub const PREVIEW_CARD_H: f32 = 112.0;
/// Width and height of the compact 5-mode pill switcher inside the Appearance live preview card.
pub const PREVIEW_SWITCHER_W: f32 = 265.0;
pub const PREVIEW_SWITCHER_H: f32 = 22.0;

/// Compact 5-mode pill switcher anchored at the bottom-right of the Appearance live preview card.
pub fn preview_mode_switcher_rect(area: Rect) -> Rect {
    let w = PREVIEW_SWITCHER_W.min((area.w - 24.0).max(100.0));
    Rect::new(
        area.right() - 12.0 - w,
        area.bottom() - 10.0 - PREVIEW_SWITCHER_H,
        w,
        PREVIEW_SWITCHER_H,
    )
}

/// Filter all settings rows across every section by case-insensitive substring `query`.
/// Matching rows are grouped by their owning section name (first match in each section gets
/// `group = Some(section.title())`), and the parallel `Vec<Section>` records each row's section.
pub fn search_rows(query: &str) -> (Vec<Row>, Vec<Section>) {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut out_rows = Vec::new();
    let mut out_secs = Vec::new();
    for s in SECTIONS {
        let sec_title = s.title();
        let sec_matches = sec_title.to_ascii_lowercase().contains(&q);
        let mut first_in_sec = true;
        for r in rows(s) {
            if matches!(r.ctl, Ctl::Info | Ctl::KeyValue(_) | Ctl::ShapePreview | Ctl::Version) {
                continue;
            }
            let label_matches = r.label.to_ascii_lowercase().contains(&q);
            let group_matches = r
                .group
                .map(|g| g.to_ascii_lowercase().contains(&q))
                .unwrap_or(false);
            if sec_matches || label_matches || group_matches {
                out_rows.push(Row {
                    label: r.label,
                    ctl: r.ctl,
                    group: if first_in_sec { Some(sec_title) } else { None },
                    badge: r.badge,
                });
                out_secs.push(s);
                first_in_sec = false;
            }
        }
    }
    (out_rows, out_secs)
}

pub fn inner_left() -> f32 {
    L::SIDEBAR_W + L::PAD
}
pub fn inner_right() -> f32 {
    L::WIN_W - L::PAD
}
pub fn card_inner_left() -> f32 {
    inner_left() + CARD_PAD_X
}
pub fn card_inner_right() -> f32 {
    inner_right() - CARD_PAD_X
}
/// Top translation offset for right-pane scrolled content so row 0's group header rests cleanly
/// below the sticky 60 px header at scroll = 0 with comfortable breathing room.
pub const CONTENT_TOP_OFFSET: f32 = 30.0;

pub fn view_height() -> f32 {
    L::WIN_H - CONTENT_TOP_OFFSET
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowLayout {
    pub y: f32,
    pub h: f32,
}

/// Visual bounding box and header metadata for an iOS Inset Grouped List card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardGroup {
    pub header: Option<&'static str>,
    pub header_y: f32,
    pub start_row: usize,
    pub end_row: usize,
    pub rect: Rect,
}

fn is_card_row(ctl: &Ctl) -> bool {
    !matches!(ctl, Ctl::Info | Ctl::ShapePreview)
}

pub fn row_height(ctl: &Ctl) -> f32 {
    match ctl {
        Ctl::Pages => PAGE_COUNT as f32 * L::PAGE_ROW_H + 8.0,
        Ctl::ApiKey => L::KEY_ROW_H,
        Ctl::Info => L::INFO_ROW_H,
        Ctl::Version => 42.0,
        Ctl::ShapePreview => PREVIEW_CARD_H,
        _ => L::ROW_H,
    }
}

/// Stack rows below the section header with iOS Inset Grouped List spacing; returns layouts
/// and the total content height.
pub fn layout_rows(rows: &[Row]) -> (Vec<RowLayout>, f32) {
    let mut y = L::HEADER_H;
    let mut out = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            if let Some(hdr) = r.group {
                y += if hdr.is_empty() { CARD_GAP } else { GROUP_HEADER_GAP };
            } else if matches!(r.ctl, Ctl::Info) && !matches!(rows[i - 1].ctl, Ctl::Info) {
                y += 8.0;
            } else if !matches!(r.ctl, Ctl::Info) && matches!(rows[i - 1].ctl, Ctl::Info) {
                y += 8.0;
            }
        }
        let h = row_height(&r.ctl);
        out.push(RowLayout { y, h });
        y += h;
    }
    (out, y + L::PAD)
}

/// Compute iOS Inset Grouped List cards from laid-out rows.
/// Standalone `Ctl::Info` captions and `Ctl::ShapePreview` cards are excluded from `#1C1C1E` cards.
pub fn layout_cards(rows: &[Row], lay: &[RowLayout]) -> Vec<CardGroup> {
    let mut cards = Vec::new();
    let x = inner_left();
    let w = inner_right() - x;
    let mut i = 0;
    while i < rows.len() {
        if !is_card_row(&rows[i].ctl) {
            i += 1;
            continue;
        }
        let start = i;
        let header = rows[i].group.filter(|h| !h.is_empty());
        let top = lay[i].y;
        i += 1;
        while i < rows.len() && is_card_row(&rows[i].ctl) && rows[i].group.is_none() {
            i += 1;
        }
        let end = i;
        let last = lay[end - 1];
        let bottom = last.y + last.h;
        cards.push(CardGroup {
            header,
            header_y: top - 19.0,
            start_row: start,
            end_row: end,
            rect: Rect::new(x, top, w, bottom - top),
        });
    }
    cards
}

/// Segment width per option so the control never exceeds `SEG_MAX_W`.
fn seg_width(n: usize) -> f32 {
    let max_w = (L::SEG_MAX_W - CARD_PAD_X).max(160.0);
    (max_w / n.max(1) as f32).min(88.0) * n as f32
}

/// Compact inline picker pill width: value text width + 20 px chevron space + 24 px horizontal
/// padding, clamped to `72..=190` logical px.
pub fn dropdown_pill_width(text_w: f32) -> f32 {
    (text_w + 20.0 + 24.0).clamp(72.0, 190.0)
}

/// Compact inline picker pill rectangle right-aligned to the card's inner right edge.
pub fn dropdown_rect(lay: RowLayout, pill_w: f32) -> Rect {
    let r = card_inner_right();
    let w = pill_w.clamp(72.0, 190.0);
    Rect::new(r - w, lay.y + (lay.h - L::DROP_H) * 0.5, w, L::DROP_H)
}

/// Main interactive rectangle of a row's control (inset inside card padding).
pub fn control_rect(ctl: &Ctl, n_opts: usize, lay: RowLayout) -> Rect {
    let r = card_inner_right();
    let l = card_inner_left();
    let cy = |h: f32| lay.y + (lay.h - h) * 0.5;
    match ctl {
        Ctl::Toggle(_) => Rect::new(r - L::TOGGLE_W, cy(L::TOGGLE_H), L::TOGGLE_W, L::TOGGLE_H),
        Ctl::Slider { .. } => {
            let sw = L::SLIDER_W - 14.0;
            Rect::new(r - L::SLIDER_LABEL_W - sw, cy(L::SLIDER_H), sw, L::SLIDER_H)
        }
        Ctl::Seg(..) => {
            let w = seg_width(n_opts);
            Rect::new(r - w, cy(L::SEG_H), w, L::SEG_H)
        }
        Ctl::Drop(..) | Ctl::Monitor => dropdown_rect(lay, 190.0),
        Ctl::Text(..) => {
            let tw = L::TEXT_W - 20.0;
            Rect::new(r - tw, cy(L::TEXT_H), tw, L::TEXT_H)
        }
        Ctl::Button(..) => Rect::new(r - 112.0, cy(L::BUTTON_H), 112.0, L::BUTTON_H),
        Ctl::Pages => Rect::new(inner_left(), lay.y + 4.0, inner_right() - inner_left(), PAGE_COUNT as f32 * L::PAGE_ROW_H),
        Ctl::ApiKey => key_rects(lay).0,
        Ctl::Info | Ctl::ShapePreview => Rect::new(inner_left(), lay.y, inner_right() - inner_left(), lay.h),
        Ctl::KeyValue(_) => Rect::new(r - 180.0, lay.y, 180.0, lay.h),
        Ctl::Version => Rect::new(l, lay.y, r - l, lay.h),
    }
}

/// (field, save button, remove button) for the API key row.
pub fn key_rects(lay: RowLayout) -> (Rect, Rect, Rect) {
    let l = card_inner_left();
    let r = card_inner_right();
    let y = lay.y + 46.0;
    let remove = Rect::new(r - L::BUTTON_W, y, L::BUTTON_W, L::TEXT_H);
    let save = Rect::new(remove.x - 8.0 - L::BUTTON_W, y, L::BUTTON_W, L::TEXT_H);
    let field = Rect::new(l, y, save.x - 8.0 - l, L::TEXT_H);
    (field, save, remove)
}

pub fn page_row_rect(list: Rect, i: usize) -> Rect {
    Rect::new(list.x, list.y + i as f32 * L::PAGE_ROW_H, list.w, L::PAGE_ROW_H)
}

pub fn page_toggle_rect(row: Rect) -> Rect {
    Rect::new(row.right() - L::TOGGLE_W - CARD_PAD_X, row.y + (row.h - L::TOGGLE_H) * 0.5, L::TOGGLE_W, L::TOGGLE_H)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Toggle(usize),
    Slider(usize),
    Seg(usize, usize),
    Drop(usize),
    DropOpt(usize, usize),
    Text(usize),
    PageRow(usize),
    PageToggle(usize),
    KeyField(usize),
    KeySave,
    KeyRemove,
    Button(usize),
    PreviewMode(usize),
}

/// Hit-test content-space point (`cx`, `cy`). `open` = row index of the open dropdown,
/// which takes precedence; `view_bottom` is the visible bottom in content space (popup flipping).
#[cfg(test)]
pub fn hit_test(
    rows: &[Row],
    lay: &[RowLayout],
    n_opts: &dyn Fn(usize) -> usize,
    open: Option<usize>,
    cx: f32,
    cy: f32,
    view_bottom: f32,
) -> Option<Hit> {
    hit_test_with_drop_w(rows, lay, n_opts, &|_| 190.0, open, cx, cy, view_bottom)
}

/// Hit-test content-space point (`cx`, `cy`) using per-row measured compact dropdown pill widths.
pub fn hit_test_with_drop_w(
    rows: &[Row],
    lay: &[RowLayout],
    n_opts: &dyn Fn(usize) -> usize,
    drop_w: &dyn Fn(usize) -> f32,
    open: Option<usize>,
    cx: f32,
    cy: f32,
    view_bottom: f32,
) -> Option<Hit> {
    if let Some(i) = open {
        let btn = dropdown_rect(lay[i], drop_w(i));
        let popup = popup_rect(btn, n_opts(i), view_bottom);
        if let Some(o) = popup_option_at(popup, cx, cy) {
            return Some(Hit::DropOpt(i, o));
        }
    }
    for (i, (r, l)) in rows.iter().zip(lay.iter()).enumerate() {
        if cy < l.y || cy >= l.y + l.h {
            continue;
        }
        let n = n_opts(i);
        let rect = match r.ctl {
            Ctl::Drop(..) | Ctl::Monitor => dropdown_rect(*l, drop_w(i)),
            _ => control_rect(&r.ctl, n, *l),
        };
        match r.ctl {
            Ctl::Toggle(_) if rect.contains(cx, cy) => return Some(Hit::Toggle(i)),
            Ctl::Slider { .. } => {
                // Generous horizontal grab area around the knob.
                let grab = Rect::new(rect.x - 8.0, rect.y, rect.w + 16.0, rect.h);
                if grab.contains(cx, cy) {
                    return Some(Hit::Slider(i));
                }
            }
            Ctl::Seg(..) => {
                if let Some(o) = seg_index_at(rect, n, cx, cy) {
                    return Some(Hit::Seg(i, o));
                }
            }
            Ctl::Drop(..) | Ctl::Monitor if rect.contains(cx, cy) => return Some(Hit::Drop(i)),
            Ctl::Text(..) if rect.contains(cx, cy) => return Some(Hit::Text(i)),
            Ctl::Button(..) if rect.contains(cx, cy) => return Some(Hit::Button(i)),
            Ctl::ShapePreview => {
                let sw = preview_mode_switcher_rect(rect);
                if let Some(m) = seg_index_at(sw, PREVIEW_MODES.len(), cx, cy) {
                    return Some(Hit::PreviewMode(m));
                }
            }
            Ctl::Pages => {
                if let Some(p) = super::controls::row_index_at(cy, rect.y, L::PAGE_ROW_H, PAGE_COUNT, false) {
                    if rect.contains(cx, cy) {
                        let pr = page_row_rect(rect, p);
                        return Some(if page_toggle_rect(pr).contains(cx, cy) {
                            Hit::PageToggle(p)
                        } else {
                            Hit::PageRow(p)
                        });
                    }
                }
            }
            Ctl::ApiKey => {
                let (field, save, remove) = key_rects(*l);
                if field.contains(cx, cy) {
                    return Some(Hit::KeyField(i));
                }
                if save.contains(cx, cy) {
                    return Some(Hit::KeySave);
                }
                if remove.contains(cx, cy) {
                    return Some(Hit::KeyRemove);
                }
            }
            _ => {}
        }
    }
    None
}

/// Display value for a slider.
pub fn format_slider(value: f64, step: f32, suffix: &str) -> String {
    if step >= 1.0 {
        format!("{}{}", value.round() as i64, suffix)
    } else {
        format!("{value:.2}{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::store::SettingsState;
    use serde_json::json;

    fn state_json() -> Value {
        serde_json::to_value(SettingsState::default()).unwrap()
    }

    #[test]
    fn every_row_path_exists_in_settings_state() {
        let root = state_json();
        for s in SECTIONS {
            for r in rows(s) {
                let path = match r.ctl {
                    Ctl::Toggle(p) | Ctl::Seg(p, _) | Ctl::Drop(p, _) | Ctl::Text(p, _) => Some(p),
                    Ctl::Slider { path, .. } => Some(path),
                    _ => None,
                };
                if let Some(p) = path {
                    assert!(json_at(&root, p).is_some(), "missing path {p} in {s:?}");
                }
            }
        }
    }

    #[test]
    fn patch_for_toggle_slider_and_choice() {
        let root = state_json();
        assert_eq!(
            build_patch(&root, "/general/minimal", json!(true)),
            json!({"general": {"minimal": true}})
        );
        // integer fields stay integers, float fields stay floats
        let v = number_like(json_at(&root, "/appearance/glassTint"), 72.0);
        assert_eq!(build_patch(&root, "/appearance/glassTint", v), json!({"appearance": {"glassTint": 72}}));
        let v = number_like(json_at(&root, "/appearance/cornerRadiusScale"), 1.2500001);
        assert_eq!(v, json!(1.25));
        assert_eq!(coerce(json_at(&root, "/appearance/openClick"), "true"), json!(true));
        assert_eq!(coerce(json_at(&root, "/music/lyricsEarlier"), "0.6"), json!(0.6));
        assert_eq!(coerce(json_at(&root, "/general/size"), "115"), json!("115"));
        assert_eq!(coerce(json_at(&root, "/todo/snoozeMin"), "15"), json!(15));
    }

    #[test]
    fn patch_for_array_element_replaces_whole_array() {
        let root = state_json();
        let p = build_patch(&root, "/widgets/worldClockCities/1", json!("Europe/London"));
        assert_eq!(p, json!({"widgets": {"worldClockCities": ["America/New_York", "Europe/London"]}}));
    }

    #[test]
    fn patched_values_apply_through_store() {
        let tmp = std::env::temp_dir().join(format!("neux_settings_win_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let store = crate::services::store::SettingsStore::open_at(tmp.clone());
        let root = serde_json::to_value(store.get()).unwrap();
        let p1 = build_patch(&root, "/shelf/clipboardMax", number_like(json_at(&root, "/shelf/clipboardMax"), 30.0));
        let p2 = build_patch(&root, "/widgets/worldClockCities/0", json!("Asia/Tokyo"));
        let p3 = pages_patch(&["prayer".to_string(), "music".to_string()], &["todo".to_string()]);
        store.update_patch(p1).unwrap();
        store.update_patch(p2).unwrap();
        let s = store.update_patch(p3).unwrap();
        assert_eq!(s.shelf.clipboard_max, 30);
        assert_eq!(s.widgets.world_clock_cities[0], "Asia/Tokyo");
        assert_eq!(s.pages.order[0], "prayer");
        assert_eq!(s.pages.hidden, ["todo"]);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn option_matching() {
        assert!(opt_matches(&json!("100"), "100"));
        assert!(opt_matches(&json!(0.3), "0.3"));
        assert!(opt_matches(&json!(0.0), "0.0"));
        assert!(opt_matches(&json!(false), "false"));
        assert!(!opt_matches(&json!(true), "false"));
    }

    #[test]
    fn layout_and_hit_testing() {
        let rs = rows(Section::General);
        let (lay, total) = layout_rows(&rs);
        assert_eq!(lay[0].y, L::HEADER_H);
        assert!(total > lay[lay.len() - 1].y);
        let n = |_i: usize| 0usize;
        // Toggle on first row
        let t = control_rect(&rs[0].ctl, 0, lay[0]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, t.x + 5.0, t.y + 5.0, 600.0),
            Some(Hit::Toggle(0))
        );
        // Left of the toggle is not a hit
        assert_eq!(hit_test(&rs, &lay, &n, None, inner_left() + 2.0, t.y + 5.0, 600.0), None);
        // Dropdown row (notch size)
        let nd = |i: usize| if i == 1 { SIZE_OPTS.len() } else { 0 };
        let d = control_rect(&rs[1].ctl, SIZE_OPTS.len(), lay[1]);
        assert_eq!(hit_test(&rs, &lay, &nd, None, d.x + 3.0, d.y + 3.0, 600.0), Some(Hit::Drop(1)));
        // Open popup option wins over rows underneath
        let popup = popup_rect(d, SIZE_OPTS.len(), 1000.0);
        assert_eq!(
            hit_test(&rs, &lay, &nd, Some(1), popup.x + 6.0, popup.y + 4.0 + L::DROP_OPT_H * 2.0 + 3.0, 1000.0),
            Some(Hit::DropOpt(1, 2))
        );
    }

    #[test]
    fn pages_list_hit_testing() {
        let rs = rows(Section::Pages);
        let (lay, _) = layout_rows(&rs);
        let n = |_i: usize| 0usize;
        let list = control_rect(&Ctl::Pages, 0, lay[1]);
        let row3 = page_row_rect(list, 3);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, row3.x + 40.0, row3.y + 5.0, 600.0),
            Some(Hit::PageRow(3))
        );
        let tg = page_toggle_rect(row3);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, tg.x + 2.0, tg.y + 2.0, 600.0),
            Some(Hit::PageToggle(3))
        );
    }

    #[test]
    fn segment_and_slider_hits() {
        let rs = rows(Section::Appearance);
        let (lay, _) = layout_rows(&rs);
        let n = |i: usize| match rs[i].ctl {
            Ctl::Seg(_, o) | Ctl::Drop(_, o) => o.len(),
            _ => 0,
        };
        let seg = control_rect(&rs[0].ctl, 2, lay[0]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, seg.right() - 3.0, seg.y + 3.0, 600.0),
            Some(Hit::Seg(0, 1))
        );
        let gs = control_rect(&rs[2].ctl, 2, lay[2]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, gs.right() - 3.0, gs.y + 3.0, 600.0),
            Some(Hit::Seg(2, 1))
        );
        let sl = control_rect(&rs[3].ctl, 0, lay[3]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, sl.x + 40.0, sl.y + 10.0, 600.0),
            Some(Hit::Slider(3))
        );
    }

    #[test]
    fn appearance_has_shape_and_glass_controls_and_every_section_an_icon() {
        let rs = rows(Section::Appearance);
        assert!(matches!(rs[0].ctl, Ctl::Seg("/appearance/notchStyle", o) if o[0].0 == "Notch" && o[1].0 == "Pill"));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::Toggle("/appearance/glass"))));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::Seg("/appearance/glassStyle", o) if o[0].0 == "Regular" && o[1].0 == "Clear")));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::Slider { path: "/appearance/glassTint", .. })));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::ShapePreview)));
        for s in SECTIONS {
            let (f, _) = s.icon().codepoints();
            assert!((0xE000..=0xF8FF).contains(&f));
        }
    }

    #[test]
    fn slider_format() {
        assert_eq!(format_slider(85.0, 1.0, "%"), "85%");
        assert_eq!(format_slider(1.25, 0.05, "x"), "1.25x");
    }

    #[test]
    fn inset_grouped_cards_and_badge_colors() {
        for s in SECTIONS {
            let bc = s.badge_color();
            assert_eq!(bc.a, 1.0, "badge color must be opaque for {s:?}");
            let rs = rows(s);
            let (lay, total) = layout_rows(&rs);
            let cards = layout_cards(&rs, &lay);
            assert!(!cards.is_empty(), "{s:?} should have at least one card");
            for c in &cards {
                assert!(c.end_row > c.start_row);
                assert!(c.rect.h > 0.0);
                assert!(c.rect.bottom() <= total);
            }
        }
        // Appearance preview card is standalone (excluded from #1C1C22 cards).
        let rs = rows(Section::Appearance);
        let (lay, _) = layout_rows(&rs);
        let cards = layout_cards(&rs, &lay);
        let preview_idx = rs.iter().position(|r| matches!(r.ctl, Ctl::ShapePreview)).unwrap();
        assert!(cards.iter().all(|c| !(c.start_row..c.end_row).contains(&preview_idx)));
    }

    #[test]
    fn search_filters_rows_and_groups_by_section() {
        let (empty_rows, empty_secs) = search_rows("   ");
        assert!(empty_rows.is_empty() && empty_secs.is_empty());

        let (glass_rows, glass_secs) = search_rows("glass");
        assert_eq!(glass_rows.len(), glass_secs.len());
        assert!(glass_rows.len() >= 3);
        assert!(glass_secs.iter().all(|s| *s == Section::Appearance));
        assert_eq!(glass_rows[0].group, Some("Appearance"));
        assert_eq!(glass_rows[1].group, None);

        // Cross-section query ("sound" matches General and Prayer).
        let (sound_rows, sound_secs) = search_rows("sound");
        assert!(sound_secs.contains(&Section::General));
        assert!(sound_secs.contains(&Section::Prayer));
        let (lay, _) = layout_rows(&sound_rows);
        let cards = layout_cards(&sound_rows, &lay);
        assert!(cards.len() >= 2);
    }

    #[test]
    fn compact_dropdown_pill_and_right_aligned_popup() {
        assert_eq!(dropdown_pill_width(10.0), 72.0); // min clamp
        assert_eq!(dropdown_pill_width(30.0), 74.0); // 30 + 20 + 24
        assert_eq!(dropdown_pill_width(250.0), 190.0); // max clamp

        let rs = rows(Section::General);
        let (lay, _) = layout_rows(&rs);
        let pill = dropdown_rect(lay[1], dropdown_pill_width(30.0));
        assert_eq!(pill.w, 74.0);
        assert!((pill.right() - card_inner_right()).abs() < 1e-4);

        let pop = popup_rect(pill, SIZE_OPTS.len(), 1000.0);
        assert_eq!(pop.w, L::DROP_W);
        assert!((pop.right() - pill.right()).abs() < 1e-4);

        let nd = |i: usize| if i == 1 { SIZE_OPTS.len() } else { 0 };
        let dw = |_i: usize| 74.0;
        // Left of compact pill does not hit
        assert_eq!(hit_test_with_drop_w(&rs, &lay, &nd, &dw, None, pill.x - 10.0, pill.y + 5.0, 600.0), None);
        // Inside compact pill hits Drop(1)
        assert_eq!(hit_test_with_drop_w(&rs, &lay, &nd, &dw, None, pill.x + 10.0, pill.y + 5.0, 600.0), Some(Hit::Drop(1)));
        // Open popup option hits DropOpt(1, 0)
        assert_eq!(
            hit_test_with_drop_w(&rs, &lay, &nd, &dw, Some(1), pop.x + 10.0, pop.y + 6.0, 1000.0),
            Some(Hit::DropOpt(1, 0))
        );
    }

    #[test]
    fn preview_buttons_present_in_target_sections_and_hit_test() {
        let cases: &[(Section, PreviewKind)] = &[
            (Section::Preview, PreviewKind::VolumeHud),
            (Section::Preview, PreviewKind::BluetoothCard),
            (Section::Preview, PreviewKind::ChargingCard),
            (Section::Preview, PreviewKind::DownloadActivity),
            (Section::Preview, PreviewKind::PrayerCard),
            (Section::Preview, PreviewKind::Notification),
            (Section::Preview, PreviewKind::FocusSummary),
            (Section::Preview, PreviewKind::ColorPicker),
            (Section::Preview, PreviewKind::QuickMirror),
            (Section::Preview, PreviewKind::CaffeineToggle),
        ];
        for &(sec, kind) in cases {
            let rs = rows(sec);
            let idx = rs
                .iter()
                .position(|r| matches!(r.ctl, Ctl::Button(_, Action::Preview(k)) if k == kind))
                .unwrap_or_else(|| panic!("missing Preview({kind:?}) in {sec:?}"));
            assert!(rs[idx].badge.is_some(), "preview row for {kind:?} should carry a colored icon badge");
            let (lay, _) = layout_rows(&rs);
            let n = |_i: usize| 0usize;
            let btn = control_rect(&rs[idx].ctl, 0, lay[idx]);
            assert_eq!(
                hit_test(&rs, &lay, &n, None, btn.x + 10.0, btn.y + 8.0, 1200.0),
                Some(Hit::Button(idx))
            );
        }
    }

    #[test]
    fn appearance_preview_mode_switcher_hit_testing() {
        let rs = rows(Section::Appearance);
        let (lay, _) = layout_rows(&rs);
        let preview_idx = rs.iter().position(|r| matches!(r.ctl, Ctl::ShapePreview)).unwrap();
        let area = control_rect(&rs[preview_idx].ctl, 0, lay[preview_idx]);
        let sw = preview_mode_switcher_rect(area);
        assert!(sw.x > area.x + 180.0, "switcher leaves room for bottom-left caption badge");
        assert!(sw.right() <= area.right());
        assert!(sw.bottom() <= area.bottom());

        let n = |_i: usize| 0usize;
        let seg_w = sw.w / PREVIEW_MODES.len() as f32;
        for (m_idx, mode) in PREVIEW_MODES.iter().enumerate() {
            assert_eq!(PreviewMode::from_index(m_idx), Some(*mode));
            assert_eq!(mode.index(), m_idx);
            let cx = sw.x + seg_w * (m_idx as f32 + 0.5);
            let cy = sw.y + sw.h * 0.5;
            assert_eq!(
                hit_test(&rs, &lay, &n, None, cx, cy, 1000.0),
                Some(Hit::PreviewMode(m_idx))
            );
        }
        // Clicking the wallpaper above the switcher does not trigger a mode switch.
        assert_eq!(
            hit_test(&rs, &lay, &n, None, area.x + 20.0, area.y + 10.0, 1000.0),
            None
        );
    }
}
