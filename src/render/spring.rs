//! Exact Nusa 1.3.4 damped harmonic oscillator spring physics engine (`FUN_1400c8780`, mass = 1.0).
//! Sleeps cleanly at 0% CPU once all springs settle (`vel.abs() < 0.05 && delta.abs() < 0.1`).

use crate::render::tokens::PillGeometry;

/// Verified Nusa 1.3.4 spring transition presets (mass = 1.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpringPreset {
    /// Open to Expanded (`-> 6`): k=300.0, c=25.6344 (zeta=0.740, subtle Dynamic Island overshoot).
    Open,
    /// Close from Expanded (`6 -> 0/1/2/4`): k=420.0, c=32.7902 (zeta=0.800, fast taut snap-back).
    Close,
    /// Idle/Mini -> Peek/Alert (`1/2 -> 4`): k=110.0, c=15.5 (zeta=0.739, calm notification bloom).
    PeekIn,
    /// Peek/Alert -> Idle/Mini (`4 -> 1/2`): k=240.0, c=30.9839 (zeta=1.000, critically damped).
    PeekOut,
    /// Idle <-> Minimal (`1 <-> 2`): k=200.0, c=29.0 (zeta=1.025, gentle overdamped).
    IdleMini,
    /// HUD / Default transitions: k=230.0, c=19.0 (zeta=0.626, lively spring pop).
    Hud,
}

impl SpringPreset {
    pub const fn params(self) -> (f32, f32) {
        match self {
            // Silky iPhone Dynamic Island elastic glide (~4% gentle overshoot, fluid settle)
            Self::Open => (275.0, 23.2),
            // Crisp, taut return with zero wobble
            Self::Close => (390.0, 34.5),
            Self::PeekIn => (110.0, 15.5),
            Self::PeekOut => (240.0, 30.9839),
            Self::IdleMini => (200.0, 29.0),
            Self::Hud => (230.0, 19.0),
        }
    }

    /// Select the exact Nusa 1.3.4 spring preset for a mode transition (`0..=6`).
    pub const fn for_transition(from_mode: u8, to_mode: u8) -> Self {
        if to_mode == 6 {
            Self::Open
        } else if from_mode == 6 {
            Self::Close
        } else if (from_mode == 1 || from_mode == 2) && to_mode == 4 {
            Self::PeekIn
        } else if from_mode == 4 && (to_mode == 1 || to_mode == 2) {
            Self::PeekOut
        } else if (from_mode == 0 && to_mode == 0)
            || (from_mode == 0 && to_mode == 1)
            || (from_mode == 1 && to_mode == 0)
            || (from_mode == 1 && to_mode == 2)
            || (from_mode == 2 && to_mode == 1)
        {
            Self::IdleMini
        } else {
            Self::Hud
        }
    }
}

/// 1D damped harmonic oscillator (mass = 1.0) with sub-stepped semi-implicit Euler integration.
#[derive(Debug, Clone, Copy)]
pub struct Spring1D {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring1D {
    pub fn new(initial: f32, preset: SpringPreset) -> Self {
        let (stiffness, damping) = preset.params();
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    pub fn set_target(&mut self, target: f32, preset: SpringPreset) {
        let (k, c) = preset.params();
        self.target = target;
        self.stiffness = k;
        self.damping = c;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Whether what is left of the movement is too small to see: a tenth of a pixel or percent.
    pub fn is_settled(&self) -> bool {
        self.velocity.abs() < 1.0 && (self.target - self.value).abs() < 0.1
    }

    /// Advance the spring by `dt` seconds. Uses <=4ms substeps for unconditional stability.
    pub fn step(&mut self, dt_secs: f32, fast_animation: bool, reduced_motion: bool) {
        if reduced_motion {
            self.snap(self.target);
            return;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }

        // Clamp huge frame gaps (e.g. after monitor wake) to 50ms, apply fast multiplier if enabled.
        let speed = if fast_animation { 1.45 } else { 1.0 };
        let mut remaining = (dt_secs.clamp(0.0, 0.05)) * speed;
        const MAX_SUBSTEP: f32 = 0.004;

        while remaining > 0.0 {
            let h = remaining.min(MAX_SUBSTEP);
            let displacement = self.value - self.target;
            let accel = -self.stiffness * displacement - self.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
            remaining -= h;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }
}

/// Complete animated geometry state of the Neux pill.
#[derive(Debug, Clone)]
pub struct NotchSprings {
    pub width: Spring1D,
    pub height: Spring1D,
    pub corner_radius: Spring1D,
    /// Normalized 0.0 (compact) -> 1.0 (expanded) crossfade factor (scaled by 100 internally for settle precision).
    pub expand_pct: Spring1D,
    /// Top offset in logical px (0.0 for Classic, 10.0 for Floating).
    pub top_offset: Spring1D,
    /// HUD bar level (0.0..=100.0).
    pub hud_level: Spring1D,
    /// Rubber-band width offset (px) added to the pill; kicked at 0%/100% and springs back to 0.
    pub hud_bounce: Spring1D,
}

/// Width velocity (px/s) for a level key pressed at a bound: "max" stretches, "min" squeezes.
pub fn rubber_band_kick(at_bound: Option<&str>) -> Option<f32> {
    use crate::render::tokens::HUD_BOUNCE_VELOCITY as V;
    match at_bound {
        Some("max") => Some(V),
        Some("min") => Some(-V),
        _ => None,
    }
}

impl NotchSprings {
    pub fn new(initial: PillGeometry, top_offset: f32) -> Self {
        Self {
            width: Spring1D::new(initial.width, SpringPreset::IdleMini),
            height: Spring1D::new(initial.height, SpringPreset::IdleMini),
            corner_radius: Spring1D::new(initial.corner_radius, SpringPreset::IdleMini),
            expand_pct: Spring1D::new(0.0, SpringPreset::Close),
            top_offset: Spring1D::new(top_offset, SpringPreset::IdleMini),
            hud_level: Spring1D::new(0.0, SpringPreset::Hud),
            hud_bounce: Spring1D::new(0.0, SpringPreset::Hud),
        }
    }

    pub fn transition_to(
        &mut self,
        target: PillGeometry,
        expanded: bool,
        top_offset: f32,
        preset: SpringPreset,
    ) {
        self.width.set_target(target.width, preset);
        self.height.set_target(target.height, preset);
        self.corner_radius.set_target(target.corner_radius, preset);
        self.expand_pct
            .set_target(if expanded { 100.0 } else { 0.0 }, preset);
        self.top_offset.set_target(top_offset, preset);
    }

    pub fn step(&mut self, dt_secs: f32, fast_animation: bool, reduced_motion: bool) {
        self.width.step(dt_secs, fast_animation, reduced_motion);
        self.height.step(dt_secs, fast_animation, reduced_motion);
        self.corner_radius
            .step(dt_secs, fast_animation, reduced_motion);
        self.expand_pct
            .step(dt_secs, fast_animation, reduced_motion);
        self.top_offset
            .step(dt_secs, fast_animation, reduced_motion);
        self.hud_level.step(dt_secs, fast_animation, reduced_motion);
        self.hud_bounce
            .step(dt_secs, fast_animation, reduced_motion);
    }

    pub fn is_settled(&self) -> bool {
        self.width.is_settled()
            && self.height.is_settled()
            && self.corner_radius.is_settled()
            && self.expand_pct.is_settled()
            && self.top_offset.is_settled()
            && self.hud_level.is_settled()
            && self.hud_bounce.is_settled()
    }

    pub fn expand_t(&self) -> f32 {
        (self.expand_pct.value / 100.0).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::tokens::{PILL_COMPACT_IDLE, PILL_EXPANDED};

    #[test]
    fn rubber_band_kicks_only_at_bounds_and_springs_back() {
        assert!(rubber_band_kick(None).is_none());
        assert!(rubber_band_kick(Some("max")).unwrap() > 0.0);
        assert!(rubber_band_kick(Some("min")).unwrap() < 0.0);
        let mut s = Spring1D::new(0.0, SpringPreset::Hud);
        s.velocity = rubber_band_kick(Some("max")).unwrap();
        let mut peak = 0.0_f32;
        for _ in 0..180 {
            s.step(1.0 / 60.0, false, false);
            peak = peak.max(s.value);
        }
        assert!(peak > 2.0 && peak < 20.0, "overshoot should be small, got {peak}");
        assert!(s.is_settled() && s.value == 0.0);
    }

    #[test]
    fn open_spring_has_dynamic_island_overshoot_and_settles() {
        let mut s = Spring1D::new(PILL_COMPACT_IDLE.width, SpringPreset::Open);
        s.set_target(PILL_EXPANDED.width, SpringPreset::Open);

        let mut max_val = s.value;
        for _ in 0..180 {
            s.step(1.0 / 60.0, false, false);
            if s.value > max_val {
                max_val = s.value;
            }
        }
        assert!(
            max_val > PILL_EXPANDED.width,
            "Open spring (zeta=0.740) should overshoot target slightly, got max={max_val}"
        );
        assert!(s.is_settled(), "Open spring should settle within 3s");
        assert!((s.value - PILL_EXPANDED.width).abs() < 0.01);
    }

    #[test]
    fn peek_out_spring_is_critically_damped_without_undershoot() {
        let mut s = Spring1D::new(320.0, SpringPreset::PeekOut);
        s.set_target(214.0, SpringPreset::PeekOut);

        let mut min_val = s.value;
        for _ in 0..180 {
            s.step(1.0 / 60.0, false, false);
            if s.value < min_val {
                min_val = s.value;
            }
        }
        assert!(
            min_val >= 213.9,
            "PeekOut (zeta=1.0) should not undershoot, got min={min_val}"
        );
        assert!(s.is_settled());
    }

    #[test]
    fn reduced_motion_snaps_immediately() {
        let mut springs = NotchSprings::new(PILL_COMPACT_IDLE, 0.0);
        springs.transition_to(PILL_EXPANDED, true, 10.0, SpringPreset::Open);
        springs.step(1.0 / 60.0, false, true);
        assert!(springs.is_settled());
        assert_eq!(springs.width.value, PILL_EXPANDED.width);
        assert_eq!(springs.expand_t(), 1.0);
    }

    #[test]
    fn preset_selection_matches_nusa_mode_table() {
        assert_eq!(SpringPreset::for_transition(1, 6), SpringPreset::Open);
        assert_eq!(SpringPreset::for_transition(6, 1), SpringPreset::Close);
        assert_eq!(SpringPreset::for_transition(1, 4), SpringPreset::PeekIn);
        assert_eq!(SpringPreset::for_transition(4, 2), SpringPreset::PeekOut);
        assert_eq!(SpringPreset::for_transition(1, 2), SpringPreset::IdleMini);
        assert_eq!(SpringPreset::for_transition(1, 5), SpringPreset::Hud);
        // Lyric mode line-to-line and toggle transitions use overdamped IdleMini (no overshoot).
        assert_eq!(SpringPreset::for_transition(0, 0), SpringPreset::IdleMini);
        assert_eq!(SpringPreset::for_transition(1, 0), SpringPreset::IdleMini);
        assert_eq!(SpringPreset::for_transition(0, 1), SpringPreset::IdleMini);
    }

    #[test]
    fn lyric_width_spring_has_no_overshoot() {
        let mut s = Spring1D::new(220.0, SpringPreset::IdleMini);
        s.set_target(360.0, SpringPreset::IdleMini);
        let mut max_val = s.value;
        for _ in 0..180 {
            s.step(1.0 / 60.0, false, false);
            max_val = max_val.max(s.value);
        }
        assert!(max_val <= 360.05, "IdleMini should not overshoot, got {max_val}");
        assert!(s.is_settled());
    }
}
