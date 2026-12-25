//! 14 original Neux / macOS Tahoe Glass, Stone, and Solid themes for Neux Dock.

use crate::widgets::AmbientPalette;
use crate::{DockGlassConfig, DockThemePreset, GlassParams};
use neux_glass_wgpu::{glass_mode, GlassExtendedParams};
use serde::{Serialize, Serializer};
use serde_json::Value;

/// High-level visual material category for a Dock theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeCategory {
    Glass,
    Stone,
    Solid,
}

/// Complete optical & swatch definition for one of the 14 built-in Dock themes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockThemePalette {
    pub preset: DockThemePreset,
    pub name: &'static str,
    pub category: ThemeCategory,
    /// Primary translucent glass tint `[r, g, b, a]` in `0.0..=1.0`.
    pub tint: [f32; 4],
    /// Secondary body fill `[r, g, b, a]` used for solid/stone depth and contrast.
    pub body: [f32; 4],
    /// Meniscus & chromatic edge refraction strength (`0.0..=1.0`).
    pub refract: f32,
    /// Optical clarity / sharpness through the glass (`0.0..=1.0`).
    pub clarity: f32,
    /// Prism bevel rim highlight intensity (`0.0..=1.0`).
    pub rim: f32,
    /// Backdrop color saturation boost (`0.0..=1.0`).
    pub vibrancy: f32,
    /// Top glossy lip / specular sheen intensity (`0.0..=1.0`).
    pub sheen: f32,
    /// Default frost / blur radius factor (`0.0..=1.0`).
    pub frost: f32,
    /// Default overall surface opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// True for matte/solid presets where desktop-duplication capture can be suspended to save VRAM.
    pub is_matte: bool,
    /// True for bright/light surfaces where dark foreground glyphs provide better contrast.
    pub is_light: bool,
    /// Settings UI swatch fill color `[r, g, b, a]`.
    pub swatch_rgba: [f32; 4],
    /// Settings UI swatch rim/border color `[r, g, b, a]`.
    pub swatch_rim_rgba: [f32; 4],
}

/// Apple HIG legibility & surface contrast tokens derived from each Dock theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeContrastTokens {
    /// Primary high-contrast text color `[r, g, b, a]`.
    pub text_primary: [f32; 4],
    /// Secondary muted label color `[r, g, b, a]`.
    pub text_secondary: [f32; 4],
    /// Active SF-Symbol glyph tint `[r, g, b, a]`.
    pub icon_primary: [f32; 4],
    /// Inactive / subtle SF-Symbol glyph tint `[r, g, b, a]`.
    pub icon_muted: [f32; 4],
    /// Uniform squircle glass tile fill for system buttons (Launchpad, Spotlight, Control Center).
    pub tile_fill: [f32; 4],
    /// Hovered squircle glass tile fill.
    pub tile_hover: [f32; 4],
    /// Subtle 1px specular border for system glass tiles.
    pub tile_border: [f32; 4],
    /// Crisp vertical/horizontal Dock divider line color.
    pub separator: [f32; 4],
    /// Floating hover tooltip pill background `[r, g, b, a]`.
    pub tooltip_bg: [f32; 4],
    /// Floating hover tooltip pill 1px border `[r, g, b, a]`.
    pub tooltip_border: [f32; 4],
    /// Floating hover tooltip pill text `[r, g, b, a]`.
    pub tooltip_text: [f32; 4],
    /// Running-app indicator dot color `[r, g, b, a]`.
    pub indicator_dot: [f32; 4],
    /// Secondary translucent surface tint for popups & flyouts `[r, g, b, a]`.
    pub popup_surface: [f32; 4],
}

/// Return Apple HIG contrast & legibility tokens for any of the 14 built-in Dock themes.
pub fn contrast_tokens(config: &DockGlassConfig) -> ThemeContrastTokens {
    if config.is_light() {
        ThemeContrastTokens {
            text_primary: [0.09, 0.10, 0.13, 0.96],
            text_secondary: [0.24, 0.27, 0.33, 0.82],
            icon_primary: [0.10, 0.12, 0.16, 0.94],
            icon_muted: [0.26, 0.29, 0.36, 0.72],
            tile_fill: [0.08, 0.10, 0.14, 0.10],
            tile_hover: [0.08, 0.10, 0.14, 0.18],
            tile_border: [0.10, 0.12, 0.16, 0.18],
            separator: [0.12, 0.14, 0.18, 0.22],
            tooltip_bg: [0.97, 0.98, 0.99, 0.94],
            tooltip_border: [0.12, 0.14, 0.18, 0.16],
            tooltip_text: [0.09, 0.10, 0.13, 0.96],
            indicator_dot: [0.14, 0.16, 0.20, 0.86],
            popup_surface: [0.95, 0.96, 0.98, 0.88],
        }
    } else {
        ThemeContrastTokens {
            text_primary: [0.97, 0.98, 1.00, 0.97],
            text_secondary: [0.80, 0.84, 0.90, 0.78],
            icon_primary: [0.97, 0.98, 1.00, 0.95],
            icon_muted: [0.82, 0.86, 0.92, 0.70],
            tile_fill: [1.00, 1.00, 1.00, 0.13],
            tile_hover: [1.00, 1.00, 1.00, 0.22],
            tile_border: [1.00, 1.00, 1.00, 0.24],
            separator: [1.00, 1.00, 1.00, 0.22],
            tooltip_bg: [0.10, 0.12, 0.16, 0.92],
            tooltip_border: [1.00, 1.00, 1.00, 0.20],
            tooltip_text: [0.98, 0.99, 1.00, 0.98],
            indicator_dot: [0.96, 0.98, 1.00, 0.92],
            popup_surface: [0.11, 0.13, 0.18, 0.84],
        }
    }
}

/// Ordered list of all 14 built-in Neux Dock themes (7 Glass, 3 Stone, 4 Solid).
pub const ALL_THEMES: [DockThemePreset; 14] = [
    // Glass (7)
    DockThemePreset::LiquidGlass,
    DockThemePreset::TahoeClear,
    DockThemePreset::TahoeFrosted,
    DockThemePreset::ObsidianGlass,
    DockThemePreset::AuroraGlass,
    DockThemePreset::SakuraGlass,
    DockThemePreset::OceanGlass,
    // Stone (3)
    DockThemePreset::WarmStone,
    DockThemePreset::SlateStone,
    DockThemePreset::Sandstone,
    // Solid (4)
    DockThemePreset::GraphiteSolid,
    DockThemePreset::MidnightSolid,
    DockThemePreset::SnowSolid,
    DockThemePreset::NordSolid,
];

/// Canonical snake_case id for a built-in Dock theme preset.
/// Matches `DOCK_THEMES` in Settings and the serde representation in `settings.json`.
pub const fn preset_id(preset: DockThemePreset) -> &'static str {
    match preset {
        DockThemePreset::LiquidGlass => "liquid_glass",
        DockThemePreset::TahoeClear => "tahoe_clear",
        DockThemePreset::TahoeFrosted => "tahoe_frosted",
        DockThemePreset::ObsidianGlass => "obsidian_glass",
        DockThemePreset::AuroraGlass => "aurora_glass",
        DockThemePreset::SakuraGlass => "sakura_glass",
        DockThemePreset::OceanGlass => "ocean_glass",
        DockThemePreset::WarmStone => "warm_stone",
        DockThemePreset::SlateStone => "slate_stone",
        DockThemePreset::Sandstone => "sandstone",
        DockThemePreset::GraphiteSolid => "graphite_solid",
        DockThemePreset::MidnightSolid => "midnight_solid",
        DockThemePreset::SnowSolid => "snow_solid",
        DockThemePreset::NordSolid => "nord_solid",
    }
}

/// Resolve a canonical theme preset id to its built-in preset.
pub fn preset_from_id(id: &str) -> Option<DockThemePreset> {
    ALL_THEMES.iter().copied().find(|p| preset_id(*p) == id)
}

/// Return the optical palette for any of the 14 built-in Dock theme presets.
pub const fn palette_for(preset: DockThemePreset) -> DockThemePalette {
    match preset {
        // --- Glass (7) ---
        DockThemePreset::LiquidGlass => DockThemePalette {
            preset,
            name: "Liquid Glass",
            category: ThemeCategory::Glass,
            tint: [0.07, 0.07, 0.08, 0.24],
            body: [0.07, 0.07, 0.08, 0.24],
            refract: 0.80,
            clarity: 0.60,
            rim: 0.90,
            vibrancy: 0.70,
            sheen: 0.50,
            frost: 0.50,
            opacity: 1.0,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.40, 0.56, 0.78, 0.62],
            swatch_rim_rgba: [0.96, 0.98, 1.00, 0.95],
        },
        DockThemePreset::TahoeClear => DockThemePalette {
            preset,
            name: "Tahoe Clear",
            category: ThemeCategory::Glass,
            tint: [0.04, 0.05, 0.08, 0.52],
            body: [0.04, 0.05, 0.08, 0.52],
            refract: 0.48,
            clarity: 0.84,
            rim: 0.38,
            vibrancy: 0.62,
            sheen: 0.30,
            frost: 0.50,
            opacity: 0.92,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.14, 0.17, 0.24, 0.78],
            swatch_rim_rgba: [0.68, 0.74, 0.86, 0.85],
        },
        DockThemePreset::TahoeFrosted => DockThemePalette {
            preset,
            name: "Tahoe Frosted",
            category: ThemeCategory::Glass,
            tint: [0.89, 0.93, 0.98, 0.30],
            body: [0.14, 0.16, 0.21, 0.44],
            refract: 0.40,
            clarity: 0.64,
            rim: 0.66,
            vibrancy: 0.60,
            sheen: 0.62,
            frost: 0.78,
            opacity: 0.90,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.80, 0.84, 0.90, 0.78],
            swatch_rim_rgba: [0.95, 0.97, 1.00, 0.88],
        },
        DockThemePreset::ObsidianGlass => DockThemePalette {
            preset,
            name: "Obsidian Glass",
            category: ThemeCategory::Glass,
            tint: [0.04, 0.05, 0.08, 0.52],
            body: [0.03, 0.04, 0.06, 0.60],
            refract: 0.44,
            clarity: 0.80,
            rim: 0.38,
            vibrancy: 0.54,
            sheen: 0.30,
            frost: 0.58,
            opacity: 0.94,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.08, 0.09, 0.13, 0.90],
            swatch_rim_rgba: [0.46, 0.50, 0.62, 0.76],
        },
        DockThemePreset::AuroraGlass => DockThemePalette {
            preset,
            name: "Aurora Glass",
            category: ThemeCategory::Glass,
            tint: [0.16, 0.44, 0.48, 0.34],
            body: [0.09, 0.18, 0.24, 0.42],
            refract: 0.58,
            clarity: 0.76,
            rim: 0.72,
            vibrancy: 0.82,
            sheen: 0.68,
            frost: 0.58,
            opacity: 0.86,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.20, 0.62, 0.64, 0.74],
            swatch_rim_rgba: [0.55, 0.96, 0.88, 0.90],
        },
        DockThemePreset::SakuraGlass => DockThemePalette {
            preset,
            name: "Sakura Glass",
            category: ThemeCategory::Glass,
            tint: [0.94, 0.68, 0.78, 0.30],
            body: [0.24, 0.14, 0.19, 0.36],
            refract: 0.50,
            clarity: 0.74,
            rim: 0.66,
            vibrancy: 0.76,
            sheen: 0.66,
            frost: 0.60,
            opacity: 0.86,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.92, 0.64, 0.76, 0.76],
            swatch_rim_rgba: [1.00, 0.86, 0.92, 0.92],
        },
        DockThemePreset::OceanGlass => DockThemePalette {
            preset,
            name: "Ocean Glass",
            category: ThemeCategory::Glass,
            tint: [0.14, 0.38, 0.68, 0.34],
            body: [0.07, 0.15, 0.28, 0.44],
            refract: 0.56,
            clarity: 0.78,
            rim: 0.70,
            vibrancy: 0.80,
            sheen: 0.70,
            frost: 0.56,
            opacity: 0.87,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.18, 0.48, 0.80, 0.78],
            swatch_rim_rgba: [0.58, 0.84, 1.00, 0.92],
        },

        // --- Stone (3) ---
        DockThemePreset::WarmStone => DockThemePalette {
            preset,
            name: "Warm Stone",
            category: ThemeCategory::Stone,
            tint: [0.34, 0.31, 0.28, 0.62],
            body: [0.22, 0.20, 0.18, 0.74],
            refract: 0.18,
            clarity: 0.44,
            rim: 0.36,
            vibrancy: 0.32,
            sheen: 0.28,
            frost: 0.84,
            opacity: 0.92,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.42, 0.38, 0.34, 0.92],
            swatch_rim_rgba: [0.68, 0.62, 0.56, 0.78],
        },
        DockThemePreset::SlateStone => DockThemePalette {
            preset,
            name: "Slate Stone",
            category: ThemeCategory::Stone,
            tint: [0.22, 0.26, 0.32, 0.66],
            body: [0.14, 0.17, 0.22, 0.76],
            refract: 0.20,
            clarity: 0.48,
            rim: 0.40,
            vibrancy: 0.36,
            sheen: 0.30,
            frost: 0.82,
            opacity: 0.92,
            is_matte: false,
            is_light: false,
            swatch_rgba: [0.28, 0.33, 0.41, 0.94],
            swatch_rim_rgba: [0.54, 0.62, 0.72, 0.80],
        },
        DockThemePreset::Sandstone => DockThemePalette {
            preset,
            name: "Sandstone",
            category: ThemeCategory::Stone,
            tint: [0.84, 0.78, 0.69, 0.68],
            body: [0.76, 0.70, 0.60, 0.78],
            refract: 0.16,
            clarity: 0.46,
            rim: 0.42,
            vibrancy: 0.30,
            sheen: 0.34,
            frost: 0.80,
            opacity: 0.93,
            is_matte: false,
            is_light: true,
            swatch_rgba: [0.84, 0.77, 0.66, 0.94],
            swatch_rim_rgba: [0.96, 0.91, 0.83, 0.88],
        },

        // --- Solid (4) ---
        DockThemePreset::GraphiteSolid => DockThemePalette {
            preset,
            name: "Graphite Solid",
            category: ThemeCategory::Solid,
            tint: [0.16, 0.17, 0.19, 0.96],
            body: [0.13, 0.14, 0.16, 0.98],
            refract: 0.0,
            clarity: 0.0,
            rim: 0.34,
            vibrancy: 0.0,
            sheen: 0.22,
            frost: 0.0,
            opacity: 0.98,
            is_matte: true,
            is_light: false,
            swatch_rgba: [0.18, 0.19, 0.22, 1.0],
            swatch_rim_rgba: [0.42, 0.44, 0.48, 0.82],
        },
        DockThemePreset::MidnightSolid => DockThemePalette {
            preset,
            name: "Midnight Solid",
            category: ThemeCategory::Solid,
            tint: [0.06, 0.08, 0.14, 0.97],
            body: [0.04, 0.06, 0.11, 0.99],
            refract: 0.0,
            clarity: 0.0,
            rim: 0.38,
            vibrancy: 0.0,
            sheen: 0.26,
            frost: 0.0,
            opacity: 0.99,
            is_matte: true,
            is_light: false,
            swatch_rgba: [0.07, 0.10, 0.18, 1.0],
            swatch_rim_rgba: [0.30, 0.40, 0.62, 0.85],
        },
        DockThemePreset::SnowSolid => DockThemePalette {
            preset,
            name: "Snow Solid",
            category: ThemeCategory::Solid,
            tint: [0.95, 0.96, 0.98, 0.96],
            body: [0.92, 0.94, 0.96, 0.98],
            refract: 0.0,
            clarity: 0.0,
            rim: 0.32,
            vibrancy: 0.0,
            sheen: 0.30,
            frost: 0.0,
            opacity: 0.98,
            is_matte: true,
            is_light: true,
            swatch_rgba: [0.94, 0.95, 0.97, 1.0],
            swatch_rim_rgba: [0.74, 0.78, 0.84, 0.90],
        },
        DockThemePreset::NordSolid => DockThemePalette {
            preset,
            name: "Nord Solid",
            category: ThemeCategory::Solid,
            tint: [0.18, 0.20, 0.25, 0.97],
            body: [0.15, 0.18, 0.23, 0.99],
            refract: 0.0,
            clarity: 0.0,
            rim: 0.42,
            vibrancy: 0.0,
            sheen: 0.24,
            frost: 0.0,
            opacity: 0.98,
            is_matte: true,
            is_light: false,
            swatch_rgba: [0.23, 0.26, 0.32, 1.0],
            swatch_rim_rgba: [0.53, 0.75, 0.82, 0.88],
        },
    }
}

/// Return all 14 built-in Dock theme palettes in Settings swatch order.
pub fn all_palettes() -> Vec<DockThemePalette> {
    ALL_THEMES.iter().copied().map(palette_for).collect()
}

/// Normalize a `#RRGGBB` hex color to uppercase. Returns `None` for any other shape.
pub fn normalize_hex_rgb(hex: &str) -> Option<String> {
    let digits = hex.trim().strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", digits.to_ascii_uppercase()))
}

/// Parse `#RRGGBB` or `#RRGGBBAA` hex color strings into normalized `[r, g, b, a]`.
/// Falls back to macOS sky accent `#5AC8FA` on invalid input.
pub fn parse_hex_rgba(hex: &str, default_alpha: f32) -> [f32; 4] {
    let trimmed = hex.trim().trim_start_matches('#');
    let parse_byte = |slice: &str| u8::from_str_radix(slice, 16).ok();

    if trimmed.is_ascii() {
        if trimmed.len() == 6 {
            if let (Some(r), Some(g), Some(b)) = (
                parse_byte(&trimmed[0..2]),
                parse_byte(&trimmed[2..4]),
                parse_byte(&trimmed[4..6]),
            ) {
                return [
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    default_alpha.clamp(0.0, 1.0),
                ];
            }
        } else if trimmed.len() == 8 {
            if let (Some(r), Some(g), Some(b), Some(a)) = (
                parse_byte(&trimmed[0..2]),
                parse_byte(&trimmed[2..4]),
                parse_byte(&trimmed[4..6]),
                parse_byte(&trimmed[6..8]),
            ) {
                return [
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    a as f32 / 255.0,
                ];
            }
        }
    }

    [0.353, 0.784, 0.980, default_alpha.clamp(0.0, 1.0)]
}

/// Portable Dock theme file format identifier.
pub const THEME_FILE_FORMAT: &str = "neux-theme";
/// Current portable Dock theme file version.
pub const THEME_FILE_VERSION: u32 = 1;
/// Fallback accent color used when exporting a config with an invalid accent hex.
pub const DEFAULT_ACCENT_HEX: &str = "#5AC8FA";

/// Portable, optics-only Dock theme payload (`neux-theme.json`).
///
/// Contains only the visual Dock glass fields; custom icons, pinned apps, widget order and
/// other settings are intentionally excluded.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeFile {
    pub name: Option<String>,
    pub theme: DockThemePreset,
    pub frost: f32,
    pub refraction: f32,
    pub clarity: f32,
    pub rim_intensity: f32,
    pub vibrancy: f32,
    pub opacity: f32,
    pub accent_hex: String,
}

#[derive(Serialize)]
struct ThemeFileWire<'a> {
    format: &'static str,
    version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    theme: DockThemePreset,
    frost: f32,
    refraction: f32,
    clarity: f32,
    rim_intensity: f32,
    vibrancy: f32,
    opacity: f32,
    accent_hex: &'a str,
}

fn clamp_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl Serialize for ThemeFile {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let accent = normalize_hex_rgb(&self.accent_hex).ok_or_else(|| {
            <S::Error as serde::ser::Error>::custom(format!(
                "invalid accent_hex `{}` (expected #RRGGBB)",
                self.accent_hex
            ))
        })?;
        let name = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        ThemeFileWire {
            format: THEME_FILE_FORMAT,
            version: THEME_FILE_VERSION,
            name,
            theme: self.theme,
            frost: clamp_unit(self.frost),
            refraction: clamp_unit(self.refraction),
            clarity: clamp_unit(self.clarity),
            rim_intensity: clamp_unit(self.rim_intensity),
            vibrancy: clamp_unit(self.vibrancy),
            opacity: clamp_unit(self.opacity),
            accent_hex: &accent,
        }
        .serialize(serializer)
    }
}

impl ThemeFile {
    /// Build a portable theme from the active Dock glass config.
    pub fn from_glass(config: &DockGlassConfig, name: Option<&str>) -> Self {
        Self {
            name: name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            theme: config.theme,
            frost: clamp_unit(config.frost),
            refraction: clamp_unit(config.refraction),
            clarity: clamp_unit(config.clarity),
            rim_intensity: clamp_unit(config.rim_intensity),
            vibrancy: clamp_unit(config.vibrancy),
            opacity: clamp_unit(config.opacity),
            accent_hex: normalize_hex_rgb(&config.accent_hex)
                .unwrap_or_else(|| DEFAULT_ACCENT_HEX.to_string()),
        }
    }

    /// Serialize this theme as pretty-printed `neux-theme` JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("serialize theme failed: {e}"))
    }

    /// Parse and validate a `neux-theme` JSON document.
    ///
    /// Numeric optics are clamped to `0.0..=1.0`, `accent_hex` is normalized to uppercase
    /// `#RRGGBB`, and unknown presets/formats/versions are rejected with a clear error.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let value: Value =
            serde_json::from_str(raw).map_err(|e| format!("invalid theme JSON: {e}"))?;
        let obj = value
            .as_object()
            .ok_or_else(|| "theme JSON root must be an object".to_string())?;

        let format = obj
            .get("format")
            .ok_or_else(|| "missing field `format`".to_string())?
            .as_str()
            .ok_or_else(|| "`format` must be a string".to_string())?;
        if format != THEME_FILE_FORMAT {
            return Err(format!(
                "unsupported theme format `{format}` (expected `{THEME_FILE_FORMAT}`)"
            ));
        }

        let version = obj
            .get("version")
            .ok_or_else(|| "missing field `version`".to_string())?
            .as_u64()
            .ok_or_else(|| "`version` must be a positive integer".to_string())?;
        if version != THEME_FILE_VERSION as u64 {
            return Err(format!(
                "unsupported theme version {version} (supported: {THEME_FILE_VERSION})"
            ));
        }

        let name = match obj.get("name") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            }
            Some(_) => return Err("`name` must be a string".to_string()),
        };

        let theme_id = obj
            .get("theme")
            .ok_or_else(|| "missing field `theme`".to_string())?
            .as_str()
            .ok_or_else(|| "`theme` must be a string".to_string())?;
        let theme = preset_from_id(theme_id).ok_or_else(|| {
            let known = ALL_THEMES
                .iter()
                .map(|p| preset_id(*p))
                .collect::<Vec<_>>()
                .join(", ");
            format!("unknown theme preset `{theme_id}` (expected one of: {known})")
        })?;

        let frost = parse_unit_field(obj, "frost")?;
        let refraction = parse_unit_field(obj, "refraction")?;
        let clarity = parse_unit_field(obj, "clarity")?;
        let rim_intensity = parse_unit_field(obj, "rim_intensity")?;
        let vibrancy = parse_unit_field(obj, "vibrancy")?;
        let opacity = parse_unit_field(obj, "opacity")?;

        let accent_raw = obj
            .get("accent_hex")
            .ok_or_else(|| "missing field `accent_hex`".to_string())?
            .as_str()
            .ok_or_else(|| "`accent_hex` must be a string".to_string())?;
        let accent_hex = normalize_hex_rgb(accent_raw)
            .ok_or_else(|| format!("invalid accent_hex `{accent_raw}` (expected #RRGGBB)"))?;

        Ok(Self {
            name,
            theme,
            frost,
            refraction,
            clarity,
            rim_intensity,
            vibrancy,
            opacity,
            accent_hex,
        })
    }

    /// Apply only the optical fields to a Dock glass config, preserving custom icons.
    pub fn apply_to_glass(&self, glass: &mut DockGlassConfig) {
        glass.theme = self.theme;
        glass.frost = self.frost;
        glass.refraction = self.refraction;
        glass.clarity = self.clarity;
        glass.rim_intensity = self.rim_intensity;
        glass.vibrancy = self.vibrancy;
        glass.opacity = self.opacity;
        glass.accent_hex = self.accent_hex.clone();
    }
}

fn parse_unit_field(obj: &serde_json::Map<String, Value>, field: &str) -> Result<f32, String> {
    let value = obj
        .get(field)
        .ok_or_else(|| format!("missing field `{field}`"))?;
    let num = value
        .as_f64()
        .ok_or_else(|| format!("`{field}` must be a number"))?;
    if !num.is_finite() {
        return Err(format!("`{field}` must be a finite number"));
    }
    Ok(num.clamp(0.0, 1.0) as f32)
}

/// Serialize the active Dock glass optics as a portable `neux-theme` JSON document.
pub fn serialize_theme_file(config: &DockGlassConfig, name: Option<&str>) -> Result<String, String> {
    ThemeFile::from_glass(config, name).to_json()
}

/// Parse and validate a portable `neux-theme` JSON document.
pub fn parse_theme_file(raw: &str) -> Result<ThemeFile, String> {
    ThemeFile::parse(raw)
}

/// Combine a user's `DockGlassConfig` sliders with the selected `DockThemePalette`
/// to produce a ready-to-upload `GlassParams` uniform payload.
pub fn build_glass_params(
    config: &DockGlassConfig,
    resolution: [f32; 2],
    rect_origin: [f32; 2],
    rect_size: [f32; 2],
    corner_radius: f32,
) -> GlassParams {
    let palette = palette_for(config.theme);
    let accent_rgba = parse_hex_rgba(&config.accent_hex, 0.88);

    // For matte themes, suppress frost & refraction so the shader runs in fast solid matte mode.
    let (frost, refraction, clarity, vibrancy) = if palette.is_matte {
        (0.0, 0.0, 0.0, 0.0)
    } else {
        (
            (palette.frost * 0.5 + config.frost.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0),
            (palette.refract * 0.5 + config.refraction.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0),
            (palette.clarity * 0.5 + config.clarity.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0),
            (palette.vibrancy * 0.5 + config.vibrancy.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0),
        )
    };

    let rim_intensity = (palette.rim * 0.5 + config.rim_intensity.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0);
    let opacity = (palette.opacity * 0.4 + config.opacity.clamp(0.15, 1.0) * 0.6).clamp(0.15, 1.0);

    // Blend tint with body for higher-density themes.
    let body_weight = if palette.is_matte { 0.85 } else { 0.25 };
    let tint_rgba = [
        palette.tint[0] * (1.0 - body_weight) + palette.body[0] * body_weight,
        palette.tint[1] * (1.0 - body_weight) + palette.body[1] * body_weight,
        palette.tint[2] * (1.0 - body_weight) + palette.body[2] * body_weight,
        (palette.tint[3] * (1.0 - body_weight) + palette.body[3] * body_weight).clamp(0.0, 1.0),
    ];

    // Lens glass draws the desktop itself: raw desktop showing through would double every bend.
    // It has no color of its own, only a breath of white.
    let (tint_rgba, opacity) = if palette.preset.is_lens() {
        ([1.0, 1.0, 1.0, if config.over_light { 0.26 } else { 0.10 } * opacity], 1.0)
    } else {
        (tint_rgba, opacity)
    };

    GlassParams {
        resolution,
        rect_origin,
        rect_size,
        corner_radius,
        frost,
        refraction,
        clarity,
        rim_intensity,
        vibrancy,
        opacity,
        time: 0.0,
        audio_level: 0.0,
        shadow_strength: if config.is_light() { 0.30 } else { 0.48 },
        tint_rgba,
        accent_rgba,
        cursor_pos: [-1000.0, -1000.0],
        _pad: [0.0, 0.0],
    }
}

/// The Dock's material for a large text-bearing panel such as the Alt+Tab grid.
///
/// The Dock lets part of the raw desktop show through its glass. Behind a panel full of window
/// titles that would be unreadable, so the panel is opaque over a fully frosted backdrop and the
/// Dock's opacity is folded into the tint instead, which lands on the same tone.
pub fn build_panel_glass_params(
    config: &DockGlassConfig,
    resolution: [f32; 2],
    rect_origin: [f32; 2],
    rect_size: [f32; 2],
    corner_radius: f32,
) -> GlassParams {
    let mut p = build_glass_params(config, resolution, rect_origin, rect_size, corner_radius);
    if !palette_for(config.theme).is_matte {
        p.tint_rgba[3] *= p.opacity;
        p.vibrancy *= p.opacity;
        p.opacity = 1.0;
        // The lens stays see-through; its luma limits already keep labels readable.
        p.frost = if config.theme.is_lens() { 0.86 } else { 1.0 };
        p.clarity = 0.0;
    }
    p
}

/// Height of the lens theme's curved edge in logical pixels.
const LENS_BAND: f32 = 20.0;
/// Under white ink: the brightest backdrop luma the lens lets through, behind icons and behind
/// popup text. Only parts of the desktop brighter than this are touched.
const LENS_BAR_LUMA: f32 = 0.62;
const LENS_PANEL_LUMA: f32 = 0.45;
/// Under dark ink: the darkest luma, likewise.
const LENS_BAR_FLOOR: f32 = 0.42;
const LENS_PANEL_FLOOR: f32 = 0.60;
/// Mean backdrop luma where the ink flips, and how far past it a live surface must go.
const INK_FLIP_LUMA: f32 = 0.44;
const INK_FLIP_MARGIN: f32 = 0.05;

/// Whether glass over the `[x, y, w, h]` part (each 0..1) of a BGRA backdrop should carry dark
/// ink. `current` is the ink now in use, which is kept while the backdrop is near the flip point.
pub fn backdrop_is_light(
    bgra: &[u8],
    width: u32,
    height: u32,
    [x, y, w, h]: [f32; 4],
    current: Option<bool>,
) -> bool {
    let (wf, hf) = (width as f32, height as f32);
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return current.unwrap_or(false);
    }
    // A sparse grid is enough for a mean and costs nothing per frame.
    const GRID: usize = 24;
    let mut sum = 0.0;
    for i in 0..GRID * GRID {
        let at = |k: usize, start: f32, len: f32, size: f32| {
            ((start + len * (k as f32 + 0.5) / GRID as f32) * size).clamp(0.0, size - 1.0) as usize
        };
        let p = (at(i / GRID, y, h, hf) * width as usize + at(i % GRID, x, w, wf)) * 4;
        sum += 0.0722 * bgra[p] as f32 + 0.7152 * bgra[p + 1] as f32 + 0.2126 * bgra[p + 2] as f32;
    }
    let mean = sum / (GRID * GRID) as f32 / 255.0;
    let flip = match current {
        Some(true) => INK_FLIP_LUMA - INK_FLIP_MARGIN,
        Some(false) => INK_FLIP_LUMA + INK_FLIP_MARGIN,
        None => INK_FLIP_LUMA,
    };
    mean > flip
}

/// Shader mode and per-theme optics of a Dock surface. `scale` is the monitor scale and
/// `carries_text` marks panels whose labels must stay readable over a white window.
pub fn glass_extra(config: &DockGlassConfig, scale: f32, carries_text: bool) -> GlassExtendedParams {
    let palette = palette_for(config.theme);
    let mut extra = GlassExtendedParams {
        mode: if palette.is_matte {
            glass_mode::SOLID_MATTE
        } else {
            glass_mode::LIQUID
        },
        sheen_strength: palette.sheen,
        ..GlassExtendedParams::default()
    };
    if config.theme.is_lens() {
        extra.mode = glass_mode::LENS;
        extra.refraction_band = LENS_BAND * scale;
        extra.prism_strength = 0.30;
        extra.inner_line_strength = match (config.over_light, carries_text) {
            (false, false) => LENS_BAR_LUMA,
            (false, true) => LENS_PANEL_LUMA,
            (true, false) => -LENS_BAR_FLOOR,
            (true, true) => -LENS_PANEL_FLOOR,
        };
    }
    extra
}

/// Base color of every popup surface for a theme.
pub fn popup_surface_rgb(config: &DockGlassConfig) -> [f32; 4] {
    let p = palette_for(config.theme);
    if config.theme.is_lens() && config.over_light {
        [0.95, 0.96, 0.97, 1.0]
    } else if p.is_light {
        p.tint
    } else {
        p.body
    }
}

/// How far a still backdrop is shrunk before it is frosted. The lens needs the detail; for the
/// other glass themes the shrink is part of the blur.
pub const fn backdrop_shrink(preset: DockThemePreset) -> i32 {
    if preset.is_lens() { 2 } else { 4 }
}

/// Whether popups of this theme are frosted glass over a captured backdrop. Solid themes have no
/// glass, and dark ink on the light ones is only readable on a near-opaque surface.
pub const fn popup_uses_backdrop(preset: DockThemePreset) -> bool {
    let p = palette_for(preset);
    !p.is_matte && !p.is_light
}

/// How much of the theme's surface color covers the frosted backdrop. High enough that muted
/// text stays readable over a white window.
const POPUP_TINT: f32 = 0.66;
/// Surface opacity of popups drawn without a backdrop.
const POPUP_MATTE_OPACITY: f32 = 0.95;

/// The one material of every Dock popup: the Dock's rim, sheen and frosted glass, over the
/// theme's deeper surface color because popups carry small text.
///
/// `frosted` says that a backdrop was uploaded; without one the panel is matte.
#[allow(clippy::too_many_arguments)]
pub fn popup_material(
    config: &DockGlassConfig,
    resolution: [f32; 2],
    rect_origin: [f32; 2],
    rect_size: [f32; 2],
    corner_radius: f32,
    scale: f32,
    frosted: bool,
    ambient: Option<AmbientPalette>,
) -> (GlassParams, GlassExtendedParams) {
    let mut p =
        build_panel_glass_params(config, resolution, rect_origin, rect_size, corner_radius);
    let surface = popup_surface_rgb(config);
    let frosted = frosted && popup_uses_backdrop(config.theme);
    let mut extra = glass_extra(config, scale, true);
    if !(frosted && config.theme.is_lens()) {
        p.tint_rgba = [surface[0], surface[1], surface[2], POPUP_TINT];
    }
    p.opacity = if frosted { 1.0 } else { POPUP_MATTE_OPACITY };
    if !frosted {
        extra.mode = glass_mode::SOLID_MATTE;
    }
    // The lens stays clear: album colors would cloud it.
    if let Some(pal) = ambient.filter(|_| !config.theme.is_lens()) {
        extra.ambient_strength = 0.24;
        extra.ambient_stop0 = pal.primary;
        extra.ambient_stop1 = pal.secondary;
        extra.ambient_stop2 = pal.accent;
    }
    (p, extra)
}

/// Turn a popup's material into one that covers the whole screen: no edge to catch the light,
/// bend the desktop or cast a shadow.
pub fn make_full_screen(
    p: &mut GlassParams,
    extra: &mut GlassExtendedParams,
    origin: [f32; 2],
    size: [f32; 2],
) {
    p.rect_origin = origin;
    p.rect_size = size;
    p.corner_radius = 0.0;
    p.rim_intensity = 0.0;
    p.refraction = 0.0;
    p.shadow_strength = 0.0;
    p.frost = 1.0;
    extra.refraction_band = 0.0;
    extra.prism_strength = 0.0;
    extra.sheen_strength = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_14_themes_are_unique_and_normalized() {
        let palettes = all_palettes();
        assert_eq!(palettes.len(), 14);

        let mut names = HashSet::new();
        let mut glass_count = 0;
        let mut stone_count = 0;
        let mut solid_count = 0;

        for p in &palettes {
            assert!(names.insert(p.name), "duplicate theme name: {}", p.name);
            for c in p.tint.iter().chain(p.body.iter()).chain(p.swatch_rgba.iter()).chain(p.swatch_rim_rgba.iter()) {
                assert!((0.0..=1.0).contains(c), "color out of range in {}", p.name);
            }
            for v in [p.refract, p.clarity, p.rim, p.vibrancy, p.sheen, p.frost, p.opacity] {
                assert!((0.0..=1.0).contains(&v), "scalar out of range in {}", p.name);
            }
            match p.category {
                ThemeCategory::Glass => {
                    assert!(!p.is_matte);
                    glass_count += 1;
                }
                ThemeCategory::Stone => {
                    assert!(!p.is_matte);
                    stone_count += 1;
                }
                ThemeCategory::Solid => {
                    assert!(p.is_matte);
                    assert_eq!(p.refract, 0.0);
                    assert_eq!(p.frost, 0.0);
                    solid_count += 1;
                }
            }
        }

        assert_eq!(glass_count, 7);
        assert_eq!(stone_count, 3);
        assert_eq!(solid_count, 4);
    }

    #[test]
    fn hex_parser_handles_rgb_rgba_and_fallback() {
        let c6 = parse_hex_rgba("#FF8000", 0.75);
        assert!((c6[0] - 1.0).abs() < 0.01);
        assert!((c6[1] - 0.502).abs() < 0.01);
        assert!(c6[2].abs() < 0.01);
        assert!((c6[3] - 0.75).abs() < 0.001);

        let c8 = parse_hex_rgba("00FF0080", 1.0);
        assert!(c8[0].abs() < 0.01);
        assert!((c8[1] - 1.0).abs() < 0.01);
        assert!((c8[3] - 0.502).abs() < 0.01);

        let fallback = parse_hex_rgba("not-a-hex", 0.9);
        assert!((fallback[3] - 0.9).abs() < 0.001);
        assert!(fallback[2] > 0.9);

        // Non-ASCII strings whose UTF-8 byte length is 6 or 8 must fall back, not panic.
        let non_ascii6 = parse_hex_rgba("€€", 0.5);
        assert!((non_ascii6[3] - 0.5).abs() < 0.001);
        assert!(non_ascii6[2] > 0.9);
        let non_ascii8 = parse_hex_rgba("€€ab", 0.5);
        assert!((non_ascii8[3] - 0.5).abs() < 0.001);
        assert!(non_ascii8[2] > 0.9);
    }

    #[test]
    fn build_glass_params_zeroes_blur_on_solid_themes() {
        let mut cfg = DockGlassConfig::default();
        cfg.theme = DockThemePreset::GraphiteSolid;
        cfg.frost = 0.9;
        cfg.refraction = 0.8;

        let params = build_glass_params(&cfg, [1920.0, 120.0], [400.0, 20.0], [1120.0, 64.0], 22.0);
        assert_eq!(params.frost, 0.0);
        assert_eq!(params.refraction, 0.0);
        assert_eq!(params.clarity, 0.0);
        assert!(params.opacity > 0.85);
    }

    #[test]
    fn panel_glass_matches_dock_tone_on_every_theme() {
        use neux_glass_wgpu::{GlassRenderer, GpuContext, SnapshotOptions, UiRenderer};
        let Ok(gpu) = GpuContext::new() else {
            return;
        };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut glass = GlassRenderer::new(&gpu, format);
        let mut ui = UiRenderer::new(&gpu, format);
        // Desktop color [r, g, b] behind both surfaces.
        for desktop in [[24u8, 30, 44], [70, 96, 120]] {
            let [r, g, b] = desktop;
            glass.upload_backdrop_bgra(&gpu, 64, 64, &[b, g, r, 255].repeat(64 * 64));
            for theme in ALL_THEMES {
                let palette = palette_for(theme);
                let cfg = DockGlassConfig {
                    theme,
                    opacity: 0.2,
                    ..DockGlassConfig::default()
                };
                let extra = glass_extra(&cfg, 1.0, false);
                let geo = ([256.0, 256.0], [28.0, 28.0], [200.0, 200.0], 22.0);
                let mut center = |params: GlassParams| {
                    let px = gpu
                        .render_frame_to_rgba(
                            256,
                            256,
                            &mut glass,
                            &params,
                            &extra,
                            &mut ui,
                            &[],
                            SnapshotOptions::over_color([r, g, b, 255]),
                        )
                        .expect("offscreen render");
                    let i = (128 * 256 + 128) * 4;
                    [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
                };
                let dock = center(build_glass_params(&cfg, geo.0, geo.1, geo.2, geo.3));
                let panel = center(build_panel_glass_params(&cfg, geo.0, geo.1, geo.2, geo.3));
                for ch in 0..3 {
                    assert!(
                        (dock[ch] - panel[ch]).abs() <= 10,
                        "{}: dock {dock:?} vs panel {panel:?} over {desktop:?}",
                        palette.name
                    );
                }
            }
        }
    }

    /// The lens edge must show a different part of the desktop than the one right behind it,
    /// while the flat middle shows what is there.
    #[test]
    fn lens_theme_bends_the_backdrop_only_at_its_edge() {
        use neux_glass_wgpu::{GlassRenderer, GpuContext, SnapshotOptions, UiRenderer};
        let Ok(gpu) = GpuContext::new() else {
            return;
        };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut glass = GlassRenderer::new(&gpu, format);
        let mut ui = UiRenderer::new(&gpu, format);
        // Blue ramps up from left to right.
        let ramp: Vec<u8> = (0..256 * 256).flat_map(|i| [(i % 256) as u8, 40, 40, 255]).collect();
        glass.upload_backdrop_bgra(&gpu, 256, 256, &ramp);
        let cfg = DockGlassConfig { theme: DockThemePreset::LiquidGlass, ..DockGlassConfig::default() };
        let mut params =
            build_panel_glass_params(&cfg, [256.0, 256.0], [28.0, 28.0], [200.0, 200.0], 22.0);
        let extra = glass_extra(&cfg, 1.0, false);
        let mut blue_at = |refraction: f32| {
            params.refraction = refraction;
            let px = gpu
                .render_frame_to_rgba(
                    256, 256, &mut glass, &params, &extra, &mut ui, &[],
                    SnapshotOptions::over_color([0, 0, 0, 255]),
                )
                .expect("offscreen render");
            [32, 128].map(|x| px[(128 * 256 + x) * 4 + 2] as i32)
        };
        let (flat, bent) = (blue_at(0.0), blue_at(0.8));
        assert!(bent[0] > flat[0] + 8, "edge samples further in: {flat:?} -> {bent:?}");
        assert!((bent[1] - flat[1]).abs() <= 1, "center is undistorted: {flat:?} -> {bent:?}");
    }

    #[test]
    fn ink_follows_the_backdrop_and_holds_near_the_flip_point() {
        let flat = |v: u8| vec![v; 32 * 32 * 4];
        let all = [0.0, 0.0, 1.0, 1.0];
        assert!(!backdrop_is_light(&flat(30), 32, 32, all, Some(true)));
        assert!(backdrop_is_light(&flat(220), 32, 32, all, Some(false)));
        // 0.45 is between the two thresholds: whatever is in use stays.
        for held in [true, false] {
            assert_eq!(backdrop_is_light(&flat(115), 32, 32, all, Some(held)), held);
        }
        // Only the covered part counts.
        let mut split = flat(0);
        split[32 * 16 * 4..].fill(255);
        assert!(!backdrop_is_light(&split, 32, 32, [0.0, 0.0, 1.0, 0.5], None));
        assert!(backdrop_is_light(&split, 32, 32, [0.0, 0.5, 1.0, 0.5], None));
        assert!(backdrop_is_light(&[], 0, 0, all, Some(true)));
    }

    #[test]
    fn popup_text_is_readable_on_every_theme_and_desktop() {
        use crate::popups::{relative_luminance, PopupTheme};
        use neux_glass_wgpu::{GlassRenderer, GpuContext, SnapshotOptions, UiRenderer};
        let Ok(gpu) = GpuContext::new() else {
            return;
        };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut glass = GlassRenderer::new(&gpu, format);
        let mut ui = UiRenderer::new(&gpu, format);
        let mut failures = Vec::new();
        for level in [0u8, 100, 128, 255] {
            glass.upload_backdrop_bgra(&gpu, 64, 64, &[level; 64 * 64 * 4]);
            for theme in ALL_THEMES {
                for frosted in [true, false] {
                    let cfg = DockGlassConfig {
                        theme,
                        opacity: 0.2,
                        over_light: backdrop_is_light(&[level; 16], 2, 2, [0.0, 0.0, 1.0, 1.0], None),
                        ..DockGlassConfig::default()
                    };
                    // The lens lets more of the desktop through, down to the 4.5:1 guideline.
                    let primary_min = if theme.is_lens() { 4.5 } else { 7.0 };
                    let secondary_min = if theme.is_lens() { 4.0 } else { 4.5 };
                    let (params, extra) = popup_material(
                        &cfg,
                        [256.0, 256.0],
                        [28.0, 28.0],
                        [200.0, 200.0],
                        20.0,
                        1.0,
                        frosted,
                        None,
                    );
                    let px = gpu
                        .render_frame_to_rgba(
                            256,
                            256,
                            &mut glass,
                            &params,
                            &extra,
                            &mut ui,
                            &[],
                            SnapshotOptions::over_color([level, level, level, 255]),
                        )
                        .expect("offscreen render");
                    let i = (128 * 256 + 128) * 4;
                    let bg = [0, 1, 2].map(|c| px[i + c] as f32 / 255.0);
                    let t = PopupTheme::from_glass_config(&cfg);
                    for (name, fg, min) in [
                        ("primary", t.text_primary, primary_min),
                        ("secondary", t.text_secondary, secondary_min),
                        ("muted", t.text_muted, 3.0),
                    ] {
                        let mix = |c: usize| fg[c] * fg[3] + bg[c] * (1.0 - fg[3]);
                        let a = relative_luminance([mix(0), mix(1), mix(2), 1.0]);
                        let b = relative_luminance([bg[0], bg[1], bg[2], 1.0]);
                        let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                        if ratio < min {
                            failures.push(format!(
                                "{} frosted={frosted} desktop={level} {name}: {ratio:.2} < {min}",
                                palette_for(theme).name
                            ));
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn build_glass_params_preserves_glass_optics() {
        let cfg = DockGlassConfig::default(); // TahoeClear
        let params = build_glass_params(&cfg, [2560.0, 128.0], [600.0, 16.0], [1360.0, 60.0], 20.0);
        assert!(params.frost > 0.3);
        assert!(params.refraction > 0.3);
        assert!(params.clarity > 0.5);
        assert!(params.rim_intensity > 0.4);
    }

    #[test]
    fn contrast_tokens_maintain_apple_hig_legibility_across_all_14_themes() {
        let luma = |c: [f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        for preset in ALL_THEMES {
            let p = palette_for(preset);
            let t = contrast_tokens(&DockGlassConfig { theme: preset, ..Default::default() });
            for rgba in [
                t.text_primary,
                t.text_secondary,
                t.icon_primary,
                t.icon_muted,
                t.tile_fill,
                t.tile_hover,
                t.tile_border,
                t.separator,
                t.tooltip_bg,
                t.tooltip_border,
                t.tooltip_text,
                t.indicator_dot,
                t.popup_surface,
            ] {
                for ch in rgba {
                    assert!((0.0..=1.0).contains(&ch), "out of range channel in {:?}", preset);
                }
            }
            if p.is_light {
                assert!(luma(t.text_primary) < 0.20, "light theme {:?} needs dark text", preset);
                assert!(luma(t.tooltip_bg) > 0.85);
            } else {
                assert!(luma(t.text_primary) > 0.85, "dark/glass theme {:?} needs bright text", preset);
                assert!(luma(t.tooltip_bg) < 0.25);
            }
        }
    }

    fn sample_theme_value() -> Value {
        serde_json::json!({
            "format": "neux-theme",
            "version": 1,
            "name": "Aurora Custom",
            "theme": "aurora_glass",
            "frost": 0.35,
            "refraction": 0.55,
            "clarity": 0.75,
            "rim_intensity": 0.65,
            "vibrancy": 0.85,
            "opacity": 0.9,
            "accent_hex": "#a1b2c3"
        })
    }

    #[test]
    fn preset_ids_match_serde_and_resolve_both_ways() {
        for preset in ALL_THEMES {
            let id = preset_id(preset);
            assert_eq!(preset_from_id(id), Some(preset));
            let serialized = serde_json::to_string(&preset).unwrap();
            assert_eq!(serialized, format!("\"{id}\""));
        }
        assert_eq!(preset_from_id("not_a_theme"), None);
        assert_eq!(preset_from_id("Tahoe_Clear"), None);
    }

    #[test]
    fn theme_file_roundtrip_preserves_optics_and_excludes_private_fields() {
        let mut cfg = DockGlassConfig::default();
        cfg.theme = DockThemePreset::AuroraGlass;
        cfg.frost = 0.35;
        cfg.refraction = 0.55;
        cfg.clarity = 0.75;
        cfg.rim_intensity = 0.65;
        cfg.vibrancy = 0.85;
        cfg.opacity = 0.9;
        cfg.accent_hex = "#a1b2c3".to_string();
        cfg.custom_start_icon = Some("C:\\icons\\start.png".to_string());
        cfg.custom_app_icons
            .insert("notepad".to_string(), "C:\\icons\\notepad.png".to_string());

        let json = serialize_theme_file(&cfg, Some("Aurora Custom")).unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["format"], "neux-theme");
        assert_eq!(value["version"], 1);
        assert_eq!(value["name"], "Aurora Custom");
        assert_eq!(value["theme"], "aurora_glass");
        assert_eq!(value["accent_hex"], "#A1B2C3");
        assert!(value.get("custom_start_icon").is_none());
        assert!(value.get("custom_app_icons").is_none());

        let parsed = parse_theme_file(&json).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("Aurora Custom"));
        assert_eq!(parsed.theme, DockThemePreset::AuroraGlass);
        assert_eq!(parsed.frost, 0.35);
        assert_eq!(parsed.refraction, 0.55);
        assert_eq!(parsed.clarity, 0.75);
        assert_eq!(parsed.rim_intensity, 0.65);
        assert_eq!(parsed.vibrancy, 0.85);
        assert_eq!(parsed.opacity, 0.9);
        assert_eq!(parsed.accent_hex, "#A1B2C3");

        let mut target = DockGlassConfig::default();
        target.custom_start_icon = Some("D:\\keep\\start.png".to_string());
        target
            .custom_app_icons
            .insert("calc".to_string(), "D:\\keep\\calc.png".to_string());
        parsed.apply_to_glass(&mut target);
        assert_eq!(target.theme, DockThemePreset::AuroraGlass);
        assert_eq!(target.frost, 0.35);
        assert_eq!(target.accent_hex, "#A1B2C3");
        assert_eq!(target.custom_start_icon.as_deref(), Some("D:\\keep\\start.png"));
        assert_eq!(
            target.custom_app_icons.get("calc").map(String::as_str),
            Some("D:\\keep\\calc.png")
        );
        assert!(!target.custom_app_icons.contains_key("notepad"));
    }

    #[test]
    fn theme_file_name_is_optional_and_omitted_when_absent() {
        let cfg = DockGlassConfig::default();
        let json = serialize_theme_file(&cfg, None).unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("name").is_none());
        assert_eq!(parse_theme_file(&json).unwrap().name, None);

        let blank = serialize_theme_file(&cfg, Some("   ")).unwrap();
        let value: Value = serde_json::from_str(&blank).unwrap();
        assert!(value.get("name").is_none());

        let mut v = sample_theme_value();
        v["name"] = Value::Null;
        assert_eq!(parse_theme_file(&v.to_string()).unwrap().name, None);
    }

    #[test]
    fn theme_file_clamps_numeric_fields_to_unit_range() {
        let mut v = sample_theme_value();
        v["frost"] = serde_json::json!(1.5);
        v["refraction"] = serde_json::json!(-0.25);
        v["clarity"] = serde_json::json!(2);
        v["rim_intensity"] = serde_json::json!(-3);
        v["vibrancy"] = serde_json::json!(0.5);
        v["opacity"] = serde_json::json!(1.25);
        v["accent_hex"] = serde_json::json!("#00ff88");
        let theme = parse_theme_file(&v.to_string()).unwrap();
        assert_eq!(theme.frost, 1.0);
        assert_eq!(theme.refraction, 0.0);
        assert_eq!(theme.clarity, 1.0);
        assert_eq!(theme.rim_intensity, 0.0);
        assert_eq!(theme.vibrancy, 0.5);
        assert_eq!(theme.opacity, 1.0);
        assert_eq!(theme.accent_hex, "#00FF88");

        let mut cfg = DockGlassConfig::default();
        cfg.frost = 9.0;
        cfg.refraction = -9.0;
        cfg.clarity = 9.0;
        cfg.rim_intensity = -9.0;
        cfg.vibrancy = 9.0;
        cfg.opacity = -9.0;
        let exported = ThemeFile::from_glass(&cfg, None);
        assert_eq!(exported.frost, 1.0);
        assert_eq!(exported.refraction, 0.0);
        assert_eq!(exported.clarity, 1.0);
        assert_eq!(exported.rim_intensity, 0.0);
        assert_eq!(exported.vibrancy, 1.0);
        assert_eq!(exported.opacity, 0.0);
    }

    #[test]
    fn theme_file_accepts_all_14_builtin_presets() {
        for preset in ALL_THEMES {
            let mut v = sample_theme_value();
            v["theme"] = serde_json::json!(preset_id(preset));
            let theme = parse_theme_file(&v.to_string()).unwrap();
            assert_eq!(theme.theme, preset);
        }
    }

    #[test]
    fn theme_file_rejects_unknown_preset_with_clear_message() {
        let mut v = sample_theme_value();
        v["theme"] = serde_json::json!("neon_unknown");
        let err = parse_theme_file(&v.to_string()).unwrap_err();
        assert!(err.contains("unknown theme preset `neon_unknown`"), "{err}");
        assert!(err.contains("tahoe_clear"), "{err}");
    }

    #[test]
    fn theme_file_rejects_invalid_accent_hex() {
        for bad in [
            "", "#", "#12345", "#1234567", "123456", "#GGGGGG", "#12345Z", "#12345678",
            "#12 456",
        ] {
            let mut v = sample_theme_value();
            v["accent_hex"] = serde_json::json!(bad);
            let err = parse_theme_file(&v.to_string()).unwrap_err();
            assert!(err.contains("accent_hex"), "bad hex {bad:?} -> {err}");
        }
        assert_eq!(normalize_hex_rgb(" #a1b2c3 ").as_deref(), Some("#A1B2C3"));
        assert_eq!(normalize_hex_rgb("#A1B2C3").as_deref(), Some("#A1B2C3"));
        assert_eq!(normalize_hex_rgb("a1b2c3"), None);
    }

    #[test]
    fn theme_file_rejects_unknown_version_and_format() {
        let mut v = sample_theme_value();
        v["version"] = serde_json::json!(2);
        let err = parse_theme_file(&v.to_string()).unwrap_err();
        assert!(err.contains("unsupported theme version 2"), "{err}");
        assert!(err.contains("supported: 1"), "{err}");

        let mut v = sample_theme_value();
        v["version"] = serde_json::json!(0);
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("unsupported theme version 0"));

        let mut v = sample_theme_value();
        v["version"] = serde_json::json!("1");
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("`version` must be a positive integer"));

        let mut v = sample_theme_value();
        v["format"] = serde_json::json!("other-theme");
        let err = parse_theme_file(&v.to_string()).unwrap_err();
        assert!(err.contains("unsupported theme format `other-theme`"), "{err}");
    }

    #[test]
    fn theme_file_rejects_broken_json_and_non_object_roots() {
        let err = parse_theme_file("{not json").unwrap_err();
        assert!(err.contains("invalid theme JSON"), "{err}");
        for raw in ["[]", "\"text\"", "42", "null", "true"] {
            let err = parse_theme_file(raw).unwrap_err();
            assert!(err.contains("root must be an object"), "{raw} -> {err}");
        }
    }

    #[test]
    fn theme_file_rejects_missing_and_wrong_typed_fields() {
        for field in [
            "format",
            "version",
            "theme",
            "frost",
            "refraction",
            "clarity",
            "rim_intensity",
            "vibrancy",
            "opacity",
            "accent_hex",
        ] {
            let mut v = sample_theme_value();
            v.as_object_mut().unwrap().remove(field);
            let err = parse_theme_file(&v.to_string()).unwrap_err();
            assert!(
                err.contains(&format!("missing field `{field}`")),
                "missing {field} -> {err}"
            );
        }

        let mut v = sample_theme_value();
        v["theme"] = serde_json::json!(42);
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("`theme` must be a string"));

        let mut v = sample_theme_value();
        v["frost"] = serde_json::json!("0.5");
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("`frost` must be a number"));

        let mut v = sample_theme_value();
        v["accent_hex"] = serde_json::json!(123);
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("`accent_hex` must be a string"));

        let mut v = sample_theme_value();
        v["name"] = serde_json::json!(123);
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("`name` must be a string"));

        let mut v = sample_theme_value();
        v["format"] = serde_json::json!(1);
        assert!(parse_theme_file(&v.to_string())
            .unwrap_err()
            .contains("`format` must be a string"));
    }

    #[test]
    fn theme_file_ignores_extra_fields_and_never_applies_them() {
        let mut v = sample_theme_value();
        v["custom_start_icon"] = serde_json::json!("C:\\secret\\start.png");
        v["custom_app_icons"] = serde_json::json!({"notepad": "C:\\secret\\notepad.png"});
        v["pinned_apps"] = serde_json::json!(["notepad.exe"]);
        let theme = parse_theme_file(&v.to_string()).unwrap();
        let mut glass = DockGlassConfig::default();
        glass.custom_start_icon = Some("D:\\keep.png".to_string());
        theme.apply_to_glass(&mut glass);
        assert_eq!(glass.custom_start_icon.as_deref(), Some("D:\\keep.png"));
        assert!(glass.custom_app_icons.is_empty());
    }

    #[test]
    fn theme_file_export_normalizes_or_falls_back_for_accent_hex() {
        let mut cfg = DockGlassConfig::default();
        cfg.accent_hex = "not-a-color".to_string();
        let theme = ThemeFile::from_glass(&cfg, None);
        assert_eq!(theme.accent_hex, DEFAULT_ACCENT_HEX);
        let json = theme.to_json().unwrap();
        assert_eq!(parse_theme_file(&json).unwrap().accent_hex, DEFAULT_ACCENT_HEX);

        let mut bad = ThemeFile::from_glass(&DockGlassConfig::default(), None);
        bad.accent_hex = "bad".to_string();
        assert!(bad.to_json().unwrap_err().contains("invalid accent_hex"));
    }
}
