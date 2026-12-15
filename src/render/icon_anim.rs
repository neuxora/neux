//! SF Symbols-inspired vector symbol animation engine.
//!
//! Pure, deterministic, unit-tested math that evaluates a [`SymbolEffect`] at time `t`
//! into an [`EffectFrame`] containing affine transform parameters, 3-stage variable-color
//! wave opacities, draw-on stroke progress, and morph interpolation.
//!
//! When `reduced_motion` is `true`, all geometric motion (scale, rotation, offset) is
//! clamped to identity while preserving safe state/opacity values.

use std::f32::consts::{PI, TAU};

/// SF Symbols-inspired animation effects for vector icons.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SymbolEffect {
    /// Static icon with no animation.
    #[default]
    None,
    /// Damped spring scale + subtle vertical lift pulse (`t` = seconds since trigger).
    Bounce,
    /// Damped rotational shake + subtle horizontal sway (`t` = seconds since trigger).
    Wiggle,
    /// Continuous 3-layer staggered opacity wave for multi-part symbols (`t` = seconds).
    VariableWave,
    /// Continuous 360-degree clockwise rotation at 1 rev/sec (`t` = seconds).
    Rotate,
    /// Smooth geometric morph between paired symbols (`0.0` = source, `1.0` = target).
    Morph(f32),
    /// Progressive stroke reveal from `0.0` (hidden) to `1.0` (fully drawn).
    DrawOn(f32),
}

/// Evaluated per-frame animation state applied by [`crate::render::icons`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectFrame {
    /// Uniform scale around icon center (`1.0` = identity).
    pub scale: f32,
    /// Clockwise rotation in degrees around icon center (`0.0` = identity).
    pub rotation_deg: f32,
    /// Normalized translation offset relative to icon `size` (`(0.0, 0.0)` = identity).
    pub offset: (f32, f32),
    /// 3-stage opacity multipliers for multi-part wave symbols (Wifi arcs, Volume waves, etc.).
    pub wave_alphas: [f32; 3],
    /// Stroke reveal progress in `0.0..=1.0` (`1.0` = fully drawn).
    pub draw_progress: f32,
    /// Morph interpolation factor in `0.0..=1.0`.
    pub morph_t: f32,
}

impl Default for EffectFrame {
    fn default() -> Self {
        Self::identity()
    }
}

impl EffectFrame {
    /// Neutral frame: identity geometry, full wave alphas, full draw progress, zero morph.
    pub const fn identity() -> Self {
        Self {
            scale: 1.0,
            rotation_deg: 0.0,
            offset: (0.0, 0.0),
            wave_alphas: [1.0, 1.0, 1.0],
            draw_progress: 1.0,
            morph_t: 0.0,
        }
    }

    /// True when the geometric transform (scale, rotation, offset) is effectively identity.
    pub fn is_identity_transform(&self) -> bool {
        (self.scale - 1.0).abs() < 1e-4
            && self.rotation_deg.abs() < 1e-3
            && self.offset.0.abs() < 1e-4
            && self.offset.1.abs() < 1e-4
    }

    /// 2D row-vector affine matrix `[m11, m12, m21, m22, m31, m32]` compatible with Direct2D
    /// `Matrix3x2`: scales and rotates clockwise about `center`, then translates by
    /// `(offset.0 * size, offset.1 * size)`.
    pub fn transform_matrix(&self, center: (f32, f32), size: f32) -> [f32; 6] {
        let rad = self.rotation_deg.to_radians();
        let c = rad.cos() * self.scale;
        let s = rad.sin() * self.scale;
        let m11 = c;
        let m12 = s;
        let m21 = -s;
        let m22 = c;
        let dx = self.offset.0 * size;
        let dy = self.offset.1 * size;
        let m31 = center.0 - (center.0 * m11 + center.1 * m21) + dx;
        let m32 = center.1 - (center.0 * m12 + center.1 * m22) + dy;
        [m11, m12, m21, m22, m31, m32]
    }
}

/// Evaluate `effect` at elapsed time `t` (seconds).
///
/// Under `reduced_motion == true`, all geometric transforms (scale, rotation, offset) are
/// strictly identity; opacity-only / state-preserving fields (`wave_alphas`, `draw_progress`,
/// `morph_t`) remain safe and bounded in `0.0..=1.0`.
pub fn eval_effect(effect: SymbolEffect, t: f32, reduced_motion: bool) -> EffectFrame {
    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };

    match effect {
        SymbolEffect::None => EffectFrame::identity(),

        SymbolEffect::Bounce => {
            if reduced_motion || t <= 0.0 {
                return EffectFrame::identity();
            }
            // Damped harmonic bounce: peaks ~1.22x around t=0.125s, settles cleanly by ~1.2s.
            let env = (-5.2 * t).exp();
            if env < 0.002 {
                return EffectFrame::identity();
            }
            let wave = (t * 12.5).sin();
            let scale = (1.0 + 0.42 * env * wave).clamp(0.85, 1.35);
            let lift = -0.10 * env * wave.max(0.0);
            EffectFrame {
                scale,
                offset: (0.0, lift),
                ..EffectFrame::identity()
            }
        }

        SymbolEffect::Wiggle => {
            if reduced_motion || t <= 0.0 {
                return EffectFrame::identity();
            }
            // Damped rotational shake (bell / notification alert feel).
            let env = (-5.5 * t).exp();
            if env < 0.002 {
                return EffectFrame::identity();
            }
            let osc = (t * 28.0).sin();
            let rotation_deg = (18.0 * env * osc).clamp(-22.0, 22.0);
            let sway_x = 0.04 * env * osc;
            EffectFrame {
                rotation_deg,
                offset: (sway_x, 0.0),
                ..EffectFrame::identity()
            }
        }

        SymbolEffect::VariableWave => {
            if reduced_motion {
                // Opacity-only safe uniform value with identity geometry.
                return EffectFrame::identity();
            }
            // 1.2s periodic wave sweeping inner -> middle -> outer across 3 sub-parts.
            const PERIOD: f32 = 1.2;
            const MIN_ALPHA: f32 = 0.28;
            let phase = (t / PERIOD).rem_euclid(1.0);
            let mut alphas = [1.0f32; 3];
            for (i, slot) in alphas.iter_mut().enumerate() {
                let p = (phase - i as f32 * 0.22).rem_euclid(1.0);
                // Smooth raised-cosine crest centered at p = 0.25.
                let crest = 0.5 - 0.5 * (p * TAU).cos();
                *slot = (MIN_ALPHA + (1.0 - MIN_ALPHA) * crest).clamp(MIN_ALPHA, 1.0);
            }
            EffectFrame {
                wave_alphas: alphas,
                ..EffectFrame::identity()
            }
        }

        SymbolEffect::Rotate => {
            if reduced_motion {
                return EffectFrame::identity();
            }
            let rotation_deg = (t * 360.0).rem_euclid(360.0);
            EffectFrame {
                rotation_deg,
                ..EffectFrame::identity()
            }
        }

        SymbolEffect::Morph(raw_m) => {
            let morph_t = if raw_m.is_finite() { raw_m.clamp(0.0, 1.0) } else { 0.0 };
            let scale = if reduced_motion {
                1.0
            } else {
                // Subtle mid-transition compression for tactile SF Symbols feel.
                1.0 - 0.08 * (morph_t * PI).sin()
            };
            EffectFrame {
                scale,
                morph_t,
                ..EffectFrame::identity()
            }
        }

        SymbolEffect::DrawOn(raw_p) => {
            let draw_progress = if raw_p.is_finite() { raw_p.clamp(0.0, 1.0) } else { 1.0 };
            EffectFrame {
                draw_progress,
                ..EffectFrame::identity()
            }
        }
    }
}

/// Map a global `draw_progress` (`0.0..=1.0`) into a sub-stroke window `[start, end]`.
pub fn subpath_progress(draw_progress: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if draw_progress >= end { 1.0 } else { 0.0 };
    }
    ((draw_progress - start) / (end - start)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_always_returns_identity() {
        assert_eq!(eval_effect(SymbolEffect::None, 0.0, false), EffectFrame::identity());
        assert_eq!(eval_effect(SymbolEffect::None, 2.5, false), EffectFrame::identity());
        assert_eq!(eval_effect(SymbolEffect::None, 2.5, true), EffectFrame::identity());
        assert!(EffectFrame::identity().is_identity_transform());
    }

    #[test]
    fn bounce_peaks_and_settles_and_respects_reduced_motion() {
        let start = eval_effect(SymbolEffect::Bounce, 0.0, false);
        assert!(start.is_identity_transform());

        let peak = eval_effect(SymbolEffect::Bounce, 0.125, false);
        assert!(peak.scale > 1.15 && peak.scale <= 1.35, "peak scale={}", peak.scale);
        assert!(peak.offset.1 < 0.0, "peak should lift upward: {:?}", peak.offset);

        let settled = eval_effect(SymbolEffect::Bounce, 2.0, false);
        assert!(settled.is_identity_transform());

        let reduced = eval_effect(SymbolEffect::Bounce, 0.125, true);
        assert_eq!(reduced, EffectFrame::identity());
    }

    #[test]
    fn wiggle_oscillates_rotates_and_clamps_under_reduced_motion() {
        let pos = eval_effect(SymbolEffect::Wiggle, 0.056, false);
        assert!(pos.rotation_deg > 5.0 && pos.rotation_deg <= 22.0, "deg={}", pos.rotation_deg);
        assert!(pos.offset.0 > 0.0);

        let neg = eval_effect(SymbolEffect::Wiggle, 0.168, false);
        assert!(neg.rotation_deg < -2.0 && neg.rotation_deg >= -22.0, "deg={}", neg.rotation_deg);

        let settled = eval_effect(SymbolEffect::Wiggle, 2.0, false);
        assert!(settled.is_identity_transform());

        let reduced = eval_effect(SymbolEffect::Wiggle, 0.056, true);
        assert_eq!(reduced, EffectFrame::identity());
    }

    #[test]
    fn variable_wave_staggers_three_layers_and_stays_in_bounds() {
        let f = eval_effect(SymbolEffect::VariableWave, 0.3, false);
        assert!(f.is_identity_transform());
        for a in f.wave_alphas {
            assert!((0.28..=1.0).contains(&a), "wave alpha out of bounds: {a}");
        }
        // Layers are staggered in phase, so they should not all be identical.
        assert!(
            (f.wave_alphas[0] - f.wave_alphas[1]).abs() > 0.01
                || (f.wave_alphas[1] - f.wave_alphas[2]).abs() > 0.01
        );

        let reduced = eval_effect(SymbolEffect::VariableWave, 0.3, true);
        assert_eq!(reduced, EffectFrame::identity());
    }

    #[test]
    fn rotate_wraps_360_and_stops_under_reduced_motion() {
        let q = eval_effect(SymbolEffect::Rotate, 0.25, false);
        assert!((q.rotation_deg - 90.0).abs() < 1e-3);

        let half = eval_effect(SymbolEffect::Rotate, 0.5, false);
        assert!((half.rotation_deg - 180.0).abs() < 1e-3);

        let wrap = eval_effect(SymbolEffect::Rotate, 1.25, false);
        assert!((wrap.rotation_deg - 90.0).abs() < 1e-3);

        let reduced = eval_effect(SymbolEffect::Rotate, 0.25, true);
        assert_eq!(reduced, EffectFrame::identity());
    }

    #[test]
    fn morph_clamps_and_dips_scale_only_without_reduced_motion() {
        let m0 = eval_effect(SymbolEffect::Morph(-0.5), 0.0, false);
        assert_eq!(m0.morph_t, 0.0);
        assert!((m0.scale - 1.0).abs() < 1e-5);

        let mid = eval_effect(SymbolEffect::Morph(0.5), 0.0, false);
        assert!((mid.morph_t - 0.5).abs() < 1e-5);
        assert!((mid.scale - 0.92).abs() < 1e-4);

        let m1 = eval_effect(SymbolEffect::Morph(1.8), 0.0, false);
        assert_eq!(m1.morph_t, 1.0);
        assert!((m1.scale - 1.0).abs() < 1e-5);

        let reduced = eval_effect(SymbolEffect::Morph(0.5), 0.0, true);
        assert!((reduced.morph_t - 0.5).abs() < 1e-5);
        assert!(reduced.is_identity_transform());
    }

    #[test]
    fn draw_on_clamps_progress_and_preserves_state_in_reduced_motion() {
        let d0 = eval_effect(SymbolEffect::DrawOn(-0.2), 0.0, false);
        assert_eq!(d0.draw_progress, 0.0);
        assert!(d0.is_identity_transform());

        let d_half = eval_effect(SymbolEffect::DrawOn(0.5), 0.0, true);
        assert!((d_half.draw_progress - 0.5).abs() < 1e-5);
        assert!(d_half.is_identity_transform());

        let d1 = eval_effect(SymbolEffect::DrawOn(2.0), 0.0, false);
        assert_eq!(d1.draw_progress, 1.0);
    }

    #[test]
    fn transform_matrix_preserves_center_and_rotates_clockwise() {
        let f = EffectFrame {
            scale: 1.0,
            rotation_deg: 90.0,
            offset: (0.0, 0.0),
            ..EffectFrame::identity()
        };
        let m = f.transform_matrix((100.0, 50.0), 20.0);
        // Center (100, 50) maps to itself.
        let cx = 100.0 * m[0] + 50.0 * m[2] + m[4];
        let cy = 100.0 * m[1] + 50.0 * m[3] + m[5];
        assert!((cx - 100.0).abs() < 1e-4 && (cy - 50.0).abs() < 1e-4);

        // Point (110, 50) rotates +90 deg clockwise (y-down) to (100, 60).
        let px = 110.0 * m[0] + 50.0 * m[2] + m[4];
        let py = 110.0 * m[1] + 50.0 * m[3] + m[5];
        assert!((px - 100.0).abs() < 1e-4 && (py - 60.0).abs() < 1e-4);
    }

    #[test]
    fn subpath_progress_remaps_and_clamps() {
        assert_eq!(subpath_progress(0.0, 0.2, 0.8), 0.0);
        assert!((subpath_progress(0.5, 0.2, 0.8) - 0.5).abs() < 1e-5);
        assert_eq!(subpath_progress(1.0, 0.2, 0.8), 1.0);
    }

    #[test]
    fn non_finite_inputs_are_safe() {
        let f1 = eval_effect(SymbolEffect::Bounce, f32::NAN, false);
        assert_eq!(f1, EffectFrame::identity());
        let f2 = eval_effect(SymbolEffect::Morph(f32::INFINITY), 0.0, false);
        assert_eq!(f2.morph_t, 0.0);
        let f3 = eval_effect(SymbolEffect::DrawOn(f32::NAN), 0.0, false);
        assert_eq!(f3.draw_progress, 1.0);
    }
}
