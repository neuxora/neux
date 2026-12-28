//! Discord Call Mode: music steps back while the user is in a Discord call.
//!
//! A call is an active Discord capture session. The registry mic watcher (`privacy.rs`) does not
//! see Discord, so it cannot be used here. During a call every app with a media session gets
//! quieter, a video in the browser too: a little for the whole call, more while Discord makes sound. The Notch also asks
//! `in_call` to hold back notifications.
//!
//! Windows remembers the volume of each app, so the original volumes are written to disk before
//! the first change. They come back when the call ends, when Neux exits, or on the next start
//! after a crash.
//!
//! Mute presses the global "Toggle Mute" shortcut that the user added in Discord. Windows cannot do
//! it: some headset drivers ignore the mute of a session and refuse the one of the device. Discord
//! does not tell whether it is muted, so Neux only counts its own presses.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use neux_dock::audio::{app_sessions, AppSession, OutputTap};

use crate::services::i18n::Language;
use crate::services::store::{write_json_atomic, MusicSettings};

const CALL_START: Duration = Duration::from_secs(2);
const CALL_END: Duration = Duration::from_secs(5);
/// Discord peak that counts as sound. Raise it if noise alone keeps the music down.
const VOICE_PEAK: f32 = 0.02;
const VOICE_HOLD_S: f32 = 1.5;
const DOWN_S: f32 = 0.15;
const UP_S: f32 = 0.8;
/// Level during sound, relative to the quiet level of the slider (25 % at the default 60 %).
const VOICE_RATIO: f32 = 25.0 / 60.0;

const TICK: Duration = Duration::from_millis(50);
const SCAN: Duration = Duration::from_secs(1);
/// Looking for a closed app whose volume still has to come back, with the feature off.
const SLOW_SCAN: Duration = Duration::from_secs(5);

/// Speech on the muted microphone: at least this loud, and well above the noise of the room.
const SPEECH_MIN: f32 = 0.01;
const SPEECH_OVER_NOISE: f32 = 4.0;
/// Loud time that counts as talking; pauses between words take a little of it back.
const SPEECH_S: f32 = 0.5;
const WARN_EVERY_S: f32 = 10.0;

/// Left Ctrl+Shift+M, as `info_call_mute` asks the user to set it in Discord.
const MUTE_KEYS: [u16; 3] = [0xA2, 0xA0, 0x4D];
const MUTE_HOLD: Duration = Duration::from_millis(120);

/// Debounces the capture session: short mic tests and reconnects are not calls and hang-ups.
#[derive(Default)]
struct CallDetector {
    in_call: bool,
    since: Option<Instant>,
}

impl CallDetector {
    fn step(&mut self, active: bool, now: Instant) -> bool {
        if active == self.in_call {
            self.since = None;
            return self.in_call;
        }
        let wait = if active { CALL_START } else { CALL_END };
        if now.duration_since(*self.since.get_or_insert(now)) >= wait {
            self.in_call = active;
            self.since = None;
        }
        self.in_call
    }
}

/// The music gain: 1.0 outside a call, `balance` in a quiet call, lower while Discord is loud.
struct Level {
    gain: f32,
    target: f32,
    rate: f32,
    quiet_s: f32,
}

impl Default for Level {
    fn default() -> Self {
        Self { gain: 1.0, target: 1.0, rate: 0.0, quiet_s: VOICE_HOLD_S }
    }
}

impl Level {
    fn step(&mut self, in_call: bool, peak: f32, balance: f32, dt: f32) -> f32 {
        self.quiet_s = if peak >= VOICE_PEAK { 0.0 } else { self.quiet_s + dt };
        let target = match in_call {
            false => 1.0,
            true if self.quiet_s < VOICE_HOLD_S => balance * VOICE_RATIO,
            true => balance,
        };
        if target != self.target {
            self.target = target;
            let time = if target < self.gain { DOWN_S } else { UP_S };
            self.rate = (target - self.gain).abs() / time;
        }
        let step = self.rate * dt;
        self.gain += (self.target - self.gain).clamp(-step, step);
        if (self.gain - self.target).abs() < 0.001 {
            self.gain = self.target;
        }
        self.gain
    }
}

/// One app volume that Neux changed.
struct Held {
    original: f32,
    /// Volume and gain of the last change; `None` when the app was away or Neux restarted.
    last: Option<(f32, f32)>,
}

impl Held {
    /// A volume that Neux did not set was picked by the user: the original follows it.
    fn see(&mut self, current: f32) {
        if let Some((volume, gain)) = self.last {
            if !same(current, volume) {
                self.original = (current / gain.max(0.01)).min(1.0);
            }
        }
    }

    fn next(&mut self, current: f32, gain: f32) -> f32 {
        self.see(current);
        let volume = self.original * gain;
        self.last = Some((volume, gain));
        volume
    }
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.005
}

/// A running audio session as [`Volumes::plan`] sees it.
struct Live {
    key: String,
    music: bool,
    volume: f32,
}

/// Every volume that still has to come back, mirrored in `path`.
struct Volumes {
    held: HashMap<String, Held>,
    path: PathBuf,
    saved: HashMap<String, f32>,
}

impl Volumes {
    fn load(path: PathBuf) -> Self {
        let saved: HashMap<String, f32> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let held = saved
            .iter()
            .map(|(k, v)| (k.clone(), Held { original: v.clamp(0.0, 1.0), last: None }))
            .collect();
        Self { held, path, saved }
    }

    /// The sessions to change and their new volumes. `gain` is `None` when nothing is held down:
    /// then every held volume comes back.
    fn plan(&mut self, live: &[Live], gain: Option<f32>) -> Vec<(usize, f32)> {
        let mut sets = Vec::new();
        let mut seen = HashSet::new();
        for s in live {
            if !seen.insert(s.key.as_str()) {
                continue;
            }
            // An app can own several sessions with one key. They get one volume, and the user
            // changed it only when none of them still has the volume that Neux set.
            let group = || live.iter().enumerate().filter(|(_, o)| o.key == s.key);
            let last = self.held.get(&s.key).and_then(|h| h.last);
            let current = group()
                .map(|(_, o)| o.volume)
                .find(|v| last.is_some_and(|(l, _)| same(*v, l)))
                .unwrap_or(s.volume);
            let volume = match gain.filter(|_| s.music) {
                Some(gain) => self
                    .held
                    .entry(s.key.clone())
                    .or_insert(Held { original: current, last: None })
                    .next(current, gain),
                None => match self.held.remove(&s.key) {
                    Some(mut h) => {
                        h.see(current);
                        h.original
                    }
                    None => continue,
                },
            };
            sets.extend(
                group()
                    .filter(|(_, o)| (o.volume - volume).abs() > 0.0005)
                    .map(|(i, _)| (i, volume)),
            );
        }
        for (key, h) in &mut self.held {
            if !seen.contains(key.as_str()) {
                h.last = None;
            }
        }
        if !self.save() {
            // Never lower a volume that a crash could not bring back.
            sets.retain(|(i, v)| *v > live[*i].volume);
        }
        sets
    }

    fn save(&mut self) -> bool {
        let now: HashMap<String, f32> =
            self.held.iter().map(|(k, h)| (k.clone(), h.original)).collect();
        if now == self.saved {
            return true;
        }
        let done = if now.is_empty() {
            std::fs::remove_file(&self.path).map_err(|e| e.to_string())
        } else {
            write_json_atomic(&self.path, &now)
        };
        match done {
            Ok(()) => self.saved = now,
            Err(e) => {
                crate::services::log::error("call", format!("call volumes not saved: {e}"));
                return false;
            }
        }
        true
    }
}

/// Notices that the user talks while muted.
struct Talk {
    noise: f32,
    loud_s: f32,
    wait_s: f32,
}

impl Default for Talk {
    fn default() -> Self {
        Self { noise: SPEECH_MIN, loud_s: 0.0, wait_s: 0.0 }
    }
}

impl Talk {
    fn step(&mut self, peak: f32, dt: f32) -> bool {
        // Follows silence at once and speech only slowly.
        self.noise = if peak < self.noise { peak } else { self.noise + (peak - self.noise) * dt / 20.0 };
        self.wait_s -= dt;
        if peak >= (self.noise * SPEECH_OVER_NOISE).max(SPEECH_MIN) {
            self.loud_s += dt;
        } else {
            self.loud_s = (self.loud_s - dt * 0.25).max(0.0);
        }
        if self.loud_s < SPEECH_S || self.wait_s > 0.0 {
            return false;
        }
        (self.loud_s, self.wait_s) = (0.0, WARN_EVERY_S);
        true
    }
}

/// Lower-case letters and digits only, so "YouTube Music" equals "youtube-music".
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn exe_stem(exe: &str) -> String {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    plain(file.rsplit_once('.').map_or(file, |(stem, _)| stem))
}

fn is_discord_name(name: &str) -> bool {
    matches!(name, "discord" | "discordptb" | "discordcanary" | "vesktop")
}

fn is_discord(exe: &str) -> bool {
    is_discord_name(&exe_stem(exe))
}

/// Whether a Windows notification comes from Discord; those still show during a call.
pub fn is_discord_app(name: &str) -> bool {
    is_discord_name(&plain(name))
}

/// Title of the summary after a call; `None` when no notification was held back.
pub fn summary(lang: Language, held: u32) -> Option<String> {
    (held > 0).then(|| match lang {
        Language::En => {
            format!("Call ended \u{00B7} {held} notification{}", if held == 1 { "" } else { "s" })
        }
        Language::Id => format!("Call selesai \u{00B7} {held} notifikasi"),
    })
}

fn source_names(source_app: &str) -> impl Iterator<Item = String> + '_ {
    source_app.split(['.', '_', '!', '\\', '/']).map(plain)
}

/// Whether the media session `source_app` (an AppUserModelID) belongs to the program `exe`.
fn plays_music(source_app: &str, exe: &str) -> bool {
    let stem = exe_stem(exe);
    if source_app.is_empty() || stem.is_empty() || is_discord_name(&stem) {
        return false;
    }
    // Firefox registers a hash of its install folder instead of a name.
    if source_app == "308046B0AF4A39CB" {
        return stem == "firefox";
    }
    if source_names(source_app).any(|n| n == stem) {
        return true;
    }
    // Store apps: `Name_publisher!App` runs from `...\WindowsApps\Name_version_...\`.
    source_app.contains('!')
        && source_app.split_once('_').is_some_and(|(name, _)| {
            exe.to_lowercase().contains(&format!("\\windowsapps\\{}_", name.to_lowercase()))
        })
}

#[derive(Default)]
struct Control {
    /// Look for calls: one of the call features is on.
    enabled: bool,
    /// Lower the music during a call.
    duck: bool,
    /// Call controls in the Notch.
    panel: bool,
    in_call: bool,
    /// Discord is muted, as far as Neux knows.
    muted: bool,
    /// The user talked while muted; taken by the Notch.
    talked: bool,
    balance: f32,
    /// Apps (AppUserModelIDs) that play music or videos.
    sources: Vec<String>,
    quit: bool,
    done: bool,
}

impl Control {
    /// A media session can vanish for a moment between songs, so an app stays for the whole call.
    fn set_sources(&mut self, apps: &[String]) {
        if !self.in_call {
            self.sources.clear();
        }
        for app in apps {
            if !self.sources.contains(app) {
                self.sources.push(app.clone());
            }
        }
    }
}

/// Handle to the `neux-call` thread.
pub struct CallDuck {
    shared: Arc<(Mutex<Control>, Condvar)>,
    /// Exists while Discord is muted: Discord keeps its mute when Neux restarts.
    mute_file: PathBuf,
}

impl CallDuck {
    /// `dir` holds the original volumes and the mute state.
    pub fn spawn(dir: PathBuf) -> Self {
        let mute_file = dir.join("call-muted");
        let control = Control { muted: mute_file.exists(), ..Default::default() };
        let shared = Arc::new((Mutex::new(control), Condvar::new()));
        let thread = Arc::clone(&shared);
        let spawned = std::thread::Builder::new()
            .name("neux-call".into())
            .spawn(move || run(&thread, Volumes::load(dir.join("call-volumes.json"))));
        if spawned.is_err() {
            shared.0.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        }
        Self { shared, mute_file }
    }

    fn change(&self, f: impl FnOnce(&mut Control) -> bool) {
        if f(&mut self.shared.0.lock().unwrap_or_else(|e| e.into_inner())) {
            self.shared.1.notify_all();
        }
    }

    pub fn update(&self, s: &MusicSettings) {
        self.change(|c| {
            let before = (c.enabled, c.duck, c.panel);
            c.balance = s.call_balance as f32 / 100.0;
            c.duck = s.discord_call;
            c.panel = s.call_panel;
            c.enabled = s.discord_call || s.call_quiet || s.call_panel;
            (c.enabled, c.duck, c.panel) != before
        });
    }

    pub fn toggle_mute(&self) {
        std::thread::spawn(|| neux_dock::os_actions::hold_vk_chord(&MUTE_KEYS, MUTE_HOLD));
        self.flip_mute();
    }

    /// Only the state in the Notch, for when the user muted in Discord itself.
    pub fn flip_mute(&self) {
        self.change(|c| {
            c.muted = !c.muted;
            c.talked = false;
            let saved = if c.muted {
                std::fs::write(&self.mute_file, "")
            } else {
                std::fs::remove_file(&self.mute_file)
            };
            if let Err(e) = saved {
                crate::services::log::error("call", format!("mute state not saved: {e}"));
            }
            true
        });
    }

    pub fn muted(&self) -> bool {
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner()).muted
    }

    /// Whether the user talked while muted since the last call.
    pub fn take_talked(&self) -> bool {
        std::mem::take(&mut self.shared.0.lock().unwrap_or_else(|e| e.into_inner()).talked)
    }

    pub fn in_call(&self) -> bool {
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner()).in_call
    }

    /// The apps that have a media session now.
    pub fn set_sources(&self, apps: &[String]) {
        self.change(|c| {
            c.set_sources(apps);
            false
        });
    }

    /// Bring every volume back before the process ends. Waits at most one second.
    pub fn shutdown(&self) {
        self.change(|c| {
            c.quit = true;
            true
        });
        let guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.shared.1.wait_timeout_while(guard, Duration::from_secs(1), |c| !c.done);
    }
}

fn run((control, wake): &(Mutex<Control>, Condvar), mut volumes: Volumes) {
    let mut detector = CallDetector::default();
    let mut level = Level::default();
    let mut render: Vec<AppSession> = Vec::new();
    // Discord plays voices in the process that records the microphone, and streams and videos in
    // another one. Only the first is tapped, so a stream does not hold the music down. `None` when
    // Windows refused the tap: the music then keeps the quiet level for the whole call.
    let mut taps: Vec<(u32, Option<OutputTap>)> = Vec::new();
    let mut scanned: Option<Instant> = None;
    let mut last = Instant::now();
    let mut in_call = false;
    let mut lower = false;
    // The microphone sessions of Discord.
    let mut mics: Vec<AppSession> = Vec::new();
    let mut muted = false;
    let mut talk = Talk::default();
    loop {
        let ducking = lower || level.gain < 1.0;
        let fast = ducking || muted;
        let (enabled, duck, mute, balance, sources, quit) = {
            let mut c = control.lock().unwrap_or_else(|e| e.into_inner());
            if !c.quit && !c.enabled && !in_call && !fast && volumes.held.is_empty() {
                render.clear();
                mics.clear();
                c = wake
                    .wait_while(c, |c| !c.enabled && !c.quit)
                    .unwrap_or_else(|e| e.into_inner());
            } else if !c.quit && scanned.is_some() {
                let wait = match (fast, c.enabled) {
                    (true, _) => TICK,
                    (_, true) => SCAN,
                    _ => SLOW_SCAN,
                };
                c = wake.wait_timeout(c, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
            (c.enabled, c.duck, c.panel && c.muted, c.balance, c.sources.clone(), c.quit)
        };

        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.25);
        last = now;

        let due = scanned.is_none_or(|t| now.duration_since(t) >= SCAN);
        if quit || !fast || due {
            scanned = Some(now);
            let mut voice = HashSet::new();
            mics.clear();
            if enabled {
                mics = app_sessions(true);
                mics.retain(|s| s.exe.as_deref().is_some_and(is_discord));
            }
            in_call = if enabled {
                voice.extend(mics.iter().filter(|s| s.is_active).map(|s| s.pid));
                detector.step(!voice.is_empty(), now)
            } else {
                detector = CallDetector::default();
                false
            };
            control.lock().unwrap_or_else(|e| e.into_inner()).in_call = in_call;
            lower = in_call && duck;
            render = if lower || ducking || !volumes.held.is_empty() {
                app_sessions(false)
            } else {
                Vec::new()
            };
            taps.retain(|(pid, _)| lower && voice.contains(pid));
            for pid in voice {
                if lower && taps.iter().all(|(p, _)| *p != pid) {
                    let tap = OutputTap::open(pid).map_err(|e| {
                        crate::services::log::error("call", format!("cannot hear Discord: {e}"));
                    });
                    taps.push((pid, tap.ok()));
                }
            }
        }

        if std::mem::replace(&mut muted, mute && in_call) != muted {
            talk = Talk::default();
        }
        if muted && talk.step(mics.iter().map(AppSession::peak).fold(0.0, f32::max), dt) {
            control.lock().unwrap_or_else(|e| e.into_inner()).talked = true;
        }

        let mut peak = 0.0f32;
        taps.retain(|(_, tap)| match tap.as_ref().map(OutputTap::peak) {
            Some(Some(p)) => {
                peak = peak.max(p);
                true
            }
            // It broke: the next scan opens a new one.
            Some(None) => false,
            None => true,
        });
        let gain = level.step(lower, peak, balance, dt);
        let held_down = !quit && (lower || gain < 1.0);

        // A closed app leaves a session that cannot be read; it counts as gone.
        let (sessions, live): (Vec<&AppSession>, Vec<Live>) = render
            .iter()
            .filter_map(|s| {
                let music = s.exe.as_deref().is_some_and(|exe| sources.iter().any(|app| plays_music(app, exe)));
                Some((s, Live { key: s.key.clone(), music, volume: s.volume()? }))
            })
            .unzip();
        for (i, volume) in volumes.plan(&live, held_down.then_some(gain)) {
            sessions[i].set_volume(volume);
        }

        if quit {
            control.lock().unwrap_or_else(|e| e.into_inner()).done = true;
            wake.notify_all();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(key: &str, music: bool, volume: f32) -> Live {
        Live { key: key.into(), music, volume }
    }

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("neux-call-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn call_starts_after_2_s_and_ends_after_5_s() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut d = CallDetector::default();
        assert!(!d.step(true, at(0)));
        assert!(!d.step(true, at(1900)));
        assert!(!d.step(false, at(1950)), "a short mic test is no call");
        assert!(!d.step(true, at(2000)));
        assert!(d.step(true, at(4000)));
        assert!(d.step(false, at(5000)));
        assert!(d.step(true, at(9000)), "a reconnect keeps the call");
        assert!(d.step(false, at(10000)));
        assert!(!d.step(false, at(15000)));
    }

    #[test]
    fn talking_while_muted_warns_at_most_every_10_s() {
        // Peaks as measured in a real call: a quiet room, then speech with gaps between words.
        let mut t = Talk::default();
        let mut run = |secs: f32, peak: &dyn Fn(usize) -> f32| {
            (0..(secs / 0.05) as usize).filter(|&i| t.step(peak(i), 0.05)).count()
        };
        let room = |i: usize| if i % 40 == 0 { 0.009 } else { 0.001 };
        let speech = |i: usize| if i % 5 < 2 { 0.02 } else { 0.003 };
        assert_eq!(run(30.0, &room), 0);
        assert_eq!(run(4.0, &speech), 1);
        assert_eq!(run(5.0, &speech), 0);
        assert_eq!(run(6.0, &speech), 1);
    }

    #[test]
    fn summary_counts_held_notifications() {
        assert_eq!(summary(Language::En, 0), None);
        assert_eq!(summary(Language::En, 1).as_deref(), Some("Call ended \u{00B7} 1 notification"));
        assert_eq!(summary(Language::Id, 4).as_deref(), Some("Call selesai \u{00B7} 4 notifikasi"));
        assert!(is_discord_app("Discord") && is_discord_app("Discord PTB"));
        assert!(!is_discord_app("WhatsApp"));
    }

    #[test]
    fn music_drops_for_voices_and_comes_back() {
        let mut l = Level::default();
        let mut run = |in_call, peak, secs: f32| {
            (0..(secs / 0.05).round() as usize).fold(0.0, |_, _| l.step(in_call, peak, 0.6, 0.05))
        };
        assert_eq!(run(false, 0.5, 1.0), 1.0, "no call, no change");
        assert_eq!(run(true, 0.0, 2.5), 0.6);
        assert_eq!(run(true, 0.3, 0.2), 0.25);
        assert_eq!(run(true, 0.0, 1.4), 0.25, "short pauses do not lift the music");
        assert_eq!(run(true, 0.0, 1.0), 0.6);
        assert_eq!(run(false, 0.0, 0.9), 1.0);
    }

    #[test]
    fn volume_changed_by_the_user_is_kept() {
        let mut h = Held { original: 0.8, last: None };
        assert!(same(h.next(0.8, 0.25), 0.2));
        assert!(same(h.next(0.2, 0.25), 0.2));
        assert!(same(h.next(0.1, 0.25), 0.1), "the user's own volume stays");
        assert!(same(h.original, 0.4));
        h.see(0.9);
        assert_eq!(h.original, 1.0);
    }

    #[test]
    fn volume_comes_back_after_a_crash() {
        let path = temp("crash");
        let mut v = Volumes::load(path.clone());
        let sets = v.plan(&[live("song", true, 0.8), live("game", false, 1.0)], Some(0.25));
        assert_eq!(sets.len(), 1);
        assert!(sets[0].0 == 0 && same(sets[0].1, 0.2));
        drop(v);

        // Next start: the music app is closed first, then opens with the lowered volume.
        let mut v = Volumes::load(path.clone());
        assert!(v.plan(&[live("game", false, 1.0)], None).is_empty());
        assert!(path.exists());
        assert_eq!(v.plan(&[live("song", true, 0.2)], None), vec![(0, 0.8)]);
        assert!(!path.exists());
    }

    #[test]
    fn sessions_of_one_app_move_together() {
        let path = temp("group");
        let mut v = Volumes::load(path.clone());
        v.plan(&[live("song", true, 0.8)], Some(0.5));
        // A second session opens at full volume: not a change by the user.
        let sets = v.plan(&[live("song", true, 1.0), live("song", true, 0.4)], Some(0.5));
        assert!(sets.len() == 1 && sets[0].0 == 0 && same(sets[0].1, 0.4));
        // Another app takes over the music: this one gets its volume back.
        let sets = v.plan(&[live("song", false, 0.4), live("song", false, 0.4)], Some(0.5));
        assert_eq!(sets, vec![(0, 0.8), (1, 0.8)]);
        assert!(!path.exists());
    }

    #[test]
    fn every_media_app_stays_for_the_whole_call() {
        let apps = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let mut c = Control::default();
        c.set_sources(&apps(&["Old.exe"]));
        c.set_sources(&apps(&["ytm-rs.exe"]));
        assert_eq!(c.sources, ["ytm-rs.exe"]);
        c.in_call = true;
        c.set_sources(&apps(&["Brave", "ytm-rs.exe"]));
        c.set_sources(&[]);
        assert_eq!(c.sources, ["ytm-rs.exe", "Brave"]);
    }

    #[test]
    fn media_session_finds_its_app() {
        let yes = [
            ("ytm-rs.exe", r"D:\apps\ytm-rs.exe"),
            ("Brave._crx_abc", r"C:\Program Files\Brave\brave.exe"),
            ("MSEdge", r"C:\Edge\msedge.exe"),
            ("com.github.th-ch.youtube-music", r"C:\x\YouTube Music.exe"),
            ("308046B0AF4A39CB", r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            (
                "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
                r"C:\Program Files\WindowsApps\Microsoft.ZuneMusic_11.2_x64__8wekyb3d8bbwe\Microsoft.Media.Player.exe",
            ),
        ];
        for (app, exe) in yes {
            assert!(plays_music(app, exe), "{app}");
        }
        assert!(!plays_music("ytm-rs.exe", r"C:\Roblox\RobloxPlayerBeta.exe"));
        assert!(!plays_music("com.squirrel.Discord.Discord", r"C:\Discord\Discord.exe"));
        assert!(!plays_music("", r"C:\x\a.exe"));
        assert!(is_discord(r"C:\Users\a\AppData\Local\DiscordPTB\app-1\DiscordPTB.exe"));
    }
}
