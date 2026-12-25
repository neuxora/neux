//! Shared Direct2D helpers for the expanded pages (design-spec §6 "Dynamic Island" language):
//! progress ring, round controls with hover/press springs, segmented control with a sliding
//! capsule, borderless list rows, tracks, empty states. No strokes, no gray cards.

use std::cell::RefCell;

use crate::render::compositor::{rect, Align, LayerFx, NativeCompositor};
use crate::render::icons::{self, Icon, SymbolEffect};
use crate::render::motion::{Motion, MotionPreset};
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{colors, expanded_layout as el, icon_size, page_layout, relative_luminance, Rgba, TextStyle};
use crate::render::ui_expanded::{fill_rrect, ExpandedViewModel, HitRect};

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_ELLIPSE, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};

fn rect_f(r: HitRect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

/// Linear blend of two colors (`t` clamped to 0..1).
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub fn is_hot(p: Option<(f32, f32)>, r: HitRect) -> bool {
    p.is_some_and(|(x, y)| r.contains(x, y))
}

/// Window of a list of `total` items showing `visible` at once: `(first index, max scroll)`.
/// `scroll` is clamped, so a stale offset after items were removed stays valid.
pub fn scroll_window(scroll: usize, total: usize, visible: usize) -> (usize, usize) {
    let max = total.saturating_sub(visible);
    (scroll.min(max), max)
}

/// Next scroll offset after one wheel notch (`down` = towards later items), clamped to `0..=max`.
pub fn scroll_step(scroll: usize, max: usize, down: bool) -> usize {
    if down { (scroll + 1).min(max) } else { scroll.min(max).saturating_sub(1) }
}

/// Type-ramp text inside `r` (vertically centered, ellipsis-trimmed) with `alpha` applied.
pub fn put_text(
    comp: &NativeCompositor,
    s: &str,
    style: TextStyle,
    r: HitRect,
    col: Rgba,
    align: Align,
    alpha: f32,
) {
    comp.text(s, style, rect_f(r), col.fade(alpha), align);
}

/// Same with tabular figures (timers, times, counters).
pub fn put_text_tnum(
    comp: &NativeCompositor,
    s: &str,
    style: TextStyle,
    r: HitRect,
    col: Rgba,
    align: Align,
    alpha: f32,
) {
    comp.text_tnum(s, style, rect_f(r), col.fade(alpha), align);
}

thread_local! {
    /// key -> (previous text, current text) of each [`rolling_text`] call site.
    static ROLL: RefCell<std::collections::HashMap<String, (String, String)>> = RefCell::new(Default::default());
}

/// Per-character (old, new) pairs of a roll, or `None` when the lengths differ (whole string rolls).
pub fn roll_pairs(prev: &str, cur: &str) -> Option<Vec<(char, char)>> {
    (prev.chars().count() == cur.chars().count()).then(|| prev.chars().zip(cur.chars()).collect())
}

/// Tabular text whose changed characters roll (digit-roll): the old glyph slides up and fades out
/// while the new one rises in from below, on a spring keyed `key`. Unchanged characters stay still.
#[allow(clippy::too_many_arguments)]
pub fn rolling_text(
    comp: &NativeCompositor,
    ui: &Ui<'_>,
    key: &str,
    s: &str,
    style: TextStyle,
    r: HitRect,
    col: Rgba,
    align: Align,
    alpha: f32,
) {
    let prev = ROLL.with(|m| {
        let mut m = m.borrow_mut();
        let e = m.entry(key.to_string()).or_insert_with(|| (s.to_string(), s.to_string()));
        if e.1 != s {
            e.0 = std::mem::replace(&mut e.1, s.to_string());
            ui.fx.borrow_mut().snap(key, 0.0);
        }
        e.0.clone()
    });
    let t = ui.spring(key, 1.0, MotionPreset::Content).clamp(0.0, 1.0);
    if t >= 0.999 || prev == s {
        put_text_tnum(comp, s, style, r, col, align, alpha);
        return;
    }
    let lift = (r.bottom - r.top) * 0.55;
    let at = |cell: HitRect, dy: f32| HitRect::new(cell.left, cell.top + dy, cell.right, cell.bottom + dy);
    unsafe { comp.d2d_ctx.PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_ALIASED) };
    match roll_pairs(&prev, s) {
        None => {
            put_text_tnum(comp, &prev, style, at(r, -t * lift), col, align, alpha * (1.0 - t));
            put_text_tnum(comp, s, style, at(r, (1.0 - t) * lift), col, align, alpha * t);
        }
        Some(pairs) => {
            let w = comp.measure_text(s, style, true);
            let x0 = match align {
                Align::Leading => r.left,
                Align::Trailing => r.right - w,
                Align::Center => (r.left + r.right - w) * 0.5,
            };
            let mut prefix = String::new();
            let mut x = x0;
            for (old, new) in pairs {
                prefix.push(new);
                let x_next = x0 + comp.measure_text(&prefix, style, true);
                let cell = HitRect::new(x, r.top, x_next + 4.0, r.bottom);
                let (o, n) = (old.to_string(), new.to_string());
                if old == new {
                    put_text_tnum(comp, &n, style, cell, col, Align::Leading, alpha);
                } else {
                    put_text_tnum(comp, &o, style, at(cell, -t * lift), col, Align::Leading, alpha * (1.0 - t));
                    put_text_tnum(comp, &n, style, at(cell, (1.0 - t) * lift), col, Align::Leading, alpha * t);
                }
                x = x_next;
            }
        }
    }
    unsafe { comp.d2d_ctx.PopAxisAlignedClip() };
}

/// Horizontal offset (px, content moves left by this much) of a ping-pong marquee at time `t`:
/// pause, scroll at 30 px/s, pause, scroll back. 0 when the text fits.
pub fn marquee_offset(t: f32, text_w: f32, avail: f32) -> f32 {
    let travel = text_w - avail;
    if travel <= 0.5 {
        return 0.0;
    }
    let (pause, speed) = (el::MARQUEE_PAUSE, el::MARQUEE_SPEED);
    let run = travel / speed;
    let m = t.rem_euclid(2.0 * (pause + run));
    if m < pause {
        0.0
    } else if m < pause + run {
        (m - pause) * speed
    } else if m < 2.0 * pause + run {
        travel
    } else {
        travel - (m - 2.0 * pause - run) * speed
    }
}

/// Everything a control needs to animate: the keyed spring store plus pointer / press position.
pub struct Ui<'a> {
    pub fx: &'a RefCell<Motion>,
    pub hover: Option<(f32, f32)>,
    pub press: Option<(f32, f32)>,
}

impl<'a> Ui<'a> {
    pub fn from_vm(vm: &'a ExpandedViewModel<'_>) -> Self {
        Ui { fx: vm.fx, hover: vm.hover_logical, press: vm.press }
    }

    pub fn spring(&self, key: &str, target: f32, preset: MotionPreset) -> f32 {
        self.fx.borrow_mut().spring(key, target, preset)
    }

    /// Hover amount 0..1 of `r` (spring).
    pub fn hover_t(&self, key: &str, r: HitRect) -> f32 {
        self.spring(&format!("{key}.h"), is_hot(self.hover, r) as u8 as f32, MotionPreset::Content)
    }
}

/// Glyph inside a round control.
#[derive(Clone, Copy)]
pub enum Glyph {
    Icon(Icon),
    /// `PlayPauseMorph` at `t` (0 = play, 1 = pause).
    PlayPause(f32),
}

/// Round control: FILL circle (FILL_HOVER on hover via spring, `accent` = filled primary button),
/// press scale 0.90 with a spring back, icon 20 px.
pub fn round_button(
    comp: &NativeCompositor,
    ui: &Ui<'_>,
    key: &str,
    r: HitRect,
    glyph: Glyph,
    accent: Option<Rgba>,
    alpha: f32,
) {
    let h = ui.hover_t(key, r);
    let p = ui.spring(&format!("{key}.p"), is_hot(ui.press, r) as u8 as f32, MotionPreset::Press);
    let scale = 1.0 - (1.0 - el::PRESS_SCALE) * p.clamp(0.0, 1.2);
    let center = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
    let size = r.right - r.left;
    let (fill, ink) = match accent {
        Some(a) => (mix(a, colors::TEXT_PRIMARY, 0.18 * h), colors::ISLAND_BG),
        None => (mix(colors::FILL, colors::FILL_HOVER, h), colors::TEXT_PRIMARY),
    };
    let reduced = comp.reduced_motion.get();
    comp.with_layer(LayerFx::new(1.0, scale, (0.0, 0.0), 0.0, center), |c| {
        c.fill_squircle((r.left, r.top, r.right, r.bottom), size * 0.5, fill.fade(alpha));
        match glyph {
            Glyph::Icon(ic) => {
                let (eff, t) = match ic {
                    Icon::Settings | Icon::Sun | Icon::Brightness if h > 0.01 => (SymbolEffect::Rotate, h * 0.25),
                    _ if p > 0.02 => (SymbolEffect::Bounce, p * 0.14),
                    _ if h > 0.02 && h < 0.98 => (SymbolEffect::Bounce, h * 0.22),
                    _ => (SymbolEffect::None, 0.0),
                };
                icons::draw_animated(c, ic, center, icon_size::BUTTON, ink, alpha, eff, t, reduced);
            }
            Glyph::PlayPause(t) => icons::play_pause_morph(c, center, icon_size::BUTTON, t, ink, alpha),
        }
    });
}

/// Small borderless icon button (clear, remove, nav chevrons): no fill at rest, FILL circle on
/// hover (spring), icon `px` big, press scale 0.90.
pub fn icon_button(comp: &NativeCompositor, ui: &Ui<'_>, key: &str, r: HitRect, icon: Icon, px: f32, alpha: f32) {
    let h = ui.hover_t(key, r);
    let p = ui.spring(&format!("{key}.p"), is_hot(ui.press, r) as u8 as f32, MotionPreset::Press);
    let scale = 1.0 - (1.0 - el::PRESS_SCALE) * p.clamp(0.0, 1.2);
    let center = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
    let reduced = comp.reduced_motion.get();
    let (eff, t) = match icon {
        Icon::Settings | Icon::Sun | Icon::Brightness if h > 0.01 => (SymbolEffect::Rotate, h * 0.25),
        _ if p > 0.02 => (SymbolEffect::Bounce, p * 0.14),
        _ if h > 0.02 && h < 0.98 => (SymbolEffect::Bounce, h * 0.22),
        _ => (SymbolEffect::None, 0.0),
    };
    comp.with_layer(LayerFx::new(1.0, scale, (0.0, 0.0), 0.0, center), |c| {
        let rad = (r.right - r.left) * 0.5;
        c.fill_squircle((r.left, r.top, r.right, r.bottom), rad, colors::FILL.fade(alpha * h.clamp(0.0, 1.0)));
        icons::draw_animated(c, icon, center, px, mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY, h), alpha, eff, t, reduced);
    });
}

/// Borderless list row hover: FILL, rounded 10, fading with a spring. Returns the hover amount.
pub fn row_hover(comp: &NativeCompositor, ui: &Ui<'_>, key: &str, r: HitRect, alpha: f32) -> f32 {
    let h = ui.hover_t(key, r);
    if h > 0.01 {
        comp.fill_squircle((r.left, r.top, r.right, r.bottom), el::ROW_RADIUS, colors::FILL.fade(alpha * h));
    }
    h
}

/// Ink that stays readable on a filled `bg` in both themes.
pub fn on_fill(bg: Rgba) -> Rgba {
    if relative_luminance(bg) > 0.36 { colors::ISLAND_BG } else { colors::TEXT_PRIMARY }
}

/// Soft borderless group behind list rows or a widget (`hover` 0..1 brightens it).
pub fn card(comp: &NativeCompositor, r: HitRect, radius: f32, hover: f32, alpha: f32) {
    let fill = colors::FILL.with_alpha(0.07 + 0.04 * hover.clamp(0.0, 1.0));
    comp.fill_squircle((r.left, r.top, r.right, r.bottom), radius, fill.fade(alpha));
    comp.glass_rim((r.left, r.top, r.right, r.bottom), radius, alpha);
}

/// Capsule button with a centered optional icon + label. `accent` marks the page's one primary
/// action; every other button is neutral.
#[allow(clippy::too_many_arguments)]
pub fn pill_button(
    comp: &NativeCompositor,
    ui: &Ui<'_>,
    key: &str,
    r: HitRect,
    icon: Option<Icon>,
    label: &str,
    accent: Option<Rgba>,
    alpha: f32,
) {
    let h = ui.hover_t(key, r);
    let p = ui.spring(&format!("{key}.p"), is_hot(ui.press, r) as u8 as f32, MotionPreset::Press);
    let scale = 1.0 - (1.0 - el::PRESS_SCALE) * 0.5 * p.clamp(0.0, 1.2);
    let center = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
    let (fill, ink) = match accent {
        Some(a) => (mix(a, colors::TEXT_PRIMARY, 0.14 * h), on_fill(a)),
        None => (mix(colors::FILL, colors::FILL_HOVER, h), colors::TEXT_PRIMARY),
    };
    let draw = || {
        comp.with_layer(LayerFx::new(1.0, scale, (0.0, 0.0), 0.0, center), |c| {
            c.fill_squircle((r.left, r.top, r.right, r.bottom), (r.bottom - r.top) * 0.5, fill.fade(alpha));
            let icon_w = if icon.is_some() { 17.0 } else { 0.0 };
            let text_w = c.measure_text(label, TextStyle::Compact, false).min(r.right - r.left - icon_w - 12.0);
            let x = center.0 - (icon_w + text_w) * 0.5;
            if let Some(ic) = icon {
                icons::draw(c, ic, (x + 6.0, center.1), 12.0, ink, alpha);
            }
            let cell = HitRect::new(x + icon_w, r.top, x + icon_w + text_w + 2.0, r.bottom);
            put_text(c, label, TextStyle::Compact, cell, ink, Align::Leading, alpha);
        });
    };
    // White on an accent fill stays white in the light theme.
    if accent.is_some() { comp.with_light_ink_remap(false, draw) } else { draw() }
}

/// Hairline list separator (0.08 white).
pub fn separator(comp: &NativeCompositor, x0: f32, x1: f32, y: f32, alpha: f32) {
    comp.fill_squircle((x0, y, x1, y + 1.0), 0.0, colors::SEPARATOR.fade(alpha));
}

/// Segmented control with a sliding selection capsule (spring on `key`). Returns one rect per label.
pub fn segmented(
    comp: &NativeCompositor,
    ui: &Ui<'_>,
    key: &str,
    r: HitRect,
    labels: &[&str],
    sel: usize,
    alpha: f32,
) -> Vec<HitRect> {
    let n = labels.len().max(1);
    let seg_w = (r.right - r.left) / n as f32;
    let h = r.bottom - r.top;
    comp.fill_squircle((r.left, r.top, r.right, r.bottom), h * 0.5, colors::FILL.fade(alpha));
    let t = ui.spring(key, sel as f32, MotionPreset::Content);
    let l = r.left + t * seg_w + 2.0;
    comp.fill_squircle((l, r.top + 2.0, l + seg_w - 4.0, r.bottom - 2.0), (h - 4.0) * 0.5, colors::SEGMENT_ACTIVE.fade(alpha));
    let mut out = Vec::with_capacity(n);
    for (i, lab) in labels.iter().enumerate() {
        let cell = HitRect::new(r.left + i as f32 * seg_w, r.top, r.left + (i + 1) as f32 * seg_w, r.bottom);
        let on = 1.0 - (t - i as f32).abs().min(1.0);
        let col = mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY, on);
        put_text(comp, lab, TextStyle::Caption, cell, col, Align::Center, alpha);
        out.push(cell);
    }
    out
}

/// 4 px rounded track with an accent fill covering `frac` (0..1).
pub fn progress_bar(comp: &NativeCompositor, left: f32, right: f32, top: f32, frac: f32, accent: Rgba, alpha: f32) {
    let h = el::TRACK_H;
    comp.fill_squircle((left, top, right, top + h), h * 0.5, colors::TRACK_BG.fade(alpha));
    let frac = frac.clamp(0.0, 1.0);
    if frac > 0.001 {
        let w = ((right - left) * frac).max(h);
        comp.fill_squircle((left, top, left + w, top + h), h * 0.5, accent.fade(alpha));
    }
}

/// FILL tile with a centered Fluent icon (`tint` = icon color), e.g. missing art / empty states.
pub fn icon_tile(comp: &NativeCompositor, r: HitRect, radius: f32, icon: Icon, size: f32, tint: Rgba, alpha: f32) {
    comp.fill_squircle((r.left, r.top, r.right, r.bottom), radius, colors::FILL.fade(alpha));
    icons::draw(comp, icon, ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5), size, tint, alpha);
}

/// Clean empty state: 56 px icon tile + title + subtitle, centered in `area`.
pub fn empty_state(comp: &NativeCompositor, area: HitRect, icon: Icon, title: &str, subtitle: &str, tint: Rgba, alpha: f32) {
    let cx = (area.left + area.right) * 0.5;
    let total = el::ART + 8.0 + 20.0 + 16.0;
    let top = ((area.top + area.bottom) * 0.5 - total * 0.5).max(area.top);
    icon_tile(
        comp,
        HitRect::new(cx - el::ART * 0.5, top, cx + el::ART * 0.5, top + el::ART),
        el::ART_RADIUS + 4.0,
        icon,
        icon_size::LEADING,
        tint,
        alpha,
    );
    let ty = top + el::ART + 8.0;
    put_text(comp, title, TextStyle::Title, HitRect::new(area.left, ty, area.right, ty + 20.0), colors::TEXT_PRIMARY, Align::Center, alpha);
    put_text(comp, subtitle, TextStyle::Caption, HitRect::new(area.left, ty + 20.0, area.right, ty + 36.0), colors::TEXT_SECONDARY, Align::Center, alpha);
}

/// Circular progress: full track plus a clockwise round-capped arc from 12 o'clock covering `frac`.
pub unsafe fn draw_arc_ring(
    comp: &NativeCompositor,
    cx: f32,
    cy: f32,
    r: f32,
    width: f32,
    frac: f32,
    color: Rgba,
    alpha: f32,
) {
    let ctx = &comp.d2d_ctx;
    let ellipse = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r };
    if let Ok(b) = comp.create_brush(comp.remap_ink(colors::TRACK_BG.with_alpha(colors::TRACK_BG.a * alpha)).to_d2d()) {
        ctx.DrawEllipse(&ellipse, &b, width, None);
    }
    let frac = frac.clamp(0.0, 1.0);
    if frac < 0.004 {
        return;
    }
    let Ok(brush) = comp.create_brush(color.with_alpha(color.a * alpha).to_d2d()) else {
        return;
    };
    if frac > 0.996 {
        ctx.DrawEllipse(&ellipse, &brush, width, None);
        return;
    }
    let ang = frac * std::f32::consts::TAU;
    let start = D2D_POINT_2F { x: cx, y: cy - r };
    let end = D2D_POINT_2F { x: cx + r * ang.sin(), y: cy - r * ang.cos() };
    let Ok(geom) = comp.d2d_factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = geom.Open() else {
        return;
    };
    sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
    sink.AddArc(&D2D1_ARC_SEGMENT {
        point: end,
        size: D2D_SIZE_F { width: r, height: r },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: if frac > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
    });
    sink.EndFigure(D2D1_FIGURE_END_OPEN);
    if sink.Close().is_ok() {
        ctx.DrawGeometry(&geom, &brush, width, &comp.round_stroke);
    }
}

pub unsafe fn fill_circle(comp: &NativeCompositor, cx: f32, cy: f32, r: f32, col: Rgba, alpha: f32) {
    if let Ok(b) = comp.create_brush(col.with_alpha(col.a * alpha).to_d2d()) {
        comp.d2d_ctx.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r },
            &b,
        );
    }
}

pub unsafe fn stroke_circle(
    comp: &NativeCompositor,
    cx: f32,
    cy: f32,
    r: f32,
    w: f32,
    col: Rgba,
    alpha: f32,
) {
    if let Ok(b) = comp.create_brush(col.with_alpha(col.a * alpha).to_d2d()) {
        comp.d2d_ctx.DrawEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r },
            &b,
            w,
            None,
        );
    }
}

/// Checkbox: empty ring (`TEXT_TERTIARY`) that fills with `accent` while a check draws on
/// (`t` 0..1, spring). `dim` fades the whole thing (locked rows).
pub unsafe fn checkbox(comp: &NativeCompositor, cx: f32, cy: f32, t: f32, accent: Rgba, dim: f32, alpha: f32) {
    let r = el::CHECK * 0.5;
    let t = t.clamp(0.0, 1.0);
    stroke_circle(comp, cx, cy, r - 0.75, 1.5, colors::TEXT_TERTIARY, alpha * dim * (1.0 - t));
    if t > 0.01 {
        fill_circle(comp, cx, cy, r, accent, alpha * t);
        icons::draw_animated(
            comp,
            Icon::Check,
            (cx, cy),
            r * 1.25,
            on_fill(accent),
            alpha,
            SymbolEffect::DrawOn(t),
            0.0,
            comp.reduced_motion.get(),
        );
    }
}

/// Single-line text field: FILL capsule (FILL_HOVER while focused, no outline), leading add icon,
/// placeholder, caret (scrolls to stay visible).
pub unsafe fn draw_text_field(
    comp: &NativeCompositor,
    r: HitRect,
    placeholder: &str,
    input: &TextBuffer,
    focused: bool,
    alpha: f32,
) {
    use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
    use windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP;

    let ctx = &comp.d2d_ctx;
    let bg = if focused { colors::FILL_HOVER } else { colors::FIELD_BG };
    fill_rrect(comp, r, page_layout::FIELD_RADIUS, bg, alpha);
    let mid_y = (r.top + r.bottom) * 0.5;
    icons::draw(comp, Icon::Add, (r.left + 15.0, mid_y), el::LIST_ICON, if focused { colors::TEXT_PRIMARY } else { colors::TEXT_TERTIARY }, alpha);
    let inner = HitRect::new(r.left + 30.0, r.top, r.right - 10.0, r.bottom);
    let fmt = &comp.formats.expanded_subtitle;
    let (text, col) = if input.is_empty() {
        (placeholder, colors::TEXT_TERTIARY)
    } else {
        (input.text(), colors::TEXT_PRIMARY)
    };
    let caret_x = comp.text_width(input.before_caret(), fmt);
    let scroll = (caret_x - (inner.right - inner.left - 4.0)).max(0.0);

    ctx.PushAxisAlignedClip(&rect_f(inner), D2D1_ANTIALIAS_MODE_ALIASED);
    if let Ok(b) = comp.create_brush(col.with_alpha(col.a * alpha).to_d2d()) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        ctx.DrawText(
            &wide,
            fmt,
            &D2D_RECT_F {
                left: inner.left - scroll,
                top: inner.top,
                right: inner.left - scroll + 4096.0,
                bottom: inner.bottom,
            },
            &b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
    if focused {
        if let Ok(b) = comp.create_brush(colors::CARET.with_alpha(colors::CARET.a * alpha).to_d2d()) {
            let x = inner.left - scroll + caret_x;
            ctx.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top: r.top + 7.0,
                    right: x + page_layout::CARET_W,
                    bottom: r.bottom - 7.0,
                },
                &b,
            );
        }
    }
    ctx.PopAxisAlignedClip();
}

/// Rect helper kept for pages that build D2D rects from logical coordinates.
pub fn d2d_rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    rect(l, t, r, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_pairs_per_char_or_whole() {
        let p = roll_pairs("24:59", "25:00").unwrap();
        let changed: Vec<usize> = p.iter().enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
        assert_eq!(changed, vec![1, 3, 4]);
        assert!(roll_pairs("9%", "10%").is_none());
    }

    #[test]
    fn list_scroll_window_clamps() {
        assert_eq!(scroll_window(0, 10, 4), (0, 6));
        assert_eq!(scroll_window(9, 10, 4), (6, 6));
        assert_eq!(scroll_window(3, 3, 4), (0, 0));
        assert_eq!(scroll_step(0, 6, true), 1);
        assert_eq!(scroll_step(6, 6, true), 6);
        assert_eq!(scroll_step(0, 6, false), 0);
        assert_eq!(scroll_step(9, 6, false), 5);
    }

    #[test]
    fn marquee_pauses_scrolls_and_returns() {
        // avail 100, text 160 -> travel 60 px = 2 s at 30 px/s.
        assert_eq!(marquee_offset(0.0, 160.0, 100.0), 0.0);
        assert_eq!(marquee_offset(1.4, 160.0, 100.0), 0.0);
        assert!((marquee_offset(2.5, 160.0, 100.0) - 30.0).abs() < 1e-3);
        assert_eq!(marquee_offset(3.6, 160.0, 100.0), 60.0);
        assert!((marquee_offset(6.1, 160.0, 100.0) - 27.0).abs() < 1e-3);
        // Loops, and never moves when the text fits.
        assert_eq!(marquee_offset(7.0, 160.0, 100.0), marquee_offset(0.0, 160.0, 100.0));
        assert_eq!(marquee_offset(5.0, 90.0, 100.0), 0.0);
    }

    #[test]
    fn mix_blends_and_clamps() {
        let m = mix(colors::FILL, colors::FILL_HOVER, 0.5);
        assert!((m.a - 0.13).abs() < 1e-5);
        assert_eq!(mix(colors::FILL, colors::FILL_HOVER, 2.0).a, colors::FILL_HOVER.a);
    }
}
