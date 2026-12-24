//! Keyed animation store (design-spec §7). Any element asks `motion.spring(key, target, preset)` and
//! gets its current value; `is_animating()` lets the frame loop sleep when everything settled.
//!
//! All values are *normalized progress* (usually 0..1): callers map them to opacity / scale / px.
//! Usage per frame: `configure` (settings) -> `step(dt)` once -> any number of `spring(..)` reads.
//!
//! `reducedMotion`: every spring becomes a 150 ms linear tween (opacity crossfade only; the layer
//! helper in the compositor additionally drops scale/offset/blur). `fastAnimation`: stiffness x1.4.

use std::collections::HashMap;

/// Spring presets from the spec's motion table. `(stiffness k, damping ratio zeta)`, mass = 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MotionPreset {
    /// Hover "bump" on compact: k=400, zeta=0.7.
    Bump,
    /// Content enter/exit and indicator stretch: k=260, zeta=0.85.
    Content,
    /// Page switch slide+fade: k=260, zeta=0.9.
    Page,
    /// Button press scale 1 <-> 0.90: stiff, light overshoot.
    Press,
    /// Fast critically-damped exit (compact content leaving, ~120 ms).
    Exit,
}

impl MotionPreset {
    pub const fn params(self) -> (f32, f32) {
        match self {
            MotionPreset::Bump => (400.0, 0.7),
            MotionPreset::Content => (260.0, 0.85),
            MotionPreset::Page => (260.0, 0.9),
            MotionPreset::Press => (600.0, 0.8),
            MotionPreset::Exit => (900.0, 1.0),
        }
    }
}

/// Duration of the reduced-motion linear tween.
pub const REDUCED_TWEEN_SECS: f32 = 0.15;
/// Stiffness multiplier for `appearance.fastAnimation`.
pub const FAST_STIFFNESS: f32 = 1.4;

const EPS_POS: f32 = 0.001;
const EPS_VEL: f32 = 0.003;
const MAX_SUBSTEP: f32 = 0.004;

#[derive(Debug, Clone)]
struct Entry {
    value: f32,
    target: f32,
    velocity: f32,
    k: f32,
    zeta: f32,
    /// Seconds before the spring starts moving after a target change.
    delay_left: f32,
    /// Value at the last target change (reduced-motion tween start).
    from: f32,
}

impl Entry {
    fn settled(&self) -> bool {
        self.delay_left <= 0.0
            && self.velocity.abs() < EPS_VEL
            && (self.target - self.value).abs() < EPS_POS
    }
}

#[derive(Debug, Default)]
pub struct Motion {
    map: HashMap<String, Entry>,
    reduced: bool,
    fast: bool,
}

impl Motion {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply `appearance.reducedMotion` / `appearance.fastAnimation`.
    pub fn configure(&mut self, reduced: bool, fast: bool) {
        self.reduced = reduced;
        self.fast = fast;
    }

    pub fn reduced(&self) -> bool {
        self.reduced
    }

    /// Advance every entry by `dt` seconds (call once per frame).
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        let (reduced, fast) = (self.reduced, self.fast);
        for e in self.map.values_mut() {
            step_entry(e, dt, reduced, fast);
        }
    }

    /// Register `target` for `key` (first use starts *at* the target) and return the current value.
    pub fn spring(&mut self, key: &str, target: f32, preset: MotionPreset) -> f32 {
        self.spring_delayed(key, target, preset, 0.0)
    }

    /// Like [`Motion::spring`]; when the target changes the movement starts after `delay_secs`.
    pub fn spring_delayed(
        &mut self,
        key: &str,
        target: f32,
        preset: MotionPreset,
        delay_secs: f32,
    ) -> f32 {
        let (k, zeta) = preset.params();
        let e = match self.map.get_mut(key) {
            Some(e) => e,
            None => {
                self.map.insert(
                    key.to_string(),
                    Entry {
                        value: target,
                        target,
                        velocity: 0.0,
                        k,
                        zeta,
                        delay_left: 0.0,
                        from: target,
                    },
                );
                return target;
            }
        };
        if (e.target - target).abs() > f32::EPSILON {
            e.target = target;
            e.from = e.value;
            e.delay_left = delay_secs.max(0.0);
        }
        e.k = k;
        e.zeta = zeta;
        e.value
    }

    /// Current value without touching the target (0 for unknown keys).
    pub fn value(&self, key: &str) -> f32 {
        self.map.get(key).map_or(0.0, |e| e.value)
    }

    /// Jump `key` to `v` (target = v). Creates the entry if needed.
    pub fn snap(&mut self, key: &str, v: f32) {
        let e = self.map.entry(key.to_string()).or_insert(Entry {
            value: v,
            target: v,
            velocity: 0.0,
            k: 260.0,
            zeta: 0.85,
            delay_left: 0.0,
            from: v,
        });
        e.value = v;
        e.target = v;
        e.from = v;
        e.velocity = 0.0;
        e.delay_left = 0.0;
    }

    /// Add velocity (units/s) to a key, e.g. for a press "thump".
    pub fn kick(&mut self, key: &str, velocity: f32) {
        if let Some(e) = self.map.get_mut(key) {
            e.velocity += velocity;
        }
    }

    /// True while any entry is moving or waiting on its delay (keeps the frame loop alive).
    pub fn is_animating(&self) -> bool {
        self.map.values().any(|e| !e.settled())
    }

    /// Like [`Motion::is_animating`], ignoring the equalizer and music pulse: those chase the audio
    /// for as long as a song plays, and must not hold the frame loop at its transition rate.
    pub fn is_transitioning(&self) -> bool {
        self.map
            .iter()
            .any(|(key, e)| !e.settled() && !key.starts_with("c.eq") && !key.starts_with("pulse_"))
    }
}

fn step_entry(e: &mut Entry, dt: f32, reduced: bool, fast: bool) {
    if e.settled() {
        e.value = e.target;
        e.velocity = 0.0;
        return;
    }
    let mut dt = dt;
    if e.delay_left > 0.0 {
        let used = dt.min(e.delay_left);
        e.delay_left -= used;
        dt -= used;
        if e.delay_left > 0.0 || dt <= 0.0 {
            return;
        }
    }
    if reduced {
        let span = (e.target - e.from).abs().max(EPS_POS);
        let step = span / REDUCED_TWEEN_SECS * dt;
        let d = e.target - e.value;
        e.value = if d.abs() <= step { e.target } else { e.value + step * d.signum() };
        e.velocity = 0.0;
        return;
    }
    let k = e.k * if fast { FAST_STIFFNESS } else { 1.0 };
    let c = 2.0 * e.zeta * k.sqrt();
    let mut remaining = dt;
    while remaining > 0.0 {
        let h = remaining.min(MAX_SUBSTEP);
        let accel = -k * (e.value - e.target) - c * e.velocity;
        e.velocity += accel * h;
        e.value += e.velocity * h;
        remaining -= h;
    }
    if e.velocity.abs() < EPS_VEL && (e.target - e.value).abs() < EPS_POS {
        e.value = e.target;
        e.velocity = 0.0;
    }
}

// ---- Page transitions (design-spec §7: slide 24 px + fade) ----

/// Horizontal slide distance of the outgoing / incoming page.
pub const PAGE_SLIDE_PX: f32 = 24.0;

/// Direction of a page change: +1 = forward (content moves left), -1 = backward, 0 = none.
pub fn page_dir(prev: usize, next: usize) -> i32 {
    (next as i32 - prev as i32).signum()
}

/// Next page index when stepping by `dir` (+1 / -1) with wrap-around.
pub fn page_step(cur: usize, dir: i32, count: usize) -> usize {
    let n = count.max(1) as i32;
    (((cur as i32 + dir) % n + n) % n) as usize
}

/// `(outgoing_dx, outgoing_alpha, incoming_dx, incoming_alpha)` for progress `t` (0..1) and `dir`.
pub fn page_offsets(t: f32, dir: i32) -> (f32, f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let d = dir.signum() as f32;
    // Old page is mostly gone before the new one is readable, so the two never overprint.
    let ease = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    (-d * PAGE_SLIDE_PX * t, 1.0 - ease(t / 0.5), d * PAGE_SLIDE_PX * (1.0 - t), ease((t - 0.25) / 0.75))
}

// ---- F6 liquid transitions ----

/// Peak width overshoot / height dip of the shell squash-and-stretch between compact layouts.
pub const LIQUID_DW: f32 = 0.06;
pub const LIQUID_DH: f32 = -0.08;
/// Peak blur radius (px) of the content dissolve.
pub const LIQUID_BLUR: f32 = 6.0;

/// Shell `(dw_frac, dh_frac)` for liquid progress `p` (0 = just changed, 1 = rest): a bell that
/// peaks mid-transition and is exactly zero at both ends. `p` is the output of a spring, so the
/// settle is spring-shaped, not a hard keyframe.
pub fn liquid_offsets(p: f32) -> (f32, f32) {
    let b = (p.clamp(0.0, 1.0) * std::f32::consts::PI).sin().max(0.0);
    (LIQUID_DW * b, LIQUID_DH * b)
}

// ---- Alert card choreography: progress from the seconds a card has been on screen ----

/// Card time that stands for "everything settled" (used under reduced motion).
pub const CARD_SETTLED: f32 = 60.0;

/// Ease-out progress 0 -> 1 that starts after `delay` and takes `dur` seconds.
pub fn enter(t: f32, delay: f32, dur: f32) -> f32 {
    let x = ((t - delay) / dur).clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// Springy progress 0 -> 1 with one ~11% overshoot, at rest about a second after `delay`.
pub fn spring_in(t: f32, delay: f32) -> f32 {
    let x = (t - delay).max(0.0);
    1.0 - (-5.5 * x).exp() * (8.0 * x).cos()
}

/// Soft swell (0..=1) that repeats every 1.8 s and dies out while the card is up.
pub fn swell(t: f32) -> f32 {
    let t = t.max(0.0);
    (0.5 - 0.5 * (t * std::f32::consts::TAU / 1.8).cos()) * (-0.35 * t).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_choreography_starts_hidden_and_settles() {
        for f in [|t| enter(t, 0.1, 0.5), |t| spring_in(t, 0.1)] as [fn(f32) -> f32; 2] {
            assert!(f(0.0).abs() < 1e-5 && f(0.1).abs() < 1e-5);
            assert!((f(CARD_SETTLED) - 1.0).abs() < 1e-3);
        }
        let peak = (0..200).map(|i| spring_in(i as f32 / 100.0, 0.0)).fold(0.0, f32::max);
        assert!(peak > 1.05 && peak < 1.2, "peak={peak}");
        assert!(swell(0.9) > 0.6 && swell(0.0) < 1e-5 && swell(CARD_SETTLED) < 1e-3);
    }

    #[test]
    fn liquid_zero_at_ends_and_bounded_peak() {
        assert_eq!(liquid_offsets(1.0).0.abs() < 1e-5, true);
        assert!(liquid_offsets(1.0).1.abs() < 1e-5);
        assert!(liquid_offsets(0.0).0.abs() < 1e-5 && liquid_offsets(0.0).1.abs() < 1e-5);
        let (dw, dh) = liquid_offsets(0.5);
        assert!((dw - LIQUID_DW).abs() < 1e-5 && (dh - LIQUID_DH).abs() < 1e-5);
        for i in -10..=30 {
            let (w, h) = liquid_offsets(i as f32 / 20.0);
            assert!((0.0..=LIQUID_DW + 1e-5).contains(&w) && (LIQUID_DH - 1e-5..=0.0).contains(&h));
        }
    }

    fn run(m: &mut Motion, secs: f32) {
        let mut t = 0.0;
        while t < secs {
            m.step(1.0 / 120.0);
            t += 1.0 / 120.0;
        }
    }

    #[test]
    fn first_use_starts_at_target_and_is_idle() {
        let mut m = Motion::new();
        assert_eq!(m.spring("a", 1.0, MotionPreset::Content), 1.0);
        assert!(!m.is_animating());
    }

    #[test]
    fn audio_springs_animate_without_counting_as_a_transition() {
        let mut m = Motion::new();
        for target in [0.0, 1.0] {
            m.spring("c.eq0", target, MotionPreset::Press);
            m.spring("pulse_lvl", target, MotionPreset::Content);
        }
        assert!(m.is_animating() && !m.is_transitioning());
        m.spring("bump", 0.0, MotionPreset::Bump);
        m.spring("bump", 1.0, MotionPreset::Bump);
        assert!(m.is_transitioning());
    }

    #[test]
    fn spring_settles_on_target_and_stops_animating() {
        let mut m = Motion::new();
        m.spring("a", 0.0, MotionPreset::Content);
        m.spring("a", 1.0, MotionPreset::Content);
        assert!(m.is_animating());
        run(&mut m, 2.0);
        assert_eq!(m.value("a"), 1.0);
        assert!(!m.is_animating());
    }

    #[test]
    fn bump_overshoots_but_page_is_nearly_critical() {
        let mut m = Motion::new();
        m.spring("b", 0.0, MotionPreset::Bump);
        m.spring("b", 1.0, MotionPreset::Bump);
        let mut peak = 0.0f32;
        for _ in 0..240 {
            m.step(1.0 / 120.0);
            peak = peak.max(m.value("b"));
        }
        assert!(peak > 1.02, "zeta 0.7 should overshoot, peak={peak}");
        assert!(peak < 1.2);
    }

    #[test]
    fn delay_holds_value_then_moves() {
        let mut m = Motion::new();
        m.spring("d", 0.0, MotionPreset::Content);
        m.spring_delayed("d", 1.0, MotionPreset::Content, 0.09);
        run(&mut m, 0.08);
        assert_eq!(m.value("d"), 0.0);
        assert!(m.is_animating(), "pending delay keeps the loop alive");
        run(&mut m, 0.1);
        assert!(m.value("d") > 0.0);
    }

    #[test]
    fn reduced_motion_is_a_150ms_linear_tween_without_overshoot() {
        let mut m = Motion::new();
        m.configure(true, false);
        m.spring("r", 0.0, MotionPreset::Bump);
        m.spring("r", 1.0, MotionPreset::Bump);
        run(&mut m, 0.075);
        let half = m.value("r");
        assert!((half - 0.5).abs() < 0.1, "half={half}");
        run(&mut m, 0.1);
        assert_eq!(m.value("r"), 1.0);
        assert!(!m.is_animating());
    }

    #[test]
    fn fast_animation_settles_sooner() {
        let time_to_90 = |fast: bool| {
            let mut m = Motion::new();
            m.configure(false, fast);
            m.spring("f", 0.0, MotionPreset::Page);
            m.spring("f", 1.0, MotionPreset::Page);
            let mut t = 0.0;
            while m.value("f") < 0.9 && t < 3.0 {
                m.step(1.0 / 240.0);
                t += 1.0 / 240.0;
            }
            t
        };
        assert!(time_to_90(true) < time_to_90(false));
    }

    #[test]
    fn page_direction_and_offsets() {
        assert_eq!(page_dir(0, 3), 1);
        assert_eq!(page_dir(3, 0), -1);
        assert_eq!(page_dir(2, 2), 0);
        assert_eq!(page_step(0, -1, 8), 7);
        assert_eq!(page_step(7, 1, 8), 0);
        let (odx, oa, idx, ia) = page_offsets(0.0, 1);
        assert_eq!((odx, oa, idx, ia), (0.0, 1.0, PAGE_SLIDE_PX, 0.0));
        let (odx, oa, idx, ia) = page_offsets(1.0, 1);
        assert_eq!((odx, oa, idx, ia), (-PAGE_SLIDE_PX, 0.0, 0.0, 1.0));
        let (odx, _, idx, _) = page_offsets(0.5, -1);
        assert_eq!((odx, idx), (PAGE_SLIDE_PX * 0.5, -PAGE_SLIDE_PX * 0.5));
        for i in 0..=20 {
            let (_, oa, _, ia) = page_offsets(i as f32 / 20.0, 1);
            assert!(oa.min(ia) < 0.35, "pages overprint at t={}", i as f32 / 20.0);
        }
    }
}
