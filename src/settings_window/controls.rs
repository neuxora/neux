//! Reusable Settings controls: pure geometry / editing logic (unit-tested) plus Direct2D painters.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{IDWriteTextFormat, IDWriteTextLayout};

use crate::render::compositor::{squircle_path, Seg};
use crate::render::icon_anim::SymbolEffect;
use crate::render::icons::Icon;
use crate::render::tokens::settings_d4 as D4;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;

// ---------------------------------------------------------------------------------------------
// Pure geometry & editing logic
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

/// Map a slider value to an x coordinate on a track starting at `left` with width `width`.
pub fn slider_value_to_x(value: f32, min: f32, max: f32, left: f32, width: f32) -> f32 {
    if max <= min {
        return left;
    }
    left + ((value - min) / (max - min)).clamp(0.0, 1.0) * width
}

/// Map an x coordinate to a slider value, clamped to `[min, max]` and snapped to `step`.
pub fn slider_x_to_value(x: f32, left: f32, width: f32, min: f32, max: f32, step: f32) -> f32 {
    if width <= 0.0 || max <= min {
        return min;
    }
    let t = ((x - left) / width).clamp(0.0, 1.0);
    let raw = min + t * (max - min);
    let snapped = if step > 0.0 {
        min + ((raw - min) / step).round() * step
    } else {
        raw
    };
    ((snapped.clamp(min, max)) * 1000.0).round() / 1000.0
}

/// Move element `from` to position `to` (both indices into the *current* list).
pub fn reorder<T>(v: &mut Vec<T>, from: usize, to: usize) {
    if from >= v.len() || v.is_empty() {
        return;
    }
    let to = to.min(v.len() - 1);
    if from == to {
        return;
    }
    let item = v.remove(from);
    v.insert(to, item);
}

/// Row index under `y` for a list of `n` rows of height `row_h` starting at `top` (clamped when `clamp`).
pub fn row_index_at(y: f32, top: f32, row_h: f32, n: usize, clamp: bool) -> Option<usize> {
    if n == 0 || row_h <= 0.0 {
        return None;
    }
    let rel = (y - top) / row_h;
    if rel < 0.0 {
        return if clamp { Some(0) } else { None };
    }
    let idx = rel as usize;
    if idx >= n {
        return if clamp { Some(n - 1) } else { None };
    }
    Some(idx)
}

/// Clamp a scroll offset to `[0, content_h - view_h]`.
pub fn clamp_scroll(scroll: f32, content_h: f32, view_h: f32) -> f32 {
    let max = (content_h - view_h).max(0.0);
    scroll.clamp(0.0, max)
}

/// Apply a `WM_CHAR` code to a text buffer. Returns true when the buffer changed.
pub fn edit_text(buf: &mut String, ch: u32, max_chars: usize) -> bool {
    match ch {
        8 => buf.pop().is_some(),
        c if c < 32 || c == 127 => false,
        c => match char::from_u32(c) {
            Some(chr) if buf.chars().count() < max_chars => {
                buf.push(chr);
                true
            }
            _ => false,
        },
    }
}

/// Masked representation of a secret (one bullet per character).
pub fn mask(s: &str) -> String {
    "\u{2022}".repeat(s.chars().count())
}

/// Popup rectangle for an open dropdown; flips above the button when it would overflow `limit_bottom`
/// and clamps inside the visible viewport so tall menus never clip off-screen.
pub fn popup_rect(btn: Rect, n: usize, limit_bottom: f32) -> Rect {
    let h = n as f32 * L::DROP_OPT_H + 8.0;
    let below = btn.bottom() + 4.0;
    let view_top = (limit_bottom - (L::WIN_H - L::HEADER_H)).max(0.0);
    let y = if below + h <= limit_bottom {
        below
    } else if btn.y - 4.0 - h >= view_top {
        btn.y - 4.0 - h
    } else {
        (limit_bottom - h - 4.0).max(view_top + 4.0)
    };
    let w = btn.w.max(L::DROP_W);
    Rect::new(btn.right() - w, y, w, h)
}

pub fn popup_option_at(popup: Rect, x: f32, y: f32) -> Option<usize> {
    if !popup.contains(x, y) {
        return None;
    }
    let rel = y - popup.y - 4.0;
    if rel < 0.0 {
        return None;
    }
    let idx = (rel / L::DROP_OPT_H) as usize;
    let max = ((popup.h - 8.0) / L::DROP_OPT_H) as usize;
    (idx < max).then_some(idx)
}

/// Equal-width segment rectangles inside `area`.
pub fn seg_rects(area: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let w = area.w / n as f32;
    (0..n)
        .map(|i| Rect::new(area.x + w * i as f32, area.y, w, area.h))
        .collect()
}

pub fn seg_index_at(area: Rect, n: usize, x: f32, y: f32) -> Option<usize> {
    if !area.contains(x, y) || n == 0 {
        return None;
    }
    Some((((x - area.x) / (area.w / n as f32)) as usize).min(n - 1))
}

/// Number of columns in the visual 13-theme swatch grid.
pub const THEME_GRID_COLS: usize = 5;
/// Height of one theme swatch tile in logical pixels.
pub const THEME_SWATCH_H: f32 = 54.0;
/// Spacing between theme swatch tiles in logical pixels.
pub const THEME_SWATCH_GAP: f32 = 8.0;

/// Compute bounding rectangles for `count` visual theme swatches arranged inside `area`.
pub fn theme_swatch_rects(area: Rect, count: usize) -> Vec<Rect> {
    if count == 0 || area.w <= 0.0 {
        return Vec::new();
    }
    let cols = THEME_GRID_COLS;
    let total_gap = THEME_SWATCH_GAP * (cols.saturating_sub(1)) as f32;
    let cell_w = ((area.w - total_gap) / cols as f32).max(20.0);
    (0..count)
        .map(|i| {
            let r = i / cols;
            let c = i % cols;
            Rect::new(
                area.x + c as f32 * (cell_w + THEME_SWATCH_GAP),
                area.y + r as f32 * (THEME_SWATCH_H + THEME_SWATCH_GAP),
                cell_w,
                THEME_SWATCH_H,
            )
        })
        .collect()
}

/// Hit-test a logical point against the visual theme swatch grid.
pub fn theme_swatch_at(area: Rect, count: usize, x: f32, y: f32) -> Option<usize> {
    if !area.contains(x, y) || count == 0 {
        return None;
    }
    theme_swatch_rects(area, count)
        .into_iter()
        .position(|r| r.contains(x, y))
}

/// Linear blend `a -> b` by `t` (springs may overshoot, colors/positions follow).
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Blend two colors (components clamped so a spring overshoot never leaves 0..1).
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let c = |x: f32, y: f32| lerp(x, y, t).clamp(0.0, 1.0);
    Rgba::new(c(a.r, b.r), c(a.g, b.g), c(a.b, b.b), c(a.a, b.a))
}

/// Shell of the live Shape preview for morph `t` (0 = Notch, 1 = Pill): the squircle rect
/// `(l, t, r, b)`, corner radii and ear radius. The Notch is flush with the top and has concave ears;
/// the Pill floats `drop` px lower as a full capsule.
pub fn preview_shell(t: f32, cx: f32, top: f32, w: f32, h: f32, drop: f32) -> ((f32, f32, f32, f32), [f32; 4], f32) {
    let t = t.clamp(0.0, 1.0);
    let y = top + drop * t;
    let rect = (cx - w * 0.5, y, cx + w * 0.5, y + h);
    let bottom = lerp(h * 0.45, h * 0.5, t);
    let pill = t > 0.98;
    let top_r = if pill { h * 0.5 } else { 0.0 };
    let ears = if pill { 0.0 } else { 5.0 * (1.0 - t) };
    (rect, [top_r, top_r, bottom, bottom], ears)
}

// ---------------------------------------------------------------------------------------------
// Automatic Light & Dark Mode Palette (macOS Sequoia / iOS 26)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsPalette {
    pub is_light: bool,
    pub canvas_bg: Rgba,
    pub canvas_glass_bg: Rgba,
    pub sidebar_bg: Rgba,
    pub sidebar_glass_bg: Rgba,
    pub sidebar_sel_fill: Rgba,
    pub sidebar_sel_rim: Rgba,
    pub sidebar_hover: Rgba,
    pub sidebar_fade_glass: Rgba,
    pub card_bg: Rgba,
    pub card_glass_bg: Rgba,
    pub card_divider: Rgba,
    pub card_border: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_dim: Rgba,
    pub text_faint: Rgba,
    pub toggle_off: Rgba,
    pub ctl_bg: Rgba,
    pub ctl_hover: Rgba,
    pub ctl_border: Rgba,
    pub seg_thumb: Rgba,
    pub seg_thumb_rim: Rgba,
    pub popup_bg: Rgba,
    pub popup_border: Rgba,
}

impl SettingsPalette {
    pub const fn dark() -> Self {
        Self {
            is_light: false,
            canvas_bg: Rgba::hex(0x0D0D0F, 1.0),
            canvas_glass_bg: Rgba::hex(0x0A0B10, 0.54),
            sidebar_bg: Rgba::hex(0x18181E, 0.96),
            sidebar_glass_bg: D4::SIDEBAR_GLASS_FILL,
            sidebar_sel_fill: Rgba::hex(0xFFFFFF, 0.15),
            sidebar_sel_rim: Rgba::hex(0xFFFFFF, 0.14),
            sidebar_hover: Rgba::hex(0xFFFFFF, 0.07),
            sidebar_fade_glass: Rgba::hex(0x13141A, 0.84),
            card_bg: D4::CARD_FILL,
            card_glass_bg: Rgba::hex(0x1C1E26, 0.62),
            card_divider: Rgba::hex(0xFFFFFF, 0.06),
            card_border: Rgba::hex(0xFFFFFF, 0.08),
            text_primary: Rgba::hex(0xFFFFFF, 0.96),
            text_secondary: Rgba::hex(0xD1D1D6, 1.0),
            text_dim: Rgba::hex(0x98989F, 1.0),
            text_faint: Rgba::hex(0x8E8E93, 0.78),
            toggle_off: Rgba::hex(0x39393D, 1.0),
            ctl_bg: Rgba::hex(0xFFFFFF, 0.08),
            ctl_hover: Rgba::hex(0xFFFFFF, 0.14),
            ctl_border: Rgba::hex(0xFFFFFF, 0.11),
            seg_thumb: Rgba::hex(0xFFFFFF, 0.21),
            seg_thumb_rim: Rgba::hex(0xFFFFFF, 0.16),
            popup_bg: L::POPUP_BG,
            popup_border: Rgba::hex(0xFFFFFF, 0.20),
        }
    }

    pub const fn light() -> Self {
        Self {
            is_light: true,
            canvas_bg: Rgba::hex(0xF2F2F7, 1.0),
            canvas_glass_bg: Rgba::hex(0xF2F2F7, 0.86),
            sidebar_bg: Rgba::hex(0xE5E5EA, 0.96),
            sidebar_glass_bg: Rgba::hex(0xE5E5EA, 0.80),
            sidebar_sel_fill: Rgba::hex(0xFFFFFF, 0.88),
            sidebar_sel_rim: Rgba::hex(0x000000, 0.08),
            sidebar_hover: Rgba::hex(0x000000, 0.05),
            sidebar_fade_glass: Rgba::hex(0xE5E5EA, 0.90),
            card_bg: Rgba::hex(0xFFFFFF, 1.0),
            card_glass_bg: Rgba::hex(0xFFFFFF, 0.90),
            card_divider: Rgba::hex(0x000000, 0.08),
            card_border: Rgba::hex(0x000000, 0.08),
            text_primary: Rgba::hex(0x1C1C1E, 1.0),
            text_secondary: Rgba::hex(0x3A3A3C, 1.0),
            text_dim: Rgba::hex(0x636366, 1.0),
            text_faint: Rgba::hex(0x8E8E93, 0.92),
            toggle_off: Rgba::hex(0xD1D1D6, 1.0),
            ctl_bg: Rgba::hex(0x000000, 0.055),
            ctl_hover: Rgba::hex(0x000000, 0.10),
            ctl_border: Rgba::hex(0x000000, 0.10),
            seg_thumb: Rgba::hex(0xFFFFFF, 1.0),
            seg_thumb_rim: Rgba::hex(0x000000, 0.08),
            popup_bg: Rgba::hex(0xFFFFFF, 0.98),
            popup_border: Rgba::hex(0x000000, 0.12),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Direct2D painters
// ---------------------------------------------------------------------------------------------

/// Cached DirectWrite text formats for the Settings window.
pub struct Fmts {
    pub label: IDWriteTextFormat,
    pub label_bold: IDWriteTextFormat,
    pub label_right: IDWriteTextFormat,
    pub label_center: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub small_right: IDWriteTextFormat,
    pub small_center: IDWriteTextFormat,
    pub group_header: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
}

pub struct CachedSettingsLayout {
    fmt: usize,
    w_bits: u32,
    h_bits: u32,
    text: String,
    layout: IDWriteTextLayout,
}

pub struct SettingsTextCache {
    map: std::collections::HashMap<u64, Vec<CachedSettingsLayout>>,
    len: usize,
}

impl SettingsTextCache {
    pub fn new() -> Self {
        Self {
            map: std::collections::HashMap::new(),
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.len = 0;
    }
}

pub struct CachedSettingsMeasure {
    pub fmt: usize,
    pub text: String,
    pub width: f32,
}

impl CachedSettingsMeasure {
    pub fn matches(&self, fmt: usize, s: &str) -> bool {
        self.fmt == fmt && self.text == s
    }
}

pub struct SettingsMeasureCache {
    pub map: std::collections::HashMap<u64, Vec<CachedSettingsMeasure>>,
    pub len: usize,
}

pub fn measure_key(fmt: usize, s: &str) -> u64 {
    settings_text_hash(fmt, 0, 0, s)
}

impl SettingsMeasureCache {
    pub fn new() -> Self {
        Self {
            map: std::collections::HashMap::new(),
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.len = 0;
    }
}

fn settings_text_hash(fmt: usize, w_bits: u32, h_bits: u32, s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    };
    mix(&fmt.to_le_bytes());
    mix(&w_bits.to_le_bytes());
    mix(&h_bits.to_le_bytes());
    mix(s.as_bytes());
    h
}

pub struct Painter<'a> {
    pub ctx: &'a ID2D1DeviceContext,
    pub factory: &'a ID2D1Factory1,
    pub brush: &'a ID2D1SolidColorBrush,
    pub stroke: &'a ID2D1StrokeStyle,
    pub dw: &'a windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    pub text_cache: &'a std::cell::RefCell<SettingsTextCache>,
    pub f: &'a Fmts,
    pub pal: SettingsPalette,
}

impl Painter<'_> {
    fn color(&self, c: Rgba) {
        let col: D2D1_COLOR_F = c.to_d2d();
        unsafe { self.brush.SetColor(&col) };
    }

    pub fn fill_rr(&self, r: Rect, radius: f32, c: Rgba) {
        self.color(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: r.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.ctx.FillRoundedRectangle(&rr, self.brush) };
    }

    pub fn stroke_rr(&self, r: Rect, radius: f32, c: Rgba, width: f32) {
        self.color(c);
        let half = width * 0.5;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.x + half,
                top: r.y + half,
                right: r.right() - half,
                bottom: r.bottom() - half,
            },
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        unsafe {
            self.ctx
                .DrawRoundedRectangle(&rr, self.brush, width, None::<&ID2D1StrokeStyle>)
        };
    }

    /// Continuous-corner (squircle) fill: `radii` = [tl, tr, br, bl], `ears` > 0 = Notch top.
    pub fn squircle(&self, rect: (f32, f32, f32, f32), radii: [f32; 4], ears: f32, c: Rgba) {
        let segs = squircle_path(rect, radii, ears);
        let Some(geom) = self.path(&segs) else { return };
        self.color(c);
        unsafe { self.ctx.FillGeometry(&geom, self.brush, None) };
    }

    /// Continuous-corner (squircle) outline stroke (e.g. specular Liquid Glass rim).
    pub fn stroke_squircle(&self, rect: (f32, f32, f32, f32), radii: [f32; 4], ears: f32, c: Rgba, width: f32) {
        let segs = squircle_path(rect, radii, ears);
        let Some(geom) = self.path(&segs) else { return };
        self.color(c);
        unsafe {
            self.ctx
                .DrawGeometry(&geom, self.brush, width, None::<&ID2D1StrokeStyle>)
        };
    }

    /// iOS Settings colored squircle badge (24x24 px, radius 6.5 px) with crisp SF-style Direct2D vector icon.
    #[allow(dead_code)]
    pub fn ios_badge(&self, r: Rect, bg: Rgba, ic: Icon) {
        self.ios_badge_animated(r, bg, ic, SymbolEffect::None, 0.0, false);
    }

    /// iOS Settings colored squircle badge (24x24 px, radius 6.5 px) with an animated
    /// SF Symbols-style Direct2D vector icon.
    pub fn ios_badge_animated(
        &self,
        r: Rect,
        bg: Rgba,
        ic: Icon,
        effect: SymbolEffect,
        t: f32,
        reduced_motion: bool,
    ) {
        let rad = 6.5;
        let radii = [rad; 4];
        let bounds = (r.x, r.y, r.right(), r.bottom());
        self.squircle(bounds, radii, 0.0, bg);
        self.stroke_squircle(bounds, radii, 0.0, Rgba::hex(0xFFFFFF, 0.24), 0.75);
        self.icon_animated(
            ic,
            (r.x + r.w * 0.5, r.y + r.h * 0.5),
            D4::SIDEBAR_ICON,
            Rgba::hex(0xFFFFFF, 1.0),
            1.0,
            effect,
            t,
            reduced_motion,
        );
    }

    fn path(&self, segs: &[Seg]) -> Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
        unsafe {
            let geom = self.factory.CreatePathGeometry().ok()?;
            let sink = geom.Open().ok()?;
            let pt = |p: (f32, f32)| D2D_POINT_2F { x: p.0, y: p.1 };
            let mut open = false;
            for s in segs {
                match *s {
                    Seg::Move(p) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        sink.BeginFigure(pt(p), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Seg::Line(p) => sink.AddLine(pt(p)),
                    Seg::Cubic(a, b, c) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(a),
                        point2: pt(b),
                        point3: pt(c),
                    }),
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            sink.Close().ok()?;
            Some(geom.into())
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, c: Rgba) {
        self.color(c);
        let e = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe { self.ctx.FillEllipse(&e, self.brush) };
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, c: Rgba, w: f32) {
        self.color(c);
        unsafe {
            self.ctx.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                self.brush,
                w,
                None::<&ID2D1StrokeStyle>,
            )
        };
    }

    pub fn icon(&self, ic: Icon, center: (f32, f32), size: f32, color: Rgba, alpha: f32) {
        crate::render::icons::draw_icon_on_ctx_animated(
            self.ctx,
            self.factory,
            Some(self.brush),
            Some(self.stroke),
            ic,
            center,
            size,
            color,
            alpha,
            SymbolEffect::None,
            0.0,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn icon_animated(
        &self,
        ic: Icon,
        center: (f32, f32),
        size: f32,
        color: Rgba,
        alpha: f32,
        effect: SymbolEffect,
        t: f32,
        reduced_motion: bool,
    ) {
        crate::render::icons::draw_icon_on_ctx_animated(
            self.ctx,
            self.factory,
            Some(self.brush),
            Some(self.stroke),
            ic,
            center,
            size,
            color,
            alpha,
            effect,
            t,
            reduced_motion,
        );
    }

    pub fn text(&self, s: &str, r: Rect, fmt: &IDWriteTextFormat, c: Rgba) {
        if s.is_empty() {
            return;
        }
        self.color(c);
        let fmt_key = fmt as *const IDWriteTextFormat as usize;
        let w_bits = r.w.to_bits();
        let h_bits = r.h.to_bits();
        let hash = settings_text_hash(fmt_key, w_bits, h_bits, s);
        let cached = {
            let cache = self.text_cache.borrow();
            cache.map.get(&hash).and_then(|bucket| {
                bucket
                    .iter()
                    .find(|e| {
                        e.fmt == fmt_key
                            && e.w_bits == w_bits
                            && e.h_bits == h_bits
                            && e.text == s
                    })
                    .map(|e| e.layout.clone())
            })
        };
        let layout = match cached {
            Some(l) => l,
            None => {
                let wide: Vec<u16> = s.encode_utf16().collect();
                let Ok(layout) = (unsafe {
                    self.dw
                        .CreateTextLayout(&wide, fmt, r.w.max(0.001), r.h.max(0.001))
                }) else {
                    return;
                };
                let mut cache = self.text_cache.borrow_mut();
                if cache.len >= 512 && !cache.map.contains_key(&hash) {
                    cache.clear();
                }
                cache.map.entry(hash).or_default().push(CachedSettingsLayout {
                    fmt: fmt_key,
                    w_bits,
                    h_bits,
                    text: s.to_string(),
                    layout: layout.clone(),
                });
                cache.len += 1;
                layout
            }
        };
        unsafe {
            self.ctx.DrawTextLayout(
                D2D_POINT_2F { x: r.x, y: r.y },
                &layout,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    // ---- iOS 26 Liquid Glass capsule controls ----

    /// iOS 26 Toggle Switch: 48x28 px capsule, `#30D158` on / `#39393D` off, 24x24 white thumb
    /// that elongates horizontally into a glossy glass pill during press/transition.
    pub fn toggle(&self, r: Rect, t: f32, hover: bool) {
        let pill = Rect::new(
            r.x + (r.w - L::TOGGLE_W) * 0.5,
            r.y + (r.h - L::TOGGLE_H) * 0.5,
            L::TOGGLE_W,
            L::TOGGLE_H,
        );
        let pill_r = L::TOGGLE_H * 0.5;
        let track_col = mix(self.pal.toggle_off, D4::TOGGLE_ON, t);
        self.fill_rr(pill, pill_r, track_col);
        if hover {
            let hov_tint = if self.pal.is_light {
                Rgba::hex(0x000000, 0.05)
            } else {
                Rgba::hex(0xFFFFFF, 0.07)
            };
            self.fill_rr(pill, pill_r, hov_tint);
        }

        // White thumb (24x24) that elongates horizontally into a glossy glass pill during motion.
        let thumb_d = 24.0;
        let mid_motion = 1.0 - (2.0 * t.clamp(0.0, 1.0) - 1.0).abs();
        let stretch = mid_motion * 6.5 + if hover { 2.0 } else { 0.0 };
        let thumb_w = thumb_d + stretch;
        let travel_l = pill.x + 2.0;
        let travel_r = pill.right() - 2.0 - thumb_w;
        let tx = lerp(travel_l, travel_r, t).clamp(pill.x + 1.5, pill.right() - 1.5 - thumb_w);
        let ty = pill.y + 2.0;
        let thumb = Rect::new(tx, ty, thumb_w, thumb_d);

        // Soft drop shadow beneath the thumb.
        self.fill_rr(
            Rect::new(thumb.x - 0.5, thumb.y + 1.5, thumb.w + 1.0, thumb.h + 0.5),
            thumb_d * 0.5,
            Rgba::hex(0x000000, 0.34),
        );
        // During active spring motion, shift toward a glossy translucent glass pill with bright rim.
        let glass_alpha = lerp(1.0, 0.86, mid_motion);
        self.fill_rr(thumb, thumb_d * 0.5, L::KNOB.with_alpha(glass_alpha));
        if mid_motion > 0.05 || hover {
            let rim_a = (0.35 + mid_motion * 0.55).min(0.95);
            self.stroke_rr(thumb, thumb_d * 0.5, Rgba::hex(0xFFFFFF, rim_a), 1.0);
        }
    }

    /// iOS 26 Slider: 4 px rounded track, `#0A84FF` iOS Blue active fill, 20 px white circular knob
    /// with soft drop shadow.
    pub fn slider(&self, area: Rect, t: f32, label: &str, hover: bool) {
        let cy = area.y + area.h * 0.5;
        let track = Rect::new(area.x, cy - L::SLIDER_TRACK_H * 0.5, area.w, L::SLIDER_TRACK_H);
        self.fill_rr(track, L::SLIDER_TRACK_H * 0.5, self.pal.toggle_off);
        let kx = area.x + t.clamp(0.0, 1.0) * area.w;
        let filled = Rect::new(area.x, track.y, (kx - area.x).max(0.0), track.h);
        self.fill_rr(filled, L::SLIDER_TRACK_H * 0.5, L::ACCENT);

        let kr = if hover { L::SLIDER_KNOB_R + 0.6 } else { L::SLIDER_KNOB_R };
        // Layered soft shadow under the 20 px white circular thumb.
        let sh_a = if self.pal.is_light { 0.22 } else { 0.34 };
        self.fill_circle(kx, cy + 1.8, kr + 1.0, Rgba::hex(0x000000, sh_a));
        self.fill_circle(kx, cy + 0.6, kr + 0.4, Rgba::hex(0x000000, sh_a * 0.55));
        self.fill_circle(kx, cy, kr, L::KNOB);

        let lr = Rect::new(area.right() + 10.0, area.y, L::SLIDER_LABEL_W - 10.0, area.h);
        self.text(label, lr, &self.f.small_right, self.pal.text_dim);
    }

    /// iOS 26 Segmented Control: translucent frosted capsule track with elevated
    /// glass-tinted spring-sliding thumb pill + specular rim.
    pub fn segmented(&self, area: Rect, labels: &[String], sel: Option<usize>, pos: f32, hover: Option<usize>) {
        let track_r = L::CTL_RADIUS;
        self.fill_rr(area, track_r, self.pal.ctl_bg);
        self.stroke_rr(area, track_r, self.pal.ctl_border, 1.0);
        let segs = seg_rects(area, labels.len());
        let pill_r = (track_r - 2.0).max(4.0);
        for (i, r) in segs.iter().enumerate() {
            if hover == Some(i) && sel != Some(i) {
                self.fill_rr(
                    Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0),
                    pill_r,
                    self.pal.ctl_hover,
                );
            }
        }
        if let (Some(_), Some(first)) = (sel, segs.first()) {
            let cap = Rect::new(first.x + 2.0 + first.w * pos, first.y + 2.0, first.w - 4.0, first.h - 4.0);
            self.fill_rr(
                Rect::new(cap.x, cap.y + 1.25, cap.w, cap.h),
                pill_r,
                Rgba::hex(0x000000, if self.pal.is_light { 0.12 } else { 0.28 }),
            );
            self.fill_rr(cap, pill_r, self.pal.seg_thumb);
            self.stroke_rr(cap, pill_r, self.pal.seg_thumb_rim, 1.0);
        }
        for (i, r) in segs.iter().enumerate() {
            let inset = Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0);
            let col = if sel == Some(i) { self.pal.text_primary } else { self.pal.text_dim };
            self.text(&labels[i], inset, &self.f.label_center, col);
        }
    }

    /// Compact frosted capsule pill switcher anchored inside the Appearance live preview card.
    pub fn preview_mode_switcher(
        &self,
        area: Rect,
        labels: &[&str],
        sel: usize,
        pos: f32,
        hover: Option<usize>,
    ) {
        let track_r = area.h * 0.5;
        self.fill_rr(area, track_r, Rgba::hex(0x000000, 0.44));
        self.stroke_rr(area, track_r, Rgba::hex(0xFFFFFF, 0.16), 1.0);
        let segs = seg_rects(area, labels.len());
        let pad = 2.0;
        let pill_r = ((area.h - pad * 2.0) * 0.5).max(4.0);
        for (i, r) in segs.iter().enumerate() {
            if hover == Some(i) && sel != i {
                self.fill_rr(
                    Rect::new(r.x + pad, r.y + pad, r.w - pad * 2.0, r.h - pad * 2.0),
                    pill_r,
                    Rgba::hex(0xFFFFFF, 0.10),
                );
            }
        }
        if let Some(first) = segs.first() {
            let clamped = pos.clamp(0.0, (labels.len().saturating_sub(1)) as f32);
            let cap = Rect::new(
                first.x + pad + first.w * clamped,
                first.y + pad,
                first.w - pad * 2.0,
                first.h - pad * 2.0,
            );
            self.fill_rr(cap, pill_r, Rgba::hex(0xFFFFFF, 0.24));
            self.stroke_rr(cap, pill_r, Rgba::hex(0xFFFFFF, 0.28), 0.75);
        }
        for (i, r) in segs.iter().enumerate() {
            let inset = Rect::new(r.x + pad, r.y + pad, r.w - pad * 2.0, r.h - pad * 2.0);
            let col = if sel == i {
                Rgba::hex(0xFFFFFF, 0.98)
            } else {
                Rgba::hex(0xFFFFFF, 0.72)
            };
            self.text(labels[i], inset, &self.f.small_center, col);
        }
    }

    /// iOS 26 Compact Inline Picker Pill: content-hugging translucent pill + subtle SF `Icon::ChevronDown`.
    pub fn dropdown(&self, r: Rect, text: &str, open: bool, hover: bool, dim: bool) {
        let rad = r.h * 0.5;
        let bg = if open {
            Rgba::hex(0x0A84FF, if self.pal.is_light { 0.14 } else { 0.22 })
        } else if hover {
            self.pal.ctl_hover
        } else {
            self.pal.ctl_bg
        };
        self.fill_rr(r, rad, bg);
        if open {
            self.stroke_rr(r, rad, L::ACCENT.with_alpha(0.60), 1.0);
        } else {
            self.stroke_rr(r, rad, self.pal.ctl_border, 1.0);
        }
        let col = if dim {
            self.pal.text_faint
        } else if open {
            if self.pal.is_light { L::ACCENT } else { Rgba::hex(0xFFFFFF, 1.0) }
        } else {
            self.pal.text_secondary
        };
        self.text(
            text,
            Rect::new(r.x + 10.0, r.y, (r.w - 32.0).max(0.0), r.h),
            &self.f.label_right,
            col,
        );
        let chevron_col = if open { L::ACCENT } else { self.pal.text_dim };
        self.icon(
            Icon::ChevronDown,
            (r.right() - 13.0, r.y + r.h * 0.5),
            10.5,
            chevron_col,
            1.0,
        );
    }

    /// Rounded frosted glass popover menu for dropdown pickers.
    pub fn popup(
        &self,
        popup: Rect,
        labels: &[String],
        sel: Option<usize>,
        hover: Option<usize>,
        check_progress: f32,
        reduced_motion: bool,
    ) {
        let rad = 14.0;
        // Soft popover drop shadow.
        self.fill_rr(
            Rect::new(popup.x - 2.0, popup.y + 4.0, popup.w + 4.0, popup.h + 4.0),
            rad + 2.0,
            Rgba::hex(0x000000, if self.pal.is_light { 0.18 } else { 0.52 }),
        );
        self.fill_rr(popup, rad, self.pal.popup_bg);
        if !self.pal.is_light {
            self.fill_rr(popup, rad, Rgba::hex(0xFFFFFF, 0.04));
        }
        self.stroke_rr(popup, rad, self.pal.popup_border, 1.0);
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::new(
                popup.x + 4.0,
                popup.y + 4.0 + i as f32 * L::DROP_OPT_H,
                popup.w - 8.0,
                L::DROP_OPT_H,
            );
            if hover == Some(i) {
                self.fill_rr(r, 9.0, self.pal.ctl_hover);
            }
            let col = if sel == Some(i) { self.pal.text_primary } else { self.pal.text_secondary };
            self.text(label, Rect::new(r.x + 26.0, r.y, r.w - 30.0, r.h), &self.f.label, col);
            if sel == Some(i) {
                let (effect, t) = if check_progress < 1.0 {
                    (SymbolEffect::DrawOn(check_progress), check_progress)
                } else {
                    (SymbolEffect::None, 0.0)
                };
                self.icon_animated(
                    Icon::Check,
                    (r.x + 12.0, r.y + r.h * 0.5),
                    11.5,
                    L::ACCENT,
                    1.0,
                    effect,
                    t,
                    reduced_motion,
                );
            }
        }
    }

    pub fn text_field(&self, r: Rect, text: &str, placeholder: &str, focused: bool) {
        let rad = r.h * 0.5;
        let bg = if focused { self.pal.ctl_hover } else { self.pal.ctl_bg };
        self.fill_rr(r, rad, bg);
        let border = if focused {
            L::ACCENT.with_alpha(0.78)
        } else {
            self.pal.ctl_border
        };
        self.stroke_rr(r, rad, border, 1.0);
        let inner = Rect::new(r.x + 12.0, r.y, (r.w - 24.0).max(0.0), r.h);
        if text.is_empty() && !focused {
            self.text(placeholder, inner, &self.f.label, self.pal.text_faint);
        } else if focused {
            let shown = format!("{text}|");
            // Trailing alignment keeps the caret visible for long entries.
            let fmt = if text.chars().count() > 26 { &self.f.label_right } else { &self.f.label };
            self.text(&shown, inner, fmt, self.pal.text_primary);
        } else {
            self.text(text, inner, &self.f.label, self.pal.text_primary);
        }
    }

    /// iOS tinted capsule button with hover feedback and subtle specular rim.
    pub fn button(&self, r: Rect, label: &str, hover: bool, primary: bool, danger: bool) {
        let rad = r.h * 0.5;
        let (bg, border, col) = if primary {
            let bg = if hover { Rgba::hex(0x2693FF, 1.0) } else { L::ACCENT };
            (bg, Rgba::hex(0xFFFFFF, 0.12), Rgba::hex(0xFFFFFF, 1.0))
        } else if danger {
            let bg = if hover { Rgba::hex(0xFF453A, 0.24) } else { Rgba::hex(0xFF453A, 0.15) };
            (bg, Rgba::hex(0xFF453A, 0.24), L::DANGER)
        } else {
            let bg = if hover { self.pal.ctl_hover } else { self.pal.ctl_bg };
            (bg, self.pal.ctl_border, self.pal.text_primary)
        };
        self.fill_rr(r, rad, bg);
        self.stroke_rr(r, rad, border, 1.0);
        self.text(label, r, &self.f.label_center, col);
    }

    pub fn page_row(&self, r: Rect, name: &str, visible: bool, on_t: f32, hover: bool, dragging: bool, toggle: Rect) {
        let bg = if dragging {
            self.pal.ctl_hover
        } else if hover {
            self.pal.sidebar_hover
        } else {
            Rgba::hex(0, 0.0)
        };
        if bg.a > 0.0 {
            let pill = Rect::new(r.x + 4.0, r.y + 1.0, r.w - 8.0, r.h - 2.0);
            self.fill_rr(pill, 10.0, bg);
            if dragging {
                self.stroke_rr(pill, 10.0, self.pal.ctl_border, 1.0);
            }
        }
        // Grip (six dots)
        for col in 0..2 {
            for row in 0..3 {
                self.fill_circle(
                    r.x + 18.0 + col as f32 * 5.0,
                    r.y + r.h * 0.5 - 5.0 + row as f32 * 5.0,
                    1.3,
                    self.pal.text_faint,
                );
            }
        }
        let col = if visible { self.pal.text_primary } else { self.pal.text_faint };
        self.text(name, Rect::new(r.x + 38.0, r.y, r.w - 116.0, r.h), &self.f.label, col);
        self.toggle(toggle, on_t, false);
    }

    /// Visual theme swatch card for the 13-theme Dock Optics grid.
    pub fn theme_swatch(
        &self,
        r: Rect,
        label: &str,
        bg_hex: u32,
        accent_hex: u32,
        light_surface: bool,
        selected: bool,
        hover: bool,
    ) {
        let rad = 11.0;
        let fill = Rgba::hex(bg_hex, 0.94);
        self.fill_rr(r, rad, fill);
        if hover && !selected {
            self.fill_rr(r, rad, Rgba::hex(0xFFFFFF, 0.08));
        }

        // Mini floating dock preview pill inside the top half of the swatch.
        let pill_w = (r.w - 22.0).max(24.0);
        let pill = Rect::new(r.x + (r.w - pill_w) * 0.5, r.y + 11.0, pill_w, 13.0);
        let pill_bg = if light_surface {
            Rgba::hex(0xFFFFFF, 0.72)
        } else {
            Rgba::hex(0xFFFFFF, 0.16)
        };
        self.fill_rr(pill, 6.5, pill_bg);
        self.stroke_rr(pill, 6.5, Rgba::hex(accent_hex, 0.85), 1.0);

        // Three tiny app dots inside the mini dock preview pill.
        let dot_y = pill.y + pill.h * 0.5;
        let cx = pill.x + pill.w * 0.5;
        self.fill_circle(cx - 10.0, dot_y, 2.4, Rgba::hex(accent_hex, 0.95));
        self.fill_circle(cx, dot_y, 2.4, Rgba::hex(0xFFFFFF, if light_surface { 0.95 } else { 0.82 }));
        self.fill_circle(cx + 10.0, dot_y, 2.4, Rgba::hex(0x30D158, 0.90));

        // Swatch name caption along bottom edge.
        let text_col = if light_surface {
            Rgba::hex(0x1C1C1E, 0.95)
        } else {
            Rgba::hex(0xFFFFFF, 0.92)
        };
        self.text(
            label,
            Rect::new(r.x + 4.0, r.bottom() - 21.0, r.w - 8.0, 17.0),
            &self.f.small_center,
            text_col,
        );

        if selected {
            self.stroke_rr(r, rad, L::ACCENT, 2.0);
        } else {
            self.stroke_rr(r, rad, Rgba::hex(0xFFFFFF, 0.14), 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_mapping_roundtrip_and_snap() {
        // 0..100 over x=10..210
        assert_eq!(slider_x_to_value(10.0, 10.0, 200.0, 0.0, 100.0, 1.0), 0.0);
        assert_eq!(slider_x_to_value(210.0, 10.0, 200.0, 0.0, 100.0, 1.0), 100.0);
        assert_eq!(slider_x_to_value(110.0, 10.0, 200.0, 0.0, 100.0, 1.0), 50.0);
        // clamped outside the track
        assert_eq!(slider_x_to_value(-50.0, 10.0, 200.0, 0.0, 100.0, 1.0), 0.0);
        assert_eq!(slider_x_to_value(999.0, 10.0, 200.0, 0.0, 100.0, 1.0), 100.0);
        // snapped to 0.05 steps in 0.5..2.0
        let v = slider_x_to_value(100.0, 0.0, 200.0, 0.5, 2.0, 0.05);
        assert!((v - 1.25).abs() < 1e-4, "{v}");
        let x = slider_value_to_x(1.25, 0.5, 2.0, 0.0, 200.0);
        assert!((x - 100.0).abs() < 1e-3);
        assert_eq!(slider_value_to_x(5.0, 0.0, 1.0, 0.0, 100.0), 100.0);
    }

    #[test]
    fn reorder_moves_items() {
        let mut v = vec!["a", "b", "c", "d"];
        reorder(&mut v, 0, 2);
        assert_eq!(v, ["b", "c", "a", "d"]);
        reorder(&mut v, 3, 0);
        assert_eq!(v, ["d", "b", "c", "a"]);
        reorder(&mut v, 1, 99); // clamped to the end
        assert_eq!(v, ["d", "c", "a", "b"]);
        reorder(&mut v, 9, 0); // out of range: no-op
        assert_eq!(v, ["d", "c", "a", "b"]);
    }

    #[test]
    fn hit_testing_helpers() {
        assert_eq!(row_index_at(10.0, 0.0, 38.0, 8, false), Some(0));
        assert_eq!(row_index_at(38.0, 0.0, 38.0, 8, false), Some(1));
        assert_eq!(row_index_at(400.0, 0.0, 38.0, 8, false), None);
        assert_eq!(row_index_at(400.0, 0.0, 38.0, 8, true), Some(7));
        assert_eq!(row_index_at(-5.0, 0.0, 38.0, 8, true), Some(0));
        let r = Rect::new(10.0, 10.0, 20.0, 20.0);
        assert!(r.contains(10.0, 10.0) && !r.contains(30.0, 10.0));
        assert_eq!(seg_index_at(Rect::new(0.0, 0.0, 300.0, 30.0), 3, 250.0, 5.0), Some(2));
        assert_eq!(seg_index_at(Rect::new(0.0, 0.0, 300.0, 30.0), 3, 350.0, 5.0), None);
        let btn = Rect::new(100.0, 100.0, 210.0, 30.0);
        let p = popup_rect(btn, 3, 1000.0);
        assert!(p.y > btn.bottom());
        assert_eq!(popup_option_at(p, p.x + 5.0, p.y + 4.0 + 1.0), Some(0));
        assert_eq!(popup_option_at(p, p.x + 5.0, p.y + 4.0 + 31.0), Some(1));
        assert_eq!(popup_option_at(p, p.x + 5.0, p.bottom() - 1.0), None);
        // flips above when out of room
        let low = Rect::new(100.0, 300.0, 210.0, 30.0);
        let q = popup_rect(low, 5, 400.0);
        assert!(q.bottom() <= low.y);
    }

    #[test]
    fn lerp_mix_and_preview_shell() {
        assert_eq!(lerp(2.0, 4.0, 0.5), 3.0);
        let m = mix(Rgba::new(0.0, 0.0, 0.0, 1.0), Rgba::new(1.0, 0.5, 1.0, 1.0), 2.0);
        assert_eq!((m.r, m.g, m.b), (1.0, 1.0, 1.0), "overshoot is clamped");
        // Notch: flush with the top, concave ears. Pill: floats, full capsule, no ears.
        let (r, radii, ears) = preview_shell(0.0, 100.0, 10.0, 150.0, 24.0, 10.0);
        assert_eq!((r.1, radii[0], ears), (10.0, 0.0, 5.0));
        let (r, radii, ears) = preview_shell(1.0, 100.0, 10.0, 150.0, 24.0, 10.0);
        assert_eq!((r.1, radii[0], ears), (20.0, 12.0, 0.0));
        assert_eq!((r.0, r.2), (25.0, 175.0));
    }

    #[test]
    fn scroll_clamping() {
        assert_eq!(clamp_scroll(-10.0, 800.0, 536.0), 0.0);
        assert_eq!(clamp_scroll(100.0, 800.0, 536.0), 100.0);
        assert_eq!(clamp_scroll(900.0, 800.0, 536.0), 264.0);
        assert_eq!(clamp_scroll(50.0, 300.0, 536.0), 0.0); // content shorter than view
    }

    #[test]
    fn text_editing_and_mask() {
        let mut s = String::new();
        assert!(edit_text(&mut s, 'a' as u32, 4));
        assert!(edit_text(&mut s, 'b' as u32, 4));
        assert!(!edit_text(&mut s, 13, 4)); // Enter is not text
        assert!(edit_text(&mut s, 8, 4)); // backspace
        assert_eq!(s, "a");
        for c in "bcde".chars() {
            edit_text(&mut s, c as u32, 4);
        }
        assert_eq!(s, "abcd"); // capped
        assert_eq!(mask(&s), "\u{2022}\u{2022}\u{2022}\u{2022}");
        assert!(!edit_text(&mut String::new(), 8, 4));
    }

    #[test]
    fn theme_swatch_grid_layout_and_hit_testing() {
        let area = Rect::new(20.0, 40.0, 496.0, 180.0);
        let rects = theme_swatch_rects(area, 13);
        assert_eq!(rects.len(), 13);
        assert!((rects[0].x - 20.0).abs() < 1e-3);
        assert!((rects[4].right() - area.right()).abs() < 1e-2);
        assert!(rects[5].y > rects[0].bottom());
        assert_eq!(theme_swatch_at(area, 13, rects[7].x + 5.0, rects[7].y + 5.0), Some(7));
        assert_eq!(theme_swatch_at(area, 13, rects[12].x + 5.0, rects[12].y + 5.0), Some(12));
        assert_eq!(theme_swatch_at(area, 13, area.right() - 2.0, area.bottom() - 2.0), None);
    }

    #[test]
    fn settings_palette_dark_and_light_have_distinct_contrast() {
        let dark = SettingsPalette::dark();
        let light = SettingsPalette::light();
        assert!(!dark.is_light && light.is_light);
        // Dark mode: dark canvas + light text; Light mode: light canvas + dark text.
        assert!(dark.canvas_bg.r < 0.2 && dark.text_primary.r > 0.9);
        assert!(light.canvas_bg.r > 0.9 && light.text_primary.r < 0.2);
        assert!(light.card_bg.r > 0.98 && dark.card_bg.r < 0.2);
    }
}
