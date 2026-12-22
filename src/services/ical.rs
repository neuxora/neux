use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime, NaiveTime, Utc, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::services::store::{app_data_dir, write_json_atomic};

const CACHE_TTL_SECS: i64 = 30 * 60; // 30 minutes
const MAX_RRULE_OCCURRENCES: usize = 250;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IcalEvent {
    pub uid: Option<String>,
    pub summary: String,
    pub start: String,
    pub end: Option<String>,
    pub location: Option<String>,
    pub all_day: bool,
    /// G4: video-call link found in LOCATION / DESCRIPTION / URL.
    #[serde(default)]
    pub join_url: Option<String>,
}

/// First `https://` link to Meet / Zoom / Teams in `text` (iCal escapes and trailing punctuation handled).
pub fn join_link(text: &str) -> Option<String> {
    let text = unescape_ical_text(text);
    text.split(|c: char| c.is_whitespace() || "<>\"'()".contains(c)).find_map(|tok| {
        let i = tok.to_ascii_lowercase().find("https://")?;
        let url = tok[i..].trim_end_matches(|c: char| ".,;:!?]".contains(c));
        let host = url.get(8..)?.split(['/', '?', '#', ':']).next()?.to_ascii_lowercase();
        let ok = matches!(host.as_str(), "meet.google.com" | "zoom.us" | "teams.microsoft.com" | "teams.live.com")
            || host.ends_with(".zoom.us");
        ok.then(|| url.to_string())
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarCache {
    fetched_at: i64,
    urls: Vec<String>,
    events: Vec<IcalEvent>,
}

fn cache_path() -> PathBuf {
    app_data_dir().join("data").join("calendar-cache.json")
}

/// Unfold RFC 5545 folded lines (`CRLF` or `LF` followed by a single space or tab).
pub fn unfold_ical_lines(raw: &str) -> Vec<String> {
    let normalized = raw.replace("\r\n", "\n");
    let mut unfolded: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(prev) = unfolded.last_mut() {
                prev.push_str(rest);
                continue;
            }
        }
        if !line.is_empty() {
            unfolded.push(line.to_string());
        }
    }
    unfolded
}

fn unescape_ical_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct ParsedDate {
    dt: NaiveDateTime,
    all_day: bool,
    is_utc: bool,
}

fn parse_ical_datetime(raw_value: &str, params: &str) -> Option<ParsedDate> {
    let val = raw_value.trim();
    let is_date_param = params.to_ascii_uppercase().contains("VALUE=DATE");

    if is_date_param || val.len() == 8 {
        let date = NaiveDate::parse_from_str(&val[..8.min(val.len())], "%Y%m%d").ok()?;
        let dt = date.and_time(NaiveTime::from_hms_opt(0, 0, 0)?);
        return Some(ParsedDate {
            dt,
            all_day: true,
            is_utc: false,
        });
    }

    let is_utc = val.ends_with('Z') || val.ends_with('z');
    let clean = val.trim_end_matches(['Z', 'z']);
    if let Ok(dt) = NaiveDateTime::parse_from_str(clean, "%Y%m%dT%H%M%S") {
        return Some(ParsedDate {
            dt,
            all_day: false,
            is_utc,
        });
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(val) {
        return Some(ParsedDate {
            dt: dt.naive_utc(),
            all_day: false,
            is_utc: true,
        });
    }
    None
}

fn format_parsed_date(d: ParsedDate) -> String {
    if d.all_day {
        d.dt.format("%Y-%m-%d").to_string()
    } else if d.is_utc {
        d.dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        d.dt.format("%Y-%m-%dT%H:%M:%S").to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RruleFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone)]
struct Rrule {
    freq: RruleFreq,
    interval: u32,
    count: Option<usize>,
    until: Option<NaiveDateTime>,
    byday: Vec<Weekday>,
}

fn parse_weekday_token(tok: &str) -> Option<Weekday> {
    let code = if tok.len() >= 2 {
        tok.get(tok.len() - 2..)?
    } else {
        tok
    };
    match code.to_ascii_uppercase().as_str() {
        "MO" => Some(Weekday::Mon),
        "TU" => Some(Weekday::Tue),
        "WE" => Some(Weekday::Wed),
        "TH" => Some(Weekday::Thu),
        "FR" => Some(Weekday::Fri),
        "SA" => Some(Weekday::Sat),
        "SU" => Some(Weekday::Sun),
        _ => None,
    }
}

fn parse_rrule(raw: &str) -> Option<Rrule> {
    let mut parts: HashMap<String, String> = HashMap::new();
    for segment in raw.split(';') {
        if let Some((k, v)) = segment.split_once('=') {
            parts.insert(k.trim().to_ascii_uppercase(), v.trim().to_string());
        }
    }

    let freq = match parts.get("FREQ")?.to_ascii_uppercase().as_str() {
        "DAILY" => RruleFreq::Daily,
        "WEEKLY" => RruleFreq::Weekly,
        "MONTHLY" => RruleFreq::Monthly,
        "YEARLY" => RruleFreq::Yearly,
        _ => return None,
    };

    let interval = parts
        .get("INTERVAL")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(1)
        .max(1);
    let count = parts.get("COUNT").and_then(|v| v.parse::<usize>().ok());
    let until = parts
        .get("UNTIL")
        .and_then(|v| parse_ical_datetime(v, ""))
        .map(|d| d.dt);
    let byday = parts
        .get("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|t| parse_weekday_token(t.trim()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Some(Rrule {
        freq,
        interval,
        count,
        until,
        byday,
    })
}

fn add_months_clamped(dt: NaiveDateTime, months: u32) -> Option<NaiveDateTime> {
    let total_months = (dt.year() * 12 + (dt.month0() as i32)) + (months as i32);
    let year = total_months.div_euclid(12);
    let month0 = total_months.rem_euclid(12) as u32;
    let month = month0 + 1;
    let day = dt.day().min(days_in_month(year, month));
    NaiveDate::from_ymd_opt(year, month, day).map(|d| d.and_time(dt.time()))
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next_month_first = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next_month_first
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}

fn expand_rrule(
    start: ParsedDate,
    duration: Option<ChronoDuration>,
    rrule: &Rrule,
    window_start: NaiveDateTime,
    window_end: NaiveDateTime,
) -> Vec<(ParsedDate, Option<ParsedDate>)> {
    let mut results = Vec::new();
    let max_count = rrule.count.unwrap_or(MAX_RRULE_OCCURRENCES).min(MAX_RRULE_OCCURRENCES);
    let effective_until = match rrule.until {
        Some(u) => u.min(window_end),
        None => window_end,
    };

    let push_if_valid = |occ_dt: NaiveDateTime,
                         generated: &mut usize,
                         out: &mut Vec<(ParsedDate, Option<ParsedDate>)>|
     -> bool {
        if occ_dt < start.dt {
            return true;
        }
        if let Some(u) = rrule.until {
            if occ_dt > u {
                return false;
            }
        }
        if occ_dt > effective_until {
            return false;
        }
        *generated += 1;
        let occ_start = ParsedDate {
            dt: occ_dt,
            all_day: start.all_day,
            is_utc: start.is_utc,
        };
        let occ_end = duration.map(|dur| ParsedDate {
            dt: occ_dt + dur,
            all_day: start.all_day,
            is_utc: start.is_utc,
        });
        let end_for_window = occ_end.map(|e| e.dt).unwrap_or(occ_dt);
        if end_for_window >= window_start && occ_dt <= window_end {
            out.push((occ_start, occ_end));
        }
        *generated < max_count
    };

    let mut generated = 0usize;

    match rrule.freq {
        RruleFreq::Daily => {
            let mut cur = start.dt;
            for _ in 0..1000 {
                if !push_if_valid(cur, &mut generated, &mut results) {
                    break;
                }
                cur += ChronoDuration::days(rrule.interval as i64);
                if cur > effective_until {
                    break;
                }
            }
        }
        RruleFreq::Weekly => {
            if rrule.byday.is_empty() {
                let mut cur = start.dt;
                for _ in 0..500 {
                    if !push_if_valid(cur, &mut generated, &mut results) {
                        break;
                    }
                    cur += ChronoDuration::weeks(rrule.interval as i64);
                    if cur > effective_until {
                        break;
                    }
                }
            } else {
                // Anchor to Monday of the start week.
                let days_from_mon = start.dt.weekday().num_days_from_monday() as i64;
                let mut week_anchor = start.dt - ChronoDuration::days(days_from_mon);
                let time = start.dt.time();
                'outer: for _ in 0..200 {
                    for offset in 0..7 {
                        let cand_date = (week_anchor + ChronoDuration::days(offset)).date();
                        if !rrule.byday.contains(&cand_date.weekday()) {
                            continue;
                        }
                        let cand = cand_date.and_time(time);
                        if cand < start.dt {
                            continue;
                        }
                        if !push_if_valid(cand, &mut generated, &mut results) {
                            break 'outer;
                        }
                    }
                    week_anchor += ChronoDuration::weeks(rrule.interval as i64);
                    if week_anchor > effective_until {
                        break;
                    }
                }
            }
        }
        RruleFreq::Monthly => {
            let mut cur = start.dt;
            for _ in 0..240 {
                if !push_if_valid(cur, &mut generated, &mut results) {
                    break;
                }
                let Some(next) = add_months_clamped(cur, rrule.interval) else {
                    break;
                };
                cur = next;
                if cur > effective_until {
                    break;
                }
            }
        }
        RruleFreq::Yearly => {
            let mut cur = start.dt;
            for _ in 0..100 {
                if !push_if_valid(cur, &mut generated, &mut results) {
                    break;
                }
                let Some(next) = add_months_clamped(cur, rrule.interval * 12) else {
                    break;
                };
                cur = next;
                if cur > effective_until {
                    break;
                }
            }
        }
    }

    results
}

/// Parse an RFC 5545 `.ics` string and expand recurring `VEVENT`s within `[window_start, window_end]`.
pub fn parse_ics_in_window(
    raw: &str,
    window_start: NaiveDateTime,
    window_end: NaiveDateTime,
) -> Vec<IcalEvent> {
    let lines = unfold_ical_lines(raw);
    let mut events = Vec::new();
    let mut in_event = false;

    let mut uid: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut location: Option<String> = None;
    let mut dtstart: Option<ParsedDate> = None;
    let mut dtend: Option<ParsedDate> = None;
    let mut rrule_raw: Option<String> = None;
    let mut extra_text = String::new(); // DESCRIPTION + URL, scanned for a join link

    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            uid = None;
            summary = None;
            location = None;
            dtstart = None;
            dtend = None;
            rrule_raw = None;
            extra_text.clear();
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if in_event {
                if let Some(start) = dtstart {
                    let join_url = join_link(&format!("{} {extra_text}", location.as_deref().unwrap_or("")));
                    let sum = summary
                        .clone()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Untitled event".to_string());
                    let dur = dtend.map(|e| e.dt - start.dt);

                    if let Some(ref rr_str) = rrule_raw {
                        if let Some(rrule) = parse_rrule(rr_str) {
                            let occurrences =
                                expand_rrule(start, dur, &rrule, window_start, window_end);
                            for (idx, (occ_start, occ_end)) in occurrences.into_iter().enumerate() {
                                events.push(IcalEvent {
                                    uid: uid.as_ref().map(|u| format!("{u}#{idx}")),
                                    summary: sum.clone(),
                                    start: format_parsed_date(occ_start),
                                    end: occ_end.map(format_parsed_date),
                                    location: location.clone(),
                                    all_day: occ_start.all_day,
                                    join_url: join_url.clone(),
                                });
                            }
                        } else if start.dt >= window_start && start.dt <= window_end {
                            events.push(IcalEvent {
                                uid: uid.clone(),
                                summary: sum,
                                start: format_parsed_date(start),
                                end: dtend.map(format_parsed_date),
                                location: location.clone(),
                                all_day: start.all_day,
                                join_url: join_url.clone(),
                            });
                        }
                    } else {
                        let end_dt = dtend.map(|e| e.dt).unwrap_or(start.dt);
                        if end_dt >= window_start && start.dt <= window_end {
                            events.push(IcalEvent {
                                uid: uid.clone(),
                                summary: sum,
                                start: format_parsed_date(start),
                                end: dtend.map(format_parsed_date),
                                location: location.clone(),
                                all_day: start.all_day,
                                join_url,
                            });
                        }
                    }
                }
            }
            in_event = false;
            continue;
        }

        if !in_event {
            continue;
        }

        let Some((prop_part, value_part)) = line.split_once(':') else {
            continue;
        };
        let (prop_name, params) = match prop_part.split_once(';') {
            Some((name, p)) => (name.trim().to_ascii_uppercase(), p),
            None => (prop_part.trim().to_ascii_uppercase(), ""),
        };

        match prop_name.as_str() {
            "UID" => uid = Some(value_part.trim().to_string()),
            "SUMMARY" => summary = Some(unescape_ical_text(value_part.trim())),
            "LOCATION" => {
                let loc = unescape_ical_text(value_part.trim());
                if !loc.is_empty() {
                    location = Some(loc);
                }
            }
            "DESCRIPTION" | "URL" => {
                extra_text.push(' ');
                extra_text.push_str(value_part.trim());
            }
            "DTSTART" => dtstart = parse_ical_datetime(value_part, params),
            "DTEND" => dtend = parse_ical_datetime(value_part, params),
            "RRULE" => rrule_raw = Some(value_part.trim().to_string()),
            _ => {}
        }
    }

    events.sort_by(|a, b| a.start.cmp(&b.start));
    events
}

fn load_cache(path: &Path) -> Option<CalendarCache> {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<CalendarCache>(&raw).ok())
}

/// Fetch one or more `.ics` URLs, expanding recurring events across [-30d, +180d], with 30-min disk cache.
pub async fn fetch_ical_urls(urls: Vec<String>) -> Result<Vec<IcalEvent>, String> {
    let mut clean_urls: Vec<String> = urls
        .into_iter()
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
        .collect();
    clean_urls.sort();
    clean_urls.dedup();

    if clean_urls.is_empty() {
        return Ok(Vec::new());
    }

    let path = cache_path();
    let now = Utc::now().timestamp();
    let cached = load_cache(&path);
    if let Some(ref c) = cached {
        if c.urls == clean_urls && (now - c.fetched_at).abs() < CACHE_TTL_SECS {
            return Ok(c.events.clone());
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent("Neux/1.0")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;

    let now_naive = Utc::now().naive_utc();
    let window_start = now_naive - ChronoDuration::days(30);
    let window_end = now_naive + ChronoDuration::days(180);

    let mut all_events = Vec::new();
    let mut any_success = false;
    let mut last_err = None;

    for url in &clean_urls {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(body) => {
                    any_success = true;
                    let mut parsed = parse_ics_in_window(&body, window_start, window_end);
                    all_events.append(&mut parsed);
                }
                Err(e) => last_err = Some(format!("read ics body failed: {e}")),
            },
            Ok(resp) => last_err = Some(format!("ics HTTP {}", resp.status())),
            Err(e) => last_err = Some(format!("ics fetch failed: {e}")),
        }
    }

    if !any_success {
        if let Some(c) = cached {
            return Ok(c.events);
        }
        return Err(last_err.unwrap_or_else(|| "failed to fetch iCal feed".to_string()));
    }

    all_events.sort_by(|a, b| a.start.cmp(&b.start));
    let snapshot = CalendarCache {
        fetched_at: now,
        urls: clean_urls,
        events: all_events.clone(),
    };
    let _ = write_json_atomic(&path, &snapshot);

    Ok(all_events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfolds_rfc5545_lines_and_parses_vevent() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:evt-1@neux\r\n",
            "SUMMARY:Weekly Design\r\n",
            "  Review\\, Team\r\n",
            "LOCATION:Room 4A\r\n",
            "DTSTART:20260501T090000Z\r\n",
            "DTEND:20260501T100000Z\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let w_start = NaiveDate::from_ymd_opt(2026, 4, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let w_end = NaiveDate::from_ymd_opt(2026, 6, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();

        let events = parse_ics_in_window(ics, w_start, w_end);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "Weekly Design Review, Team");
        assert_eq!(events[0].location.as_deref(), Some("Room 4A"));
        assert_eq!(events[0].start, "2026-05-01T09:00:00Z");
        assert_eq!(events[0].end.as_deref(), Some("2026-05-01T10:00:00Z"));
        assert!(!events[0].all_day);
    }

    #[test]
    fn join_link_picks_meeting_hosts_only() {
        assert_eq!(
            join_link("Notes https://example.com/x then Join: https://us02web.zoom.us/j/123?pwd=a\\, bye").as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=a")
        );
        assert_eq!(join_link("<https://meet.google.com/abc-defg-hij>.").as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert_eq!(join_link("x\\nhttps://teams.microsoft.com/l/meetup-join/1.").as_deref(), Some("https://teams.microsoft.com/l/meetup-join/1"));
        assert_eq!(join_link("https://teams.live.com/meet/9").as_deref(), Some("https://teams.live.com/meet/9"));
        assert_eq!(join_link("https://zoom.us.evil.com/j/1 http://meet.google.com/a https://notzoom.us/j"), None);
    }

    #[test]
    fn event_carries_join_url_from_description() {
        let ics = "BEGIN:VEVENT\nSUMMARY:Sync\nDTSTART:20260501T090000Z\nDESCRIPTION:Hi\\nhttps://meet.google.com/aaa-bbbb-ccc\\nbye\nEND:VEVENT";
        let s = NaiveDate::from_ymd_opt(2026, 4, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
        let e = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
        let ev = parse_ics_in_window(ics, s, e);
        assert_eq!(ev[0].join_url.as_deref(), Some("https://meet.google.com/aaa-bbbb-ccc"));
    }

    #[test]
    fn expands_weekly_byday_with_count() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:standup@neux
SUMMARY:Standup
DTSTART:20260504T093000Z
DTEND:20260504T094500Z
RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE,FR;COUNT=5
END:VEVENT
END:VCALENDAR";

        let w_start = NaiveDate::from_ymd_opt(2026, 5, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let w_end = NaiveDate::from_ymd_opt(2026, 5, 31)
            .unwrap()
            .and_hms_opt(23, 59, 59)
            .unwrap();

        let events = parse_ics_in_window(ics, w_start, w_end);
        assert_eq!(events.len(), 5);
        assert_eq!(events[0].start, "2026-05-04T09:30:00Z"); // Mon
        assert_eq!(events[1].start, "2026-05-06T09:30:00Z"); // Wed
        assert_eq!(events[2].start, "2026-05-08T09:30:00Z"); // Fri
        assert_eq!(events[3].start, "2026-05-11T09:30:00Z"); // Mon
        assert_eq!(events[4].start, "2026-05-13T09:30:00Z"); // Wed
    }

    #[test]
    fn non_ascii_byday_token_is_ignored_without_panicking() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:unicode-byday@neux
SUMMARY:Standup
DTSTART:20260504T093000Z
DTEND:20260504T094500Z
RRULE:FREQ=WEEKLY;BYDAY=キ,MO;COUNT=2
END:VEVENT
END:VCALENDAR";

        let w_start = NaiveDate::from_ymd_opt(2026, 5, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let w_end = NaiveDate::from_ymd_opt(2026, 5, 31)
            .unwrap()
            .and_hms_opt(23, 59, 59)
            .unwrap();

        let events = parse_ics_in_window(ics, w_start, w_end);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].start, "2026-05-04T09:30:00Z");
        assert_eq!(events[1].start, "2026-05-11T09:30:00Z");
    }

    #[test]
    fn expands_daily_and_monthly_with_until() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:daily@neux
SUMMARY:Stretch
DTSTART;VALUE=DATE:20260501
RRULE:FREQ=DAILY;INTERVAL=2;UNTIL=20260505
END:VEVENT
BEGIN:VEVENT
UID:monthly@neux
SUMMARY:Pay Rent
DTSTART;VALUE=DATE:20260131
RRULE:FREQ=MONTHLY;COUNT=3
END:VEVENT
END:VCALENDAR";

        let w_start = NaiveDate::from_ymd_opt(2026, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let w_end = NaiveDate::from_ymd_opt(2026, 12, 31)
            .unwrap()
            .and_hms_opt(23, 59, 59)
            .unwrap();

        let events = parse_ics_in_window(ics, w_start, w_end);
        let daily: Vec<_> = events.iter().filter(|e| e.summary == "Stretch").collect();
        let monthly: Vec<_> = events.iter().filter(|e| e.summary == "Pay Rent").collect();

        assert_eq!(daily.len(), 3); // May 1, 3, 5
        assert!(daily[0].all_day);
        assert_eq!(monthly.len(), 3); // Jan 31, Feb 28, Mar 28 (clamped)
        assert_eq!(monthly[1].start, "2026-02-28");
    }
}
