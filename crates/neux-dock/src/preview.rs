//! DWM live thumbnail hover flyout for Neux Dock.
//!
//! Computes anchored flyout geometry for any of the four screen edges (`DockEdge`),
//! applies hover hysteresis so moving between a dock icon and its preview card never
//! flickers, and on Windows registers live Desktop Window Manager thumbnails via
//! `DwmRegisterThumbnail` / `DwmUpdateThumbnailProperties`.

use std::time::{Duration, Instant};

use crate::DockEdge;

/// Logical pixel rectangle used for flyout placement and hit-testing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PreviewRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PreviewRect {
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
}

/// Metadata for a single top-level window shown inside a hover preview flyout.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub minimized: bool,
    /// Width / height aspect ratio of the source window (clamped to `0.4..=3.0`).
    pub aspect_ratio: f32,
}

/// Computed layout for one window preview card inside the flyout.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewCardLayout {
    pub hwnd: isize,
    pub title: String,
    pub card_rect: PreviewRect,
    pub title_rect: PreviewRect,
    pub thumb_rect: PreviewRect,
    pub close_rect: PreviewRect,
    pub minimized: bool,
}

/// Complete layout for a multi-window hover preview flyout.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PreviewFlyoutLayout {
    pub flyout_rect: PreviewRect,
    /// App icon, app name and window count.
    pub header_rect: PreviewRect,
    pub cards: Vec<PreviewCardLayout>,
}

/// Hit-test target inside a hover preview flyout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewHit {
    Card(usize),
    Close(usize),
}

const DEFAULT_OPEN_DELAY_MS: u64 = 220;
const DEFAULT_CLOSE_DELAY_MS: u64 = 260;

/// Hover hysteresis controller that prevents preview flicker when moving from a
/// dock icon onto its flyout, while enabling instant switching between icons once open.
#[derive(Debug, Clone)]
pub struct HoverHysteresis {
    open_delay: Duration,
    close_delay: Duration,
    active_id: Option<String>,
    pending_id: Option<String>,
    pending_since: Option<Instant>,
    leave_since: Option<Instant>,
}

impl Default for HoverHysteresis {
    fn default() -> Self {
        Self::new(DEFAULT_OPEN_DELAY_MS, DEFAULT_CLOSE_DELAY_MS)
    }
}

impl HoverHysteresis {
    pub fn new(open_delay_ms: u64, close_delay_ms: u64) -> Self {
        Self {
            open_delay: Duration::from_millis(open_delay_ms),
            close_delay: Duration::from_millis(close_delay_ms),
            active_id: None,
            pending_id: None,
            pending_since: None,
            leave_since: None,
        }
    }

    /// Record pointer hover over a dock app icon.
    pub fn on_hover_icon(&mut self, app_id: impl Into<String>, now: Instant) {
        let app_id = app_id.into();
        self.leave_since = None;
        if self.active_id.as_deref() == Some(app_id.as_str()) {
            self.pending_id = None;
            self.pending_since = None;
            return;
        }
        // When a preview is already visible, switch immediately to the newly hovered app.
        if self.active_id.is_some() {
            self.active_id = Some(app_id);
            self.pending_id = None;
            self.pending_since = None;
            return;
        }
        if self.pending_id.as_deref() != Some(app_id.as_str()) {
            self.pending_id = Some(app_id);
            self.pending_since = Some(now);
        }
    }

    /// Record pointer hover inside the open flyout surface (cancels pending dismiss).
    pub fn on_hover_flyout(&mut self) {
        self.leave_since = None;
    }

    /// Record pointer leaving both dock icon and flyout surface.
    pub fn on_leave(&mut self, now: Instant) {
        self.pending_id = None;
        self.pending_since = None;
        if self.active_id.is_some() && self.leave_since.is_none() {
            self.leave_since = Some(now);
        }
    }

    /// Advance timers and return the currently active app id if the flyout should be shown.
    pub fn tick(&mut self, now: Instant) -> Option<&str> {
        if let (Some(pending), Some(since)) = (&self.pending_id, self.pending_since) {
            if now.saturating_duration_since(since) >= self.open_delay {
                self.active_id = Some(pending.clone());
                self.pending_id = None;
                self.pending_since = None;
            }
        }
        if let Some(left_at) = self.leave_since {
            if now.saturating_duration_since(left_at) >= self.close_delay {
                self.active_id = None;
                self.leave_since = None;
            }
        }
        self.active_id.as_deref()
    }

    pub fn is_visible(&self) -> bool {
        self.active_id.is_some()
    }

    pub fn reset(&mut self) {
        self.active_id = None;
        self.pending_id = None;
        self.pending_since = None;
        self.leave_since = None;
    }
}

/// Fit a source thumbnail of dimensions `(src_w, src_h)` into `container` while
/// preserving its aspect ratio and centering it cleanly.
pub fn fit_thumbnail_rect(container: PreviewRect, src_w: f32, src_h: f32) -> PreviewRect {
    if container.w <= 0.0 || container.h <= 0.0 || src_w <= 0.0 || src_h <= 0.0 {
        return container;
    }
    let aspect = (src_w / src_h).clamp(0.25, 4.0);
    let box_aspect = container.w / container.h;
    let (w, h) = if aspect > box_aspect {
        (container.w, container.w / aspect)
    } else {
        (container.h * aspect, container.h)
    };
    PreviewRect::new(
        container.x + (container.w - w) * 0.5,
        container.y + (container.h - h) * 0.5,
        w,
        h,
    )
}

/// Compute anchored flyout and per-card layout for `windows` relative to a dock icon `anchor`
/// within `monitor` bounds along `edge`.
pub fn compute_flyout_layout(
    anchor: PreviewRect,
    monitor: PreviewRect,
    edge: DockEdge,
    windows: &[PreviewWindowInfo],
) -> PreviewFlyoutLayout {
    if windows.is_empty() || monitor.w <= 0.0 || monitor.h <= 0.0 {
        return PreviewFlyoutLayout::default();
    }

    const OUTER_PAD: f32 = 10.0;
    const HEADER_H: f32 = 28.0;
    const CARD_GAP: f32 = 4.0;
    const CARD_PAD: f32 = 6.0;
    const TITLE_H: f32 = 26.0;
    const THUMB_H: f32 = 128.0;
    const MIN_THUMB_W: f32 = 120.0;
    const MAX_THUMB_W: f32 = 228.0;
    const CLOSE_SIZE: f32 = 20.0;
    const EDGE_MARGIN: f32 = 12.0;
    const DOCK_GAP: f32 = 10.0;

    let horizontal_strip = matches!(edge, DockEdge::Bottom | DockEdge::Top);
    let count = windows.len() as f32;
    let gaps = (count - 1.0) * CARD_GAP;

    // Thumbnails share one height and take the shape of their window, so nothing is letterboxed.
    let natural_w = windows.iter().map(|w| {
        let aspect = if w.aspect_ratio.is_finite() && w.aspect_ratio > 0.0 {
            w.aspect_ratio
        } else {
            16.0 / 9.0
        };
        (THUMB_H * aspect).clamp(MIN_THUMB_W, MAX_THUMB_W)
    });
    let widest = natural_w.clone().fold(MIN_THUMB_W, f32::max);
    // Shrink everything together once the row (or column) no longer fits.
    let k = if horizontal_strip {
        let room = monitor.w - EDGE_MARGIN * 2.0 - OUTER_PAD * 2.0 - gaps - count * CARD_PAD * 2.0;
        room / natural_w.clone().sum::<f32>()
    } else {
        let room = monitor.h
            - EDGE_MARGIN * 2.0
            - OUTER_PAD * 2.0
            - HEADER_H
            - gaps
            - count * (CARD_PAD + TITLE_H);
        room / (count * THUMB_H)
    }
    .clamp(0.25, 1.0);

    let thumb_h = THUMB_H * k;
    let card_h = CARD_PAD + thumb_h + TITLE_H;
    let card_w = |w: f32| w * k + CARD_PAD * 2.0;
    let (flyout_w, flyout_h) = if horizontal_strip {
        (
            OUTER_PAD * 2.0 + natural_w.clone().map(card_w).sum::<f32>() + gaps,
            OUTER_PAD * 2.0 + HEADER_H + card_h,
        )
    } else {
        (
            OUTER_PAD * 2.0 + card_w(widest),
            OUTER_PAD * 2.0 + HEADER_H + count * card_h + gaps,
        )
    };

    let anchor_cx = anchor.x + anchor.w * 0.5;
    let anchor_cy = anchor.y + anchor.h * 0.5;

    let min_x = monitor.x + EDGE_MARGIN;
    let max_x = (monitor.right() - EDGE_MARGIN - flyout_w).max(min_x);
    let min_y = monitor.y + EDGE_MARGIN;
    let max_y = (monitor.bottom() - EDGE_MARGIN - flyout_h).max(min_y);

    let (fx, fy) = match edge {
        DockEdge::Bottom => (
            (anchor_cx - flyout_w * 0.5).clamp(min_x, max_x),
            (anchor.y - DOCK_GAP - flyout_h).clamp(min_y, max_y),
        ),
        DockEdge::Top => (
            (anchor_cx - flyout_w * 0.5).clamp(min_x, max_x),
            (anchor.bottom() + DOCK_GAP).clamp(min_y, max_y),
        ),
        DockEdge::Left => (
            (anchor.right() + DOCK_GAP).clamp(min_x, max_x),
            (anchor_cy - flyout_h * 0.5).clamp(min_y, max_y),
        ),
        DockEdge::Right => (
            (anchor.x - DOCK_GAP - flyout_w).clamp(min_x, max_x),
            (anchor_cy - flyout_h * 0.5).clamp(min_y, max_y),
        ),
    };

    let flyout_rect = PreviewRect::new(fx, fy, flyout_w, flyout_h);
    let header_rect = PreviewRect::new(
        fx + OUTER_PAD + CARD_PAD,
        fy + OUTER_PAD - 2.0,
        flyout_w - (OUTER_PAD + CARD_PAD) * 2.0,
        HEADER_H - 2.0,
    );
    let mut cards = Vec::with_capacity(windows.len());
    let (mut cx, mut cy) = (fx + OUTER_PAD, fy + OUTER_PAD + HEADER_H);
    for (win, w) in windows.iter().zip(natural_w) {
        let w = card_w(if horizontal_strip { w } else { widest });
        let thumb_rect =
            PreviewRect::new(cx + CARD_PAD, cy + CARD_PAD, w - CARD_PAD * 2.0, thumb_h);
        cards.push(PreviewCardLayout {
            hwnd: win.hwnd,
            title: win.title.clone(),
            card_rect: PreviewRect::new(cx, cy, w, card_h),
            title_rect: PreviewRect::new(thumb_rect.x, thumb_rect.bottom(), thumb_rect.w, TITLE_H),
            thumb_rect,
            close_rect: PreviewRect::new(
                thumb_rect.x + 6.0,
                thumb_rect.y + 6.0,
                CLOSE_SIZE,
                CLOSE_SIZE,
            ),
            minimized: win.minimized,
        });
        if horizontal_strip {
            cx += w + CARD_GAP;
        } else {
            cy += card_h + CARD_GAP;
        }
    }

    PreviewFlyoutLayout { flyout_rect, header_rect, cards }
}

/// Hit-test a logical point inside the preview flyout. Close buttons take precedence over cards.
pub fn hit_test(layout: &PreviewFlyoutLayout, x: f32, y: f32) -> Option<PreviewHit> {
    if !layout.flyout_rect.contains(x, y) {
        return None;
    }
    for (idx, card) in layout.cards.iter().enumerate() {
        if card.close_rect.contains(x, y) {
            return Some(PreviewHit::Close(idx));
        }
        if card.card_rect.contains(x, y) {
            return Some(PreviewHit::Card(idx));
        }
    }
    None
}

/// Returns `true` if `pt` lies inside the triangle `(a, b, c)` (inclusive).
fn point_in_triangle(pt: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let sign = |p1: [f32; 2], p2: [f32; 2], p3: [f32; 2]| -> f32 {
        (p1[0] - p3[0]) * (p2[1] - p3[1]) - (p2[0] - p3[0]) * (p1[1] - p3[1])
    };
    let d1 = sign(pt, a, b);
    let d2 = sign(pt, b, c);
    let d3 = sign(pt, c, a);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

/// Returns `true` if `cursor` is inside the flyout, the bridge rect between `anchor` and
/// `flyout`, or the triangular aim funnel connecting the icon center to the flyout's near edge.
/// This guarantees moving the pointer up or diagonally from a dock icon into its preview card
/// never accidentally dismisses the flyout.
pub fn is_cursor_in_preview_corridor(
    cursor: [f32; 2],
    anchor: PreviewRect,
    flyout: PreviewRect,
    edge: DockEdge,
) -> bool {
    if flyout.w <= 0.0 || flyout.h <= 0.0 {
        return false;
    }
    let [cx, cy] = cursor;
    // Slight 6px forgiveness margin around the flyout card itself.
    let padded = PreviewRect::new(
        flyout.x - 6.0,
        flyout.y - 6.0,
        flyout.w + 12.0,
        flyout.h + 12.0,
    );
    if padded.contains(cx, cy) {
        return true;
    }

    let anchor_center = [anchor.x + anchor.w * 0.5, anchor.y + anchor.h * 0.5];
    match edge {
        DockEdge::Bottom => {
            // Bridge rect spanning icon width between flyout bottom and icon top
            let bridge = PreviewRect::new(
                anchor.x - 10.0,
                flyout.bottom() - 2.0,
                anchor.w + 20.0,
                (anchor.y - flyout.bottom() + 10.0).max(0.0),
            );
            if bridge.contains(cx, cy) {
                return true;
            }
            // Triangular aim funnel from icon center to flyout bottom-left & bottom-right
            let bl = [flyout.x - 8.0, flyout.bottom()];
            let br = [flyout.right() + 8.0, flyout.bottom()];
            point_in_triangle(cursor, anchor_center, bl, br)
        }
        DockEdge::Top => {
            let bridge = PreviewRect::new(
                anchor.x - 10.0,
                anchor.bottom() - 4.0,
                anchor.w + 20.0,
                (flyout.y - anchor.bottom() + 10.0).max(0.0),
            );
            if bridge.contains(cx, cy) {
                return true;
            }
            let tl = [flyout.x - 8.0, flyout.y];
            let tr = [flyout.right() + 8.0, flyout.y];
            point_in_triangle(cursor, anchor_center, tl, tr)
        }
        DockEdge::Left => {
            let bridge = PreviewRect::new(
                anchor.right() - 4.0,
                anchor.y - 10.0,
                (flyout.x - anchor.right() + 10.0).max(0.0),
                anchor.h + 20.0,
            );
            if bridge.contains(cx, cy) {
                return true;
            }
            let lt = [flyout.x, flyout.y - 8.0];
            let lb = [flyout.x, flyout.bottom() + 8.0];
            point_in_triangle(cursor, anchor_center, lt, lb)
        }
        DockEdge::Right => {
            let bridge = PreviewRect::new(
                flyout.right() - 2.0,
                anchor.y - 10.0,
                (anchor.x - flyout.right() + 10.0).max(0.0),
                anchor.h + 20.0,
            );
            if bridge.contains(cx, cy) {
                return true;
            }
            let rt = [flyout.right(), flyout.y - 8.0];
            let rb = [flyout.right(), flyout.bottom() + 8.0];
            point_in_triangle(cursor, anchor_center, rt, rb)
        }
    }
}

/// Bilinear/area downscale of a cropped top-down BGRA32 buffer into premultiplied opaque BGRA8.
/// Returns `None` if the cropped region is completely blank (all zero RGB).
fn downscale_crop_bgra_premul(
    src: &[u8],
    src_stride_px: usize,
    crop_x: usize,
    crop_y: usize,
    crop_w: usize,
    crop_h: usize,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if crop_w == 0 || crop_h == 0 || max_w == 0 || max_h == 0 {
        return None;
    }

    // Quick blank check across a 16x16 grid so we never show an empty black thumbnail.
    let step_x = (crop_w / 16).max(1);
    let step_y = (crop_h / 16).max(1);
    let mut has_non_black = false;
    'blank_scan: for sy in (0..crop_h).step_by(step_y) {
        let row_off = (crop_y + sy) * src_stride_px;
        for sx in (0..crop_w).step_by(step_x) {
            let idx = (row_off + crop_x + sx) * 4;
            if idx + 3 < src.len()
                && (src[idx] != 0 || src[idx + 1] != 0 || src[idx + 2] != 0)
            {
                has_non_black = true;
                break 'blank_scan;
            }
        }
    }
    if !has_non_black {
        return None;
    }

    let scale = (max_w as f32 / crop_w as f32)
        .min(max_h as f32 / crop_h as f32)
        .min(1.0);
    let dst_w = ((crop_w as f32 * scale).round() as u32).max(1).min(max_w);
    let dst_h = ((crop_h as f32 * scale).round() as u32).max(1).min(max_h);

    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let ratio_x = crop_w as f32 / dst_w as f32;
    let ratio_y = crop_h as f32 / dst_h as f32;

    for dy in 0..dst_h as usize {
        let y0 = ((dy as f32 * ratio_y).floor() as usize).min(crop_h - 1);
        let y1 = (((dy + 1) as f32 * ratio_y).ceil() as usize)
            .max(y0 + 1)
            .min(crop_h);
        for dx in 0..dst_w as usize {
            let x0 = ((dx as f32 * ratio_x).floor() as usize).min(crop_w - 1);
            let x1 = (((dx + 1) as f32 * ratio_x).ceil() as usize)
                .max(x0 + 1)
                .min(crop_w);

            // Box-average up to a 4x4 tap grid per output pixel for crisp anti-aliased downscaling.
            let sx_step = ((x1 - x0) / 4).max(1);
            let sy_step = ((y1 - y0) / 4).max(1);
            let mut sum_b = 0u32;
            let mut sum_g = 0u32;
            let mut sum_r = 0u32;
            let mut count = 0u32;

            let mut sy = y0;
            while sy < y1 {
                let row_off = (crop_y + sy) * src_stride_px;
                let mut sx = x0;
                while sx < x1 {
                    let idx = (row_off + crop_x + sx) * 4;
                    if idx + 2 < src.len() {
                        sum_b += src[idx] as u32;
                        sum_g += src[idx + 1] as u32;
                        sum_r += src[idx + 2] as u32;
                        count += 1;
                    }
                    sx += sx_step;
                }
                sy += sy_step;
            }

            let dst_idx = (dy * dst_w as usize + dx) * 4;
            if count > 0 {
                out[dst_idx] = (sum_b / count) as u8;
                out[dst_idx + 1] = (sum_g / count) as u8;
                out[dst_idx + 2] = (sum_r / count) as u8;
                out[dst_idx + 3] = 255;
            }
        }
    }

    Some((dst_w, dst_h, out))
}

/// One-shot copy of a desktop region (physical virtual-desktop pixels) shrunk to `1 / shrink`,
/// as opaque-ignored BGRA8. Shrinking doubles as a cheap wide blur for frosted backdrops.
///
/// GDI rather than Desktop Duplication: a process may duplicate an output only once, and the
/// Dock already does. Copied at full size and shrunk here, since `StretchBlt` with `HALFTONE`
/// takes nearly twice as long for the same picture.
#[cfg(windows)]
pub fn capture_screen_region_bgra(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    shrink: i32,
) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC,
        SelectObject, BitBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
    };

    if w <= 0 || h <= 0 || shrink <= 0 {
        return None;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(HWND::default());
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(screen);
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut out = None;
        if let Ok(bmp) = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            if !bits.is_null() && BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY).is_ok() {
                let _ = GdiFlush();
                let len = w as usize * h as usize * 4;
                let px = std::slice::from_raw_parts(bits as *const u8, len);
                out = Some(block_means(w as u32, h as u32, px, shrink as u32));
            }
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        out
    }
}

#[cfg(not(windows))]
pub fn capture_screen_region_bgra(
    _x: i32,
    _y: i32,
    _w: i32,
    _h: i32,
    _shrink: i32,
) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// One monitor's desktop as it looked when a popup opened, so the popup can frost whatever lies
/// behind it even after it resizes in place, without ever capturing itself.
// ponytail: a still image; motion behind an open popup does not show. The detached music player, which stays
// open, re-captures on a timer instead.
#[derive(Clone, PartialEq)]
pub struct DesktopBackdrop {
    shrink: i32,
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl DesktopBackdrop {
    /// `shrink` trades detail for memory: one kept pixel per `shrink` screen pixels each way.
    pub fn capture(bounds: crate::shell::ScreenRect, shrink: i32) -> Option<Self> {
        let (width, height, bgra) = capture_screen_region_bgra(
            bounds.left,
            bounds.top,
            bounds.width(),
            bounds.height(),
            shrink,
        )?;
        Some(Self {
            shrink,
            width,
            height,
            bgra,
        })
    }

    /// The part behind a window at `(x, y)` relative to the monitor, in physical pixels. Parts
    /// outside the monitor repeat its edge.
    pub fn crop(&self, x: i32, y: i32, w: u32, h: u32) -> (u32, u32, Vec<u8>) {
        let s = self.shrink;
        let (cw, ch) = ((w / s as u32).max(1), (h / s as u32).max(1));
        let (x0, y0) = (x.div_euclid(s), y.div_euclid(s));
        let (width, cols) = (self.width as i32, cw as i32);
        let before = (-x0).clamp(0, cols);
        let from = x0.clamp(0, width);
        let inside = (cols - before).min(width - from);
        let after = cols - before - inside;
        let mut out = Vec::with_capacity((cw * ch * 4) as usize);
        for row in 0..ch as i32 {
            let sy = (y0 + row).clamp(0, self.height as i32 - 1) as usize;
            let line = &self.bgra[sy * width as usize * 4..][..width as usize * 4];
            (0..before).for_each(|_| out.extend_from_slice(&line[..4]));
            out.extend_from_slice(&line[from as usize * 4..][..inside as usize * 4]);
            (0..after).for_each(|_| out.extend_from_slice(&line[line.len() - 4..]));
        }
        (cw, ch, out)
    }
}

/// Shrink a BGRA image to half its size each way. `w` is a multiple of 8 and `h` of 2.
///
/// Written out in SSE2, which every x86-64 has: release builds are optimized for size, where a plain
/// loop over a whole screen takes 20 ms.
#[cfg(target_arch = "x86_64")]
fn halve_bgra(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
    use core::arch::x86_64::*;
    assert!(w % 8 == 0 && h % 2 == 0);
    let line = w as usize * 4;
    let mut out = vec![0u8; line / 2 * (h as usize / 2)];
    if out.is_empty() {
        return out;
    }
    let lines = px[..line * h as usize].chunks_exact(line * 2);
    for (out, two) in out.chunks_exact_mut(line / 2).zip(lines) {
        let (upper, lower) = two.split_at(line);
        let blocks = upper.chunks_exact(32).zip(lower.chunks_exact(32));
        for (out, (a, b)) in out.chunks_exact_mut(16).zip(blocks) {
            // SAFETY: `a` and `b` are 32 bytes long and `out` is 16; none has to be aligned.
            unsafe {
                let row = |at: usize| {
                    _mm_castsi128_ps(_mm_avg_epu8(
                        _mm_loadu_si128(a.as_ptr().add(at).cast()),
                        _mm_loadu_si128(b.as_ptr().add(at).cast()),
                    ))
                };
                let (l, r) = (row(0), row(16));
                let even = _mm_castps_si128(_mm_shuffle_ps::<0b10_00_10_00>(l, r));
                let odd = _mm_castps_si128(_mm_shuffle_ps::<0b11_01_11_01>(l, r));
                _mm_storeu_si128(out.as_mut_ptr().cast(), _mm_avg_epu8(even, odd));
            }
        }
    }
    out
}

/// Shrink a BGRA image to the mean color of each `cell` x `cell` block. The blocks at the right and
/// bottom edges may be smaller.
fn block_means(w: u32, h: u32, px: &[u8], cell: u32) -> (u32, u32, Vec<u8>) {
    if cell == 1 {
        return (w, h, px[..w as usize * h as usize * 4].to_vec());
    }
    // ponytail: other sizes take the slow way below; 1366 pixels is the one common width that does.
    #[cfg(target_arch = "x86_64")]
    if cell % 2 == 0 && w % 8 == 0 && h % 2 == 0 {
        let half = halve_bgra(w, h, px);
        return if cell == 2 {
            (w / 2, h / 2, half)
        } else {
            block_means(w / 2, h / 2, &half, cell / 2)
        };
    }
    let (cw, ch) = (w.div_ceil(cell), h.div_ceil(cell));
    let line_len = w as usize * 4;
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    let mut sums = vec![[0u32; 4]; cw as usize];
    for lines in px[..line_len * h as usize].chunks(line_len * cell as usize) {
        sums.fill([0; 4]);
        for line in lines.chunks_exact(line_len) {
            for (sum, block) in sums.iter_mut().zip(line.chunks(cell as usize * 4)) {
                for p in block.chunks_exact(4) {
                    (0..4).for_each(|c| sum[c] += p[c] as u32);
                }
            }
        }
        let rows = (lines.len() / line_len) as u32;
        for (x, sum) in sums.iter().enumerate() {
            let n = rows * cell.min(w - x as u32 * cell);
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    (cw, ch, out)
}

/// Shrink a BGRA image to one pixel per `cell` x `cell` block and smooth it, so that stretched
/// back to full size it is a soft blur.
pub fn soften_bgra(w: u32, h: u32, px: &[u8], cell: u32) -> (u32, u32, Vec<u8>) {
    let (cw, ch, mut out) = block_means(w, h, px, cell);
    // Mean of the pixels in `[x0, x1) x [y0, y1)`
    let mean = |src: &[u8], sw: u32, [x0, x1]: [u32; 2], [y0, y1]: [u32; 2]| {
        let mut sum = [0u32; 4];
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * sw + x) * 4) as usize;
                (0..4).for_each(|c| sum[c] += src[i + c] as u32);
            }
        }
        let n = ((x1 - x0) * (y1 - y0)).max(1);
        sum.map(|s| ((s + n / 2) / n) as u8)
    };
    for _ in 0..2 {
        let src = std::mem::take(&mut out);
        for y in 0..ch {
            for x in 0..cw {
                out.extend(mean(
                    &src,
                    cw,
                    [x.saturating_sub(1), (x + 2).min(cw)],
                    [y.saturating_sub(1), (y + 2).min(ch)],
                ));
            }
        }
    }
    (cw, ch, out)
}

/// Captures a live window thumbnail using Win32 `PrintWindow(..., PW_RENDERFULLCONTENT)`
/// cropped to `DWMWA_EXTENDED_FRAME_BOUNDS` and downscaled to premultiplied BGRA8 within
/// `(max_w, max_h)`. Returns `None` for minimized, hung, invisible, or blank windows.
#[cfg(windows)]
pub fn capture_window_preview_bgra(
    hwnd: isize,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible,
    };

    const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(0x0000_0002);

    if hwnd == 0 || max_w == 0 || max_h == 0 {
        return None;
    }

    let h = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(h).as_bool()
            || !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || IsHungAppWindow(h).as_bool()
        {
            return None;
        }

        let mut win_rc = RECT::default();
        if GetWindowRect(h, &mut win_rc).is_err() {
            return None;
        }
        let win_w = win_rc.right - win_rc.left;
        let win_h = win_rc.bottom - win_rc.top;
        if win_w <= 4 || win_h <= 4 || win_w > 8192 || win_h > 8192 {
            return None;
        }

        // Crop invisible Win10/11 drop-shadow borders via DWMWA_EXTENDED_FRAME_BOUNDS.
        let mut ext_rc = win_rc;
        let _ = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut ext_rc as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        );
        let crop_l = (ext_rc.left - win_rc.left).clamp(0, win_w - 1) as usize;
        let crop_t = (ext_rc.top - win_rc.top).clamp(0, win_h - 1) as usize;
        let crop_r = (ext_rc.right - win_rc.left).clamp(crop_l as i32 + 1, win_w) as usize;
        let crop_b = (ext_rc.bottom - win_rc.top).clamp(crop_t as i32 + 1, win_h) as usize;
        let crop_w = crop_r.saturating_sub(crop_l);
        let crop_h = crop_b.saturating_sub(crop_t);
        if crop_w < 4 || crop_h < 4 {
            return None;
        }

        let mem_dc = CreateCompatibleDC(HDC::default());
        if mem_dc.is_invalid() {
            return None;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: win_w,
                biHeight: -win_h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbmp = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
            Ok(b) if !b.is_invalid() && !bits_ptr.is_null() => b,
            _ => {
                let _ = DeleteDC(mem_dc);
                return None;
            }
        };

        let old_obj = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
        let printed = PrintWindow(h, mem_dc, PW_RENDERFULLCONTENT).as_bool()
            || PrintWindow(h, mem_dc, PRINT_WINDOW_FLAGS(0)).as_bool();

        let result = if printed {
            let byte_len = (win_w as usize) * (win_h as usize) * 4;
            let slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
            downscale_crop_bgra_premul(
                slice,
                win_w as usize,
                crop_l,
                crop_t,
                crop_w,
                crop_h,
                max_w,
                max_h,
            )
        } else {
            None
        };

        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        let _ = DeleteDC(mem_dc);
        result
    }
}

/// Non-Windows stub for [`capture_window_preview_bgra`].
#[cfg(not(windows))]
pub fn capture_window_preview_bgra(
    _hwnd: isize,
    _max_w: u32,
    _max_h: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    None
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
        DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
        DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, PostMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, WM_CLOSE,
    };

    /// RAII handle to a registered DWM live thumbnail.
    pub struct DwmThumbnailHandle {
        id: isize,
        pub source_hwnd: isize,
    }

    impl DwmThumbnailHandle {
        pub fn register(dest_hwnd: isize, src_hwnd: isize) -> Result<Self, String> {
            let dest = HWND(dest_hwnd as *mut core::ffi::c_void);
            let src = HWND(src_hwnd as *mut core::ffi::c_void);
            let id = unsafe { DwmRegisterThumbnail(dest, src) }
                .map_err(|e| format!("DwmRegisterThumbnail failed: {e}"))?;
            Ok(Self {
                id,
                source_hwnd: src_hwnd,
            })
        }

        pub fn source_size(&self) -> Option<(i32, i32)> {
            unsafe { DwmQueryThumbnailSourceSize(self.id) }
                .ok()
                .map(|sz| (sz.cx, sz.cy))
        }

        pub fn update(&self, dest: PreviewRect, scale: f32, opacity: u8, visible: bool) -> Result<(), String> {
            let s = scale.max(1.0);
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION
                    | DWM_TNP_OPACITY
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: (dest.x * s).round() as i32,
                    top: (dest.y * s).round() as i32,
                    right: (dest.right() * s).round() as i32,
                    bottom: (dest.bottom() * s).round() as i32,
                },
                rcSource: RECT::default(),
                opacity,
                fVisible: BOOL(if visible { 1 } else { 0 }),
                fSourceClientAreaOnly: BOOL(0),
            };
            unsafe { DwmUpdateThumbnailProperties(self.id, &props) }
                .map_err(|e| format!("DwmUpdateThumbnailProperties failed: {e}"))
        }
    }

    impl Drop for DwmThumbnailHandle {
        fn drop(&mut self) {
            if self.id != 0 {
                unsafe {
                    let _ = DwmUnregisterThumbnail(self.id);
                }
                self.id = 0;
            }
        }
    }

    /// Live DWM thumbnail hover flyout controller for Windows.
    #[derive(Default)]
    pub struct PreviewFlyout {
        host_hwnd: isize,
        scale: f32,
        layout: PreviewFlyoutLayout,
        thumbnails: Vec<DwmThumbnailHandle>,
        pub hysteresis: HoverHysteresis,
    }

    impl PreviewFlyout {
        pub fn new() -> Self {
            Self {
                host_hwnd: 0,
                scale: 1.0,
                layout: PreviewFlyoutLayout::default(),
                thumbnails: Vec::new(),
                hysteresis: HoverHysteresis::default(),
            }
        }

        pub fn layout(&self) -> &PreviewFlyoutLayout {
            &self.layout
        }

        /// Recompute layout and register/position live DWM thumbnails inside `host_hwnd`.
        pub fn show_for_windows(
            &mut self,
            host_hwnd: isize,
            anchor: PreviewRect,
            monitor: PreviewRect,
            edge: DockEdge,
            windows: &[PreviewWindowInfo],
            scale: f32,
        ) -> Result<(), String> {
            self.dismiss();
            self.host_hwnd = host_hwnd;
            self.scale = scale.max(1.0);
            self.layout = compute_flyout_layout(anchor, monitor, edge, windows);

            if host_hwnd == 0 {
                return Ok(());
            }

            let origin_x = self.layout.flyout_rect.x;
            let origin_y = self.layout.flyout_rect.y;
            for card in &self.layout.cards {
                if card.minimized || card.hwnd == 0 || card.hwnd == host_hwnd {
                    continue;
                }
                if let Ok(handle) = DwmThumbnailHandle::register(host_hwnd, card.hwnd) {
                    let local_box = PreviewRect::new(
                        card.thumb_rect.x - origin_x,
                        card.thumb_rect.y - origin_y,
                        card.thumb_rect.w,
                        card.thumb_rect.h,
                    );
                    let fitted = match handle.source_size() {
                        Some((sw, sh)) if sw > 0 && sh > 0 => {
                            fit_thumbnail_rect(local_box, sw as f32, sh as f32)
                        }
                        _ => local_box,
                    };
                    let _ = handle.update(fitted, self.scale, 255, true);
                    self.thumbnails.push(handle);
                }
            }
            Ok(())
        }

        /// Update opacity of all active DWM thumbnails (e.g. during fade-in/out).
        pub fn update_opacity(&self, opacity: u8) {
            let origin_x = self.layout.flyout_rect.x;
            let origin_y = self.layout.flyout_rect.y;
            for handle in &self.thumbnails {
                if let Some(card) = self.layout.cards.iter().find(|c| c.hwnd == handle.source_hwnd) {
                    let local_box = PreviewRect::new(
                        card.thumb_rect.x - origin_x,
                        card.thumb_rect.y - origin_y,
                        card.thumb_rect.w,
                        card.thumb_rect.h,
                    );
                    let _ = handle.update(local_box, self.scale, opacity, opacity > 0);
                }
            }
        }

        /// Click-to-focus handler for a preview card.
        pub fn focus_window(hwnd: isize) {
            if hwnd == 0 {
                return;
            }
            let h = HWND(hwnd as *mut core::ffi::c_void);
            unsafe {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
        }

        /// Close button handler for a preview card.
        pub fn close_window(hwnd: isize) {
            if hwnd == 0 {
                return;
            }
            let h = HWND(hwnd as *mut core::ffi::c_void);
            unsafe {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }

        /// Unregister all active DWM thumbnails and clear layout.
        pub fn dismiss(&mut self) {
            self.thumbnails.clear();
            self.layout = PreviewFlyoutLayout::default();
        }
    }

    impl Drop for PreviewFlyout {
        fn drop(&mut self) {
            self.dismiss();
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    /// Non-Windows stub for `PreviewFlyout` preserving identical public API.
    #[derive(Default)]
    pub struct PreviewFlyout {
        layout: PreviewFlyoutLayout,
        pub hysteresis: HoverHysteresis,
    }

    impl PreviewFlyout {
        pub fn new() -> Self {
            Self {
                layout: PreviewFlyoutLayout::default(),
                hysteresis: HoverHysteresis::default(),
            }
        }

        pub fn layout(&self) -> &PreviewFlyoutLayout {
            &self.layout
        }

        pub fn show_for_windows(
            &mut self,
            _host_hwnd: isize,
            anchor: PreviewRect,
            monitor: PreviewRect,
            edge: DockEdge,
            windows: &[PreviewWindowInfo],
            _scale: f32,
        ) -> Result<(), String> {
            self.layout = compute_flyout_layout(anchor, monitor, edge, windows);
            Ok(())
        }

        pub fn update_opacity(&self, _opacity: u8) {}

        pub fn focus_window(_hwnd: isize) {}

        pub fn close_window(_hwnd: isize) {}

        pub fn dismiss(&mut self) {
            self.layout = PreviewFlyoutLayout::default();
        }
    }
}

pub use platform::PreviewFlyout;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn softened_backdrop_shrinks_and_keeps_its_brightness() {
        // Left half black, right half white, with a size no multiple of the cell
        let (w, h) = (50u32, 30u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [if i % w < 25 { 0 } else { 255 }; 4]).collect();
        let (cw, ch, out) = soften_bgra(w, h, &px, 8);
        assert_eq!((cw, ch, out.len()), (7, 4, 7 * 4 * 4));
        assert_eq!((out[0], out[(6 * 4) as usize]), (0, 255));
        assert!(out[3 * 4] > 60 && out[3 * 4] < 200, "the edge between them is gone");
    }

    #[test]
    fn block_means_average_whole_and_cut_off_blocks() {
        // 3x3 pixels whose blue channel is 10 times the pixel index
        let px: Vec<u8> = (0..9u8).flat_map(|i| [i * 10, 0, 0, 255]).collect();
        let (w, h, out) = block_means(3, 3, &px, 2);
        let blue: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
        assert_eq!((w, h, blue), (2, 2, vec![20, 35, 65, 80]));
        assert!(out.chunks(4).all(|p| p[3] == 255));
        assert_eq!(block_means(3, 3, &px, 1), (3, 3, px));

        // The fast way agrees with plain means, to the rounding, and keeps pixels in their place.
        let (w, h) = (16usize, 4usize);
        let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
        let (hw, hh, half) = block_means(w as u32, h as u32, &px, 2);
        assert_eq!((hw, hh, half.len()), (8, 2, 64));
        for (i, &got) in half.iter().enumerate() {
            let (x, y, c) = (i / 4 % 8, i / 32, i % 4);
            let at = |dx, dy| px[((y * 2 + dy) * w + x * 2 + dx) * 4 + c] as i32;
            let mean = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4;
            assert!((got as i32 - mean).abs() <= 1, "{got} at {x},{y} is not {mean}");
        }
    }

    fn sample_windows(n: usize) -> Vec<PreviewWindowInfo> {
        (0..n)
            .map(|i| PreviewWindowInfo {
                hwnd: (i + 1) as isize * 100,
                title: format!("Window {}", i + 1),
                minimized: i % 3 == 2,
                aspect_ratio: 16.0 / 9.0,
            })
            .collect()
    }

    #[test]
    fn desktop_backdrop_crop_maps_pixels_and_repeats_edges() {
        // 4x2 shrunk image (a 16x8 px monitor) whose blue channel is the pixel index.
        let bd = DesktopBackdrop {
            shrink: 4,
            width: 4,
            height: 2,
            bgra: (0..8u8).flat_map(|i| [i, 0, 0, 255]).collect(),
        };
        let blue = |(w, h, px): (u32, u32, Vec<u8>)| {
            (w, h, px.chunks(4).map(|p| p[0]).collect::<Vec<_>>())
        };
        assert_eq!(blue(bd.crop(4, 0, 8, 8)), (2, 2, vec![1, 2, 5, 6]));
        assert_eq!(blue(bd.crop(-4, 4, 12, 4)), (3, 1, vec![4, 4, 5]));
        assert_eq!(blue(bd.crop(12, 4, 8, 8)), (2, 2, vec![7, 7, 7, 7]));
    }

    #[test]
    fn flyout_placement_stays_inside_monitor_for_all_four_edges() {
        let monitor = PreviewRect::new(0.0, 0.0, 1920.0, 1080.0);
        let wins = sample_windows(3);

        let cases = [
            (DockEdge::Bottom, PreviewRect::new(10.0, 1010.0, 56.0, 56.0)),
            (DockEdge::Top, PreviewRect::new(1860.0, 12.0, 56.0, 56.0)),
            (DockEdge::Left, PreviewRect::new(12.0, 20.0, 56.0, 56.0)),
            (DockEdge::Right, PreviewRect::new(1852.0, 990.0, 56.0, 56.0)),
        ];

        for (edge, anchor) in cases {
            let lay = compute_flyout_layout(anchor, monitor, edge, &wins);
            assert_eq!(lay.cards.len(), 3);
            assert!(lay.flyout_rect.x >= monitor.x, "{edge:?} x underflow");
            assert!(lay.flyout_rect.y >= monitor.y, "{edge:?} y underflow");
            assert!(lay.flyout_rect.right() <= monitor.right(), "{edge:?} right overflow");
            assert!(lay.flyout_rect.bottom() <= monitor.bottom(), "{edge:?} bottom overflow");
            match edge {
                DockEdge::Bottom => assert!(lay.flyout_rect.bottom() <= anchor.y),
                DockEdge::Top => assert!(lay.flyout_rect.y >= anchor.bottom()),
                DockEdge::Left => assert!(lay.flyout_rect.x >= anchor.right()),
                DockEdge::Right => assert!(lay.flyout_rect.right() <= anchor.x),
            }
        }
    }

    #[test]
    fn flyout_scales_down_many_windows_to_fit_monitor() {
        let monitor = PreviewRect::new(0.0, 0.0, 1280.0, 720.0);
        let anchor = PreviewRect::new(600.0, 650.0, 56.0, 56.0);
        let wins = sample_windows(8);
        let lay = compute_flyout_layout(anchor, monitor, DockEdge::Bottom, &wins);
        assert_eq!(lay.cards.len(), 8);
        assert!(lay.flyout_rect.w <= monitor.w - 20.0);
        assert!(lay.flyout_rect.right() <= monitor.right());
    }

    #[test]
    fn thumbnail_fit_preserves_aspect_ratio_and_centers() {
        let box_rect = PreviewRect::new(10.0, 20.0, 200.0, 120.0);
        let wide = fit_thumbnail_rect(box_rect, 1920.0, 1080.0);
        assert!((wide.w - 200.0).abs() < 0.01);
        assert!((wide.w / wide.h - 16.0 / 9.0).abs() < 0.01);
        assert!(wide.y > box_rect.y);

        let tall = fit_thumbnail_rect(box_rect, 600.0, 1200.0);
        assert!((tall.h - 120.0).abs() < 0.01);
        assert!((tall.w - 60.0).abs() < 0.01);
        assert!(tall.x > box_rect.x);
    }

    #[test]
    fn hit_test_prioritizes_close_button_over_card() {
        let monitor = PreviewRect::new(0.0, 0.0, 1920.0, 1080.0);
        let anchor = PreviewRect::new(900.0, 1010.0, 56.0, 56.0);
        let lay = compute_flyout_layout(anchor, monitor, DockEdge::Bottom, &sample_windows(2));
        let c1 = &lay.cards[1];
        assert_eq!(
            hit_test(&lay, c1.close_rect.x + 2.0, c1.close_rect.y + 2.0),
            Some(PreviewHit::Close(1))
        );
        assert_eq!(
            hit_test(&lay, c1.thumb_rect.x + 4.0, c1.thumb_rect.y + 4.0),
            Some(PreviewHit::Card(1))
        );
        assert_eq!(hit_test(&lay, 0.0, 0.0), None);
    }

    #[test]
    fn hover_hysteresis_delays_open_and_close_and_switches_instantly_when_open() {
        let t0 = Instant::now();
        let mut h = HoverHysteresis::new(200, 250);
        h.on_hover_icon("code.exe", t0);
        assert_eq!(h.tick(t0 + Duration::from_millis(100)), None);
        assert_eq!(h.tick(t0 + Duration::from_millis(220)), Some("code.exe"));

        // Moving onto another icon while already open switches immediately.
        h.on_hover_icon("chrome.exe", t0 + Duration::from_millis(230));
        assert_eq!(h.tick(t0 + Duration::from_millis(230)), Some("chrome.exe"));

        // Leaving starts grace timer; hovering flyout cancels dismiss.
        h.on_leave(t0 + Duration::from_millis(300));
        assert_eq!(h.tick(t0 + Duration::from_millis(450)), Some("chrome.exe"));
        h.on_hover_flyout();
        assert_eq!(h.tick(t0 + Duration::from_millis(700)), Some("chrome.exe"));

        // Leaving again past close delay dismisses cleanly.
        h.on_leave(t0 + Duration::from_millis(800));
        assert_eq!(h.tick(t0 + Duration::from_millis(1060)), None);
        assert!(!h.is_visible());
    }

    #[test]
    fn preview_corridor_covers_bridge_and_aim_funnel() {
        let anchor = PreviewRect::new(900.0, 1010.0, 56.0, 56.0);
        let flyout = PreviewRect::new(720.0, 814.0, 420.0, 186.0);
        // Directly in the gap between icon and flyout
        assert!(is_cursor_in_preview_corridor(
            [928.0, 1005.0],
            anchor,
            flyout,
            DockEdge::Bottom
        ));
        // Diagonal move toward left side of flyout inside triangular aim funnel
        assert!(is_cursor_in_preview_corridor(
            [820.0, 1004.0],
            anchor,
            flyout,
            DockEdge::Bottom
        ));
        // Far away outside corridor
        assert!(!is_cursor_in_preview_corridor(
            [200.0, 900.0],
            anchor,
            flyout,
            DockEdge::Bottom
        ));
    }

    #[test]
    fn downscale_crop_rejects_blank_and_preserves_aspect() {
        let blank = vec![0u8; 64 * 64 * 4];
        assert!(downscale_crop_bgra_premul(&blank, 64, 0, 0, 64, 64, 32, 32).is_none());

        let mut img = vec![0u8; 100 * 50 * 4];
        for px in img.chunks_exact_mut(4) {
            px[0] = 200;
            px[1] = 120;
            px[2] = 60;
            px[3] = 0; // PrintWindow often writes alpha=0
        }
        let (w, h, out) = downscale_crop_bgra_premul(&img, 100, 10, 5, 80, 40, 40, 40).unwrap();
        assert_eq!((w, h), (40, 20));
        assert_eq!(out[0], 200);
        assert_eq!(out[1], 120);
        assert_eq!(out[2], 60);
        assert_eq!(out[3], 255);
    }
}
