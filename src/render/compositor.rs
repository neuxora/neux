//! Native Win32 + D3D11 + Direct2D + DirectWrite + DirectComposition + WinRT HostBackdropBrush compositor.
//! Zero WebView2, zero Tauri — 100% GPU-accelerated native rendering with dynamic `SetWindowRgn` click-through.

use crate::render::tokens::{
    ShadowSpec, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W, CLASSIC_EAR_RADIUS, CORNER_SMOOTHING,
    MAX_ACTIVE_LOGICAL_H, MAX_ACTIVE_LOGICAL_W,
};

/// One segment of a plain-data path (testable without Direct2D).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    Move((f32, f32)),
    Line((f32, f32)),
    /// control 1, control 2, end
    Cubic((f32, f32), (f32, f32), (f32, f32)),
}

impl Seg {
    pub fn end(&self) -> (f32, f32) {
        match *self {
            Seg::Move(p) | Seg::Line(p) | Seg::Cubic(_, _, p) => p,
        }
    }
}

/// Quarter-circle cubic handle constant.
const KAPPA: f32 = 0.552_284_75;

type Pt = (f32, f32);

/// Continuous ("squircle") corner in the local top-right frame: the corner point is the origin and
/// the path runs from `(-p, 0)` to `(0, p)` as line-in, 3 cubics (curve, arc, curve), line-out.
/// Returns `(p, start, [[c1, c2, end]; 3])`. `budget` = max extent along an edge (half the side).
fn corner_local(radius: f32, smoothing: f32, budget: f32) -> Option<(f32, [[Pt; 3]; 3])> {
    let mut r = radius.min(budget);
    if r <= 0.01 {
        return None;
    }
    let mut s = smoothing.clamp(0.0, 1.0);
    if (1.0 + s) * r > budget {
        s = (budget / r - 1.0).clamp(0.0, s);
    }
    r = r.min(budget);
    let p = (1.0 + s) * r;
    let beta = (90.0 * (1.0 - s)).to_radians();
    let alpha = (45.0 * s).to_radians();
    let p3p4 = r * (alpha / 2.0).tan();
    let arc_len = (beta / 2.0).sin() * r * std::f32::consts::SQRT_2;
    let c = p3p4 * alpha.cos();
    let d = c * alpha.tan();
    let b = (p - arc_len - c - d) / 3.0;
    let a = 2.0 * b;

    let p0 = (-p, 0.0);
    let e1 = (p0.0 + a + b + c, d);
    let c1 = [(p0.0 + a, 0.0), (p0.0 + a + b, 0.0), e1];
    let a_end = (e1.0 + arc_len, e1.1 + arc_len);
    let h = r * 4.0 / 3.0 * (beta / 4.0).tan();
    let t0 = (alpha.cos(), alpha.sin());
    let t1 = ((alpha + beta).cos(), (alpha + beta).sin());
    let arc = [
        (e1.0 + h * t0.0, e1.1 + h * t0.1),
        (a_end.0 - h * t1.0, a_end.1 - h * t1.1),
        a_end,
    ];
    let c3 = [
        (a_end.0 + d, a_end.1 + c),
        (a_end.0 + d, a_end.1 + b + c),
        (a_end.0 + d, a_end.1 + a + b + c),
    ];
    Some((p, [c1, arc, c3]))
}

/// Closed continuous-corner outline (clockwise). `rect` = `(left, top, right, bottom)`,
/// `radii` = `[top-left, top-right, bottom-right, bottom-left]`. With `ears > 0` the top edge is
/// flush and widened by concave ears of that radius (Notch style); the top radii are ignored.
pub fn squircle_path(rect: (f32, f32, f32, f32), radii: [f32; 4], ears: f32) -> Vec<Seg> {
    squircle_path_with(rect, radii, ears, CORNER_SMOOTHING)
}

pub fn squircle_path_with(
    rect: (f32, f32, f32, f32),
    radii: [f32; 4],
    ears: f32,
    smoothing: f32,
) -> Vec<Seg> {
    let (l, t, r, b) = rect;
    let budget = ((r - l).min(b - t)) * 0.5;
    // Map a local top-right-frame point into absolute space for corner `i`.
    let place = |i: usize, (x, y): Pt| -> Pt {
        match i {
            1 => (r + x, t + y),
            2 => (r - y, b + x),
            3 => (l - x, b - y),
            _ => (l + y, t - x),
        }
    };
    // (start, cubics, end) of corner i, or the bare corner point when the radius is 0.
    let corner = |i: usize| -> (Pt, Vec<Seg>, Pt) {
        let origin = place(i, (0.0, 0.0));
        match corner_local(radii[i], smoothing, budget) {
            None => (origin, vec![], origin),
            Some((p, cs)) => {
                let segs: Vec<Seg> = cs
                    .iter()
                    .map(|c| Seg::Cubic(place(i, c[0]), place(i, c[1]), place(i, c[2])))
                    .collect();
                (place(i, (-p, 0.0)), segs, place(i, (0.0, p)))
            }
        }
    };
    let mut out = Vec::with_capacity(20);
    let ear = ears.max(0.0).min((b - t) * 0.5);
    let tr = corner(1);
    let br = corner(2);
    let bl = corner(3);
    let tl = corner(0);
    if ear > 0.0 {
        let k = KAPPA * ear;
        out.push(Seg::Move((l - ear, t)));
        out.push(Seg::Line((r + ear, t)));
        out.push(Seg::Cubic((r + ear - k, t), (r, t + ear - k), (r, t + ear)));
        out.push(Seg::Line(br.0));
        out.extend(br.1.iter().copied());
        out.push(Seg::Line(bl.0));
        out.extend(bl.1.iter().copied());
        out.push(Seg::Line((l, t + ear)));
        out.push(Seg::Cubic((l, t + ear - k), (l - ear + k, t), (l - ear, t)));
    } else {
        out.push(Seg::Move(tl.2));
        out.push(Seg::Line(tr.0));
        out.extend(tr.1.iter().copied());
        out.push(Seg::Line(br.0));
        out.extend(br.1.iter().copied());
        out.push(Seg::Line(bl.0));
        out.extend(bl.1.iter().copied());
        out.push(Seg::Line(tl.0));
        out.extend(tl.1.iter().copied());
    }
    out
}

/// Active logical pill rectangle inside the `740 x 320` logical canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillRect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    /// Bottom corner radius (Notch) / all corners (Pill).
    pub corner_radius: f32,
    /// Notch style: flush with the screen top, concave ears, square top corners.
    pub classic_attached: bool,
    /// Visual drop shadow (not part of the hit region, only of the paint region).
    pub shadow: Option<ShadowSpec>,
}

impl PillRect {
    /// Center a pill horizontally inside the `740` logical canvas at `top_offset`.
    pub fn centered(
        width: f32,
        height: f32,
        corner_radius: f32,
        top_offset: f32,
        classic_attached: bool,
    ) -> Self {
        let clamped_w = width.clamp(60.0, MAX_ACTIVE_LOGICAL_W);
        let clamped_h = height.clamp(20.0, MAX_ACTIVE_LOGICAL_H);
        let left = (CANVAS_LOGICAL_W - clamped_w) * 0.5;
        let top = if classic_attached { 0.0 } else { top_offset };
        Self {
            left,
            top,
            width: clamped_w,
            height: clamped_h,
            corner_radius: corner_radius.min(clamped_h * 0.5),
            classic_attached,
            shadow: None,
        }
    }

    pub fn with_shadow(mut self, shadow: Option<ShadowSpec>) -> Self {
        self.shadow = shadow;
        self
    }

    /// The pill on its way out through the top screen edge: `hide` 0 = at rest, 1 = gone. Below 0
    /// (the overshoot when it comes back) a Notch stretches down, so it never leaves the edge.
    pub fn tucked(mut self, hide: f32) -> Self {
        let d = (self.bottom() + 12.0) * hide;
        if self.classic_attached && d < 0.0 {
            self.height -= d;
        } else {
            self.top -= d;
        }
        self
    }

    /// Ear radius (0 for the Pill style).
    pub fn ears(&self) -> f32 {
        if self.classic_attached {
            CLASSIC_EAR_RADIUS.min(self.height * 0.45)
        } else {
            0.0
        }
    }

    /// Outline of the shell: Notch = flush top + ears + squircle bottom corners; Pill = squircle all around.
    pub fn outline(&self) -> Vec<Seg> {
        let r = self.corner_radius;
        let radii = if self.classic_attached { [0.0, 0.0, r, r] } else { [r; 4] };
        squircle_path((self.left, self.top, self.right(), self.bottom()), radii, self.ears())
    }

    /// Edge light path. A Notch leaves out the edge that touches the screen top, so the glass
    /// looks attached to it; a Pill is lit all around.
    pub fn rim_outline(&self) -> Vec<Seg> {
        let mut segs = self.outline();
        if self.classic_attached {
            if let Seg::Line(top_right) = segs[1] {
                segs.splice(..2, [Seg::Move(top_right)]);
            }
        }
        segs
    }

    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }

    /// Hit-test a logical point against this pill rect.
    pub fn contains_logical(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right() && y >= self.top && y <= self.bottom()
    }

    /// Compute physical `SetWindowRgn` bounding box `(left, top, right, bottom)` clamped to Nusa's `704x318` active limit.
    pub fn physical_rgn_rect(&self, effective_scale: f32) -> (i32, i32, i32, i32) {
        let ear_pad = if self.classic_attached {
            CLASSIC_EAR_RADIUS + 2.0
        } else {
            2.0
        };
        // The window region also clips painting, so it must contain the visible shadow. Clicks in
        // the shadow band fall through via `WM_NCHITTEST` -> `HTTRANSPARENT` (see wnd_proc).
        let (sh_side, sh_bottom, sh_top) = match self.shadow {
            Some(s) => (s.blur, s.dy + s.blur, (s.blur - s.dy).max(0.0)),
            None => (0.0, 4.0, 1.0),
        };
        let min_left = (CANVAS_LOGICAL_W - MAX_ACTIVE_LOGICAL_W) * 0.5;
        let max_right = min_left + MAX_ACTIVE_LOGICAL_W;
        let left_l = (self.left - ear_pad - sh_side).max(min_left);
        let right_l = (self.right() + ear_pad + sh_side).min(max_right);
        let top_l = (self.top - sh_top.max(1.0)).max(0.0);
        let bottom_l = (self.bottom() + sh_bottom).min(MAX_ACTIVE_LOGICAL_H).min(CANVAS_LOGICAL_H);

        (
            (left_l * effective_scale).floor() as i32,
            (top_l * effective_scale).floor() as i32,
            (right_l * effective_scale).ceil() as i32,
            (bottom_l * effective_scale).ceil() as i32,
        )
    }
}

/// Convert the 32-bit bottom-up BMP produced by shelf icon extraction into top-down premultiplied
/// BGRA `(width, height, pixels)`. Icons without an alpha channel get opaque alpha where drawn.
pub fn icon_bmp_to_pbgra(bmp: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let rd32 = |o: usize| bmp.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let off = rd32(10)? as usize;
    let (w, h) = (rd32(18)? as i32, rd32(22)? as i32);
    if w <= 0 || h <= 0 || bmp.get(28..30)? != [32, 0] {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let px = bmp.get(off..off + w * h * 4)?;
    let no_alpha = px.chunks_exact(4).all(|p| p[3] == 0);
    let mut out = Vec::with_capacity(px.len());
    for row in px.chunks_exact(w * 4).rev() {
        for p in row.chunks_exact(4) {
            let a = if no_alpha && (p[0] | p[1] | p[2]) != 0 { 255 } else { p[3] };
            out.extend_from_slice(&[p[0], p[1], p[2], a]);
        }
    }
    Some((w as u32, h as u32, out))
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use crate::render::fonts::{
        load_app_fonts_with_pref, system_family_exists, FontPreference, ResolvedFonts,
    };
    use crate::render::tokens::{liquid_glass, GlassStyle, NotchTheme, NotchThemeId, Rgba, TextStyle};
    use std::cell::{Cell, RefCell};
    use windows::core::{h, implement, Interface, GUID, HSTRING, PCWSTR};
    use windows::Foundation::Numerics::{Matrix3x2, Vector2};
    use windows::Foundation::{IPropertyValue, PropertyValue};
    use windows::Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
    };
    use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
    use windows::System::DispatcherQueueController;
    use windows::UI::Composition::Desktop::DesktopWindowTarget;
    use windows::UI::Composition::{
        CompositionBrush, CompositionEffectSourceParameter, CompositionGeometricClip,
        CompositionPath, CompositionPathGeometry, Compositor, SpriteVisual,
    };
    use windows::UI::ViewManagement::UISettings;
    use windows::Win32::Foundation::{BOOL, E_INVALIDARG, E_NOTIMPL, HWND};
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
        D2D1_FIGURE_END, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_COMPOSITE_MODE_SOURCE_OVER,
        D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        CLSID_D2D1ColorMatrix, CLSID_D2D1Composite, CLSID_D2D1GammaTransfer, CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation, CLSID_D2D1Shadow, D2D1CreateFactory,
        ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Effect, ID2D1Factory,
        ID2D1Factory1, ID2D1Geometry,
        ID2D1GradientStopCollection, ID2D1Image, ID2D1Layer, ID2D1LinearGradientBrush,
        ID2D1PathGeometry, ID2D1RadialGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush,
        ID2D1StrokeStyle, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND,
        D2D1_DASH_STYLE_CUSTOM, D2D1_DASH_STYLE_SOLID, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
        D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_PRIMITIVE_BLEND_COPY, D2D1_PRIMITIVE_BLEND_SOURCE_OVER,
        D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND,
        D2D1_PROPERTY_TYPE_UNKNOWN, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
        D2D1_STROKE_STYLE_PROPERTIES1,
    };
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject,
        IDWriteTextFormat, IDWriteTextLayout, IDWriteTypography, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE,
        DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL,
        DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
        DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
        DWRITE_WORD_WRAPPING_WRAP,
    };
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
        DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        DXGI_USAGE_RENDER_TARGET_OUTPUT,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
    use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
        WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
    use windows::Win32::System::WinRT::Graphics::Direct2D::{
        IGeometrySource2DInterop, IGeometrySource2DInterop_Impl, IGraphicsEffectD2D1Interop,
        IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING,
    };
    use windows::Win32::System::WinRT::{
        CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE,
        DQTYPE_THREAD_CURRENT,
    };

    /// DWMWA_USE_HOSTBACKDROPBRUSH = 17 (verified in Nusa 1.3.4 spec).
    const DWMWA_USE_HOSTBACKDROPBRUSH: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(17);

    /// Cached DirectWrite text formats so we never allocate per frame.
    pub struct TextFormats {
        pub clock: IDWriteTextFormat,
        pub date: IDWriteTextFormat,
        pub compact_title: IDWriteTextFormat,
        pub compact_lyrics: IDWriteTextFormat,
        pub expanded_title: IDWriteTextFormat,
        pub expanded_subtitle: IDWriteTextFormat,
        pub caption: IDWriteTextFormat,
        pub caption_center: IDWriteTextFormat,
        pub caption_right: IDWriteTextFormat,
        pub hud_label: IDWriteTextFormat,
        /// Large centered numerals (timer / water amount).
        pub display: IDWriteTextFormat,
        /// Type ramp formats: `[style][leading|center|trailing]` flattened (see `NativeCompositor::text`).
        ramp: Vec<IDWriteTextFormat>,
        ellipsis: Vec<IDWriteInlineObject>,
        tnum: IDWriteTypography,
        /// Active resolved font bundle (SF Pro -> bundled in-memory Inter -> Segoe UI).
        pub fonts: ResolvedFonts,
        /// Resolved family names exposed for convenience.
        pub family_text: String,
        pub family_display: String,
    }

    /// Horizontal text alignment for `NativeCompositor::text`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Align {
        Leading,
        Center,
        Trailing,
    }

    fn make_system_format(
        factory: &IDWriteFactory,
        family: &str,
        size: f32,
        weight: u16,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat, String> {
        let family = HSTRING::from(family);
        let locale = HSTRING::from("en-us");
        unsafe {
            let fmt = factory
                .CreateTextFormat(
                    PCWSTR(family.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    PCWSTR(locale.as_ptr()),
                )
                .map_err(|e| format!("CreateTextFormat failed: {e}"))?;
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok(fmt)
        }
    }

    impl TextFormats {
        fn new(factory: &IDWriteFactory) -> Result<Self, String> {
            Self::new_with_pref(factory, FontPreference::Geist)
        }

        fn new_with_pref(factory: &IDWriteFactory, pref: FontPreference) -> Result<Self, String> {
            use crate::render::tokens::{BODY, CAPTION, COMPACT, DISPLAY, TITLE};
            let fonts = load_app_fonts_with_pref(factory, pref);
            let make = |t: crate::render::tokens::TypeToken, align: DWRITE_TEXT_ALIGNMENT| {
                fonts.create_text_format(factory, t.size, t.weight, align)
            };
            let al = [
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            ];
            let mut ramp = Vec::new();
            let mut ellipsis = Vec::new();
            for style in TextStyle::ALL {
                for a in al {
                    let f = make(style.token(), a)?;
                    let sign = unsafe {
                        factory
                            .CreateEllipsisTrimmingSign(&f)
                            .map_err(|e| format!("CreateEllipsisTrimmingSign failed: {e}"))?
                    };
                    ramp.push(f);
                    ellipsis.push(sign);
                }
            }
            let tnum = unsafe {
                let t = factory
                    .CreateTypography()
                    .map_err(|e| format!("CreateTypography failed: {e}"))?;
                let _ = t.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                });
                t
            };
            let tok = |t: crate::render::tokens::TypeToken, w: Option<u16>, a| {
                fonts.create_text_format(factory, t.size, w.unwrap_or(t.weight), a)
            };
            let fam_text = fonts.family_text.clone();
            let fam_display = fonts.family_display.clone();
            Ok(Self {
                clock: tok(COMPACT, None, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                date: tok(CAPTION, None, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                compact_title: tok(COMPACT, Some(500), DWRITE_TEXT_ALIGNMENT_LEADING)?,
                compact_lyrics: tok(COMPACT, Some(500), DWRITE_TEXT_ALIGNMENT_CENTER)?,
                expanded_title: tok(TITLE, None, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                expanded_subtitle: tok(BODY, None, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                caption: tok(CAPTION, None, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                caption_center: tok(CAPTION, Some(600), DWRITE_TEXT_ALIGNMENT_CENTER)?,
                caption_right: tok(CAPTION, None, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                hud_label: tok(COMPACT, None, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                display: tok(DISPLAY, None, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                ramp,
                ellipsis,
                tnum,
                fonts,
                family_text: fam_text,
                family_display: fam_display,
            })
        }

        fn idx(style: TextStyle, align: Align) -> usize {
            style as usize * 3
                + match align {
                    Align::Leading => 0,
                    Align::Center => 1,
                    Align::Trailing => 2,
                }
        }
    }

    /// WinRT `IGraphicsEffect` node around a built-in D2D1 effect.
    #[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
    struct GlassEffect {
        name: RefCell<HSTRING>,
        id: GUID,
        /// Effect properties in D2D1 index order.
        props: Vec<IPropertyValue>,
        sources: Vec<IGraphicsEffectSource>,
    }

    impl IGraphicsEffectSource_Impl for GlassEffect_Impl {}

    impl IGraphicsEffect_Impl for GlassEffect_Impl {
        fn Name(&self) -> windows::core::Result<HSTRING> {
            Ok(self.name.borrow().clone())
        }
        fn SetName(&self, name: &HSTRING) -> windows::core::Result<()> {
            *self.name.borrow_mut() = name.clone();
            Ok(())
        }
    }

    impl IGraphicsEffectD2D1Interop_Impl for GlassEffect_Impl {
        fn GetEffectId(&self) -> windows::core::Result<GUID> {
            Ok(self.id)
        }
        fn GetNamedPropertyMapping(
            &self,
            _name: &PCWSTR,
            _index: *mut u32,
            _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
        ) -> windows::core::Result<()> {
            Err(E_INVALIDARG.into())
        }
        fn GetPropertyCount(&self) -> windows::core::Result<u32> {
            Ok(self.props.len() as u32)
        }
        fn GetProperty(&self, index: u32) -> windows::core::Result<IPropertyValue> {
            self.props.get(index as usize).cloned().ok_or_else(|| E_INVALIDARG.into())
        }
        fn GetSource(&self, index: u32) -> windows::core::Result<IGraphicsEffectSource> {
            self.sources.get(index as usize).cloned().ok_or_else(|| E_INVALIDARG.into())
        }
        fn GetSourceCount(&self) -> windows::core::Result<u32> {
            Ok(self.sources.len() as u32)
        }
    }

    /// Desktop behind the Notch -> blur -> saturation -> a veil that keeps the ink readable: white
    /// where the desktop is dark, or black where it is bright. Like the Dock's lens it goes by
    /// lightness, not channel by channel, so colours stay colours.
    fn build_liquid_glass_brush(
        compositor: &Compositor,
        host_backdrop: &CompositionBrush,
        style: GlassStyle,
        light: bool,
    ) -> windows::core::Result<CompositionBrush> {
        let num = |v: f32| PropertyValue::CreateSingle(v)?.cast::<IPropertyValue>();
        let int = |v: u32| PropertyValue::CreateUInt32(v)?.cast::<IPropertyValue>();
        let flag = |v: bool| PropertyValue::CreateBoolean(v)?.cast::<IPropertyValue>();
        let node = |name: &str, id: GUID, props: Vec<IPropertyValue>, sources: Vec<IGraphicsEffectSource>| -> IGraphicsEffectSource {
            GlassEffect { name: RefCell::new(HSTRING::from(name)), id, props, sources }.into()
        };
        let array = |v: &[f32]| PropertyValue::CreateSingleArray(v)?.cast::<IPropertyValue>();
        let (sigma, saturation) = style.backdrop_blur();
        // The compositor only takes trees, so the desktop and its veil each get their own copy.
        let frosted = |blur: &str, sat: &str| -> windows::core::Result<IGraphicsEffectSource> {
            let src: IGraphicsEffectSource =
                CompositionEffectSourceParameter::Create(h!("Backdrop"))?.cast()?;
            // Balanced optimization, hard border.
            let blur = node(blur, CLSID_D2D1GaussianBlur, vec![num(sigma)?, int(1)?, int(1)?], vec![src]);
            Ok(node(sat, CLSID_D2D1Saturation, vec![num(saturation)?], vec![blur]))
        };
        // Lightness of the desktop as alpha: rows are the R, G, B, A inputs and the offset; then
        // "straight alpha" and "clamp output".
        let veil = liquid_glass::veil(light);
        let mut matrix = [0.0f32; 20];
        for (row, weight) in liquid_glass::LUMA.into_iter().enumerate() {
            matrix[row * 4 + 3] = weight * veil.slope;
        }
        matrix[19] = veil.start;
        let luma = node(
            "Luma",
            CLSID_D2D1ColorMatrix,
            vec![array(&matrix)?, int(2)?, flag(true)?],
            vec![frosted("VeilBlur", "VeilSat")?],
        );
        // Amplitude, exponent, offset and "disabled" for R, G, B, A, then "clamp output". The
        // colour is flat white or black; only the alpha follows the desktop.
        let ink = if light { 1.0 } else { 0.0 };
        let mut curve = Vec::with_capacity(17);
        for (amplitude, exponent, offset) in
            [(0.0, 1.0, ink), (0.0, 1.0, ink), (0.0, 1.0, ink), (veil.amplitude, veil.exponent, veil.offset)]
        {
            curve.extend([num(amplitude)?, num(exponent)?, num(offset)?, flag(false)?]);
        }
        curve.push(flag(true)?);
        let veil = node("Veil", CLSID_D2D1GammaTransfer, curve, vec![luma]);
        // Source over.
        let glass: IGraphicsEffect =
            node("Glass", CLSID_D2D1Composite, vec![int(0)?], vec![frosted("Blur", "Sat")?, veil]).cast()?;
        let brush = compositor.CreateEffectFactory(&glass)?.CreateBrush()?;
        brush.SetSourceParameter(h!("Backdrop"), host_backdrop)?;
        brush.cast()
    }
    /// Hands a D2D path to the WinRT compositor.
    #[implement(IGeometrySource2D, IGeometrySource2DInterop)]
    struct ShellPath(ID2D1PathGeometry);

    impl IGeometrySource2D_Impl for ShellPath_Impl {}

    impl IGeometrySource2DInterop_Impl for ShellPath_Impl {
        fn GetGeometry(&self) -> windows::core::Result<ID2D1Geometry> {
            self.0.cast()
        }
        fn TryGetGeometryUsingFactory(
            &self,
            _factory: Option<&ID2D1Factory>,
        ) -> windows::core::Result<ID2D1Geometry> {
            Err(E_NOTIMPL.into())
        }
    }

    /// Optional WinRT `HostBackdropBrush` Liquid Glass backdrop clipped to the morphing shell path.
    struct WinRtGlassBackdrop {
        _dq_controller: DispatcherQueueController,
        compositor: Compositor,
        _target: DesktopWindowTarget,
        sprite: SpriteVisual,
        raw_backdrop: CompositionBrush,
        /// `(style, light ink theme)` of the sprite's brush and whether it could be built.
        active: Option<((GlassStyle, bool), bool)>,
        path_geom: CompositionPathGeometry,
        clip: CompositionGeometricClip,
        /// Shell path and scale the clip was made from.
        clipped: Option<(ID2D1PathGeometry, f32)>,
        visible: bool,
    }

    impl WinRtGlassBackdrop {
        fn try_create(hwnd: HWND) -> Option<Self> {
            unsafe {
                let enable = BOOL(1);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    &enable as *const BOOL as *const core::ffi::c_void,
                    std::mem::size_of::<BOOL>() as u32,
                );

                let opts = DispatcherQueueOptions {
                    dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                };
                let dq_controller = CreateDispatcherQueueController(opts).ok()?;
                let compositor = Compositor::new().ok()?;
                let interop: ICompositorDesktopInterop = compositor.cast().ok()?;
                // Non-topmost target sits directly behind our topmost DComp swapchain visual.
                let target = interop.CreateDesktopWindowTarget(hwnd, false).ok()?;

                let raw_backdrop: CompositionBrush = compositor.CreateHostBackdropBrush().ok()?.cast().ok()?;
                let sprite = compositor.CreateSpriteVisual().ok()?;
                sprite.SetIsVisible(false).ok()?;

                let path_geom = compositor.CreatePathGeometry().ok()?;
                let clip = compositor.CreateGeometricClipWithGeometry(&path_geom).ok()?;
                sprite.SetClip(&clip).ok()?;
                target.SetRoot(&sprite).ok()?;

                Some(Self {
                    _dq_controller: dq_controller,
                    compositor,
                    _target: target,
                    sprite,
                    raw_backdrop,
                    active: None,
                    path_geom,
                    clip,
                    clipped: None,
                    visible: false,
                })
            }
        }

        /// Returns whether the glass is showing.
        fn update(
            &mut self,
            shell: Option<ID2D1PathGeometry>,
            effective_scale: f32,
            style: GlassStyle,
            light: bool,
        ) -> bool {
            let want = (style, light);
            if shell.is_some() && self.active.map(|(key, _)| key) != Some(want) {
                let built = build_liquid_glass_brush(&self.compositor, &self.raw_backdrop, style, light)
                    .and_then(|b| self.sprite.SetBrush(&b))
                    .is_ok();
                self.active = Some((want, built));
            }
            // Without the tone curve white ink can vanish, so a failed brush means a solid shell.
            let Some(shell) = shell.filter(|_| self.active.is_some_and(|(_, built)| built)) else {
                if self.visible {
                    let _ = self.sprite.SetIsVisible(false);
                    self.visible = false;
                }
                return false;
            };
            let clipped = Some((shell, effective_scale));
            if self.clipped != clipped {
                let _ = self.sprite.SetSize(Vector2::new(
                    CANVAS_LOGICAL_W * effective_scale,
                    CANVAS_LOGICAL_H * effective_scale,
                ));
                let _ = self.clip.SetScale(Vector2::new(effective_scale, effective_scale));
                if let Some((shell, _)) = &clipped {
                    let source: IGeometrySource2D = ShellPath(shell.clone()).into();
                    let _ = CompositionPath::Create(&source).and_then(|p| self.path_geom.SetPath(&p));
                }
                self.clipped = clipped;
            }
            if !self.visible {
                let _ = self.sprite.SetIsVisible(true);
                self.visible = true;
            }
            true
        }
    }

    /// Query Windows "Transparency effects" setting (`UISettings::AdvancedEffectsEnabled`).
    pub fn windows_transparency_enabled() -> bool {
        UISettings::new()
            .and_then(|s| s.AdvancedEffectsEnabled())
            .unwrap_or(true)
    }

    pub struct NativeCompositor {
        pub hwnd: HWND,
        pub width_px: u32,
        pub height_px: u32,
        pub effective_scale: f32,
        _d3d_device: ID3D11Device,
        swap_chain: IDXGISwapChain1,
        pub d2d_factory: ID2D1Factory1,
        _d2d_device: ID2D1Device,
        pub d2d_ctx: ID2D1DeviceContext,
        target_bitmap: Option<ID2D1Bitmap1>,
        _dwrite_factory: IDWriteFactory,
        pub formats: TextFormats,
        dcomp_device: IDCompositionDevice,
        _dcomp_target: IDCompositionTarget,
        _dcomp_visual: IDCompositionVisual,
        glass_backdrop: Option<WinRtGlassBackdrop>,
        wic_factory: Option<IWICImagingFactory2>,
        cached_art_hash: Option<String>,
        cached_art_bitmap: Option<ID2D1Bitmap>,
        /// Shelf shell-icon GPU bitmaps keyed by `ShelfItem::icon_hash` (capped at 32).
        pub icon_bitmaps: std::collections::HashMap<String, ID2D1Bitmap>,
        /// Notification app-logo GPU bitmaps keyed by `app_name` (capped at 32).
        notif_bitmaps: RefCell<std::collections::HashMap<String, Option<ID2D1Bitmap>>>,
        last_rgn: Option<(i32, i32, i32, i32)>,
        /// Shared scratch solid-color brush (color set per draw call).
        text_brush: ID2D1SolidColorBrush,
        /// Round caps/joins stroke style (icons, indicators).
        pub round_stroke: ID2D1StrokeStyle,
        /// Round-capped dashed stroke style (Shelf dropzone).
        dashed_stroke: ID2D1StrokeStyle,
        /// True when "Segoe Fluent Icons" is installed (else "Segoe MDL2 Assets").
        pub icon_fluent: bool,
        icon_formats: RefCell<std::collections::HashMap<u32, IDWriteTextFormat>>,
        /// `appearance.reducedMotion` (set by the frame loop): `with_layer` ignores scale/offset/blur.
        pub reduced_motion: Cell<bool>,
        /// When true (Frost light glass content pass), near-white monochrome ink/fills are remapped
        /// onto deep slate (`#0F172A`) so every page remains high-contrast on light frosted glass.
        light_ink_remap: Cell<bool>,
        /// Whether the desktop behind the live glass is light; `None` while the shell is solid.
        pub glass_over_light: Cell<Option<bool>>,
        /// At most one blurred layer per frame (design-spec §7).
        blur_used: Cell<bool>,
        blur_fx: RefCell<Option<ID2D1Effect>>,
        shadow_cache: RefCell<Option<ShadowCache>>,
        /// Cached `(fill outline, rim path)` for the current pill dimensions.
        shell_geom_cache: RefCell<Option<([f32; 6], (ID2D1PathGeometry, ID2D1PathGeometry))>>,
        /// Pre-built Liquid Glass gradient stop collections per `(GlassStyle, specular, rim_bounce)`.
        glass_stops_cache: RefCell<Option<GlassStopsCache>>,
        /// Cached ambient glow stop collection + brush keyed by `(color, alpha)`.
        ambient_glow_cache: RefCell<Vec<AmbientGlowCache>>,
        /// Cached single-line/wrapped text layouts (keyed by text + style + box).
        text_layout_cache: RefCell<std::collections::HashMap<u64, Vec<CachedTextLayout>>>,
        /// Cached `measure_text` widths (keyed by text + style + tnum).
        measure_cache: RefCell<std::collections::HashMap<u64, Vec<CachedMeasure>>>,
        /// Cached squircle path geometries keyed by rect + radius bits.
        squircle_geom_cache: RefCell<Vec<([u32; 5], ID2D1PathGeometry)>>,
    }

    struct ShadowCache {
        key: [f32; 8],
        effect: ID2D1Effect,
    }

    struct GlassStopsCache {
        style: GlassStyle,
        specular: Rgba,
        rim_bounce: Rgba,
        gloss_brush: ID2D1LinearGradientBrush,
        bevel_brush: ID2D1LinearGradientBrush,
        rim_brush: ID2D1LinearGradientBrush,
        sheen_inner_brush: ID2D1RadialGradientBrush,
        sheen_rim_brush: ID2D1RadialGradientBrush,
    }

    struct AmbientGlowCache {
        color: Rgba,
        alpha_bits: u32,
        _stops: ID2D1GradientStopCollection,
        brush: ID2D1LinearGradientBrush,
    }

    struct CachedTextLayout {
        kind: u8,
        style: TextStyle,
        align: Align,
        tnum: bool,
        w_bits: u32,
        h_bits: u32,
        text: String,
        layout: IDWriteTextLayout,
    }

    struct CachedMeasure {
        style: TextStyle,
        tnum: bool,
        text: String,
        width: f32,
    }

    /// Visual transform applied to a group of draw calls by [`NativeCompositor::with_layer`].
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct LayerFx {
        pub opacity: f32,
        /// Uniform scale about `pivot`.
        pub scale: f32,
        pub dx: f32,
        pub dy: f32,
        /// Gaussian blur radius in logical px (applied only when > 0.5).
        pub blur_px: f32,
        /// Scale pivot in logical canvas coordinates (usually the shell center).
        pub pivot: (f32, f32),
    }

    impl LayerFx {
        pub fn new(opacity: f32, scale: f32, offset: (f32, f32), blur_px: f32, pivot: (f32, f32)) -> Self {
            Self { opacity, scale, dx: offset.0, dy: offset.1, blur_px, pivot }
        }

        /// Opacity-only layer.
        pub fn fade(opacity: f32) -> Self {
            Self::new(opacity, 1.0, (0.0, 0.0), 0.0, (0.0, 0.0))
        }

        /// True when drawing directly (no layer) is visually identical.
        pub fn is_identity(&self) -> bool {
            self.opacity >= 0.995
                && (self.scale - 1.0).abs() < 0.002
                && self.dx.abs() < 0.05
                && self.dy.abs() < 0.05
                && self.blur_px < 0.5
        }

        /// Affine matrix: scale about the pivot, then translate by (dx, dy).
        pub fn matrix(&self) -> [f32; 6] {
            let s = self.scale;
            [s, 0.0, 0.0, s, self.pivot.0 * (1.0 - s) + self.dx, self.pivot.1 * (1.0 - s) + self.dy]
        }
    }

    impl NativeCompositor {
        pub fn new(hwnd: HWND, width_px: u32, height_px: u32, effective_scale: f32) -> Result<Self, String> {
            unsafe {
                let w = width_px.max(1);
                let h = height_px.max(1);

                // 1. Create D3D11 device (hardware, fallback to WARP).
                let mut d3d_device: Option<ID3D11Device> = None;
                let feature_levels = [D3D_FEATURE_LEVEL_11_0];
                let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
                let res = D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    None,
                    flags,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                );
                if res.is_err() {
                    D3D11CreateDevice(
                        None,
                        D3D_DRIVER_TYPE_WARP,
                        None,
                        flags,
                        Some(&feature_levels),
                        D3D11_SDK_VERSION,
                        Some(&mut d3d_device),
                        None,
                        None,
                    )
                    .map_err(|e| format!("D3D11CreateDevice (WARP) failed: {e}"))?;
                }
                let d3d_device = d3d_device.ok_or("D3D11 device is None")?;
                let dxgi_device: IDXGIDevice = d3d_device
                    .cast()
                    .map_err(|e| format!("cast IDXGIDevice failed: {e}"))?;
                let dxgi_adapter = dxgi_device
                    .GetAdapter()
                    .map_err(|e| format!("GetAdapter failed: {e}"))?;
                let dxgi_factory: IDXGIFactory2 = dxgi_adapter
                    .GetParent()
                    .map_err(|e| format!("GetParent IDXGIFactory2 failed: {e}"))?;

                // 2. Create premultiplied-alpha composition swapchain.
                let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                };
                let swap_chain = dxgi_factory
                    .CreateSwapChainForComposition(&dxgi_device, &sc_desc, None)
                    .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?;

                // 3. Direct2D1 device & context.
                let d2d_factory: ID2D1Factory1 =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                        .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
                let d2d_device = d2d_factory
                    .CreateDevice(&dxgi_device)
                    .map_err(|e| format!("D2D CreateDevice failed: {e}"))?;
                let d2d_ctx = d2d_device
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                    .map_err(|e| format!("CreateDeviceContext failed: {e}"))?;

                let target_bitmap = create_target_bitmap(&d2d_ctx, &swap_chain, effective_scale)?;
                d2d_ctx.SetTarget(&target_bitmap);
                d2d_ctx.SetDpi(96.0 * effective_scale, 96.0 * effective_scale);

                // 4. DirectWrite factory & cached text formats.
                let dwrite_factory: IDWriteFactory =
                    DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                        .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;
                let formats = TextFormats::new(&dwrite_factory)?;

                // 5. WinRT HostBackdropBrush (bottom target, optional).
                let glass_backdrop = WinRtGlassBackdrop::try_create(hwnd);

                // 6. DirectComposition visual tree (top target for crisp D2D swapchain).
                let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                    .map_err(|e| format!("DCompositionCreateDevice failed: {e}"))?;
                let dcomp_target = dcomp_device
                    .CreateTargetForHwnd(hwnd, true)
                    .map_err(|e| format!("CreateTargetForHwnd failed: {e}"))?;
                let dcomp_visual = dcomp_device
                    .CreateVisual()
                    .map_err(|e| format!("CreateVisual failed: {e}"))?;
                dcomp_visual
                    .SetContent(&swap_chain)
                    .map_err(|e| format!("SetContent failed: {e}"))?;
                dcomp_target
                    .SetRoot(&dcomp_visual)
                    .map_err(|e| format!("SetRoot failed: {e}"))?;
                dcomp_device
                    .Commit()
                    .map_err(|e| format!("DComp Commit failed: {e}"))?;

                // 7. WIC factory for album art decoding.
                let wic_factory: Option<IWICImagingFactory2> =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();

                // 8. Shared text brush, round stroke style, icon font detection (once).
                let text_brush = d2d_ctx
                    .CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)
                    .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))?;
                let round_stroke = d2d_factory
                    .CreateStrokeStyle(
                        &D2D1_STROKE_STYLE_PROPERTIES1 {
                            startCap: D2D1_CAP_STYLE_ROUND,
                            endCap: D2D1_CAP_STYLE_ROUND,
                            dashCap: D2D1_CAP_STYLE_ROUND,
                            lineJoin: D2D1_LINE_JOIN_ROUND,
                            miterLimit: 10.0,
                            dashStyle: D2D1_DASH_STYLE_SOLID,
                            dashOffset: 0.0,
                            transformType: windows::Win32::Graphics::Direct2D::D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                        },
                        None,
                    )
                    .map_err(|e| format!("CreateStrokeStyle failed: {e}"))?;
                let dashed_stroke = d2d_factory
                    .CreateStrokeStyle(
                        &D2D1_STROKE_STYLE_PROPERTIES1 {
                            startCap: D2D1_CAP_STYLE_ROUND,
                            endCap: D2D1_CAP_STYLE_ROUND,
                            dashCap: D2D1_CAP_STYLE_ROUND,
                            lineJoin: D2D1_LINE_JOIN_ROUND,
                            dashStyle: D2D1_DASH_STYLE_CUSTOM,
                            ..Default::default()
                        },
                        Some(&[4.5f32, 3.5f32]),
                    )
                    .map_err(|e| format!("CreateStrokeStyle(dashed) failed: {e}"))?;
                let icon_fluent = system_family_exists(&dwrite_factory, crate::render::icons::FONT_FLUENT);

                Ok(Self {
                    hwnd,
                    width_px: w,
                    height_px: h,
                    effective_scale,
                    _d3d_device: d3d_device,
                    swap_chain,
                    d2d_factory,
                    _d2d_device: d2d_device,
                    d2d_ctx,
                    target_bitmap: Some(target_bitmap),
                    _dwrite_factory: dwrite_factory,
                    formats,
                    dcomp_device,
                    _dcomp_target: dcomp_target,
                    _dcomp_visual: dcomp_visual,
                    glass_backdrop,
                    wic_factory,
                    cached_art_hash: None,
                    cached_art_bitmap: None,
                    icon_bitmaps: std::collections::HashMap::new(),
                    notif_bitmaps: RefCell::new(std::collections::HashMap::new()),
                    last_rgn: None,
                    text_brush,
                    round_stroke: round_stroke.cast::<ID2D1StrokeStyle>().map_err(|e| format!("cast stroke: {e}"))?,
                    dashed_stroke: dashed_stroke.cast::<ID2D1StrokeStyle>().map_err(|e| format!("cast dashed stroke: {e}"))?,
                    icon_fluent,
                    icon_formats: RefCell::new(std::collections::HashMap::new()),
                    reduced_motion: Cell::new(false),
                    light_ink_remap: Cell::new(false),
                    glass_over_light: Cell::new(None),
                    blur_used: Cell::new(false),
                    blur_fx: RefCell::new(None),
                    shadow_cache: RefCell::new(None),
                    shell_geom_cache: RefCell::new(None),
                    glass_stops_cache: RefCell::new(None),
                    ambient_glow_cache: RefCell::new(Vec::new()),
                    text_layout_cache: RefCell::new(std::collections::HashMap::new()),
                    measure_cache: RefCell::new(std::collections::HashMap::new()),
                    squircle_geom_cache: RefCell::new(Vec::new()),
                })
            }
        }

        /// Switch the live Notch DirectWrite font preference (`Geist` / `SF Pro (Auto)` / `Segoe UI`).
        /// Returns `true` when the active font preference changed and formats were rebuilt.
        pub fn set_font_preference(&mut self, pref: FontPreference) -> bool {
            if self.formats.fonts.preference == pref {
                return false;
            }
            if let Ok(next) = TextFormats::new_with_pref(&self._dwrite_factory, pref) {
                self.formats = next;
                self.text_layout_cache.borrow_mut().clear();
                self.measure_cache.borrow_mut().clear();
                true
            } else {
                false
            }
        }

        /// Resize swapchain and D2D target bitmap when monitor DPI or notch scale changes.
        pub fn resize(&mut self, width_px: u32, height_px: u32, effective_scale: f32) -> Result<(), String> {
            let w = width_px.max(1);
            let h = height_px.max(1);
            if w == self.width_px && h == self.height_px && (effective_scale - self.effective_scale).abs() < 0.001 {
                return Ok(());
            }
            unsafe {
                self.d2d_ctx.SetTarget(None);
                // Actually drop the COM reference to the DXGI backbuffer BEFORE ResizeBuffers!
                self.target_bitmap = None;
                self.swap_chain
                    .ResizeBuffers(0, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0))
                    .map_err(|e| format!("ResizeBuffers failed: {e}"))?;
                let bmp = create_target_bitmap(&self.d2d_ctx, &self.swap_chain, effective_scale)?;
                self.d2d_ctx.SetTarget(&bmp);
                self.target_bitmap = Some(bmp);
                self.d2d_ctx.SetDpi(96.0 * effective_scale, 96.0 * effective_scale);
                self.width_px = w;
                self.height_px = h;
                self.effective_scale = effective_scale;
                self.last_rgn = None;
                let _ = self.dcomp_device.Commit();
            }
            Ok(())
        }

        /// Update Win32 `SetWindowRgn` so everything outside the active pill is 100% hardware click-through.
        pub fn update_hit_region(&mut self, pill: &PillRect) {
            let next = pill.physical_rgn_rect(self.effective_scale);
            if self.last_rgn == Some(next) {
                return;
            }
            self.last_rgn = Some(next);
            unsafe {
                let hrgn = CreateRectRgn(next.0, next.1, next.2, next.3);
                if !hrgn.is_invalid() {
                    // Ownership of hrgn transfers to the OS on success.
                    let _ = SetWindowRgn(self.hwnd, hrgn, false);
                }
            }
        }

        /// Animation-friendly hit-region update: avoids per-frame GDI `SetWindowRgn` DWM stalls
        /// during spring transitions by expanding once to the union of current + target bounds,
        /// then tightening to the exact pill once springs settle.
        pub fn update_hit_region_smooth(
            &mut self,
            current: &PillRect,
            target: &PillRect,
            settled: bool,
        ) {
            if settled {
                self.update_hit_region(current);
                return;
            }
            let cur = current.physical_rgn_rect(self.effective_scale);
            let tgt = target.physical_rgn_rect(self.effective_scale);
            let union = (
                cur.0.min(tgt.0),
                cur.1.min(tgt.1),
                cur.2.max(tgt.2),
                cur.3.max(tgt.3),
            );
            if let Some(prev) = self.last_rgn {
                if prev.0 <= union.0 && prev.1 <= union.1 && prev.2 >= union.2 && prev.3 >= union.3
                {
                    return;
                }
            }
            self.last_rgn = Some(union);
            unsafe {
                let hrgn = CreateRectRgn(union.0, union.1, union.2, union.3);
                if !hrgn.is_invalid() {
                    let _ = SetWindowRgn(self.hwnd, hrgn, false);
                }
            }
        }

        /// Update WinRT `HostBackdropBrush` clip & blur preset; return true if live frosted glass is active.
        pub fn update_glass_backdrop(
            &mut self,
            pill: &PillRect,
            want_glass: bool,
            style: GlassStyle,
            light: bool,
        ) -> bool {
            let shell = if want_glass { self.cached_shell_geometry(pill).ok() } else { None };
            self.glass_backdrop
                .as_mut()
                .is_some_and(|b| b.update(shell, self.effective_scale, style, light))
        }

        /// Decode & cache SMTC album art bytes into a GPU `ID2D1Bitmap` via WIC.
        pub fn resolve_album_art(&mut self, art_hash: Option<&str>, bytes: Option<&[u8]>) -> Option<ID2D1Bitmap> {
            let hash = art_hash?;
            if self.cached_art_hash.as_deref() == Some(hash) {
                return self.cached_art_bitmap.clone();
            }
            let raw = bytes?;
            let wic = self.wic_factory.as_ref()?;
            let bmp = unsafe { decode_wic_to_d2d(wic, &self.d2d_ctx, raw) }.ok()?;
            self.cached_art_hash = Some(hash.to_string());
            self.cached_art_bitmap = Some(bmp.clone());
            Some(bmp)
        }

        /// Release temporary DXGI/D3D11 scratch memory when the overlay settles to idle.
        pub fn trim_gpu(&self) {
            if let Ok(dxgi3) = self._d3d_device.cast::<IDXGIDevice3>() {
                unsafe {
                    dxgi3.Trim();
                }
            }
        }

        /// Decode & cache a Windows notification app logo (`AppInfo.DisplayInfo.GetLogo`) into a GPU bitmap.
        pub fn resolve_notif_icon(&self, app_name: &str) -> Option<ID2D1Bitmap> {
            if app_name.is_empty() {
                return None;
            }
            if let Some(entry) = self.notif_bitmaps.borrow().get(app_name) {
                return entry.clone();
            }
            let bytes = crate::platform::notifications::get_app_logo_bytes(app_name);
            let bmp = match (bytes.as_deref(), self.wic_factory.as_ref()) {
                (Some(raw), Some(wic)) => unsafe { decode_wic_to_d2d(wic, &self.d2d_ctx, raw) }.ok(),
                _ => None,
            };
            let mut map = self.notif_bitmaps.borrow_mut();
            if map.len() >= 32 {
                map.clear();
            }
            map.insert(app_name.to_string(), bmp.clone());
            bmp
        }

        /// Draw a GPU bitmap clipped cleanly inside a continuous-corner rounded squircle.
        pub fn draw_bitmap_rounded(
            &self,
            bmp: &ID2D1Bitmap,
            r: (f32, f32, f32, f32),
            radius: f32,
            opacity: f32,
        ) {
            if opacity <= 0.004 || r.2 <= r.0 || r.3 <= r.1 {
                return;
            }
            let Ok(mask) = self.path_geometry(&squircle_path(r, [radius; 4], 0.0)) else {
                return;
            };
            let dst = D2D_RECT_F {
                left: r.0,
                top: r.1,
                right: r.2,
                bottom: r.3,
            };
            unsafe {
                let params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: dst,
                    geometricMask: std::mem::ManuallyDrop::new(Some(mask.into())),
                    maskAntialiasMode:
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                self.d2d_ctx.PushLayer(&params, None);
                self.d2d_ctx.DrawBitmap(
                    bmp,
                    Some(&dst),
                    opacity.clamp(0.0, 1.0),
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
                self.d2d_ctx.PopLayer();
                let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
            }
        }

        /// Upload the cached shell-icon BMP (`icon/<hash>`) as a D2D bitmap, once per hash.
        pub fn resolve_icon(&mut self, hash: &str, cache: &crate::platform::media::ArtCache) {
            if self.icon_bitmaps.contains_key(hash) {
                return;
            }
            if self.icon_bitmaps.len() >= 32 {
                self.icon_bitmaps.clear();
            }
            let Some(asset) = cache.get(&format!("icon/{hash}")) else {
                return;
            };
            let Some((w, h, px)) = icon_bmp_to_pbgra(&asset.bytes) else {
                return;
            };
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let bmp = unsafe {
                self.d2d_ctx.CreateBitmap(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h },
                    Some(px.as_ptr() as *const _),
                    w * 4,
                    &props,
                )
            };
            if let Ok(b) = bmp {
                self.icon_bitmaps.insert(hash.to_string(), b.into());
            }
        }

        /// Upload opaque BGRA pixels (G2 screenshot thumbnail) as a D2D bitmap.
        pub fn bitmap_from_bgra(&self, w: u32, h: u32, px: &[u8]) -> Option<ID2D1Bitmap> {
            if w == 0 || h == 0 || px.len() < (w as usize) * (h as usize) * 4 {
                return None;
            }
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED, // alpha is always 255
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            unsafe {
                self.d2d_ctx
                    .CreateBitmap(
                        windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h },
                        Some(px.as_ptr() as *const _),
                        w * 4,
                        &props,
                    )
                    .ok()
                    .map(Into::into)
            }
        }

        /// Laid-out width of `text` in logical px (used to place the text-field caret).
        pub fn text_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                let Ok(layout) = self._dwrite_factory.CreateTextLayout(&wide, fmt, 4096.0, 64.0) else {
                    return 0.0;
                };
                let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    m.widthIncludingTrailingWhitespace
                } else {
                    0.0
                }
            }
        }

        /// Borrow the shared scratch solid-color brush without changing its current color.
        /// Callers that draw multiple ops with different colors (e.g. vector icons) can call
        /// `SetColor` on the returned brush per op. Do not hold alongside another call that
        /// mutates the shared brush.
        pub fn solid_brush_ref(&self) -> &ID2D1SolidColorBrush {
            &self.text_brush
        }

        /// Set `color` on the shared scratch solid-color brush and return a borrow of it.
        /// Avoids per-frame `CreateSolidColorBrush` GPU allocations; callers must finish
        /// using the brush before any subsequent draw call that mutates the shared brush.
        pub fn solid_brush(&self, color: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
            unsafe {
                self.text_brush.SetColor(&color);
            }
            &self.text_brush
        }

        /// Reuse the shared scratch solid-color brush with `color` set (zero GPU allocation).
        /// Callers must not hold two simultaneous brushes of different colors from this helper.
        pub fn create_brush(&self, color: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush, String> {
            let ink = self.remap_ink(Rgba::new(color.r, color.g, color.b, color.a));
            unsafe {
                self.text_brush.SetColor(&ink.to_d2d());
            }
            Ok(self.text_brush.clone())
        }

        /// Closed Direct2D geometry from plain-data path segments.
        pub fn path_geometry(&self, segs: &[Seg]) -> Result<ID2D1PathGeometry, String> {
            self.path_geometry_ending(segs, D2D1_FIGURE_END_CLOSED)
        }

        fn path_geometry_ending(
            &self,
            segs: &[Seg],
            end: D2D1_FIGURE_END,
        ) -> Result<ID2D1PathGeometry, String> {
            unsafe {
                let geom = self
                    .d2d_factory
                    .CreatePathGeometry()
                    .map_err(|e| format!("CreatePathGeometry failed: {e}"))?;
                let sink = geom
                    .Open()
                    .map_err(|e| format!("PathGeometry::Open failed: {e}"))?;
                let pt = |p: (f32, f32)| D2D_POINT_2F { x: p.0, y: p.1 };
                let mut open = false;
                for s in segs {
                    match *s {
                        Seg::Move(p) => {
                            if open {
                                sink.EndFigure(end);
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
                    sink.EndFigure(end);
                }
                sink.Close().map_err(|e| format!("sink Close failed: {e}"))?;
                Ok(geom.into())
            }
        }

        fn cached_shell_geometry(&self, pill: &PillRect) -> Result<ID2D1PathGeometry, String> {
            self.cached_shell_geometries(pill).map(|(shell, _)| shell)
        }

        /// `(fill outline, rim path)` of the shell.
        fn cached_shell_geometries(
            &self,
            pill: &PillRect,
        ) -> Result<(ID2D1PathGeometry, ID2D1PathGeometry), String> {
            let key = [
                pill.left,
                pill.top,
                pill.width,
                pill.height,
                pill.corner_radius,
                if pill.classic_attached { 1.0 } else { 0.0 },
            ];
            if let Some((k, ref g)) = *self.shell_geom_cache.borrow() {
                if k == key {
                    return Ok(g.clone());
                }
            }
            let shell = self.path_geometry(&pill.outline())?;
            let rim = if pill.classic_attached {
                self.path_geometry_ending(&pill.rim_outline(), D2D1_FIGURE_END_OPEN)?
            } else {
                shell.clone()
            };
            let geoms = (shell, rim);
            *self.shell_geom_cache.borrow_mut() = Some((key, geoms.clone()));
            Ok(geoms)
        }

        fn cached_squircle_geometry(
            &self,
            rect: (f32, f32, f32, f32),
            radius: f32,
        ) -> Option<ID2D1PathGeometry> {
            let key = [
                rect.0.to_bits(),
                rect.1.to_bits(),
                rect.2.to_bits(),
                rect.3.to_bits(),
                radius.to_bits(),
            ];
            if let Some((_, g)) = self
                .squircle_geom_cache
                .borrow()
                .iter()
                .rev()
                .find(|(k, _)| *k == key)
            {
                return Some(g.clone());
            }
            let g = self.path_geometry(&squircle_path(rect, [radius; 4], 0.0)).ok()?;
            let mut cache = self.squircle_geom_cache.borrow_mut();
            if cache.len() >= 64 {
                cache.remove(0);
            }
            cache.push((key, g.clone()));
            Some(g)
        }

        fn ensure_glass_stops(&self, style: GlassStyle, specular: Rgba, rim_bounce: Rgba) -> bool {
            if self
                .glass_stops_cache
                .borrow()
                .as_ref()
                .is_some_and(|c| c.style == style && c.specular == specular && c.rim_bounce == rim_bounce)
            {
                return true;
            }
            let gloss_a = style.gloss_top_alpha();
            let gloss_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: specular.with_alpha(gloss_a).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.45, color: specular.with_alpha(gloss_a * liquid_glass::GLOSS_MID_ALPHA_FACTOR).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: specular.with_alpha(0.0).to_d2d() },
            ];
            let (bevel_top, bevel_bot) = match style {
                GlassStyle::Regular => (liquid_glass::BEVEL_TOP_ALPHA_REGULAR, liquid_glass::BEVEL_BOT_ALPHA_REGULAR),
                GlassStyle::Clear => (liquid_glass::BEVEL_TOP_ALPHA_CLEAR, liquid_glass::BEVEL_BOT_ALPHA_CLEAR),
            };
            let bevel_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: specular.with_alpha(bevel_top).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.45, color: specular.with_alpha(bevel_top * 0.18).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: rim_bounce.with_alpha(bevel_bot).to_d2d() },
            ];
            let (top_a, mid_a, bot_a) = style.rim_alphas();
            let rim_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: specular.with_alpha(top_a).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.48, color: specular.with_alpha(mid_a).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: rim_bounce.with_alpha(bot_a).to_d2d() },
            ];
            let peak_a = style.sheen_alpha();
            let sheen_inner_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: specular.with_alpha(peak_a * liquid_glass::SHEEN_INNER_ALPHA_FACTOR).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: specular.with_alpha(0.0).to_d2d() },
            ];
            let sheen_rim_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: specular.with_alpha(peak_a).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.45, color: specular.with_alpha(peak_a * liquid_glass::SHEEN_MID_ALPHA_FACTOR).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: specular.with_alpha(0.0).to_d2d() },
            ];
            let mk = |stops: &[D2D1_GRADIENT_STOP]| unsafe {
                ID2D1RenderTarget::CreateGradientStopCollection(
                    &self.d2d_ctx,
                    stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )
                .ok()
            };
            let (Some(gloss), Some(bevel), Some(rim), Some(sheen_inner), Some(sheen_rim)) = (
                mk(&gloss_stops),
                mk(&bevel_stops),
                mk(&rim_stops),
                mk(&sheen_inner_stops),
                mk(&sheen_rim_stops),
            ) else {
                return false;
            };
            let zero = D2D_POINT_2F { x: 0.0, y: 0.0 };
            let lin_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: zero,
                endPoint: D2D_POINT_2F { x: 1.0, y: 0.0 },
            };
            let rad_props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: zero,
                gradientOriginOffset: zero,
                radiusX: 1.0,
                radiusY: 1.0,
            };
            unsafe {
                let (Ok(gloss_brush), Ok(bevel_brush), Ok(rim_brush)) = (
                    self.d2d_ctx.CreateLinearGradientBrush(&lin_props, None, &gloss),
                    self.d2d_ctx.CreateLinearGradientBrush(&lin_props, None, &bevel),
                    self.d2d_ctx.CreateLinearGradientBrush(&lin_props, None, &rim),
                ) else {
                    return false;
                };
                let (Ok(sheen_inner_brush), Ok(sheen_rim_brush)) = (
                    self.d2d_ctx.CreateRadialGradientBrush(&rad_props, None, &sheen_inner),
                    self.d2d_ctx.CreateRadialGradientBrush(&rad_props, None, &sheen_rim),
                ) else {
                    return false;
                };
                *self.glass_stops_cache.borrow_mut() = Some(GlassStopsCache {
                    style,
                    specular,
                    rim_bounce,
                    gloss_brush,
                    bevel_brush,
                    rim_brush,
                    sheen_inner_brush,
                    sheen_rim_brush,
                });
            }
            true
        }

        /// Draw the island shell: continuous corners (Notch or Pill).
        /// Applies the active [`NotchTheme`] (`Obsidian`, `Frost`, `Midnight`, `Custom`) across both
        /// iOS 26 Liquid Glass and opaque fallback modes.
        #[allow(clippy::too_many_arguments)]
        pub fn draw_pill_shell(
            &self,
            pill: &PillRect,
            glass_active: bool,
            glass_style: GlassStyle,
            glass_tint_pct: u8,
            theme: &NotchTheme,
            hover_logical: Option<(f32, f32)>,
            reduced_motion: bool,
        ) {
            let Ok((geom, rim)) = self.cached_shell_geometries(pill) else {
                return;
            };
            if let Some(sh) = pill.shadow {
                self.draw_shadow(pill, &geom, sh);
            }
            let fill = liquid_glass::resolved_shell_fill_for_theme(
                theme,
                glass_active,
                glass_style,
                glass_tint_pct,
            );
            unsafe {
                self.text_brush.SetColor(&fill.to_d2d());
                // Replace what is under the shell: its own shadow would darken clear glass.
                self.d2d_ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                self.d2d_ctx.FillGeometry(&geom, &self.text_brush, None);
                self.d2d_ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            }
            // Light glass gets its white from the tone curve alone, so it stays clear.
            if theme.shell_wash.a > 0.004 && !(glass_active && theme.is_light) {
                self.draw_pill_ambient_glow(pill, theme.shell_wash, theme.shell_wash.a);
            }
            if !glass_active {
                if theme.id != NotchThemeId::Obsidian {
                    unsafe {
                        self.text_brush.SetColor(&theme.neutral_rim.to_d2d());
                        self.d2d_ctx.DrawGeometry(
                            &rim,
                            &self.text_brush,
                            1.1,
                            &self.round_stroke,
                        );
                    }
                }
                return;
            }
            if !self.ensure_glass_stops(glass_style, theme.specular, theme.rim_bounce) {
                return;
            }
            let stops_guard = self.glass_stops_cache.borrow();
            let Some(stops) = stops_guard.as_ref() else {
                return;
            };

            // 0. Luminous frosted-glass milk/tint overlay (gives physical glass thickness).
            let frost_a = match glass_style {
                GlassStyle::Regular => theme.frost_alpha_regular,
                GlassStyle::Clear => theme.frost_alpha_clear,
            };
            unsafe {
                self.text_brush
                    .SetColor(&theme.frost_tint.with_alpha(frost_a).to_d2d());
                self.d2d_ctx.FillGeometry(&geom, &self.text_brush, None);
            }

            let cx = pill.left + pill.width * 0.5;
            // 1. Faint light from above.
            let gloss_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: cx, y: pill.top },
                endPoint: D2D_POINT_2F {
                    x: cx,
                    y: pill.top + pill.height * liquid_glass::GLOSS_HEIGHT_FRAC,
                },
            };
            unsafe {
                stops.gloss_brush.SetStartPoint(gloss_props.startPoint);
                stops.gloss_brush.SetEndPoint(gloss_props.endPoint);
                self.d2d_ctx.FillGeometry(&geom, &stops.gloss_brush, None);
            }

            // 2. Curved glass edge: light that gathers at the rim and fades inwards.
            let diag_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: pill.left, y: pill.top },
                endPoint: D2D_POINT_2F { x: pill.right(), y: pill.bottom() },
            };
            unsafe {
                stops.bevel_brush.SetStartPoint(diag_props.startPoint);
                stops.bevel_brush.SetEndPoint(diag_props.endPoint);
                let params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: D2D_RECT_F {
                        left: pill.left - 2.0,
                        top: pill.top - 2.0,
                        right: pill.right() + 2.0,
                        bottom: pill.bottom() + 2.0,
                    },
                    geometricMask: std::mem::ManuallyDrop::new(Some(geom.clone().into())),
                    maskAntialiasMode:
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                self.d2d_ctx.PushLayer(&params, None);
                for (width, strength) in liquid_glass::BEVEL_PASSES {
                    stops.bevel_brush.SetOpacity(strength);
                    self.d2d_ctx.DrawGeometry(&rim, &stops.bevel_brush, width, &self.round_stroke);
                }
                self.d2d_ctx.PopLayer();
                let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
            }

            // 3. Diagonal 135-deg outer specular rim: crisp top-left light catch -> soft mid -> cool-ice bottom-right bounce.
            unsafe {
                stops.rim_brush.SetStartPoint(diag_props.startPoint);
                stops.rim_brush.SetEndPoint(diag_props.endPoint);
                self.d2d_ctx.DrawGeometry(
                    &rim,
                    &stops.rim_brush,
                    liquid_glass::RIM_STROKE_W,
                    &self.round_stroke,
                );
            }

            // 4. Cursor-reactive radial specular sheen (rim catch + subtle inner liquid glow).
            if !reduced_motion {
                if let Some((hx, hy)) = hover_logical {
                    let r = liquid_glass::SHEEN_RADIUS;
                    if hx >= pill.left - r
                        && hx <= pill.right() + r
                        && hy >= pill.top - r
                        && hy <= pill.bottom() + r
                    {
                        let center = D2D_POINT_2F { x: hx, y: hy };
                        let origin = D2D_POINT_2F { x: 0.0, y: 0.0 };
                        unsafe {
                            stops.sheen_inner_brush.SetCenter(center);
                            stops.sheen_inner_brush.SetGradientOriginOffset(origin);
                            stops.sheen_inner_brush.SetRadiusX(r);
                            stops.sheen_inner_brush.SetRadiusY(r);
                            self.d2d_ctx.FillGeometry(&geom, &stops.sheen_inner_brush, None);
                            stops.sheen_rim_brush.SetCenter(center);
                            stops.sheen_rim_brush.SetGradientOriginOffset(origin);
                            stops.sheen_rim_brush.SetRadiusX(r);
                            stops.sheen_rim_brush.SetRadiusY(r);
                            self.d2d_ctx.DrawGeometry(
                                &rim,
                                &stops.sheen_rim_brush,
                                liquid_glass::SHEEN_STROKE_W,
                                &self.round_stroke,
                            );
                        }
                    }
                }
            }
        }

        /// Render a subtle vertical ambient gradient (transparent at top -> `color` at `bottom_alpha`
        /// at the bottom), clipped to the island shell squircle outline.
        pub fn draw_pill_ambient_glow(&self, pill: &PillRect, color: Rgba, bottom_alpha: f32) {
            if bottom_alpha <= 0.004 {
                return;
            }
            let Ok(geom) = self.cached_shell_geometry(pill) else {
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F {
                    x: pill.left + pill.width * 0.5,
                    y: pill.top + pill.height * 0.12,
                },
                endPoint: D2D_POINT_2F {
                    x: pill.left + pill.width * 0.5,
                    y: pill.bottom(),
                },
            };
            let alpha_bits = bottom_alpha.to_bits();
            let mut cache = self.ambient_glow_cache.borrow_mut();
            if !cache
                .iter()
                .any(|c| c.color == color && c.alpha_bits == alpha_bits)
            {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: color.with_alpha(0.0).to_d2d(),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.55,
                        color: color.with_alpha(bottom_alpha * 0.35).to_d2d(),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: color.with_alpha(bottom_alpha).to_d2d(),
                    },
                ];
                unsafe {
                    let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                        &self.d2d_ctx,
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) else {
                        return;
                    };
                    let Ok(brush) = self.d2d_ctx.CreateLinearGradientBrush(&props, None, &coll) else {
                        return;
                    };
                    if cache.len() >= 4 {
                        cache.remove(0);
                    }
                    cache.push(AmbientGlowCache {
                        color,
                        alpha_bits,
                        _stops: coll,
                        brush,
                    });
                }
            }
            if let Some(entry) = cache
                .iter()
                .find(|c| c.color == color && c.alpha_bits == alpha_bits)
            {
                unsafe {
                    entry.brush.SetStartPoint(props.startPoint);
                    entry.brush.SetEndPoint(props.endPoint);
                    self.d2d_ctx.FillGeometry(&geom, &entry.brush, None);
                }
            }
        }

        /// Soft round glow: `color` at the center, fading to nothing at radius `r`.
        pub fn draw_soft_glow(&self, c: (f32, f32), r: f32, color: Rgba) {
            if color.a <= 0.004 || r <= 0.5 {
                return;
            }
            let stop = |position, a| D2D1_GRADIENT_STOP { position, color: color.with_alpha(color.a * a).to_d2d() };
            let stops = [stop(0.0, 1.0), stop(0.45, 0.45), stop(0.75, 0.12), stop(1.0, 0.0)];
            let center = D2D_POINT_2F { x: c.0, y: c.1 };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center,
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: r,
                radiusY: r,
            };
            unsafe {
                let Ok(stops) = ID2D1RenderTarget::CreateGradientStopCollection(
                    &self.d2d_ctx,
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) else {
                    return;
                };
                if let Ok(brush) = self.d2d_ctx.CreateRadialGradientBrush(&props, None, &stops) {
                    let rc = D2D_RECT_F { left: c.0 - r, top: c.1 - r, right: c.0 + r, bottom: c.1 + r };
                    self.d2d_ctx.FillRectangle(&rc, &brush);
                }
            }
        }

        /// Stroke a subtle 1 px context-aware rim around the island squircle outline.
        pub fn draw_pill_rim_glow(&self, pill: &PillRect, color: Rgba) {
            if color.a <= 0.004 {
                return;
            }
            let Ok((_, rim)) = self.cached_shell_geometries(pill) else {
                return;
            };
            unsafe {
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx
                    .DrawGeometry(&rim, &self.text_brush, 1.0, &self.round_stroke);
            }
        }

        /// Blurred drop shadow of `geom`. The recorded command list + Shadow effect are cached and
        /// rebuilt only when the shape (or shadow spec) changes.
        fn draw_shadow(&self, pill: &PillRect, geom: &ID2D1PathGeometry, sh: crate::render::tokens::ShadowSpec) {
            let key = [
                pill.left, pill.top, pill.width, pill.height, pill.corner_radius,
                sh.blur, sh.alpha, if pill.classic_attached { 1.0 } else { 0.0 },
            ];
            let mut cache = self.shadow_cache.borrow_mut();
            let stale = cache.as_ref().map_or(true, |c| {
                c.key.iter().zip(key.iter()).any(|(a, b)| (a - b).abs() > 0.01)
            });
            if stale {
                *cache = self.build_shadow(geom, sh, key);
            }
            if let Some(c) = cache.as_ref() {
                unsafe {
                    if let Ok(img) = c.effect.GetOutput() {
                        self.d2d_ctx.DrawImage(
                            &img,
                            Some(&D2D_POINT_2F { x: 0.0, y: sh.dy }),
                            None,
                            D2D1_INTERPOLATION_MODE_LINEAR,
                            D2D1_COMPOSITE_MODE_SOURCE_OVER,
                        );
                    }
                }
            }
        }

        fn build_shadow(
            &self,
            geom: &ID2D1PathGeometry,
            sh: crate::render::tokens::ShadowSpec,
            key: [f32; 8],
        ) -> Option<ShadowCache> {
            unsafe {
                let ctx = &self.d2d_ctx;
                let cl = ctx.CreateCommandList().ok()?;
                let prev = self.current_target();
                let mut old = MATRIX_IDENTITY;
                ctx.GetTransform(&mut old);
                ctx.SetTarget(&cl);
                ctx.SetTransform(&MATRIX_IDENTITY);
                self.text_brush.SetColor(&Rgba::hex(0, 1.0).to_d2d());
                ctx.FillGeometry(geom, &self.text_brush, None);
                ctx.SetTarget(prev.as_ref());
                ctx.SetTransform(&old);
                cl.Close().ok()?;
                let effect = ctx.CreateEffect(&CLSID_D2D1Shadow).ok()?;
                effect.SetInput(0, &cl, true);
                // D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION = 0, D2D1_SHADOW_PROP_COLOR = 1 (vec4).
                let sd = (sh.blur * 0.5).max(0.1);
                effect.SetValue(0, D2D1_PROPERTY_TYPE_UNKNOWN, &sd.to_le_bytes()).ok()?;
                let mut col = [0u8; 16];
                for (i, v) in [0.0f32, 0.0, 0.0, sh.alpha].iter().enumerate() {
                    col[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                }
                effect.SetValue(1, D2D1_PROPERTY_TYPE_UNKNOWN, &col).ok()?;
                Some(ShadowCache { key, effect })
            }
        }

        fn current_target(&self) -> Option<ID2D1Image> {
            unsafe { self.d2d_ctx.GetTarget().ok() }
        }

        pub fn begin_frame(&self) {
            self.blur_used.set(false);
            self.light_ink_remap.set(false);
            unsafe {
                self.d2d_ctx.BeginDraw();
                self.d2d_ctx.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
            }
        }

        /// Run `f` with automatic near-white -> deep-slate ink remapping enabled (used on Frost
        /// light glass so sub-pages using default white monochrome tokens remain crisp and legible).
        pub fn with_light_ink_remap<R>(&self, enable: bool, f: impl FnOnce() -> R) -> R {
            let prev = self.light_ink_remap.replace(enable);
            let out = f();
            self.light_ink_remap.set(prev);
            out
        }

        /// The Notch palette for these settings and the desktop behind the glass.
        pub fn notch_theme(&self, a: &crate::services::store::AppearanceSettings) -> NotchTheme {
            NotchTheme::resolve_over(&a.theme_id, &a.accent_color, self.glass_over_light.get())
        }

        #[inline]
        pub(crate) fn remap_ink(&self, c: Rgba) -> Rgba {
            if !self.light_ink_remap.get() {
                return c;
            }
            if c.r >= 0.92 && c.g >= 0.92 && c.b >= 0.92 {
                let a = if c.a >= 0.30 && c.a < 0.85 {
                    (c.a + 0.14).min(0.92)
                } else {
                    c.a
                };
                Rgba::hex(0x0F172A, a)
            } else {
                c
            }
        }

        // ---------------------------------------------------------------- text

        /// Draw `s` with a type-ramp style inside `rect` (vertically centered, single line,
        /// trailing-ellipsis trimmed). Tabular figures follow the style (`Display` only).
        fn text_key_hash(
            kind: u8,
            style: TextStyle,
            align: Align,
            tnum: bool,
            w_bits: u32,
            h_bits: u32,
            s: &str,
        ) -> u64 {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            let mut mix = |bytes: &[u8]| {
                for &b in bytes {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x100_0000_01b3);
                }
            };
            mix(&[kind, style as u8, align as u8, tnum as u8]);
            mix(&w_bits.to_le_bytes());
            mix(&h_bits.to_le_bytes());
            mix(s.as_bytes());
            h
        }

        fn cached_text_layout(
            &self,
            s: &str,
            style: TextStyle,
            align: Align,
            tnum: bool,
            w: f32,
            h: f32,
            wrapped: bool,
        ) -> Option<IDWriteTextLayout> {
            let kind = if wrapped { 1 } else { 0 };
            let w_bits = w.to_bits();
            let h_bits = h.to_bits();
            let hash = Self::text_key_hash(kind, style, align, tnum, w_bits, h_bits, s);
            if let Some(bucket) = self.text_layout_cache.borrow().get(&hash) {
                if let Some(e) = bucket.iter().find(|e| {
                    e.kind == kind
                        && e.style == style
                        && e.align == align
                        && e.tnum == tnum
                        && e.w_bits == w_bits
                        && e.h_bits == h_bits
                        && e.text == s
                }) {
                    return Some(e.layout.clone());
                }
            }
            let wide: Vec<u16> = s.encode_utf16().collect();
            let i = TextFormats::idx(style, align);
            unsafe {
                let layout = self
                    ._dwrite_factory
                    .CreateTextLayout(&wide, &self.formats.ramp[i], w, h)
                    .ok()?;
                let _ = layout.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    },
                    &self.formats.ellipsis[i],
                );
                if wrapped {
                    let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                }
                if tnum {
                    let _ = layout.SetTypography(
                        &self.formats.tnum,
                        DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 },
                    );
                }
                let mut cache = self.text_layout_cache.borrow_mut();
                if cache.len() >= 256 && !cache.contains_key(&hash) {
                    cache.clear();
                }
                cache.entry(hash).or_default().push(CachedTextLayout {
                    kind,
                    style,
                    align,
                    tnum,
                    w_bits,
                    h_bits,
                    text: s.to_string(),
                    layout: layout.clone(),
                });
                Some(layout)
            }
        }

        fn cached_measure(&self, s: &str, style: TextStyle, tnum: bool) -> f32 {
            let hash = Self::text_key_hash(2, style, Align::Leading, tnum, 0, 0, s);
            if let Some(bucket) = self.measure_cache.borrow().get(&hash) {
                if let Some(e) = bucket
                    .iter()
                    .find(|e| e.style == style && e.tnum == tnum && e.text == s)
                {
                    return e.width;
                }
            }
            let wide: Vec<u16> = s.encode_utf16().collect();
            let i = TextFormats::idx(style, Align::Leading);
            let width = unsafe {
                let Ok(layout) =
                    self._dwrite_factory.CreateTextLayout(&wide, &self.formats.ramp[i], 4096.0, 64.0)
                else {
                    return 0.0;
                };
                if tnum {
                    let _ = layout.SetTypography(
                        &self.formats.tnum,
                        DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 },
                    );
                }
                let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    m.widthIncludingTrailingWhitespace
                } else {
                    0.0
                }
            };
            let mut cache = self.measure_cache.borrow_mut();
            if cache.len() >= 512 && !cache.contains_key(&hash) {
                cache.clear();
            }
            cache.entry(hash).or_default().push(CachedMeasure {
                style,
                tnum,
                text: s.to_string(),
                width,
            });
            width
        }

        /// Colour alpha is honoured; layer opacity multiplies on top.
        pub fn text(&self, s: &str, style: TextStyle, rect: D2D_RECT_F, color: Rgba, align: Align) {
            self.draw_text_impl(s, style, rect, color, align, style.token().tnum);
        }

        /// Like [`Self::text`] but with tabular figures (`tnum`) forced on: clocks, timers,
        /// countdowns, percentages, anything whose digits change.
        pub fn text_tnum(&self, s: &str, style: TextStyle, rect: D2D_RECT_F, color: Rgba, align: Align) {
            self.draw_text_impl(s, style, rect, color, align, true);
        }

        /// Draw word-wrapped text inside `rect` (up to whatever lines fit in `rect` height,
        /// trailing-ellipsis trimmed). Used for 2-column synced lyrics.
        pub fn text_wrapped(&self, s: &str, style: TextStyle, rect: D2D_RECT_F, color: Rgba, align: Align) {
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            if s.is_empty() || color.a <= 0.003 || w <= 1.0 || h <= 1.0 {
                return;
            }
            let Some(layout) = self.cached_text_layout(s, style, align, false, w, h, true) else {
                return;
            };
            let color = self.remap_ink(color);
            unsafe {
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx.DrawTextLayout(
                    D2D_POINT_2F { x: rect.left, y: rect.top },
                    &layout,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }

        fn draw_text_impl(
            &self,
            s: &str,
            style: TextStyle,
            rect: D2D_RECT_F,
            color: Rgba,
            align: Align,
            tnum: bool,
        ) {
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            if s.is_empty() || color.a <= 0.003 || w <= 1.0 || h <= 1.0 {
                return;
            }
            let Some(layout) = self.cached_text_layout(s, style, align, tnum, w, h, false) else {
                return;
            };
            let color = self.remap_ink(color);
            unsafe {
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx.DrawTextLayout(
                    D2D_POINT_2F { x: rect.left, y: rect.top },
                    &layout,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }

        /// Laid-out width (logical px) of `s` in a ramp style (for right-aligned / inline layouts).
        pub fn measure_text(&self, s: &str, style: TextStyle, tnum: bool) -> f32 {
            self.cached_measure(s, style, tnum)
        }

        /// Shared text format for the icon font at `size` px (cached per size).
        pub fn icon_format(&self, size: f32) -> Option<IDWriteTextFormat> {
            let key = size.to_bits();
            if let Some(f) = self.icon_formats.borrow().get(&key) {
                return Some(f.clone());
            }
            let family = if self.icon_fluent {
                crate::render::icons::FONT_FLUENT
            } else {
                crate::render::icons::FONT_MDL2
            };
            let f = make_system_format(&self._dwrite_factory, family, size, 400, DWRITE_TEXT_ALIGNMENT_CENTER).ok()?;
            let mut map = self.icon_formats.borrow_mut();
            if map.len() >= 32 {
                map.clear();
            }
            map.insert(key, f.clone());
            Some(f)
        }

        /// Draw one glyph (UTF-16 units) centered on `(cx, cy)` with the icon font.
        pub fn draw_glyph(&self, glyph: &[u16], cx: f32, cy: f32, size: f32, color: Rgba) {
            if color.a <= 0.003 {
                return;
            }
            let Some(fmt) = self.icon_format(size) else {
                return;
            };
            let half = size * 1.0;
            let rect = D2D_RECT_F { left: cx - half, top: cy - half, right: cx + half, bottom: cy + half };
            let color = self.remap_ink(color);
            unsafe {
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx.DrawText(
                    glyph,
                    &fmt,
                    &rect,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        // ---------------------------------------------------------------- vector helpers

        /// Stroke an open/closed polyline with round caps and joins.
        pub fn stroke_polyline(&self, pts: &[(f32, f32)], width: f32, color: Rgba, closed: bool) {
            if pts.len() < 2 || color.a <= 0.003 {
                return;
            }
            unsafe {
                let Ok(geom) = self.d2d_factory.CreatePathGeometry() else { return };
                let Ok(sink) = geom.Open() else { return };
                let pt = |p: (f32, f32)| D2D_POINT_2F { x: p.0, y: p.1 };
                sink.BeginFigure(pt(pts[0]), D2D1_FIGURE_BEGIN_FILLED);
                for p in &pts[1..] {
                    sink.AddLine(pt(*p));
                }
                sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
                if sink.Close().is_err() {
                    return;
                }
                let color = self.remap_ink(color);
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx
                    .DrawGeometry(&geom, &self.text_brush, width, &self.round_stroke);
            }
        }

        /// Fill (and round off with a thin same-color stroke) a closed polygon.
        pub fn fill_polygon(&self, pts: &[(f32, f32)], color: Rgba, round: f32) {
            if pts.len() < 3 || color.a <= 0.003 {
                return;
            }
            unsafe {
                let Ok(geom) = self.d2d_factory.CreatePathGeometry() else { return };
                let Ok(sink) = geom.Open() else { return };
                let pt = |p: (f32, f32)| D2D_POINT_2F { x: p.0, y: p.1 };
                sink.BeginFigure(pt(pts[0]), D2D1_FIGURE_BEGIN_FILLED);
                for p in &pts[1..] {
                    sink.AddLine(pt(*p));
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_err() {
                    return;
                }
                let color = self.remap_ink(color);
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx.FillGeometry(&geom, &self.text_brush, None);
                if round > 0.0 {
                    self.d2d_ctx
                        .DrawGeometry(&geom, &self.text_brush, round, &self.round_stroke);
                }
            }
        }

        /// Fill a squircle (continuous-corner) rectangle: buttons, tiles, art, hover rows.
        pub fn fill_squircle(&self, rect: (f32, f32, f32, f32), radius: f32, color: Rgba) {
            if color.a <= 0.003 {
                return;
            }
            // Groups and buttons on light glass are soft white, like the Dock's. Thin shapes are
            // tracks and hairlines, which need ink.
            let soft = self.glass_over_light.get() == Some(true)
                && self.light_ink_remap.get()
                && color.a < 0.24
                && rect.3 - rect.1 > 8.0
                && color.r.min(color.g).min(color.b) >= 0.92;
            let color = if soft { color.with_alpha(color.a * 4.0) } else { self.remap_ink(color) };
            if let Some(g) = self.cached_squircle_geometry(rect, radius) {
                unsafe {
                    self.text_brush.SetColor(&color.to_d2d());
                    self.d2d_ctx.FillGeometry(&g, &self.text_brush, None);
                }
            }
        }

        /// A small floating panel. On the glass Notch it is a clear piece of the same glass: it
        /// replaces the content below it, so the desktop shows through. On a solid Notch it is `solid`.
        pub fn fill_floating(&self, rect: (f32, f32, f32, f32), radius: f32, solid: Rgba, alpha: f32) {
            let Some(light) = self.glass_over_light.get() else {
                self.with_light_ink_remap(false, || self.fill_squircle(rect, radius, solid.fade(alpha)));
                return;
            };
            let Some(g) = self.cached_squircle_geometry(rect, radius) else {
                return;
            };
            let fill = if light { 0.50 } else { 0.14 };
            let white = Rgba::new(1.0, 1.0, 1.0, 1.0);
            unsafe {
                self.text_brush.SetColor(&white.with_alpha(fill * alpha).to_d2d());
                self.d2d_ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                self.d2d_ctx.FillGeometry(&g, &self.text_brush, None);
                self.d2d_ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            }
            self.glass_rim(rect, radius, alpha);
        }

        /// The lit edge of a card or panel on the glass Notch. A solid Notch has none.
        pub fn glass_rim(&self, rect: (f32, f32, f32, f32), radius: f32, alpha: f32) {
            let Some(light) = self.glass_over_light.get() else {
                return;
            };
            let rim = if light { 0.75 } else { 0.26 };
            if let Some(g) = self.cached_squircle_geometry(rect, radius) {
                unsafe {
                    self.text_brush.SetColor(&Rgba::new(1.0, 1.0, 1.0, rim * alpha).to_d2d());
                    self.d2d_ctx.DrawGeometry(&g, &self.text_brush, 0.8, &self.round_stroke);
                }
            }
        }

        /// Stroke a squircle rectangle with a crisp 1px-class solid border.
        pub fn stroke_squircle(&self, rect: (f32, f32, f32, f32), radius: f32, width: f32, color: Rgba) {
            if color.a <= 0.003 || width <= 0.0 {
                return;
            }
            let color = self.remap_ink(color);
            if let Some(g) = self.cached_squircle_geometry(rect, radius) {
                unsafe {
                    self.text_brush.SetColor(&color.to_d2d());
                    self.d2d_ctx.DrawGeometry(&g, &self.text_brush, width, &self.round_stroke);
                }
            }
        }

        /// Stroke a squircle rectangle with a crisp dashed border (e.g. Shelf dropzone).
        pub fn stroke_squircle_dashed(&self, rect: (f32, f32, f32, f32), radius: f32, width: f32, color: Rgba) {
            if color.a <= 0.003 || width <= 0.0 {
                return;
            }
            let color = self.remap_ink(color);
            let Some(g) = self.cached_squircle_geometry(rect, radius) else {
                return;
            };
            unsafe {
                self.text_brush.SetColor(&color.to_d2d());
                self.d2d_ctx.DrawGeometry(
                    &g,
                    &self.text_brush,
                    width,
                    &self.dashed_stroke,
                );
            }
        }

        // ---------------------------------------------------------------- layers

        fn push_opacity(&self, opacity: f32) {
            unsafe {
                let params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: D2D_RECT_F { left: -1.0e6, top: -1.0e6, right: 1.0e6, bottom: 1.0e6 },
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: MATRIX_IDENTITY,
                    opacity: opacity.clamp(0.0, 1.0),
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS1_NONE,
                };
                self.d2d_ctx.PushLayer(&params, None::<&ID2D1Layer>);
            }
        }

        /// Run `f` with its draw calls transformed by `fx` (opacity, scale about a pivot, offset,
        /// optional Gaussian blur). When `fx` is the identity nothing extra is done; blur uses a
        /// command list + `GaussianBlur` effect and is applied to at most one layer per frame.
        /// Under `reducedMotion` only the opacity is honoured.
        pub fn with_layer<R>(&self, fx: LayerFx, f: impl FnOnce(&Self) -> R) -> R {
            let fx = if self.reduced_motion.get() {
                LayerFx { scale: 1.0, dx: 0.0, dy: 0.0, blur_px: 0.0, ..fx }
            } else {
                fx
            };
            if fx.is_identity() {
                return f(self);
            }
            let ctx = &self.d2d_ctx;
            unsafe {
                let mut old = MATRIX_IDENTITY;
                ctx.GetTransform(&mut old);
                let m = mat_mul(fx.matrix(), old);
                let blur = fx.blur_px > 0.5 && !self.blur_used.get();
                let cl = if blur { ctx.CreateCommandList().ok() } else { None };
                let Some(cl) = cl else {
                    ctx.SetTransform(&m);
                    let layered = fx.opacity < 0.995;
                    if layered {
                        self.push_opacity(fx.opacity);
                    }
                    let r = f(self);
                    if layered {
                        ctx.PopLayer();
                    }
                    ctx.SetTransform(&old);
                    return r;
                };
                self.blur_used.set(true);
                let prev = self.current_target();
                ctx.SetTarget(&cl);
                ctx.SetTransform(&MATRIX_IDENTITY);
                let r = f(self);
                ctx.SetTarget(prev.as_ref());
                ctx.SetTransform(&old);
                let _ = cl.Close();

                let mut slot = self.blur_fx.borrow_mut();
                if slot.is_none() {
                    *slot = ctx.CreateEffect(&CLSID_D2D1GaussianBlur).ok();
                }
                if let Some(effect) = slot.as_ref() {
                    effect.SetInput(0, &cl, true);
                    let sd = fx.blur_px * 0.5;
                    let _ = effect.SetValue(0, D2D1_PROPERTY_TYPE_UNKNOWN, &sd.to_le_bytes());
                    ctx.SetTransform(&m);
                    let layered = fx.opacity < 0.995;
                    if layered {
                        self.push_opacity(fx.opacity);
                    }
                    if let Ok(img) = effect.GetOutput() {
                        ctx.DrawImage(&img, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                    }
                    if layered {
                        ctx.PopLayer();
                    }
                    ctx.SetTransform(&old);
                }
                r
            }
        }

        pub fn end_frame(&self) -> Result<(), String> {
            unsafe {
                self.d2d_ctx
                    .EndDraw(None, None)
                    .map_err(|e| format!("EndDraw failed: {e}"))?;
                #[cfg(test)]
                crate::render::snapshot::grab(&self.d2d_ctx);
                self.swap_chain
                    .Present(1, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0))
                    .ok()
                    .map_err(|e| format!("Present failed: {e}"))?;
                let _ = self.dcomp_device.Commit();
            }
            Ok(())
        }
    }

    const MATRIX_IDENTITY: Matrix3x2 =
        Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };

    /// `a * b` for row-vector convention (apply `a` first, then `b`).
    fn mat_mul(a: [f32; 6], b: Matrix3x2) -> Matrix3x2 {
        Matrix3x2 {
            M11: a[0] * b.M11 + a[1] * b.M21,
            M12: a[0] * b.M12 + a[1] * b.M22,
            M21: a[2] * b.M11 + a[3] * b.M21,
            M22: a[2] * b.M12 + a[3] * b.M22,
            M31: a[4] * b.M11 + a[5] * b.M21 + b.M31,
            M32: a[4] * b.M12 + a[5] * b.M22 + b.M32,
        }
    }

    // ---- D2 ----
    impl NativeCompositor {
        /// 4x4 premultiplied-BGRA downsample of encoded image bytes (album-art accent source).
        pub fn downsample_4x4(&self, bytes: &[u8]) -> Option<[u8; 64]> {
            use windows::Win32::Graphics::Imaging::WICBitmapInterpolationModeFant;
            let wic = self.wic_factory.as_ref()?;
            unsafe {
                let stream = wic.CreateStream().ok()?;
                stream.InitializeFromMemory(bytes).ok()?;
                let decoder = wic
                    .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                    .ok()?;
                let frame = decoder.GetFrame(0).ok()?;
                let conv = wic.CreateFormatConverter().ok()?;
                conv.Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
                let scaler = wic.CreateBitmapScaler().ok()?;
                scaler.Initialize(&conv, 4, 4, WICBitmapInterpolationModeFant).ok()?;
                let mut out = [0u8; 64];
                scaler.CopyPixels(std::ptr::null(), 16, &mut out).ok()?;
                Some(out)
            }
        }
    }

    /// `D2D_RECT_F` from `(left, top, right, bottom)`.
    pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
        D2D_RECT_F { left: l, top: t, right: r, bottom: b }
    }

    unsafe fn create_target_bitmap(
        d2d_ctx: &ID2D1DeviceContext,
        swap_chain: &IDXGISwapChain1,
        effective_scale: f32,
    ) -> Result<ID2D1Bitmap1, String> {
        let surface: IDXGISurface = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("GetBuffer(0) failed: {e}"))?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * effective_scale,
            dpiY: 96.0 * effective_scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        d2d_ctx
            .CreateBitmapFromDxgiSurface(&surface, Some(&props))
            .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))
    }

    unsafe fn decode_wic_to_d2d(
        wic: &IWICImagingFactory2,
        d2d_ctx: &ID2D1DeviceContext,
        bytes: &[u8],
    ) -> Result<ID2D1Bitmap, String> {
        let stream = wic
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream failed: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory failed: {e}"))?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC CreateDecoderFromStream failed: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("WIC GetFrame failed: {e}"))?;
        let converter = wic
            .CreateFormatConverter()
            .map_err(|e| format!("WIC CreateFormatConverter failed: {e}"))?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("WIC converter Initialize failed: {e}"))?;
        d2d_ctx
            .CreateBitmapFromWicBitmap(&converter, None)
            .map(|b| b.into())
            .map_err(|e| format!("CreateBitmapFromWicBitmap failed: {e}"))
    }
}

#[cfg(windows)]
pub use win_impl::{rect, windows_transparency_enabled, Align, LayerFx, NativeCompositor, TextFormats};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tucked_notch_leaves_through_the_top_and_never_detaches_from_it() {
        let rest = PillRect::centered(300.0, 40.0, 16.0, 0.0, true);
        assert_eq!(rest.tucked(0.0).bottom(), rest.bottom());
        assert!(rest.tucked(1.0).bottom() < 0.0);
        let over = rest.tucked(-0.05);
        assert_eq!(over.top, 0.0);
        assert!(over.height > rest.height);
        assert!(PillRect::centered(300.0, 40.0, 16.0, 8.0, false).tucked(1.0).bottom() < 0.0);
    }

    #[test]
    fn pill_rect_clamps_to_nusa_max_active_region() {
        let p = PillRect::centered(900.0, 400.0, 28.0, 10.0, false);
        assert_eq!(p.width, MAX_ACTIVE_LOGICAL_W);
        assert_eq!(p.height, MAX_ACTIVE_LOGICAL_H);
        assert!((p.left - 18.0).abs() < 0.01);

        let (l, t, r, b) = p.physical_rgn_rect(1.5);
        assert!(l >= 0 && t >= 0);
        assert!(r <= (CANVAS_LOGICAL_W * 1.5).ceil() as i32);
        assert!(b <= (CANVAS_LOGICAL_H * 1.5).ceil() as i32);
    }

    #[test]
    fn icon_bmp_flips_rows_and_fixes_alpha() {
        // 1x2 BMP, bottom-up: first stored row is the bottom pixel. Both alpha-less.
        let mut bmp = vec![0u8; 54];
        bmp[10] = 54;
        bmp[18] = 1;
        bmp[22] = 2;
        bmp[28] = 32;
        bmp.extend_from_slice(&[1, 2, 3, 0, 0, 0, 0, 0]); // bottom: colored, top: empty
        let (w, h, px) = icon_bmp_to_pbgra(&bmp).unwrap();
        assert_eq!((w, h), (1, 2));
        assert_eq!(px, vec![0, 0, 0, 0, 1, 2, 3, 255]);
        assert!(icon_bmp_to_pbgra(&bmp[..40]).is_none());
    }

    #[test]
    fn notch_rim_leaves_the_screen_edge_unlit() {
        let notch = PillRect::centered(300.0, 40.0, 16.0, 0.0, true);
        let ear = notch.ears();
        let rim = notch.rim_outline();
        assert_eq!(rim[0], Seg::Move((notch.right() + ear, 0.0)));
        assert!(!rim.iter().any(|s| matches!(s, Seg::Line((_, y)) if *y == 0.0)));
        let pill = PillRect::centered(300.0, 40.0, 16.0, 8.0, false);
        assert_eq!(pill.rim_outline(), pill.outline());
    }

    #[test]
    fn classic_pill_attaches_flush_to_top_edge() {
        let p = PillRect::centered(214.0, 36.0, 18.0, 10.0, true);
        assert_eq!(p.top, 0.0);
        assert!(p.contains_logical(370.0, 18.0));
        assert!(!p.contains_logical(10.0, 18.0));
    }
}
