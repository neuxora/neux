//! G2 screenshot pill: a peek-sized pill shown when a bitmap lands on the clipboard. Aspect-fit
//! rounded thumbnail + two chips (Text = OCR, Shelf = save PNG to the shelf). `main.rs` wires it in.

use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use crate::render::compositor::{rect, Align, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::Motion;
use crate::render::tokens::{colors, compact_layout as cl, icon_size, TextStyle};
use crate::render::ui_compact::{control_button, draw_art};
use crate::render::ui_expanded::HitRect;

/// How long the pill stays (hover keeps it open).
pub const SHOW_SECS: u64 = 5;
/// The same image announced again within this window is ignored.
const DEBOUNCE: Duration = Duration::from_millis(1500);

/// What a chip press does; `main.rs` performs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotAction {
    Shelf,
    Text,
}

/// Decoded clipboard bitmap (top-down BGRA, opaque).
pub struct ShotImage {
    pub bgra: Arc<Vec<u8>>,
    pub w: u32,
    pub h: u32,
}

pub struct ShotPill {
    pub img: ShotImage,
    pub since: Instant,
    bitmap: Option<ID2D1Bitmap>,
    shelf_chip: HitRect,
    text_chip: HitRect,
}

impl ShotPill {
    pub fn new(img: ShotImage) -> Self {
        Self { img, since: Instant::now(), bitmap: None, shelf_chip: HitRect::default(), text_chip: HitRect::default() }
    }

    pub fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.since) >= Duration::from_secs(SHOW_SECS)
    }

    pub fn click(&self, x: f32, y: f32) -> Option<ShotAction> {
        if self.shelf_chip.contains(x, y) {
            Some(ShotAction::Shelf)
        } else if self.text_chip.contains(x, y) {
            Some(ShotAction::Text)
        } else {
            None
        }
    }
}

/// Aspect-fit a `sw` x `sh` image centered inside `b` (l, t, r, b); never upscales past the box.
pub fn fit_rect(sw: u32, sh: u32, b: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let (bw, bh) = (b.2 - b.0, b.3 - b.1);
    if sw == 0 || sh == 0 || bw <= 0.0 || bh <= 0.0 {
        return b;
    }
    let s = (bw / sw as f32).min(bh / sh as f32);
    let (w, h) = (sw as f32 * s, sh as f32 * s);
    let (l, t) = (b.0 + (bw - w) * 0.5, b.1 + (bh - h) * 0.5);
    (l, t, l + w, t + h)
}

/// Cheap strided FNV-1a over the pixels (a 4K screenshot is ~33 MB; sampling keeps this < 1 ms).
pub fn pixel_hash(px: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in px.iter().step_by(61) {
        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// "Is this a fresh image?" - false when the same (size, hash) was seen within [`DEBOUNCE`].
#[derive(Default)]
pub struct FreshGate {
    last: Option<(u32, u32, u64, Instant)>,
}

impl FreshGate {
    pub fn check(&mut self, w: u32, h: u32, hash: u64, now: Instant) -> bool {
        let dup = self
            .last
            .is_some_and(|(lw, lh, lhash, t)| (lw, lh, lhash) == (w, h, hash) && now.duration_since(t) < DEBOUNCE);
        if !dup {
            self.last = Some((w, h, hash, now));
        }
        !dup
    }
}

pub fn draw(
    comp: &NativeCompositor,
    motion: &mut Motion,
    pill: &PillRect,
    p: &mut ShotPill,
    hover: Option<(f32, f32)>,
    alpha: f32,
) {
    if p.bitmap.is_none() {
        p.bitmap = comp.bitmap_from_bgra(p.img.w, p.img.h, &p.img.bgra);
    }
    let cy = pill.top + pill.height * 0.5;
    let left = pill.left + cl::INSET + 2.0;
    let right = pill.right() - cl::INSET - 2.0;

    let boxr = (left, cy - 18.0, left + 56.0, cy + 18.0);
    match &p.bitmap {
        Some(bmp) => {
            let fit = fit_rect(p.img.w, p.img.h, boxr);
            unsafe { draw_art(comp, bmp, fit, 6.0, alpha) };
        }
        None => {
            comp.fill_squircle(boxr, 8.0, colors::FILL.fade(alpha));
            icons::draw(comp, Icon::Sparkle, ((boxr.0 + boxr.2) * 0.5, cy), icon_size::COMPACT, colors::TEXT_TERTIARY, alpha);
        }
    }

    let b = cl::BTN;
    let t = p.since.elapsed().as_secs_f32();
    let shelf = HitRect::new(right - b, cy - b * 0.5, right, cy + b * 0.5);
    let text = HitRect::new(shelf.left - cl::BTN_GAP - b, shelf.top, shelf.left - cl::BTN_GAP, shelf.bottom);
    control_button(comp, motion, "shot.text", text, Icon::Scan, t - 0.15, hover, alpha, None);
    control_button(comp, motion, "shot.shelf", shelf, Icon::Folder, t - 0.22, hover, alpha, Some(colors::BLUE));
    p.shelf_chip = shelf;
    p.text_chip = text;

    let label_l = boxr.2 + cl::GAP + 2.0;
    comp.text(
        match hover {
            Some((x, y)) if text.contains(x, y) => "Copy its text",
            Some((x, y)) if shelf.contains(x, y) => "Add to Shelf",
            _ => "Screenshot",
        },
        TextStyle::Body,
        rect(label_l, cy - 9.0, text.left - cl::GAP, cy + 9.0),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Leading,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect_and_centers() {
        let b = (0.0, 0.0, 56.0, 36.0);
        let wide = fit_rect(1920, 1080, b);
        assert!((wide.2 - wide.0 - 56.0).abs() < 0.01);
        assert!((wide.3 - wide.1 - 31.5).abs() < 0.01);
        assert!((wide.1 - 2.25).abs() < 0.01);
        let tall = fit_rect(100, 400, b);
        assert!((tall.3 - tall.1 - 36.0).abs() < 0.01);
        assert!((tall.2 - tall.0 - 9.0).abs() < 0.01);
        assert!((tall.0 - 23.5).abs() < 0.01);
        assert_eq!(fit_rect(0, 10, b), b);
    }

    #[test]
    fn debounce_ignores_same_image_only_within_window() {
        let t0 = Instant::now();
        let mut g = FreshGate::default();
        assert!(g.check(10, 10, 7, t0));
        assert!(!g.check(10, 10, 7, t0 + Duration::from_millis(900)));
        assert!(g.check(10, 10, 8, t0 + Duration::from_millis(1000)));
        assert!(g.check(10, 10, 8, t0 + Duration::from_millis(3000)));
        assert_ne!(pixel_hash(&[1; 500]), pixel_hash(&[2; 500]));
    }

    #[test]
    fn chips_and_expiry() {
        let mut p = ShotPill::new(ShotImage { bgra: Arc::new(vec![0; 4]), w: 1, h: 1 });
        p.shelf_chip = HitRect::new(0.0, 0.0, 10.0, 10.0);
        p.text_chip = HitRect::new(20.0, 0.0, 30.0, 10.0);
        assert_eq!(p.click(5.0, 5.0), Some(ShotAction::Shelf));
        assert_eq!(p.click(25.0, 5.0), Some(ShotAction::Text));
        assert_eq!(p.click(15.0, 5.0), None);
        assert!(!p.expired(p.since));
        assert!(p.expired(p.since + Duration::from_secs(SHOW_SECS)));
    }
}
