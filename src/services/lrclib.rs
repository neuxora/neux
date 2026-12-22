use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub synced: Vec<LyricLine>,
    pub plain: Option<String>,
    pub track_name: Option<String>,
    pub artist_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibEntry {
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

/// Parse LRC-formatted synced lyrics (`[mm:ss.xx]` or `[mm:ss.xxx]`) into sorted `LyricLine`s.
/// Supports multiple timestamps on a single line (e.g. `[00:12.00][01:05.50]Chorus`).
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();

    for raw_line in lrc.lines() {
        let mut rest = raw_line.trim();
        let mut timestamps = Vec::new();

        while rest.starts_with('[') {
            if let Some(close_idx) = rest.find(']') {
                let tag = &rest[1..close_idx];
                if let Some(ms) = parse_lrc_timestamp(tag) {
                    timestamps.push(ms);
                    rest = &rest[close_idx + 1..];
                    continue;
                }
            }
            break;
        }

        if timestamps.is_empty() {
            continue;
        }

        let text = rest.trim().to_string();
        for time_ms in timestamps {
            lines.push(LyricLine {
                time_ms,
                text: text.clone(),
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let (min_str, sec_part) = tag.split_once(':')?;
    let mins: u64 = min_str.trim().parse().ok()?;
    let (sec_str, frac_str) = match sec_part.split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (sec_part, None),
    };
    let secs: u64 = sec_str.trim().parse().ok()?;
    let millis: u64 = match frac_str {
        Some(f) => {
            let trimmed = f.trim();
            if trimmed.is_empty() {
                0
            } else if trimmed.len() == 1 {
                trimmed.parse::<u64>().ok()? * 100
            } else if trimmed.len() == 2 {
                trimmed.parse::<u64>().ok()? * 10
            } else {
                trimmed.get(..3)?.parse::<u64>().ok()?
            }
        }
        None => 0,
    };
    Some(mins * 60_000 + secs * 1_000 + millis)
}

/// Strip noisy suffixes commonly appended by YouTube, YouTube Music, and Spotify
/// (e.g. `(Official Video)`, `[Lyrics]`, `(feat. ...)`, `- Remastered 2023`, `| ...`).
pub fn clean_track_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Drop pipe-delimited channel/extra tags: "Song Title | Official MV"
    if let Some((left, _)) = s.split_once(" | ") {
        if !left.trim().is_empty() {
            s = left.trim().to_string();
        }
    }
    // Strip trailing bracketed/parenthesized metadata segments.
    loop {
        let trimmed = s.trim_end();
        let next = strip_trailing_meta_group(trimmed);
        if next.len() == trimmed.len() {
            s = trimmed.to_string();
            break;
        }
        s = next.to_string();
    }
    // Strip trailing " - Remastered...", " - Radio Edit", " - Live...", " - Single Version", " - Acoustic"
    for sep in [" - ", " — ", " – "] {
        if let Some(idx) = s.rfind(sep) {
            let tail = s[idx + sep.len()..].trim().to_ascii_lowercase();
            let is_noise = tail.contains("remaster")
                || tail.contains("official")
                || tail.contains("lyric")
                || tail.contains("radio edit")
                || tail.contains("single version")
                || tail.contains("album version")
                || tail.contains("audio")
                || tail.contains("video")
                || tail.contains("mv")
                || tail.contains("hd")
                || tail.contains("4k")
                || tail.starts_with("feat")
                || tail.starts_with("ft.")
                || tail.starts_with("live");
            if is_noise && !s[..idx].trim().is_empty() {
                s = s[..idx].trim().to_string();
            }
        }
    }
    // Strip inline "feat. ..." / "ft. ..." at end without parentheses
    let lower = s.to_ascii_lowercase();
    for marker in [" feat. ", " ft. ", " featuring "] {
        if let Some(idx) = lower.find(marker) {
            if idx > 0 {
                s = s[..idx].trim().to_string();
                break;
            }
        }
    }
    s.trim().to_string()
}

fn strip_trailing_meta_group(s: &str) -> &str {
    let (open, close) = if s.ends_with(')') {
        ('(', ')')
    } else if s.ends_with(']') {
        ('[', ']')
    } else if s.ends_with('】') {
        ('【', '】')
    } else {
        return s;
    };
    let Some(open_idx) = s.rfind(open) else {
        return s;
    };
    if open_idx == 0 {
        return s;
    }
    let inner = s[open_idx + open.len_utf8()..s.len() - close.len_utf8()]
        .trim()
        .to_ascii_lowercase();
    let is_meta = inner.contains("official")
        || inner.contains("video")
        || inner.contains("audio")
        || inner.contains("lyric")
        || inner.contains("mv")
        || inner.contains("m/v")
        || inner.contains("remaster")
        || inner.contains("feat")
        || inner.contains("ft.")
        || inner.contains("prod.")
        || inner.contains("visualizer")
        || inner.contains("hd")
        || inner.contains("4k")
        || inner.contains("live")
        || inner.contains("version")
        || inner.contains("edit")
        || inner.contains("explicit")
        || inner.contains("clean")
        || inner.contains("bonus")
        || inner.contains("ost");
    if is_meta {
        s[..open_idx].trim_end()
    } else {
        s
    }
}

/// Clean noisy artist strings from YouTube/browser SMTC (`Artist - Topic`, `ArtistVEVO`, `A, B`).
pub fn clean_artist_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for suffix in [" - Topic", " – Topic", " — Topic", " Official", " Music"] {
        if s.len() > suffix.len()
            && s.get(s.len() - suffix.len()..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
        {
            s.truncate(s.len() - suffix.len());
            s = s.trim().to_string();
        }
    }
    if s.len() > 4
        && s.get(s.len() - 4..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case("vevo"))
    {
        s.truncate(s.len() - 4);
        s = s.trim().to_string();
    }
    // When multiple artists are comma/bullet-separated, keep primary artist for cleaner matching.
    for sep in [", ", " & ", " x ", " X ", " • ", " · "] {
        if let Some((first, _)) = s.split_once(sep) {
            if first.trim().len() >= 2 {
                s = first.trim().to_string();
                break;
            }
        }
    }
    s
}

/// Split `"Artist - Title"` patterns common in YouTube / browser tabs.
pub fn split_artist_title(raw_title: &str) -> Option<(String, String)> {
    for sep in [" - ", " — ", " – "] {
        if let Some((left, right)) = raw_title.split_once(sep) {
            let a = clean_artist_name(left);
            let t = clean_track_title(right);
            if !a.is_empty() && !t.is_empty() {
                return Some((a, t));
            }
        }
    }
    None
}

fn lyrics_cache() -> &'static Mutex<HashMap<String, Option<LyricsResult>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<LyricsResult>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn entry_to_result(entry: LrclibEntry) -> Option<LyricsResult> {
    let synced = entry
        .synced_lyrics
        .as_deref()
        .map(parse_lrc)
        .unwrap_or_default();
    let plain = entry
        .plain_lyrics
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if synced.is_empty() && plain.is_none() {
        return None;
    }
    Some(LyricsResult {
        synced,
        plain,
        track_name: entry.track_name,
        artist_name: entry.artist_name,
    })
}

fn pick_best_entry(
    entries: Vec<LrclibEntry>,
    target_artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
) -> Option<LyricsResult> {
    let artist_lc = target_artist.trim().to_ascii_lowercase();
    let best = entries.into_iter().max_by(|a, b| {
        let score = |e: &LrclibEntry| -> i64 {
            let mut s = 0i64;
            if e.synced_lyrics.as_deref().is_some_and(|v| !v.trim().is_empty()) {
                s += 1000;
            }
            if e.plain_lyrics.as_deref().is_some_and(|v| !v.trim().is_empty()) {
                s += 100;
            }
            if !artist_lc.is_empty() {
                if let Some(ea) = e.artist_name.as_deref() {
                    let ea_lc = ea.to_ascii_lowercase();
                    if ea_lc == artist_lc {
                        s += 250;
                    } else if ea_lc.contains(&artist_lc) || artist_lc.contains(&ea_lc) {
                        s += 120;
                    }
                }
            }
            if let (Some(target_dur), Some(entry_dur)) = (duration_secs, e.duration) {
                let diff = (target_dur - entry_dur).abs();
                s -= (diff * 8.0) as i64;
            }
            if let (Some(target_alb), Some(entry_alb)) = (album, e.album_name.as_deref()) {
                if entry_alb.eq_ignore_ascii_case(target_alb) {
                    s += 40;
                }
            }
            s
        };
        score(a).cmp(&score(b))
    })?;
    entry_to_result(best)
}

async fn get_with_retry(
    client: &reqwest::Client,
    url: &str,
    query: &[(&str, String)],
) -> Result<reqwest::Response, String> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        match client.get(url).query(query).send().await {
            Ok(resp) => {
                if resp.status().is_server_error() && attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    continue;
                }
                return Ok(resp);
            }
            Err(e) => {
                last_err = format!("lrclib request failed: {e}");
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                }
            }
        }
    }
    Err(last_err)
}

async fn query_search(
    client: &reqwest::Client,
    query: &[(&str, String)],
    target_artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
) -> Result<Option<LyricsResult>, String> {
    let resp = get_with_retry(client, "https://lrclib.net/api/search", query).await?;
    if !resp.status().is_success() {
        return Err(format!("lrclib returned HTTP {}", resp.status()));
    }
    let entries: Vec<LrclibEntry> = resp
        .json()
        .await
        .map_err(|e| format!("lrclib json parse failed: {e}"))?;
    if entries.is_empty() {
        return Ok(None);
    }
    Ok(pick_best_entry(entries, target_artist, album, duration_secs))
}

/// Multi-stage smart LRCLIB lookup with YouTube/Spotify title cleaning, `"Artist - Title"`
/// splitting, free-text `?q=` fallback, in-memory caching, and automatic transient retry.
pub async fn search_lyrics(
    track: &str,
    artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
) -> Result<Option<LyricsResult>, String> {
    let raw_track = track.trim();
    let raw_artist = artist.trim();
    if raw_track.is_empty() {
        return Ok(None);
    }

    let cache_key = format!(
        "{}::{}::{}",
        raw_track.to_ascii_lowercase(),
        raw_artist.to_ascii_lowercase(),
        duration_secs.map(|d| d.round() as i64).unwrap_or(-1)
    );
    if let Ok(guard) = lyrics_cache().lock() {
        if let Some(cached) = guard.get(&cache_key) {
            return Ok(cached.clone());
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Neux/1.0")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;

    let clean_track = clean_track_title(raw_track);
    let clean_artist = clean_artist_name(raw_artist);

    // Stage 1: Exact /api/get when track + artist + duration are available (fastest & sharpest).
    if !clean_track.is_empty() && !clean_artist.is_empty() {
        if let Some(dur) = duration_secs.filter(|d| *d > 5.0) {
            let mut q = vec![
                ("track_name", clean_track.clone()),
                ("artist_name", clean_artist.clone()),
                ("duration", format!("{}", dur.round() as u64)),
            ];
            if let Some(alb) = album.map(str::trim).filter(|s| !s.is_empty()) {
                q.push(("album_name", alb.to_string()));
            }
            if let Ok(resp) = get_with_retry(&client, "https://lrclib.net/api/get", &q).await {
                if resp.status().is_success() {
                    if let Ok(entry) = resp.json::<LrclibEntry>().await {
                        if let Some(res) = entry_to_result(entry) {
                            cache_store(&cache_key, Some(res.clone()));
                            return Ok(Some(res));
                        }
                    }
                }
            }
        }
    }

    // Stage 2: /api/search with cleaned track + cleaned artist (intentionally omitting album_name).
    let mut had_network_err = None;
    if !clean_track.is_empty() {
        let mut q = vec![("track_name", clean_track.clone())];
        if !clean_artist.is_empty() {
            q.push(("artist_name", clean_artist.clone()));
        }
        match query_search(&client, &q, &clean_artist, album, duration_secs).await {
            Ok(Some(res)) => {
                cache_store(&cache_key, Some(res.clone()));
                return Ok(Some(res));
            }
            Ok(None) => {}
            Err(e) => had_network_err = Some(e),
        }
    }

    // Stage 3: YouTube / browser "Artist - Song" title split.
    if let Some((split_artist, split_track)) = split_artist_title(raw_track) {
        let q = vec![
            ("track_name", split_track.clone()),
            ("artist_name", split_artist.clone()),
        ];
        if let Ok(Some(res)) = query_search(&client, &q, &split_artist, None, duration_secs).await {
            cache_store(&cache_key, Some(res.clone()));
            return Ok(Some(res));
        }
        let q_free = vec![("q", format!("{split_artist} {split_track}"))];
        if let Ok(Some(res)) = query_search(&client, &q_free, &split_artist, None, duration_secs).await {
            cache_store(&cache_key, Some(res.clone()));
            return Ok(Some(res));
        }
    }

    // Stage 4: Free-text ?q= fallback (track + artist, then track only).
    if !clean_track.is_empty() {
        if !clean_artist.is_empty() {
            let q = vec![("q", format!("{clean_track} {clean_artist}"))];
            match query_search(&client, &q, &clean_artist, album, duration_secs).await {
                Ok(Some(res)) => {
                    cache_store(&cache_key, Some(res.clone()));
                    return Ok(Some(res));
                }
                Ok(None) => {}
                Err(e) => had_network_err = Some(e),
            }
        }
        let q_track_only = vec![("q", clean_track.clone())];
        match query_search(&client, &q_track_only, &clean_artist, album, duration_secs).await {
            Ok(Some(res)) => {
                cache_store(&cache_key, Some(res.clone()));
                return Ok(Some(res));
            }
            Ok(None) => {}
            Err(e) => had_network_err = Some(e),
        }
    }

    // Only cache genuine misses (not transient network failures, so caller can retry).
    if let Some(err) = had_network_err {
        return Err(err);
    }
    cache_store(&cache_key, None);
    Ok(None)
}

fn cache_store(key: &str, value: Option<LyricsResult>) {
    if let Ok(mut guard) = lyrics_cache().lock() {
        if guard.len() >= 128 {
            guard.clear();
        }
        guard.insert(key.to_string(), value);
    }
}

/// Convert the "lyrics lead" setting (seconds) to milliseconds; negative/NaN -> 0.
pub fn lead_ms(seconds: f32) -> u64 {
    (seconds * 1000.0).round().max(0.0) as u64
}

/// Index of the last non-empty synced line whose time is <= `pos_ms + lead_ms`.
pub fn current_lyric_index(lines: &[LyricLine], pos_ms: u64, lead_ms: u64) -> Option<usize> {
    let pos = pos_ms.saturating_add(lead_ms);
    lines
        .iter()
        .rposition(|l| l.time_ms <= pos && !l.text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ll(t: u64, s: &str) -> LyricLine {
        LyricLine { time_ms: t, text: s.to_string() }
    }

    #[test]
    fn lead_offset_values_map() {
        assert_eq!(lead_ms(0.0), 0);
        assert_eq!(lead_ms(0.3), 300);
        assert_eq!(lead_ms(0.6), 600);
        assert_eq!(lead_ms(1.0), 1000);
        assert_eq!(lead_ms(-1.0), 0);
    }

    #[test]
    fn current_index_respects_lead_and_gaps() {
        let l = vec![ll(1000, "a"), ll(2000, ""), ll(3000, "b")];
        assert_eq!(current_lyric_index(&l, 500, 0), None);
        assert_eq!(current_lyric_index(&l, 700, 300), Some(0));
        assert_eq!(current_lyric_index(&l, 2500, 0), Some(0)); // blank gap keeps previous
        assert_eq!(current_lyric_index(&l, 2700, 300), Some(2));
        assert_eq!(current_lyric_index(&[], 5000, 0), None);
    }

    #[test]
    fn cleans_youtube_and_spotify_titles_and_artists() {
        assert_eq!(
            clean_track_title("Blinding Lights (Official Music Video) [4K]"),
            "Blinding Lights"
        );
        assert_eq!(
            clean_track_title("Bohemian Rhapsody - Remastered 2011"),
            "Bohemian Rhapsody"
        );
        assert_eq!(
            clean_track_title("Stay (feat. Justin Bieber) | Official Audio"),
            "Stay"
        );
        assert_eq!(clean_artist_name("The Weeknd - Topic"), "The Weeknd");
        assert_eq!(clean_artist_name("TaylorSwiftVEVO"), "TaylorSwift");
        assert_eq!(clean_artist_name("Coldplay, BTS"), "Coldplay");
        assert_eq!(
            split_artist_title("NIKI - Every Summertime (Official Music Video)"),
            Some(("NIKI".to_string(), "Every Summertime".to_string()))
        );
    }

    #[test]
    fn multibyte_artist_names_do_not_panic_on_suffix_checks() {
        assert_eq!(clean_artist_name("キabcd"), "キabcd");
        assert_eq!(clean_artist_name("キabcdefg"), "キabcdefg");
        assert_eq!(clean_artist_name("キab"), "キab");
        assert_eq!(clean_artist_name("ヨルシカVEVO"), "ヨルシカ");
        assert_eq!(clean_artist_name("幾田りら Official"), "幾田りら");
        assert_eq!(clean_artist_name("キキ - Topic"), "キキ");
    }

    #[test]
    fn parses_and_sorts_lrc_timestamps() {
        let sample = "\
[ar:Artist Name]
[01:02.50]Second line
[00:10.25]First line
[00:10.25][02:00.005]Chorus line
";
        let parsed = parse_lrc(sample);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].time_ms, 10_250);
        assert_eq!(parsed[0].text, "First line");
        assert_eq!(parsed[1].time_ms, 10_250);
        assert_eq!(parsed[1].text, "Chorus line");
        assert_eq!(parsed[2].time_ms, 62_500);
        assert_eq!(parsed[2].text, "Second line");
        assert_eq!(parsed[3].time_ms, 120_005);
        assert_eq!(parsed[3].text, "Chorus line");

        // Malformed non-ASCII fractional timestamps must be skipped, not panic.
        let mixed = parse_lrc("[00:10.aキ]broken\n[00:10.25]ok");
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].text, "ok");
    }
}
