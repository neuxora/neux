//! Compact-island gestures (F7): pure classification + rubber-band nudge. No Win32 here.

/// Minimum horizontal travel (logical px) for a swipe.
pub const SWIPE_MIN_PX: f32 = 28.0;
/// Press-and-hold duration.
pub const HOLD_MS: u32 = 550;
/// Max pointer travel (logical px) that still counts as "not moved" for a hold.
pub const HOLD_SLOP_PX: f32 = 4.0;
/// Max visual nudge of the island while dragging.
pub const NUDGE_MAX_PX: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    SwipeLeft,
    SwipeRight,
    Hold,
    Tap,
}

/// `dx`/`dy`: release minus press (logical px); `moved_max`: farthest distance from the press point
/// seen during the gesture.
pub fn classify_gesture(dx: f32, dy: f32, held_ms: u32, moved_max: f32) -> Gesture {
    if dx.abs() >= SWIPE_MIN_PX && dx.abs() > 1.5 * dy.abs() {
        return if dx < 0.0 { Gesture::SwipeLeft } else { Gesture::SwipeRight };
    }
    if held_ms >= HOLD_MS && moved_max <= HOLD_SLOP_PX {
        return Gesture::Hold;
    }
    Gesture::Tap
}

/// Rubber-band falloff: follows the drag at first, saturates at `NUDGE_MAX_PX`.
pub fn rubber_nudge(dx: f32) -> f32 {
    NUDGE_MAX_PX * (dx / 36.0).tanh()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipes() {
        assert_eq!(classify_gesture(-30.0, 5.0, 100, 30.0), Gesture::SwipeLeft);
        assert_eq!(classify_gesture(28.0, 0.0, 100, 28.0), Gesture::SwipeRight);
        assert_eq!(classify_gesture(27.0, 0.0, 100, 27.0), Gesture::Tap);
        // too diagonal: |dx| must exceed 1.5 * |dy|
        assert_eq!(classify_gesture(30.0, 25.0, 100, 39.0), Gesture::Tap);
    }

    #[test]
    fn hold_and_tap() {
        assert_eq!(classify_gesture(0.0, 0.0, 550, 0.0), Gesture::Hold);
        assert_eq!(classify_gesture(0.0, 0.0, 549, 0.0), Gesture::Tap);
        assert_eq!(classify_gesture(3.0, 0.0, 900, 5.0), Gesture::Tap);
        assert_eq!(classify_gesture(0.0, 0.0, 80, 1.0), Gesture::Tap);
    }

    #[test]
    fn nudge_is_bounded_and_odd() {
        assert!(rubber_nudge(500.0) <= NUDGE_MAX_PX);
        assert!((rubber_nudge(-20.0) + rubber_nudge(20.0)).abs() < 1e-6);
        assert_eq!(rubber_nudge(0.0), 0.0);
    }
}
