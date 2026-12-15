//! Reusable Settings controls: pure geometry / editing logic (unit-tested) plus Direct2D painters.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{IDWriteTextFormat, DWRITE_MEASURING_MODE_NATURAL};

use crate::render::compositor::{squircle_path, Seg};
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

/// Popup rectangle for an open dropdown; flips above the button when it would overflow `limit_bottom`.
pub fn popup_rect(btn: Rect, n: usize, limit_bottom: f32) -> Rect {
    let h = n as f32 * L::DROP_OPT_H + 8.0;
    let below = btn.bottom() + 4.0;
    let y = if below + h > limit_bottom && btn.y - 4.0 - h >= 0.0 {
        btn.y - 4.0 - h
    } else {
        below
    };
    Rect::new(btn.x, y, btn.w.max(L::DROP_W), h)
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
// Direct2D painters
// ---------------------------------------------------------------------------------------------

/// Cached DirectWrite text formats for the Settings window.
pub struct Fmts {
    pub label: IDWriteTextFormat,
    pub label_right: IDWriteTextFormat,
    pub label_center: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub small_right: IDWriteTextFormat,
    pub group_header: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
    /// Icon font ("Segoe Fluent Icons", else "Segoe MDL2 Assets") sized for inside 22x22 iOS squircle badges.
    pub badge_icon: IDWriteTextFormat,
    pub icon_fluent: bool,
}

pub struct Painter<'a> {
    pub ctx: &'a ID2D1DeviceContext,
    pub factory: &'a ID2D1Factory1,
    pub brush: &'a ID2D1SolidColorBrush,
    pub f: &'a Fmts,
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

    /// iOS Settings colored squircle badge (22x22 px, radius 6 px) with crisp white icon.
    pub fn ios_badge(&self, r: Rect, bg: Rgba, ic: Icon) {
        let radii = [6.0; 4];
        let bounds = (r.x, r.y, r.right(), r.bottom());
        self.squircle(bounds, radii, 0.0, bg);
        self.stroke_squircle(bounds, radii, 0.0, Rgba::hex(0xFFFFFF, 0.22), 0.75);
        let g = [ic.glyph(self.f.icon_fluent)];
        self.color(Rgba::hex(0xFFFFFF, 1.0));
        unsafe {
            self.ctx.DrawText(
                &g,
                &self.f.badge_icon,
                &r.to_d2d(),
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        };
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

    pub fn text(&self, s: &str, r: Rect, fmt: &IDWriteTextFormat, c: Rgba) {
        if s.is_empty() {
            return;
        }
        self.color(c);
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.ctx.DrawText(
                &wide,
                fmt,
                &r.to_d2d(),
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        };
    }

    // ---- iOS Liquid Glass controls ----

    /// iOS Toggle Switch: 42x24 px capsule, `#30D158` on / `#39393D` off, white thumb with soft
    /// drop shadow and horizontal press-stretch feel during spring transitions.
    pub fn toggle(&self, r: Rect, t: f32, hover: bool) {
        let pill = Rect::new(
            r.x + (r.w - 42.0) * 0.5,
            r.y + (r.h - 24.0) * 0.5,
            42.0,
            24.0,
        );
        let off_bg = Rgba::hex(0x39393D, 1.0);
        let track_col = mix(off_bg, D4::TOGGLE_ON, t);
        self.fill_rr(pill, 12.0, track_col);
        if hover {
            self.fill_rr(pill, 12.0, Rgba::hex(0xFFFFFF, 0.08));
        }
        let rim_alpha = lerp(0.08, 0.16, t.clamp(0.0, 1.0));
        self.stroke_rr(pill, 12.0, Rgba::hex(0xFFFFFF, rim_alpha), 1.0);

        // White thumb (20 px tall) with horizontal stretch during motion / hover.
        let thumb_d = 20.0;
        let mid_motion = 1.0 - (2.0 * t.clamp(0.0, 1.0) - 1.0).abs();
        let stretch = mid_motion * 4.5 + if hover { 1.5 } else { 0.0 };
        let thumb_w = thumb_d + stretch;
        let travel_l = pill.x + 2.0;
        let travel_r = pill.right() - 2.0 - thumb_w;
        let tx = lerp(travel_l, travel_r, t).clamp(pill.x + 1.5, pill.right() - 1.5 - thumb_w);
        let ty = pill.y + 2.0;
        let thumb = Rect::new(tx, ty, thumb_w, thumb_d);

        // Soft drop shadow beneath the thumb.
        self.fill_rr(
            Rect::new(thumb.x - 0.5, thumb.y + 1.25, thumb.w + 1.0, thumb.h + 0.5),
            thumb_d * 0.5,
            Rgba::hex(0x000000, 0.30),
        );
        self.fill_rr(thumb, thumb_d * 0.5, L::KNOB);
    }

    /// iOS Slider: 4 px rounded track, iOS accent fill (`#0A84FF`), 18 px white circular thumb
    /// with soft drop shadow.
    pub fn slider(&self, area: Rect, t: f32, label: &str, hover: bool) {
        let cy = area.y + area.h * 0.5;
        let track = Rect::new(area.x, cy - L::SLIDER_TRACK_H * 0.5, area.w, L::SLIDER_TRACK_H);
        self.fill_rr(track, L::SLIDER_TRACK_H * 0.5, Rgba::hex(0x39393D, 1.0));
        let kx = area.x + t.clamp(0.0, 1.0) * area.w;
        let filled = Rect::new(area.x, track.y, (kx - area.x).max(0.0), track.h);
        self.fill_rr(filled, L::SLIDER_TRACK_H * 0.5, L::ACCENT);

        let kr = if hover { 9.5 } else { 9.0 };
        // Layered soft shadow under the 18 px white thumb.
        self.fill_circle(kx, cy + 1.5, kr + 0.8, Rgba::hex(0x000000, 0.32));
        self.fill_circle(kx, cy + 0.5, kr + 0.3, Rgba::hex(0x000000, 0.16));
        self.fill_circle(kx, cy, kr, L::KNOB);

        let lr = Rect::new(area.right() + 10.0, area.y, L::SLIDER_LABEL_W - 10.0, area.h);
        self.text(label, lr, &self.f.small_right, Rgba::hex(0x8E8E93, 1.0));
    }

    /// iOS Segmented Control: dark capsule track (`#2C2C2E`) with elevated glass/light-tinted
    /// sliding thumb pill and subtle specular border.
    pub fn segmented(&self, area: Rect, labels: &[String], sel: Option<usize>, pos: f32, hover: Option<usize>) {
        let track_r = area.h * 0.5;
        self.fill_rr(area, track_r, Rgba::hex(0x2C2C2E, 1.0));
        self.stroke_rr(area, track_r, Rgba::hex(0xFFFFFF, 0.06), 1.0);
        let segs = seg_rects(area, labels.len());
        let pill_r = (area.h - 4.0) * 0.5;
        for (i, r) in segs.iter().enumerate() {
            if hover == Some(i) && sel != Some(i) {
                self.fill_rr(
                    Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0),
                    pill_r,
                    Rgba::hex(0xFFFFFF, 0.06),
                );
            }
        }
        if let (Some(_), Some(first)) = (sel, segs.first()) {
            let cap = Rect::new(first.x + 2.0 + first.w * pos, first.y + 2.0, first.w - 4.0, first.h - 4.0);
            self.fill_rr(
                Rect::new(cap.x, cap.y + 1.0, cap.w, cap.h),
                pill_r,
                Rgba::hex(0x000000, 0.28),
            );
            self.fill_rr(cap, pill_r, Rgba::hex(0xFFFFFF, 0.20));
            self.stroke_rr(cap, pill_r, Rgba::hex(0xFFFFFF, 0.24), 1.0);
        }
        for (i, r) in segs.iter().enumerate() {
            let inset = Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0);
            let col = if sel == Some(i) { Rgba::hex(0xFFFFFF, 1.0) } else { L::TEXT_DIM };
            self.text(&labels[i], inset, &self.f.label_center, col);
        }
    }

    pub fn dropdown(&self, r: Rect, text: &str, open: bool, hover: bool, dim: bool) {
        let bg = if hover || open {
            Rgba::hex(0x3A3A3C, 1.0)
        } else {
            Rgba::hex(0x2C2C2E, 1.0)
        };
        self.fill_rr(r, L::CTL_RADIUS, bg);
        let border = if open {
            L::ACCENT.with_alpha(0.75)
        } else {
            Rgba::hex(0xFFFFFF, 0.10)
        };
        self.stroke_rr(r, L::CTL_RADIUS, border, 1.0);
        let col = if dim { L::TEXT_DIM } else { L::TEXT };
        self.text(text, Rect::new(r.x + 12.0, r.y, r.w - 34.0, r.h), &self.f.label, col);
        let cx = r.right() - 15.0;
        let cy = r.y + r.h * 0.5;
        self.line(cx - 4.0, cy - 2.0, cx, cy + 2.0, L::TEXT_DIM, 1.5);
        self.line(cx, cy + 2.0, cx + 4.0, cy - 2.0, L::TEXT_DIM, 1.5);
    }

    pub fn popup(&self, popup: Rect, labels: &[String], sel: Option<usize>, hover: Option<usize>) {
        // Soft popover drop shadow.
        self.fill_rr(
            Rect::new(popup.x - 1.0, popup.y + 3.0, popup.w + 2.0, popup.h + 2.0),
            13.0,
            Rgba::hex(0x000000, 0.48),
        );
        self.fill_rr(popup, 12.0, Rgba::hex(0x242426, 0.98));
        self.stroke_rr(popup, 12.0, Rgba::hex(0xFFFFFF, 0.14), 1.0);
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::new(
                popup.x + 4.0,
                popup.y + 4.0 + i as f32 * L::DROP_OPT_H,
                popup.w - 8.0,
                L::DROP_OPT_H,
            );
            if hover == Some(i) {
                self.fill_rr(r, 8.0, Rgba::hex(0xFFFFFF, 0.14));
            }
            let col = L::TEXT;
            self.text(label, Rect::new(r.x + 24.0, r.y, r.w - 28.0, r.h), &self.f.label, col);
            if sel == Some(i) {
                let cx = r.x + 11.0;
                let cy = r.y + r.h * 0.5;
                self.line(cx - 4.0, cy, cx - 1.0, cy + 3.0, L::ACCENT, 1.8);
                self.line(cx - 1.0, cy + 3.0, cx + 4.0, cy - 3.0, L::ACCENT, 1.8);
            }
        }
    }

    pub fn text_field(&self, r: Rect, text: &str, placeholder: &str, focused: bool) {
        let bg = if focused {
            Rgba::hex(0x323236, 1.0)
        } else {
            Rgba::hex(0x2C2C2E, 1.0)
        };
        self.fill_rr(r, L::CTL_RADIUS, bg);
        let border = if focused {
            L::ACCENT.with_alpha(0.85)
        } else {
            Rgba::hex(0xFFFFFF, 0.08)
        };
        self.stroke_rr(r, L::CTL_RADIUS, border, 1.0);
        let inner = Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h);
        if text.is_empty() && !focused {
            self.text(placeholder, inner, &self.f.label, L::TEXT_FAINT);
        } else if focused {
            let shown = format!("{text}|");
            // Trailing alignment keeps the caret visible for long entries.
            let fmt = if text.chars().count() > 26 { &self.f.label_right } else { &self.f.label };
            self.text(&shown, inner, fmt, L::TEXT);
        } else {
            self.text(text, inner, &self.f.label, L::TEXT);
        }
    }

    /// iOS tinted capsule button with hover feedback and subtle specular rim.
    pub fn button(&self, r: Rect, label: &str, hover: bool, primary: bool, danger: bool) {
        let rad = r.h * 0.5;
        let (bg, border, col) = if primary {
            let bg = if hover { Rgba::hex(0x2693FF, 1.0) } else { L::ACCENT };
            (bg, Rgba::hex(0xFFFFFF, 0.24), Rgba::hex(0xFFFFFF, 1.0))
        } else if danger {
            let bg = if hover { Rgba::hex(0xFF453A, 0.24) } else { Rgba::hex(0xFF453A, 0.15) };
            (bg, Rgba::hex(0xFF453A, 0.30), L::DANGER)
        } else {
            let bg = if hover { Rgba::hex(0xFFFFFF, 0.16) } else { Rgba::hex(0xFFFFFF, 0.10) };
            (bg, Rgba::hex(0xFFFFFF, 0.14), L::TEXT)
        };
        self.fill_rr(r, rad, bg);
        self.stroke_rr(r, rad, border, 1.0);
        self.text(label, r, &self.f.label_center, col);
    }

    pub fn page_row(&self, r: Rect, name: &str, visible: bool, on_t: f32, hover: bool, dragging: bool, toggle: Rect) {
        let bg = if dragging {
            Rgba::hex(0xFFFFFF, 0.12)
        } else if hover {
            Rgba::hex(0xFFFFFF, 0.05)
        } else {
            Rgba::hex(0, 0.0)
        };
        if bg.a > 0.0 {
            self.fill_rr(Rect::new(r.x + 4.0, r.y + 1.0, r.w - 8.0, r.h - 2.0), 10.0, bg);
        }
        // Grip (six dots)
        for col in 0..2 {
            for row in 0..3 {
                self.fill_circle(
                    r.x + 18.0 + col as f32 * 5.0,
                    r.y + r.h * 0.5 - 5.0 + row as f32 * 5.0,
                    1.3,
                    Rgba::hex(0x8E8E93, 0.75),
                );
            }
        }
        let col = if visible { L::TEXT } else { L::TEXT_FAINT };
        self.text(name, Rect::new(r.x + 38.0, r.y, r.w - 116.0, r.h), &self.f.label, col);
        self.toggle(toggle, on_t, false);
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
}
