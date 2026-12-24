use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::platform::events::{AppEvent, EventBus};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub art_hash: Option<String>,
    pub source_app: String,
    pub has_session: bool,
}

#[derive(Clone)]
pub struct CachedAsset {
    /// Shared, because the Notch looks the playing cover up on every frame.
    pub bytes: Arc<[u8]>,
    pub mime: &'static str,
}

/// Bounded in-memory LRU cache backing `xarr-art://localhost/<hash>` and `xarr-art://localhost/icon/<hash>`.
pub struct ArtCache {
    max_entries: usize,
    entries: Mutex<HashMap<String, CachedAsset>>,
    order: Mutex<VecDeque<String>>,
}

impl Default for ArtCache {
    fn default() -> Self {
        Self::new(64)
    }
}

impl ArtCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(8),
            entries: Mutex::new(HashMap::new()),
            order: Mutex::new(VecDeque::new()),
        }
    }

    pub fn insert(&self, key: String, bytes: Vec<u8>, mime: &'static str) {
        if let (Ok(mut map), Ok(mut order)) = (self.entries.lock(), self.order.lock()) {
            if !map.contains_key(&key) {
                while order.len() >= self.max_entries {
                    if let Some(oldest) = order.pop_front() {
                        map.remove(&oldest);
                    }
                }
                order.push_back(key.clone());
            }
            map.insert(key, CachedAsset { bytes: bytes.into(), mime });
        }
    }

    pub fn get(&self, key: &str) -> Option<CachedAsset> {
        self.entries.lock().ok().and_then(|m| m.get(key).cloned())
    }
}

/// Position estimate between SMTC polls: snapshot + elapsed while playing, clamped to duration.
pub fn extrapolate_position(pos_ms: u64, duration_ms: u64, playing: bool, elapsed_ms: u64) -> u64 {
    if !playing {
        return pos_ms;
    }
    let p = pos_ms.saturating_add(elapsed_ms);
    if duration_ms > 0 {
        p.min(duration_ms)
    } else {
        p
    }
}

/// Fast deterministic 64-bit FNV-1a hex digest for album art & shell icon cache keys.
pub fn fnv1a_hex(data: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else {
        "application/octet-stream"
    }
}

pub struct MediaController {
    state: Mutex<MediaState>,
    pub art_cache: Arc<ArtCache>,
}

impl MediaController {
    pub fn new(art_cache: Arc<ArtCache>) -> Self {
        Self {
            state: Mutex::new(MediaState::default()),
            art_cache,
        }
    }

    pub fn get_state(&self) -> MediaState {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn set_state_if_changed(&self, next: MediaState) -> bool {
        if let Ok(mut guard) = self.state.lock() {
            if *guard != next {
                *guard = next;
                return true;
            }
        }
        false
    }

    pub fn spawn_watcher(self: &Arc<Self>, bus: EventBus) {
        let controller = Arc::clone(self);
        std::thread::Builder::new()
            .name("neux-smtc-media".to_string())
            .spawn(move || {
                #[cfg(windows)]
                {
                    use windows::Win32::System::Com::{
                        CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED,
                    };
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    }
                    let mut last_art_track_key = String::new();
                    let mut last_art_hash: Option<String> = None;

                    loop {
                        let next = poll_smtc_state(
                            &controller.art_cache,
                            &mut last_art_track_key,
                            &mut last_art_hash,
                        );
                        if controller.set_state_if_changed(next.clone()) {
                            bus.emit(AppEvent::MediaChanged(next.clone()));
                        }
                        let sleep_ms = if next.playing { 500 } else { 1000 };
                        std::thread::sleep(Duration::from_millis(sleep_ms));
                    }

                    #[allow(unreachable_code)]
                    unsafe {
                        CoUninitialize();
                    }
                }
            })
            .ok();
    }

    /// Fire-and-forget SMTC pause (own MTA thread; used for the adhan auto-pause).
    pub fn pause_detached(&self) {
        #[cfg(windows)]
        {
            let _ = std::thread::Builder::new().name("neux-smtc-pause".into()).spawn(|| {
                use windows::Win32::System::Com::{
                    CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED,
                };
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let _ = with_current_session(|s| s.TryPauseAsync().and_then(|op| op.get()).map(|_| ()));
                unsafe {
                    CoUninitialize();
                }
            });
        }
    }

    pub fn toggle_play(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            with_current_session(|session| {
                session
                    .TryTogglePlayPauseAsync()
                    .and_then(|op| op.get())
                    .map(|_| ())
            })
        }
        #[cfg(not(windows))]
        {
            Ok(())
        }
    }

    pub fn next_track(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            with_current_session(|session| {
                session
                    .TrySkipNextAsync()
                    .and_then(|op| op.get())
                    .map(|_| ())
            })
        }
        #[cfg(not(windows))]
        {
            Ok(())
        }
    }

    pub fn prev_track(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            with_current_session(|session| {
                session
                    .TrySkipPreviousAsync()
                    .and_then(|op| op.get())
                    .map(|_| ())
            })
        }
        #[cfg(not(windows))]
        {
            Ok(())
        }
    }

    pub fn seek(&self, position_ms: u64) -> Result<(), String> {
        #[cfg(windows)]
        {
            // SMTC TryChangePlaybackPositionAsync expects 100-nanosecond ticks.
            let ticks = (position_ms as i64).saturating_mul(10_000);
            with_current_session(|session| {
                session
                    .TryChangePlaybackPositionAsync(ticks)
                    .and_then(|op| op.get())
                    .map(|_| ())
            })
        }
        #[cfg(not(windows))]
        {
            let _ = position_ms;
            Ok(())
        }
    }
}

#[cfg(windows)]
fn with_current_session<F>(f: F) -> Result<(), String>
where
    F: FnOnce(
        &windows::Media::Control::GlobalSystemMediaTransportControlsSession,
    ) -> windows::core::Result<()>,
{
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;

    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|op| op.get())
        .map_err(|e| format!("SMTC manager unavailable: {e}"))?;
    let session = mgr
        .GetCurrentSession()
        .map_err(|e| format!("no active media session: {e}"))?;
    f(&session).map_err(|e| format!("SMTC command failed: {e}"))
}

#[cfg(windows)]
fn poll_smtc_state(
    art_cache: &ArtCache,
    last_art_track_key: &mut String,
    last_art_hash: &mut Option<String>,
) -> MediaState {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Storage::Streams::IRandomAccessStreamReference;

    let Ok(mgr) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|op| op.get())
    else {
        return MediaState::default();
    };

    let Ok(session) = mgr.GetCurrentSession() else {
        last_art_track_key.clear();
        *last_art_hash = None;
        return MediaState::default();
    };

    let source_app = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    let playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|status| status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (position_ms, duration_ms) = session
        .GetTimelineProperties()
        .map(|tl| {
            let pos = tl.Position().map(|d| (d.Duration.max(0) / 10_000) as u64).unwrap_or(0);
            let end = tl.EndTime().map(|d| (d.Duration.max(0) / 10_000) as u64).unwrap_or(0);
            (pos, end)
        })
        .unwrap_or((0, 0));

    let props_res: Option<(String, String, String, Option<IRandomAccessStreamReference>)> = session
        .TryGetMediaPropertiesAsync()
        .and_then(|op| op.get())
        .ok()
        .map(|props| {
            let t = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
            let a = props.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();
            let al = props.AlbumTitle().map(|s| s.to_string_lossy()).unwrap_or_default();
            let thumb = props.Thumbnail().ok();
            (t, a, al, thumb)
        });

    let (title, artist, album, thumb_ref) = match props_res {
        Some(v) => v,
        None => (String::new(), String::new(), String::new(), None),
    };

    // Preserve previous art state on transient SMTC failures or empty titles; on track change
    // clear art and retry every poll while `last_art_hash` is still None.
    if !title.is_empty() {
        let track_key = format!("{source_app}::{title}::{artist}::{album}");
        if track_key != *last_art_track_key {
            *last_art_track_key = track_key;
            *last_art_hash = None;
        }
        if last_art_hash.is_none() {
            *last_art_hash = thumb_ref.and_then(|thumb| read_thumbnail_to_cache(&thumb, art_cache));
        }
    }

    MediaState {
        title,
        artist,
        album,
        playing,
        position_ms,
        duration_ms,
        art_hash: last_art_hash.clone(),
        source_app,
        has_session: true,
    }
}

#[cfg(windows)]
fn read_thumbnail_to_cache(
    thumb: &windows::Storage::Streams::IRandomAccessStreamReference,
    art_cache: &ArtCache,
) -> Option<String> {
    use windows::Storage::Streams::DataReader;

    let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 10 * 1024 * 1024 {
        return None;
    }
    let target = size as usize;
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let mut buf = Vec::with_capacity(target);
    while buf.len() < target {
        let remaining = (target - buf.len()) as u32;
        let loaded = reader.LoadAsync(remaining).ok()?.get().ok()?;
        if loaded == 0 {
            break;
        }
        let mut chunk = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut chunk).ok()?;
        buf.extend_from_slice(&chunk);
    }
    if buf.len() != target {
        return None;
    }
    let mime = sniff_image_mime(&buf);
    if mime == "application/octet-stream" {
        return None;
    }
    let hash = fnv1a_hex(&buf);
    art_cache.insert(hash.clone(), buf, mime);
    Some(hash)
}

#[cfg(test)]
mod tests {
    use super::extrapolate_position;

    #[test]
    fn extrapolation_clamps_and_respects_pause() {
        assert_eq!(extrapolate_position(1000, 5000, true, 500), 1500);
        assert_eq!(extrapolate_position(4900, 5000, true, 500), 5000);
        assert_eq!(extrapolate_position(1000, 5000, false, 500), 1000);
        assert_eq!(extrapolate_position(1000, 0, true, 500), 1500);
    }
}
