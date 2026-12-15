//! F4 Music pulse: WASAPI shared-mode loopback on the default render endpoint.
//!
//! A dedicated MTA thread captures only while the shared `active` flag is set (main sets it while
//! media plays). Each ~20 ms tick it computes the block RMS, runs it through [`Pulse`] (envelope
//! follower + onset detector) and posts `AppEvent::AudioLevel` at <= 30 Hz.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::platform::events::{AppEvent, EventBus};

/// Shared active gate for the WASAPI loopback capture thread.
/// Steady-state per-frame updates are lock-free; when inactive the capture thread parks on a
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

/// Root-mean-square of a block of samples (0 for an empty block).
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Convert little-endian 16-bit PCM to `-1..1` floats.
pub fn i16_to_f32(pcm: &[i16], out: &mut Vec<f32>) {
    out.clear();
    out.extend(pcm.iter().map(|&s| s as f32 / 32768.0));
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
    /// Feed one block RMS covering `dt` seconds; returns `(level 0..1, onset)`.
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

/// Start the capture thread. It parks (0 wakeups, no audio client held) while `gate` is inactive.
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
        if capture_session(&bus, &gate).is_err() && gate.is_active() {
            // Device removed / format error: retry after a second while still active.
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

/// One capture session; returns Ok when `gate` dropped, Err on any device problem.
#[cfg(windows)]
unsafe fn capture_session(bus: &EventBus, gate: &AudioPulseGate) -> windows::core::Result<()> {
    use std::time::Instant;
    use windows::Win32::Media::Audio::{
        IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK,
    };
    use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

    let (dev, dev_id) = default_endpoint_id()?;
    let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
    let fmt = client.GetMixFormat()?;
    let bits = std::ptr::addr_of!((*fmt).wBitsPerSample).read_unaligned();
    let channels = std::ptr::addr_of!((*fmt).nChannels).read_unaligned().max(1) as usize;
    let init = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK,
        2_000_000, // 200 ms buffer, in 100 ns units
        0,
        fmt,
        None,
    );
    CoTaskMemFree(Some(fmt as *const _));
    init?;
    if bits != 32 && bits != 16 {
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
    }
    let capture: IAudioCaptureClient = client.GetService()?;
    client.Start()?;

    let mut pulse = Pulse::default();
    let mut conv: Vec<f32> = Vec::new();
    let mut last = Instant::now();
    let mut last_post = Instant::now();
    let mut last_dev_check = Instant::now();
    let mut result = Ok(());
    'run: while gate.is_active() {
        std::thread::sleep(Duration::from_millis(20));
        let (mut sum_sq, mut n) = (0.0f64, 0usize);
        loop {
            let frames = match capture.GetNextPacketSize() {
                Ok(f) => f,
                Err(e) => {
                    result = Err(e);
                    break 'run;
                }
            };
            if frames == 0 {
                break;
            }
            let (mut data, mut got, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
            if let Err(e) = capture.GetBuffer(&mut data, &mut got, &mut flags, None, None) {
                result = Err(e);
                break 'run;
            }
            let count = got as usize * channels;
            if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) == 0 && !data.is_null() {
                let block: &[f32] = if bits == 32 {
                    std::slice::from_raw_parts(data as *const f32, count)
                } else {
                    i16_to_f32(std::slice::from_raw_parts(data as *const i16, count), &mut conv);
                    &conv
                };
                sum_sq += block.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>();
            }
            n += count;
            let _ = capture.ReleaseBuffer(got);
        }
        let x = if n > 0 { (sum_sq / n as f64).sqrt() as f32 } else { 0.0 };
        let now = Instant::now();
        let (level, onset) = pulse.step(x, now.duration_since(last).as_secs_f32());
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
    let _ = client.Stop();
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
    fn rms_of_known_blocks() {
        assert_eq!(rms(&[]), 0.0);
        assert!((rms(&[0.5, -0.5, 0.5, -0.5]) - 0.5).abs() < 1e-6);
        let mut v = Vec::new();
        i16_to_f32(&[16384, -16384], &mut v);
        assert!((rms(&v) - 0.5).abs() < 1e-4);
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
