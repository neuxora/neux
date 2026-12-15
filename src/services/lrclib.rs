use serde::{Deserialize, Serialize};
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
                trimmed[..3].parse::<u64>().ok()?
            }
        }
        None => 0,
    };
    Some(mins * 60_000 + secs * 1_000 + millis)
}

/// Query LRCLIB (`https://lrclib.net/api/search`) and pick the best synced/plain match.
pub async fn search_lyrics(
    track: &str,
    artist: &str,
    album: Option<&str>,
    duration_secs: Option<f64>,
) -> Result<Option<LyricsResult>, String> {
    let track = track.trim();
    let artist = artist.trim();
    if track.is_empty() {
        return Ok(None);
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("XarrIsland/1.0 (+https://github.com/xarrisland/xarrisland)")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;

    let mut query: Vec<(&str, String)> = vec![("track_name", track.to_string())];
    if !artist.is_empty() {
        query.push(("artist_name", artist.to_string()));
    }
    if let Some(alb) = album.map(str::trim).filter(|s| !s.is_empty()) {
        query.push(("album_name", alb.to_string()));
    }

    let resp = client
        .get("https://lrclib.net/api/search")
        .query(&query)
        .send()
        .await
        .map_err(|e| format!("lrclib request failed: {e}"))?;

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

    // Score entries: prefer synced lyrics, closest duration, and album match.
    let best = entries.into_iter().max_by(|a, b| {
        let score = |e: &LrclibEntry| -> i64 {
            let mut s = 0i64;
            if e.synced_lyrics
                .as_deref()
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                s += 1000;
            }
            if e.plain_lyrics
                .as_deref()
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                s += 100;
            }
            if let (Some(target_dur), Some(entry_dur)) = (duration_secs, e.duration) {
                let diff = (target_dur - entry_dur).abs();
                s -= (diff * 10.0) as i64;
            }
            if let (Some(target_alb), Some(entry_alb)) = (album, e.album_name.as_deref()) {
                if entry_alb.eq_ignore_ascii_case(target_alb) {
                    s += 50;
                }
            }
            s
        };
        score(a).cmp(&score(b))
    });

    let Some(entry) = best else {
        return Ok(None);
    };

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
        return Ok(None);
    }

    Ok(Some(LyricsResult {
        synced,
        plain,
        track_name: entry.track_name,
        artist_name: entry.artist_name,
    }))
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
    }
}
