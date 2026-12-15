//! F5 Day tint: a very faint colour wash (alpha = mix fraction, capped at [`MAX_MIX`]) that follows
//! the prayer day. Pure logic; the caller applies it to the neutral island rim via [`rim`].

use crate::render::tokens::Rgba;

/// Hard cap on the mix fraction applied to the rim / glass tint.
pub const MAX_MIX: f32 = 0.08;
/// Blend window around every phase boundary, in minutes.
const BLEND_MIN: f32 = 20.0;
const DAY: f32 = 1440.0;

/// Fallback anchors (minutes): Fajr, Sunrise, Dhuhr, Maghrib, Isha.
pub const FALLBACK: [i32; 5] = [5 * 60, 6 * 60, 12 * 60, 18 * 60, 19 * 60 + 30];

const AMBER: Rgba = Rgba::hex(0xFFB347, MAX_MIX);
const NEUTRAL: Rgba = Rgba::hex(0xFFFFFF, 0.0);
const ORANGE: Rgba = Rgba::hex(0xFF8A3D, MAX_MIX * 0.75);
// Light hues: the tint only colours a 1 px rim over dark glass, so deep navy/violet vanish.
const VIOLET: Rgba = Rgba::hex(0xB794F6, MAX_MIX);
const BLUE: Rgba = Rgba::hex(0x7AA2FF, MAX_MIX);

fn lerp(a: Rgba, b: Rgba, t: f32) -> Rgba {
    // Alpha-weighted so fading to/from the neutral phase keeps the other colour's hue.
    let al = a.a + (b.a - a.a) * t;
    if al <= 1e-6 {
        return Rgba::new(b.r, b.g, b.b, 0.0);
    }
    let ch = |x: f32, y: f32| (x * a.a * (1.0 - t) + y * b.a * t) / al;
    Rgba::new(ch(a.r, b.r), ch(a.g, b.g), ch(a.b, b.b), al)
}

/// Tint for `now_minutes` (minutes since local midnight). `anchors` = Fajr, Sunrise, Dhuhr,
/// Maghrib, Isha in minutes. Alpha is the mix fraction (0 = no tint).
pub fn day_tint(now_minutes: f32, anchors: [i32; 5]) -> Rgba {
    let [fajr, sunrise, _dhuhr, maghrib, isha] = anchors.map(|m| m as f32);
    // (boundary minute, colour of the phase that starts there), ascending.
    let b = [
        (fajr, AMBER),
        (sunrise + 30.0, NEUTRAL),
        (maghrib - 45.0, ORANGE),
        (maghrib, VIOLET),
        (isha, BLUE),
    ];
    let t = now_minutes.rem_euclid(DAY);
    let n = b.len();
    // Phase = the latest boundary at or before t (wrapping to the last one).
    let cur = (0..n).rev().find(|&i| b[i].0.rem_euclid(DAY) <= t).unwrap_or(n - 1);
    let mut out = b[cur].1;
    for i in 0..n {
        let prev = b[(i + n - 1) % n].1;
        let mut d = t - b[i].0.rem_euclid(DAY);
        if d > DAY / 2.0 {
            d -= DAY;
        } else if d < -DAY / 2.0 {
            d += DAY;
        }
        let half = BLEND_MIN / 2.0;
        if d.abs() < half {
            out = lerp(prev, b[i].1, (d + half) / BLEND_MIN);
            break;
        }
    }
    out
}

/// How far the neutral rim moves toward the tint hue at full strength.
const RIM_MIX: f32 = 0.7;
/// Extra rim alpha at full strength (a 0.14 white rim becomes ~0.34).
const RIM_ALPHA: f32 = 0.20;

/// Tint the neutral rim. Strength = `tint.a / MAX_MIX` (0..1): hue moves by up to [`RIM_MIX`]
/// and alpha grows by up to [`RIM_ALPHA`], so the phase colour is actually visible.
pub fn rim(base: Rgba, tint: Rgba) -> Rgba {
    let k = (tint.a / MAX_MIX).clamp(0.0, 1.0);
    let f = k * RIM_MIX;
    Rgba::new(
        base.r + (tint.r - base.r) * f,
        base.g + (tint.g - base.g) * f,
        base.b + (tint.b - base.b) * f,
        (base.a + RIM_ALPHA * k).min(1.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [i32; 5] = FALLBACK;
    fn at(h: f32) -> Rgba {
        day_tint(h * 60.0, A)
    }
    fn same(a: Rgba, b: Rgba) -> bool {
        (a.r - b.r).abs() < 1e-3 && (a.g - b.g).abs() < 1e-3 && (a.b - b.b).abs() < 1e-3 && (a.a - b.a).abs() < 1e-3
    }

    #[test]
    fn phases() {
        assert!(same(at(5.5), AMBER)); // dawn
        assert!(same(at(6.2), AMBER)); // still dawn before the sunrise+30 blend
        assert_eq!(at(12.0).a, 0.0); // day neutral
        assert!(same(at(17.5), ORANGE)); // golden hour (18:00-45 = 17:15)
        assert!(same(at(18.5), VIOLET)); // evening
        assert!(same(at(22.0), BLUE)); // night
        assert!(same(at(2.0), BLUE)); // night after midnight
    }

    #[test]
    fn blends_linearly_over_20_min() {
        // Boundary Maghrib 18:00, +-10 min.
        assert!(same(day_tint(17.0 * 60.0 + 50.0, A), ORANGE));
        assert!(same(day_tint(18.0 * 60.0 + 10.0, A), VIOLET));
        let mid = day_tint(18.0 * 60.0, A);
        assert!(same(mid, lerp(ORANGE, VIOLET, 0.5)));
        // Day -> golden fades alpha in: at 17:15 it is half way.
        let m = day_tint(17.0 * 60.0 + 15.0, A);
        assert!((m.a - ORANGE.a * 0.5).abs() < 1e-3);
        // No jumps between neighbouring minutes anywhere.
        let mut prev = day_tint(0.0, A);
        for m in 1..=1440 {
            let c = day_tint(m as f32, A);
            assert!((c.a - prev.a).abs() < 0.02, "alpha jump at {m}");
            assert!(c.a <= MAX_MIX + 1e-6);
            prev = c;
        }
    }

    #[test]
    fn midnight_wraps() {
        assert!(same(day_tint(0.0, A), day_tint(1440.0, A)));
        // Fajr 05:00 boundary blends night -> dawn.
        let m = day_tint(5.0 * 60.0, A);
        assert!(same(m, lerp(BLUE, AMBER, 0.5)));
        // Isha after midnight (e.g. 23:55) with a late Fajr at 00:05 still behaves.
        let c = day_tint(0.0, [5, 60, 720, 1080, 1430]);
        assert!(c.a <= MAX_MIX);
    }

    #[test]
    fn rim_scales_with_strength() {
        let base = Rgba::new(1.0, 1.0, 1.0, 0.14);
        assert!(same(rim(base, NEUTRAL), base));
        let full = rim(base, Rgba::new(0.0, 0.0, 0.0, 1.0)); // over-strong tint is capped
        assert!((full.r - (1.0 - RIM_MIX)).abs() < 1e-6);
        assert!((full.a - (0.14 + RIM_ALPHA)).abs() < 1e-6);
        let half = rim(base, Rgba::new(0.0, 0.0, 0.0, MAX_MIX / 2.0));
        assert!((half.a - (0.14 + RIM_ALPHA / 2.0)).abs() < 1e-6);
    }
}
