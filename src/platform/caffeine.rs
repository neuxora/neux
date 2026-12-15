//! Caffeine (Keep-Awake) service for Neux.
//!
//! Keeps the display and system awake via Win32 `SetThreadExecutionState`
//! (`ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED`) while active,
//! and always restores normal power management (`ES_CONTINUOUS`) when deactivated
//! or dropped.

use std::time::{Duration, Instant};

/// Pure keep-awake state tracking whether Caffeine is active and since when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaffeineState {
    pub active: bool,
    pub since: Option<Instant>,
}

impl CaffeineState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Toggle active state using `Instant::now()` and return the new state.
    pub fn toggle(&mut self) -> bool {
        self.toggle_at(Instant::now())
    }

    /// Deterministic toggle at a supplied timestamp (for testing).
    pub fn toggle_at(&mut self, now: Instant) -> bool {
        let next = !self.active;
        self.set_active_at(next, now);
        next
    }

    /// Set active state using `Instant::now()`.
    /// Calling `set_active(true)` when already active preserves the original start time.
    pub fn set_active(&mut self, active: bool) {
        self.set_active_at(active, Instant::now());
    }

    /// Deterministic `set_active` at a supplied timestamp.
    pub fn set_active_at(&mut self, active: bool, now: Instant) {
        if active {
            if !self.active {
                self.active = true;
                self.since = Some(now);
            } else if self.since.is_none() {
                self.since = Some(now);
            }
        } else {
            self.active = false;
            self.since = None;
        }
    }

    /// Duration spent awake up to `now`, or `None` when inactive.
    pub fn elapsed(&self, now: Instant) -> Option<Duration> {
        if !self.active {
            return None;
        }
        self.since.map(|start| now.saturating_duration_since(start))
    }

    /// Human-readable status label, e.g. `"Awake · <1m"`, `"Awake · 12m"`, `"Awake · 1h 5m"`, or `"Off"`.
    pub fn elapsed_label(&self, now: Instant) -> String {
        let Some(dur) = self.elapsed(now) else {
            return "Off".to_string();
        };
        format_elapsed_label(dur)
    }
}

/// Format an awake duration into a compact Dynamic Island label.
pub fn format_elapsed_label(dur: Duration) -> String {
    let total_mins = dur.as_secs() / 60;
    if total_mins == 0 {
        "Awake · <1m".to_string()
    } else if total_mins < 60 {
        format!("Awake · {total_mins}m")
    } else {
        let hours = total_mins / 60;
        let mins = total_mins % 60;
        if mins == 0 {
            format!("Awake · {hours}h")
        } else {
            format!("Awake · {hours}h {mins}m")
        }
    }
}

/// Apply the native Windows thread execution state.
///
/// - `keep_awake = true`: `ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED`
/// - `keep_awake = false`: `ES_CONTINUOUS` (restores normal display & system sleep)
///
/// Returns `true` if the OS call succeeded.
#[cfg(windows)]
pub fn apply_execution_state(keep_awake: bool) -> bool {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };

    let flags = if keep_awake {
        ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };

    // SAFETY: `SetThreadExecutionState` is a thread-safe Win32 power API taking a bitmask.
    let prev = unsafe { SetThreadExecutionState(flags) };
    prev.0 != 0
}

#[cfg(not(windows))]
pub fn apply_execution_state(_keep_awake: bool) -> bool {
    true
}

/// Stateful Caffeine controller that pairs `CaffeineState` with Win32 `SetThreadExecutionState`.
///
/// Dropping this controller while active automatically clears the keep-awake request
/// (`ES_CONTINUOUS`) so normal sleep behavior is always restored.
#[derive(Debug, Default)]
pub struct CaffeineController {
    state: CaffeineState,
}

impl CaffeineController {
    pub fn new() -> Self {
        Self {
            state: CaffeineState::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    pub fn state(&self) -> &CaffeineState {
        &self.state
    }

    /// Toggle keep-awake mode, apply the OS execution state, and return the new active flag.
    pub fn toggle(&mut self) -> bool {
        let next = self.state.toggle();
        let _ = apply_execution_state(next);
        next
    }

    /// Explicitly enable or disable keep-awake mode and apply the OS execution state.
    pub fn set_active(&mut self, active: bool) {
        let was_active = self.state.is_active();
        self.state.set_active(active);
        if active != was_active {
            let _ = apply_execution_state(active);
        }
    }

    pub fn elapsed_label(&self, now: Instant) -> String {
        self.state.elapsed_label(now)
    }
}

impl Drop for CaffeineController {
    fn drop(&mut self) {
        if self.state.is_active() {
            let _ = apply_execution_state(false);
            self.state.set_active(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_transitions_and_idempotency() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(120);
        let t2 = t0 + Duration::from_secs(300);

        let mut c = CaffeineState::new();
        assert!(!c.is_active());
        assert_eq!(c.since, None);
        assert_eq!(c.elapsed_label(t0), "Off");

        // Toggle on records start timestamp.
        assert!(c.toggle_at(t0));
        assert!(c.is_active());
        assert_eq!(c.since, Some(t0));

        // Calling set_active(true) while already active preserves original timestamp.
        c.set_active_at(true, t1);
        assert!(c.is_active());
        assert_eq!(c.since, Some(t0));
        assert_eq!(c.elapsed(t2), Some(Duration::from_secs(300)));

        // Toggle off clears timestamp.
        assert!(!c.toggle_at(t2));
        assert!(!c.is_active());
        assert_eq!(c.since, None);
        assert_eq!(c.elapsed(t2), None);
        assert_eq!(c.elapsed_label(t2), "Off");

        // Re-enabling sets fresh timestamp.
        c.set_active_at(true, t2);
        assert!(c.is_active());
        assert_eq!(c.since, Some(t2));
    }

    #[test]
    fn elapsed_label_formatting() {
        let t0 = Instant::now();
        let mut c = CaffeineState::new();
        c.set_active_at(true, t0);

        assert_eq!(c.elapsed_label(t0), "Awake · <1m");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(59)), "Awake · <1m");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(60)), "Awake · 1m");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(12 * 60)), "Awake · 12m");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(59 * 60 + 59)), "Awake · 59m");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(60 * 60)), "Awake · 1h");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(65 * 60)), "Awake · 1h 5m");
        assert_eq!(c.elapsed_label(t0 + Duration::from_secs(180 * 60)), "Awake · 3h");
    }

    #[test]
    fn controller_toggle_and_drop_restores_sleep() {
        let mut ctrl = CaffeineController::new();
        assert!(!ctrl.is_active());
        assert!(ctrl.toggle());
        assert!(ctrl.is_active());
        assert_eq!(ctrl.elapsed_label(Instant::now()), "Awake · <1m");
        // Dropping while active must cleanly restore ES_CONTINUOUS without panicking.
        drop(ctrl);
    }
}
