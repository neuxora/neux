//! 13 original Neux / macOS Tahoe Glass, Stone, and Solid themes for Neux Dock.

use crate::{DockGlassConfig, DockThemePreset, GlassParams};

/// High-level visual material category for a Dock theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeCategory {
    Glass,
    Stone,
    Solid,
}

/// Complete optical & swatch definition for one of the 13 built-in Dock themes.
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

/// Return Apple HIG contrast & legibility tokens for any of the 13 built-in Dock themes.
pub const fn contrast_tokens(preset: DockThemePreset) -> ThemeContrastTokens {
    let palette = palette_for(preset);
    if palette.is_light {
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

/// Ordered list of all 13 built-in Neux Dock themes (6 Glass, 3 Stone, 4 Solid).
pub const ALL_THEMES: [DockThemePreset; 13] = [
    // Glass (6)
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

/// Return the optical palette for any of the 13 built-in Dock theme presets.
pub const fn palette_for(preset: DockThemePreset) -> DockThemePalette {
    match preset {
        // --- Glass (6) ---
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

/// Return all 13 built-in Dock theme palettes in Settings swatch order.
pub fn all_palettes() -> Vec<DockThemePalette> {
    ALL_THEMES.iter().copied().map(palette_for).collect()
}

/// Parse `#RRGGBB` or `#RRGGBBAA` hex color strings into normalized `[r, g, b, a]`.
/// Falls back to macOS sky accent `#5AC8FA` on invalid input.
pub fn parse_hex_rgba(hex: &str, default_alpha: f32) -> [f32; 4] {
    let trimmed = hex.trim().trim_start_matches('#');
    let parse_byte = |slice: &str| u8::from_str_radix(slice, 16).ok();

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

    [0.353, 0.784, 0.980, default_alpha.clamp(0.0, 1.0)]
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
        shadow_strength: if palette.is_light { 0.30 } else { 0.48 },
        tint_rgba,
        accent_rgba,
        cursor_pos: [-1000.0, -1000.0],
        _pad: [0.0, 0.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_13_themes_are_unique_and_normalized() {
        let palettes = all_palettes();
        assert_eq!(palettes.len(), 13);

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

        assert_eq!(glass_count, 6);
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
    fn build_glass_params_preserves_glass_optics() {
        let cfg = DockGlassConfig::default(); // TahoeClear
        let params = build_glass_params(&cfg, [2560.0, 128.0], [600.0, 16.0], [1360.0, 60.0], 20.0);
        assert!(params.frost > 0.3);
        assert!(params.refraction > 0.3);
        assert!(params.clarity > 0.5);
        assert!(params.rim_intensity > 0.4);
    }

    #[test]
    fn contrast_tokens_maintain_apple_hig_legibility_across_all_13_themes() {
        let luma = |c: [f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        for preset in ALL_THEMES {
            let p = palette_for(preset);
            let t = contrast_tokens(preset);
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
}
