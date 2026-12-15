//! Centralized visual design tokens for XarrIsland's native Direct2D / DirectWrite renderer.
//! Dimensions and geometry follow Nusa 1.3.4 verified constants and Apple HIG contrast/craft standards.

/// Logical overlay canvas size (verified from Nusa 1.3.4).
pub const CANVAS_LOGICAL_W: f32 = 740.0;
pub const CANVAS_LOGICAL_H: f32 = 320.0;

/// Maximum active hit-test region clamped inside the canvas (verified from Nusa 1.3.4).
pub const MAX_ACTIVE_LOGICAL_W: f32 = 704.0;
pub const MAX_ACTIVE_LOGICAL_H: f32 = 318.0;

/// Floating style top margin in logical px (verified from Nusa 1.3.4).
pub const FLOATING_TOP_OFFSET: f32 = 10.0;

/// Classic style concave ear curve radius in logical px.
pub const CLASSIC_EAR_RADIUS: f32 = 12.0;

/// Pill dimensions by state (logical px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillGeometry {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
}

pub const PILL_MINIMAL: PillGeometry = PillGeometry {
    width: 124.0,
    height: 28.0,
    corner_radius: 14.0,
};

pub const PILL_COMPACT_IDLE: PillGeometry = PillGeometry {
    width: 214.0,
    height: 36.0,
    corner_radius: 18.0,
};

pub const PILL_COMPACT_MEDIA: PillGeometry = PillGeometry {
    width: 268.0,
    height: 36.0,
    corner_radius: 18.0,
};

pub const PILL_COMPACT_LYRICS: PillGeometry = PillGeometry {
    width: 344.0,
    height: 36.0,
    corner_radius: 18.0,
};

pub const PILL_HUD: PillGeometry = PillGeometry {
    width: 248.0,
    height: 44.0,
    corner_radius: 22.0,
};

/// System popup pill (Battery / Wi-Fi / Bluetooth): title left, subtitle right.
pub const PILL_POPUP: PillGeometry = PillGeometry {
    width: 304.0,
    height: 44.0,
    corner_radius: 22.0,
};

/// Rubber-band overshoot: initial width velocity (px/s) kicked into the HUD bounce spring.
pub const HUD_BOUNCE_VELOCITY: f32 = 260.0;

pub const PILL_PEEK: PillGeometry = PillGeometry {
    width: 320.0,
    height: 52.0,
    corner_radius: 24.0,
};

pub const PILL_EXPANDED: PillGeometry = PillGeometry {
    width: 440.0,
    height: 276.0,
    corner_radius: 28.0,
};

/// Reminder peek (task / water): title line + action buttons.
pub const PILL_REMINDER: PillGeometry = PillGeometry {
    width: 400.0,
    height: 66.0,
    corner_radius: 26.0,
};

/// Shared page chrome (logical px).
pub mod page_layout {
    pub const PAD: f32 = 18.0;
    pub const BTN_H: f32 = 26.0;
    pub const BTN_W: f32 = 58.0;
    pub const ROW_H: f32 = 24.0;
    pub const FIELD_H: f32 = 28.0;
    pub const FIELD_RADIUS: f32 = 14.0;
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
    pub const LIST_W: f32 = 196.0;
    pub const COL_GAP: f32 = 12.0;
    pub const CHECK_R: f32 = 6.5;
    pub const MAX_ROWS: usize = 5;
    pub const CAL_HEADER_H: f32 = 22.0;
    pub const MONTH_ROW_H: f32 = 19.0;
    pub const WEEK_ROW_H: f32 = 25.0;
    pub const TITLE_MAX_CHARS: usize = 26;
    pub const WEEK_TEXT_MAX_CHARS: usize = 24;
}

/// Water page.
pub mod water_layout {
    pub const BAR_W: f32 = 54.0;
    pub const BAR_H: f32 = 132.0;
    pub const BTN_W: f32 = 92.0;
    pub const BTN_H: f32 = 30.0;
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
#[derive(Debug, Clone, Copy)]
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

    /// Solid obsidian fallback background (#0B0C10).
    pub const OBSIDIAN_SOLID: Rgba = Rgba::hex(0x0B0C10, 0.96);
    /// Frosted glass tint overlay over WinRT HostBackdropBrush.
    pub const GLASS_TINT_BASE: Rgba = Rgba::hex(0x0E1016, 0.62);
    /// Subtle inner surface card for expanded controls.
    pub const SURFACE_ELEVATED: Rgba = Rgba::hex(0xFFFFFF, 0.075);
    pub const SURFACE_ELEVATED_HOVER: Rgba = Rgba::hex(0xFFFFFF, 0.13);

    /// Crisp 1px specular hairline border (top-edge brighter for Apple Liquid Glass craft).
    pub const BORDER_HAIRLINE: Rgba = Rgba::hex(0xFFFFFF, 0.11);
    pub const BORDER_SPECULAR_TOP: Rgba = Rgba::hex(0xFFFFFF, 0.22);

    /// Primary & secondary text (high contrast on obsidian).
    pub const TEXT_PRIMARY: Rgba = Rgba::hex(0xF8FAFC, 0.96);
    pub const TEXT_SECONDARY: Rgba = Rgba::hex(0xCBD5E1, 0.72);
    pub const TEXT_MUTED: Rgba = Rgba::hex(0x94A3B8, 0.56);

    /// Accent & semantic colors.
    pub const ACCENT_BLUE: Rgba = Rgba::hex(0x60A5FA, 1.0);
    pub const ACCENT_GREEN: Rgba = Rgba::hex(0x34D399, 1.0);
    pub const ACCENT_AMBER: Rgba = Rgba::hex(0xFBBF24, 1.0);
    pub const ACCENT_ROSE: Rgba = Rgba::hex(0xFB7185, 1.0);

    /// Equalizer bar color.
    pub const EQ_BAR_ACTIVE: Rgba = Rgba::hex(0x60A5FA, 0.95);
    pub const EQ_BAR_IDLE: Rgba = Rgba::hex(0x94A3B8, 0.45);

    /// Page dots.
    pub const DOT_ACTIVE: Rgba = Rgba::hex(0xF8FAFC, 0.95);
    pub const DOT_INACTIVE: Rgba = Rgba::hex(0xFFFFFF, 0.28);

    /// Segmented-toggle selected segment and drop-zone glow.
    pub const SEGMENT_ACTIVE: Rgba = Rgba::hex(0xFFFFFF, 0.22);
    pub const DROP_ZONE_FILL: Rgba = Rgba::hex(0x60A5FA, 0.14);
    pub const DROP_ZONE_STROKE: Rgba = Rgba::hex(0x60A5FA, 0.85);

    /// Progress track & fill.
    pub const TRACK_BG: Rgba = Rgba::hex(0xFFFFFF, 0.14);
    pub const TRACK_FILL: Rgba = Rgba::hex(0xF8FAFC, 0.92);

    /// Page accents: focus phases, break, water.
    pub const FOCUS_RING: Rgba = Rgba::hex(0xFB7185, 1.0);
    pub const BREAK_RING: Rgba = Rgba::hex(0x34D399, 1.0);
    pub const WATER_FILL: Rgba = Rgba::hex(0x38BDF8, 1.0);
    /// Text field surface + focus outline + caret.
    pub const FIELD_BG: Rgba = Rgba::hex(0xFFFFFF, 0.10);
    pub const FIELD_FOCUS_STROKE: Rgba = Rgba::hex(0x60A5FA, 0.9);
    pub const CARET: Rgba = Rgba::hex(0xF8FAFC, 0.95);
    /// Calendar highlights.
    pub const CAL_TODAY: Rgba = Rgba::hex(0x60A5FA, 0.9);
    pub const CAL_SELECTED: Rgba = Rgba::hex(0xFFFFFF, 0.2);
}

/// DirectWrite typography scale (logical px / DIPs).
pub mod typography {
    pub const FONT_FAMILY: &str = "Segoe UI";
    pub const CLOCK_SIZE: f32 = 13.0;
    pub const DATE_SIZE: f32 = 11.5;
    pub const COMPACT_TITLE_SIZE: f32 = 12.0;
    pub const COMPACT_LYRICS_SIZE: f32 = 12.0;
    pub const EXPANDED_TITLE_SIZE: f32 = 15.0;
    pub const EXPANDED_SUBTITLE_SIZE: f32 = 12.5;
    pub const CAPTION_SIZE: f32 = 11.0;
    pub const HUD_LABEL_SIZE: f32 = 12.5;
    /// Big numerals (Pomodoro mm:ss, water litres).
    pub const DISPLAY_SIZE: f32 = 30.0;
}

// ---- Milestone C2 (Pages 6-8): Today / Widgets Hub / Prayer layouts ----

/// Today page (notifications | This Week), logical px.
pub mod today_layout {
    pub const TOP_PAD: f32 = 2.0;
    pub const COL_GAP: f32 = 12.0;
    pub const HEADER_H: f32 = 22.0;
    pub const CLEAR_W: f32 = 46.0;
    pub const ROW_H: f32 = 34.0;
    pub const ROW_GAP: f32 = 4.0;
    pub const ROW_RADIUS: f32 = 10.0;
    pub const TEXT_MAX_CHARS: usize = 30;
    pub const AGENDA_MAX_LINES: usize = 12;
}

/// Widgets Hub (2 slot cards), logical px.
pub mod widgets_layout {
    pub const SLOT_GAP: f32 = 10.0;
    pub const CARD_RADIUS: f32 = 18.0;
    pub const CARD_PAD: f32 = 14.0;
    pub const BIG_H: f32 = 26.0;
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

    pub const WIN_W: f32 = 654.0;
    pub const WIN_H: f32 = 584.0;
    pub const WIN_RADIUS: f32 = 12.0;
    pub const TITLEBAR_H: f32 = 48.0;
    pub const SIDEBAR_W: f32 = 172.0;
    pub const SIDEBAR_ITEM_H: f32 = 32.0;
    pub const SIDEBAR_PAD: f32 = 10.0;
    pub const PAD: f32 = 24.0;
    pub const SCROLLBAR_W: f32 = 4.0;
    pub const HEADER_H: f32 = 56.0;
    pub const ROW_H: f32 = 46.0;
    pub const PAGE_ROW_H: f32 = 38.0;
    pub const KEY_ROW_H: f32 = 92.0;
    pub const INFO_ROW_H: f32 = 26.0;
    pub const TOGGLE_W: f32 = 44.0;
    pub const TOGGLE_H: f32 = 26.0;
    pub const SLIDER_W: f32 = 168.0;
    pub const SLIDER_LABEL_W: f32 = 52.0;
    pub const SLIDER_H: f32 = 26.0;
    pub const SLIDER_TRACK_H: f32 = 4.0;
    pub const SLIDER_KNOB_R: f32 = 8.0;
    pub const SEG_MAX_W: f32 = 264.0;
    pub const SEG_H: f32 = 30.0;
    pub const DROP_W: f32 = 210.0;
    pub const DROP_H: f32 = 30.0;
    pub const DROP_OPT_H: f32 = 30.0;
    pub const TEXT_W: f32 = 240.0;
    pub const TEXT_H: f32 = 30.0;
    pub const BUTTON_W: f32 = 76.0;
    pub const BUTTON_H: f32 = 30.0;
    pub const CTL_RADIUS: f32 = 8.0;
    pub const CLOSE_BTN: f32 = 32.0;

    pub const FONT_BODY: f32 = 13.0;
    pub const FONT_SMALL: f32 = 11.5;
    pub const FONT_TITLE: f32 = 22.0;

    pub const BG: Rgba = Rgba::hex(0x1C1C1E, 1.0);
    pub const TITLEBAR_BG: Rgba = Rgba::hex(0x232326, 1.0);
    pub const SIDEBAR_BG: Rgba = Rgba::hex(0x18181A, 1.0);
    pub const SIDEBAR_SEL: Rgba = Rgba::hex(0xFFFFFF, 0.10);
    pub const HOVER: Rgba = Rgba::hex(0xFFFFFF, 0.06);
    pub const SEPARATOR: Rgba = Rgba::hex(0xFFFFFF, 0.08);
    pub const TEXT: Rgba = Rgba::hex(0xF5F5F7, 1.0);
    pub const TEXT_DIM: Rgba = Rgba::hex(0xA1A1A6, 1.0);
    pub const TEXT_FAINT: Rgba = Rgba::hex(0x6E6E73, 1.0);
    pub const ACCENT: Rgba = Rgba::hex(0x0A84FF, 1.0);
    pub const ACCENT_TEXT: Rgba = Rgba::hex(0xFFFFFF, 1.0);
    pub const CONTROL_BG: Rgba = Rgba::hex(0xFFFFFF, 0.09);
    pub const CONTROL_BG_HOVER: Rgba = Rgba::hex(0xFFFFFF, 0.14);
    pub const CONTROL_STROKE: Rgba = Rgba::hex(0xFFFFFF, 0.12);
    pub const TOGGLE_OFF: Rgba = Rgba::hex(0x48484A, 1.0);
    pub const KNOB: Rgba = Rgba::hex(0xFFFFFF, 1.0);
    pub const POPUP_BG: Rgba = Rgba::hex(0x2C2C2E, 1.0);
    pub const DANGER: Rgba = Rgba::hex(0xFF453A, 1.0);
    pub const OK: Rgba = Rgba::hex(0x32D74B, 1.0);
    pub const CLOSE_HOVER: Rgba = Rgba::hex(0xFF453A, 0.85);
}

/// Ask Xarr panel + Smart OCR toast (logical px).
pub mod ask_layout {
    use super::PillGeometry;

    /// OCR result toast shown as a compact pill (text preview + actions).
    pub const PILL_OCR_TOAST: PillGeometry = PillGeometry {
        width: 400.0,
        height: 96.0,
        corner_radius: 26.0,
    };
    pub const OCR_PREVIEW_MAX_CHARS: usize = 90;
    /// Toast auto-dismiss (seconds): success / failure.
    pub const OCR_TOAST_OK_SECS: u64 = 12;
    pub const OCR_TOAST_ERR_SECS: u64 = 5;

    pub const PAD: f32 = 18.0;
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
    pub const SCROLL_W: f32 = 3.0;
    /// Max chat turns kept as model context.
    pub const HISTORY_MAX: usize = 12;
    pub const CONTEXT_PREVIEW_CHARS: usize = 70;
}
