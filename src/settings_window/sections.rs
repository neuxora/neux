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
use crate::services::i18n::{self, Language};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    General,
    Dock,
    MenuBar,
    Notch,
    Media,
    Productivity,
    Widgets,
    About,
}

pub const SECTIONS: [Section; 8] = [
    Section::General,
    Section::Dock,
    Section::MenuBar,
    Section::Notch,
    Section::Media,
    Section::Productivity,
    Section::Widgets,
    Section::About,
];

impl Section {
    #[allow(dead_code)]
    pub fn title(self) -> &'static str {
        self.title_in(Language::En)
    }

    pub fn title_in(self, lang: Language) -> &'static str {
        let s = i18n::strings(lang);
        match self {
            Section::General => s.section_general,
            Section::Dock => s.section_dock,
            Section::MenuBar => s.section_menu_bar,
            Section::Notch => s.section_notch,
            Section::Media => s.section_media,
            Section::Productivity => s.section_productivity,
            Section::Widgets => s.section_widgets,
            Section::About => s.section_about,
        }
    }

    pub fn from_title(title: &str) -> Option<Section> {
        let t = title.trim();
        SECTIONS.iter().copied().find(|s| {
            s.title_in(Language::En).eq_ignore_ascii_case(t)
                || s.title_in(Language::Id).eq_ignore_ascii_case(t)
        })
    }

    /// Sidebar SF-style Direct2D vector icon.
    pub fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Settings,
            Section::Dock => Icon::Grid,
            Section::MenuBar => Icon::Wifi,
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
            Section::MenuBar => Rgba::hex(0x5E5CE6, 1.0),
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
    BackupData,
    RestoreBackup,
    ExportTheme,
    ImportTheme,
    ExportDiagnostics,
    ShowOnboarding,
    ResetLyricsOffset,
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
    /// Visual 14-theme swatch grid for Dock Optics.
    ThemeGrid(&'static str),
}

/// Visual swatch metadata for each of the 14 built-in Dock theme presets.
#[derive(Clone, Copy, Debug)]
pub struct DockThemeSwatch {
    pub id: &'static str,
    pub label: &'static str,
    pub bg_hex: u32,
    pub accent_hex: u32,
    pub light_surface: bool,
}

impl DockThemeSwatch {
    /// Localized swatch caption (falls back to the English `label` for unknown ids).
    pub fn label_in(self, lang: Language) -> &'static str {
        let s = i18n::strings(lang);
        match self.id {
            "liquid_glass" => s.theme_liquid_glass,
            "tahoe_clear" => s.theme_tahoe_clear,
            "tahoe_frosted" => s.theme_tahoe_frosted,
            "obsidian_glass" => s.theme_obsidian_glass,
            "aurora_glass" => s.theme_aurora_glass,
            "sakura_glass" => s.theme_sakura_glass,
            "ocean_glass" => s.theme_ocean_glass,
            "warm_stone" => s.theme_warm_stone,
            "slate_stone" => s.theme_slate_stone,
            "sandstone" => s.theme_sandstone,
            "graphite_solid" => s.theme_graphite_solid,
            "midnight_solid" => s.theme_midnight_solid,
            "snow_solid" => s.theme_snow_solid,
            "nord_solid" => s.theme_nord_solid,
            _ => self.label,
        }
    }
}

pub const DOCK_THEMES: [DockThemeSwatch; 14] = [
    DockThemeSwatch { id: "liquid_glass", label: "Liquid Glass", bg_hex: 0x4A6A94, accent_hex: 0xEAF4FF, light_surface: false },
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
    /// When `Some`, starts a new iOS Inset Grouped List card with this header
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
    (i18n::EN.opt_auto, "auto"),
    (i18n::EN.opt_small_100, "100"),
    (i18n::EN.opt_medium_115, "115"),
    (i18n::EN.opt_large_130, "130"),
    (i18n::EN.opt_extra_large_150, "150"),
];
const SIZE_OPTS_ID: Opts = &[
    (i18n::ID.opt_auto, "auto"),
    (i18n::ID.opt_small_100, "100"),
    (i18n::ID.opt_medium_115, "115"),
    (i18n::ID.opt_large_130, "130"),
    (i18n::ID.opt_extra_large_150, "150"),
];
const RING_OPTS: Opts = &[
    (i18n::EN.opt_battery, "battery"),
    (i18n::EN.opt_water, "water"),
    (i18n::EN.opt_tasks, "tasks"),
    (i18n::EN.opt_none, "none"),
];
const RING_OPTS_ID: Opts = &[
    (i18n::ID.opt_battery, "battery"),
    (i18n::ID.opt_water, "water"),
    (i18n::ID.opt_tasks, "tasks"),
    (i18n::ID.opt_none, "none"),
];
const STYLE_OPTS: Opts = &[(i18n::EN.opt_notch, "classic"), (i18n::EN.opt_pill, "floating")];
const STYLE_OPTS_ID: Opts = &[(i18n::ID.opt_notch, "classic"), (i18n::ID.opt_pill, "floating")];
const GLASS_STYLE_OPTS: Opts = &[(i18n::EN.opt_regular, "regular"), (i18n::EN.opt_clear, "clear")];
const GLASS_STYLE_OPTS_ID: Opts = &[(i18n::ID.opt_regular, "regular"), (i18n::ID.opt_clear, "clear")];
const THEME_OPTS: Opts = &[
    (i18n::EN.opt_obsidian, "obsidian"),
    (i18n::EN.opt_frost, "frost"),
    (i18n::EN.opt_midnight, "midnight"),
    (i18n::EN.opt_custom, "custom"),
];
const THEME_OPTS_ID: Opts = &[
    (i18n::ID.opt_obsidian, "obsidian"),
    (i18n::ID.opt_frost, "frost"),
    (i18n::ID.opt_midnight, "midnight"),
    (i18n::ID.opt_custom, "custom"),
];
const OPEN_OPTS: Opts = &[(i18n::EN.opt_hover, "false"), (i18n::EN.opt_click, "true")];
const OPEN_OPTS_ID: Opts = &[(i18n::ID.opt_hover, "false"), (i18n::ID.opt_click, "true")];
const SPEED_OPTS: Opts = &[(i18n::EN.opt_normal, "false"), (i18n::EN.opt_fast, "true")];
const SPEED_OPTS_ID: Opts = &[(i18n::ID.opt_normal, "false"), (i18n::ID.opt_fast, "true")];
pub const MODE_OPTS: Opts = &[
    (i18n::EN.opt_main_display, "primary"),
    (i18n::EN.opt_follow_cursor, "follow_cursor"),
    (i18n::EN.opt_specific, "specific"),
];
const MODE_OPTS_ID: Opts = &[
    (i18n::ID.opt_main_display, "primary"),
    (i18n::ID.opt_follow_cursor, "follow_cursor"),
    (i18n::ID.opt_specific, "specific"),
];
const LEAD_OPTS: Opts = &[
    (i18n::EN.opt_off, "0.0"),
    ("0.3 s", "0.3"),
    ("0.6 s", "0.6"),
    ("1 s", "1.0"),
];
const LEAD_OPTS_ID: Opts = &[
    (i18n::ID.opt_off, "0.0"),
    ("0.3 s", "0.3"),
    ("0.6 s", "0.6"),
    ("1 s", "1.0"),
];
const LYRICS_DISPLAY_MODE_OPTS: Opts = &[
    (i18n::EN.opt_original, "original"),
    (i18n::EN.opt_romaji, "romaji"),
    (i18n::EN.opt_both, "both"),
];
const LYRICS_DISPLAY_MODE_OPTS_ID: Opts = &[
    (i18n::ID.opt_original, "original"),
    (i18n::ID.opt_romaji, "romaji"),
    (i18n::ID.opt_both, "both"),
];
const LYRICS_LINE_ORDER_OPTS: Opts = &[
    (i18n::EN.opt_original_top, "originalTop"),
    (i18n::EN.opt_romaji_top, "romajiTop"),
];
const LYRICS_LINE_ORDER_OPTS_ID: Opts = &[
    (i18n::ID.opt_original_top, "originalTop"),
    (i18n::ID.opt_romaji_top, "romajiTop"),
];
const VOLUME_STEP_OPTS: Opts = &[("2%", "2"), ("4%", "4"), ("5%", "5")];
const SNOOZE_OPTS: Opts = &[
    (i18n::EN.opt_5_min, "5"),
    (i18n::EN.opt_10_min, "10"),
    (i18n::EN.opt_15_min, "15"),
];
const SNOOZE_OPTS_ID: Opts = &[
    (i18n::ID.opt_5_min, "5"),
    (i18n::ID.opt_10_min, "10"),
    (i18n::ID.opt_15_min, "15"),
];
const WEEK_OPTS: Opts = &[(i18n::EN.opt_sunday, "false"), (i18n::EN.opt_monday, "true")];
const WEEK_OPTS_ID: Opts = &[(i18n::ID.opt_sunday, "false"), (i18n::ID.opt_monday, "true")];
const VIEW_OPTS: Opts = &[(i18n::EN.opt_month, "false"), (i18n::EN.opt_week, "true")];
const VIEW_OPTS_ID: Opts = &[(i18n::ID.opt_month, "false"), (i18n::ID.opt_week, "true")];
const LOC_OPTS: Opts = &[(i18n::EN.opt_city, "city"), (i18n::EN.opt_my_location, "auto")];
const LOC_OPTS_ID: Opts = &[(i18n::ID.opt_city, "city"), (i18n::ID.opt_my_location, "auto")];
const WIDGET_OPTS: Opts = &[
    (i18n::EN.opt_this_week, "this_week"),
    (i18n::EN.opt_next_prayer, "next_prayer"),
    (i18n::EN.opt_system_pulse, "system_pulse"),
    (i18n::EN.opt_water, "water"),
    (i18n::EN.opt_focus_today, "focus_today"),
    (i18n::EN.opt_world_clock, "world_clock"),
    (i18n::EN.opt_battery, "battery"),
    (i18n::EN.opt_moon, "moon"),
    (i18n::EN.opt_countdown, "countdown"),
    (i18n::EN.opt_weather, "weather"),
];
const WIDGET_OPTS_ID: Opts = &[
    (i18n::ID.opt_this_week, "this_week"),
    (i18n::ID.opt_next_prayer, "next_prayer"),
    (i18n::ID.opt_system_pulse, "system_pulse"),
    (i18n::ID.opt_water, "water"),
    (i18n::ID.opt_focus_today, "focus_today"),
    (i18n::ID.opt_world_clock, "world_clock"),
    (i18n::ID.opt_battery, "battery"),
    (i18n::ID.opt_moon, "moon"),
    (i18n::ID.opt_countdown, "countdown"),
    (i18n::ID.opt_weather, "weather"),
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
    (i18n::EN.opt_new_year, "new_year"),
    (i18n::EN.opt_ramadan, "ramadan"),
    (i18n::EN.opt_eid_fitr, "eid_fitr"),
    (i18n::EN.opt_eid_adha, "eid_adha"),
    (i18n::EN.opt_independence_day, "independence_day"),
    (i18n::EN.opt_christmas, "christmas"),
];
const EVENT_OPTS_ID: Opts = &[
    (i18n::ID.opt_new_year, "new_year"),
    (i18n::ID.opt_ramadan, "ramadan"),
    (i18n::ID.opt_eid_fitr, "eid_fitr"),
    (i18n::ID.opt_eid_adha, "eid_adha"),
    (i18n::ID.opt_independence_day, "independence_day"),
    (i18n::ID.opt_christmas, "christmas"),
];
const METHOD_OPTS: Opts = &[
    ("Kemenag (Indonesia)", "kemenag"),
    ("JAKIM (Malaysia)", "jakim"),
    (i18n::EN.opt_muis_singapore, "muis"),
    ("Umm al-Qura", "umm_al_qura"),
    (i18n::EN.opt_gulf, "gulf"),
    ("Dubai", "dubai"),
    (i18n::EN.opt_egyptian, "egyptian"),
    (i18n::EN.opt_diyanet, "diyanet"),
    ("Karachi (Hanafi)", "karachi_hanafi"),
    ("Karachi (Shafi'i)", "karachi_shafii"),
];
const METHOD_OPTS_ID: Opts = &[
    ("Kemenag (Indonesia)", "kemenag"),
    ("JAKIM (Malaysia)", "jakim"),
    (i18n::ID.opt_muis_singapore, "muis"),
    ("Umm al-Qura", "umm_al_qura"),
    (i18n::ID.opt_gulf, "gulf"),
    ("Dubai", "dubai"),
    (i18n::ID.opt_egyptian, "egyptian"),
    (i18n::ID.opt_diyanet, "diyanet"),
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
    (i18n::EN.opt_auto_detect, "auto"),
    (i18n::EN.opt_lang_english, "en"),
    (i18n::EN.opt_lang_indonesian, "id"),
    (i18n::EN.opt_lang_spanish, "es"),
    (i18n::EN.opt_lang_french, "fr"),
    (i18n::EN.opt_lang_german, "de"),
    (i18n::EN.opt_lang_japanese, "ja"),
    (i18n::EN.opt_lang_chinese, "zh"),
];
const LANG_FROM_OPTS_ID: Opts = &[
    (i18n::ID.opt_auto_detect, "auto"),
    (i18n::ID.opt_lang_english, "en"),
    (i18n::ID.opt_lang_indonesian, "id"),
    (i18n::ID.opt_lang_spanish, "es"),
    (i18n::ID.opt_lang_french, "fr"),
    (i18n::ID.opt_lang_german, "de"),
    (i18n::ID.opt_lang_japanese, "ja"),
    (i18n::ID.opt_lang_chinese, "zh"),
];
const LANG_TO_OPTS: Opts = &[
    (i18n::EN.opt_lang_english, "en"),
    (i18n::EN.opt_lang_indonesian, "id"),
    (i18n::EN.opt_lang_spanish, "es"),
    (i18n::EN.opt_lang_french, "fr"),
    (i18n::EN.opt_lang_german, "de"),
    (i18n::EN.opt_lang_japanese, "ja"),
    (i18n::EN.opt_lang_chinese, "zh"),
];
const LANG_TO_OPTS_ID: Opts = &[
    (i18n::ID.opt_lang_english, "en"),
    (i18n::ID.opt_lang_indonesian, "id"),
    (i18n::ID.opt_lang_spanish, "es"),
    (i18n::ID.opt_lang_french, "fr"),
    (i18n::ID.opt_lang_german, "de"),
    (i18n::ID.opt_lang_japanese, "ja"),
    (i18n::ID.opt_lang_chinese, "zh"),
];
const CHANNEL_OPTS: Opts = &[(i18n::EN.opt_stable, "stable"), (i18n::EN.opt_beta, "beta")];
const CHANNEL_OPTS_ID: Opts = &[(i18n::ID.opt_stable, "stable"), (i18n::ID.opt_beta, "beta")];
const DOCK_EDGE_OPTS: Opts = &[
    (i18n::EN.opt_bottom, "bottom"),
    (i18n::EN.opt_top, "top"),
    (i18n::EN.opt_left, "left"),
    (i18n::EN.opt_right, "right"),
];
const DOCK_EDGE_OPTS_ID: Opts = &[
    (i18n::ID.opt_bottom, "bottom"),
    (i18n::ID.opt_top, "top"),
    (i18n::ID.opt_left, "left"),
    (i18n::ID.opt_right, "right"),
];
const DOCK_MONITOR_OPTS: Opts = &[(i18n::EN.opt_primary, "primary"), (i18n::EN.opt_all, "all")];
const DOCK_MONITOR_OPTS_ID: Opts = &[(i18n::ID.opt_primary, "primary"), (i18n::ID.opt_all, "all")];
const BAR_SIZE_PRESET_OPTS: Opts = &[
    (i18n::EN.opt_xs, "42"),
    (i18n::EN.opt_compact, "48"),
    (i18n::EN.opt_medium, "52"),
    (i18n::EN.opt_large, "68"),
];
const BAR_SIZE_PRESET_OPTS_ID: Opts = &[
    (i18n::ID.opt_xs, "42"),
    (i18n::ID.opt_compact, "48"),
    (i18n::ID.opt_medium, "52"),
    (i18n::ID.opt_large, "68"),
];
const PHOTO_ASPECT_OPTS: Opts = &[
    (i18n::EN.opt_photo_auto, "auto"),
    ("1:1", "square"),
    ("4:3", "wide43"),
    ("16:9", "wide169"),
];
const PHOTO_ASPECT_OPTS_ID: Opts = &[
    (i18n::ID.opt_photo_auto, "auto"),
    ("1:1", "square"),
    ("4:3", "wide43"),
    ("16:9", "wide169"),
];
const SCENARIO_OPTS: Opts = &[
    (i18n::EN.opt_normal, "normal"),
    (i18n::EN.opt_work, "work"),
    (i18n::EN.opt_gaming, "gaming"),
];
const SCENARIO_OPTS_ID: Opts = &[
    (i18n::ID.opt_normal, "normal"),
    (i18n::ID.opt_work, "work"),
    (i18n::ID.opt_gaming, "gaming"),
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
const LANGUAGE_OPTS: Opts = &[("English", "en"), ("Bahasa Indonesia", "id")];
const SHORTCUT_OPTS: Opts = &[
    (i18n::EN.opt_ask_neux, "ask"),
    (i18n::EN.opt_smart_ocr, "ocr"),
    (i18n::EN.opt_color_picker, "color_picker"),
    (i18n::EN.opt_quick_mirror, "mirror"),
    (i18n::EN.opt_caffeine, "caffeine"),
    (i18n::EN.opt_timer_5m, "timer_5m"),
    (i18n::EN.opt_mute_audio, "mute"),
    (i18n::EN.opt_settings, "settings"),
    (i18n::EN.opt_focus, "focus_toggle"),
    (i18n::EN.opt_water_drink, "water_drink"),
    (i18n::EN.opt_quick_note, "new_note"),
    (i18n::EN.opt_qr_share, "qr_latest"),
];
const SHORTCUT_OPTS_ID: Opts = &[
    (i18n::ID.opt_ask_neux, "ask"),
    (i18n::ID.opt_smart_ocr, "ocr"),
    (i18n::ID.opt_color_picker, "color_picker"),
    (i18n::ID.opt_quick_mirror, "mirror"),
    (i18n::ID.opt_caffeine, "caffeine"),
    (i18n::ID.opt_timer_5m, "timer_5m"),
    (i18n::ID.opt_mute_audio, "mute"),
    (i18n::ID.opt_settings, "settings"),
    (i18n::ID.opt_focus, "focus_toggle"),
    (i18n::ID.opt_water_drink, "water_drink"),
    (i18n::ID.opt_quick_note, "new_note"),
    (i18n::ID.opt_qr_share, "qr_latest"),
];

macro_rules! opts_for {
    ($name:ident, $en:ident, $id:ident) => {
        fn $name(lang: Language) -> Opts {
            match lang {
                Language::En => $en,
                Language::Id => $id,
            }
        }
    };
}

opts_for!(size_opts, SIZE_OPTS, SIZE_OPTS_ID);
opts_for!(ring_opts, RING_OPTS, RING_OPTS_ID);
opts_for!(style_opts, STYLE_OPTS, STYLE_OPTS_ID);
opts_for!(glass_style_opts, GLASS_STYLE_OPTS, GLASS_STYLE_OPTS_ID);
opts_for!(theme_opts, THEME_OPTS, THEME_OPTS_ID);
opts_for!(open_opts, OPEN_OPTS, OPEN_OPTS_ID);
opts_for!(speed_opts, SPEED_OPTS, SPEED_OPTS_ID);
opts_for!(mode_opts, MODE_OPTS, MODE_OPTS_ID);
opts_for!(lead_opts, LEAD_OPTS, LEAD_OPTS_ID);
opts_for!(
    lyrics_display_mode_opts,
    LYRICS_DISPLAY_MODE_OPTS,
    LYRICS_DISPLAY_MODE_OPTS_ID
);
opts_for!(
    lyrics_line_order_opts,
    LYRICS_LINE_ORDER_OPTS,
    LYRICS_LINE_ORDER_OPTS_ID
);
opts_for!(snooze_opts, SNOOZE_OPTS, SNOOZE_OPTS_ID);
opts_for!(week_opts, WEEK_OPTS, WEEK_OPTS_ID);
opts_for!(view_opts, VIEW_OPTS, VIEW_OPTS_ID);
opts_for!(loc_opts, LOC_OPTS, LOC_OPTS_ID);
opts_for!(widget_opts, WIDGET_OPTS, WIDGET_OPTS_ID);
opts_for!(event_opts, EVENT_OPTS, EVENT_OPTS_ID);
opts_for!(method_opts, METHOD_OPTS, METHOD_OPTS_ID);
opts_for!(lang_from_opts, LANG_FROM_OPTS, LANG_FROM_OPTS_ID);
opts_for!(lang_to_opts, LANG_TO_OPTS, LANG_TO_OPTS_ID);
opts_for!(channel_opts, CHANNEL_OPTS, CHANNEL_OPTS_ID);
opts_for!(dock_edge_opts, DOCK_EDGE_OPTS, DOCK_EDGE_OPTS_ID);
opts_for!(dock_monitor_opts, DOCK_MONITOR_OPTS, DOCK_MONITOR_OPTS_ID);
opts_for!(bar_size_preset_opts, BAR_SIZE_PRESET_OPTS, BAR_SIZE_PRESET_OPTS_ID);
opts_for!(photo_aspect_opts, PHOTO_ASPECT_OPTS, PHOTO_ASPECT_OPTS_ID);
opts_for!(scenario_opts, SCENARIO_OPTS, SCENARIO_OPTS_ID);
opts_for!(shortcut_opts, SHORTCUT_OPTS, SHORTCUT_OPTS_ID);

#[allow(dead_code)]
pub fn rows(section: Section) -> Vec<Row> {
    rows_in(section, Language::En)
}

pub fn rows_in(section: Section, lang: Language) -> Vec<Row> {
    let s = i18n::strings(lang);
    match section {
        Section::General => vec![
            group_row(s.group_user_profile, s.row_display_name, Ctl::Text("/general/profileName", s.ph_your_name)),
            row(s.row_avatar_image, Ctl::FilePath("/general/profileAvatarPath", "PNG / JPG / GIF")),
            group_row(s.group_startup_size, s.row_start_with_windows, Ctl::Toggle("/general/launchAtStartup")),
            row(s.row_notch_size, Ctl::Drop("/general/size", size_opts(lang))),
            toggle(s.row_minimal_idle_strip, "/general/minimal"),
            toggle(s.row_full_mascot_idle, "/general/mascotIdle"),
            toggle(s.row_compact_system_pulse, "/general/compactSysPulse"),
            group_row(s.group_display_monitor, s.row_notch_screen, Ctl::Seg("/display/monitorMode", mode_opts(lang))),
            row(s.row_monitor, Ctl::Monitor),
            group_row(s.group_experience, s.row_neux_mascot, Ctl::Toggle("/general/mascot")),
            toggle(s.row_live_activities, "/general/liveActivities"),
            toggle(s.row_downloads_as_activities, "/general/downloadActivities"),
            toggle(s.row_local_api, "/general/localApi"),
            group_row(s.group_clock_interaction, s.row_date_time, Ctl::Toggle("/general/showClock")),
            row(s.row_ring_next_to_clock, Ctl::Drop("/general/statusRing", ring_opts(lang))),
            toggle(s.row_reminder_sounds, "/general/sound"),
            toggle(s.row_island_gestures, "/general/gestures"),
            toggle(s.row_context_awareness, "/general/contextAware"),
            toggle(s.row_hide_in_fullscreen, "/general/hideFullscreen"),
            toggle(s.row_hide_from_screenshots, "/general/hideFromCapture"),
            group_row(s.group_theme_profiles, s.row_follow_windows_theme, Ctl::Toggle("/general/followWindowsTheme")),
            row(s.row_app_font, Ctl::Seg("/appearance/fontFamily", FONT_OPTS)),
            row(s.row_scenario_profile, Ctl::Seg("/general/scenarioProfile", scenario_opts(lang))),
            toggle(s.row_auto_gaming_mode_fullscreen, "/general/autoGamingMode"),
            group_row(s.group_language, s.row_language, Ctl::Seg("/general/language", LANGUAGE_OPTS)),
            group_row(s.group_backup_restore, s.row_backup_all_data, Ctl::Button(s.btn_backup_all_data, Action::BackupData)),
            row(s.row_restore_backup, Ctl::Button(s.btn_restore_backup, Action::RestoreBackup)),
            row(s.info_backup_includes, Ctl::Info),
        ],
        Section::Dock => vec![
            group_row(s.group_dock_island, s.row_enable_neux_dock, Ctl::Toggle("/dock/enabled")),
            toggle(s.row_hide_windows_taskbar, "/dock/hide_windows_taskbar"),
            toggle(s.row_show_top_dynamic_island, "/general/islandEnabled"),
            group_row(s.group_position_autohide, s.row_screen_edge, Ctl::Seg("/dock/edge", dock_edge_opts(lang))),
            row(s.row_active_monitors, Ctl::Seg("/dock/monitors", dock_monitor_opts(lang))),
            toggle(s.row_auto_hide, "/dock/auto_hide"),
            row(s.row_bar_size_preset, Ctl::Seg("/dock/bar_size", bar_size_preset_opts(lang))),
            slider(s.row_bar_height, "/dock/bar_size", 36.0, 80.0, 2.0, " px"),
            slider(s.row_floating_margin, "/dock/floating_margin", 0.0, 32.0, 1.0, " px"),
            group_row(s.group_motion_interaction, s.row_hover_magnification, Ctl::Toggle("/dock/hover_magnification")),
            slider(s.row_magnification_strength, "/dock/magnification_scale", 1.0, 2.0, 0.05, "x"),
            toggle(s.row_launch_bounce, "/dock/launch_bounce"),
            toggle(s.row_alt_tab_switcher, "/dock/alt_tab_switcher"),
            toggle(s.row_genie_minimize, "/dock/genie_minimize"),
            toggle(s.row_per_app_scroll_volume, "/dock/per_app_scroll_volume"),
            toggle(s.row_hover_live_thumbnails, "/dock/hover_live_previews"),
            toggle(s.row_24h_clock, "/dock/widgets/clock_24h"),
            toggle(s.row_show_seconds, "/dock/widgets/clock_seconds"),
            row(s.row_spotlight_hotkey, Ctl::Seg("/general/spotlightHotkey", SPOTLIGHT_HOTKEY_OPTS)),
            row(s.row_emergency_restore, Ctl::KeyValue("Ctrl + Alt + Shift + R")),
            group_row(s.group_dock_glass_optics, "", Ctl::ThemeGrid("/dock/glass/theme")),
            row(s.row_export_theme, Ctl::Button(s.btn_export_theme, Action::ExportTheme)),
            row(s.row_import_theme, Ctl::Button(s.btn_import_theme, Action::ImportTheme)),
            group_slider(s.group_surface_optics, s.row_frost, "/dock/glass/frost", 0.0, 1.0, 0.02, ""),
            slider(s.row_refraction, "/dock/glass/refraction", 0.0, 1.0, 0.02, ""),
            slider(s.row_clarity, "/dock/glass/clarity", 0.0, 1.0, 0.02, ""),
            slider(s.row_rim_intensity, "/dock/glass/rim_intensity", 0.0, 1.0, 0.02, ""),
            slider(s.row_vibrancy, "/dock/glass/vibrancy", 0.0, 1.0, 0.02, ""),
            slider(s.row_opacity, "/dock/glass/opacity", 0.2, 1.0, 0.02, ""),
            group_row(s.group_accent_branding, s.row_accent_color, Ctl::Text("/dock/glass/accent_hex", "#RRGGBB")),
            row(s.row_custom_start_icon, Ctl::FilePath("/dock/glass/custom_start_icon", "PNG / GIF")),
            group_row(s.group_dock_widgets, s.row_spotlight_search, Ctl::Toggle("/dock/widgets/spotlight")),
            toggle(s.row_calendar_world_clock, "/dock/widgets/calendar"),
            toggle(s.row_control_center, "/dock/widgets/control_center"),
            toggle(s.row_media_pill, "/dock/widgets/media_pill"),
            toggle(s.row_audio_reactive_wave, "/dock/widgets/audio_wave"),
            toggle(s.row_photo_gif_widget, "/general/photoGifEnabled"),
            row(s.row_photo_gif_file, Ctl::FilePath("/general/photoGifPath", "PNG / JPG / GIF")),
            row(s.row_photo_gif_dock_size, Ctl::Seg("/dock/widgets/photo_gif_aspect", photo_aspect_opts(lang))),
            toggle(s.row_file_folder_shelf, "/dock/widgets/file_shelf"),
            toggle(s.row_virtual_desktops, "/dock/widgets/workspaces"),
            toggle(s.row_ask_neux, "/dock/widgets/ask_neux"),
            toggle(s.row_weather, "/dock/widgets/weather"),
            toggle(s.row_prayer_times_dock, "/dock/widgets/prayer_times"),
            toggle(s.row_system_stats, "/dock/widgets/sys_stats"),
            toggle(s.row_clipboard_history_dock, "/dock/widgets/clipboard"),
            toggle(s.row_notifications, "/dock/widgets/notifications"),
            toggle(s.row_gaming_hub, "/dock/widgets/gaming_hub"),
            toggle(s.row_developer, "/dock/widgets/developer"),
            toggle(s.row_revenue, "/dock/widgets/revenue"),
            toggle(s.row_social, "/dock/widgets/social"),
            toggle(s.row_automations, "/dock/widgets/automations"),
            group_row(s.group_dock_order, s.row_reset_dock_order, Ctl::Button(s.btn_reset, Action::ResetWidgetOrder)),
            row(s.info_drag_dock, Ctl::Info),
        ],
        Section::MenuBar => vec![
            group_row(s.section_menu_bar, s.row_menu_bar, Ctl::Toggle("/dock/menu_bar/enabled")),
            row(s.info_menu_bar, Ctl::Info),
            group_row(s.group_menu_bar_theme, s.row_menu_bar_follow_dock, Ctl::Toggle(MENU_BAR_FOLLOWS_DOCK)),
            row("", Ctl::ThemeGrid(MENU_BAR_THEME)),
            group_row(s.group_menu_bar_items, s.row_menu_bar_battery, Ctl::Toggle("/dock/menu_bar/show_battery")),
            toggle(s.row_menu_bar_wifi, "/dock/menu_bar/show_wifi"),
            toggle(s.row_menu_bar_tray, "/dock/menu_bar/show_tray"),
            toggle(s.row_menu_bar_spotlight, "/dock/menu_bar/show_spotlight"),
        ],
        Section::Notch => vec![
            group_row(s.group_shape_liquid_glass, s.row_shape, Ctl::Seg("/appearance/notchStyle", style_opts(lang))),
            toggle(s.row_glass, "/appearance/glass"),
            row(s.row_glass_style, Ctl::Seg("/appearance/glassStyle", glass_style_opts(lang))),
            slider(s.row_glass_tint, "/appearance/glassTint", 0.0, 100.0, 1.0, "%"),
            group_row(s.group_accent_branding, s.row_theme, Ctl::Seg("/appearance/themeId", theme_opts(lang))),
            row(s.row_accent_color, Ctl::Text("/appearance/accentColor", "#RRGGBB")),
            slider(s.row_corner_radius, "/appearance/cornerRadiusScale", 0.5, 2.0, 0.05, "x"),
            row(s.row_open_the_notch, Ctl::Seg("/appearance/openClick", open_opts(lang))),
            group_row(s.group_visual_effects_motion, s.row_page_icons, Ctl::Toggle("/appearance/pageIcons")),
            toggle(s.row_idle_micro_progress, "/appearance/idleProgressStrip"),
            toggle(s.row_context_rim_glow, "/appearance/contextRimGlow"),
            toggle(s.row_mascot_moods, "/appearance/mascotMoods"),
            toggle(s.row_day_tint, "/appearance/dayTint"),
            toggle(s.row_music_pulse, "/appearance/musicPulse"),
            row(s.row_animation_speed, Ctl::Seg("/appearance/fastAnimation", speed_opts(lang))),
            toggle(s.row_motion_blur, "/appearance/motionBlur"),
            toggle(s.row_reduce_motion, "/appearance/reducedMotion"),
            badged_preview_row(Some(s.group_preview_studio), s.row_volume_hud, s.btn_preview, PreviewKind::VolumeHud, Icon::Volume, Rgba::hex(0x0A84FF, 1.0)),
            badged_preview_row(None, s.row_bluetooth_device_card, s.btn_preview, PreviewKind::BluetoothCard, Icon::Bluetooth, Rgba::hex(0x5E5CE6, 1.0)),
            badged_preview_row(None, s.row_magsafe_charging_card, s.btn_preview, PreviewKind::ChargingCard, Icon::BatteryCharging(7), Rgba::hex(0x30D158, 1.0)),
            badged_preview_row(None, s.row_download_live_activity, s.btn_preview, PreviewKind::DownloadActivity, Icon::External, Rgba::hex(0x64D2FF, 1.0)),
            badged_preview_row(None, s.row_prayer_time_card, s.btn_preview, PreviewKind::PrayerCard, Icon::Moon, Rgba::hex(0xFFD60A, 1.0)),
            badged_preview_row(None, s.row_notification_banner, s.btn_preview, PreviewKind::Notification, Icon::Bell, Rgba::hex(0xFF453A, 1.0)),
            badged_preview_row(None, s.row_focus_summary_peek, s.btn_preview, PreviewKind::FocusSummary, Icon::Timer, Rgba::hex(0xFF9F0A, 1.0)),
            badged_preview_row(None, s.row_color_picker, s.btn_pick, PreviewKind::ColorPicker, Icon::WaterDrop, Rgba::hex(0xFF375F, 1.0)),
            badged_preview_row(None, s.row_quick_mirror, s.btn_toggle, PreviewKind::QuickMirror, Icon::Camera, Rgba::hex(0x30D158, 1.0)),
            badged_preview_row(None, s.row_caffeine, s.btn_toggle, PreviewKind::CaffeineToggle, Icon::Sun, Rgba::hex(0xFF9F0A, 1.0)),
            group_row(s.group_notch_alerts, s.row_enable_notch_notifications, Ctl::Toggle("/general/notchAlerts")),
            toggle(s.row_prayer_reminders, "/prayer/reminder"),
            toggle(s.row_prayer_10min_early, "/prayer/earlyReminder"),
            toggle(s.row_water_reminders, "/water/enabled"),
            toggle(s.row_todo_reminders, "/todo/remindStart"),
            toggle(s.row_meeting_countdown, "/todo/meetingCountdown"),
            toggle(s.row_windows_notifications, "/today/notifications"),
            toggle(s.row_focus_summary, "/pomodoro/focusSummary"),
            row(s.info_hidden_pages_alerts, Ctl::Info),
            group_row(s.group_hud_popups, s.row_volume, Ctl::Toggle("/hud/volume")),
            toggle(s.row_brightness, "/hud/brightness"),
            toggle(s.row_hide_windows_osd, "/hud/hideWindowsOsd"),
            row(s.row_volume_key_step, Ctl::Seg("/hud/volumeStep", VOLUME_STEP_OPTS)),
            toggle(s.row_caps_lock, "/hud/capsLock"),
            toggle(s.row_input_language, "/hud/inputLanguage"),
            toggle(s.row_battery_popup, "/hud/popupBattery"),
            toggle(s.row_wifi_popup, "/hud/popupWifi"),
            toggle(s.row_bluetooth_popup, "/hud/popupBluetooth"),
            group_row(s.group_pages, s.row_pages, Ctl::Pages),
            row(s.info_drag_page, Ctl::Info),
        ],
        Section::Media => vec![
            group_row(s.group_music_lyrics, s.row_show_lyrics, Ctl::Toggle("/music/showLyrics")),
            toggle(s.row_compact_lyrics, "/music/compactLyrics"),
            row(s.row_lyrics_earlier, Ctl::Seg("/music/lyricsEarlier", lead_opts(lang))),
            group_row(s.group_lyrics, s.row_lyrics_display_mode, Ctl::Seg("/music/lyricsDisplayMode", lyrics_display_mode_opts(lang))),
            toggle(s.row_romanize_japanese, "/music/romanizeJapanese"),
            toggle(s.row_romanize_korean, "/music/romanizeKorean"),
            row(s.row_lyrics_line_order, Ctl::Seg("/music/lyricsLineOrder", lyrics_line_order_opts(lang))),
            slider(s.row_lyrics_offset, "/music/lyricsOffsetMs", -3000.0, 3000.0, 100.0, " ms"),
            row(s.btn_reset_lyrics_offset, Ctl::Button(s.btn_reset_lyrics_offset, Action::ResetLyricsOffset)),
            toggle(s.row_strict_duration_match, "/music/strictDurationMatch"),
            slider(s.row_duration_tolerance, "/music/durationToleranceSecs", 1.0, 15.0, 1.0, " s"),
            toggle(s.row_unsynced_fallback, "/music/unsyncedFallback"),
            slider(s.row_romaji_opacity, "/music/romajiOpacityPct", 30.0, 100.0, 5.0, " %"),
            group_row(s.group_audio, s.row_audio_output_switcher, Ctl::Toggle("/music/audioSwitcher")),
            group_row(s.group_discord_call, s.row_discord_call, Ctl::Toggle("/music/discordCall")),
            slider(s.row_call_balance, "/music/callBalance", 20.0, 100.0, 5.0, " %"),
            toggle(s.row_call_quiet, "/music/callQuiet"),
            toggle(s.row_call_panel, "/music/callPanel"),
            row(s.info_call_mute, Ctl::Info),
        ],
        Section::Productivity => vec![
            group_row(s.group_shortcuts, "Slot 1", Ctl::Drop("/shortcuts/tiles/0", shortcut_opts(lang))),
            row("Slot 2", Ctl::Drop("/shortcuts/tiles/1", shortcut_opts(lang))),
            row("Slot 3", Ctl::Drop("/shortcuts/tiles/2", shortcut_opts(lang))),
            row("Slot 4", Ctl::Drop("/shortcuts/tiles/3", shortcut_opts(lang))),
            row("Slot 5", Ctl::Drop("/shortcuts/tiles/4", shortcut_opts(lang))),
            row("Slot 6", Ctl::Drop("/shortcuts/tiles/5", shortcut_opts(lang))),
            row("Slot 7", Ctl::Drop("/shortcuts/tiles/6", shortcut_opts(lang))),
            row("Slot 8", Ctl::Drop("/shortcuts/tiles/7", shortcut_opts(lang))),
            group_row(s.group_keyboard_gestures, s.row_ask_neux, Ctl::KeyValue("Ctrl + Alt + Space")),
            row(s.row_smart_ocr, Ctl::KeyValue("Ctrl + Alt + T")),
            row(s.row_play_pause, Ctl::KeyValue(s.kv_middle_click)),
            row(s.row_prev_next_track, Ctl::KeyValue(s.kv_swipe_lr)),
            row(s.row_ask_neux_hold, Ctl::KeyValue(s.kv_hold_550ms)),
            row(s.row_switch_pages, Ctl::KeyValue(s.kv_scroll_wheel)),
            group_row(s.group_shelf_clipboard, s.row_clear_shelf_startup, Ctl::Toggle("/shelf/clearOnStartup")),
            toggle(s.row_clipboard_history, "/shelf/clipboardEnabled"),
            slider(s.row_max_clipboard_items, "/shelf/clipboardMax", 5.0, 50.0, 1.0, ""),
            toggle(s.row_keep_history_after_restart, "/shelf/clipboardKeep"),
            toggle(s.row_smart_clipboard, "/shelf/smartClipboard"),
            toggle(s.row_screenshot_pill, "/shelf/screenshotPill"),
            group_row(s.group_todo_calendar, s.row_remind_at_start, Ctl::Toggle("/todo/remindStart")),
            toggle(s.row_remind_at_end, "/todo/remindEnd"),
            row(s.row_snooze, Ctl::Seg("/todo/snoozeMin", snooze_opts(lang))),
            toggle(s.row_ordered_tasks, "/todo/ordered"),
            row(s.row_week_starts_on, Ctl::Seg("/todo/weekMonday", week_opts(lang))),
            row(s.row_default_calendar_view, Ctl::Seg("/todo/calendarWeek", view_opts(lang))),
            row(s.row_calendar_ics_link, Ctl::Text("/todo/calendarIcsUrl", "https://\u{2026}")),
            toggle(s.row_meeting_countdown, "/todo/meetingCountdown"),
            group_row(s.group_pomodoro, s.row_focus, Ctl::Slider { path: "/pomodoro/focusMin", min: 5.0, max: 90.0, step: 5.0, suffix: " min" }),
            slider(s.row_short_break, "/pomodoro/shortBreakMin", 1.0, 30.0, 1.0, " min"),
            slider(s.row_long_break, "/pomodoro/longBreakMin", 5.0, 60.0, 5.0, " min"),
            toggle(s.row_smart_flow_mode, "/pomodoro/flowMode"),
            toggle(s.row_mute_popups_flow, "/pomodoro/flowMuteNotifications"),
            toggle(s.row_focus_summary, "/pomodoro/focusSummary"),
            group_row(s.group_today_notifications, s.row_show_notifications, Ctl::Toggle("/today/notifications")),
            toggle(s.row_show_message_preview, "/today/notificationPreview"),
            group_row(s.group_water, s.row_water_reminders, Ctl::Toggle("/water/enabled")),
            slider(s.row_daily_goal, "/water/goalMl", 1000.0, 4000.0, 250.0, " ml"),
            slider(s.row_bottle_size, "/water/bottleMl", 100.0, 1000.0, 50.0, " ml"),
            slider(s.row_active_from, "/water/startHour", 0.0, 23.0, 1.0, " h"),
            slider(s.row_active_until, "/water/endHour", 0.0, 23.0, 1.0, " h"),
        ],
        Section::Widgets => vec![
            group_row(s.group_widgets_weather, s.row_left_widget, Ctl::Drop("/widgets/left", widget_opts(lang))),
            row(s.row_right_widget, Ctl::Drop("/widgets/right", widget_opts(lang))),
            row(s.row_world_clock_city_1, Ctl::Drop("/widgets/worldClockCities/0", CITY_OPTS)),
            row(s.row_world_clock_city_2, Ctl::Drop("/widgets/worldClockCities/1", CITY_OPTS)),
            row(s.row_countdown_event, Ctl::Drop("/widgets/countdownEvent", event_opts(lang))),
            group_row(s.group_prayer, s.row_prayer_times, Ctl::Toggle("/prayer/enabled")),
            row(s.row_location, Ctl::Seg("/prayer/locationMode", loc_opts(lang))),
            row(s.row_city, Ctl::Text("/prayer/city", "Jakarta")),
            row(s.row_calculation_method, Ctl::Drop("/prayer/method", method_opts(lang))),
            toggle(s.row_remind_at_prayer_time, "/prayer/reminder"),
            toggle(s.row_remind_10_min_early, "/prayer/earlyReminder"),
            toggle(s.row_reminder_sound, "/prayer/sound"),
            toggle(s.row_pause_media, "/prayer/pauseMedia"),
            group_slider(s.group_prayer_adjustments, s.row_subuh_adjustment, "/prayer/adjustments/subuh", -30.0, 30.0, 1.0, " min"),
            slider(s.row_dzuhur_adjustment, "/prayer/adjustments/dzuhur", -30.0, 30.0, 1.0, " min"),
            slider(s.row_ashar_adjustment, "/prayer/adjustments/ashar", -30.0, 30.0, 1.0, " min"),
            slider(s.row_maghrib_adjustment, "/prayer/adjustments/maghrib", -30.0, 30.0, 1.0, " min"),
            slider(s.row_isya_adjustment, "/prayer/adjustments/isya", -30.0, 30.0, 1.0, " min"),
            group_row(s.group_ask_neux, s.row_provider, Ctl::Seg("/askXarr/provider", PROVIDER_OPTS)),
            row(s.row_gemini_api_key, Ctl::ApiKey(KeyTarget::Gemini)),
            row(s.row_gemini_model, Ctl::Drop("/askXarr/model", MODEL_OPTS)),
            row(s.row_ollama_base_url, Ctl::Text("/askXarr/ollamaUrl", "http://localhost:11434")),
            row(s.row_ollama_model, Ctl::Text("/askXarr/ollamaModel", "llama3.2")),
            row(s.row_openai_base_url, Ctl::Text("/askXarr/openaiUrl", "https://api.openai.com/v1")),
            row(s.row_openai_model, Ctl::Text("/askXarr/openaiModel", "gpt-4o-mini")),
            row(s.row_openai_api_key, Ctl::ApiKey(KeyTarget::OpenAi)),
            row(s.row_translate_from, Ctl::Drop("/askXarr/translateFrom", lang_from_opts(lang))),
            row(s.row_translate_to, Ctl::Drop("/askXarr/translateTo", lang_to_opts(lang))),
            row(s.info_ask_shortcut, Ctl::Info),
            row(s.info_api_keys, Ctl::Info),
        ],
        Section::About => vec![
            group_row(s.group_neux, "", Ctl::Version),
            row(s.row_tagline_about, Ctl::Info),
            row(s.info_kanji_credit, Ctl::Info),
            row(s.row_show_welcome_tour, Ctl::Button(s.btn_show_welcome_tour, Action::ShowOnboarding)),
            group_row(s.group_updates, s.row_check_updates_auto, Ctl::Toggle("/updates/autoCheck")),
            toggle(s.row_auto_install_updates, "/updates/autoInstall"),
            row(s.row_update_channel, Ctl::Seg("/updates/channel", channel_opts(lang))),
            row(s.row_check_updates, Ctl::Button(s.btn_check_now, Action::CheckUpdates)),
            row(s.row_install_update, Ctl::Button(s.btn_install_update, Action::InstallUpdate)),
            row(s.row_diagnostics, Ctl::Button(s.btn_export_diagnostics, Action::ExportDiagnostics)),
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
    search_entries_in(Language::En)
}

pub fn search_entries_in(lang: Language) -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let mut out = Vec::new();
    for section in SECTIONS {
        let sec_title = section.title_in(lang);
        for row in rows_in(section, lang) {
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

pub const DOCK_THEME: &str = "/dock/glass/theme";
pub const MENU_BAR_THEME: &str = "/dock/menu_bar/theme";
pub const MENU_BAR_FOLLOWS_DOCK: &str = "/dock/menu_bar/follow_dock_theme";

/// The theme in use for a theme grid's `path`: the menu bar can wear the Dock's.
pub fn active_theme<'a>(json: &'a Value, path: &str) -> &'a str {
    let follows = path == MENU_BAR_THEME
        && json_at(json, MENU_BAR_FOLLOWS_DOCK).and_then(Value::as_bool).unwrap_or(true);
    let path = if follows { DOCK_THEME } else { path };
    json_at(json, path).and_then(Value::as_str).unwrap_or("tahoe_clear")
}

/// The patch for a click on a theme. The menu bar stops wearing the Dock's theme.
pub fn theme_patch(json: &Value, path: &str, id: &str) -> Value {
    if path == MENU_BAR_THEME {
        return serde_json::json!({"dock": {"menu_bar": {"theme": id, "follow_dock_theme": false}}});
    }
    build_patch(json, path, Value::from(id))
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

#[allow(dead_code)]
pub fn page_label(id: &str) -> &'static str {
    page_label_in(id, Language::En)
}

pub fn page_label_in(id: &str, lang: Language) -> &'static str {
    let s = i18n::strings(lang);
    match id {
        "music" => s.page_music,
        "shortcuts" => s.page_shortcuts,
        "shelf" => s.page_shelf_clipboard,
        "notes" => s.page_quick_notes,
        "pomodoro" => s.page_pomodoro,
        "todo" => s.page_todo_calendar,
        "water" => s.page_water,
        "today" => s.page_today,
        "widgets" => s.page_widgets,
        "prayer" => s.page_prayer,
        _ => s.page_default,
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
#[allow(dead_code)]
pub fn search_rows(query: &str) -> (Vec<Row>, Vec<Section>) {
    search_rows_in(query, Language::En)
}

/// Language-aware search: matches labels/groups/section titles in the active language and also
/// against their English counterparts so both "bahasa" and "language" find the same row.
pub fn search_rows_in(query: &str, lang: Language) -> (Vec<Row>, Vec<Section>) {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut out_rows = Vec::new();
    let mut out_secs = Vec::new();
    for s in SECTIONS {
        let sec_title = s.title_in(lang);
        let sec_title_en = s.title_in(Language::En);
        let sec_matches = sec_title.to_ascii_lowercase().contains(&q)
            || sec_title_en.to_ascii_lowercase().contains(&q);
        let mut first_in_sec = true;
        let localized = rows_in(s, lang);
        let english = rows_in(s, Language::En);
        for (r, en) in localized.into_iter().zip(english.into_iter()) {
            if matches!(r.ctl, Ctl::Info | Ctl::KeyValue(_) | Ctl::Version | Ctl::ThemeGrid(_)) {
                continue;
            }
            let label_matches = r.label.to_ascii_lowercase().contains(&q)
                || en.label.to_ascii_lowercase().contains(&q);
            let group_matches = r
                .group
                .map(|g| g.to_ascii_lowercase().contains(&q))
                .unwrap_or(false)
                || en.group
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

/// Approximate characters that fit on one line of a `Ctl::Info` caption at 11.5 px in the
/// 484 px content column. Used only for row-height estimation; rendering wraps by real width.
pub const INFO_CHARS_PER_LINE: usize = 84;
/// Line height for wrapped `Ctl::Info` captions.
pub const INFO_LINE_H: f32 = 16.0;

/// Estimated wrapped line count for an info caption.
pub fn info_line_count(label: &str) -> usize {
    let mut lines = 1usize;
    let mut cur = 0usize;
    for word in label.split_whitespace() {
        let w = word.chars().count();
        if cur == 0 {
            cur = w;
        } else if cur + 1 + w <= INFO_CHARS_PER_LINE {
            cur += 1 + w;
        } else {
            lines += 1;
            cur = w;
        }
    }
    lines
}

#[allow(dead_code)]
pub fn row_height(ctl: &Ctl) -> f32 {
    row_height_for(ctl, "")
}

pub fn row_height_for(ctl: &Ctl, label: &str) -> f32 {
    match ctl {
        Ctl::Pages => PAGE_COUNT as f32 * L::PAGE_ROW_H + 8.0,
        Ctl::ApiKey(_) => L::KEY_ROW_H,
        Ctl::Info => {
            let extra = info_line_count(label).saturating_sub(1) as f32;
            L::INFO_ROW_H + extra * INFO_LINE_H
        }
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
        let h = row_height_for(&r.ctl, r.label);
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
            header_y: top - 23.0,
            start_row: start,
            end_row: end,
            rect: Rect::new(x, top, w, bottom - top),
        });
    }
    cards
}

/// Horizontal breathing room reserved around the widest segment label (2 px inset per side plus
/// 6 px gap per side).
pub const SEG_LABEL_PAD: f32 = 16.0;

/// Total segmented-control width for `n` options: every segment is at least 88 px wide, grows to
/// fit `max_label_w` plus [`SEG_LABEL_PAD`], and the whole control stays within
/// `SEG_MAX_W - CARD_PAD_X` so it never collides with the row label.
pub fn seg_width_for_labels(n: usize, max_label_w: f32) -> f32 {
    let n = n.max(1) as f32;
    let max_w = (L::SEG_MAX_W - CARD_PAD_X).max(160.0);
    let per = (max_label_w + SEG_LABEL_PAD).max(88.0).min(max_w / n);
    per * n
}

/// Segment width per option so the control never exceeds `SEG_MAX_W` (label-agnostic estimate).
fn seg_width(n: usize) -> f32 {
    seg_width_for_labels(n, 0.0)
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
    control_rect_with_seg_w(ctl, n_opts, lay, None)
}

/// Like [`control_rect`], but `Ctl::Seg` uses `seg_w` (the full measured control width) when given
/// so the drawn thumb, label clipping and hit-test area all share one geometry.
pub fn control_rect_with_seg_w(
    ctl: &Ctl,
    n_opts: usize,
    lay: RowLayout,
    seg_w: Option<f32>,
) -> Rect {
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
            let w = seg_w.unwrap_or_else(|| seg_width(n_opts));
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
            | Action::RestoreBackup
            | Action::ShowOnboarding,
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
#[cfg(test)]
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
    hit_test_with_widths(
        rows,
        lay,
        n_opts,
        drop_w,
        &|i| seg_width(n_opts(i)),
        open,
        cx,
        cy,
        view_bottom,
    )
}

/// Hit-test content-space point (`cx`, `cy`) using per-row measured dropdown pill and segmented
/// control widths.
pub fn hit_test_with_widths(
    rows: &[Row],
    lay: &[RowLayout],
    n_opts: &dyn Fn(usize) -> usize,
    drop_w: &dyn Fn(usize) -> f32,
    seg_w: &dyn Fn(usize) -> f32,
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
            Ctl::Seg(..) => control_rect_with_seg_w(&r.ctl, n, *l, Some(seg_w(i))),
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
    fn media_section_has_lyrics_group_and_controls() {
        let rs = rows(Section::Media);
        let groups: Vec<&str> = rs.iter().filter_map(|r| r.group).collect();
        assert_eq!(groups, vec!["Music & lyrics", "Lyrics", "Audio", "Discord Call"]);
        let idx = rs.iter().position(|r| r.group == Some("Lyrics")).unwrap();
        let lyrics = &rs[idx..idx + 10];
        assert!(matches!(
            lyrics[0].ctl,
            Ctl::Seg("/music/lyricsDisplayMode", o)
                if o.iter().map(|(_, v)| *v).collect::<Vec<_>>() == vec!["original", "romaji", "both"]
        ));
        assert!(matches!(lyrics[1].ctl, Ctl::Toggle("/music/romanizeJapanese")));
        assert!(matches!(lyrics[2].ctl, Ctl::Toggle("/music/romanizeKorean")));
        assert!(matches!(
            lyrics[3].ctl,
            Ctl::Seg("/music/lyricsLineOrder", o)
                if o.iter().map(|(_, v)| *v).collect::<Vec<_>>() == vec!["originalTop", "romajiTop"]
        ));
        assert!(matches!(
            lyrics[4].ctl,
            Ctl::Slider { path: "/music/lyricsOffsetMs", min, max, step, suffix }
                if min == -3000.0 && max == 3000.0 && step == 100.0 && suffix == " ms"
        ));
        assert!(matches!(
            lyrics[5].ctl,
            Ctl::Button(_, Action::ResetLyricsOffset)
        ));
        assert!(matches!(lyrics[6].ctl, Ctl::Toggle("/music/strictDurationMatch")));
        assert!(matches!(
            lyrics[7].ctl,
            Ctl::Slider { path: "/music/durationToleranceSecs", min, max, step, suffix }
                if min == 1.0 && max == 15.0 && step == 1.0 && suffix == " s"
        ));
        assert!(matches!(lyrics[8].ctl, Ctl::Toggle("/music/unsyncedFallback")));
        assert!(matches!(
            lyrics[9].ctl,
            Ctl::Slider { path: "/music/romajiOpacityPct", min, max, step, suffix }
                if min == 30.0 && max == 100.0 && step == 5.0 && suffix == " %"
        ));
        assert_eq!(
            activation_for(
                &Ctl::Button("Reset to 0 ms", Action::ResetLyricsOffset),
                NavKey::Enter
            ),
            KeyAct::Button(Action::ResetLyricsOffset)
        );
    }

    #[test]
    fn lyrics_rows_patch_and_apply_through_store() {
        let tmp = std::env::temp_dir().join(format!(
            "neux_settings_lyrics_rows_{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let store = crate::services::store::SettingsStore::open_at(tmp.clone());
        let root = serde_json::to_value(store.get()).unwrap();
        for (path, val) in [
            ("/music/lyricsDisplayMode", json!("romaji")),
            ("/music/romanizeJapanese", json!(false)),
            ("/music/romanizeKorean", json!(false)),
            ("/music/lyricsLineOrder", json!("romajiTop")),
            ("/music/lyricsOffsetMs", json!(-200)),
            ("/music/strictDurationMatch", json!(false)),
            ("/music/durationToleranceSecs", json!(8)),
            ("/music/unsyncedFallback", json!(false)),
            ("/music/romajiOpacityPct", json!(55)),
        ] {
            store
                .update_patch(build_patch(&root, path, val))
                .unwrap_or_else(|e| panic!("patch {path}: {e}"));
        }
        let s = store.get();
        assert_eq!(s.music.lyrics_display_mode, "romaji");
        assert!(!s.music.romanize_japanese);
        assert!(!s.music.romanize_korean);
        assert_eq!(s.music.lyrics_line_order, "romajiTop");
        assert_eq!(s.music.lyrics_offset_ms, -200);
        assert!(!s.music.strict_duration_match);
        assert_eq!(s.music.duration_tolerance_secs, 8);
        assert!(!s.music.unsynced_fallback);
        assert_eq!(s.music.romaji_opacity_pct, 55);

        let root = serde_json::to_value(store.get()).unwrap();
        let reset = build_patch(&root, "/music/lyricsOffsetMs", Value::from(0));
        let s = store.update_patch(reset).unwrap();
        assert_eq!(s.music.lyrics_offset_ms, 0);
        let _ = std::fs::remove_file(&tmp);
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
        assert_eq!(SECTIONS.len(), 8);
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
                Section::MenuBar,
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
    fn picking_a_menu_bar_theme_stops_following_the_dock() {
        let mut json = serde_json::json!({"dock": {
            "glass": {"theme": "nord_solid"},
            "menu_bar": {"theme": "tahoe_clear", "follow_dock_theme": true},
        }});
        assert_eq!(active_theme(&json, MENU_BAR_THEME), "nord_solid");
        let patch = theme_patch(&json, MENU_BAR_THEME, "snow_solid");
        json["dock"]["menu_bar"] = patch["dock"]["menu_bar"].clone();
        assert_eq!(active_theme(&json, MENU_BAR_THEME), "snow_solid");
        assert_eq!(active_theme(&json, DOCK_THEME), "nord_solid");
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
        assert!(has("Backup all data (.zip)", "General"));
        assert!(!entries.iter().any(|(t, _, _)| *t == "Export settings (.json)" || *t == "Import settings (.json)"));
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
    fn about_section_exposes_show_welcome_tour_button() {
        let rs = rows(Section::About);
        let idx = rs
            .iter()
            .position(|r| {
                matches!(
                    r.ctl,
                    Ctl::Button("Show welcome tour", Action::ShowOnboarding)
                )
            })
            .expect("missing Show welcome tour button in About");
        let (lay, _) = layout_rows(&rs);
        let n = |_i: usize| 0usize;
        let btn = control_rect(&rs[idx].ctl, 0, lay[idx]);
        assert_eq!(btn.w, 148.0);
        assert_eq!(
            hit_test(&rs, &lay, &n, None, btn.x + 10.0, btn.y + 8.0, 2000.0),
            Some(Hit::Button(idx))
        );
        let rs_id = rows_in(Section::About, Language::Id);
        assert!(rs_id.iter().any(|r| matches!(
            r.ctl,
            Ctl::Button("Tampilkan tur sambutan", Action::ShowOnboarding)
        )));
    }

    #[test]
    fn general_section_exposes_backup_and_restore_group() {
        let rs = rows(Section::General);
        let lang_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Seg("/general/language", _)))
            .expect("missing Language row in General");
        let backup_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Button("Backup all data…", Action::BackupData)))
            .expect("missing Backup all data button in General");
        let restore_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Button("Restore backup…", Action::RestoreBackup)))
            .expect("missing Restore backup button in General");
        let info_idx = rs
            .iter()
            .position(|r| r.label == "Includes settings and local data. API keys and logs are never included.")
            .expect("missing backup info row in General");
        assert_eq!(backup_idx, lang_idx + 1);
        assert_eq!(restore_idx, backup_idx + 1);
        assert_eq!(info_idx, restore_idx + 1);
        assert_eq!(rs[backup_idx].group, Some("Backup & restore"));
        assert_eq!(rs[restore_idx].group, None);
        assert_eq!(rs[info_idx].group, None);
        assert!(matches!(rs[info_idx].ctl, Ctl::Info));
        assert!(!rs.iter().any(|r| r.label == "Export settings (.json)" || r.label == "Import settings (.json)"));
        assert!(!rs.iter().any(|r| matches!(r.ctl, Ctl::Button("Export", _) | Ctl::Button("Import", _))));

        let about = rows(Section::About);
        assert!(!about.iter().any(|r| matches!(r.ctl, Ctl::Button(_, Action::BackupData | Action::RestoreBackup))));
        assert!(!about.iter().any(|r| r.group == Some("Backup & restore")));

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

    #[test]
    fn indonesian_section_titles_and_language_row() {
        assert_eq!(Section::General.title_in(Language::Id), "Umum");
        assert_eq!(Section::Dock.title_in(Language::Id), "Dock");
        assert_eq!(Section::Productivity.title_in(Language::Id), "Produktivitas");
        assert_eq!(Section::Widgets.title_in(Language::Id), "Widget");
        assert_eq!(Section::About.title_in(Language::Id), "Tentang");
        assert_eq!(Section::from_title("Umum"), Some(Section::General));
        assert_eq!(Section::from_title("Tentang"), Some(Section::About));
        assert_eq!(Section::from_title("General"), Some(Section::General));

        let rs = rows_in(Section::General, Language::Id);
        let lang_row = rs
            .iter()
            .find(|r| matches!(r.ctl, Ctl::Seg("/general/language", _)))
            .expect("language row in General");
        assert_eq!(lang_row.label, "Bahasa");
        if let Ctl::Seg(_, opts) = lang_row.ctl {
            assert!(opts.iter().any(|(label, value)| *label == "English" && *value == "en"));
            assert!(opts
                .iter()
                .any(|(label, value)| *label == "Bahasa Indonesia" && *value == "id"));
        }
    }

    #[test]
    fn indonesian_rows_keep_structure_and_translate_labels() {
        for s in SECTIONS {
            let en = rows_in(s, Language::En);
            let id = rows_in(s, Language::Id);
            assert_eq!(en.len(), id.len(), "row count mismatch in {s:?}");
            for (a, b) in en.iter().zip(id.iter()) {
                assert_eq!(ctl_path(&a.ctl), ctl_path(&b.ctl), "ctl path mismatch in {s:?}");
                if !a.label.trim().is_empty() {
                    assert!(!b.label.trim().is_empty(), "empty ID label in {s:?}");
                }
                if let Some(g) = b.group {
                    assert!(!g.trim().is_empty(), "empty ID group in {s:?}");
                }
                match (a.ctl, b.ctl) {
                    (Ctl::Seg(_, ao), Ctl::Seg(_, bo)) | (Ctl::Drop(_, ao), Ctl::Drop(_, bo)) => {
                        assert_eq!(ao.len(), bo.len(), "option count mismatch in {s:?}");
                        for ((_, av), (bl, bv)) in ao.iter().zip(bo.iter()) {
                            assert_eq!(av, bv, "option value mismatch in {s:?}");
                            assert!(!bl.trim().is_empty(), "empty ID option label in {s:?}");
                        }
                    }
                    (Ctl::Button(al, aa), Ctl::Button(bl, ba)) => {
                        assert_eq!(aa, ba);
                        assert!(!al.is_empty() && !bl.is_empty());
                    }
                    _ => {}
                }
            }
        }
        let general = rows_in(Section::General, Language::Id);
        assert!(general.iter().any(|r| r.label == "Nama tampilan"));
        assert!(general.iter().any(|r| r.label == "Ikuti tema Windows"));
        let about = rows_in(Section::About, Language::Id);
        assert!(about
            .iter()
            .any(|r| matches!(r.ctl, Ctl::Button("Cek sekarang", Action::CheckUpdates))));
        assert!(about
            .iter()
            .any(|r| matches!(r.ctl, Ctl::Button("Perbarui", Action::InstallUpdate))));
        let dock = rows_in(Section::Dock, Language::Id);
        assert!(dock.iter().any(|r| r.label == "Aktifkan Neux Dock"));
        assert!(dock
            .iter()
            .any(|r| matches!(r.ctl, Ctl::Button("Atur ulang", Action::ResetWidgetOrder))));
    }

    #[test]
    fn search_matches_active_language_and_english_fallback() {
        let (rows_id, secs_id) = search_rows_in("bahasa", Language::Id);
        assert!(secs_id.contains(&Section::General));
        assert!(rows_id.iter().any(|r| r.label == "Bahasa"));

        let (rows_fallback, secs_fallback) = search_rows_in("language", Language::Id);
        assert!(secs_fallback.contains(&Section::General));
        assert!(rows_fallback.iter().any(|r| r.label == "Bahasa"));

        let (rows_en, _) = search_rows_in("language", Language::En);
        assert!(rows_en.iter().any(|r| r.label == "Language"));

        let (_, secs_sound) = search_rows_in("sound", Language::Id);
        assert!(secs_sound.contains(&Section::General));
        assert!(secs_sound.contains(&Section::Widgets));

        let (rows_glass, secs_glass) = search_rows_in("glass", Language::Id);
        assert!(secs_glass.contains(&Section::Notch));
        assert_eq!(rows_glass[0].group, Some("Notch"));
        assert!(rows_glass.iter().any(|r| r.label == "Kaca"));
    }

    #[test]
    fn indonesian_info_rows_wrap_to_multiple_lines() {
        let id = rows_in(Section::Widgets, Language::Id);
        let idx = id
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Info) && r.label.contains("DPAPI"))
            .unwrap();
        assert!(info_line_count(id[idx].label) >= 2);
        assert!(row_height_for(&id[idx].ctl, id[idx].label) > L::INFO_ROW_H);
        let (lay, total) = layout_rows(&id);
        assert!(lay[idx].h > L::INFO_ROW_H);
        assert!(total > lay[idx].y + lay[idx].h);
    }

    #[test]
    fn localized_theme_and_page_labels() {
        let swatch = DOCK_THEMES.iter().find(|s| s.id == "warm_stone").unwrap();
        assert_eq!(swatch.label_in(Language::En), "Warm Stone");
        assert_eq!(swatch.label_in(Language::Id), "Batu Hangat");
        assert_eq!(page_label_in("music", Language::Id), "Musik");
        assert_eq!(page_label_in("todo", Language::Id), "To-do & Kalender");
        assert_eq!(page_label_in("unknown", Language::Id), "Halaman");
    }

    #[test]
    fn seg_width_fits_measured_labels_and_caps_at_max() {
        // Short labels keep the 88 px minimum per segment (capped by the card budget).
        assert_eq!(seg_width_for_labels(2, 40.0), 88.0 * 2.0);
        assert_eq!(seg_width_for_labels(3, 40.0), L::SEG_MAX_W - CARD_PAD_X);
        assert_eq!(seg_width_for_labels(3, 0.0), L::SEG_MAX_W - CARD_PAD_X);
        // Wide labels widen each segment to label + padding ("Original on top").
        let wide = seg_width_for_labels(2, 105.0);
        assert_eq!(wide, (105.0 + SEG_LABEL_PAD) * 2.0);
        assert!(wide > 176.0 && wide <= L::SEG_MAX_W - CARD_PAD_X);
        // Never wider than the card's inner control budget.
        assert_eq!(seg_width_for_labels(2, 400.0), L::SEG_MAX_W - CARD_PAD_X);
        // Degenerate option counts still produce a sane width.
        assert_eq!(seg_width_for_labels(0, 0.0), 88.0);
    }

    #[test]
    fn media_lyrics_seg_hit_testing_uses_measured_widths() {
        let rs = rows(Section::Media);
        let (lay, _) = layout_rows(&rs);
        let display_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Seg("/music/lyricsDisplayMode", _)))
            .unwrap();
        let order_idx = rs
            .iter()
            .position(|r| matches!(r.ctl, Ctl::Seg("/music/lyricsLineOrder", _)))
            .unwrap();
        let n = |i: usize| match rs[i].ctl {
            Ctl::Seg(_, o) | Ctl::Drop(_, o) => o.len(),
            _ => 0,
        };
        // Stand-in for DWrite text measurement: 7 px per character.
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        let sw = |i: usize| match rs[i].ctl {
            Ctl::Seg(_, o) => {
                let max_w = o.iter().map(|(l, _)| measure(l)).fold(0.0_f32, f32::max);
                seg_width_for_labels(o.len(), max_w)
            }
            _ => 0.0,
        };
        let dw = |_i: usize| 190.0;

        let display_rect = control_rect_with_seg_w(
            &rs[display_idx].ctl,
            n(display_idx),
            lay[display_idx],
            Some(sw(display_idx)),
        );
        for (opt, expected) in [(0usize, "original"), (1, "romaji"), (2, "both")] {
            let seg = crate::settings_window::controls::seg_rects(display_rect, 3)[opt];
            assert_eq!(
                hit_test_with_widths(
                    &rs,
                    &lay,
                    &n,
                    &dw,
                    &sw,
                    None,
                    seg.x + seg.w * 0.5,
                    seg.y + seg.h * 0.5,
                    3000.0,
                ),
                Some(Hit::Seg(display_idx, opt)),
                "Lyrics display option {expected}"
            );
        }

        let order_rect = control_rect_with_seg_w(
            &rs[order_idx].ctl,
            n(order_idx),
            lay[order_idx],
            Some(sw(order_idx)),
        );
        let order_labels: Vec<&str> = match &rs[order_idx].ctl {
            Ctl::Seg(_, o) => o.iter().map(|(l, _)| *l).collect(),
            _ => unreachable!(),
        };
        let order_segs = crate::settings_window::controls::seg_rects(order_rect, 2);
        for (opt, seg) in order_segs.iter().enumerate() {
            // The label fits inside its segment with the reserved padding (no clipping).
            let label_w = measure(order_labels[opt]);
            assert!(
                seg.w >= label_w + SEG_LABEL_PAD - 0.01,
                "label {:?} overflows its segment",
                order_labels[opt]
            );
            assert_eq!(
                hit_test_with_widths(
                    &rs,
                    &lay,
                    &n,
                    &dw,
                    &sw,
                    None,
                    seg.x + seg.w * 0.5,
                    seg.y + seg.h * 0.5,
                    3000.0,
                ),
                Some(Hit::Seg(order_idx, opt)),
                "Line order option {opt}"
            );
        }
        // The measured control is wider than the label-agnostic 88 px/segment estimate and stays
        // right-aligned to the card's inner edge.
        assert!(order_rect.w > 176.0);
        assert!((order_rect.right() - card_inner_right()).abs() < 1e-4);
    }
}
