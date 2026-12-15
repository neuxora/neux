//! Shared Direct2D helpers for pages 3-5: progress ring, text field.

use crate::render::compositor::NativeCompositor;
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{colors, page_layout, Rgba};
use crate::render::ui_expanded::{fill_rrect, HitRect};

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;

/// Circular progress: full track plus a clockwise arc from 12 o'clock covering `frac`.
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
    if let Ok(b) = comp.create_brush(colors::TRACK_BG.with_alpha(colors::TRACK_BG.a * alpha).to_d2d()) {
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
        ctx.DrawGeometry(&geom, &brush, width, None);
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

fn rect_f(r: HitRect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

/// Single-line text field with placeholder, focus outline and caret (scrolls to keep it visible).
pub unsafe fn draw_text_field(
    comp: &NativeCompositor,
    r: HitRect,
    placeholder: &str,
    input: &TextBuffer,
    focused: bool,
    alpha: f32,
) {
    let ctx = &comp.d2d_ctx;
    fill_rrect(comp, r, page_layout::FIELD_RADIUS, colors::FIELD_BG, alpha);
    if focused {
        if let Ok(b) = comp.create_brush(
            colors::FIELD_FOCUS_STROKE.with_alpha(colors::FIELD_FOCUS_STROKE.a * alpha).to_d2d(),
        ) {
            ctx.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect_f(r),
                    radiusX: page_layout::FIELD_RADIUS,
                    radiusY: page_layout::FIELD_RADIUS,
                },
                &b,
                1.2,
                None,
            );
        }
    }
    let inner = HitRect::new(r.left + 10.0, r.top, r.right - 10.0, r.bottom);
    let fmt = &comp.formats.expanded_subtitle;
    let (text, col) = if input.is_empty() {
        (placeholder, colors::TEXT_MUTED)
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
