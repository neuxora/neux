//! Settings sections: declarative row tables, layout, hit-testing and JSON patch construction.
//!
//! Every control addresses a field of `SettingsState` by its JSON-pointer path (camelCase), so
//! reading and writing share one generic code path (`json_at` / `build_patch`).

use serde_json::{Map, Value};

use super::controls::{
    clamp_scroll, popup_option_at, popup_rect, seg_index_at, theme_swatch_at, Rect,
    THEME_GRID_COLS, THEME_SWATCH_GAP, THEME_SWATCH_H,
};
use crate::platform::events::PreviewKind;
use crate::render::icons::Icon;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    General,
    Dock,
    Notch,
    Media,
    Productivity,
    Widgets,
    About,
}

pub const SECTIONS: [Section; 7] = [
    Section::General,
    Section::Dock,
    Section::Notch,
    Section::Media,
    Section::Productivity,
    Section::Widgets,
    Section::About,
];

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Dock => "Dock",
            Section::Notch => "Notch",
            Section::Media => "Media",
            Section::Productivity => "Productivity",
            Section::Widgets => "Widgets",
            Section::About => "About",
        }
    }

    pub fn from_title(title: &str) -> Option<Section> {
        let t = title.trim();
        SECTIONS
            .iter()
            .copied()
            .find(|s| s.title().eq_ignore_ascii_case(t))
    }

    /// Sidebar SF-style Direct2D vector icon.
    pub fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Settings,
            Section::Dock => Icon::Grid,
            Section::Notch => Icon::Sparkle,
            Section::Media => Icon::MusicNote,
            Section::Productivity => Icon::CheckboxChecked,
            Section::Widgets => Icon::Cloud,
            Section::About => Icon::Document,
        }
    }

    /// iOS Settings colored squircle badge background for each section.
    pub fn badge_color(self) -> Rgba {
        match self {
            Section::General => Rgba::hex(0x8E8E93, 1.0),
            Section::Dock => Rgba::hex(0x0A84FF, 1.0),
            Section::Notch => Rgba::hex(0xBF5AF2, 1.0),
            Section::Media => Rgba::hex(0xFF375F, 1.0),
            Section::Productivity => Rgba::hex(0xFF9F0A, 1.0),
            Section::Widgets => Rgba::hex(0x30D158, 1.0),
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
    ResetWidgetOrder,
    ExportSettings,
    ImportSettings,
    BackupData,
    RestoreBackup,
    ExportTheme,
    ImportTheme,
    ExportDiagnostics,
}

/// Interactive compact-state preview modes inside the Appearance Live Liquid Glass Preview Card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PreviewMode {
    #[default]
    Idle,
    Mascot,
    Music,
    Hud,
    Popup,
    Activity,
}

pub const PREVIEW_MODES: [PreviewMode; 6] = [
    PreviewMode::Idle,
    PreviewMode::Mascot,
    PreviewMode::Music,
    PreviewMode::Hud,
    PreviewMode::Popup,
    PreviewMode::Activity,
];

impl PreviewMode {
    #[cfg(test)]
    pub fn label(self) -> &'static str {
        match self {
            PreviewMode::Idle => "Idle",
            PreviewMode::Mascot => "Mascot",
            PreviewMode::Music => "Music",
            PreviewMode::Hud => "HUD",
            PreviewMode::Popup => "Popup",
            PreviewMode::Activity => "Activity",
        }
    }

    pub fn index(self) -> usize {
        match self {
            PreviewMode::Idle => 0,
            PreviewMode::Mascot => 1,
            PreviewMode::Music => 2,
            PreviewMode::Hud => 3,
            PreviewMode::Popup => 4,
            PreviewMode::Activity => 5,
        }
    }

    pub fn from_index(idx: usize) -> Option<Self> {
        PREVIEW_MODES.get(idx).copied()
    }

    /// Target `(width, height)` in logical px for the live preview island shell.
    pub fn shell_size(self) -> (f32, f32) {
        match self {
            PreviewMode::Idle => (168.0, 28.0),
            PreviewMode::Mascot => (156.0, 30.0),
            PreviewMode::Music => (216.0, 30.0),
            PreviewMode::Hud => (208.0, 30.0),
            PreviewMode::Popup => (232.0, 38.0),
            PreviewMode::Activity => (224.0, 30.0),
        }
    }
}

/// Which DPAPI-encrypted API key an `ApiKey` row edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyTarget {
    Gemini,
    OpenAi,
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
    /// Text field paired with a native Win32 Browse file-picker button (PNG / JPG / GIF).
    FilePath(&'static str, &'static str),
    /// Specific-monitor dropdown (options come from `enumerate_monitors`).
    Monitor,
    /// Drag-reorder + visibility list of the 8 pages.
    Pages,
    /// Masked API key (DPAPI only).
    ApiKey(KeyTarget),
    /// Plain caption line (the row label is the text).
    Info,
    /// Read-only two-column key/value row inside a grouped card (label left, value right).
    KeyValue(&'static str),
    Version,
    Button(&'static str, Action),
    /// Visual 13-theme swatch grid for Dock Optics.
    ThemeGrid(&'static str),
}

/// Visual swatch metadata for each of the 13 built-in Dock theme presets.
#[derive(Clone, Copy, Debug)]
pub struct DockThemeSwatch {
    pub id: &'static str,
    pub label: &'static str,
    pub bg_hex: u32,
    pub accent_hex: u32,
    pub light_surface: bool,
}

pub const DOCK_THEMES: [DockThemeSwatch; 13] = [
    DockThemeSwatch { id: "tahoe_clear", label: "Tahoe Clear", bg_hex: 0x1E2A3A, accent_hex: 0x5AC8FA, light_surface: false },
    DockThemeSwatch { id: "tahoe_frosted", label: "Tahoe Frosted", bg_hex: 0x2C3545, accent_hex: 0x9AD8FF, light_surface: false },
    DockThemeSwatch { id: "obsidian_glass", label: "Obsidian", bg_hex: 0x12131A, accent_hex: 0x8E8E93, light_surface: false },
    DockThemeSwatch { id: "aurora_glass", label: "Aurora", bg_hex: 0x182E38, accent_hex: 0x34D399, light_surface: false },
    DockThemeSwatch { id: "sakura_glass", label: "Sakura", bg_hex: 0x382032, accent_hex: 0xF472B6, light_surface: false },
    DockThemeSwatch { id: "ocean_glass", label: "Ocean", bg_hex: 0x122A45, accent_hex: 0x38BDF8, light_surface: false },
    DockThemeSwatch { id: "warm_stone", label: "Warm Stone", bg_hex: 0x3B352E, accent_hex: 0xD6C7B2, light_surface: false },
    DockThemeSwatch { id: "slate_stone", label: "Slate Stone", bg_hex: 0x2B313B, accent_hex: 0x94A3B8, light_surface: false },
    DockThemeSwatch { id: "sandstone", label: "Sandstone", bg_hex: 0x453B2E, accent_hex: 0xE2C799, light_surface: false },
    DockThemeSwatch { id: "graphite_solid", label: "Graphite", bg_hex: 0x242428, accent_hex: 0xA1A1AA, light_surface: false },
    DockThemeSwatch { id: "midnight_solid", label: "Midnight", bg_hex: 0x0F172A, accent_hex: 0x60A5FA, light_surface: false },
    DockThemeSwatch { id: "snow_solid", label: "Snow", bg_hex: 0xE5E7EB, accent_hex: 0x0A84FF, light_surface: true },
    DockThemeSwatch { id: "nord_solid", label: "Nord", bg_hex: 0x2E3440, accent_hex: 0x88C0D0, light_surface: false },
];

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

const fn badged_row(
    group: Option<&'static str>,
    label: &'static str,
    ctl: Ctl,
    icon: Icon,
    color: Rgba,
) -> Row {
    Row { label, ctl, group, badge: Some((icon, color)) }
}

const fn badged_toggle(
    group: Option<&'static str>,
    label: &'static str,
    path: &'static str,
    icon: Icon,
    color: Rgba,
) -> Row {
    Row { label, ctl: Ctl::Toggle(path), group, badge: Some((icon, color)) }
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

/// Whether a row participates in keyboard focus navigation.
pub fn is_focusable(ctl: &Ctl) -> bool {
    !matches!(ctl, Ctl::Info | Ctl::KeyValue(_) | Ctl::Version)
}

/// Next/previous focusable row index in `rows`, skipping non-interactive rows and wrapping around.
/// `current = None` starts at the first (forward) or last (backward) focusable row.
pub fn next_focusable(rows: &[Row], current: Option<usize>, forward: bool) -> Option<usize> {
    let n = rows.len();
    if n == 0 {
        return None;
    }
    let focusable = |i: usize| is_focusable(&rows[i].ctl);
    match current {
        None => {
            if forward {
                (0..n).find(|&i| focusable(i))
            } else {
                (0..n).rev().find(|&i| focusable(i))
            }
        }
        Some(cur) => {
            if cur >= n {
                return next_focusable(rows, None, forward);
            }
            if forward {
                for off in 1..=n {
                    let i = (cur + off) % n;
                    if focusable(i) {
                        return Some(i);
                    }
                }
            } else {
                for off in 1..=n {
                    let i = (cur + n - (off % n)) % n;
                    if focusable(i) {
                        return Some(i);
                    }
                }
            }
            None
        }
    }
}

/// Scroll offset that keeps `[row_top, row_bottom]` inside the visible content window
/// `[scroll + view_top, scroll + view_top + view_h]`, clamped to the scrollable range.
pub fn scroll_to_reveal(
    scroll: f32,
    row_top: f32,
    row_bottom: f32,
    view_top: f32,
    view_h: f32,
    content_h: f32,
    margin: f32,
) -> f32 {
    let mut target = scroll;
    if row_top - margin < target + view_top {
        target = row_top - margin - view_top;
    } else if row_bottom + margin > target + view_top + view_h {
        target = row_bottom + margin - view_top - view_h;
    }
    clamp_scroll(target, content_h, view_h)
}

/// Keyboard activation keys handled by the Settings content list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    Enter,
    Space,
    Left,
    Right,
}

/// Semantic action produced by a keyboard key on a focused control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAct {
    None,
    Toggle,
    Button(Action),
    Step(i32),
    OpenDropdown,
    FocusText,
    FocusKey(KeyTarget),
    BrowseFile,
    AdjustSlider(i32),
    CycleTheme(i32),
    PageMove(i32),
    PageToggle,
}

/// Pure mapping from a focused control + activation key to the semantic action to perform.
pub fn activation_for(ctl: &Ctl, key: NavKey) -> KeyAct {
    match ctl {
        Ctl::Toggle(_) => match key {
            NavKey::Enter | NavKey::Space => KeyAct::Toggle,
            _ => KeyAct::None,
        },
        Ctl::Button(_, action) => match key {
            NavKey::Enter | NavKey::Space => KeyAct::Button(*action),
            _ => KeyAct::None,
        },
        Ctl::Seg(_, opts) => {
            if opts.is_empty() {
                return KeyAct::None;
            }
            match key {
                NavKey::Left => KeyAct::Step(-1),
                NavKey::Right | NavKey::Enter | NavKey::Space => KeyAct::Step(1),
            }
        }
        Ctl::Drop(_, opts) => {
            if opts.is_empty() {
                return KeyAct::None;
            }
            match key {
                NavKey::Left => KeyAct::Step(-1),
                NavKey::Right => KeyAct::Step(1),
                NavKey::Enter | NavKey::Space => KeyAct::OpenDropdown,
            }
        }
        Ctl::Monitor => match key {
            NavKey::Left => KeyAct::Step(-1),
            NavKey::Right => KeyAct::Step(1),
            NavKey::Enter | NavKey::Space => KeyAct::OpenDropdown,
        },
        Ctl::Text(..) => match key {
            NavKey::Enter => KeyAct::FocusText,
            _ => KeyAct::None,
        },
        Ctl::FilePath(..) => match key {
            NavKey::Enter => KeyAct::FocusText,
            NavKey::Space => KeyAct::BrowseFile,
            _ => KeyAct::None,
        },
        Ctl::ApiKey(target) => match key {
            NavKey::Enter => KeyAct::FocusKey(*target),
            _ => KeyAct::None,
        },
        Ctl::Slider { .. } => match key {
            NavKey::Left => KeyAct::AdjustSlider(-1),
            NavKey::Right => KeyAct::AdjustSlider(1),
            _ => KeyAct::None,
        },
        Ctl::ThemeGrid(_) => match key {
            NavKey::Left => KeyAct::CycleTheme(-1),
            NavKey::Right | NavKey::Enter | NavKey::Space => KeyAct::CycleTheme(1),
        },
        Ctl::Pages => match key {
            NavKey::Left => KeyAct::PageMove(-1),
            NavKey::Right => KeyAct::PageMove(1),
            NavKey::Enter | NavKey::Space => KeyAct::PageToggle,
        },
        Ctl::Info | Ctl::KeyValue(_) | Ctl::Version => KeyAct::None,
    }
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
const VOLUME_STEP_OPTS: Opts = &[("2%", "2"), ("4%", "4"), ("5%", "5")];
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
const PROVIDER_OPTS: Opts = &[
    ("Gemini", "gemini"),
    ("Ollama", "ollama"),
    ("OpenAI", "openai"),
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
const DOCK_EDGE_OPTS: Opts = &[
    ("Bottom", "bottom"),
    ("Top", "top"),
    ("Left", "left"),
    ("Right", "right"),
];
const DOCK_MONITOR_OPTS: Opts = &[
    ("Primary", "primary"),
    ("All", "all"),
];
const BAR_SIZE_PRESET_OPTS: Opts = &[
    ("XS", "42"),
    ("Compact", "48"),
    ("Medium", "52"),
    ("Large", "68"),
];
const PHOTO_ASPECT_OPTS: Opts = &[
    ("Auto", "auto"),
    ("1:1", "square"),
    ("4:3", "wide43"),
    ("16:9", "wide169"),
];
const SCENARIO_OPTS: Opts = &[
    ("Normal", "normal"),
    ("Work", "work"),
    ("Gaming", "gaming"),
];
const SPOTLIGHT_HOTKEY_OPTS: Opts = &[
    ("Ctrl + Space", "ctrl_space"),
    ("Alt + Space", "alt_space"),
    ("Ctrl + Alt + L", "ctrl_alt_l"),
];
const FONT_OPTS: Opts = &[
    ("Geist", "geist"),
    ("Jakarta", "jakarta"),
    ("SF Pro", "sf_pro"),
    ("Segoe UI", "segoe"),
];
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
            badged_row(Some("USER PROFILE"), "Display name", Ctl::Text("/general/profileName", "Your name"), Icon::Settings, Rgba::hex(0x0A84FF, 1.0)),
            badged_row(None, "Avatar image", Ctl::FilePath("/general/profileAvatarPath", "PNG / JPG / GIF"), Icon::Camera, Rgba::hex(0x5E5CE6, 1.0)),
            badged_toggle(Some("STARTUP & SIZE"), "Start with Windows", "/general/launchAtStartup", Icon::Storm, Rgba::hex(0x30D158, 1.0)),
            row("Notch size", Ctl::Drop("/general/size", SIZE_OPTS)),
            toggle("Minimal idle strip", "/general/minimal"),
            toggle("Full mascot idle", "/general/mascotIdle"),
            toggle("Compact System Pulse", "/general/compactSysPulse"),
            badged_row(Some("DISPLAY & MONITOR"), "Notch screen", Ctl::Seg("/display/monitorMode", MODE_OPTS), Icon::Brightness, Rgba::hex(0x0A84FF, 1.0)),
            row("Monitor", Ctl::Monitor),
            badged_toggle(Some("EXPERIENCE"), "Neux mascot", "/general/mascot", Icon::Sparkle, Rgba::hex(0xBF5AF2, 1.0)),
            toggle("Live Activities", "/general/liveActivities"),
            toggle("Downloads as activities (restart)", "/general/downloadActivities"),
            toggle("Local API (restart)", "/general/localApi"),
            badged_toggle(Some("CLOCK & INTERACTION"), "Date & time", "/general/showClock", Icon::Timer, Rgba::hex(0xFF9F0A, 1.0)),
            row("Ring next to the clock", Ctl::Drop("/general/statusRing", RING_OPTS)),
            toggle("Reminder sounds", "/general/sound"),
            toggle("Island gestures", "/general/gestures"),
            toggle("Context awareness", "/general/contextAware"),
            toggle("Hide in full screen", "/general/hideFullscreen"),
            toggle("Hide from screenshots", "/general/hideFromCapture"),
            badged_toggle(Some("THEME & PROFILES"), "Follow Windows theme", "/general/followWindowsTheme", Icon::Sun, Rgba::hex(0xFFD60A, 1.0)),
            badged_row(None, "App font", Ctl::Seg("/appearance/fontFamily", FONT_OPTS), Icon::Document, Rgba::hex(0x0A84FF, 1.0)),
            badged_row(None, "Scenario profile", Ctl::Seg("/general/scenarioProfile", SCENARIO_OPTS), Icon::Grid, Rgba::hex(0x30D158, 1.0)),
            toggle("Auto Gaming Mode in fullscreen", "/general/autoGamingMode"),
            badged_row(Some("BACKUP & RESTORE"), "Export settings (.json)", Ctl::Button("Export", Action::ExportSettings), Icon::External, Rgba::hex(0x0A84FF, 1.0)),
            badged_row(None, "Import settings (.json)", Ctl::Button("Import", Action::ImportSettings), Icon::Folder, Rgba::hex(0x5E5CE6, 1.0)),
        ],
        Section::Dock => vec![
            badged_toggle(Some("DOCK & ISLAND"), "Enable Neux Dock", "/dock/enabled", Icon::Grid, Rgba::hex(0x0A84FF, 1.0)),
            toggle("Hide Windows taskbar", "/dock/hide_windows_taskbar"),
            toggle("Show top Dynamic Island", "/general/islandEnabled"),
            badged_row(Some("POSITION & AUTO-HIDE"), "Screen edge", Ctl::Seg("/dock/edge", DOCK_EDGE_OPTS), Icon::External, Rgba::hex(0x30D158, 1.0)),
            row("Active monitors", Ctl::Seg("/dock/monitors", DOCK_MONITOR_OPTS)),
            toggle("Auto-hide", "/dock/auto_hide"),
            row("Bar size preset", Ctl::Seg("/dock/bar_size", BAR_SIZE_PRESET_OPTS)),
            slider("Bar height", "/dock/bar_size", 36.0, 80.0, 2.0, " px"),
            slider("Floating margin", "/dock/floating_margin", 0.0, 32.0, 1.0, " px"),
            badged_toggle(Some("MOTION & INTERACTION"), "Hover magnification", "/dock/hover_magnification", Icon::Sparkle, Rgba::hex(0xBF5AF2, 1.0)),
            slider("Magnification strength", "/dock/magnification_scale", 1.0, 2.0, 0.05, "x"),
            toggle("Launch bounce", "/dock/launch_bounce"),
            toggle("Alt+Tab Switcher", "/dock/alt_tab_switcher"),
            toggle("Genie minimize", "/dock/genie_minimize"),
            toggle("Per-app scroll volume", "/dock/per_app_scroll_volume"),
            toggle("Hover live thumbnails", "/dock/hover_live_previews"),
            toggle("24-hour clock", "/dock/widgets/clock_24h"),
            toggle("Show seconds", "/dock/widgets/clock_seconds"),
            badged_row(None, "Spotlight hotkey", Ctl::Seg("/general/spotlightHotkey", SPOTLIGHT_HOTKEY_OPTS), Icon::Search, Rgba::hex(0x0A84FF, 1.0)),
            row("Emergency restore", Ctl::KeyValue("Ctrl + Alt + Shift + R")),
            group_row("DOCK GLASS OPTICS", "", Ctl::ThemeGrid("/dock/glass/theme")),
            badged_row(None, "Export theme (.json)", Ctl::Button("Export theme…", Action::ExportTheme), Icon::External, Rgba::hex(0x0A84FF, 1.0)),
            badged_row(None, "Import theme (.json)", Ctl::Button("Import theme…", Action::ImportTheme), Icon::Folder, Rgba::hex(0x5E5CE6, 1.0)),
            group_slider("SURFACE OPTICS", "Frost", "/dock/glass/frost", 0.0, 1.0, 0.02, ""),
            slider("Refraction", "/dock/glass/refraction", 0.0, 1.0, 0.02, ""),
            slider("Clarity", "/dock/glass/clarity", 0.0, 1.0, 0.02, ""),
            slider("Rim intensity", "/dock/glass/rim_intensity", 0.0, 1.0, 0.02, ""),
            slider("Vibrancy", "/dock/glass/vibrancy", 0.0, 1.0, 0.02, ""),
            slider("Opacity", "/dock/glass/opacity", 0.2, 1.0, 0.02, ""),
            group_row("ACCENT & BRANDING", "Accent color", Ctl::Text("/dock/glass/accent_hex", "#RRGGBB")),
            row("Custom Start icon / GIF", Ctl::FilePath("/dock/glass/custom_start_icon", "PNG / GIF")),
            badged_toggle(Some("DOCK WIDGETS"), "Spotlight Search", "/dock/widgets/spotlight", Icon::Search, Rgba::hex(0x0A84FF, 1.0)),
            toggle("Media Pill", "/dock/widgets/media_pill"),
            toggle("Audio-Reactive Wave", "/dock/widgets/audio_wave"),
            toggle("Photo & GIF Widget", "/general/photoGifEnabled"),
            row("Photo / GIF file", Ctl::FilePath("/general/photoGifPath", "PNG / JPG / GIF")),
            row("Photo / GIF Dock size", Ctl::Seg("/dock/widgets/photo_gif_aspect", PHOTO_ASPECT_OPTS)),
            toggle("File & Folder Shelf Stack", "/dock/widgets/file_shelf"),
            toggle("Virtual Desktops (Spaces)", "/dock/widgets/workspaces"),
            toggle("Ask Neux", "/dock/widgets/ask_neux"),
            toggle("Calendar & World Clock", "/dock/widgets/calendar_agenda"),
            toggle("Weather", "/dock/widgets/weather"),
            toggle("Prayer Times", "/dock/widgets/prayer_times"),
            toggle("System Stats (CPU/RAM)", "/dock/widgets/sys_stats"),
            toggle("Clipboard History", "/dock/widgets/clipboard"),
            toggle("Notifications", "/dock/widgets/notifications"),
            toggle("Gaming Hub", "/dock/widgets/gaming_hub"),
            toggle("Developer", "/dock/widgets/developer"),
            toggle("Revenue", "/dock/widgets/revenue"),
            toggle("Social", "/dock/widgets/social"),
            toggle("Automations", "/dock/widgets/automations"),
            group_row("DOCK ORDER", "Reset Dock item order", Ctl::Button("Reset", Action::ResetWidgetOrder)),
            row("Drag any app, widget, or icon horizontally on the Dock bar to place it anywhere.", Ctl::Info),
        ],
        Section::Notch => vec![
            badged_row(Some("SHAPE & LIQUID GLASS"), "Shape", Ctl::Seg("/appearance/notchStyle", STYLE_OPTS), Icon::Sparkle, Rgba::hex(0xBF5AF2, 1.0)),
            toggle("Glass", "/appearance/glass"),
            row("Glass style", Ctl::Seg("/appearance/glassStyle", GLASS_STYLE_OPTS)),
            slider("Glass tint", "/appearance/glassTint", 0.0, 100.0, 1.0, "%"),
            badged_row(Some("ACCENT & BRANDING"), "Theme", Ctl::Seg("/appearance/themeId", THEME_OPTS), Icon::Sun, Rgba::hex(0xFF9F0A, 1.0)),
            row("Accent color", Ctl::Text("/appearance/accentColor", "#RRGGBB")),
            slider("Corner radius", "/appearance/cornerRadiusScale", 0.5, 2.0, 0.05, "x"),
            row("Open the notch", Ctl::Seg("/appearance/openClick", OPEN_OPTS)),
            badged_toggle(Some("VISUAL EFFECTS & MOTION"), "Page icons", "/appearance/pageIcons", Icon::Grid, Rgba::hex(0x0A84FF, 1.0)),
            toggle("Idle micro-progress strip", "/appearance/idleProgressStrip"),
            toggle("Context rim glow", "/appearance/contextRimGlow"),
            toggle("Mascot moods", "/appearance/mascotMoods"),
            toggle("Day tint", "/appearance/dayTint"),
            toggle("Music pulse", "/appearance/musicPulse"),
            row("Animation speed", Ctl::Seg("/appearance/fastAnimation", SPEED_OPTS)),
            toggle("Motion blur", "/appearance/motionBlur"),
            toggle("Reduce motion", "/appearance/reducedMotion"),
            badged_preview_row(Some("PREVIEW STUDIO"), "Volume HUD", "Preview", PreviewKind::VolumeHud, Icon::Volume, Rgba::hex(0x0A84FF, 1.0)),
            badged_preview_row(None, "Bluetooth Device Card", "Preview", PreviewKind::BluetoothCard, Icon::Bluetooth, Rgba::hex(0x5E5CE6, 1.0)),
            badged_preview_row(None, "MagSafe Charging Card", "Preview", PreviewKind::ChargingCard, Icon::Storm, Rgba::hex(0x30D158, 1.0)),
            badged_preview_row(None, "Download Live Activity", "Preview", PreviewKind::DownloadActivity, Icon::External, Rgba::hex(0x64D2FF, 1.0)),
            badged_preview_row(None, "Prayer Time Card", "Preview", PreviewKind::PrayerCard, Icon::Moon, Rgba::hex(0xFFD60A, 1.0)),
            badged_preview_row(None, "Notification Banner", "Preview", PreviewKind::Notification, Icon::Bell, Rgba::hex(0xFF453A, 1.0)),
            badged_preview_row(None, "Focus Summary Peek", "Preview", PreviewKind::FocusSummary, Icon::Timer, Rgba::hex(0xFF9F0A, 1.0)),
            badged_preview_row(None, "Color Picker (Eyedropper)", "Pick", PreviewKind::ColorPicker, Icon::WaterDrop, Rgba::hex(0xFF375F, 1.0)),
            badged_preview_row(None, "Quick Mirror (Webcam)", "Toggle", PreviewKind::QuickMirror, Icon::Camera, Rgba::hex(0x30D158, 1.0)),
            badged_preview_row(None, "Caffeine (Keep Awake)", "Toggle", PreviewKind::CaffeineToggle, Icon::Sun, Rgba::hex(0xFF9F0A, 1.0)),
            badged_toggle(Some("NOTCH ALERTS"), "Enable Notch notifications", "/general/notchAlerts", Icon::Bell, Rgba::hex(0xFF453A, 1.0)),
            toggle("Prayer reminders (Sholat)", "/prayer/reminder"),
            toggle("Prayer 10 min early alert", "/prayer/earlyReminder"),
            toggle("Water reminders", "/water/enabled"),
            toggle("To-do reminders", "/todo/remindStart"),
            toggle("Meeting countdown", "/todo/meetingCountdown"),
            toggle("Windows notifications", "/today/notifications"),
            toggle("Focus summary", "/pomodoro/focusSummary"),
            row("Alerts for hidden pages (such as Prayer or Water) are automatically muted.", Ctl::Info),
            badged_toggle(Some("HUD & POPUPS"), "Volume", "/hud/volume", Icon::Volume, Rgba::hex(0x0A84FF, 1.0)),
            toggle("Brightness", "/hud/brightness"),
            toggle("Hide Windows volume & brightness OSD", "/hud/hideWindowsOsd"),
            row("Volume key step", Ctl::Seg("/hud/volumeStep", VOLUME_STEP_OPTS)),
            toggle("Caps Lock", "/hud/capsLock"),
            toggle("Input language", "/hud/inputLanguage"),
            toggle("Battery popup", "/hud/popupBattery"),
            toggle("Wi-Fi popup", "/hud/popupWifi"),
            toggle("Bluetooth popup", "/hud/popupBluetooth"),
            group_row("PAGES", "Pages", Ctl::Pages),
            row("Drag a page to reorder it. Use the switch to show or hide it.", Ctl::Info),
        ],
        Section::Media => vec![
            badged_toggle(Some("MUSIC & LYRICS"), "Show lyrics", "/music/showLyrics", Icon::MusicNote, Rgba::hex(0xFF375F, 1.0)),
            toggle("Compact lyrics", "/music/compactLyrics"),
            row("Show lyrics earlier by", Ctl::Seg("/music/lyricsEarlier", LEAD_OPTS)),
            badged_toggle(Some("AUDIO"), "Audio output switcher", "/music/audioSwitcher", Icon::Volume, Rgba::hex(0x0A84FF, 1.0)),
        ],
        Section::Productivity => vec![
            badged_row(Some("SHORTCUTS"), "Slot 1", Ctl::Drop("/shortcuts/tiles/0", SHORTCUT_OPTS), Icon::Sparkle, Rgba::hex(0x5E5CE6, 1.0)),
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
            badged_toggle(Some("SHELF & CLIPBOARD"), "Clear shelf on startup", "/shelf/clearOnStartup", Icon::Folder, Rgba::hex(0x0A84FF, 1.0)),
            toggle("Clipboard history", "/shelf/clipboardEnabled"),
            slider("Max clipboard items", "/shelf/clipboardMax", 5.0, 50.0, 1.0, ""),
            toggle("Keep history after restart", "/shelf/clipboardKeep"),
            toggle("Smart clipboard suggestions", "/shelf/smartClipboard"),
            toggle("Screenshot pill", "/shelf/screenshotPill"),
            badged_toggle(Some("TO-DO & CALENDAR"), "Remind at start", "/todo/remindStart", Icon::CheckboxChecked, Rgba::hex(0xFF9F0A, 1.0)),
            toggle("Remind at end", "/todo/remindEnd"),
            row("Snooze", Ctl::Seg("/todo/snoozeMin", SNOOZE_OPTS)),
            toggle("Ordered tasks", "/todo/ordered"),
            row("Week starts on", Ctl::Seg("/todo/weekMonday", WEEK_OPTS)),
            row("Default calendar view", Ctl::Seg("/todo/calendarWeek", VIEW_OPTS)),
            row("Calendar (.ics) link", Ctl::Text("/todo/calendarIcsUrl", "https://\u{2026}")),
            toggle("Meeting countdown", "/todo/meetingCountdown"),
            badged_row(Some("POMODORO"), "Focus", Ctl::Slider { path: "/pomodoro/focusMin", min: 5.0, max: 90.0, step: 5.0, suffix: " min" }, Icon::Timer, Rgba::hex(0xFF453A, 1.0)),
            slider("Short break", "/pomodoro/shortBreakMin", 1.0, 30.0, 1.0, " min"),
            slider("Long break", "/pomodoro/longBreakMin", 5.0, 60.0, 5.0, " min"),
            toggle("Smart Flow Mode", "/pomodoro/flowMode"),
            toggle("Mute popups in Flow", "/pomodoro/flowMuteNotifications"),
            toggle("Focus summary", "/pomodoro/focusSummary"),
            badged_toggle(Some("TODAY & NOTIFICATIONS"), "Show notifications", "/today/notifications", Icon::Bell, Rgba::hex(0x30D158, 1.0)),
            toggle("Show message preview", "/today/notificationPreview"),
            badged_toggle(Some("WATER"), "Water reminders", "/water/enabled", Icon::WaterDrop, Rgba::hex(0x64D2FF, 1.0)),
            slider("Daily goal", "/water/goalMl", 1000.0, 4000.0, 250.0, " ml"),
            slider("Bottle size", "/water/bottleMl", 100.0, 1000.0, 50.0, " ml"),
            slider("Active from", "/water/startHour", 0.0, 23.0, 1.0, " h"),
            slider("Active until", "/water/endHour", 0.0, 23.0, 1.0, " h"),
        ],
        Section::Widgets => vec![
            badged_row(Some("WIDGETS & WEATHER"), "Left widget", Ctl::Drop("/widgets/left", WIDGET_OPTS), Icon::Cloud, Rgba::hex(0x30D158, 1.0)),
            row("Right widget", Ctl::Drop("/widgets/right", WIDGET_OPTS)),
            row("World clock city 1", Ctl::Drop("/widgets/worldClockCities/0", CITY_OPTS)),
            row("World clock city 2", Ctl::Drop("/widgets/worldClockCities/1", CITY_OPTS)),
            row("Countdown event", Ctl::Drop("/widgets/countdownEvent", EVENT_OPTS)),
            badged_toggle(Some("PRAYER"), "Prayer times", "/prayer/enabled", Icon::Moon, Rgba::hex(0xFFD60A, 1.0)),
            row("Location", Ctl::Seg("/prayer/locationMode", LOC_OPTS)),
            row("City", Ctl::Text("/prayer/city", "Jakarta")),
            row("Calculation method", Ctl::Drop("/prayer/method", METHOD_OPTS)),
            toggle("Remind at prayer time", "/prayer/reminder"),
            toggle("Remind 10 minutes early", "/prayer/earlyReminder"),
            toggle("Reminder sound", "/prayer/sound"),
            toggle("Pause media", "/prayer/pauseMedia"),
            group_slider("PRAYER ADJUSTMENTS", "Subuh adjustment", "/prayer/adjustments/subuh", -30.0, 30.0, 1.0, " min"),
            slider("Dzuhur adjustment", "/prayer/adjustments/dzuhur", -30.0, 30.0, 1.0, " min"),
            slider("Ashar adjustment", "/prayer/adjustments/ashar", -30.0, 30.0, 1.0, " min"),
            slider("Maghrib adjustment", "/prayer/adjustments/maghrib", -30.0, 30.0, 1.0, " min"),
            slider("Isya adjustment", "/prayer/adjustments/isya", -30.0, 30.0, 1.0, " min"),
            badged_row(Some("ASK NEUX"), "Provider", Ctl::Seg("/askXarr/provider", PROVIDER_OPTS), Icon::Sparkle, Rgba::hex(0xBF5AF2, 1.0)),
            row("Gemini API key", Ctl::ApiKey(KeyTarget::Gemini)),
            row("Gemini model", Ctl::Drop("/askXarr/model", MODEL_OPTS)),
            row("Ollama base URL", Ctl::Text("/askXarr/ollamaUrl", "http://localhost:11434")),
            row("Ollama model", Ctl::Text("/askXarr/ollamaModel", "llama3.2")),
            row("OpenAI-compatible base URL", Ctl::Text("/askXarr/openaiUrl", "https://api.openai.com/v1")),
            row("OpenAI-compatible model", Ctl::Text("/askXarr/openaiModel", "gpt-4o-mini")),
            row("OpenAI-compatible API key", Ctl::ApiKey(KeyTarget::OpenAi)),
            row("Translate from", Ctl::Drop("/askXarr/translateFrom", LANG_FROM_OPTS)),
            row("Translate to", Ctl::Drop("/askXarr/translateTo", LANG_TO_OPTS)),
            row("Shortcut: Ctrl + Alt + Space opens Ask Neux", Ctl::Info),
            row("Gemini and OpenAI-compatible keys are encrypted with Windows DPAPI and never stored in settings.json. Ollama runs locally without a key.", Ctl::Info),
        ],
        Section::About => vec![
            group_row("NEUX", "", Ctl::Version),
            row("Pure native Rust Dynamic Island & Liquid Glass Dock for Windows.", Ctl::Info),
            badged_toggle(Some("UPDATES"), "Check for updates automatically", "/updates/autoCheck", Icon::External, Rgba::hex(0x0A84FF, 1.0)),
            toggle("Auto-install updates on startup", "/updates/autoInstall"),
            row("Update channel", Ctl::Seg("/updates/channel", CHANNEL_OPTS)),
            row("Check for updates", Ctl::Button("Check now", Action::CheckUpdates)),
            row("Install update", Ctl::Button("Install update", Action::InstallUpdate)),
            row("Diagnostics", Ctl::Button("Export diagnostics", Action::ExportDiagnostics)),
            badged_row(Some("BACKUP & RESTORE"), "Backup all data (.zip)", Ctl::Button("Backup all data…", Action::BackupData), Icon::External, Rgba::hex(0x0A84FF, 1.0)),
            badged_row(None, "Restore backup (.zip)", Ctl::Button("Restore backup…", Action::RestoreBackup), Icon::Folder, Rgba::hex(0x5E5CE6, 1.0)),
            row("Includes settings and local data. API keys and logs are never included.", Ctl::Info),
        ],
    }
}

fn ctl_path(ctl: &Ctl) -> Option<&'static str> {
    match ctl {
        Ctl::Toggle(p)
        | Ctl::Seg(p, _)
        | Ctl::Drop(p, _)
        | Ctl::Text(p, _)
        | Ctl::FilePath(p, _)
        | Ctl::Slider { path: p, .. }
        | Ctl::ThemeGrid(p) => Some(p),
        _ => None,
    }
}

/// Flat list of searchable Settings rows for Spotlight settings search.
/// Returns `(title, section_title, keywords)` for every configurable row.
pub fn search_entries() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let mut out = Vec::new();
    for section in SECTIONS {
        let sec_title = section.title();
        for row in rows(section) {
            if row.label.trim().is_empty() {
                continue;
            }
            if matches!(
                row.ctl,
                Ctl::Info | Ctl::KeyValue(_) | Ctl::Version | Ctl::ThemeGrid(_)
            ) {
                continue;
            }
            let mut keywords: Vec<&'static str> = vec![sec_title];
            if let Some(group) = row.group {
                if !group.trim().is_empty() {
                    keywords.push(group);
                }
            }
            if let Some(path) = ctl_path(&row.ctl) {
                keywords.push(path);
            }
            out.push((row.label, sec_title, keywords));
        }
    }
    out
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
#[allow(dead_code)]
pub const PREVIEW_CARD_H: f32 = 112.0;
/// Width and height of the compact 5-mode pill switcher inside the Appearance live preview card.
pub const PREVIEW_SWITCHER_W: f32 = 300.0;
pub const PREVIEW_SWITCHER_H: f32 = 22.0;

/// Compact 5-mode pill switcher anchored at the bottom-right of the Appearance live preview card.
#[allow(dead_code)]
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
            if matches!(r.ctl, Ctl::Info | Ctl::KeyValue(_) | Ctl::Version | Ctl::ThemeGrid(_)) {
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
/// Height of the sticky Live Hero Preview card pinned above the scrolled list on every tab.
pub const HERO_H: f32 = 118.0;
/// Gap between the sticky Live Hero Preview card and the top of the scrolled list viewport.
pub const HERO_GAP: f32 = 12.0;

/// Sticky Live Hero Preview card bounding box in window logical coordinates.
pub fn hero_rect() -> Rect {
    Rect::new(inner_left(), L::HEADER_H, inner_right() - inner_left(), HERO_H)
}

/// Top edge of the right-pane scrollable list viewport in window logical coordinates.
pub fn scroll_view_top(searching: bool) -> f32 {
    if searching {
        L::HEADER_H
    } else {
        L::HEADER_H + HERO_H + HERO_GAP
    }
}

/// Top translation offset for right-pane scrolled content so row 0's group header rests cleanly
/// below the sticky header (when searching) or sticky Live Hero Preview card (normal view).
pub const CONTENT_TOP_OFFSET: f32 = 30.0;

pub fn content_top_offset(searching: bool) -> f32 {
    if searching {
        CONTENT_TOP_OFFSET
    } else {
        HERO_H + HERO_GAP + 24.0
    }
}

pub fn scroll_view_height(searching: bool) -> f32 {
    (L::WIN_H - scroll_view_top(searching)).max(120.0)
}

#[allow(dead_code)]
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
    !matches!(ctl, Ctl::Info)
}

pub fn row_height(ctl: &Ctl) -> f32 {
    match ctl {
        Ctl::Pages => PAGE_COUNT as f32 * L::PAGE_ROW_H + 8.0,
        Ctl::ApiKey(_) => L::KEY_ROW_H,
        Ctl::Info => L::INFO_ROW_H,
        Ctl::Version => 42.0,
        Ctl::ThemeGrid(_) => {
            let rows = DOCK_THEMES.len().div_ceil(THEME_GRID_COLS) as f32;
            rows * THEME_SWATCH_H + (rows - 1.0).max(0.0) * THEME_SWATCH_GAP + 20.0
        }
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
        Ctl::FilePath(..) => {
            let (field, btn) = file_path_rects(lay);
            Rect::new(field.x, field.y, btn.right() - field.x, field.h)
        }
        Ctl::Button(
            _,
            Action::ExportDiagnostics
            | Action::ExportTheme
            | Action::ImportTheme
            | Action::BackupData
            | Action::RestoreBackup,
        ) => {
            Rect::new(r - 148.0, cy(L::BUTTON_H), 148.0, L::BUTTON_H)
        }
        Ctl::Button(..) => Rect::new(r - 112.0, cy(L::BUTTON_H), 112.0, L::BUTTON_H),
        Ctl::Pages => Rect::new(inner_left(), lay.y + 4.0, inner_right() - inner_left(), PAGE_COUNT as f32 * L::PAGE_ROW_H),
        Ctl::ApiKey(_) => key_rects(lay).0,
        Ctl::Info => Rect::new(inner_left(), lay.y, inner_right() - inner_left(), lay.h),
        Ctl::KeyValue(_) => Rect::new(r - 180.0, lay.y, 180.0, lay.h),
        Ctl::Version => Rect::new(l, lay.y, r - l, lay.h),
        Ctl::ThemeGrid(_) => Rect::new(l, lay.y + 10.0, r - l, (lay.h - 20.0).max(0.0)),
    }
}

/// (text field, Browse button) for a `Ctl::FilePath` row.
pub fn file_path_rects(lay: RowLayout) -> (Rect, Rect) {
    let r = card_inner_right();
    let y = lay.y + (lay.h - L::TEXT_H) * 0.5;
    let btn_w = 72.0;
    let gap = 6.0;
    let field_w = 176.0;
    let btn = Rect::new(r - btn_w, y, btn_w, L::TEXT_H);
    let field = Rect::new(btn.x - gap - field_w, y, field_w, L::TEXT_H);
    (field, btn)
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
    Browse(usize),
    PageRow(usize),
    PageToggle(usize),
    KeyField(usize),
    KeySave(KeyTarget),
    KeyRemove(KeyTarget),
    Button(usize),
    ThemeSwatch(usize, usize),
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
            Ctl::FilePath(..) => {
                let (field, btn) = file_path_rects(*l);
                if btn.contains(cx, cy) {
                    return Some(Hit::Browse(i));
                }
                if field.contains(cx, cy) {
                    return Some(Hit::Text(i));
                }
            }
            Ctl::Button(..) if rect.contains(cx, cy) => return Some(Hit::Button(i)),
            Ctl::ThemeGrid(_) => {
                if let Some(idx) = theme_swatch_at(rect, DOCK_THEMES.len(), cx, cy) {
                    return Some(Hit::ThemeSwatch(i, idx));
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
            Ctl::ApiKey(kind) => {
                let (field, save, remove) = key_rects(*l);
                if field.contains(cx, cy) {
                    return Some(Hit::KeyField(i));
                }
                if save.contains(cx, cy) {
                    return Some(Hit::KeySave(kind));
                }
                if remove.contains(cx, cy) {
                    return Some(Hit::KeyRemove(kind));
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
                    Ctl::Toggle(p)
                    | Ctl::Seg(p, _)
                    | Ctl::Drop(p, _)
                    | Ctl::Text(p, _)
                    | Ctl::FilePath(p, _)
                    | Ctl::ThemeGrid(p) => Some(p),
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
    fn ask_neux_section_exposes_providers_and_both_keys() {
        let rows = rows(Section::Widgets);
        let provider = rows
            .iter()
            .find(|r| matches!(r.ctl, Ctl::Seg("/askXarr/provider", _)))
            .expect("provider selector");
        assert!(matches!(
            provider.ctl,
            Ctl::Seg(_, opts)
                if opts.iter().any(|(_, v)| *v == "gemini")
                    && opts.iter().any(|(_, v)| *v == "ollama")
                    && opts.iter().any(|(_, v)| *v == "openai")
        ));
        assert!(rows.iter().any(|r| matches!(r.ctl, Ctl::ApiKey(KeyTarget::Gemini))));
        assert!(rows.iter().any(|r| matches!(r.ctl, Ctl::ApiKey(KeyTarget::OpenAi))));
        for path in [
            "/askXarr/ollamaUrl",
            "/askXarr/ollamaModel",
            "/askXarr/openaiUrl",
            "/askXarr/openaiModel",
        ] {
            assert!(
                rows.iter().any(|r| matches!(r.ctl, Ctl::Text(p, _) if p == path)),
                "missing {path}"
            );
        }
    }

    #[test]
    fn ask_key_buttons_hit_carry_their_provider() {
        let rs = rows(Section::Widgets);
        let (lay, _) = layout_rows(&rs);
        let n = |_i: usize| 0usize;
        for (target, label) in [
            (KeyTarget::Gemini, "Gemini API key"),
            (KeyTarget::OpenAi, "OpenAI-compatible API key"),
        ] {
            let idx = rs.iter().position(|r| r.label == label).unwrap();
            let (field, save, remove) = key_rects(lay[idx]);
            assert_eq!(
                hit_test(&rs, &lay, &n, None, field.x + 4.0, field.y + 4.0, 3000.0),
                Some(Hit::KeyField(idx))
            );
            assert_eq!(
                hit_test(&rs, &lay, &n, None, save.x + 4.0, save.y + 4.0, 3000.0),
                Some(Hit::KeySave(target))
            );
            assert_eq!(
                hit_test(&rs, &lay, &n, None, remove.x + 4.0, remove.y + 4.0, 3000.0),
                Some(Hit::KeyRemove(target))
            );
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
        // Toggle row ("Start with Windows")
        let toggle_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Toggle("/general/launchAtStartup")))
            .unwrap();
        let t = control_rect(&rs[toggle_idx].ctl, 0, lay[toggle_idx]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, t.x + 5.0, t.y + 5.0, 600.0),
            Some(Hit::Toggle(toggle_idx))
        );
        // Left of the toggle is not a hit
        assert_eq!(hit_test(&rs, &lay, &n, None, inner_left() + 2.0, t.y + 5.0, 600.0), None);
        // FilePath row ("Avatar image") has both Text and Browse hit targets
        let fp_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::FilePath("/general/profileAvatarPath", _)))
            .unwrap();
        let (fp_field, fp_btn) = file_path_rects(lay[fp_idx]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, fp_field.x + 5.0, fp_field.y + 5.0, 600.0),
            Some(Hit::Text(fp_idx))
        );
        assert_eq!(
            hit_test(&rs, &lay, &n, None, fp_btn.x + 5.0, fp_btn.y + 5.0, 600.0),
            Some(Hit::Browse(fp_idx))
        );
        // Dropdown row (notch size)
        let drop_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Drop("/general/size", _)))
            .unwrap();
        let nd = |i: usize| if i == drop_idx { SIZE_OPTS.len() } else { 0 };
        let d = control_rect(&rs[drop_idx].ctl, SIZE_OPTS.len(), lay[drop_idx]);
        assert_eq!(hit_test(&rs, &lay, &nd, None, d.x + 3.0, d.y + 3.0, 600.0), Some(Hit::Drop(drop_idx)));
        // Open popup option wins over rows underneath
        let popup = popup_rect(d, SIZE_OPTS.len(), 1000.0);
        assert_eq!(
            hit_test(&rs, &lay, &nd, Some(drop_idx), popup.x + 6.0, popup.y + 4.0 + L::DROP_OPT_H * 2.0 + 3.0, 1000.0),
            Some(Hit::DropOpt(drop_idx, 2))
        );
    }

    #[test]
    fn pages_list_hit_testing() {
        let rs = rows(Section::Notch);
        let (lay, _) = layout_rows(&rs);
        let pages_idx = rs.iter().position(|r| matches!(r.ctl, Ctl::Pages)).unwrap();
        let n = |_i: usize| 0usize;
        let list = control_rect(&Ctl::Pages, 0, lay[pages_idx]);
        let row3 = page_row_rect(list, 3);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, row3.x + 40.0, row3.y + 5.0, 2400.0),
            Some(Hit::PageRow(3))
        );
        let tg = page_toggle_rect(row3);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, tg.x + 2.0, tg.y + 2.0, 2400.0),
            Some(Hit::PageToggle(3))
        );
    }

    #[test]
    fn segment_and_slider_hits() {
        let rs = rows(Section::Notch);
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
        let rs = rows(Section::Notch);
        assert!(matches!(rs[0].ctl, Ctl::Seg("/appearance/notchStyle", o) if o[0].0 == "Notch" && o[1].0 == "Pill"));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::Toggle("/appearance/glass"))));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::Seg("/appearance/glassStyle", o) if o[0].0 == "Regular" && o[1].0 == "Clear")));
        assert!(rs.iter().any(|r| matches!(r.ctl, Ctl::Slider { path: "/appearance/glassTint", .. })));
        assert_eq!(SECTIONS.len(), 7);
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
        // Sticky hero card sits cleanly between the header and scroll viewport.
        let hero = hero_rect();
        assert_eq!(hero.h, HERO_H);
        assert!(hero.bottom() < scroll_view_top(false));
    }

    #[test]
    fn search_filters_rows_and_groups_by_section() {
        let (empty_rows, empty_secs) = search_rows("   ");
        assert!(empty_rows.is_empty() && empty_secs.is_empty());

        let (glass_rows, glass_secs) = search_rows("glass");
        assert_eq!(glass_rows.len(), glass_secs.len());
        assert!(glass_rows.len() >= 3);
        assert!(glass_secs.contains(&Section::Notch));
        assert_eq!(glass_rows[0].group, Some("Notch"));
        assert_eq!(glass_rows[1].group, None);

        // Cross-section query ("sound" matches General and Widgets/Prayer).
        let (sound_rows, sound_secs) = search_rows("sound");
        assert!(sound_secs.contains(&Section::General));
        assert!(sound_secs.contains(&Section::Widgets));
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
        let drop_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Drop("/general/size", _)))
            .unwrap();
        let pill = dropdown_rect(lay[drop_idx], dropdown_pill_width(30.0));
        assert_eq!(pill.w, 74.0);
        assert!((pill.right() - card_inner_right()).abs() < 1e-4);

        let pop = popup_rect(pill, SIZE_OPTS.len(), 1000.0);
        assert_eq!(pop.w, L::DROP_W);
        assert!((pop.right() - pill.right()).abs() < 1e-4);

        let nd = |i: usize| if i == drop_idx { SIZE_OPTS.len() } else { 0 };
        let dw = |_i: usize| 74.0;
        // Left of compact pill does not hit
        assert_eq!(hit_test_with_drop_w(&rs, &lay, &nd, &dw, None, pill.x - 10.0, pill.y + 5.0, 600.0), None);
        // Inside compact pill hits Drop(drop_idx)
        assert_eq!(hit_test_with_drop_w(&rs, &lay, &nd, &dw, None, pill.x + 10.0, pill.y + 5.0, 600.0), Some(Hit::Drop(drop_idx)));
        // Open popup option hits DropOpt(drop_idx, 0)
        assert_eq!(
            hit_test_with_drop_w(&rs, &lay, &nd, &dw, Some(drop_idx), pop.x + 10.0, pop.y + 6.0, 1000.0),
            Some(Hit::DropOpt(drop_idx, 0))
        );
    }

    #[test]
    fn preview_buttons_present_in_target_sections_and_hit_test() {
        let cases: &[(Section, PreviewKind)] = &[
            (Section::Notch, PreviewKind::VolumeHud),
            (Section::Notch, PreviewKind::BluetoothCard),
            (Section::Notch, PreviewKind::ChargingCard),
            (Section::Notch, PreviewKind::DownloadActivity),
            (Section::Notch, PreviewKind::PrayerCard),
            (Section::Notch, PreviewKind::Notification),
            (Section::Notch, PreviewKind::FocusSummary),
            (Section::Notch, PreviewKind::ColorPicker),
            (Section::Notch, PreviewKind::QuickMirror),
            (Section::Notch, PreviewKind::CaffeineToggle),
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
                hit_test(&rs, &lay, &n, None, btn.x + 10.0, btn.y + 8.0, 2000.0),
                Some(Hit::Button(idx))
            );
        }
    }

    #[test]
    fn appearance_preview_mode_switcher_hit_testing() {
        let area = hero_rect();
        let sw = preview_mode_switcher_rect(area);
        assert!(sw.x > area.x + 180.0, "switcher leaves room for bottom-left caption badge");
        assert!(sw.right() <= area.right());
        assert!(sw.bottom() <= area.bottom());

        for (m_idx, mode) in PREVIEW_MODES.iter().enumerate() {
            assert_eq!(PreviewMode::from_index(m_idx), Some(*mode));
            assert_eq!(mode.index(), m_idx);
            let seg_w = sw.w / PREVIEW_MODES.len() as f32;
            let cx = sw.x + seg_w * (m_idx as f32 + 0.5);
            let cy = sw.y + sw.h * 0.5;
            assert_eq!(
                seg_index_at(sw, PREVIEW_MODES.len(), cx, cy),
                Some(m_idx)
            );
        }
    }

    #[test]
    fn dock_tabs_order_and_theme_grid_hit_testing() {
        assert_eq!(
            SECTIONS,
            [
                Section::General,
                Section::Dock,
                Section::Notch,
                Section::Media,
                Section::Productivity,
                Section::Widgets,
                Section::About,
            ]
        );

        let rs = rows(Section::Dock);
        let (lay, _) = layout_rows(&rs);
        let grid_idx = rs.iter().position(|r| matches!(r.ctl, Ctl::ThemeGrid(_))).unwrap();
        let n = |_i: usize| 0usize;
        let grid = control_rect(&rs[grid_idx].ctl, 0, lay[grid_idx]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, grid.x + 12.0, grid.y + 12.0, 2000.0),
            Some(Hit::ThemeSwatch(grid_idx, 0))
        );
    }

    #[test]
    fn spotlight_settings_search_entries_cover_sections() {
        let entries = search_entries();
        let has = |title: &str, section: &str| {
            entries
                .iter()
                .any(|(t, s, _)| *t == title && *s == section)
        };
        assert!(has("Volume key step", "Notch"));
        assert!(has("Glass tint", "Notch"));
        assert!(has("Prayer times", "Widgets"));
        assert!(has("Translate from", "Widgets"));
        assert!(has("Check for updates automatically", "About"));
        assert!(has("Bar size preset", "Dock"));
        assert!(has("Export settings (.json)", "General"));
        assert!(!entries.iter().any(|(t, _, _)| t.trim().is_empty()));
        assert_eq!(Section::from_title("notch"), Some(Section::Notch));
        assert_eq!(Section::from_title("Dock"), Some(Section::Dock));
        assert_eq!(Section::from_title("nope"), None);
    }

    #[test]
    fn spotlight_settings_search_matches_example_queries() {
        let entries: Vec<neux_dock::DockLiveSettingsEntry> = search_entries()
            .into_iter()
            .map(|(title, section, keywords)| neux_dock::DockLiveSettingsEntry {
                title: title.to_string(),
                section: section.to_string(),
                keywords: keywords.into_iter().map(|k| k.to_string()).collect(),
            })
            .collect();
        let top = |q: &str| {
            neux_dock::popups::spotlight::match_settings_entries(q, &entries)
                .into_iter()
                .next()
                .map(|e| (e.title.as_str(), e.section.as_str()))
        };
        assert_eq!(top("volume step"), Some(("Volume key step", "Notch")));
        assert_eq!(top("glass tint"), Some(("Glass tint", "Notch")));
        assert!(top("prayer").is_some_and(|(title, _)| title.to_lowercase().contains("prayer")));

        let matches = |q: &str| neux_dock::popups::spotlight::match_settings_entries(q, &entries);
        assert!(matches("prayer")
            .iter()
            .any(|e| e.title == "Prayer times" && e.section == "Widgets"));
        assert!(matches("prayer")
            .iter()
            .any(|e| e.title == "Prayer Times" && e.section == "Dock"));
        assert!(matches("auto update")
            .iter()
            .any(|e| e.title == "Check for updates automatically" && e.section == "About"));
        assert!(matches("dock size")
            .iter()
            .any(|e| e.title == "Bar size preset" && e.section == "Dock"));
        assert!(matches("translate")
            .iter()
            .any(|e| e.title == "Translate from" && e.section == "Widgets"));
    }

    #[test]
    fn general_section_exposes_app_font_selector() {
        let rs = rows(Section::General);
        let font_row = rs
            .iter()
            .find(|r| matches!(r.ctl, Ctl::Seg("/appearance/fontFamily", _)))
            .expect("missing App font selector in General");
        assert_eq!(font_row.label, "App font");
        assert!(font_row.badge.is_some());
        if let Ctl::Seg(_, opts) = font_row.ctl {
            assert_eq!(
                opts,
                &[
                    ("Geist", "geist"),
                    ("Jakarta", "jakarta"),
                    ("SF Pro", "sf_pro"),
                    ("Segoe UI", "segoe"),
                ]
            );
        }
    }

    #[test]
    fn dock_section_exposes_theme_export_import_buttons() {
        let rs = rows(Section::Dock);
        let grid_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::ThemeGrid(_)))
            .unwrap();
        let export_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Button("Export theme…", Action::ExportTheme)))
            .expect("missing Export theme button in Dock");
        let import_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Button("Import theme…", Action::ImportTheme)))
            .expect("missing Import theme button in Dock");
        assert_eq!(export_idx, grid_idx + 1);
        assert_eq!(import_idx, grid_idx + 2);

        let (lay, _) = layout_rows(&rs);
        let n = |_i: usize| 0usize;
        for idx in [export_idx, import_idx] {
            let btn = control_rect(&rs[idx].ctl, 0, lay[idx]);
            assert_eq!(btn.w, 148.0);
            assert_eq!(
                hit_test(&rs, &lay, &n, None, btn.x + 10.0, btn.y + 8.0, 3000.0),
                Some(Hit::Button(idx))
            );
        }
    }

    #[test]
    fn dock_theme_swatches_match_dock_preset_ids() {
        assert_eq!(DOCK_THEMES.len(), neux_dock::themes::ALL_THEMES.len());
        for (swatch, preset) in DOCK_THEMES.iter().zip(neux_dock::themes::ALL_THEMES) {
            assert_eq!(swatch.id, neux_dock::themes::preset_id(preset));
        }
    }

    #[test]
    fn about_section_exposes_export_diagnostics_button() {
        let rs = rows(Section::About);
        let idx = rs
            .iter()
            .position(|r| {
                matches!(
                    r.ctl,
                    Ctl::Button("Export diagnostics", Action::ExportDiagnostics)
                )
            })
            .expect("missing Export diagnostics button in About");
        let (lay, _) = layout_rows(&rs);
        let n = |_i: usize| 0usize;
        let btn = control_rect(&rs[idx].ctl, 0, lay[idx]);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, btn.x + 10.0, btn.y + 8.0, 2000.0),
            Some(Hit::Button(idx))
        );
    }

    #[test]
    fn about_section_exposes_backup_and_restore_buttons() {
        let rs = rows(Section::About);
        let backup_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Button("Backup all data…", Action::BackupData)))
            .expect("missing Backup all data button in About");
        let restore_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Button("Restore backup…", Action::RestoreBackup)))
            .expect("missing Restore backup button in About");
        assert_eq!(restore_idx, backup_idx + 1);
        let (lay, _) = layout_rows(&rs);
        let n = |_i: usize| 0usize;
        for idx in [backup_idx, restore_idx] {
            let btn = control_rect(&rs[idx].ctl, 0, lay[idx]);
            assert_eq!(btn.w, 148.0);
            assert_eq!(
                hit_test(&rs, &lay, &n, None, btn.x + 10.0, btn.y + 8.0, 2000.0),
                Some(Hit::Button(idx))
            );
        }
    }

    #[test]
    fn focus_navigation_skips_non_interactive_rows_and_wraps() {
        let rs = rows(Section::Notch);
        let info_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Info))
            .expect("Notch has an Info row");
        assert!(!is_focusable(&rs[info_idx].ctl));
        assert!(is_focusable(&Ctl::Toggle("/general/minimal")));
        assert!(is_focusable(&Ctl::Button("x", Action::CheckUpdates)));
        assert!(is_focusable(&Ctl::ThemeGrid("/dock/glass/theme")));
        assert!(is_focusable(&Ctl::Pages));
        assert!(!is_focusable(&Ctl::KeyValue("Ctrl + Alt + Space")));
        assert!(!is_focusable(&Ctl::Version));

        let first = next_focusable(&rs, None, true).unwrap();
        let last = next_focusable(&rs, None, false).unwrap();
        assert_eq!(first, 0);
        let expected_last = rs.iter().rposition(|r| is_focusable(&r.ctl)).unwrap();
        assert_eq!(last, expected_last);
        assert!(expected_last > info_idx);

        // Forward/backward navigation skips Info rows.
        let before = (0..info_idx).rev().find(|&i| is_focusable(&rs[i].ctl)).unwrap();
        let after = (info_idx + 1..rs.len())
            .find(|&i| is_focusable(&rs[i].ctl))
            .unwrap();
        assert_eq!(next_focusable(&rs, Some(before), true), Some(after));
        assert_eq!(next_focusable(&rs, Some(after), false), Some(before));

        // Wrap-around at both ends.
        assert_eq!(next_focusable(&rs, Some(expected_last), true), Some(first));
        assert_eq!(next_focusable(&rs, Some(first), false), Some(expected_last));

        // Out-of-range current index falls back to the first/last focusable row.
        assert_eq!(next_focusable(&rs, Some(rs.len() + 5), true), Some(first));
        assert_eq!(next_focusable(&rs, Some(rs.len() + 5), false), Some(expected_last));

        // Empty and all-inert lists have no focusable row.
        assert_eq!(next_focusable(&[], None, true), None);
        assert_eq!(next_focusable(&[], Some(0), true), None);
        let inert = vec![
            Row { label: "info", ctl: Ctl::Info, group: None, badge: None },
            Row { label: "version", ctl: Ctl::Version, group: None, badge: None },
            Row { label: "shortcut", ctl: Ctl::KeyValue("Ctrl + Alt + Space"), group: None, badge: None },
        ];
        assert_eq!(next_focusable(&inert, None, true), None);
        assert_eq!(next_focusable(&inert, Some(1), true), None);
        assert_eq!(next_focusable(&inert, Some(1), false), None);

        // A single focusable row wraps onto itself from either direction.
        let single = vec![
            Row { label: "info", ctl: Ctl::Info, group: None, badge: None },
            Row { label: "toggle", ctl: Ctl::Toggle("/general/minimal"), group: None, badge: None },
        ];
        assert_eq!(next_focusable(&single, None, true), Some(1));
        assert_eq!(next_focusable(&single, Some(1), true), Some(1));
        assert_eq!(next_focusable(&single, Some(1), false), Some(1));
        assert_eq!(next_focusable(&single, Some(0), true), Some(1));
        assert_eq!(next_focusable(&single, Some(0), false), Some(1));

        // Every real section exposes at least one keyboard-focusable row.
        for s in SECTIONS {
            let rs = rows(s);
            assert!(next_focusable(&rs, None, true).is_some(), "{s:?} has no focusable rows");
        }
    }

    #[test]
    fn scroll_to_reveal_keeps_focused_row_in_view() {
        // Normal view: view_top = 36, view_h = 410, content_h = 1000.
        assert_eq!(
            scroll_to_reveal(0.0, 60.0, 108.0, 36.0, 410.0, 1000.0, 8.0),
            0.0
        );
        // Row below the viewport scrolls just enough to show its bottom + margin.
        let s = scroll_to_reveal(0.0, 500.0, 548.0, 36.0, 410.0, 1000.0, 8.0);
        assert!((s - 110.0).abs() < 1e-4, "{s}");
        // Row above the viewport scrolls up to show its top - margin.
        let s = scroll_to_reveal(300.0, 60.0, 108.0, 36.0, 410.0, 1000.0, 8.0);
        assert!((s - 16.0).abs() < 1e-4, "{s}");
        // Clamped to the scrollable range.
        assert_eq!(
            scroll_to_reveal(0.0, 990.0, 1038.0, 36.0, 410.0, 1000.0, 8.0),
            590.0
        );
        assert_eq!(
            scroll_to_reveal(0.0, 10.0, 58.0, 36.0, 410.0, 300.0, 8.0),
            0.0
        );
    }

    #[test]
    fn activation_mapping_covers_every_control_kind() {
        let keys = [NavKey::Enter, NavKey::Space, NavKey::Left, NavKey::Right];
        let map = |ctl: &Ctl| keys.map(|k| activation_for(ctl, k));

        let toggle = Ctl::Toggle("/general/minimal");
        assert_eq!(
            map(&toggle),
            [KeyAct::Toggle, KeyAct::Toggle, KeyAct::None, KeyAct::None]
        );

        let button = Ctl::Button("Check now", Action::CheckUpdates);
        assert_eq!(
            map(&button),
            [
                KeyAct::Button(Action::CheckUpdates),
                KeyAct::Button(Action::CheckUpdates),
                KeyAct::None,
                KeyAct::None,
            ]
        );

        let seg = Ctl::Seg("/display/monitorMode", MODE_OPTS);
        assert_eq!(
            map(&seg),
            [KeyAct::Step(1), KeyAct::Step(1), KeyAct::Step(-1), KeyAct::Step(1)]
        );
        let empty_seg = Ctl::Seg("/x", &[]);
        assert_eq!(map(&empty_seg), [KeyAct::None; 4]);

        let drop = Ctl::Drop("/general/size", SIZE_OPTS);
        assert_eq!(
            map(&drop),
            [
                KeyAct::OpenDropdown,
                KeyAct::OpenDropdown,
                KeyAct::Step(-1),
                KeyAct::Step(1),
            ]
        );
        let empty_drop = Ctl::Drop("/x", &[]);
        assert_eq!(map(&empty_drop), [KeyAct::None; 4]);

        let monitor = Ctl::Monitor;
        assert_eq!(
            map(&monitor),
            [
                KeyAct::OpenDropdown,
                KeyAct::OpenDropdown,
                KeyAct::Step(-1),
                KeyAct::Step(1),
            ]
        );

        let text = Ctl::Text("/general/profileName", "Your name");
        assert_eq!(
            map(&text),
            [KeyAct::FocusText, KeyAct::None, KeyAct::None, KeyAct::None]
        );

        let file = Ctl::FilePath("/general/profileAvatarPath", "PNG / JPG / GIF");
        assert_eq!(
            map(&file),
            [KeyAct::FocusText, KeyAct::BrowseFile, KeyAct::None, KeyAct::None]
        );

        let key = Ctl::ApiKey(KeyTarget::Gemini);
        assert_eq!(
            map(&key),
            [
                KeyAct::FocusKey(KeyTarget::Gemini),
                KeyAct::None,
                KeyAct::None,
                KeyAct::None,
            ]
        );
        let openai_key = Ctl::ApiKey(KeyTarget::OpenAi);
        assert_eq!(
            activation_for(&openai_key, NavKey::Enter),
            KeyAct::FocusKey(KeyTarget::OpenAi)
        );

        let slider = Ctl::Slider {
            path: "/dock/bar_size",
            min: 36.0,
            max: 80.0,
            step: 2.0,
            suffix: " px",
        };
        assert_eq!(
            map(&slider),
            [KeyAct::None, KeyAct::None, KeyAct::AdjustSlider(-1), KeyAct::AdjustSlider(1)]
        );

        let theme = Ctl::ThemeGrid("/dock/glass/theme");
        assert_eq!(
            map(&theme),
            [
                KeyAct::CycleTheme(1),
                KeyAct::CycleTheme(1),
                KeyAct::CycleTheme(-1),
                KeyAct::CycleTheme(1),
            ]
        );

        let pages = Ctl::Pages;
        assert_eq!(
            map(&pages),
            [
                KeyAct::PageToggle,
                KeyAct::PageToggle,
                KeyAct::PageMove(-1),
                KeyAct::PageMove(1),
            ]
        );

        for inert in [
            Ctl::Info,
            Ctl::KeyValue("Ctrl + Alt + Space"),
            Ctl::Version,
        ] {
            assert!(!is_focusable(&inert));
            assert_eq!(map(&inert), [KeyAct::None; 4]);
        }
        for focusable in [toggle, button, seg, drop, monitor, text, file, key, slider, theme, pages] {
            assert!(is_focusable(&focusable));
        }

        // Non-focusable rows in every real section never produce an activation.
        for s in SECTIONS {
            for r in rows(s) {
                if !is_focusable(&r.ctl) {
                    for k in keys {
                        assert_eq!(
                            activation_for(&r.ctl, k),
                            KeyAct::None,
                            "inert row {:?} reacted to {k:?}",
                            r.label
                        );
                    }
                }
            }
        }
    }
}
