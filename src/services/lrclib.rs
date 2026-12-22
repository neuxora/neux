use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::services::romanize::{
    normalize_key, normalize_text, romanize_line, romanize_lines,
};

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
    #[serde(default)]
    pub romaji: Vec<Option<String>>,
    #[serde(default)]
    pub plain_romaji: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricsMatchOptions {
    pub strict_duration: bool,
    pub duration_tolerance_secs: f64,
}

impl Default for LyricsMatchOptions {
    fn default() -> Self {
        Self {
            strict_duration: true,
            duration_tolerance_secs: 5.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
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

fn strip_suffix_ci(s: &str, suffix: &str) -> Option<String> {
    let len = s.len();
    let slen = suffix.len();
    if len > slen
        && s.get(len - slen..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
    {
        Some(s[..len - slen].trim_end().to_string())
    } else {
        None
    }
}

fn strip_feat_suffix(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    for marker in [" feat. ", " ft. ", " featuring ", " feat.", " ft."] {
        if let Some(idx) = lower.find(marker) {
            if idx > 0 && s.is_char_boundary(idx) && !s[..idx].trim().is_empty() {
                return s[..idx].trim().to_string();
            }
        }
    }
    s.trim().to_string()
}

/// Strip noisy suffixes commonly appended by YouTube, YouTube Music, and Spotify
/// (e.g. `(Official Video)`, `[M/V]`, `[Lyrics]`, `(feat. ...)`, `- Remastered 2023`, `| ...`).
pub fn clean_track_title(raw: &str) -> String {
    let mut s = normalize_text(raw);
    loop {
        let before = s.clone();
        for suffix in [" - Topic", " – Topic", " — Topic", " VEVO"] {
            if let Some(next) = strip_suffix_ci(&s, suffix) {
                s = next;
                break;
            }
        }
        if s == before {
            break;
        }
    }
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
    loop {
        let mut changed = false;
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
                    || tail.contains("topic")
                    || tail.contains("cover")
                    || tail.starts_with("feat")
                    || tail.starts_with("ft.")
                    || tail.starts_with("live");
                if is_noise && !s[..idx].trim().is_empty() {
                    s = s[..idx].trim().to_string();
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // Strip trailing standalone noise tokens: " Lyrics", " HD", " 4K", " MV", " M/V"
    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for token in [" lyrics", " hd", " 4k", " mv", " m/v"] {
            if lower.ends_with(token) && s.len() > token.len() {
                let head = &s[..s.len() - token.len()];
                if !head.trim().is_empty() {
                    s = head.trim_end().to_string();
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    strip_feat_suffix(&s)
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
        || inner.contains("cover")
        || inner.contains("topic")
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
    let mut s = normalize_text(raw);
    loop {
        let trimmed = s.trim_end();
        let next = strip_trailing_meta_group(trimmed);
        if next.len() == trimmed.len() {
            s = trimmed.to_string();
            break;
        }
        s = next.to_string();
    }
    loop {
        let before = s.clone();
        for suffix in [" - Topic", " – Topic", " — Topic", " Official", " Music", "vevo"] {
            if let Some(next) = strip_suffix_ci(&s, suffix) {
                s = next;
                break;
            }
        }
        if s == before {
            break;
        }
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
    s.trim().to_string()
}

/// Split `"Artist - Title"` patterns common in YouTube / browser tabs.
pub fn split_artist_title(raw_title: &str) -> Option<(String, String)> {
    let norm = normalize_text(raw_title);
    for sep in [" - ", " — ", " – "] {
        if let Some((left, right)) = norm.split_once(sep) {
            let a = clean_artist_name(left);
            let t = clean_track_title(right);
            if !a.is_empty() && !t.is_empty() {
                return Some((a, t));
            }
        }
    }
    None
}

fn push_candidate(out: &mut Vec<(String, String)>, artist: String, title: String) {
    if artist.is_empty() || title.is_empty() {
        return;
    }
    if !out.iter().any(|(a, t)| *a == artist && *t == title) {
        out.push((artist, title));
    }
}

fn artist_matches(known_key: &str, candidate: &str) -> bool {
    if known_key.is_empty() {
        return false;
    }
    let key = normalize_key(candidate);
    !key.is_empty() && (key == known_key || key.contains(known_key) || known_key.contains(&key))
}

/// Both `Artist - Title` and `Title - Artist` orientations for a noisy YouTube/browser title.
/// The orientation matching the known SMTC artist is returned first.
pub fn title_artist_candidates(raw_title: &str, known_artist: &str) -> Vec<(String, String)> {
    let norm = normalize_text(raw_title);
    let known_key = normalize_key(&clean_artist_name(known_artist));
    let mut out = Vec::new();
    for sep in [" - ", " — ", " – "] {
        if let Some((left, right)) = norm.split_once(sep) {
            let a1 = clean_artist_name(left);
            let t1 = clean_track_title(right);
            let a2 = clean_artist_name(right);
            let t2 = clean_track_title(left);
            let m1 = artist_matches(&known_key, &a1);
            let m2 = artist_matches(&known_key, &a2);
            if m2 && !m1 {
                push_candidate(&mut out, a2, t2);
                push_candidate(&mut out, a1, t1);
            } else {
                push_candidate(&mut out, a1, t1);
                push_candidate(&mut out, a2, t2);
            }
            break;
        }
    }
    out
}

pub fn normalize_track_key(track: &str, artist: &str, duration_secs: Option<f64>) -> String {
    let t = normalize_key(&clean_track_title(track));
    let a = normalize_key(&clean_artist_name(artist));
    let d = duration_secs.map(|d| d.round() as i64).unwrap_or(-1);
    format!("{t}::{a}::{d}")
}

fn lyrics_cache() -> &'static Mutex<HashMap<String, Option<LyricsResult>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<LyricsResult>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn clear_cache() {
    if let Ok(mut guard) = lyrics_cache().lock() {
        guard.clear();
    }
}

fn lyrics_cache_key(
    track: &str,
    artist: &str,
    duration_secs: Option<f64>,
    opts: LyricsMatchOptions,
) -> String {
    format!(
        "{}::strict={}::tol={:.2}",
        normalize_track_key(track, artist, duration_secs),
        opts.strict_duration,
        opts.duration_tolerance_secs.max(0.0)
    )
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
    let romaji = romanize_lines(&synced, true, true);
    let plain_romaji = plain.as_deref().and_then(|p| {
        let mut any = false;
        let lines: Vec<String> = p
            .lines()
            .map(|line| match romanize_line(line, true, true) {
                Some(r) => {
                    any = true;
                    r
                }
                None => line.to_string(),
            })
            .collect();
        if any {
            Some(lines.join("\n"))
        } else {
            None
        }
    });
    Some(LyricsResult {
        synced,
        plain,
        track_name: entry.track_name,
        artist_name: entry.artist_name,
        romaji,
        plain_romaji,
    })
}

fn score_candidate(
    entry: &LrclibEntry,
    target_title: &str,
    target_artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
    opts: LyricsMatchOptions,
) -> Option<i64> {
    let has_synced = entry
        .synced_lyrics
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty());
    let has_plain = entry
        .plain_lyrics
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty());
    if !has_synced && !has_plain {
        return None;
    }
    let mut score = 0i64;
    if has_synced {
        score += 1000;
    }
    if has_plain {
        score += 100;
    }
    let target_artist_key = normalize_key(&clean_artist_name(target_artist));
    let entry_artist_key = normalize_key(&clean_artist_name(
        entry.artist_name.as_deref().unwrap_or(""),
    ));
    if !target_artist_key.is_empty() && !entry_artist_key.is_empty() {
        if entry_artist_key == target_artist_key {
            score += 250;
        } else if entry_artist_key.contains(&target_artist_key)
            || target_artist_key.contains(&entry_artist_key)
        {
            score += 120;
        }
    }
    let target_title_key = normalize_key(&clean_track_title(target_title));
    let entry_title_key = normalize_key(&clean_track_title(
        entry.track_name.as_deref().unwrap_or(""),
    ));
    if !target_title_key.is_empty() && !entry_title_key.is_empty() {
        if entry_title_key == target_title_key {
            score += 200;
        } else if entry_title_key.contains(&target_title_key)
            || target_title_key.contains(&entry_title_key)
        {
            score += 100;
        }
    }
    if let (Some(target_alb), Some(entry_alb)) = (
        album.map(str::trim).filter(|s| !s.is_empty()),
        entry.album_name.as_deref(),
    ) {
        if normalize_key(entry_alb) == normalize_key(target_alb) {
            score += 40;
        }
    }
    if let Some(target_dur) = duration_secs.filter(|d| *d > 5.0) {
        let tol = opts.duration_tolerance_secs.max(0.0);
        match entry.duration.filter(|d| *d > 0.0) {
            Some(entry_dur) => {
                let diff = (target_dur - entry_dur).abs();
                if diff <= tol {
                    score += 80;
                } else if opts.strict_duration {
                    return None;
                } else {
                    score -= (diff * 8.0).round() as i64;
                }
            }
            None => {
                score -= 60;
            }
        }
    }
    Some(score)
}

fn title_matches(target_title: &str, entry_title: Option<&str>) -> bool {
    let target = normalize_key(&clean_track_title(target_title));
    let entry = normalize_key(&clean_track_title(entry_title.unwrap_or("")));
    if target.is_empty() || entry.is_empty() {
        return false;
    }
    entry == target || entry.contains(&target) || target.contains(&entry)
}

fn pick_best_entry(
    entries: Vec<LrclibEntry>,
    target_title: &str,
    target_artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
    opts: LyricsMatchOptions,
) -> Option<LyricsResult> {
    let mut best: Option<(i64, LrclibEntry)> = None;
    for entry in entries {
        let Some(score) = score_candidate(
            &entry,
            target_title,
            target_artist,
            album,
            duration_secs,
            opts,
        ) else {
            continue;
        };
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, entry));
        }
    }
    best.and_then(|(_, entry)| entry_to_result(entry))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SearchEndpoint {
    Get,
    Search,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SearchStep {
    endpoint: SearchEndpoint,
    query: Vec<(String, String)>,
    target_title: String,
    target_artist: String,
}

fn push_step(
    steps: &mut Vec<SearchStep>,
    endpoint: SearchEndpoint,
    query: Vec<(String, String)>,
    target_title: &str,
    target_artist: &str,
) {
    if query.is_empty() {
        return;
    }
    if steps
        .iter()
        .any(|s| s.endpoint == endpoint && s.query == query)
    {
        return;
    }
    steps.push(SearchStep {
        endpoint,
        query,
        target_title: target_title.to_string(),
        target_artist: target_artist.to_string(),
    });
}

fn build_search_plan(
    raw_track: &str,
    raw_artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
) -> Vec<SearchStep> {
    let raw_track = raw_track.trim();
    let raw_artist = raw_artist.trim();
    let clean_track = clean_track_title(raw_track);
    let clean_artist = clean_artist_name(raw_artist);
    let primary_artist = clean_artist_name(raw_artist);
    let title_no_feat = strip_feat_suffix(&clean_track);
    let mut steps = Vec::new();

    // Tier 1: exact /api/get with cleaned title + artist + duration.
    if !clean_track.is_empty() && !clean_artist.is_empty() {
        if let Some(dur) = duration_secs.filter(|d| *d > 5.0) {
            let mut q = vec![
                ("track_name".to_string(), clean_track.clone()),
                ("artist_name".to_string(), clean_artist.clone()),
                ("duration".to_string(), format!("{}", dur.round() as u64)),
            ];
            if let Some(alb) = album.map(str::trim).filter(|s| !s.is_empty()) {
                q.push(("album_name".to_string(), alb.to_string()));
            }
            push_step(
                &mut steps,
                SearchEndpoint::Get,
                q,
                &clean_track,
                &clean_artist,
            );
        }
    }

    // Tier 2: /api/search with cleaned track + artist.
    if !clean_track.is_empty() {
        let mut q = vec![("track_name".to_string(), clean_track.clone())];
        if !clean_artist.is_empty() {
            q.push(("artist_name".to_string(), clean_artist.clone()));
        }
        push_step(
            &mut steps,
            SearchEndpoint::Search,
            q,
            &clean_track,
            &clean_artist,
        );
    }

    // Tier 3: track + primary artist / title without feat.
    if !clean_track.is_empty() && !primary_artist.is_empty() {
        if primary_artist != clean_artist {
            let q = vec![
                ("track_name".to_string(), clean_track.clone()),
                ("artist_name".to_string(), primary_artist.clone()),
            ];
            push_step(
                &mut steps,
                SearchEndpoint::Search,
                q,
                &clean_track,
                &primary_artist,
            );
        }
        if !title_no_feat.is_empty() && title_no_feat != clean_track {
            let q = vec![
                ("track_name".to_string(), title_no_feat.clone()),
                ("artist_name".to_string(), primary_artist.clone()),
            ];
            push_step(
                &mut steps,
                SearchEndpoint::Search,
                q,
                &title_no_feat,
                &primary_artist,
            );
        }
    }

    // Tier 4: split "Artist - Title" both orientations (track_name+artist_name then q=).
    for (artist, title) in title_artist_candidates(raw_track, raw_artist) {
        let q = vec![
            ("track_name".to_string(), title.clone()),
            ("artist_name".to_string(), artist.clone()),
        ];
        push_step(&mut steps, SearchEndpoint::Search, q, &title, &artist);
        let q_free = vec![("q".to_string(), format!("{artist} {title}"))];
        push_step(&mut steps, SearchEndpoint::Search, q_free, &title, &artist);
    }

    // Tier 5: free-text ?q= cleaned track+artist, then track only.
    if !clean_track.is_empty() {
        if !clean_artist.is_empty() {
            let q = vec![(
                "q".to_string(),
                format!("{clean_track} {clean_artist}"),
            )];
            push_step(
                &mut steps,
                SearchEndpoint::Search,
                q,
                &clean_track,
                &clean_artist,
            );
        }
        let q = vec![("q".to_string(), clean_track.clone())];
        push_step(
            &mut steps,
            SearchEndpoint::Search,
            q,
            &clean_track,
            &clean_artist,
        );
    }

    // Tier 6: ?q= raw title+artist when different from cleaned.
    let raw_q = format!("{raw_track} {raw_artist}").trim().to_string();
    let clean_q = format!("{clean_track} {clean_artist}").trim().to_string();
    if !raw_q.is_empty() && normalize_key(&raw_q) != normalize_key(&clean_q) {
        let q = vec![("q".to_string(), raw_q)];
        push_step(
            &mut steps,
            SearchEndpoint::Search,
            q,
            &clean_track,
            &clean_artist,
        );
    }

    steps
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
    target_title: &str,
    target_artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
    opts: LyricsMatchOptions,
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
    Ok(pick_best_entry(
        entries,
        target_title,
        target_artist,
        album,
        duration_secs,
        opts,
    ))
}

/// Multi-stage smart LRCLIB lookup with YouTube/Spotify title cleaning, `"Artist - Title"`
/// splitting, free-text `?q=` fallback, duration-aware scoring, in-memory caching, and retry.
pub async fn search_lyrics(
    track: &str,
    artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
    opts: LyricsMatchOptions,
) -> Result<Option<LyricsResult>, String> {
    let raw_track = track.trim();
    let raw_artist = artist.trim();
    if raw_track.is_empty() {
        return Ok(None);
    }

    let cache_key = lyrics_cache_key(raw_track, raw_artist, duration_secs, opts);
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

    let plan = build_search_plan(raw_track, raw_artist, album, duration_secs);
    let mut had_network_err: Option<String> = None;
    let mut fallback: Option<LyricsResult> = None;

    for step in plan {
        let query: Vec<(&str, String)> = step
            .query
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        match step.endpoint {
            SearchEndpoint::Get => {
                match get_with_retry(&client, "https://lrclib.net/api/get", &query).await {
                    Ok(resp) => {
                        if resp.status().is_success() {
                            if let Ok(entry) = resp.json::<LrclibEntry>().await {
                                if let Some(res) = entry_to_result(entry) {
                                    let strong = !res.synced.is_empty()
                                        && title_matches(
                                            &step.target_title,
                                            res.track_name.as_deref(),
                                        );
                                    if strong {
                                        cache_store(&cache_key, Some(res.clone()));
                                        return Ok(Some(res));
                                    }
                                    if fallback.is_none() {
                                        fallback = Some(res);
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => had_network_err = Some(e),
                }
            }
            SearchEndpoint::Search => {
                match query_search(
                    &client,
                    &query,
                    &step.target_title,
                    &step.target_artist,
                    album,
                    duration_secs,
                    opts,
                )
                .await
                {
                    Ok(Some(res)) => {
                        if title_matches(&step.target_title, res.track_name.as_deref()) {
                            cache_store(&cache_key, Some(res.clone()));
                            return Ok(Some(res));
                        }
                        if fallback.is_none() {
                            fallback = Some(res);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => had_network_err = Some(e),
                }
            }
        }
    }

    // Only cache genuine misses (not transient network failures, so caller can retry).
    if let Some(res) = fallback {
        cache_store(&cache_key, Some(res.clone()));
        return Ok(Some(res));
    }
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

/// Index of the last non-empty synced line at `pos_ms` shifted by a signed offset.
/// Positive offset means lyrics appear earlier.
pub fn current_lyric_index_offset(
    lines: &[LyricLine],
    pos_ms: u64,
    signed_offset_ms: i64,
) -> Option<usize> {
    let pos = pos_ms as i128 + signed_offset_ms as i128;
    if pos < 0 {
        return None;
    }
    let pos = pos.min(u64::MAX as i128) as u64;
    lines
        .iter()
        .rposition(|l| l.time_ms <= pos && !l.text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ll(t: u64, s: &str) -> LyricLine {
        LyricLine {
            time_ms: t,
            text: s.to_string(),
        }
    }

    fn entry(
        track: &str,
        artist: &str,
        duration: Option<f64>,
        synced: Option<&str>,
        plain: Option<&str>,
    ) -> LrclibEntry {
        LrclibEntry {
            track_name: Some(track.to_string()),
            artist_name: Some(artist.to_string()),
            album_name: None,
            duration,
            synced_lyrics: synced.map(str::to_string),
            plain_lyrics: plain.map(str::to_string),
        }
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
    fn current_index_offset_handles_positive_negative_and_clamps() {
        let l = vec![ll(1000, "a"), ll(2000, ""), ll(3000, "b")];
        assert_eq!(current_lyric_index_offset(&l, 500, 0), None);
        assert_eq!(current_lyric_index_offset(&l, 700, 300), Some(0));
        assert_eq!(current_lyric_index_offset(&l, 2500, 0), Some(0));
        assert_eq!(current_lyric_index_offset(&l, 2700, 300), Some(2));
        assert_eq!(current_lyric_index_offset(&l, 500, -1000), None);
        assert_eq!(current_lyric_index_offset(&l, 3500, -600), Some(0));
        assert_eq!(current_lyric_index_offset(&l, 3700, -600), Some(2));
        assert_eq!(current_lyric_index_offset(&l, 5000, -3000), Some(0));
        assert_eq!(current_lyric_index_offset(&[], 5000, 0), None);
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
    fn cleans_noisy_youtube_music_titles_and_artists() {
        assert_eq!(clean_track_title("夜に駆ける [M/V]"), "夜に駆ける");
        assert_eq!(clean_track_title("Pretender [MV]"), "Pretender");
        assert_eq!(clean_track_title("Pretender (Official Audio)"), "Pretender");
        assert_eq!(clean_track_title("Pretender (Official Video)"), "Pretender");
        assert_eq!(clean_track_title("Pretender (Official Music Video)"), "Pretender");
        assert_eq!(clean_track_title("Pretender (Live at Budokan)"), "Pretender");
        assert_eq!(clean_track_title("Pretender (Cover by Someone)"), "Pretender");
        assert_eq!(clean_track_title("Pretender Lyrics"), "Pretender");
        assert_eq!(clean_track_title("Pretender HD"), "Pretender");
        assert_eq!(clean_track_title("Pretender 4K"), "Pretender");
        assert_eq!(clean_track_title("Pretender - Topic"), "Pretender");
        assert_eq!(clean_track_title("Song feat. Guest"), "Song");
        assert_eq!(clean_track_title("Song ft. Guest"), "Song");
        assert_eq!(clean_track_title("Song featuring Guest"), "Song");
        assert_eq!(clean_track_title("Song (feat. Guest) [Official Audio]"), "Song");
        assert_eq!(clean_track_title("Ｓｏｎｇ　（Ｏｆｆｉｃｉａｌ　Ａｕｄｉｏ）"), "Song");
        assert_eq!(clean_track_title("ｶﾀｶﾅ (Official Audio)"), "カタカナ");
        assert_eq!(clean_track_title("한글 (Official Audio)"), "한글");

        assert_eq!(clean_artist_name("Official髭男dism - Topic"), "Official髭男dism");
        assert_eq!(clean_artist_name("YOASOBI - Topic"), "YOASOBI");
        assert_eq!(clean_artist_name("YOASOBI (Official Artist Channel)"), "YOASOBI");
        assert_eq!(clean_artist_name("YOASOBIVEVO"), "YOASOBI");
        assert_eq!(clean_artist_name("Artist & Other"), "Artist");
        assert_eq!(clean_artist_name("Artist • Other"), "Artist");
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
    fn title_artist_candidates_try_both_orientations_known_artist_first() {
        let c = title_artist_candidates("YOASOBI - 夜に駆ける (Official Music Video)", "YOASOBI");
        assert_eq!(
            c,
            vec![
                ("YOASOBI".to_string(), "夜に駆ける".to_string()),
                ("夜に駆ける".to_string(), "YOASOBI".to_string()),
            ]
        );

        let reversed = title_artist_candidates("夜に駆ける - YOASOBI", "YOASOBI");
        assert_eq!(
            reversed,
            vec![
                ("YOASOBI".to_string(), "夜に駆ける".to_string()),
                ("夜に駆ける".to_string(), "YOASOBI".to_string()),
            ]
        );

        let c = title_artist_candidates("Official髭男dism - Pretender (Official Video)", "Official髭男dism");
        assert_eq!(c[0], ("Official髭男dism".to_string(), "Pretender".to_string()));

        let c = title_artist_candidates("夜に駆ける - YOASOBI (Official Video)", "YOASOBI");
        assert_eq!(c[0], ("YOASOBI".to_string(), "夜に駆ける".to_string()));

        assert!(title_artist_candidates("No Separator Here", "Artist").is_empty());
        assert_eq!(
            title_artist_candidates("Same - Same", "Same"),
            vec![("Same".to_string(), "Same".to_string())]
        );
    }

    #[test]
    fn normalize_track_key_ignores_noise_and_rounds_duration() {
        let a = normalize_track_key(
            "夜に駆ける (Official Music Video)",
            "YOASOBI - Topic",
            Some(214.0),
        );
        let b = normalize_track_key("夜に駆ける [M/V]", "YOASOBI", Some(214.4));
        assert_eq!(a, b);
        let c = normalize_track_key("夜に駆ける", "YOASOBI", Some(220.0));
        assert_ne!(a, c);
        assert_eq!(
            normalize_track_key("Ｓｏｎｇ (Official Audio)", "Artist - Topic", None),
            "song::artist::-1"
        );
    }

    #[test]
    fn duration_scoring_strict_rejects_outside_tolerance_and_accepts_boundary() {
        let opts = LyricsMatchOptions::default();
        let target = 200.0;
        let at_boundary = entry("Song", "Artist", Some(205.0), Some("[00:01.00]hi"), None);
        let just_outside = entry("Song", "Artist", Some(205.1), Some("[00:01.00]hi"), None);
        let below_boundary = entry("Song", "Artist", Some(195.0), Some("[00:01.00]hi"), None);
        let below_outside = entry("Song", "Artist", Some(194.9), Some("[00:01.00]hi"), None);
        assert!(score_candidate(&at_boundary, "Song", "Artist", None, Some(target), opts).is_some());
        assert!(score_candidate(&just_outside, "Song", "Artist", None, Some(target), opts).is_none());
        assert!(score_candidate(&below_boundary, "Song", "Artist", None, Some(target), opts).is_some());
        assert!(score_candidate(&below_outside, "Song", "Artist", None, Some(target), opts).is_none());

        let missing_dur = entry("Song", "Artist", None, Some("[00:01.00]hi"), None);
        let missing_score = score_candidate(&missing_dur, "Song", "Artist", None, Some(target), opts).unwrap();
        let exact_score = score_candidate(&at_boundary, "Song", "Artist", None, Some(target), opts).unwrap();
        assert!(missing_score < exact_score);
    }

    #[test]
    fn duration_scoring_non_strict_keeps_outside_with_penalty_and_unknown_target_skips_gating() {
        let strict = LyricsMatchOptions::default();
        let loose = LyricsMatchOptions {
            strict_duration: false,
            duration_tolerance_secs: 5.0,
        };
        let target = 200.0;
        let exact = entry("Song", "Artist", Some(200.0), Some("[00:01.00]hi"), None);
        let far = entry("Song", "Artist", Some(220.0), Some("[00:01.00]hi"), None);
        let exact_score = score_candidate(&exact, "Song", "Artist", None, Some(target), strict).unwrap();
        assert!(score_candidate(&far, "Song", "Artist", None, Some(target), strict).is_none());
        let far_score = score_candidate(&far, "Song", "Artist", None, Some(target), loose).unwrap();
        assert!(far_score < exact_score);

        let unknown_target = entry("Song", "Artist", Some(999.0), Some("[00:01.00]hi"), None);
        assert!(score_candidate(&unknown_target, "Song", "Artist", None, None, strict).is_some());
        assert!(score_candidate(&unknown_target, "Song", "Artist", None, Some(3.0), strict).is_some());
    }

    #[test]
    fn scoring_prefers_synced_exact_artist_title_album_and_duration() {
        let opts = LyricsMatchOptions::default();
        let target = 200.0;
        let mut best = entry("Song", "Artist", Some(200.0), Some("[00:01.00]hi"), None);
        best.album_name = Some("Album".to_string());
        let no_album = entry("Song", "Artist", Some(200.0), Some("[00:01.00]hi"), None);
        let plain_only = entry("Song", "Artist", Some(200.0), None, Some("hi"));
        let wrong_artist = entry("Song", "Other", Some(200.0), Some("[00:01.00]hi"), None);
        let wrong_title = entry("Other", "Artist", Some(200.0), Some("[00:01.00]hi"), None);
        let missing_duration = entry("Song", "Artist", None, Some("[00:01.00]hi"), None);

        let picked = pick_best_entry(
            vec![
                plain_only.clone(),
                wrong_artist.clone(),
                wrong_title.clone(),
                no_album.clone(),
                missing_duration.clone(),
                best.clone(),
            ],
            "Song",
            "Artist",
            Some("Album"),
            Some(target),
            opts,
        )
        .unwrap();
        assert_eq!(picked.track_name.as_deref(), Some("Song"));
        assert_eq!(picked.artist_name.as_deref(), Some("Artist"));
        assert!(picked.synced.len() == 1);

        let score = |e: &LrclibEntry| {
            score_candidate(e, "Song", "Artist", Some("Album"), Some(target), opts).unwrap()
        };
        let best_score = score(&best);
        assert!(best_score > score(&no_album));
        assert!(best_score > score(&plain_only));
        assert!(best_score > score(&wrong_artist));
        assert!(best_score > score(&wrong_title));
        assert!(best_score > score(&missing_duration));
    }

    #[test]
    fn strict_duration_filters_all_candidates_to_none() {
        let opts = LyricsMatchOptions::default();
        let entries = vec![
            entry("Song", "Artist", Some(100.0), Some("[00:01.00]hi"), None),
            entry("Song", "Artist", Some(300.0), Some("[00:01.00]hi"), None),
        ];
        assert!(pick_best_entry(entries, "Song", "Artist", None, Some(200.0), opts).is_none());
    }

    #[test]
    fn entry_to_result_attaches_romaji_without_touching_timestamps() {
        let e = entry(
            "夜に駆ける",
            "YOASOBI",
            Some(214.0),
            Some("[00:01.00]夜に駆ける\n[00:02.00]Hello\n[00:03.00]안녕하세요"),
            Some("夜に駆ける\nHello\n안녕하세요"),
        );
        let res = entry_to_result(e).unwrap();
        assert_eq!(res.synced.len(), 3);
        assert_eq!(res.synced[0].time_ms, 1000);
        assert_eq!(res.synced[1].time_ms, 2000);
        assert_eq!(res.synced[2].time_ms, 3000);
        assert_eq!(res.romaji.len(), 3);
        assert_eq!(res.romaji[0].as_deref(), Some("yorunikakeru"));
        assert_eq!(res.romaji[1], None);
        assert_eq!(res.romaji[2].as_deref(), Some("annyeonghaseyo"));
        assert_eq!(
            res.plain_romaji.as_deref(),
            Some("yorunikakeru\nHello\nannyeonghaseyo")
        );

        let latin = entry("Song", "Artist", Some(200.0), Some("[00:01.00]Hello"), Some("Hello"));
        let res = entry_to_result(latin).unwrap();
        assert_eq!(res.romaji, vec![None]);
        assert_eq!(res.plain_romaji, None);
    }

    #[test]
    fn search_plan_orders_tiers_and_handles_noisy_titles() {
        let plan = build_search_plan(
            "YOASOBI - 夜に駆ける (Official Music Video)",
            "YOASOBI - Topic",
            None,
            Some(214.0),
        );
        assert_eq!(plan[0].endpoint, SearchEndpoint::Get);
        assert_eq!(
            plan[0].query,
            vec![
                ("track_name".to_string(), "YOASOBI - 夜に駆ける".to_string()),
                ("artist_name".to_string(), "YOASOBI".to_string()),
                ("duration".to_string(), "214".to_string()),
            ]
        );
        assert_eq!(plan[1].endpoint, SearchEndpoint::Search);
        assert_eq!(
            plan[1].query,
            vec![
                ("track_name".to_string(), "YOASOBI - 夜に駆ける".to_string()),
                ("artist_name".to_string(), "YOASOBI".to_string()),
            ]
        );
        let split_idx = plan
            .iter()
            .position(|s| {
                s.query
                    == vec![
                        ("track_name".to_string(), "夜に駆ける".to_string()),
                        ("artist_name".to_string(), "YOASOBI".to_string()),
                    ]
            })
            .expect("split orientation query");
        assert_eq!(plan[split_idx + 1].query, vec![("q".to_string(), "YOASOBI 夜に駆ける".to_string())]);
        assert!(plan.iter().any(|s| s.query == vec![("q".to_string(), "YOASOBI - 夜に駆ける YOASOBI".to_string())]));
        assert!(plan.iter().any(|s| s.query == vec![("q".to_string(), "YOASOBI - 夜に駆ける".to_string())]));
        assert!(plan.iter().any(|s| s.query == vec![("q".to_string(), "YOASOBI - 夜に駆ける (Official Music Video) YOASOBI - Topic".to_string())]));

        let reversed = build_search_plan("夜に駆ける - YOASOBI", "YOASOBI", None, None);
        let split_idx = reversed
            .iter()
            .position(|s| {
                s.query
                    == vec![
                        ("track_name".to_string(), "夜に駆ける".to_string()),
                        ("artist_name".to_string(), "YOASOBI".to_string()),
                    ]
            })
            .expect("reversed split orientation query");
        assert_eq!(split_idx, 1);

        let feat = build_search_plan("Song (feat. Guest) [Official Audio]", "Artist", None, None);
        assert_eq!(
            feat[0].query,
            vec![
                ("track_name".to_string(), "Song".to_string()),
                ("artist_name".to_string(), "Artist".to_string()),
            ]
        );
    }

    #[test]
    fn cache_key_includes_strict_and_tolerance_and_ignores_noise() {
        let strict = LyricsMatchOptions::default();
        let loose = LyricsMatchOptions {
            strict_duration: false,
            duration_tolerance_secs: 5.0,
        };
        let tol = LyricsMatchOptions {
            strict_duration: true,
            duration_tolerance_secs: 8.0,
        };
        let a = lyrics_cache_key("夜に駆ける (Official Music Video)", "YOASOBI - Topic", Some(214.0), strict);
        let b = lyrics_cache_key("夜に駆ける [M/V]", "YOASOBI", Some(214.4), strict);
        assert_eq!(a, b);
        assert_ne!(a, lyrics_cache_key("夜に駆ける", "YOASOBI", Some(214.0), loose));
        assert_ne!(a, lyrics_cache_key("夜に駆ける", "YOASOBI", Some(214.0), tol));
        clear_cache();
    }

    #[tokio::test]
    #[ignore = "manual network check against LRCLIB"]
    async fn manual_lrclib_noisy_youtube_music_queries() {
        clear_cache();
        let opts = LyricsMatchOptions::default();
        let cases: [(&str, &str, Option<f64>); 5] = [
            (
                "YOASOBI - 夜に駆ける (Official Music Video)",
                "YOASOBI - Topic",
                Some(259.0),
            ),
            (
                "Official髭男dism - Pretender (Official Video)",
                "Official髭男dism - Topic",
                Some(326.0),
            ),
            ("Pretender", "Official髭男dism - Topic", Some(326.0)),
            ("夜に駆ける - YOASOBI", "YOASOBI", Some(259.0)),
            (
                "IU - 밤편지 (Official Music Video)",
                "IU - Topic",
                Some(253.0),
            ),
        ];
        for (title, artist, dur) in cases {
            match search_lyrics(title, artist, None, dur, opts).await {
                Ok(Some(r)) => println!(
                    "OK title={title:?} artist={artist:?} dur={dur:?} -> track={:?} artist={:?} synced={} romaji={} first={:?}",
                    r.track_name,
                    r.artist_name,
                    r.synced.len(),
                    r.romaji.iter().filter(|x| x.is_some()).count(),
                    r.synced.first().map(|l| (&l.text, r.romaji.first().and_then(|x| x.as_deref())))
                ),
                Ok(None) => println!("NONE title={title:?} artist={artist:?} dur={dur:?}"),
                Err(e) => println!("ERR title={title:?} artist={artist:?} dur={dur:?} -> {e}"),
            }
        }
        let wrong_dur = search_lyrics(
            "YOASOBI - 夜に駆ける (Official Music Video)",
            "YOASOBI - Topic",
            None,
            Some(100.0),
            opts,
        )
        .await;
        println!("STRICT wrong-duration result: {:?}", wrong_dur.as_ref().map(|r| r.as_ref().map(|x| (x.track_name.clone(), x.synced.len()))));
        let loose = LyricsMatchOptions {
            strict_duration: false,
            duration_tolerance_secs: 5.0,
        };
        let loose_dur = search_lyrics(
            "YOASOBI - 夜に駆ける (Official Music Video)",
            "YOASOBI - Topic",
            None,
            Some(100.0),
            loose,
        )
        .await;
        println!("LOOSE wrong-duration result: {:?}", loose_dur.as_ref().map(|r| r.as_ref().map(|x| (x.track_name.clone(), x.synced.len()))));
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
