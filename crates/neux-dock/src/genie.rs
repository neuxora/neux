//! macOS Genie minimize/restore animation controller for Neux Dock.
//!
//! Drives `neux_glass_wgpu::GenieFrame` uniforms for `genie_warp.wgsl` using a
//! sub-stepped damped harmonic oscillator spring. Once all active window jobs
//! settle, `step()` returns an empty list immediately so idle CPU usage is 0%.

use neux_glass_wgpu::GenieFrame;

use crate::DockEdge;

/// Direction of a Genie mesh warp animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenieDirection {
    /// Window collapses into its dock icon (`progress: 0.0 -> 1.0`, `direction: +1.0`).
    Minimize,
    /// Window emerges from its dock icon (`progress: 1.0 -> 0.0`, `direction: -1.0`).
    Restore,
}

impl GenieDirection {
    pub const fn as_f32(self) -> f32 {
        match self {
            Self::Minimize => 1.0,
            Self::Restore => -1.0,
        }
    }

    pub const fn target_progress(self) -> f32 {
        match self {
            Self::Minimize => 1.0,
            Self::Restore => 0.0,
        }
    }
}

/// Map `DockEdge` to the WGSL uniform edge index (`0=Bottom, 1=Top, 2=Left, 3=Right`).
pub const fn dock_edge_index(edge: DockEdge) -> u32 {
    match edge {
        DockEdge::Bottom => 0,
        DockEdge::Top => 1,
        DockEdge::Left => 2,
        DockEdge::Right => 3,
    }
}

/// Active spring-driven Genie animation for one window.
#[derive(Debug, Clone)]
pub struct GenieJob {
    pub hwnd: isize,
    pub direction: GenieDirection,
    pub dock_edge: DockEdge,
    pub source_rect: [f32; 4],
    pub target_rect: [f32; 4],
    progress: f32,
    velocity: f32,
    stiffness: f32,
    damping: f32,
}

impl GenieJob {
    const STIFFNESS: f32 = 260.0;
    const DAMPING: f32 = 31.5;
    const MAX_SUBSTEP: f32 = 0.004;
    const POS_EPS: f32 = 0.001;
    const VEL_EPS: f32 = 0.002;

    fn new(
        hwnd: isize,
        direction: GenieDirection,
        source_rect: [f32; 4],
        target_rect: [f32; 4],
        dock_edge: DockEdge,
        initial_progress: f32,
        initial_velocity: f32,
    ) -> Self {
        Self {
            hwnd,
            direction,
            dock_edge,
            source_rect,
            target_rect,
            progress: initial_progress.clamp(0.0, 1.0),
            velocity: initial_velocity,
            stiffness: Self::STIFFNESS,
            damping: Self::DAMPING,
        }
    }

    pub fn progress(&self) -> f32 {
        self.progress.clamp(0.0, 1.0)
    }

    pub fn is_settled(&self) -> bool {
        let target = self.direction.target_progress();
        self.velocity.abs() < Self::VEL_EPS && (target - self.progress).abs() < Self::POS_EPS
    }

    fn step(&mut self, dt_secs: f32, reduced_motion: bool) {
        let target = self.direction.target_progress();
        if reduced_motion {
            self.progress = target;
            self.velocity = 0.0;
            return;
        }
        if self.is_settled() {
            self.progress = target;
            self.velocity = 0.0;
            return;
        }

        let mut remaining = dt_secs.clamp(0.0, 0.05);
        while remaining > 0.0 {
            let h = remaining.min(Self::MAX_SUBSTEP);
            let disp = self.progress - target;
            let accel = -self.stiffness * disp - self.damping * self.velocity;
            self.velocity += accel * h;
            self.progress += self.velocity * h;
            remaining -= h;
        }

        self.progress = self.progress.clamp(0.0, 1.0);
        if self.is_settled() {
            self.progress = target;
            self.velocity = 0.0;
        }
    }

    /// Build the 48-byte WGSL uniform payload for `genie_warp.wgsl`.
    pub fn to_frame(&self) -> GenieFrame {
        GenieFrame {
            progress: self.progress(),
            direction: self.direction.as_f32(),
            dock_edge: dock_edge_index(self.dock_edge),
            _pad0: 0,
            source_rect: self.source_rect,
            target_rect: self.target_rect,
        }
    }
}

/// Controller managing active macOS Genie minimize/restore animations.
#[derive(Debug, Default)]
pub struct GenieAnimator {
    enabled: bool,
    reduced_motion: bool,
    jobs: Vec<GenieJob>,
}

impl GenieAnimator {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            reduced_motion: false,
            jobs: Vec::new(),
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.jobs.clear();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Returns `true` only while at least one Genie warp job is actively animating.
    pub fn is_animating(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub fn active_count(&self) -> usize {
        self.jobs.len()
    }

    /// Start (or smoothly reverse) a Genie minimize animation for `hwnd`.
    pub fn trigger_minimize(
        &mut self,
        hwnd: isize,
        source_rect: [f32; 4],
        target_rect: [f32; 4],
        dock_edge: DockEdge,
    ) {
        self.trigger(hwnd, GenieDirection::Minimize, source_rect, target_rect, dock_edge);
    }

    /// Start (or smoothly reverse) a Genie restore animation for `hwnd`.
    pub fn trigger_restore(
        &mut self,
        hwnd: isize,
        source_rect: [f32; 4],
        target_rect: [f32; 4],
        dock_edge: DockEdge,
    ) {
        self.trigger(hwnd, GenieDirection::Restore, source_rect, target_rect, dock_edge);
    }

    fn trigger(
        &mut self,
        hwnd: isize,
        direction: GenieDirection,
        source_rect: [f32; 4],
        target_rect: [f32; 4],
        dock_edge: DockEdge,
    ) {
        if !self.enabled || hwnd == 0 {
            return;
        }
        let default_start = match direction {
            GenieDirection::Minimize => 0.0,
            GenieDirection::Restore => 1.0,
        };
        let (start_p, start_v) = if let Some(pos) = self.jobs.iter().position(|j| j.hwnd == hwnd) {
            let prev = self.jobs.remove(pos);
            (prev.progress(), prev.velocity)
        } else {
            (default_start, 0.0)
        };
        self.jobs.push(GenieJob::new(
            hwnd,
            direction,
            source_rect,
            target_rect,
            dock_edge,
            start_p,
            start_v,
        ));
    }

    /// Advance all active Genie jobs by `dt_secs` and return `(hwnd, GenieFrame)` payloads
    /// for `genie_warp.wgsl`. Settled jobs are pruned immediately so idle CPU usage is 0%.
    pub fn step(&mut self, dt_secs: f32) -> Vec<(isize, GenieFrame)> {
        if self.jobs.is_empty() {
            return Vec::new();
        }
        let mut frames = Vec::with_capacity(self.jobs.len());
        for job in &mut self.jobs {
            job.step(dt_secs, self.reduced_motion);
            frames.push((job.hwnd, job.to_frame()));
        }
        self.jobs.retain(|j| !j.is_settled());
        frames
    }

    pub fn cancel(&mut self, hwnd: isize) {
        self.jobs.retain(|j| j.hwnd != hwnd);
    }

    pub fn clear(&mut self) {
        self.jobs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimize_and_restore_converge_and_settle_to_zero_cpu() {
        let mut anim = GenieAnimator::new(true);
        let src = [100.0, 80.0, 900.0, 640.0];
        let dst = [920.0, 1020.0, 56.0, 56.0];
        anim.trigger_minimize(42, src, dst, DockEdge::Bottom);
        assert!(anim.is_animating());

        let mut prev_p = -1.0_f32;
        let mut steps = 0;
        while anim.is_animating() && steps < 240 {
            let frames = anim.step(1.0 / 60.0);
            assert_eq!(frames.len(), 1);
            let (hwnd, frame) = frames[0];
            assert_eq!(hwnd, 42);
            assert_eq!(frame.direction, 1.0);
            assert_eq!(frame.dock_edge, 0);
            assert!(frame.progress >= prev_p - 1e-4);
            prev_p = frame.progress;
            steps += 1;
        }
        assert!(!anim.is_animating(), "minimize should settle within 4s");
        assert!((prev_p - 1.0).abs() < 1e-3);
        assert!(anim.step(1.0 / 60.0).is_empty());

        // Restore runs 1.0 -> 0.0 with direction == -1.0.
        anim.trigger_restore(42, src, dst, DockEdge::Right);
        let mut last_p = 2.0_f32;
        steps = 0;
        while anim.is_animating() && steps < 240 {
            let frames = anim.step(1.0 / 60.0);
            let (_, frame) = frames[0];
            assert_eq!(frame.direction, -1.0);
            assert_eq!(frame.dock_edge, 3);
            last_p = frame.progress;
            steps += 1;
        }
        assert!(!anim.is_animating());
        assert!(last_p < 1e-3);
    }

    #[test]
    fn mid_flight_reversal_preserves_continuity() {
        let mut anim = GenieAnimator::new(true);
        let src = [0.0, 0.0, 800.0, 600.0];
        let dst = [400.0, 1000.0, 56.0, 56.0];
        anim.trigger_minimize(7, src, dst, DockEdge::Bottom);
        let mut mid_p = 0.0;
        for _ in 0..8 {
            let f = anim.step(1.0 / 60.0);
            mid_p = f[0].1.progress;
        }
        assert!(mid_p > 0.1 && mid_p < 0.95);

        anim.trigger_restore(7, src, dst, DockEdge::Bottom);
        assert_eq!(anim.active_count(), 1);
        let next = anim.step(1.0 / 60.0);
        assert!((next[0].1.progress - mid_p).abs() < 0.25);
        assert_eq!(next[0].1.direction, -1.0);
    }

    #[test]
    fn reduced_motion_and_disabled_modes() {
        let mut anim = GenieAnimator::new(false);
        anim.trigger_minimize(1, [0.0; 4], [0.0; 4], DockEdge::Top);
        assert!(!anim.is_animating());

        anim.set_enabled(true);
        anim.set_reduced_motion(true);
        anim.trigger_minimize(1, [0.0; 4], [0.0; 4], DockEdge::Left);
        let frames = anim.step(1.0 / 60.0);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1.progress, 1.0);
        assert_eq!(frames[0].1.dock_edge, 2);
        assert!(!anim.is_animating());
    }
}
