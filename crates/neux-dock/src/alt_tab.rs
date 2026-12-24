//! Bridge between the host's `WH_KEYBOARD_LL` hook and the Dock thread's Alt+Tab switcher.
//!
//! The hook thread calls [`on_key`], which only updates a tiny state machine, queues a key and
//! wakes the Dock thread, so keyboard latency is never tied to rendering. When the switcher is
//! disarmed (Dock off, setting off, Dock thread gone or stalled) nothing is swallowed and the
//! native Windows Alt+Tab keeps working.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const VK_TAB: u16 = 0x09;
const VK_MENU: u16 = 0x12;
const VK_ESCAPE: u16 = 0x1B;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_LMENU: u16 = 0xA4;
const VK_RMENU: u16 = 0xA5;

/// If the oldest queued key has waited this long, the Dock thread is considered stalled.
const STALL_LIMIT: Duration = Duration::from_secs(1);

/// Switcher command produced by the keyboard hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltTabKey {
    Begin { reverse: bool },
    Step { reverse: bool },
    Move { dx: i32, dy: i32 },
    Commit,
    Cancel,
}

/// Modifier state accompanying a key event.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyMods {
    pub alt: bool,
    pub shift: bool,
    /// Ctrl or Win held: leaves Ctrl+Alt+Tab, AltGr chords and Win shortcuts to Windows.
    pub ctrl_or_win: bool,
}

struct Gate {
    /// Dock thread to wake; `0` means disarmed.
    thread_id: u32,
    active: bool,
    queue: VecDeque<(AltTabKey, Instant)>,
}

static GATE: Mutex<Gate> = Mutex::new(Gate::new());

impl Gate {
    const fn new() -> Self {
        Self {
            thread_id: 0,
            active: false,
            queue: VecDeque::new(),
        }
    }

    fn set_armed(&mut self, thread_id: u32) {
        self.thread_id = thread_id;
        if thread_id == 0 {
            self.active = false;
            self.queue.clear();
        }
    }

    /// Returns `(swallow_key, command)`.
    fn step(
        &mut self,
        vk: u16,
        is_down: bool,
        mods: KeyMods,
        now: Instant,
    ) -> (bool, Option<AltTabKey>) {
        if self.thread_id == 0 {
            return (false, None);
        }
        let out = self.classify(vk, is_down, mods, now);
        if let Some(key) = out.1 {
            self.queue.push_back((key, now));
        }
        out
    }

    fn classify(
        &mut self,
        vk: u16,
        is_down: bool,
        mods: KeyMods,
        now: Instant,
    ) -> (bool, Option<AltTabKey>) {
        let is_alt = matches!(vk, VK_MENU | VK_LMENU | VK_RMENU);
        if !self.active {
            if vk != VK_TAB || !is_down || !mods.alt || mods.ctrl_or_win {
                return (false, None);
            }
            let stalled = self
                .queue
                .front()
                .is_some_and(|(_, at)| now.saturating_duration_since(*at) > STALL_LIMIT);
            if stalled {
                // The Dock re-arms itself on its next loop if it ever recovers.
                self.set_armed(0);
                return (false, None);
            }
            self.active = true;
            return (true, Some(AltTabKey::Begin { reverse: mods.shift }));
        }

        if is_alt {
            if is_down {
                return (false, None); // auto-repeat
            }
            self.active = false;
            // Alt-up always reaches Windows, otherwise the Alt key would stay stuck down.
            return (false, Some(AltTabKey::Commit));
        }
        if !mods.alt {
            // Alt-up was missed (UAC prompt, lock screen): drop the session.
            self.active = false;
            return (false, Some(AltTabKey::Cancel));
        }
        let key = match vk {
            VK_TAB => AltTabKey::Step { reverse: mods.shift },
            VK_LEFT => AltTabKey::Move { dx: -1, dy: 0 },
            VK_RIGHT => AltTabKey::Move { dx: 1, dy: 0 },
            VK_UP => AltTabKey::Move { dx: 0, dy: -1 },
            VK_DOWN => AltTabKey::Move { dx: 0, dy: 1 },
            VK_ESCAPE => AltTabKey::Cancel,
            _ => return (false, None),
        };
        if !is_down {
            return (true, None);
        }
        if key == AltTabKey::Cancel {
            self.active = false;
        }
        (true, Some(key))
    }
}

/// Feed one low-level keyboard event. Returns `true` when the host hook must swallow the key.
pub fn on_key(vk: u16, is_down: bool, mods: KeyMods) -> bool {
    let (swallow, key, thread_id) = {
        let Ok(mut gate) = GATE.lock() else {
            return false;
        };
        let (swallow, key) = gate.step(vk, is_down, mods, Instant::now());
        (swallow, key, gate.thread_id)
    };
    if matches!(key, Some(AltTabKey::Begin { .. })) {
        // The focused app saw Alt go down but not Tab; without another key in between it would
        // treat the coming Alt-up as a lone Alt press and open its menu bar.
        send_neutral_key();
    }
    if key.is_some() {
        crate::win32_window::post_thread_wake(thread_id);
    }
    swallow
}

/// `true` between Alt+Tab being pressed and Alt being released.
pub fn session_active() -> bool {
    GATE.lock().is_ok_and(|g| g.active)
}

/// Arm the gate for the Dock thread `thread_id`, or disarm it with `0`.
pub(crate) fn set_armed(thread_id: u32) {
    if let Ok(mut gate) = GATE.lock() {
        gate.set_armed(thread_id);
    }
}

pub(crate) fn drain() -> Vec<AltTabKey> {
    GATE.lock()
        .map(|mut g| g.queue.drain(..).map(|(k, _)| k).collect())
        .unwrap_or_default()
}

/// Disarms on drop, so a panicking Dock thread hands Alt+Tab back to Windows.
pub(crate) struct DisarmOnDrop;

impl Drop for DisarmOnDrop {
    fn drop(&mut self) {
        set_armed(0);
    }
}

#[cfg(windows)]
pub(crate) fn is_alt_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 }
}

#[cfg(not(windows))]
pub(crate) fn is_alt_down() -> bool {
    false
}

/// Tap an unassigned virtual key (`0xE8`) that no application reacts to.
#[cfg(windows)]
pub(crate) fn send_neutral_key() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        VIRTUAL_KEY,
    };
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xE8),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(not(windows))]
pub(crate) fn send_neutral_key() {}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: KeyMods = KeyMods { alt: true, shift: false, ctrl_or_win: false };
    const ALT_SHIFT: KeyMods = KeyMods { alt: true, shift: true, ctrl_or_win: false };
    const NONE: KeyMods = KeyMods { alt: false, shift: false, ctrl_or_win: false };

    fn armed() -> Gate {
        let mut g = Gate::new();
        g.set_armed(1);
        g
    }

    #[test]
    fn full_session_swallows_tab_but_never_alt() {
        let mut g = armed();
        let t = Instant::now();
        assert_eq!(g.step(VK_LMENU, true, ALT, t), (false, None));
        assert_eq!(
            g.step(VK_TAB, true, ALT, t),
            (true, Some(AltTabKey::Begin { reverse: false }))
        );
        assert_eq!(g.step(VK_TAB, false, ALT, t), (true, None));
        assert_eq!(
            g.step(VK_TAB, true, ALT_SHIFT, t),
            (true, Some(AltTabKey::Step { reverse: true }))
        );
        assert_eq!(
            g.step(VK_DOWN, true, ALT, t),
            (true, Some(AltTabKey::Move { dx: 0, dy: 1 }))
        );
        assert_eq!(g.step(VK_LMENU, false, NONE, t), (false, Some(AltTabKey::Commit)));
        assert!(!g.active);
        assert_eq!(g.step(VK_TAB, true, NONE, t), (false, None));
    }

    #[test]
    fn disarmed_or_ctrl_alt_tab_stays_native() {
        let mut g = Gate::new();
        let t = Instant::now();
        assert_eq!(g.step(VK_TAB, true, ALT, t), (false, None));
        g.set_armed(1);
        let ctrl = KeyMods { ctrl_or_win: true, ..ALT };
        assert_eq!(g.step(VK_TAB, true, ctrl, t), (false, None));
        assert_eq!(g.step(VK_ESCAPE, true, ALT, t), (false, None));
    }

    #[test]
    fn escape_cancels_and_missed_alt_up_drops_session() {
        let mut g = armed();
        let t = Instant::now();
        g.step(VK_TAB, true, ALT, t);
        assert_eq!(g.step(VK_ESCAPE, true, ALT, t), (true, Some(AltTabKey::Cancel)));
        assert_eq!(g.step(VK_LMENU, false, NONE, t), (false, None));

        g.step(VK_TAB, true, ALT, t);
        assert_eq!(g.step(0x41, true, NONE, t), (false, Some(AltTabKey::Cancel)));
        assert!(!g.active);
    }

    #[test]
    fn stalled_dock_thread_hands_alt_tab_back_to_windows() {
        let mut g = armed();
        let t = Instant::now();
        g.step(VK_TAB, true, ALT, t);
        g.step(VK_LMENU, false, NONE, t);
        let later = t + STALL_LIMIT + Duration::from_millis(1);
        assert_eq!(g.step(VK_TAB, true, ALT, later), (false, None));
        assert_eq!(g.thread_id, 0);
        assert!(g.queue.is_empty());
    }
}
