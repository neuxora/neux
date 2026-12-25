use super::*;
use crate::alt_tab::{self, AltTabKey};
use crate::switcher::{order_by_mru, SwitcherItem, SwitcherRect};

const MRU_CAPACITY: usize = 64;

impl DockApp {
    /// Consume keyboard-hook commands and advance the Alt+Tab session. Runs every loop turn.
    pub(super) fn poll_alt_tab(&mut self) {
        // Works without the Dock. With no GPU to draw on, Windows keeps Alt+Tab.
        let armed = self.config.alt_tab_switcher && self.gpu.is_some();
        alt_tab::set_armed(if armed { current_thread_id() } else { 0 });
        if !armed {
            if self.switcher.is_active() {
                let action = self.switcher.cancel();
                self.execute_switcher_action(action);
            }
            return;
        }
        if !self.switcher.is_active() {
            self.note_foreground(crate::switcher::foreground_window());
        }

        // Sampled before draining: the hook queues Commit before Windows reports Alt as up.
        let alt_down = alt_tab::is_alt_down();
        for key in alt_tab::drain() {
            match key {
                AltTabKey::Begin { reverse } => self.begin_switcher(reverse),
                // After a mouse pick or closing the last tile, Tab with Alt still held restarts.
                AltTabKey::Step { reverse } if !self.switcher.is_active() => {
                    self.begin_switcher(reverse)
                }
                AltTabKey::Step { reverse } => self.switcher.step_tab(reverse),
                AltTabKey::Move { dx, dy } => self.switcher.move_selection(dx, dy),
                AltTabKey::Commit => {
                    let action = self.switcher.release_alt(Instant::now());
                    self.execute_switcher_action(action);
                }
                AltTabKey::Cancel => {
                    let action = self.switcher.cancel();
                    self.execute_switcher_action(action);
                }
            }
        }
        if !alt_down && self.switcher.is_active() {
            let action = self.switcher.cancel();
            self.execute_switcher_action(action);
        }
        if self.switcher.tick(Instant::now()) == SwitcherAction::ShowOverlay {
            self.switcher_shown_at = Instant::now();
        }
    }

    pub(super) fn note_foreground(&mut self, hwnd: isize) {
        if hwnd == 0 || self.window_mru.first() == Some(&hwnd) {
            return;
        }
        self.window_mru.retain(|&h| h != hwnd);
        self.window_mru.insert(0, hwnd);
        self.window_mru.truncate(MRU_CAPACITY);
    }

    fn begin_switcher(&mut self, reverse: bool) {
        self.switcher_window = None;
        let cursor = get_cursor_pos_px().unwrap_or((0, 0));
        let monitors = shell::enumerate_monitors();
        let Some(mon) = monitors
            .iter()
            .find(|m| m.bounds.contains_point(cursor.0, cursor.1))
            .or_else(|| monitors.iter().find(|m| m.is_primary))
            .or_else(|| monitors.first())
            .cloned()
        else {
            return;
        };

        let mut windows = crate::apps::enumerate_taskbar_windows(&mut self.switcher_pid_cache);
        order_by_mru(&mut windows, &self.window_mru, |w| w.hwnd);
        let foreground = crate::switcher::foreground_window();
        let on_listed_window = windows
            .first()
            .is_some_and(|w| w.hwnd == foreground && !w.is_minimized);

        let items = windows
            .into_iter()
            .enumerate()
            .map(|(mru_rank, w)| SwitcherItem {
                hwnd: w.hwnd,
                pid: w.pid,
                app_name: if w.is_uwp {
                    w.title.clone()
                } else {
                    crate::apps::display_name_from_path(&w.exe_path)
                },
                title: w.title,
                app_id: w.app_id,
                exe_path: w.exe_path,
                minimized: w.is_minimized,
                mru_rank,
            })
            .collect();

        let scale = mon.scale_factor.max(1.0);
        let area = SwitcherRect::new(
            0.0,
            0.0,
            mon.bounds.width() as f32 / scale,
            mon.bounds.height() as f32 / scale,
        );
        self.switcher.begin_alt_tab(items, reverse, area, Instant::now());
        if !on_listed_window && !reverse {
            // Coming from the desktop: the most recent window is the one to return to.
            self.switcher.select(0);
        }
        self.switcher_monitor = Some(mon);
    }
}
