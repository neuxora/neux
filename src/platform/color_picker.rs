//! Screen Color Picker (Eyedropper) — Milestone I
//!
//! Samples the pixel under the current cursor position via Win32 GDI
//! (`GetCursorPos` + `GetDC(None)` + `GetPixel` + `ReleaseDC`), formats
//! `#RRGGBB` and `rgb(R, G, B)`, computes WCAG 2.1 relative luminance for
//! swatch foreground contrast, and optionally copies the hex color to the
//! Windows clipboard.

/// A sampled screen pixel with formatted color representations and screen coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorSample {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    pub rgb_text: String,
    pub x: i32,
    pub y: i32,
}

impl ColorSample {
    /// Construct a [`ColorSample`] from 8-bit RGB channels and screen coordinates.
    pub fn from_rgb(r: u8, g: u8, b: u8, x: i32, y: i32) -> Self {
        Self {
            r,
            g,
            b,
            hex: format!("#{r:02X}{g:02X}{b:02X}"),
            rgb_text: format!("rgb({r}, {g}, {b})"),
            x,
            y,
        }
    }

    /// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
    pub fn relative_luminance(&self) -> f64 {
        let r = srgb_to_linear(self.r);
        let g = srgb_to_linear(self.g);
        let b = srgb_to_linear(self.b);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Returns `true` when dark text provides higher WCAG contrast over this
    /// color swatch than white text (`L > sqrt(1.05 * 0.05) - 0.05 ≈ 0.179`).
    pub fn is_light(&self) -> bool {
        self.relative_luminance() > 0.179
    }
}

fn srgb_to_linear(channel: u8) -> f64 {
    let s = channel as f64 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Win32 `CLR_INVALID` sentinel returned by `GetPixel` on failure.
pub const CLR_INVALID: u32 = 0xFFFF_FFFF;

/// Unpack a Win32 `COLORREF` (`0x00BBGGRR`) into `(r, g, b)`.
/// Returns `None` for `CLR_INVALID` (`0xFFFF_FFFF`).
pub fn unpack_colorref(colorref: u32) -> Option<(u8, u8, u8)> {
    if colorref == CLR_INVALID {
        return None;
    }
    let r = (colorref & 0xFF) as u8;
    let g = ((colorref >> 8) & 0xFF) as u8;
    let b = ((colorref >> 16) & 0xFF) as u8;
    Some((r, g, b))
}

/// Sample the screen pixel currently under the mouse cursor.
#[cfg(windows)]
pub fn sample_cursor_color() -> Option<ColorSample> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        let hdc = GetDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let raw = GetPixel(hdc, pt.x, pt.y);
        let _ = ReleaseDC(None, hdc);

        let (r, g, b) = unpack_colorref(raw.0)?;
        Some(ColorSample::from_rgb(r, g, b, pt.x, pt.y))
    }
}

#[cfg(not(windows))]
pub fn sample_cursor_color() -> Option<ColorSample> {
    None
}

/// Sample the pixel under the cursor and copy its `#RRGGBB` hex string to the clipboard.
pub fn pick_and_copy() -> Option<ColorSample> {
    let sample = sample_cursor_color()?;
    let _ = crate::platform::clipboard::set_clipboard_unicode_text(&sample.hex);
    Some(sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_rgb_formats_hex_and_rgb_text() {
        let s = ColorSample::from_rgb(0x0A, 0x7F, 0xFF, 320, 180);
        assert_eq!(s.r, 10);
        assert_eq!(s.g, 127);
        assert_eq!(s.b, 255);
        assert_eq!(s.hex, "#0A7FFF");
        assert_eq!(s.rgb_text, "rgb(10, 127, 255)");
        assert_eq!(s.x, 320);
        assert_eq!(s.y, 180);
    }

    #[test]
    fn unpack_colorref_decodes_bgr_and_rejects_invalid() {
        // 0x00BBGGRR: R=0x12, G=0x34, B=0x56
        assert_eq!(unpack_colorref(0x0056_3412), Some((0x12, 0x34, 0x56)));
        assert_eq!(unpack_colorref(0x0000_00FF), Some((255, 0, 0)));
        assert_eq!(unpack_colorref(0x0000_FF00), Some((0, 255, 0)));
        assert_eq!(unpack_colorref(0x00FF_0000), Some((0, 0, 255)));
        assert_eq!(unpack_colorref(0x0000_0000), Some((0, 0, 0)));
        assert_eq!(unpack_colorref(0x00FF_FFFF), Some((255, 255, 255)));
        assert_eq!(unpack_colorref(CLR_INVALID), None);
    }

    #[test]
    fn is_light_uses_wcag_luminance_threshold() {
        assert!(ColorSample::from_rgb(255, 255, 255, 0, 0).is_light());
        assert!(!ColorSample::from_rgb(0, 0, 0, 0, 0).is_light());
        // Yellow is high luminance (L ≈ 0.928) -> needs dark text
        assert!(ColorSample::from_rgb(255, 255, 0, 0, 0).is_light());
        // Pure blue is low luminance (L ≈ 0.072) -> needs white text
        assert!(!ColorSample::from_rgb(0, 0, 255, 0, 0).is_light());
        // Mid-light gray (128,128,128 -> L ≈ 0.216) vs dark gray (100,100,100 -> L ≈ 0.127)
        assert!(ColorSample::from_rgb(128, 128, 128, 0, 0).is_light());
        assert!(!ColorSample::from_rgb(100, 100, 100, 0, 0).is_light());
    }
}
