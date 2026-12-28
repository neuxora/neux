//! Discord call panel: call time and mute button on the compact pill, plus a strip with the music
//! slider under the expanded page.

use crate::render::compositor::{Align, LayerFx, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::{Motion, CARD_SETTLED};
use crate::render::tokens::{colors, compact_layout as cl, icon_size, TextStyle};
use crate::render::ui_compact::{control_button, put};
use crate::render::ui_expanded::HitRect;

/// Width the mute button adds to the compact music pill.
pub const MIC_SLOT: f32 = 26.0;
/// Height the strip adds to the expanded Notch.
pub const STRIP_H: f32 = 40.0;
/// How long "You're still muted" stays.
pub const WARN_SECS: f32 = 3.0;
pub const SHAKE_SECS: f32 = 0.5;

const MIC_BTN: f32 = 22.0;

pub struct CallView<'a> {
    pub secs: u64,
    pub muted: bool,
    /// Text of the mute warning and the seconds since it appeared.
    pub warning: Option<(&'a str, f32)>,
    /// Music level in percent; `None` hides the slider.
    pub balance: Option<u32>,
}

pub fn clock(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// Slider value under `x`, in the steps of the Settings slider.
pub fn balance_at(x: f32, track: HitRect) -> u32 {
    let t = ((x - track.left) / (track.right - track.left).max(1.0)).clamp(0.0, 1.0);
    20 + (t * 16.0).round() as u32 * 5
}

/// The mute button at the right end of the compact pill.
pub fn draw_mic(
    comp: &NativeCompositor,
    motion: &mut Motion,
    pill: &PillRect,
    muted: bool,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> HitRect {
    let cy = pill.top + pill.height * 0.5;
    let right = pill.right() - (pill.height - MIC_BTN).max(0.0) * 0.5;
    mic_button(comp, motion, "call_mic", (right - MIC_BTN * 0.5, cy), MIC_BTN, muted, hover, alpha)
}

#[allow(clippy::too_many_arguments)]
fn mic_button(
    comp: &NativeCompositor,
    motion: &mut Motion,
    key: &str,
    (cx, cy): (f32, f32),
    size: f32,
    muted: bool,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> HitRect {
    let r = HitRect::new(cx - size * 0.5, cy - size * 0.5, cx + size * 0.5, cy + size * 0.5);
    let icon = if muted { Icon::MicOff } else { Icon::Mic };
    control_button(comp, motion, key, r, icon, CARD_SETTLED, hover, alpha, muted.then_some(colors::RED));
    r
}

/// Live dot, then the call time or the warning.
fn draw_label(comp: &NativeCompositor, view: &CallView<'_>, (l, r): (f32, f32), cy: f32, alpha: f32) {
    let dot = (l + 4.0, cy);
    let color = if view.muted { colors::RED } else { colors::GREEN };
    comp.draw_soft_glow(dot, 14.0, color.with_alpha(0.35 * alpha));
    comp.fill_squircle((l, cy - 4.0, l + 8.0, cy + 4.0), 4.0, color.fade(alpha));
    let span = (l + 8.0 + cl::GAP, r);
    match view.warning {
        Some((text, t)) => {
            let left = if comp.reduced_motion.get() { 0.0 } else { (1.0 - t / SHAKE_SECS).max(0.0) };
            let dx = (t * 45.0).sin() * 3.0 * left;
            comp.with_layer(LayerFx::new(1.0, 1.0, (dx, 0.0), 0.0, dot), |c| {
                put(c, text, TextStyle::Compact, span, cy, colors::RED, alpha, Align::Leading, false)
            });
        }
        None => {
            put(comp, "Discord", TextStyle::Compact, span, cy, colors::TEXT_PRIMARY, alpha, Align::Leading, false);
            let x = span.0 + comp.measure_text("Discord", TextStyle::Compact, false).ceil() + cl::GAP;
            let time = clock(view.secs);
            put(comp, &time, TextStyle::Compact, (x, r), cy, colors::TEXT_SECONDARY, alpha, Align::Leading, true);
        }
    }
}

/// The compact pill while no music plays. `pill` leaves out the slot of the mute button.
pub fn draw_compact(comp: &NativeCompositor, pill: &PillRect, view: &CallView<'_>, alpha: f32) {
    let cy = pill.top + pill.height * 0.5;
    draw_label(comp, view, (pill.left + cl::INSET + 2.0, pill.right() - cl::GAP), cy, alpha);
}

/// The strip in the lowest [`STRIP_H`] of the expanded Notch. Returns the button and the slider.
pub fn draw_strip(
    comp: &NativeCompositor,
    motion: &mut Motion,
    pill: &PillRect,
    view: &CallView<'_>,
    hover: Option<(f32, f32)>,
    alpha: f32,
) -> (HitRect, HitRect) {
    let (l, r) = (pill.left + 12.0, pill.right() - 12.0);
    let (top, bottom) = (pill.bottom() - STRIP_H - 4.0, pill.bottom() - 8.0);
    let cy = (top + bottom) * 0.5;
    comp.fill_squircle((l, top, r, bottom), 14.0, colors::FILL.fade(0.6 * alpha));
    let mic = mic_button(comp, motion, "call_strip_mic", (r - 18.0, cy), 28.0, view.muted, hover, alpha);
    let mid = l + (r - l) * 0.42;
    draw_label(comp, view, (l + 12.0, mid - cl::GAP), cy, alpha);
    let Some(pct) = view.balance else {
        return (mic, HitRect::default());
    };
    icons::draw(comp, Icon::MusicNote, (mid + 8.0, cy), icon_size::INLINE, colors::TEXT_SECONDARY, alpha);
    let text_r = mic.left - 8.0;
    let track = HitRect::new(mid + 24.0, cy - 10.0, text_r - 40.0, cy + 10.0);
    let x = track.left + (track.right - track.left) * (pct.clamp(20, 100) - 20) as f32 / 80.0;
    comp.fill_squircle((track.left, cy - 2.0, track.right, cy + 2.0), 2.0, colors::FILL_HOVER.fade(alpha));
    comp.fill_squircle((track.left, cy - 2.0, x.max(track.left + 4.0), cy + 2.0), 2.0, colors::TEXT_PRIMARY.fade(alpha));
    comp.fill_squircle((x - 5.0, cy - 5.0, x + 5.0, cy + 5.0), 5.0, colors::TEXT_PRIMARY.fade(alpha));
    let label = format!("{pct}%");
    put(comp, &label, TextStyle::Caption, (text_r - 34.0, text_r), cy, colors::TEXT_SECONDARY, alpha, Align::Trailing, true);
    (mic, track)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_and_slider_values() {
        assert_eq!((clock(5), clock(754), clock(3725)), ("0:05".into(), "12:34".into(), "1:02:05".into()));
        let track = HitRect::new(100.0, 0.0, 200.0, 10.0);
        assert_eq!(balance_at(0.0, track), 20);
        assert_eq!(balance_at(150.0, track), 60);
        assert_eq!(balance_at(500.0, track), 100);
    }
}
