//! Centralized visual design tokens for Neux's native Direct2D / DirectWrite renderer.
//! Dimensions and geometry follow Nusa 1.3.4 verified constants and Apple HIG contrast/craft standards.

/// Logical overlay canvas size (verified from Nusa 1.3.4).
pub const CANVAS_LOGICAL_W: f32 = 740.0;
pub const CANVAS_LOGICAL_H: f32 = 320.0;

/// Maximum active hit-test region clamped inside the canvas (verified from Nusa 1.3.4).
pub const MAX_ACTIVE_LOGICAL_W: f32 = 704.0;
pub const MAX_ACTIVE_LOGICAL_H: f32 = 318.0;

/// Floating (Pill) style top margin in logical px (design-spec §2).
pub const FLOATING_TOP_OFFSET: f32 = 8.0;

/// Notch style concave "ear" radius in logical px (design-spec §2).
pub const CLASSIC_EAR_RADIUS: f32 = 8.0;

/// Continuous-corner smoothing (0 = circular arc, 1 = maximal); design-spec §2 says ~0.6.
pub const CORNER_SMOOTHING: f32 = 0.6;

/// Pill dimensions by state (logical px). `corner_radius` is the **Notch** (classic) bottom radius;
/// use [`PillGeometry::for_style`] to obtain the Pill (floating) variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillGeometry {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
}

impl PillGeometry {
    /// Adapt a size-table entry to the active shape style. Notch compact is 30 px tall with bottom
    /// radius 10; Pill compact is 34 px (full capsule). Expanded: radius 24 (Notch) / 30 (Pill).
    pub fn for_style(self, classic: bool) -> Self {
        let expanded = self.width >= 400.0 && self.height >= 120.0;
        let compact = (self.height - NOTCH_COMPACT_H).abs() < 0.01;
        let height = if !classic && compact { PILL_COMPACT_H } else { self.height };
        let corner_radius = if expanded {
            if classic {
                24.0
            } else {
                30.0
            }
        } else if !classic && (compact || height <= PILL_COMPACT_H) {
            height * 0.5
        } else {
            self.corner_radius
        };
        Self {
            width: self.width,
            height,
            corner_radius,
        }
    }

    /// Scale the pill's corner radius by `appearance.corner_radius_scale` (clamped safely to
    /// `0.5..=1.5` and never exceeding half the pill height).
    pub fn with_radius_scale(self, scale: f32) -> Self {
        let s = if scale.is_finite() {
            scale.clamp(0.5, 1.5)
        } else {
            1.0
        };
        Self {
            corner_radius: (self.corner_radius * s).clamp(2.0, self.height * 0.5),
            ..self
        }
    }
}

/// Compact island heights (logical px): Notch / Pill capsule.
pub const NOTCH_COMPACT_H: f32 = 32.0;
pub const PILL_COMPACT_H: f32 = 34.0;

// ---- Size table (design-spec §2, scaled ~0.8 in D5, compact slides in D8, natural notch in D10) ----
/// Full Mascot Idle Dynamic Island: normal compact capsule filled purely with the animated face.
pub const PILL_MASCOT_IDLE: PillGeometry = PillGeometry {
    width: 152.0,
    height: NOTCH_COMPACT_H,
    corner_radius: 12.0,
};

pub const PILL_MINIMAL: PillGeometry = PillGeometry {
    width: 112.0,
    height: 22.0,
    corner_radius: 11.0,
};

/// Idle compact (ring + clock + mascot).
pub const PILL_COMPACT_IDLE: PillGeometry = PillGeometry {
    width: 196.0,
    height: NOTCH_COMPACT_H,
    corner_radius: 10.0,
};

/// Live activity compact (music: art + equalizer only when compact lyrics are off).
pub const PILL_COMPACT_MEDIA: PillGeometry = PillGeometry {
    width: 208.0,
    height: NOTCH_COMPACT_H,
    corner_radius: 10.0,
};

/// Discord call without music: live dot, time and mute button.
pub const PILL_CALL: PillGeometry = PillGeometry {
    width: 196.0,
    height: NOTCH_COMPACT_H,
    corner_radius: 10.0,
};

/// Lyric mode minimum (the real width follows the lyric line, see [`lyric_mode_width`]).
pub const PILL_COMPACT_LYRICS: PillGeometry = PillGeometry {
    width: LYRIC_W_MIN,
    height: NOTCH_COMPACT_H,
    corner_radius: 10.0,
};

/// Lyric-mode compact width limits (logical px).
pub const LYRIC_W_MIN: f32 = 208.0;
pub const LYRIC_W_MAX: f32 = 480.0;

/// Compact width for lyric mode: exact text width + art + paddings + equalizer,
/// rounded up to the next logical pixel and clamped to `LYRIC_W_MIN..=LYRIC_W_MAX`.
pub fn lyric_mode_width(text_w: f32, chrome_w: f32) -> f32 {
    (text_w + chrome_w).max(0.0).ceil().clamp(LYRIC_W_MIN, LYRIC_W_MAX)
}

/// Live Activity compact pill (progress ring + label + percent).
pub const PILL_ACTIVITY: PillGeometry = PillGeometry {
    width: 252.0,
    height: NOTCH_COMPACT_H,
    corner_radius: 10.0,
};

pub const PILL_HUD: PillGeometry = PillGeometry {
    width: 236.0,
    height: 34.0,
    corner_radius: 12.0,
};

/// System popup pill (Battery / Wi-Fi / Bluetooth): title left, subtitle right.
pub const PILL_POPUP: PillGeometry = PillGeometry {
    width: 256.0,
    height: 38.0,
    corner_radius: 12.0,
};

/// Taller Bluetooth "device card" popup (glyph + name + Connected + battery ring).
pub const PILL_POPUP_CARD: PillGeometry = PillGeometry {
    width: 268.0,
    height: 68.0,
    corner_radius: 20.0,
};

/// Rubber-band overshoot: initial width velocity (px/s) kicked into the HUD bounce spring.
pub const HUD_BOUNCE_VELOCITY: f32 = 220.0;

pub const PILL_PEEK: PillGeometry = PillGeometry {
    width: 296.0,
    height: 48.0,
    corner_radius: 14.0,
};

/// Expanded island width; the height follows the page, see [`page_height`].
pub const PILL_EXPANDED: PillGeometry = PillGeometry {
    width: 452.0,
    height: 174.0,
    corner_radius: 24.0,
};

/// Expanded island width when Music 2-column synced lyrics split is toggled on.
pub const PILL_EXPANDED_LYRICS_W: f32 = 528.0;

/// Bottom alpha of the warm album-art ambient gradient glow.
pub const AMBIENT_GLOW_ALPHA: f32 = 0.32;

/// Preferred expanded height of each page id (content-fit, logical px). Includes the top status
/// bar (32), bottom inset (24, page indicator) and the page body. Unknown ids get a mid-size default.
pub fn page_height(page_id: &str) -> f32 {
    match page_id {
        "music" => 190.0,
        "shortcuts" => 192.0,
        "shelf" => 194.0,
        "notes" => 194.0,
        "pomodoro" => 186.0,
        "todo" => 202.0,
        "water" => 186.0,
        "today" => 192.0,
        "widgets" => 190.0,
        "prayer" => 192.0,
        _ => PILL_EXPANDED.height + 16.0,
    }
}

/// Top status bar + edge chevrons layout (D6/D8 Nusa-style shell chrome).
pub mod header_layout {
    pub const TOP_PAD: f32 = 4.0;
    pub const HEIGHT: f32 = 28.0;
    pub const SIDE_PAD: f32 = 20.0;
    pub const CHEVRON_W: f32 = 18.0;
    pub const BATTERY_R: f32 = 6.5;
}

/// Extra music-page height when synced lyrics carry romaji secondaries (2-line layout:
/// current + next, each with a caption row).
pub const MUSIC_LYRIC_EXTRA: f32 = 20.0;

/// Extra music-page height for the plain-lyrics fallback with romaji secondaries.
pub const MUSIC_PLAIN_LYRIC_EXTRA: f32 = 40.0;

/// Ask Neux panel height (it covers the shell regardless of the page below).
pub const ASK_PANEL_H: f32 = 236.0;

/// The 10 reorderable page ids.
pub const PAGE_IDS: [&str; 10] = [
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

/// Reminder peek (task / water): title line + action buttons.
pub const PILL_REMINDER: PillGeometry = PILL_PEEK;

/// Hover "bump" on compact: extra width / height at full hover (design-spec §7).
pub const BUMP_DW: f32 = 5.0;
pub const BUMP_DH: f32 = 2.0;

/// Drop shadow of the island shell (offset y, blur extent in px, alpha).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowSpec {
    pub dy: f32,
    pub blur: f32,
    pub alpha: f32,
}

impl ShadowSpec {
    pub fn lerp(self, o: ShadowSpec, t: f32) -> ShadowSpec {
        let t = t.clamp(0.0, 1.0);
        let l = |a: f32, b: f32| a + (b - a) * t;
        ShadowSpec {
            dy: l(self.dy, o.dy),
            blur: l(self.blur, o.blur),
            alpha: l(self.alpha, o.alpha),
        }
    }
}

/// Shape tokens for one island style (design-spec §2 table).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeTokens {
    /// Distance from the screen top edge.
    pub top_offset: f32,
    pub compact_h: f32,
    pub compact_radius: f32,
    pub expanded_radius: f32,
    /// Concave ear radius (0 = none).
    pub ear_radius: f32,
    /// Shadow at compact (None = no shadow).
    pub shadow_compact: Option<ShadowSpec>,
    pub shadow_expanded: ShadowSpec,
}

pub const SHAPE_NOTCH: ShapeTokens = ShapeTokens {
    top_offset: 0.0,
    compact_h: NOTCH_COMPACT_H,
    compact_radius: 10.0,
    expanded_radius: 24.0,
    ear_radius: CLASSIC_EAR_RADIUS,
    shadow_compact: None,
    shadow_expanded: ShadowSpec { dy: 10.0, blur: 30.0, alpha: 0.45 },
};

pub const SHAPE_PILL: ShapeTokens = ShapeTokens {
    top_offset: FLOATING_TOP_OFFSET,
    compact_h: PILL_COMPACT_H,
    compact_radius: 17.0,
    expanded_radius: 30.0,
    ear_radius: 0.0,
    shadow_compact: Some(ShadowSpec { dy: 6.0, blur: 20.0, alpha: 0.35 }),
    shadow_expanded: ShadowSpec { dy: 12.0, blur: 36.0, alpha: 0.5 },
};

pub const fn shape_tokens(classic: bool) -> ShapeTokens {
    if classic {
        SHAPE_NOTCH
    } else {
        SHAPE_PILL
    }
}

impl ShapeTokens {
    /// Shadow for expansion progress `expand_t` (0 = compact, 1 = expanded); None = no shadow.
    pub fn shadow(&self, expand_t: f32) -> Option<ShadowSpec> {
        let t = expand_t.clamp(0.0, 1.0);
        match self.shadow_compact {
            Some(c) => Some(c.lerp(self.shadow_expanded, t)),
            None if t > 0.01 => Some(ShadowSpec {
                alpha: self.shadow_expanded.alpha * t,
                ..self.shadow_expanded
            }),
            None => None,
        }
    }
}

/// Shared page chrome (logical px).
pub mod page_layout {
    pub const PAD: f32 = 16.0;
    pub const BTN_H: f32 = 24.0;
    pub const BTN_W: f32 = 52.0;
    pub const ROW_H: f32 = 22.0;
    pub const FIELD_H: f32 = 26.0;
    pub const FIELD_RADIUS: f32 = 13.0;
    pub const CARET_W: f32 = 1.5;
}

/// Pomodoro page.
pub mod focus_layout {
    pub const RING_R: f32 = 62.0;
    pub const RING_W: f32 = 7.0;
    pub const DOT_R: f32 = 4.0;
    pub const DOT_GAP: f32 = 16.0;
    pub const CTRL_W: f32 = 62.0;
    pub const CTRL_GAP: f32 = 6.0;
}

/// To-do & Calendar page.
pub mod todo_layout {
    pub const LIST_W: f32 = 180.0;
    pub const COL_GAP: f32 = 12.0;
    pub const CHECK_R: f32 = 6.5;
    pub const MAX_ROWS: usize = 5;
    pub const CAL_HEADER_H: f32 = 22.0;
    pub const MONTH_ROW_H: f32 = 15.0;
    pub const WEEK_ROW_H: f32 = 22.0;
    pub const TITLE_MAX_CHARS: usize = 26;
    pub const WEEK_TEXT_MAX_CHARS: usize = 24;
}

/// Reminder peek buttons.
pub mod peek_layout {
    pub const BTN_H: f32 = 24.0;
    pub const BTN_W: f32 = 52.0;
    pub const BTN_GAP: f32 = 6.0;
    pub const TITLE_MAX_CHARS: usize = 44;
}

/// Expanded music page layout (logical px).
pub mod music_layout {
    pub const ART_SIZE: f32 = 76.0;
    pub const SEEK_BAR_H: f32 = 4.0;
    /// Extra vertical grab area above/below the seek bar.
    pub const SEEK_HIT_PAD: f32 = 8.0;
    pub const TIME_LABEL_H: f32 = 16.0;
    pub const TIME_LABEL_W: f32 = 52.0;
    pub const LYRIC_LINE_H: f32 = 18.0;
    pub const LYRIC_OPACITY_DIM: f32 = 0.5;
}

/// Expanded Shelf / Clipboard page layout (logical px).
pub mod shelf_layout {
    pub const TAB_H: f32 = 22.0;
    pub const TAB_W: f32 = 76.0;
    pub const CLEAR_W: f32 = 54.0;
    /// Gap between the toolbar row and the page body.
    pub const BODY_GAP: f32 = 10.0;
    pub const CARD_W: f32 = 90.0;
    pub const CARD_H: f32 = 112.0;
    pub const CARD_GAP: f32 = 8.0;
    pub const CARD_RADIUS: f32 = 14.0;
    pub const ICON_SIZE: f32 = 40.0;
    pub const REMOVE_SIZE: f32 = 18.0;
    pub const NAME_MAX_CHARS: usize = 14;
    pub const ROW_H: f32 = 28.0;
    pub const ROW_GAP: f32 = 4.0;
    pub const PIN_W: f32 = 52.0;
    pub const ROW_TEXT_MAX_CHARS: usize = 46;
    /// Pointer travel (logical px) before a card press becomes an outbound drag.
    pub const DRAG_THRESHOLD: f32 = 4.0;
    pub const DROP_ZONE_RADIUS: f32 = 16.0;
    pub const DROP_STROKE_W: f32 = 1.5;
}

/// RGBA color tuple in linear/sRGB 0.0..=1.0 range for Direct2D `D2D1_COLOR_F`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn hex(rgb: u32, a: f32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a,
        }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Multiply the alpha channel (e.g. `TEXT_SECONDARY.fade(0.5)`).
    pub const fn fade(self, f: f32) -> Self {
        Self { a: self.a * f, ..self }
    }

    #[cfg(windows)]
    pub fn to_d2d(self) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

/// High-contrast obsidian & frosted-glass palette (WCAG AA/AAA compliant text on dark surfaces).
pub mod colors {
    use super::Rgba;

    /// The island shell: pure opaque black (design-spec §3). Never stroked.
    pub const ISLAND_BG: Rgba = Rgba::hex(0x000000, 1.0);
    /// Legacy alias of [`ISLAND_BG`].
    pub const OBSIDIAN_SOLID: Rgba = ISLAND_BG;
    /// Glass tint base (black); alpha comes from `appearance.glass_tint`.
    pub const GLASS_TINT_BASE: Rgba = Rgba::hex(0x000000, 0.85);
    /// Pure white specular highlight base for Liquid Glass gloss and rim light.
    pub const GLASS_SPECULAR: Rgba = Rgba::hex(0xFFFFFF, 1.0);

    // ---- Text: white at 100 / 62 / 38 % ----
    pub const TEXT_PRIMARY: Rgba = Rgba::hex(0xFFFFFF, 1.0);
    pub const TEXT_SECONDARY: Rgba = Rgba::hex(0xFFFFFF, 0.70);
    pub const TEXT_TERTIARY: Rgba = Rgba::hex(0xFFFFFF, 0.52);
    /// Legacy alias of [`TEXT_TERTIARY`].
    pub const TEXT_MUTED: Rgba = TEXT_TERTIARY;

    // ---- Control fills (buttons / hover rows only; never card backgrounds) ----
    pub const FILL: Rgba = Rgba::hex(0xFFFFFF, 0.10);
    pub const FILL_HOVER: Rgba = Rgba::hex(0xFFFFFF, 0.16);
    pub const FILL_PRESSED: Rgba = Rgba::hex(0xFFFFFF, 0.22);
    pub const SEPARATOR: Rgba = Rgba::hex(0xFFFFFF, 0.08);
    /// Legacy aliases.
    pub const SURFACE_ELEVATED: Rgba = Rgba::hex(0xFFFFFF, 0.075);
    pub const SURFACE_ELEVATED_HOVER: Rgba = FILL_HOVER;

    // ---- Accents (dark-mode system palette, design-spec §3) ----
    pub const GREEN: Rgba = Rgba::hex(0x30D158, 1.0);
    pub const ORANGE: Rgba = Rgba::hex(0xFF9F0A, 1.0);
    pub const BLUE: Rgba = Rgba::hex(0x0A84FF, 1.0);
    pub const CYAN: Rgba = Rgba::hex(0x64D2FF, 1.0);
    pub const RED: Rgba = Rgba::hex(0xFF453A, 1.0);
    pub const YELLOW: Rgba = Rgba::hex(0xFFD60A, 1.0);
    pub const PURPLE: Rgba = Rgba::hex(0xBF5AF2, 1.0);
    pub const PINK: Rgba = Rgba::hex(0xFF375F, 1.0);

    /// Legacy accent names (now mapped onto the new palette).
    pub const ACCENT_BLUE: Rgba = BLUE;
    pub const ACCENT_GREEN: Rgba = GREEN;
    pub const ACCENT_AMBER: Rgba = ORANGE;
    pub const ACCENT_ROSE: Rgba = PINK;

    /// Equalizer bar color (music accent default = pink).
    pub const EQ_BAR_ACTIVE: Rgba = PINK;
    pub const EQ_BAR_IDLE: Rgba = TEXT_TERTIARY;

    /// Page indicator.
    pub const DOT_ACTIVE: Rgba = Rgba::hex(0xFFFFFF, 1.0);
    pub const DOT_INACTIVE: Rgba = Rgba::hex(0xFFFFFF, 0.55);

    /// Segmented-toggle selected segment and drop-zone glow.
    pub const SEGMENT_ACTIVE: Rgba = FILL_PRESSED;
    pub const DROP_ZONE_FILL: Rgba = Rgba::hex(0x0A84FF, 0.14);
    pub const DROP_ZONE_STROKE: Rgba = Rgba::hex(0x0A84FF, 0.85);

    /// Progress track & fill.
    pub const TRACK_BG: Rgba = Rgba::hex(0xFFFFFF, 0.16);
    pub const TRACK_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.95);

    /// Page accents: focus phases, break, water.
    pub const FOCUS_RING: Rgba = ORANGE;
    pub const BREAK_RING: Rgba = GREEN;
    pub const WATER_FILL: Rgba = CYAN;
    /// Text field surface + focus outline + caret.
    pub const FIELD_BG: Rgba = FILL;
    pub const FIELD_FOCUS_STROKE: Rgba = Rgba::hex(0x0A84FF, 0.9);
    pub const CARET: Rgba = Rgba::hex(0xFFFFFF, 0.95);
    /// Calendar highlights.
    pub const CAL_TODAY: Rgba = Rgba::hex(0x0A84FF, 0.9);
    pub const CAL_SELECTED: Rgba = FILL_PRESSED;
}

/// iOS 26 Liquid Glass material style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassStyle {
    /// Softly blurred glass with an adjustable dark tint.
    Regular,
    /// Barely blurred, almost untinted glass with a stronger rim.
    Clear,
}

impl GlassStyle {
    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("clear") {
            Self::Clear
        } else {
            Self::Regular
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Clear => "clear",
        }
    }

    /// Base dark tint alpha for `tint_pct` (`0..=100`).
    pub fn base_alpha(self, tint_pct: u8) -> f32 {
        let t = (tint_pct.min(100) as f32) / 100.0;
        let (min_a, max_a) = match self {
            Self::Regular => (liquid_glass::REGULAR_ALPHA_MIN, liquid_glass::REGULAR_ALPHA_MAX),
            Self::Clear => (liquid_glass::CLEAR_ALPHA_MIN, liquid_glass::CLEAR_ALPHA_MAX),
        };
        min_a + (max_a - min_a) * t
    }

    /// `(blur sigma, saturation)` of the desktop behind the glass.
    pub const fn backdrop_blur(self) -> (f32, f32) {
        match self {
            Self::Regular => (liquid_glass::BLUR_SIGMA_REGULAR, liquid_glass::SATURATION_REGULAR),
            Self::Clear => (liquid_glass::BLUR_SIGMA_CLEAR, liquid_glass::SATURATION_CLEAR),
        }
    }

    /// Top inner gloss gradient peak alpha.
    pub const fn gloss_top_alpha(self) -> f32 {
        match self {
            Self::Regular => liquid_glass::GLOSS_TOP_ALPHA_REGULAR,
            Self::Clear => liquid_glass::GLOSS_TOP_ALPHA_CLEAR,
        }
    }

    /// Dual specular rim gradient stops: `(top_catch, mid_falloff, bottom_bounce)`.
    pub const fn rim_alphas(self) -> (f32, f32, f32) {
        match self {
            Self::Regular => (
                liquid_glass::RIM_TOP_ALPHA_REGULAR,
                liquid_glass::RIM_MID_ALPHA_REGULAR,
                liquid_glass::RIM_BOTTOM_ALPHA_REGULAR,
            ),
            Self::Clear => (
                liquid_glass::RIM_TOP_ALPHA_CLEAR,
                liquid_glass::RIM_MID_ALPHA_CLEAR,
                liquid_glass::RIM_BOTTOM_ALPHA_CLEAR,
            ),
        }
    }

    /// Cursor-reactive radial specular sheen peak alpha along the rim.
    pub const fn sheen_alpha(self) -> f32 {
        match self {
            Self::Regular => liquid_glass::SHEEN_CENTER_ALPHA_REGULAR,
            Self::Clear => liquid_glass::SHEEN_CENTER_ALPHA_CLEAR,
        }
    }
}

/// Centralized iOS 26 Liquid Glass material constants.
pub mod liquid_glass {
    use super::{colors, GlassStyle, Rgba};

    /// Base tint alpha range for `GlassStyle::Regular` across `glass_tint = 0..=100`.
    pub const REGULAR_ALPHA_MIN: f32 = 0.04;
    pub const REGULAR_ALPHA_MAX: f32 = 0.24;
    /// Base tint alpha range for `GlassStyle::Clear` across `glass_tint = 0..=100`.
    pub const CLEAR_ALPHA_MIN: f32 = 0.0;
    pub const CLEAR_ALPHA_MAX: f32 = 0.12;

    /// Cool dark glass base tint (never dead flat black so the frosted backdrop breathes).
    pub const GLASS_BASE_REGULAR: Rgba = Rgba::hex(0x10131A, 1.0);
    pub const GLASS_BASE_CLEAR: Rgba = Rgba::hex(0x161B26, 1.0);

    /// Luminous frosted-glass milk overlay (gives physical glass thickness over dark desktops).
    pub const FROST_LUMINANCE_REGULAR: f32 = 0.03;
    pub const FROST_LUMINANCE_CLEAR: f32 = 0.03;

    /// Real WinRT CompositionEffectBrush backdrop blur sigma & saturation boost.
    pub const BLUR_SIGMA_REGULAR: f32 = 10.0;
    pub const BLUR_SIGMA_CLEAR: f32 = 4.0;
    pub const SATURATION_REGULAR: f32 = 1.45;
    pub const SATURATION_CLEAR: f32 = 1.65;

    /// Weights of red, green and blue in lightness.
    pub const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

    /// Opacity of the veil over the desktop seen through the glass, `amplitude * u^exponent +
    /// offset` with `u = start + slope * lightness`. `u` stays well above 0 because it travels as
    /// the alpha of a colour, which is lost at 0.
    pub struct Veil {
        pub start: f32,
        pub slope: f32,
        pub amplitude: f32,
        pub exponent: f32,
        pub offset: f32,
    }

    /// A white veil where the desktop is dark, under dark ink; a black one where it is bright,
    /// under white ink. Only what would hide a label is touched, like in the Dock's lens glass.
    pub const fn veil(light: bool) -> Veil {
        if light {
            Veil { start: 1.0, slope: -0.6, amplitude: 0.38, exponent: 3.8, offset: 0.14 }
        } else {
            Veil { start: 0.4, slope: 0.6, amplitude: 1.233, exponent: 1.0, offset: -0.643 }
        }
    }

    /// The desktop colour `c` as the veil leaves it.
    #[cfg(test)]
    pub fn through_veil(c: [f32; 3], light: bool) -> [f32; 3] {
        let luma: f32 = c.iter().zip(LUMA).map(|(c, w)| c * w).sum();
        let v = veil(light);
        let a = (v.amplitude * (v.start + v.slope * luma).powf(v.exponent) + v.offset).clamp(0.0, 1.0);
        let ink = if light { 1.0 } else { 0.0 };
        c.map(|c| c + (ink - c) * a)
    }

    /// Top inner glass gloss gradient height as a fraction of the pill height.
    pub const GLOSS_HEIGHT_FRAC: f32 = 0.44;
    pub const GLOSS_TOP_ALPHA_REGULAR: f32 = 0.05;
    pub const GLOSS_TOP_ALPHA_CLEAR: f32 = 0.07;
    pub const GLOSS_MID_ALPHA_FACTOR: f32 = 0.32;

    /// Curved inner edge: `(stroke width, strength)` passes clipped inside the squircle.
    pub const BEVEL_PASSES: [(f32, f32); 3] = [(16.0, 0.16), (9.0, 0.28), (3.5, 1.0)];
    pub const BEVEL_TOP_ALPHA_REGULAR: f32 = 0.20;
    pub const BEVEL_BOT_ALPHA_REGULAR: f32 = 0.11;
    pub const BEVEL_TOP_ALPHA_CLEAR: f32 = 0.32;
    pub const BEVEL_BOT_ALPHA_CLEAR: f32 = 0.18;

    /// Diagonal 135-deg outer specular rim stroke width and gradient stops (top-left catch, mid, bottom-right bounce).
    pub const RIM_STROKE_W: f32 = 1.25;
    pub const RIM_TOP_ALPHA_REGULAR: f32 = 0.56;
    pub const RIM_MID_ALPHA_REGULAR: f32 = 0.12;
    pub const RIM_BOTTOM_ALPHA_REGULAR: f32 = 0.30;
    pub const RIM_TOP_ALPHA_CLEAR: f32 = 0.78;
    pub const RIM_MID_ALPHA_CLEAR: f32 = 0.16;
    pub const RIM_BOTTOM_ALPHA_CLEAR: f32 = 0.46;
    /// Cool-ice chromatic bounce tint on the lower-right glass rim.
    pub const RIM_BOUNCE_TINT: Rgba = Rgba::hex(0xD6ECFF, 1.0);

    /// Cursor-reactive radial specular sheen along the rim + soft inner gleam.
    pub const SHEEN_RADIUS: f32 = 112.0;
    pub const SHEEN_STROKE_W: f32 = 1.75;
    pub const SHEEN_CENTER_ALPHA_REGULAR: f32 = 0.68;
    pub const SHEEN_CENTER_ALPHA_CLEAR: f32 = 0.88;
    pub const SHEEN_INNER_ALPHA_FACTOR: f32 = 0.18;
    pub const SHEEN_MID_ALPHA_FACTOR: f32 = 0.30;

    /// Resolve the shell fill color, falling back to opaque `ISLAND_BG` when transparency is off
    /// (glass disabled, Windows Reduce Transparency, or Battery Saver).
    pub fn resolved_shell_fill(glass_active: bool, style: GlassStyle, tint_pct: u8) -> Rgba {
        if glass_active {
            let base = match style {
                GlassStyle::Regular => GLASS_BASE_REGULAR,
                GlassStyle::Clear => GLASS_BASE_CLEAR,
            };
            base.with_alpha(style.base_alpha(tint_pct))
        } else {
            colors::ISLAND_BG
        }
    }

    /// Theme-aware shell fill color for Obsidian / Frost / Midnight / Custom.
    pub fn resolved_shell_fill_for_theme(
        theme: &super::NotchTheme,
        glass_active: bool,
        style: GlassStyle,
        tint_pct: u8,
    ) -> Rgba {
        if !glass_active {
            return theme.solid_bg;
        }
        let t = (tint_pct.min(100) as f32) / 100.0;
        let base = match style {
            GlassStyle::Regular => theme.glass_regular_bg,
            GlassStyle::Clear => theme.glass_clear_bg,
        };
        let alpha = if theme.is_light {
            // The veil already keeps the desktop light. More than a breath of milk on top turns
            // the glass into a white sheet.
            let (min_a, max_a) = match style {
                GlassStyle::Regular => (0.0, 0.16),
                GlassStyle::Clear => (0.0, 0.06),
            };
            min_a + (max_a - min_a) * t
        } else {
            let boost = match theme.id {
                super::NotchThemeId::Midnight | super::NotchThemeId::Custom => 0.10,
                _ => 0.0,
            };
            style.base_alpha(tint_pct) + boost
        };
        base.with_alpha(alpha)
    }
}

/// Live Notch theme identifier (`settings.appearance.theme_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotchThemeId {
    Obsidian,
    Frost,
    Midnight,
    Custom,
}

impl NotchThemeId {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "frost" => Self::Frost,
            "midnight" => Self::Midnight,
            "custom" => Self::Custom,
            _ => Self::Obsidian,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Obsidian => "obsidian",
            Self::Frost => "frost",
            Self::Midnight => "midnight",
            Self::Custom => "custom",
        }
    }
}

/// Safely parse `#RRGGBB` or `RRGGBB` into an opaque `Rgba`.
pub fn parse_hex_color(s: &str) -> Option<Rgba> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some(Rgba::hex(rgb, 1.0))
}

/// Linearly interpolate between two `Rgba` colors.
pub fn mix_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

/// WCAG 2.1 relative luminance for an sRGB `Rgba` color (`0.0..=1.0`).
pub fn relative_luminance(c: Rgba) -> f32 {
    let lin = |ch: f32| {
        let v = ch.clamp(0.0, 1.0);
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG 2.1 contrast ratio between two opaque colors (`1.0..=21.0`).
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Adjust a user-supplied accent color so it always remains legible against dark or light surfaces,
/// even for extreme values like `#000000` or `#FFFFFF`.
pub fn ensure_accent_contrast(accent: Rgba, is_light_surface: bool) -> Rgba {
    let lum = relative_luminance(accent);
    if is_light_surface {
        if lum > 0.42 {
            // Darken very bright accents (like #FFFFFF or #FFFF80) for Frost light glass.
            let t = ((lum - 0.30) / 0.70).clamp(0.35, 0.78);
            mix_rgba(accent, Rgba::hex(0x1E293B, 1.0), t).with_alpha(1.0)
        } else {
            accent.with_alpha(1.0)
        }
    } else if lum < 0.14 {
        // Lift very dark accents (like #000000 or #0A0A14) so rims/bars/equalizer stay crisp on dark glass.
        let t = ((0.22 - lum) / 0.22).clamp(0.38, 0.72);
        mix_rgba(accent, Rgba::hex(0x94A3B8, 1.0), t).with_alpha(1.0)
    } else {
        accent.with_alpha(1.0)
    }
}

/// Resolved semantic color palette for the live Dynamic Island / Notch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotchTheme {
    pub id: NotchThemeId,
    pub is_light: bool,
    pub solid_bg: Rgba,
    pub glass_regular_bg: Rgba,
    pub glass_clear_bg: Rgba,
    pub frost_tint: Rgba,
    pub frost_alpha_regular: f32,
    pub frost_alpha_clear: f32,
    pub specular: Rgba,
    pub rim_bounce: Rgba,
    pub shell_wash: Rgba,
    pub neutral_rim: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_tertiary: Rgba,
    pub fill: Rgba,
    pub fill_hover: Rgba,
    pub fill_pressed: Rgba,
    pub separator: Rgba,
    pub track_bg: Rgba,
    pub track_fill: Rgba,
    pub overlay_bg: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
}

impl NotchTheme {
    /// The palette over live glass. Neutral glass has no colour of its own, so like the Dock's it
    /// takes dark or light ink from the desktop behind it (`over_light`); `None` means no glass.
    pub fn resolve_over(theme_id: &str, accent_hex: &str, over_light: Option<bool>) -> Self {
        let id = match (NotchThemeId::parse(theme_id), over_light) {
            (NotchThemeId::Obsidian | NotchThemeId::Frost, Some(true)) => "frost",
            (NotchThemeId::Obsidian | NotchThemeId::Frost, Some(false)) => "obsidian",
            _ => theme_id,
        };
        Self::resolve(id, accent_hex)
    }

    /// Resolve a complete, contrast-safe palette from `appearance.theme_id` and `appearance.accent_color`.
    pub fn resolve(theme_id: &str, accent_hex: &str) -> Self {
        let id = NotchThemeId::parse(theme_id);
        let raw_accent = parse_hex_color(accent_hex).unwrap_or(colors::BLUE);
        let is_light = id == NotchThemeId::Frost;
        let accent = ensure_accent_contrast(raw_accent, is_light);
        let on_accent = if relative_luminance(accent) > 0.36 {
            Rgba::hex(0x0B0D12, 1.0)
        } else {
            Rgba::hex(0xFFFFFF, 1.0)
        };

        match id {
            NotchThemeId::Obsidian => Self {
                id,
                is_light: false,
                solid_bg: Rgba::hex(0x06070A, 1.0),
                glass_regular_bg: Rgba::hex(0x0C0E14, 1.0),
                glass_clear_bg: Rgba::hex(0x131722, 1.0),
                frost_tint: Rgba::hex(0xFFFFFF, 1.0),
                frost_alpha_regular: liquid_glass::FROST_LUMINANCE_REGULAR,
                frost_alpha_clear: liquid_glass::FROST_LUMINANCE_CLEAR,
                specular: colors::GLASS_SPECULAR,
                rim_bounce: liquid_glass::RIM_BOUNCE_TINT,
                shell_wash: Rgba::new(0.0, 0.0, 0.0, 0.0),
                neutral_rim: Rgba::hex(0xFFFFFF, 0.16),
                text_primary: Rgba::hex(0xFFFFFF, 1.0),
                text_secondary: Rgba::hex(0xFFFFFF, 0.72),
                text_tertiary: Rgba::hex(0xFFFFFF, 0.52),
                fill: Rgba::hex(0xFFFFFF, 0.10),
                fill_hover: Rgba::hex(0xFFFFFF, 0.16),
                fill_pressed: Rgba::hex(0xFFFFFF, 0.22),
                separator: Rgba::hex(0xFFFFFF, 0.10),
                track_bg: Rgba::hex(0xFFFFFF, 0.18),
                track_fill: Rgba::hex(0xFFFFFF, 0.95),
                overlay_bg: Rgba::hex(0x0A0B0F, 0.96),
                accent,
                on_accent,
            },
            NotchThemeId::Frost => Self {
                id,
                is_light: true,
                solid_bg: Rgba::hex(0xEEF2F7, 1.0),
                glass_regular_bg: Rgba::hex(0xF2F6FB, 1.0),
                glass_clear_bg: Rgba::hex(0xF7FAFE, 1.0),
                frost_tint: Rgba::hex(0xFFFFFF, 1.0),
                frost_alpha_regular: liquid_glass::FROST_LUMINANCE_REGULAR,
                frost_alpha_clear: liquid_glass::FROST_LUMINANCE_CLEAR,
                specular: Rgba::hex(0xFFFFFF, 1.0),
                rim_bounce: Rgba::hex(0xB6C6DC, 1.0),
                shell_wash: Rgba::hex(0xFFFFFF, 0.14),
                neutral_rim: Rgba::hex(0x0F172A, 0.18),
                text_primary: Rgba::hex(0x0F172A, 1.0),
                text_secondary: Rgba::hex(0x334155, 0.88),
                text_tertiary: Rgba::hex(0x475569, 0.70),
                fill: Rgba::hex(0x0F172A, 0.08),
                fill_hover: Rgba::hex(0x0F172A, 0.14),
                fill_pressed: Rgba::hex(0x0F172A, 0.20),
                separator: Rgba::hex(0x0F172A, 0.12),
                track_bg: Rgba::hex(0x0F172A, 0.16),
                track_fill: accent.with_alpha(0.95),
                overlay_bg: Rgba::hex(0xF4F7FB, 0.96),
                accent,
                on_accent,
            },
            NotchThemeId::Midnight => Self {
                id,
                is_light: false,
                solid_bg: Rgba::hex(0x0A1329, 1.0),
                glass_regular_bg: Rgba::hex(0x0E1B3B, 1.0),
                glass_clear_bg: Rgba::hex(0x162752, 1.0),
                frost_tint: Rgba::hex(0x60A5FA, 1.0),
                frost_alpha_regular: 0.04,
                frost_alpha_clear: 0.04,
                specular: Rgba::hex(0xDBEAFE, 1.0),
                rim_bounce: Rgba::hex(0x60A5FA, 1.0),
                shell_wash: Rgba::hex(0x2563EB, 0.20),
                neutral_rim: Rgba::hex(0x60A5FA, 0.42),
                text_primary: Rgba::hex(0xF8FAFC, 1.0),
                text_secondary: Rgba::hex(0xCBD5E1, 0.84),
                text_tertiary: Rgba::hex(0x94A3B8, 0.60),
                fill: Rgba::hex(0x93C5FD, 0.13),
                fill_hover: Rgba::hex(0x93C5FD, 0.20),
                fill_pressed: Rgba::hex(0x93C5FD, 0.28),
                separator: Rgba::hex(0x93C5FD, 0.16),
                track_bg: Rgba::hex(0x93C5FD, 0.22),
                track_fill: Rgba::hex(0x60A5FA, 0.96),
                overlay_bg: Rgba::hex(0x0C1630, 0.96),
                accent,
                on_accent,
            },
            NotchThemeId::Custom => {
                // Keep the custom shell dark enough that white text always clears WCAG AAA (>= 7:1)
                // even when the user picks #FFFFFF, while visibly washing the glass with the accent.
                let cap_dark = |c: Rgba, max_lum: f32| -> Rgba {
                    let l = relative_luminance(c);
                    if l > max_lum {
                        let t = ((l - max_lum) / l).clamp(0.0, 0.72);
                        mix_rgba(c, Rgba::hex(0x090B10, 1.0), t).with_alpha(1.0)
                    } else {
                        c.with_alpha(1.0)
                    }
                };
                let solid_bg = cap_dark(mix_rgba(Rgba::hex(0x090B10, 1.0), raw_accent, 0.26), 0.11);
                let glass_regular_bg = cap_dark(mix_rgba(Rgba::hex(0x0D1018, 1.0), raw_accent, 0.30), 0.13);
                let glass_clear_bg = cap_dark(mix_rgba(Rgba::hex(0x131824, 1.0), raw_accent, 0.34), 0.15);
                Self {
                    id,
                    is_light: false,
                    solid_bg,
                    glass_regular_bg,
                    glass_clear_bg,
                    frost_tint: accent,
                    frost_alpha_regular: 0.05,
                    frost_alpha_clear: 0.05,
                    specular: mix_rgba(Rgba::hex(0xFFFFFF, 1.0), accent, 0.35),
                    rim_bounce: accent,
                    shell_wash: accent.with_alpha(0.24),
                    neutral_rim: accent.with_alpha(0.54),
                    text_primary: Rgba::hex(0xFFFFFF, 1.0),
                    text_secondary: Rgba::hex(0xFFFFFF, 0.76),
                    text_tertiary: Rgba::hex(0xFFFFFF, 0.54),
                    fill: mix_rgba(Rgba::hex(0xFFFFFF, 1.0), accent, 0.28).with_alpha(0.13),
                    fill_hover: mix_rgba(Rgba::hex(0xFFFFFF, 1.0), accent, 0.32).with_alpha(0.21),
                    fill_pressed: mix_rgba(Rgba::hex(0xFFFFFF, 1.0), accent, 0.36).with_alpha(0.29),
                    separator: accent.with_alpha(0.24),
                    track_bg: accent.with_alpha(0.24),
                    track_fill: accent.with_alpha(0.96),
                    overlay_bg: solid_bg.with_alpha(0.96),
                    accent,
                    on_accent,
                }
            }
        }
    }
}

/// Activities that have an accent color (design-spec §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Music,
    Focus,
    Water,
    Todo,
    Prayer,
    BatteryLow,
    BatteryCharging,
    CapsLock,
    Volume,
    Brightness,
    Generic,
}

/// Per-activity accent. `art` is the album-art dominant color for `Activity::Music`
/// (falls back to pink).
pub fn accent_for(activity: Activity, art: Option<Rgba>) -> Rgba {
    use colors::*;
    match activity {
        Activity::Music => art.unwrap_or(PINK),
        Activity::Focus => ORANGE,
        Activity::Water => CYAN,
        Activity::Todo => BLUE,
        Activity::Prayer => GREEN,
        Activity::BatteryLow => RED,
        Activity::BatteryCharging => GREEN,
        Activity::CapsLock => GREEN,
        Activity::Volume => TEXT_PRIMARY,
        Activity::Brightness => YELLOW,
        Activity::Generic => BLUE,
    }
}

/// One entry of the type ramp (design-spec §4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeToken {
    pub size: f32,
    /// DirectWrite weight (400 regular .. 700 bold).
    pub weight: u16,
    /// Use tabular figures (`tnum`) by default.
    pub tnum: bool,
}

pub const COMPACT: TypeToken = TypeToken { size: 12.0, weight: 600, tnum: false };
pub const CAPTION: TypeToken = TypeToken { size: 11.0, weight: 500, tnum: false };
pub const BODY: TypeToken = TypeToken { size: 12.0, weight: 400, tnum: false };
pub const TITLE: TypeToken = TypeToken { size: 14.0, weight: 600, tnum: false };
pub const LARGE: TypeToken = TypeToken { size: 19.0, weight: 600, tnum: false };
pub const DISPLAY: TypeToken = TypeToken { size: 28.0, weight: 600, tnum: true };

/// Type-ramp selector used by `NativeCompositor::text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStyle {
    Compact,
    Caption,
    Body,
    Title,
    Large,
    Display,
}

impl TextStyle {
    pub const ALL: [TextStyle; 6] = [
        TextStyle::Compact,
        TextStyle::Caption,
        TextStyle::Body,
        TextStyle::Title,
        TextStyle::Large,
        TextStyle::Display,
    ];

    pub const fn token(self) -> TypeToken {
        match self {
            TextStyle::Compact => COMPACT,
            TextStyle::Caption => CAPTION,
            TextStyle::Body => BODY,
            TextStyle::Title => TITLE,
            TextStyle::Large => LARGE,
            TextStyle::Display => DISPLAY,
        }
    }
}

/// Icon pixel sizes (design-spec §5).
pub mod icon_size {
    pub const INLINE: f32 = 13.0;
    pub const COMPACT: f32 = 15.0;
    pub const BUTTON: f32 = 18.0;
    pub const LEADING: f32 = 24.0;
    /// Page-dock icon (hover-hold page indicator) and the icon inside the active capsule.
    pub const DOCK: f32 = 14.0;
    pub const CAPSULE: f32 = 10.0;
}

/// DirectWrite typography scale (logical px / DIPs). Legacy names map onto the type ramp.
pub mod typography {
    use super::{BODY, CAPTION, COMPACT, DISPLAY, TITLE};

    /// Legacy single family; the compositor resolves "Segoe UI Variable" with this as fallback.
    pub const FONT_FAMILY: &str = "Segoe UI";
    pub const FAMILY_TEXT: &str = "Segoe UI Variable Text";
    pub const FAMILY_DISPLAY: &str = "Segoe UI Variable Display";
    pub const CLOCK_SIZE: f32 = COMPACT.size;
    pub const DATE_SIZE: f32 = CAPTION.size;
    pub const COMPACT_TITLE_SIZE: f32 = COMPACT.size;
    pub const COMPACT_LYRICS_SIZE: f32 = CAPTION.size + 1.0;
    pub const EXPANDED_TITLE_SIZE: f32 = TITLE.size;
    pub const EXPANDED_SUBTITLE_SIZE: f32 = BODY.size;
    pub const CAPTION_SIZE: f32 = CAPTION.size;
    pub const HUD_LABEL_SIZE: f32 = COMPACT.size;
    /// Big numerals (Pomodoro mm:ss, water litres).
    pub const DISPLAY_SIZE: f32 = DISPLAY.size;
}

// ---- Milestone C2 (Pages 6-8): Today / Widgets Hub / Prayer layouts ----

/// Today page (notifications | This Week), logical px.
pub mod today_layout {
    pub const AGENDA_MAX_LINES: usize = 12;
}

/// Widgets Hub (2 slot cards), logical px.
pub mod widgets_layout {
    pub const SLOT_GAP: f32 = 8.0;
    pub const CARD_RADIUS: f32 = 16.0;
    pub const CARD_PAD: f32 = 12.0;
    pub const BIG_H: f32 = 22.0;
}

/// Prayer Times page, logical px.
pub mod prayer_layout {
    pub const HEADER_H: f32 = 18.0;
    pub const COUNTDOWN_H: f32 = 24.0;
    pub const ROW_H: f32 = 25.0;
    pub const ROW_GAP: f32 = 3.0;
    pub const ROW_RADIUS: f32 = 12.0;
}

/// Native Settings window layout, typography and palette (logical px / DIPs).
pub mod settings_layout {
    use super::Rgba;

    pub const WIN_W: f32 = 780.0;
    pub const WIN_H: f32 = 600.0;
    pub const WIN_RADIUS: f32 = 16.0;
    pub const TITLEBAR_H: f32 = 60.0;
    pub const SIDEBAR_W: f32 = 224.0;
    pub const SIDEBAR_INSET: f32 = 10.0;
    pub const SIDEBAR_RADIUS: f32 = 16.0;
    pub const SIDEBAR_ITEM_H: f32 = 34.0;
    pub const SIDEBAR_PAD: f32 = 10.0;
    pub const PAD: f32 = 28.0;
    pub const SCROLLBAR_W: f32 = 4.0;
    pub const HEADER_H: f32 = 60.0;
    pub const ROW_H: f32 = 48.0;
    pub const PAGE_ROW_H: f32 = 40.0;
    pub const KEY_ROW_H: f32 = 94.0;
    pub const INFO_ROW_H: f32 = 26.0;
    pub const TOGGLE_W: f32 = 48.0;
    pub const TOGGLE_H: f32 = 28.0;
    pub const SLIDER_W: f32 = 180.0;
    pub const SLIDER_LABEL_W: f32 = 54.0;
    pub const SLIDER_H: f32 = 28.0;
    pub const SLIDER_TRACK_H: f32 = 4.0;
    pub const SLIDER_KNOB_R: f32 = 10.0;
    pub const SEG_MAX_W: f32 = 276.0;
    pub const SEG_H: f32 = 30.0;
    pub const DROP_W: f32 = 210.0;
    pub const DROP_H: f32 = 30.0;
    pub const DROP_OPT_H: f32 = 30.0;
    pub const TEXT_W: f32 = 248.0;
    pub const TEXT_H: f32 = 30.0;
    pub const BUTTON_W: f32 = 76.0;
    pub const BUTTON_H: f32 = 30.0;
    pub const CTL_RADIUS: f32 = 9.0;
    pub const CLOSE_BTN: f32 = 12.0;

    pub const FONT_BODY: f32 = 13.5;
    pub const FONT_SMALL: f32 = 11.5;
    pub const FONT_TITLE: f32 = 26.0;

    pub const BG: Rgba = Rgba::hex(0x1C1C1E, 1.0);
    pub const SIDEBAR_BG: Rgba = Rgba::hex(0x18181A, 1.0);
    pub const SIDEBAR_SEL: Rgba = Rgba::hex(0xFFFFFF, 0.14);
    pub const HOVER: Rgba = Rgba::hex(0xFFFFFF, 0.06);
    pub const SEPARATOR: Rgba = Rgba::hex(0xFFFFFF, 0.08);
    pub const TEXT: Rgba = Rgba::hex(0xF5F5F7, 1.0);
    pub const TEXT_DIM: Rgba = Rgba::hex(0xA1A1A6, 1.0);
    pub const TEXT_FAINT: Rgba = Rgba::hex(0x6E6E73, 1.0);
    pub const ACCENT: Rgba = Rgba::hex(0x0A84FF, 1.0);
    pub const ACCENT_TEXT: Rgba = Rgba::hex(0xFFFFFF, 1.0);
    pub const CONTROL_BG: Rgba = Rgba::hex(0xFFFFFF, 0.09);
    pub const CONTROL_BG_HOVER: Rgba = Rgba::hex(0xFFFFFF, 0.14);
    pub const TOGGLE_OFF: Rgba = Rgba::hex(0x39393F, 1.0);
    pub const KNOB: Rgba = Rgba::hex(0xFFFFFF, 1.0);
    pub const POPUP_BG: Rgba = Rgba::hex(0x222228, 0.96);
    pub const DANGER: Rgba = Rgba::hex(0xFF453A, 1.0);
    pub const OK: Rgba = Rgba::hex(0x32D74B, 1.0);
    pub const CLOSE_HOVER: Rgba = Rgba::hex(0xFF5F57, 1.0);
}

/// Ask Neux panel + Smart OCR toast (logical px).
pub mod ask_layout {
    use super::PillGeometry;

    /// OCR result toast shown as a compact pill (text preview + actions).
    pub const PILL_OCR_TOAST: PillGeometry = PillGeometry {
        width: 344.0,
        height: 84.0,
        corner_radius: 22.0,
    };
    pub const OCR_PREVIEW_MAX_CHARS: usize = 90;
    /// Toast auto-dismiss (seconds): success / failure.
    pub const OCR_TOAST_OK_SECS: u64 = 12;
    pub const OCR_TOAST_ERR_SECS: u64 = 5;

    pub const PAD: f32 = 16.0;
    pub const TAB_H: f32 = 22.0;
    pub const TAB_ASK_W: f32 = 48.0;
    pub const TAB_TRANSLATE_W: f32 = 76.0;
    pub const CLOSE_W: f32 = 26.0;
    pub const FIELD_TOP: f32 = 44.0;
    pub const FIELD_H: f32 = 30.0;
    pub const SUB_TOP: f32 = 80.0;
    pub const SUB_H: f32 = 22.0;
    pub const BODY_TOP: f32 = 108.0;
    pub const BODY_BOTTOM_PAD: f32 = 14.0;
    pub const LINE_H: f32 = 17.0;
    pub const COL_GAP: f32 = 12.0;
    pub const CHIP_W: f32 = 120.0;
    /// Max chat turns kept as model context.
    pub const HISTORY_MAX: usize = 12;
    pub const CONTEXT_PREVIEW_CHARS: usize = 70;
}

// ---- D2 ---- compact island + transient overlays (design-spec §6/§7)
pub mod compact_layout {
    /// Side inset of compact content.
    pub const INSET: f32 = 10.0;
    /// Leading visual box (album art / activity icon).
    pub const LEADING: f32 = 20.0;
    pub const ART_RADIUS: f32 = 5.0;
    pub const GAP: f32 = 6.0;
    pub const RING_R: f32 = 6.0;
    pub const RING_W: f32 = 2.0;
    pub const HUD_BAR_H: f32 = 6.0;
    /// HUD/popup icon pop starts at this scale and springs to 1 with overshoot.
    pub const POP_FROM: f32 = 0.6;
    /// Cross-dissolve: incoming/outgoing compact content scales from/to this.
    pub const DISSOLVE_SCALE: f32 = 0.9;
    pub const EQ_MAX_H: f32 = 12.0;
    /// Equalizer bars pick a new pseudo-random target this often (seconds).
    pub const EQ_STEP_SECS: f32 = 0.12;
    pub const EQ_MIN_LEVEL: f32 = 0.2;
    pub const LYRIC_SLIDE: f32 = 10.0;
    pub const LYRIC_PREV_ALPHA: f32 = 0.35;
    /// Round control (peek / toast) diameter and gap.
    pub const BTN: f32 = 28.0;
    pub const BTN_GAP: f32 = 4.0;
    pub const PRESS_SCALE: f32 = 0.90;
    /// Album accent: saturation boost and HSV value clamp.
    pub const ACCENT_SAT_BOOST: f32 = 1.35;
    pub const ACCENT_VAL_MIN: f32 = 0.70;
}

// ---- D3 ----
/// Expanded pages 1-4 layout (design-spec §6): 20 px insets, 56 px leading visual, 40 px round
/// controls, 4 px tracks, 32 px borderless list rows.
pub mod expanded_layout {
    pub const PAD: f32 = 16.0;
    pub const ART: f32 = 48.0;
    pub const ART_RADIUS: f32 = 9.0;
    pub const CTRL: f32 = 34.0;
    pub const CTRL_GAP: f32 = 12.0;
    /// Button scale while pressed.
    pub const PRESS_SCALE: f32 = 0.90;
    pub const TRACK_H: f32 = 4.0;
    pub const CAPTION_H: f32 = 14.0;
    pub const ROW_H: f32 = 28.0;
    pub const ROW_RADIUS: f32 = 9.0;
    pub const LIST_ICON: f32 = 13.0;
    /// Visible rows of the shelf-clipboard list (design-spec: max 4-5).
    pub const CLIP_ROWS: usize = 5;
    /// Visible rows of the to-do list.
    pub const TODO_ROWS: usize = 4;
    /// Music title marquee: 30 px/s, 1.5 s pause at both ends.
    pub const MARQUEE_SPEED: f32 = 30.0;
    pub const MARQUEE_PAUSE: f32 = 1.5;
    /// Lyrics: new line slides up this far while crossfading; the old one rests at 35%.
    pub const LYRIC_SLIDE: f32 = 10.0;
    pub const LYRIC_PREV_ALPHA: f32 = 0.35;
    pub const LYRIC_LINE_H: f32 = 17.0;
    pub const SEG_H: f32 = 22.0;
    pub const SEG_W: f32 = 80.0;
    pub const SMALL_BTN: f32 = 22.0;
    /// Shelf item tiles.
    pub const TILE_W: f32 = 80.0;
    pub const TILE_H: f32 = 94.0;
    pub const TILE_GAP: f32 = 8.0;
    pub const TILE_RADIUS: f32 = 14.0;
    pub const TILE_ICON: f32 = 32.0;
    /// Focus ring (leading visual): diameter 48.
    pub const RING_R: f32 = 21.5;
    pub const RING_W: f32 = 4.5;
    pub const FOCUS_DOT: f32 = 7.0;
    pub const CHECK: f32 = 16.0;
}
// ---- D4 ----

/// Expanded pages 5-8 + Ask Neux in the Dynamic Island language (design-spec §6): 20 px insets,
/// 32 px borderless list rows, 40 px round controls, 56 px leading tiles, 4 px tracks.
pub mod d4_layout {
    pub const INSET: f32 = 16.0;
    pub const ROW_H: f32 = 28.0;
    pub const ROW_ICON: f32 = 13.0;
    pub const ROW_RADIUS: f32 = 9.0;
    pub const MAX_ROWS: usize = 5;
    pub const CTRL_D: f32 = 34.0;
    pub const CTRL_GAP: f32 = 10.0;
    pub const TRACK_H: f32 = 4.0;
    pub const TILE: f32 = 48.0;
    pub const TILE_ICON: f32 = 24.0;
    pub const WIDGET_RADIUS: f32 = 18.0;
    pub const RING_W: f32 = 5.0;
    /// Ask Neux.
    pub const ASK_FIELD_H: f32 = 30.0;
    pub const ASK_CHIP_H: f32 = 24.0;
    pub const ASK_ROW_ICON: f32 = 20.0;
}

/// Settings window (iPadOS 26 / macOS Tahoe Dark Liquid Glass tokens).
pub mod settings_d4 {
    use super::Rgba;

    pub const CONTENT_BG: Rgba = Rgba::hex(0x000000, 1.0);
    pub const SIDEBAR_BG: Rgba = Rgba::hex(0x1C1C22, 1.0);
    pub const TOGGLE_ON: Rgba = Rgba::hex(0x30D158, 1.0);
    pub const SEG_CAPSULE: Rgba = Rgba::hex(0xFFFFFF, 0.20);
    pub const SIDEBAR_ICON: f32 = 13.5;
    pub const PREVIEW_H: f32 = 96.0;
    /// Backdrop behind the live shape preview (the real island is black on the user's wallpaper).
    pub const PREVIEW_BACKDROP: Rgba = Rgba::hex(0x3A3A3C, 1.0);
    /// Floating sidebar glass surface fill over DWM Acrylic.
    pub const SIDEBAR_GLASS_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.055);
    /// Inset Grouped List card fill (`#1C1C22` at 82% alpha over DWM Acrylic).
    pub const CARD_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.065);
    /// macOS / iPadOS traffic light colors.
    pub const TRAFFIC_CLOSE: Rgba = Rgba::hex(0xFF5F57, 1.0);
    pub const TRAFFIC_MIN: Rgba = Rgba::hex(0xFEBC2E, 1.0);
}

/// Page indicator (design-spec §6 + D5 icon dock).
pub mod indicator_layout {
    pub const DOT: f32 = 6.0;
    pub const GAP: f32 = 6.0;
    /// Plain-dot active stretch width (page icons off).
    pub const ACTIVE_W: f32 = 16.0;
    /// Active capsule with the page icon inside (page icons on).
    pub const CAPSULE_W: f32 = 22.0;
    pub const CAPSULE_H: f32 = 14.0;
    /// Row center distance from the shell bottom.
    pub const BOTTOM: f32 = 16.0;
    /// Hover-hold iOS 26 Liquid Glass Floating Dock.
    pub const DOCK_H: f32 = 28.0;
    pub const DOCK_SLOT: f32 = 31.0;
    pub const DOCK_PAD: f32 = 10.0;
    pub const DOCK_STAGGER_SECS: f32 = 0.016;
    pub const DOCK_ICON_FROM: f32 = 0.65;
    pub const DOCK_INACTIVE_ALPHA: f32 = 0.52;
    /// Pointer rest time on the indicator before the dock opens (snappy 120 ms).
    pub const HOLD_MS: u32 = 120;
    pub const CAPTION_H: f32 = 22.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_height_covers_all_ten_pages_and_fits_active_region() {
        assert_eq!(PAGE_IDS.len(), 10);
        for id in PAGE_IDS {
            let h = page_height(id);
            assert!(
                (140.0..=240.0).contains(&h),
                "unexpected page_height({id}) = {h}"
            );
            assert!(h + FLOATING_TOP_OFFSET <= MAX_ACTIVE_LOGICAL_H);
        }
        assert_eq!(page_height("music"), 190.0);
        assert_eq!(page_height("shortcuts"), 192.0);
        assert_eq!(page_height("shelf"), 194.0);
        assert_eq!(page_height("notes"), 194.0);
        assert_eq!(page_height("pomodoro"), 186.0);
        assert_eq!(page_height("todo"), 202.0);
        assert_eq!(page_height("water"), 186.0);
        assert_eq!(page_height("today"), 192.0);
        assert_eq!(page_height("widgets"), 190.0);
        assert_eq!(page_height("prayer"), 192.0);
        assert_eq!(page_height("unknown"), PILL_EXPANDED.height + 16.0);
        assert_eq!(PILL_COMPACT_MEDIA.width, 208.0);
        assert!(PILL_EXPANDED_LYRICS_W <= MAX_ACTIVE_LOGICAL_W);
        assert!(page_height("music") + MUSIC_LYRIC_EXTRA + FLOATING_TOP_OFFSET <= MAX_ACTIVE_LOGICAL_H);
        assert!(page_height("music") + MUSIC_PLAIN_LYRIC_EXTRA + FLOATING_TOP_OFFSET <= MAX_ACTIVE_LOGICAL_H);
        assert!(ASK_PANEL_H + FLOATING_TOP_OFFSET <= MAX_ACTIVE_LOGICAL_H);
    }

    #[test]
    fn type_ramp_has_no_text_below_11px() {
        for style in TextStyle::ALL {
            assert!(style.token().size >= 11.0, "{style:?} below 11 px");
        }
    }

    #[test]
    fn pill_compact_stays_full_capsule_and_expanded_is_compact_452_wide() {
        let notch_idle = PILL_COMPACT_IDLE.for_style(true);
        assert_eq!((notch_idle.width, notch_idle.height), (196.0, 32.0));
        let pill_idle = PILL_COMPACT_IDLE.for_style(false);
        assert_eq!((pill_idle.width, pill_idle.height), (196.0, 34.0));
        assert!((pill_idle.corner_radius - pill_idle.height * 0.5).abs() < 0.01);
        assert_eq!(PILL_EXPANDED.width, 452.0);
    }

    #[test]
    fn lyric_mode_width_exact_and_clamped() {
        assert_eq!(LYRIC_W_MIN, PILL_COMPACT_MEDIA.width);
        // Short / zero / negative widths clamp to LYRIC_W_MIN (208).
        assert_eq!(lyric_mode_width(0.0, 80.0), LYRIC_W_MIN);
        assert_eq!(lyric_mode_width(-20.0, 0.0), LYRIC_W_MIN);
        assert_eq!(lyric_mode_width(100.0, 80.0), LYRIC_W_MIN);
        assert_eq!(lyric_mode_width(128.0, 80.0), LYRIC_W_MIN);
        // Mid widths track exact continuous text + chrome width (ceiled to integer px).
        assert_eq!(lyric_mode_width(128.2, 80.0), 209.0);
        assert_eq!(lyric_mode_width(161.0, 80.0), 241.0);
        assert_eq!(lyric_mode_width(184.4, 80.0), 265.0);
        assert_eq!(lyric_mode_width(240.0, 80.0), 320.0);
        // Huge widths clamp to LYRIC_W_MAX (480).
        assert_eq!(lyric_mode_width(600.0, 80.0), LYRIC_W_MAX);
        assert_eq!(lyric_mode_width(400.0, 80.0), LYRIC_W_MAX);
    }

    #[test]
    fn glass_style_parse_and_alpha_ranges() {
        assert_eq!(GlassStyle::parse("regular"), GlassStyle::Regular);
        assert_eq!(GlassStyle::parse("clear"), GlassStyle::Clear);
        assert_eq!(GlassStyle::parse("CLEAR"), GlassStyle::Clear);
        assert_eq!(GlassStyle::parse("unknown"), GlassStyle::Regular);
        assert_eq!(GlassStyle::Regular.as_str(), "regular");
        assert_eq!(GlassStyle::Clear.as_str(), "clear");

        // Monotonic alpha within expected bounds; Clear is always more translucent than Regular.
        let r0 = GlassStyle::Regular.base_alpha(0);
        let r85 = GlassStyle::Regular.base_alpha(85);
        let r100 = GlassStyle::Regular.base_alpha(100);
        let c0 = GlassStyle::Clear.base_alpha(0);
        let c85 = GlassStyle::Clear.base_alpha(85);
        let c100 = GlassStyle::Clear.base_alpha(100);
        assert!((r0 - liquid_glass::REGULAR_ALPHA_MIN).abs() < 1e-5);
        assert!((r100 - liquid_glass::REGULAR_ALPHA_MAX).abs() < 1e-5);
        assert!((c0 - liquid_glass::CLEAR_ALPHA_MIN).abs() < 1e-5);
        assert!((c100 - liquid_glass::CLEAR_ALPHA_MAX).abs() < 1e-5);
        assert!(r0 < r85 && r85 < r100);
        assert!(c0 < c85 && c85 < c100);
        assert!(c85 < r85);
        // Out-of-range tint clamps to 100.
        assert!((GlassStyle::Regular.base_alpha(200) - r100).abs() < 1e-5);
    }

    #[test]
    fn liquid_glass_reduced_transparency_falls_back_opaque() {
        let opaque_reg = liquid_glass::resolved_shell_fill(false, GlassStyle::Regular, 0);
        let opaque_clr = liquid_glass::resolved_shell_fill(false, GlassStyle::Clear, 0);
        assert_eq!(opaque_reg.a, 1.0);
        assert_eq!(opaque_clr.a, 1.0);
        assert_eq!(opaque_reg.r, 0.0);
        assert_eq!(opaque_clr.r, 0.0);

        let glass_clr = liquid_glass::resolved_shell_fill(true, GlassStyle::Clear, 50);
        assert!(glass_clr.a < 0.10 && glass_clr.a > 0.0);
    }

    /// Glass must keep its labels readable over any desktop, black to white.
    #[test]
    fn clear_glass_keeps_text_readable_on_any_desktop() {
        for id in ["obsidian", "frost", "midnight", "custom"] {
            let theme = NotchTheme::resolve(id, "#60a5fa");
            for desktop in (0..=10).map(|i| i as f32 / 10.0) {
                let [seen, ..] = liquid_glass::through_veil([desktop; 3], theme.is_light);
                for style in [GlassStyle::Regular, GlassStyle::Clear] {
                    for tint in [0, 50, 100] {
                        let over = |under: Rgba, c: Rgba, a: f32| mix_rgba(under, c, a).with_alpha(1.0);
                        let fill = liquid_glass::resolved_shell_fill_for_theme(&theme, true, style, tint);
                        let frost = match style {
                            GlassStyle::Regular => theme.frost_alpha_regular,
                            GlassStyle::Clear => theme.frost_alpha_clear,
                        };
                        let bg = over(Rgba::new(seen, seen, seen, 1.0), fill, fill.a);
                        let bg = over(bg, theme.frost_tint, frost);
                        let cr = contrast_ratio(theme.text_primary, bg);
                        assert!(cr >= 4.5, "{id} {style:?} tint {tint} over {desktop}: {cr:.2}");
                    }
                }
            }
        }
    }

    /// Light glass must not turn into a white sheet over a coloured desktop, at any tint.
    #[test]
    fn light_glass_keeps_the_colours_behind_it() {
        let theme = NotchTheme::resolve("frost", "#60a5fa");
        for c in [[0.9f32, 0.5, 0.2], [0.3, 0.6, 0.9], [0.4, 0.75, 0.4]] {
            let spread = |c: [f32; 3]| c.into_iter().fold(0.0, f32::max) - c.into_iter().fold(1.0, f32::min);
            for style in [GlassStyle::Regular, GlassStyle::Clear] {
                let fill = liquid_glass::resolved_shell_fill_for_theme(&theme, true, style, 100);
                let kept = spread(liquid_glass::through_veil(c, true)) * (1.0 - fill.a) / spread(c);
                assert!(kept > 0.6, "{c:?} {style:?} keeps {kept:.2}");
            }
        }
    }

    #[test]
    fn neutral_glass_follows_the_desktop_and_coloured_glass_keeps_its_theme() {
        let light = |id, over| NotchTheme::resolve_over(id, "#60a5fa", over).is_light;
        for id in ["obsidian", "frost"] {
            assert!(light(id, Some(true)) && !light(id, Some(false)), "{id}");
        }
        assert!(!light("obsidian", None) && light("frost", None));
        assert!(!light("midnight", Some(true)) && !light("custom", Some(true)));
    }

    #[test]
    fn notch_themes_resolve_distinct_high_contrast_palettes() {
        let obs = NotchTheme::resolve("obsidian", "#60a5fa");
        let frost = NotchTheme::resolve("frost", "#60a5fa");
        let mid = NotchTheme::resolve("midnight", "#60a5fa");
        let cust = NotchTheme::resolve("custom", "#ff375f");

        assert_eq!(obs.id, NotchThemeId::Obsidian);
        assert_eq!(frost.id, NotchThemeId::Frost);
        assert_eq!(mid.id, NotchThemeId::Midnight);
        assert_eq!(cust.id, NotchThemeId::Custom);

        // Frost must be light frosted silver-white with dark ink; the others are dark with light ink.
        assert!(frost.is_light);
        assert!(!obs.is_light && !mid.is_light && !cust.is_light);
        assert!(relative_luminance(frost.solid_bg) > 0.75);
        assert!(relative_luminance(frost.text_primary) < 0.05);

        // Midnight has clear blue dominance over Obsidian; Custom has clear red dominance for #ff375f.
        assert!(mid.solid_bg.b > mid.solid_bg.r + 0.08);
        assert!(mid.solid_bg != obs.solid_bg);
        assert!(cust.solid_bg.r > cust.solid_bg.b + 0.05);
        assert!(cust.neutral_rim.r > 0.8 && cust.neutral_rim.a >= 0.45);
        assert_ne!(obs.glass_regular_bg, mid.glass_regular_bg);
        assert_ne!(obs.glass_regular_bg, frost.glass_regular_bg);
        assert_ne!(obs.glass_regular_bg, cust.glass_regular_bg);

        // All 4 themes pass WCAG AAA (>= 7:1) for primary text on solid background.
        for t in [obs, frost, mid, cust] {
            let cr = contrast_ratio(t.text_primary, t.solid_bg);
            assert!(cr >= 7.0, "theme {:?} primary text contrast too low: {cr:.2}", t.id);
        }
    }

    #[test]
    fn custom_theme_handles_extreme_and_invalid_hex_safely() {
        let black = NotchTheme::resolve("custom", "#000000");
        let white = NotchTheme::resolve("custom", "#FFFFFF");
        let invalid = NotchTheme::resolve("custom", "not-a-hex");

        // Primary text remains high-contrast even for #000000 and #FFFFFF custom accents.
        assert!(contrast_ratio(black.text_primary, black.solid_bg) >= 7.0);
        assert!(contrast_ratio(white.text_primary, white.solid_bg) >= 7.0);
        // Accent itself stays legible on dark shell (never invisible black).
        assert!(relative_luminance(black.accent) >= 0.14);
        // Invalid hex falls back cleanly to default blue (#0A84FF).
        assert!(invalid.accent.b > invalid.accent.r);

        // Frost with #FFFFFF accent darkens accent so it stays legible on light glass.
        let frost_white = NotchTheme::resolve("frost", "#FFFFFF");
        assert!(relative_luminance(frost_white.accent) < 0.35);
    }

    #[test]
    fn pill_corner_radius_scale_clamps_and_applies() {
        let base = PILL_EXPANDED.for_style(true);
        let sharper = base.with_radius_scale(0.5);
        let rounder = base.with_radius_scale(1.5);
        let nan_safe = base.with_radius_scale(f32::NAN);
        assert!((sharper.corner_radius - base.corner_radius * 0.5).abs() < 0.01);
        assert!((rounder.corner_radius - base.corner_radius * 1.5).abs() < 0.01);
        assert!((nan_safe.corner_radius - base.corner_radius).abs() < 0.01);
        assert!(base.with_radius_scale(10.0).corner_radius <= base.height * 0.5);
    }

    #[test]
    fn resolved_shell_fill_for_theme_distinguishes_glass_and_solid() {
        let frost = NotchTheme::resolve("frost", "#60a5fa");
        let frost_glass = liquid_glass::resolved_shell_fill_for_theme(&frost, true, GlassStyle::Regular, 85);
        let frost_solid = liquid_glass::resolved_shell_fill_for_theme(&frost, false, GlassStyle::Regular, 85);
        assert!(frost_glass.a < 0.5);
        assert_eq!(frost_solid.a, 1.0);
        assert!(relative_luminance(frost_glass) > 0.75);
    }
}
