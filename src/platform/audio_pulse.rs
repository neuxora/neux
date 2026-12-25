//! F4 Music pulse: the peak meter of the default render endpoint.
//!
//! A dedicated MTA thread reads the meter only while the shared `active` flag is set (main sets it
//! while media plays). Each ~20 ms tick it runs the peak through [`Pulse`] (envelope follower +
//! onset detector) and posts `AppEvent::AudioLevel` at <= 30 Hz.
//!
//! It is the meter and not a WASAPI loopback stream, because some audio drivers hand out a loopback
//! that is all zeros while music plays.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::platform::events::{AppEvent, EventBus};

/// Shared active gate for the metering thread.
/// Steady-state per-frame updates are lock-free; when inactive the thread parks on a
/// `Condvar` (0 wakeups while media is paused/stopped).
#[derive(Default)]
pub struct AudioPulseGate {
    active: AtomicBool,
    lock: Mutex<bool>,
    cvar: Condvar,
}

impl AudioPulseGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Update active state; only acquires the mutex and notifies on an edge transition.
    pub fn set_active(&self, on: bool) {
        if self.active.load(Ordering::Relaxed) == on {
            return;
        }
        if let Ok(mut guard) = self.lock.lock() {
            *guard = on;
            self.active.store(on, Ordering::Release);
            if on {
                self.cvar.notify_one();
            }
        }
    }

    /// Block until `active` becomes true.
    pub fn wait_active(&self) {
        let Ok(mut guard) = self.lock.lock() else {
            return;
        };
        while !*guard {
            match self.cvar.wait(guard) {
                Ok(g) => guard = g,
                Err(_) => return,
            }
        }
    }
}

/// Loudness of a meter peak. Mastered music keeps its peaks between about 0.5 and 1, so the power
/// spreads them out until the beat shows.
fn loudness(peak: f32) -> f32 {
    peak.clamp(0.0, 1.0).powi(4)
}

const ATTACK_S: f32 = 0.015;
const RELEASE_S: f32 = 0.180;
const PEAK_DECAY_S: f32 = 8.0;
const PEAK_FLOOR: f32 = 0.02;
const AVG_S: f32 = 0.35;
const ONSET_RATIO: f32 = 1.5;
const ONSET_MIN: f32 = 0.01;
const ONSET_GAP_S: f32 = 0.15;

fn coef(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau).exp()
}

/// Envelope follower with a slowly adapting peak normaliser and a simple onset flag.
#[derive(Debug, Clone, Default)]
pub struct Pulse {
    env: f32,
    peak: f32,
    avg: f32,
    since_onset: f32,
}

impl Pulse {
    /// Feed the loudness of a block covering `dt` seconds; returns `(level 0..1, onset)`.
    pub fn step(&mut self, x: f32, dt: f32) -> (f32, bool) {
        let dt = dt.max(1e-3);
        let tau = if x > self.env { ATTACK_S } else { RELEASE_S };
        self.env += (x - self.env) * coef(dt, tau);
        // Peak jumps up instantly, decays slowly toward the floor.
        self.peak = if self.env > self.peak {
            self.env
        } else {
            self.peak + (PEAK_FLOOR - self.peak) * coef(dt, PEAK_DECAY_S)
        }
        .max(PEAK_FLOOR);
        self.since_onset += dt;
        let onset = x > ONSET_MIN && x > ONSET_RATIO * self.avg && self.since_onset >= ONSET_GAP_S;
        if onset {
            self.since_onset = 0.0;
        }
        self.avg += (x - self.avg) * coef(dt, AVG_S);
        ((self.env / self.peak).clamp(0.0, 1.0), onset)
    }
}

/// Start the metering thread. It parks (0 wakeups, no meter held) while `gate` is inactive.
#[cfg(windows)]
pub fn spawn(bus: EventBus, gate: Arc<AudioPulseGate>) {
    let _ = std::thread::Builder::new()
        .name("audio-pulse".into())
        .spawn(move || unsafe { thread_main(bus, gate) });
}

#[cfg(windows)]
unsafe fn thread_main(bus: EventBus, gate: Arc<AudioPulseGate>) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
        return;
    }
    loop {
        gate.wait_active();
        if !gate.is_active() {
            continue;
        }
        if meter_session(&bus, &gate).is_err() && gate.is_active() {
            // Device removed: retry after a second while still active.
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    #[allow(unreachable_code)]
    CoUninitialize();
}

#[cfg(windows)]
unsafe fn default_endpoint_id() -> windows::core::Result<(windows::Win32::Media::Audio::IMMDevice, String)> {
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let p = dev.GetId()?;
    let id = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    Ok((dev, id))
}

/// One session on the current endpoint; returns Ok when `gate` dropped or the endpoint changed, Err
/// on any device problem.
#[cfg(windows)]
unsafe fn meter_session(bus: &EventBus, gate: &AudioPulseGate) -> windows::core::Result<()> {
    use std::time::Instant;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::System::Com::CLSCTX_ALL;

    let (dev, dev_id) = default_endpoint_id()?;
    let meter: IAudioMeterInformation = dev.Activate(CLSCTX_ALL, None)?;

    let mut pulse = Pulse::default();
    let mut last = Instant::now();
    let mut last_post = Instant::now();
    let mut last_dev_check = Instant::now();
    let mut result = Ok(());
    while gate.is_active() {
        std::thread::sleep(Duration::from_millis(20));
        let peak = match meter.GetPeakValue() {
            Ok(p) => p,
            Err(e) => {
                result = Err(e);
                break;
            }
        };
        let now = Instant::now();
        let (level, onset) = pulse.step(loudness(peak), now.duration_since(last).as_secs_f32());
        last = now;
        if now.duration_since(last_post) >= Duration::from_millis(33) {
            last_post = now;
            bus.emit(AppEvent::AudioLevel { level, onset });
        }
        // Default output changed: restart on the new endpoint.
        if now.duration_since(last_dev_check) >= Duration::from_secs(2) {
            last_dev_check = now;
            if default_endpoint_id().map(|(_, id)| id != dev_id).unwrap_or(true) {
                break;
            }
        }
    }
    bus.emit(AppEvent::AudioLevel { level: 0.0, onset: false });
    result
}

#[cfg(not(windows))]
pub fn spawn(_bus: EventBus, _gate: Arc<AudioPulseGate>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_parks_until_activated() {
        let gate = Arc::new(AudioPulseGate::new());
        let g = Arc::clone(&gate);
        let woke = Arc::new(AtomicBool::new(false));
        let w = Arc::clone(&woke);
        let handle = std::thread::spawn(move || {
            g.wait_active();
            w.store(g.is_active(), Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(20));
        assert!(!woke.load(Ordering::SeqCst));
        gate.set_active(true);
        handle.join().unwrap();
        assert!(woke.load(Ordering::SeqCst));
        gate.set_active(false);
        assert!(!gate.is_active());
    }

    #[test]
    fn loud_music_still_moves_the_level() {
        // Peaks of a loud song: a beat of 0.99 every 400 ms over 0.6.
        let mut p = Pulse::default();
        let levels: Vec<f32> = (0..200)
            .map(|i| p.step(loudness(if i % 20 < 3 { 0.99 } else { 0.6 }), 0.02).0)
            .skip(100)
            .collect();
        let max = levels.iter().copied().fold(0.0, f32::max);
        let min = levels.iter().copied().fold(1.0, f32::min);
        assert!(max > 0.8 && min < 0.4, "{min}..{max}");
    }

    #[test]
    fn envelope_attacks_fast_releases_slow_and_normalises() {
        let mut p = Pulse::default();
        let dt = 0.02;
        let mut level = 0.0;
        for _ in 0..5 {
            level = p.step(0.4, dt).0;
        }
        assert!(level > 0.9, "attack should reach near peak in 100 ms, got {level}");
        let (after_one, _) = p.step(0.0, dt);
        assert!(after_one > 0.7, "release is slow, got {after_one}");
        for _ in 0..40 {
            level = p.step(0.0, dt).0;
        }
        assert!(level < 0.05, "decays to silence, got {level}");
    }

    #[test]
    fn onset_fires_on_a_jump_not_on_steady_signal() {
        let mut p = Pulse::default();
        let dt = 0.02;
        for _ in 0..50 {
            p.step(0.1, dt);
        }
        assert!(!p.step(0.1, dt).1, "steady signal has no onset");
        assert!(p.step(0.3, dt).1, "3x jump is an onset");
        assert!(!p.step(0.3, dt).1, "refractory gap blocks an immediate repeat");
    }
}
