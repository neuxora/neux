//! Apple SF-Symbol-grade vector icon rasterizer and cache for Neux Dock.
//!
//! Rasterizes crisp anti-aliased premultiplied BGRA8 icons via Direct2D onto an `IWICBitmap`
//! render target using round caps, round joins, and optical 24x24 SF-Symbol proportions.
//! Results are cached by `(SfIconKind, size_px, color_rgba_u8)` so steady-state frames
//! perform zero Direct2D allocations.

use std::collections::HashMap;
use std::sync::Arc;

/// Dedicated high-bit texture ID namespace so SF-Symbol icons never collide with
/// text bitmaps or app icons in `UiRenderer`.
const SF_ICON_TEX_NAMESPACE: u64 = 0x5346_4943_0000_0000;

/// Default maximum number of cached SF-Symbol bitmaps before LRU eviction.
pub const DEFAULT_SF_ICON_CACHE_CAPACITY: usize = 256;

/// Complete set of Apple SF-Symbol-grade vector icons for the Dock bar and popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SfIconKind {
    Launchpad = 0,
    Spotlight = 1,
    ControlCenter = 2,
    Clock = 3,
    Calendar = 4,
    WeatherSun = 5,
    WeatherCloud = 6,
    WeatherPartlyCloudy = 7,
    WeatherRain = 8,
    WeatherStorm = 9,
    WeatherSnow = 10,
    WeatherFog = 11,
    FileShelf = 12,
    AskNeux = 13,
    Workspaces = 14,
    MediaPlay = 15,
    MediaPause = 16,
    MediaMusic = 17,
    VolumeHigh = 18,
    VolumeMuted = 19,
    Wifi = 20,
    Bluetooth = 21,
    Brightness = 22,
    Bell = 23,
    Settings = 24,
    CloseX = 25,
    Search = 26,
    MediaPrev = 27,
    MediaNext = 28,
    PopOut = 29,
    PowerLock = 30,
    PowerSleep = 31,
    PowerRestart = 32,
    PowerShutdown = 33,
    Headphones = 34,
    Monitor = 35,
    PrayerMoon = 36,
    PrayerSunrise = 37,
    Airplane = 38,
    Hotspot = 39,
    Mic = 40,
    MicMuted = 41,
    PowerPlan = 42,
    Folder = 43,
    WifiLow = 44,
    WifiMedium = 45,
    ChevronUp = 46,
    NeuxMark = 47,
}

/// Ordered list of every `SfIconKind` variant (used by tests and diagnostics).
pub const ALL_SF_ICONS: &[SfIconKind] = &[
    SfIconKind::Launchpad,
    SfIconKind::Spotlight,
    SfIconKind::ControlCenter,
    SfIconKind::Clock,
    SfIconKind::Calendar,
    SfIconKind::WeatherSun,
    SfIconKind::WeatherCloud,
    SfIconKind::WeatherPartlyCloudy,
    SfIconKind::WeatherRain,
    SfIconKind::WeatherStorm,
    SfIconKind::WeatherSnow,
    SfIconKind::WeatherFog,
    SfIconKind::FileShelf,
    SfIconKind::AskNeux,
    SfIconKind::Workspaces,
    SfIconKind::MediaPlay,
    SfIconKind::MediaPause,
    SfIconKind::MediaMusic,
    SfIconKind::VolumeHigh,
    SfIconKind::VolumeMuted,
    SfIconKind::Wifi,
    SfIconKind::Bluetooth,
    SfIconKind::Brightness,
    SfIconKind::Bell,
    SfIconKind::Settings,
    SfIconKind::CloseX,
    SfIconKind::Search,
    SfIconKind::MediaPrev,
    SfIconKind::MediaNext,
    SfIconKind::PopOut,
    SfIconKind::PowerLock,
    SfIconKind::PowerSleep,
    SfIconKind::PowerRestart,
    SfIconKind::PowerShutdown,
    SfIconKind::Headphones,
    SfIconKind::Monitor,
    SfIconKind::PrayerMoon,
    SfIconKind::PrayerSunrise,
    SfIconKind::Airplane,
    SfIconKind::Hotspot,
    SfIconKind::Mic,
    SfIconKind::MicMuted,
    SfIconKind::PowerPlan,
    SfIconKind::Folder,
    SfIconKind::WifiLow,
    SfIconKind::WifiMedium,
    SfIconKind::ChevronUp,
    SfIconKind::NeuxMark,
];

/// Premultiplied BGRA8 rasterized SF-Symbol bitmap ready for `UiRenderer::upload_texture_bgra`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SfIconBitmap {
    pub tex_id: u64,
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA8 pixels (`width * height * 4` bytes).
    pub pixels_bgra: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SfIconKey {
    kind: SfIconKind,
    size_px: u32,
    color_rgba: [u8; 4],
}

/// Compute a deterministic texture ID in `SF_ICON_TEX_NAMESPACE` for `(kind, size_px, color_rgba)`.
pub const fn icon_tex_id(kind: SfIconKind, size_px: u32, color_rgba: [u8; 4]) -> u64 {
    let k = kind as u64;
    let s = (size_px as u64) & 0x3FF;
    let c = ((color_rgba[0] as u64) << 24)
        | ((color_rgba[1] as u64) << 16)
        | ((color_rgba[2] as u64) << 8)
        | (color_rgba[3] as u64);
    // Mix into lower 32 bits cleanly without colliding with TEXT_TEX_NAMESPACE or app IDs.
    let mixed = (k.wrapping_mul(0x9E37_79B1) ^ s.wrapping_mul(0x85EB_CA77) ^ c) & 0xFFFF_FFFF;
    SF_ICON_TEX_NAMESPACE | mixed
}

/// Convert normalized `[f32; 4]` RGBA into `[u8; 4]` RGBA.
pub fn rgba_f32_to_u8(rgba: [f32; 4]) -> [u8; 4] {
    [
        (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

struct CacheEntry {
    bitmap: Arc<SfIconBitmap>,
    last_used: u64,
}

/// Vector icon rasterizer with bounded LRU cache.
pub struct SfIconRasterizer {
    backend: platform::SfIconBackend,
    cache: HashMap<SfIconKey, CacheEntry>,
    max_entries: usize,
    tick: u64,
}

impl SfIconRasterizer {
    /// Create a new `SfIconRasterizer` with the default 256-entry LRU cache.
    pub fn new() -> Result<Self, String> {
        Self::with_capacity(DEFAULT_SF_ICON_CACHE_CAPACITY)
    }

    /// Create a new `SfIconRasterizer` with a custom cache capacity.
    pub fn with_capacity(max_entries: usize) -> Result<Self, String> {
        let backend = platform::SfIconBackend::new()?;
        Ok(Self {
            backend,
            cache: HashMap::new(),
            max_entries: max_entries.max(32),
            tick: 0,
        })
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Rasterize `kind` at `size_px x size_px` with `color_rgba` (`[R, G, B, A]` in `0..=255`).
    pub fn rasterize(
        &mut self,
        kind: SfIconKind,
        size_px: u32,
        color_rgba: [u8; 4],
    ) -> Option<Arc<SfIconBitmap>> {
        let dim = size_px.clamp(12, 256);
        let key = SfIconKey {
            kind,
            size_px: dim,
            color_rgba,
        };
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;

        if let Some(entry) = self.cache.get_mut(&key) {
            entry.last_used = now;
            return Some(Arc::clone(&entry.bitmap));
        }

        let tex_id = icon_tex_id(kind, dim, color_rgba);
        let bitmap = Arc::new(self.backend.rasterize(tex_id, kind, dim, color_rgba)?);
        self.evict_if_needed();
        self.cache.insert(
            key,
            CacheEntry {
                bitmap: Arc::clone(&bitmap),
                last_used: now,
            },
        );
        Some(bitmap)
    }

    /// Convenience wrapper accepting normalized `[f32; 4]` RGBA colors.
    pub fn rasterize_f32(
        &mut self,
        kind: SfIconKind,
        size_px: u32,
        color_rgba: [f32; 4],
    ) -> Option<Arc<SfIconBitmap>> {
        self.rasterize(kind, size_px, rgba_f32_to_u8(color_rgba))
    }

    fn evict_if_needed(&mut self) {
        while self.cache.len() >= self.max_entries {
            let oldest_key = self
                .cache
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(&k, _)| k);
            if let Some(k) = oldest_key {
                self.cache.remove(&k);
            } else {
                break;
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::f32::consts::PI;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
        D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
        D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID,
        D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
        D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };

    pub struct SfIconBackend {
        wic_factory: IWICImagingFactory,
        d2d_factory: ID2D1Factory,
        round_stroke: ID2D1StrokeStyle,
    }

    impl SfIconBackend {
        pub fn new() -> Result<Self, String> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let wic_factory: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| format!("WIC factory creation failed: {e}"))?;
                let d2d_factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                        .map_err(|e| format!("D2D1 factory creation failed: {e}"))?;

                let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 2.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                };
                let round_stroke = d2d_factory
                    .CreateStrokeStyle(&stroke_props, None)
                    .map_err(|e| format!("CreateStrokeStyle failed: {e}"))?;

                Ok(Self {
                    wic_factory,
                    d2d_factory,
                    round_stroke,
                })
            }
        }

        pub fn rasterize(
            &self,
            tex_id: u64,
            kind: SfIconKind,
            size_px: u32,
            color_rgba: [u8; 4],
        ) -> Option<SfIconBitmap> {
            unsafe {
                let wic_bmp = self
                    .wic_factory
                    .CreateBitmap(
                        size_px,
                        size_px,
                        &GUID_WICPixelFormat32bppPBGRA,
                        WICBitmapCacheOnLoad,
                    )
                    .ok()?;

                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: Default::default(),
                };

                let rt = self
                    .d2d_factory
                    .CreateWicBitmapRenderTarget(&wic_bmp, &rt_props)
                    .ok()?;

                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                let color = D2D1_COLOR_F {
                    r: color_rgba[0] as f32 / 255.0,
                    g: color_rgba[1] as f32 / 255.0,
                    b: color_rgba[2] as f32 / 255.0,
                    a: color_rgba[3] as f32 / 255.0,
                };
                let brush = rt.CreateSolidColorBrush(&color, None).ok()?;
                let soft_color = D2D1_COLOR_F {
                    r: color.r,
                    g: color.g,
                    b: color.b,
                    a: (color.a * 0.42).clamp(0.0, 1.0),
                };
                let soft_brush = rt.CreateSolidColorBrush(&soft_color, None).ok()?;

                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                let ctx = DrawCtx {
                    factory: &self.d2d_factory,
                    rt: &rt,
                    brush: &brush,
                    soft_brush: &soft_brush,
                    stroke: &self.round_stroke,
                    scale: size_px as f32 / 24.0,
                };
                draw_sf_icon(&ctx, kind);

                rt.EndDraw(None, None).ok()?;

                let stride = size_px.checked_mul(4)?;
                let mut pixels_bgra = vec![0u8; (stride as usize) * (size_px as usize)];
                wic_bmp
                    .CopyPixels(std::ptr::null(), stride, &mut pixels_bgra)
                    .ok()?;

                Some(SfIconBitmap {
                    tex_id,
                    width: size_px,
                    height: size_px,
                    pixels_bgra,
                })
            }
        }
    }

    struct DrawCtx<'a> {
        factory: &'a ID2D1Factory,
        rt: &'a ID2D1RenderTarget,
        brush: &'a ID2D1SolidColorBrush,
        soft_brush: &'a ID2D1SolidColorBrush,
        stroke: &'a ID2D1StrokeStyle,
        scale: f32,
    }

    impl<'a> DrawCtx<'a> {
        #[inline]
        fn pt(&self, x: f32, y: f32) -> D2D_POINT_2F {
            D2D_POINT_2F {
                x: x * self.scale,
                y: y * self.scale,
            }
        }

        #[inline]
        fn sw(&self, width_24: f32) -> f32 {
            (width_24 * self.scale).max(1.0)
        }

        #[inline]
        fn rrect(&self, l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
            D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: l * self.scale,
                    top: t * self.scale,
                    right: r * self.scale,
                    bottom: b * self.scale,
                },
                radiusX: rad * self.scale,
                radiusY: rad * self.scale,
            }
        }

        #[inline]
        fn circle(&self, cx: f32, cy: f32, r: f32) -> D2D1_ELLIPSE {
            D2D1_ELLIPSE {
                point: self.pt(cx, cy),
                radiusX: r * self.scale,
                radiusY: r * self.scale,
            }
        }

        unsafe fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
            self.rt
                .DrawLine(self.pt(x0, y0), self.pt(x1, y1), self.brush, self.sw(w), self.stroke);
        }

        unsafe fn fill_polygon(&self, pts: &[(f32, f32)], use_soft: bool) {
            if pts.len() < 3 {
                return;
            }
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else {
                return;
            };
            sink.BeginFigure(self.pt(pts[0].0, pts[0].1), D2D1_FIGURE_BEGIN_FILLED);
            for &(x, y) in &pts[1..] {
                sink.AddLine(self.pt(x, y));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            let b = if use_soft { self.soft_brush } else { self.brush };
            self.rt.FillGeometry(&geo, b, None);
        }

        unsafe fn stroke_polyline(&self, pts: &[(f32, f32)], closed: bool, w: f32) {
            if pts.len() < 2 {
                return;
            }
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else {
                return;
            };
            sink.BeginFigure(self.pt(pts[0].0, pts[0].1), D2D1_FIGURE_BEGIN_HOLLOW);
            for &(x, y) in &pts[1..] {
                sink.AddLine(self.pt(x, y));
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            let _ = sink.Close();
            self.rt.DrawGeometry(&geo, self.brush, self.sw(w), self.stroke);
        }

        /// Draw a smooth multi-lobe Apple Weather cloud shifted by `(dx, dy)` and scaled by `s`.
        unsafe fn draw_cloud(&self, dx: f32, dy: f32, s: f32, filled: bool) {
            let tx = |x: f32| (x * s + dx) * self.scale;
            let ty = |y: f32| (y * s + dy) * self.scale;
            let tr = |r: f32| r * s * self.scale;

            if filled {
                // Softly overlapping circles + rounded base pill = classic SF Symbol cloud silhouette.
                let base = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: tx(4.2),
                        top: ty(11.4),
                        right: tx(19.8),
                        bottom: ty(17.4),
                    },
                    radiusX: tr(3.0),
                    radiusY: tr(3.0),
                };
                self.rt.FillRoundedRectangle(&base, self.brush);
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: tx(8.6),
                            y: ty(11.6),
                        },
                        radiusX: tr(3.4),
                        radiusY: tr(3.4),
                    },
                    self.brush,
                );
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: tx(13.6),
                            y: ty(9.8),
                        },
                        radiusX: tr(4.2),
                        radiusY: tr(4.2),
                    },
                    self.brush,
                );
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: tx(17.2),
                            y: ty(13.0),
                        },
                        radiusX: tr(2.8),
                        radiusY: tr(2.8),
                    },
                    self.brush,
                );
            } else {
                let base = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: tx(4.4),
                        top: ty(11.2),
                        right: tx(19.6),
                        bottom: ty(17.2),
                    },
                    radiusX: tr(3.0),
                    radiusY: tr(3.0),
                };
                self.rt
                    .DrawRoundedRectangle(&base, self.brush, self.sw(1.8), self.stroke);
            }
        }

        unsafe fn draw_sparkle(&self, cx: f32, cy: f32, r_outer: f32, r_inner: f32) {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else {
                return;
            };
            let quad_to_cubic = |p0: (f32, f32), q: (f32, f32), p2: (f32, f32)| D2D1_BEZIER_SEGMENT {
                point1: self.pt(p0.0 + (2.0 / 3.0) * (q.0 - p0.0), p0.1 + (2.0 / 3.0) * (q.1 - p0.1)),
                point2: self.pt(p2.0 + (2.0 / 3.0) * (q.0 - p2.0), p2.1 + (2.0 / 3.0) * (q.1 - p2.1)),
                point3: self.pt(p2.0, p2.1),
            };
            let top = (cx, cy - r_outer);
            let right = (cx + r_outer, cy);
            let bottom = (cx, cy + r_outer);
            let left = (cx - r_outer, cy);

            sink.BeginFigure(self.pt(top.0, top.1), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&quad_to_cubic(top, (cx + r_inner, cy - r_inner), right));
            sink.AddBezier(&quad_to_cubic(right, (cx + r_inner, cy + r_inner), bottom));
            sink.AddBezier(&quad_to_cubic(bottom, (cx - r_inner, cy + r_inner), left));
            sink.AddBezier(&quad_to_cubic(left, (cx - r_inner, cy - r_inner), top));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.rt.FillGeometry(&geo, self.brush, None);
        }

        unsafe fn draw_arc(&self, cx: f32, cy: f32, r: f32, start_deg: f32, end_deg: f32, w: f32) {
            let total_rad = (end_deg - start_deg).to_radians();
            if total_rad.abs() < 1e-4 {
                return;
            }
            let segs = (total_rad.abs() / (PI * 0.5)).ceil().max(1.0) as usize;
            let step = total_rad / segs as f32;
            let k = (4.0 / 3.0) * (step * 0.25).tan();

            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else {
                return;
            };

            let mut a0 = start_deg.to_radians();
            sink.BeginFigure(
                self.pt(cx + r * a0.cos(), cy + r * a0.sin()),
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            for _ in 0..segs {
                let a1 = a0 + step;
                let (c0, s0) = (a0.cos(), a0.sin());
                let (c1, s1) = (a1.cos(), a1.sin());
                let p1 = (cx + r * (c0 - k * s0), cy + r * (s0 + k * c0));
                let p2 = (cx + r * (c1 + k * s1), cy + r * (s1 - k * c1));
                let p3 = (cx + r * c1, cy + r * s1);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: self.pt(p1.0, p1.1),
                    point2: self.pt(p2.0, p2.1),
                    point3: self.pt(p3.0, p3.1),
                });
                a0 = a1;
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.rt.DrawGeometry(&geo, self.brush, self.sw(w), self.stroke);
        }
    }

    unsafe fn draw_sf_icon(c: &DrawCtx<'_>, kind: SfIconKind) {
        match kind {
            SfIconKind::Launchpad => {
                // Refined 3x3 Apple rounded-squircle app grid.
                let cell = 4.0f32;
                let gap = 2.1f32;
                let start = 3.9f32;
                for row in 0..3 {
                    for col in 0..3 {
                        let x = start + col as f32 * (cell + gap);
                        let y = start + row as f32 * (cell + gap);
                        let rr = c.rrect(x, y, x + cell, y + cell, 1.15);
                        c.rt.FillRoundedRectangle(&rr, c.brush);
                    }
                }
            }
            SfIconKind::Spotlight => {
                // Clean Apple Spotlight magnifying glass.
                c.rt.DrawEllipse(&c.circle(10.6, 10.6, 6.2), c.brush, c.sw(2.05), c.stroke);
                c.line(15.2, 15.2, 19.8, 19.8, 2.25);
            }
            SfIconKind::Search => {
                // Lighter-weight magnifying glass for inline search fields.
                c.rt.DrawEllipse(&c.circle(10.8, 10.8, 5.8), c.brush, c.sw(1.75), c.stroke);
                c.line(15.1, 15.1, 19.4, 19.4, 1.9);
            }
            SfIconKind::ControlCenter => {
                // Two stacked macOS Control Center toggle-switch pills.
                let top = c.rrect(3.5, 4.6, 20.5, 10.6, 3.0);
                let bot = c.rrect(3.5, 13.4, 20.5, 19.4, 3.0);
                c.rt.DrawRoundedRectangle(&top, c.brush, c.sw(1.65), c.stroke);
                c.rt.FillEllipse(&c.circle(8.1, 7.6, 2.05), c.brush);

                c.rt.FillRoundedRectangle(&bot, c.soft_brush);
                c.rt.DrawRoundedRectangle(&bot, c.brush, c.sw(1.65), c.stroke);
                c.rt.FillEllipse(&c.circle(15.9, 16.4, 2.05), c.brush);
            }
            SfIconKind::Clock => {
                c.rt.DrawEllipse(&c.circle(12.0, 12.0, 8.4), c.brush, c.sw(1.85), c.stroke);
                c.line(12.0, 12.0, 12.0, 7.4, 1.85);
                c.line(12.0, 12.0, 15.6, 13.8, 1.85);
                c.rt.FillEllipse(&c.circle(12.0, 12.0, 1.0), c.brush);
            }
            SfIconKind::Calendar => {
                let body = c.rrect(3.6, 5.2, 20.4, 20.2, 2.6);
                c.rt.DrawRoundedRectangle(&body, c.brush, c.sw(1.75), c.stroke);
                c.line(3.8, 9.6, 20.2, 9.6, 1.6);
                c.line(8.2, 3.3, 8.2, 6.4, 1.85);
                c.line(15.8, 3.3, 15.8, 6.4, 1.85);
                // Crisp date indicator dots
                for &(dx, dy) in &[(8.4, 13.4), (12.0, 13.4), (15.6, 13.4), (8.4, 16.8), (12.0, 16.8)] {
                    c.rt.FillEllipse(&c.circle(dx, dy, 1.05), c.brush);
                }
            }
            SfIconKind::WeatherSun => {
                c.rt.FillEllipse(&c.circle(12.0, 12.0, 4.4), c.brush);
                for i in 0..8 {
                    let a = (i as f32) * (PI / 4.0);
                    let x0 = 12.0 + 6.8 * a.cos();
                    let y0 = 12.0 + 6.8 * a.sin();
                    let x1 = 12.0 + 9.2 * a.cos();
                    let y1 = 12.0 + 9.2 * a.sin();
                    c.line(x0, y0, x1, y1, 1.85);
                }
            }
            SfIconKind::WeatherCloud => {
                c.draw_cloud(0.0, 1.0, 1.0, true);
            }
            SfIconKind::WeatherPartlyCloudy => {
                // Sun peeking upper-left behind a soft cloud.
                c.rt.FillEllipse(&c.circle(8.4, 8.6, 3.3), c.soft_brush);
                c.rt.DrawEllipse(&c.circle(8.4, 8.6, 3.3), c.brush, c.sw(1.3), c.stroke);
                for &deg in &[-135.0f32, -90.0, -45.0, 180.0] {
                    let a = deg.to_radians();
                    c.line(
                        8.4 + 4.9 * a.cos(),
                        8.6 + 4.9 * a.sin(),
                        8.4 + 6.3 * a.cos(),
                        8.6 + 6.3 * a.sin(),
                        1.45,
                    );
                }
                c.draw_cloud(2.2, 2.2, 0.88, true);
            }
            SfIconKind::WeatherRain => {
                c.draw_cloud(0.0, -1.6, 0.94, true);
                c.line(8.2, 16.8, 7.0, 20.4, 1.75);
                c.line(12.4, 16.8, 11.2, 20.4, 1.75);
                c.line(16.6, 16.8, 15.4, 20.4, 1.75);
            }
            SfIconKind::WeatherStorm => {
                c.draw_cloud(0.0, -1.8, 0.92, true);
                c.stroke_polyline(&[(13.2, 15.2), (10.2, 18.4), (13.4, 18.4), (10.8, 21.6)], false, 1.85);
            }
            SfIconKind::WeatherSnow => {
                c.draw_cloud(0.0, -1.6, 0.94, true);
                for &(sx, sy) in &[(8.0, 18.6), (12.0, 19.6), (16.0, 18.6)] {
                    c.rt.FillEllipse(&c.circle(sx, sy, 1.35), c.brush);
                }
            }
            SfIconKind::WeatherFog => {
                c.draw_cloud(0.0, -2.2, 0.88, true);
                c.line(5.2, 16.6, 18.8, 16.6, 1.75);
                c.line(7.0, 19.8, 17.0, 19.8, 1.75);
            }
            SfIconKind::FileShelf => {
                // Clean Apple layered folder / tray icon.
                let back = c.rrect(4.2, 5.2, 12.2, 9.6, 1.6);
                c.rt.FillRoundedRectangle(&back, c.soft_brush);
                let body = c.rrect(3.4, 7.2, 20.6, 19.2, 2.6);
                c.rt.FillRoundedRectangle(&body, c.soft_brush);
                c.rt.DrawRoundedRectangle(&body, c.brush, c.sw(1.8), c.stroke);
                c.line(7.4, 13.4, 16.6, 13.4, 1.75);
            }
            SfIconKind::AskNeux => {
                // Apple Intelligence 4-point sparkle + secondary micro-sparkle.
                c.draw_sparkle(10.8, 12.6, 7.8, 1.85);
                c.draw_sparkle(18.2, 6.2, 3.2, 0.85);
            }
            SfIconKind::Workspaces => {
                // Clean 2x2 multi-desktop grid.
                let w = 7.2f32;
                let h = 6.2f32;
                for &(x, y) in &[(3.8, 4.6), (13.0, 4.6), (3.8, 13.2), (13.0, 13.2)] {
                    let rr = c.rrect(x, y, x + w, y + h, 1.7);
                    c.rt.DrawRoundedRectangle(&rr, c.brush, c.sw(1.75), c.stroke);
                }
            }
            SfIconKind::MediaPlay => {
                c.fill_polygon(&[(7.6, 5.4), (19.0, 12.0), (7.6, 18.6)], false);
                c.stroke_polyline(&[(7.6, 5.4), (19.0, 12.0), (7.6, 18.6)], true, 1.6);
            }
            SfIconKind::MediaPause => {
                let l = c.rrect(6.2, 5.2, 10.4, 18.8, 1.5);
                let r = c.rrect(13.6, 5.2, 17.8, 18.8, 1.5);
                c.rt.FillRoundedRectangle(&l, c.brush);
                c.rt.FillRoundedRectangle(&r, c.brush);
            }
            SfIconKind::MediaMusic => {
                // Beamed eighth notes (Apple Music glyph).
                c.rt.FillEllipse(&c.circle(7.6, 17.6, 2.5), c.brush);
                c.rt.FillEllipse(&c.circle(16.6, 15.8, 2.5), c.brush);
                c.line(9.9, 17.2, 9.9, 6.6, 1.9);
                c.line(18.9, 15.4, 18.9, 4.8, 1.9);
                c.line(9.9, 6.6, 18.9, 4.8, 2.6);
            }
            SfIconKind::VolumeHigh => {
                c.fill_polygon(
                    &[(3.6, 9.4), (7.4, 9.4), (12.2, 5.4), (12.2, 18.6), (7.4, 14.6), (3.6, 14.6)],
                    false,
                );
                c.draw_arc(12.6, 12.0, 3.8, -42.0, 42.0, 1.75);
                c.draw_arc(12.6, 12.0, 6.8, -48.0, 48.0, 1.75);
            }
            SfIconKind::VolumeMuted => {
                c.fill_polygon(
                    &[(3.6, 9.4), (7.4, 9.4), (12.2, 5.4), (12.2, 18.6), (7.4, 14.6), (3.6, 14.6)],
                    false,
                );
                c.line(15.2, 9.2, 20.2, 14.8, 1.9);
                c.line(20.2, 9.2, 15.2, 14.8, 1.9);
            }
            SfIconKind::Wifi => {
                c.rt.FillEllipse(&c.circle(12.0, 18.4, 1.55), c.brush);
                c.draw_arc(12.0, 18.4, 4.6, -135.0, -45.0, 1.85);
                c.draw_arc(12.0, 18.4, 8.2, -135.0, -45.0, 1.85);
                c.draw_arc(12.0, 18.4, 11.8, -132.0, -48.0, 1.85);
            }
            SfIconKind::Bluetooth => {
                c.stroke_polyline(
                    &[
                        (7.4, 7.6),
                        (16.6, 16.0),
                        (11.8, 20.2),
                        (11.8, 3.8),
                        (16.6, 8.0),
                        (7.4, 16.4),
                    ],
                    false,
                    1.85,
                );
            }
            SfIconKind::Brightness => {
                c.rt.DrawEllipse(&c.circle(12.0, 12.0, 4.0), c.brush, c.sw(1.85), c.stroke);
                for i in 0..8 {
                    let a = (i as f32) * (PI / 4.0);
                    c.line(
                        12.0 + 6.6 * a.cos(),
                        12.0 + 6.6 * a.sin(),
                        12.0 + 8.9 * a.cos(),
                        12.0 + 8.9 * a.sin(),
                        1.85,
                    );
                }
            }
            SfIconKind::Bell => {
                c.draw_arc(12.0, 10.6, 5.2, -180.0, 0.0, 1.85);
                c.stroke_polyline(
                    &[(6.8, 10.6), (6.0, 15.6), (4.6, 17.2), (19.4, 17.2), (18.0, 15.6), (17.2, 10.6)],
                    false,
                    1.85,
                );
                c.draw_arc(12.0, 17.6, 2.2, 15.0, 165.0, 1.85);
                c.line(12.0, 3.6, 12.0, 5.2, 1.85);
            }
            SfIconKind::Settings => {
                c.rt.DrawEllipse(&c.circle(12.0, 12.0, 5.6), c.brush, c.sw(2.0), c.stroke);
                c.rt.DrawEllipse(&c.circle(12.0, 12.0, 2.3), c.brush, c.sw(1.6), c.stroke);
                for i in 0..8 {
                    let a = (i as f32) * (PI / 4.0);
                    c.line(
                        12.0 + 6.4 * a.cos(),
                        12.0 + 6.4 * a.sin(),
                        12.0 + 8.8 * a.cos(),
                        12.0 + 8.8 * a.sin(),
                        2.3,
                    );
                }
            }
            SfIconKind::CloseX => {
                c.line(6.4, 6.4, 17.6, 17.6, 2.15);
                c.line(17.6, 6.4, 6.4, 17.6, 2.15);
            }
            SfIconKind::MediaPrev => {
                // Crisp vertical bar + left-pointing filled triangle (SF backward.end.fill).
                let bar = c.rrect(5.4, 5.8, 7.6, 18.2, 1.0);
                c.rt.FillRoundedRectangle(&bar, c.brush);
                c.fill_polygon(&[(18.4, 6.0), (9.2, 12.0), (18.4, 18.0)], false);
                c.stroke_polyline(&[(18.4, 6.0), (9.2, 12.0), (18.4, 18.0)], true, 1.2);
            }
            SfIconKind::MediaNext => {
                // Crisp right-pointing filled triangle + vertical bar (SF forward.end.fill).
                c.fill_polygon(&[(5.6, 6.0), (14.8, 12.0), (5.6, 18.0)], false);
                c.stroke_polyline(&[(5.6, 6.0), (14.8, 12.0), (5.6, 18.0)], true, 1.2);
                let bar = c.rrect(16.4, 5.8, 18.6, 18.2, 1.0);
                c.rt.FillRoundedRectangle(&bar, c.brush);
            }
            SfIconKind::PopOut => {
                // Crisp rounded open square with top-right diagonal detach arrow (SF arrow.up.right.square).
                c.stroke_polyline(
                    &[
                        (12.2, 5.4),
                        (6.2, 5.4),
                        (5.0, 6.6),
                        (5.0, 17.8),
                        (6.2, 19.0),
                        (17.4, 19.0),
                        (18.6, 17.8),
                        (18.6, 11.8),
                    ],
                    false,
                    1.85,
                );
                c.line(11.4, 12.6, 19.0, 5.0, 1.9);
                c.stroke_polyline(&[(13.8, 5.0), (19.0, 5.0), (19.0, 10.2)], false, 1.9);
            }
            SfIconKind::PowerLock => {
                // Padlock body + shackle arch
                c.rt.DrawRoundedRectangle(
                    &c.rrect(6.0, 10.5, 18.0, 20.0, 2.4),
                    c.brush,
                    c.sw(1.9),
                    Some(c.stroke),
                );
                c.stroke_polyline(
                    &[(8.5, 10.5), (8.5, 7.2), (10.0, 5.0), (14.0, 5.0), (15.5, 7.2), (15.5, 10.5)],
                    false,
                    1.9,
                );
                c.rt.FillEllipse(&c.circle(12.0, 15.2, 1.35), c.brush);
            }
            SfIconKind::PowerSleep => {
                // Crescent moon (SF moon.fill-inspired clean outline)
                c.stroke_polyline(
                    &[
                        (14.5, 4.5),
                        (10.0, 5.5),
                        (6.8, 8.8),
                        (6.2, 13.5),
                        (8.5, 17.6),
                        (13.0, 19.4),
                        (17.8, 18.2),
                        (19.5, 15.8),
                        (15.2, 15.6),
                        (12.2, 13.2),
                        (11.6, 9.2),
                        (14.5, 4.5),
                    ],
                    true,
                    1.85,
                );
            }
            SfIconKind::PowerRestart => {
                // Circular refresh arrow
                c.stroke_polyline(
                    &[
                        (18.5, 10.0),
                        (16.8, 6.4),
                        (12.6, 4.8),
                        (8.0, 6.2),
                        (5.4, 10.0),
                        (5.8, 14.8),
                        (8.8, 18.2),
                        (13.6, 19.0),
                        (17.6, 16.8),
                    ],
                    false,
                    1.9,
                );
                c.stroke_polyline(&[(15.2, 10.2), (18.8, 10.4), (19.0, 6.8)], false, 1.9);
            }
            SfIconKind::PowerShutdown => {
                // Classic power ring + top stem
                c.line(12.0, 4.2, 12.0, 11.4, 2.0);
                c.stroke_polyline(
                    &[
                        (8.0, 6.6),
                        (5.6, 9.8),
                        (5.4, 14.0),
                        (7.6, 17.6),
                        (12.0, 19.2),
                        (16.4, 17.6),
                        (18.6, 14.0),
                        (18.4, 9.8),
                        (16.0, 6.6),
                    ],
                    false,
                    1.95,
                );
            }
            SfIconKind::Headphones => {
                // Over-ear headband arch + left & right earcups
                c.stroke_polyline(
                    &[
                        (5.2, 14.5),
                        (5.2, 10.5),
                        (7.5, 6.6),
                        (12.0, 5.2),
                        (16.5, 6.6),
                        (18.8, 10.5),
                        (18.8, 14.5),
                    ],
                    false,
                    1.9,
                );
                c.rt.FillRoundedRectangle(&c.rrect(4.2, 13.0, 8.2, 19.2, 1.8), c.brush);
                c.rt.FillRoundedRectangle(&c.rrect(15.8, 13.0, 19.8, 19.2, 1.8), c.brush);
            }
            SfIconKind::Monitor => {
                // Clean desktop display frame + stand
                c.rt.DrawRoundedRectangle(
                    &c.rrect(3.8, 4.8, 20.2, 15.8, 2.0),
                    c.brush,
                    c.sw(1.85),
                    Some(c.stroke),
                );
                c.line(12.0, 15.8, 12.0, 19.2, 1.85);
                c.line(8.2, 19.2, 15.8, 19.2, 1.9);
            }
            SfIconKind::PrayerMoon => {
                // Crescent + tiny star for Fajr / Isha
                c.stroke_polyline(
                    &[
                        (13.5, 5.0),
                        (9.2, 6.2),
                        (6.4, 9.8),
                        (6.6, 14.4),
                        (9.4, 18.0),
                        (14.0, 19.0),
                        (17.8, 17.2),
                        (13.6, 16.0),
                        (11.4, 12.8),
                        (11.6, 8.8),
                        (13.5, 5.0),
                    ],
                    true,
                    1.8,
                );
                c.rt.FillEllipse(&c.circle(17.8, 7.2, 1.3), c.brush);
            }
            SfIconKind::PrayerSunrise => {
                // Horizon line + rising half-sun + 3 rays for Sunrise / Maghrib
                c.line(3.8, 17.2, 20.2, 17.2, 1.85);
                c.stroke_polyline(
                    &[(7.4, 17.0), (8.6, 13.4), (12.0, 11.8), (15.4, 13.4), (16.6, 17.0)],
                    false,
                    1.85,
                );
                c.line(12.0, 6.2, 12.0, 9.0, 1.8);
                c.line(6.4, 8.6, 8.4, 10.6, 1.8);
                c.line(17.6, 8.6, 15.6, 10.6, 1.8);
            }
            SfIconKind::Airplane => {
                // Sleek SF-Symbol airplane silhouette (fuselage + swept wings + tail)
                c.line(12.0, 3.8, 12.0, 20.2, 2.0);
                c.stroke_polyline(&[(4.2, 13.4), (12.0, 8.4), (19.8, 13.4)], false, 2.0);
                c.stroke_polyline(&[(8.8, 19.4), (12.0, 17.2), (15.2, 19.4)], false, 1.85);
            }
            SfIconKind::Hotspot => {
                // Personal Hotspot: interlocking dual-ring broadcast glyph
                c.rt.DrawEllipse(&c.circle(9.2, 12.0, 4.4), c.brush, 1.8 * c.scale, None);
                c.rt.DrawEllipse(&c.circle(14.8, 12.0, 4.4), c.brush, 1.8 * c.scale, None);
            }
            SfIconKind::Mic => {
                // SF-Symbol microphone capsule + cradle arc + stand
                c.rt.FillRoundedRectangle(&c.rrect(9.2, 3.8, 14.8, 13.0, 2.8), c.brush);
                c.draw_arc(12.0, 11.4, 5.2, 0.0, 180.0, 1.85);
                c.line(12.0, 16.6, 12.0, 20.0, 1.85);
                c.line(8.8, 20.0, 15.2, 20.0, 1.85);
            }
            SfIconKind::MicMuted => {
                // SF-Symbol muted microphone with diagonal slash
                c.rt.FillRoundedRectangle(&c.rrect(9.2, 3.8, 14.8, 13.0, 2.8), c.brush);
                c.draw_arc(12.0, 11.4, 5.2, 0.0, 180.0, 1.85);
                c.line(12.0, 16.6, 12.0, 20.0, 1.85);
                c.line(8.8, 20.0, 15.2, 20.0, 1.85);
                c.line(4.6, 4.6, 19.4, 19.4, 2.0);
            }
            SfIconKind::PowerPlan => {
                // Crisp lightning bolt for Power Plan selector
                c.fill_polygon(
                    &[
                        (13.6, 3.4),
                        (6.4, 13.0),
                        (11.6, 13.0),
                        (10.4, 20.6),
                        (17.6, 11.0),
                        (12.4, 11.0),
                    ],
                    false,
                );
            }
            SfIconKind::Folder => {
                // macOS folder silhouette with top-left tab
                c.rt.DrawRoundedRectangle(
                    &c.rrect(3.6, 7.6, 20.4, 18.8, 2.2),
                    c.brush,
                    c.sw(1.85),
                    Some(c.stroke),
                );
                c.stroke_polyline(
                    &[(3.8, 8.8), (3.8, 5.8), (9.6, 5.8), (11.6, 7.6)],
                    false,
                    1.85,
                );
            }
            SfIconKind::WifiLow => {
                // 1-bar Wi-Fi signal strength
                c.rt.FillEllipse(&c.circle(12.0, 18.4, 1.55), c.brush);
                c.draw_arc(12.0, 18.4, 4.6, -135.0, -45.0, 1.85);
            }
            SfIconKind::ChevronUp => {
                c.stroke_polyline(&[(5.6, 15.2), (12.0, 8.8), (18.4, 15.2)], false, 2.3);
            }
            SfIconKind::NeuxMark => {
                // The app icon in one color: the island with the N-shaped wave inside.
                let island = c.rrect(1.6, 5.4, 22.4, 18.6, 6.6);
                c.rt.DrawRoundedRectangle(&island, c.brush, c.sw(1.8), c.stroke);
                c.stroke_polyline(&[(6.6, 14.6), (9.6, 9.6), (14.2, 14.4), (17.4, 9.4)], false, 1.9);
            }
            SfIconKind::WifiMedium => {
                // 2-bar Wi-Fi signal strength
                c.rt.FillEllipse(&c.circle(12.0, 18.4, 1.55), c.brush);
                c.draw_arc(12.0, 18.4, 4.6, -135.0, -45.0, 1.85);
                c.draw_arc(12.0, 18.4, 8.2, -135.0, -45.0, 1.85);
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub struct SfIconBackend;

    impl SfIconBackend {
        pub fn new() -> Result<Self, String> {
            Ok(Self)
        }

        pub fn rasterize(
            &self,
            tex_id: u64,
            _kind: SfIconKind,
            size_px: u32,
            color_rgba: [u8; 4],
        ) -> Option<SfIconBitmap> {
            let mut pixels_bgra = vec![0u8; (size_px as usize) * (size_px as usize) * 4];
            let a = color_rgba[3];
            let af = a as f32 / 255.0;
            let b = (color_rgba[2] as f32 * af).round() as u8;
            let g = (color_rgba[1] as f32 * af).round() as u8;
            let r = (color_rgba[0] as f32 * af).round() as u8;
            for px in pixels_bgra.chunks_exact_mut(4) {
                px[0] = b;
                px[1] = g;
                px[2] = r;
                px[3] = a;
            }
            Some(SfIconBitmap {
                tex_id,
                width: size_px,
                height: size_px,
                pixels_bgra,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sf_icon_kind_rasterizes_non_empty_premultiplied_bgra() {
        let mut r = SfIconRasterizer::new().expect("SfIconRasterizer init");
        let white = [255, 255, 255, 255];

        for &kind in ALL_SF_ICONS {
            let bmp = r
                .rasterize(kind, 48, white)
                .unwrap_or_else(|| panic!("failed to rasterize {kind:?}"));
            assert_eq!(bmp.width, 48);
            assert_eq!(bmp.height, 48);
            assert_eq!(bmp.pixels_bgra.len(), 48 * 48 * 4);
            let lit = bmp
                .pixels_bgra
                .chunks_exact(4)
                .filter(|px| px[3] > 0)
                .count();
            assert!(lit > 16, "icon {kind:?} rendered too few alpha pixels: {lit}");
            // Verify premultiplied invariant: B, G, R <= A for every pixel.
            for px in bmp.pixels_bgra.chunks_exact(4) {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            }
        }
        assert_eq!(r.cache_len(), ALL_SF_ICONS.len());
    }

    #[test]
    fn sf_icon_cache_reuses_arc_and_differentiates_color_and_size() {
        let mut r = SfIconRasterizer::new().expect("SfIconRasterizer init");
        let a1 = r
            .rasterize(SfIconKind::Spotlight, 32, [255, 255, 255, 255])
            .expect("first");
        let a2 = r
            .rasterize(SfIconKind::Spotlight, 32, [255, 255, 255, 255])
            .expect("cached");
        assert!(Arc::ptr_eq(&a1, &a2));

        let b = r
            .rasterize(SfIconKind::Spotlight, 48, [255, 255, 255, 255])
            .expect("larger");
        let c = r
            .rasterize(SfIconKind::Spotlight, 32, [90, 200, 250, 255])
            .expect("accent");
        assert_ne!(a1.tex_id, b.tex_id);
        assert_ne!(a1.tex_id, c.tex_id);
    }
}
