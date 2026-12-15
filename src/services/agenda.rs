//! "This Week" unified agenda: iCal events bucketed into the next 7 days.
//! To-do tasks plug in via `todo_agenda_items` (the To-do store is built in parallel).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};

use chrono::{Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

use crate::platform::events::{AppEvent, EventBus};
use crate::services::ical::{fetch_ical_urls, IcalEvent};

const REFRESH_EVERY: StdDuration = StdDuration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgendaItem {
    pub title: String,
    /// Local wall-clock start (midnight for all-day).
    pub when: NaiveDateTime,
    pub all_day: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayBucket {
    pub date: NaiveDate,
    pub items: Vec<AgendaItem>,
}

/// One display row of the flattened agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgendaLine {
    pub day: String,
    pub time: String,
    pub title: String,
}

/// Parse the `start` strings produced by `ical.rs` (`Z` = UTC -> converted to local).
pub fn parse_ical_start(s: &str) -> Option<NaiveDateTime> {
    if let Some(z) = s.strip_suffix('Z') {
        let n = NaiveDateTime::parse_from_str(z, "%Y-%m-%dT%H:%M:%S").ok()?;
        return Some(Utc.from_utc_datetime(&n).with_timezone(&Local).naive_local());
    }
    if s.len() == 10 {
        return NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0);
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok()
}

pub fn from_ical(events: &[IcalEvent]) -> Vec<AgendaItem> {
    events
        .iter()
        .filter_map(|e| {
            Some(AgendaItem {
                title: e.summary.clone(),
                when: parse_ical_start(&e.start)?,
                all_day: e.all_day,
            })
        })
        .collect()
}

/// G4 meeting-countdown stage, each fired once per event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// 5 min before start.
    Soon,
    /// Start .. start + 2 min.
    Now,
}

/// Which stage (if any) is due and not yet in `fired`.
pub fn due_stage(now: NaiveDateTime, start: NaiveDateTime, fired: &[Stage]) -> Option<Stage> {
    let stage = if now >= start - Duration::minutes(5) && now < start {
        Stage::Soon
    } else if now >= start && now < start + Duration::minutes(2) {
        Stage::Now
    } else {
        return None;
    };
    (!fired.contains(&stage)).then_some(stage)
}

/// Peek text "<title> · in 5 min" / "<title> · now", title shortened to fit `max` chars total.
pub fn meeting_text(title: &str, stage: Stage, max: usize) -> String {
    let suffix = match stage {
        Stage::Soon => " · in 5 min",
        Stage::Now => " · now",
    };
    let room = max.saturating_sub(suffix.chars().count());
    if title.chars().count() <= room {
        format!("{title}{suffix}")
    } else {
        let cut: String = title.chars().take(room.saturating_sub(1)).collect();
        format!("{cut}…{suffix}")
    }
}

/// Dated, unfinished tasks from the To-do store (naive-local start seconds).
pub fn todo_agenda_items(todo: &crate::services::todo::TodoService) -> Vec<AgendaItem> {
    todo.tasks()
        .iter()
        .filter(|t| !t.done)
        .filter_map(|t| {
            let when = chrono::DateTime::from_timestamp(t.start?, 0)?.naive_utc();
            Some(AgendaItem { title: t.title.clone(), when, all_day: false })
        })
        .collect()
}

/// Group items into `today .. today+6`; all-day first, then by time. Items outside the window are dropped.
pub fn bucket_week(mut items: Vec<AgendaItem>, today: NaiveDate) -> Vec<DayBucket> {
    let mut days: Vec<DayBucket> = (0..7)
        .map(|i| DayBucket { date: today + Duration::days(i), items: Vec::new() })
        .collect();
    items.sort_by_key(|i| (!i.all_day, i.when));
    for it in items {
        let d = it.when.date();
        if let Some(b) = days.iter_mut().find(|b| b.date == d) {
            b.items.push(it);
        }
    }
    days
}

pub fn day_label(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        _ => date.format("%a %d").to_string(),
    }
}

/// Flatten non-empty days into at most `max` rows.
pub fn week_lines(buckets: &[DayBucket], today: NaiveDate, max: usize) -> Vec<AgendaLine> {
    buckets
        .iter()
        .flat_map(|b| {
            b.items.iter().map(move |i| AgendaLine {
                day: day_label(b.date, today),
                time: if i.all_day { "All day".to_string() } else { i.when.format("%H:%M").to_string() },
                title: i.title.clone(),
            })
        })
        .take(max)
        .collect()
}

/// Shared iCal event cache refreshed in the background (30 min).
pub struct AgendaStore {
    events: Mutex<Vec<IcalEvent>>,
    fetched: Mutex<Option<(Instant, String)>>,
    inflight: AtomicBool,
}

impl AgendaStore {
    pub fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            fetched: Mutex::new(None),
            inflight: AtomicBool::new(false),
        }
    }

    pub fn items(&self, todo: &crate::services::todo::TodoService) -> Vec<AgendaItem> {
        let mut v = self.events.lock().map(|g| from_ical(&g)).unwrap_or_default();
        v.extend(todo_agenda_items(todo));
        v
    }

    /// Fetch the configured `.ics` URL when stale (or when the URL changed).
    /// Single source of truth for iCal fetching: updates both `AgendaStore` and `PagesRuntime`
    /// via `AppEvent::CalendarUpdated`.
    pub fn refresh_if_due(self: &Arc<Self>, rt: &tokio::runtime::Runtime, bus: &EventBus, url: &str) {
        let url = url.trim();
        if url.is_empty() {
            let cleared = self
                .events
                .lock()
                .map(|mut e| {
                    let was = !e.is_empty();
                    e.clear();
                    was
                })
                .unwrap_or(false);
            let had_fetched = self.fetched.lock().map(|mut f| f.take().is_some()).unwrap_or(false);
            if cleared || had_fetched {
                bus.emit(AppEvent::CalendarUpdated(Vec::new()));
            }
            return;
        }
        let due = match self.fetched.lock() {
            Ok(g) => match g.as_ref() {
                Some((at, u)) => u != url || at.elapsed() >= REFRESH_EVERY,
                None => true,
            },
            Err(_) => false,
        };
        if !due || self.inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        let url = url.to_string();
        let me = Arc::clone(self);
        let bus = bus.clone();
        rt.spawn(async move {
            let fetched_events = fetch_ical_urls(vec![url.clone()]).await.ok();
            if let Some(ref events) = fetched_events {
                if let Ok(mut e) = me.events.lock() {
                    *e = events.clone();
                }
            }
            // Mark attempted even on failure so a bad URL is not hammered every second.
            if let Ok(mut f) = me.fetched.lock() {
                *f = Some((Instant::now(), url));
            }
            me.inflight.store(false, Ordering::SeqCst);
            if let Some(events) = fetched_events {
                bus.emit(AppEvent::CalendarUpdated(events));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn item(title: &str, date: NaiveDate, h: u32, all_day: bool) -> AgendaItem {
        AgendaItem { title: title.into(), when: date.and_hms_opt(h, 0, 0).unwrap(), all_day }
    }

    #[test]
    fn week_bucketing_orders_and_drops_outside() {
        let today = d(2026, 12, 15);
        let items = vec![
            item("late", today, 18, false),
            item("early", today, 8, false),
            item("holiday", today, 0, true),
            item("next-week", d(2026, 12, 22), 9, false),
            item("yesterday", d(2026, 12, 14), 9, false),
            item("sun", d(2026, 12, 21), 9, false),
        ];
        let b = bucket_week(items, today);
        assert_eq!(b.len(), 7);
        let titles: Vec<_> = b[0].items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["holiday", "early", "late"]);
        assert_eq!(b[6].items.len(), 1);
        assert_eq!(b.iter().map(|x| x.items.len()).sum::<usize>(), 4);
        let lines = week_lines(&b, today, 3);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].time, "All day");
        assert_eq!(lines[0].day, "Today");
        assert_eq!(day_label(d(2026, 12, 16), today), "Tomorrow");
    }

    #[test]
    fn meeting_stages_fire_once() {
        let start = d(2026, 12, 16).and_hms_opt(10, 0, 0).unwrap();
        let at = |m: i64, s: i64| start + Duration::minutes(m) + Duration::seconds(s);
        assert_eq!(due_stage(at(-6, 0), start, &[]), None);
        assert_eq!(due_stage(at(-5, 0), start, &[]), Some(Stage::Soon));
        assert_eq!(due_stage(at(0, -1), start, &[]), Some(Stage::Soon));
        assert_eq!(due_stage(at(0, -1), start, &[Stage::Soon]), None);
        assert_eq!(due_stage(at(0, 0), start, &[Stage::Soon]), Some(Stage::Now));
        assert_eq!(due_stage(at(1, 59), start, &[]), Some(Stage::Now));
        assert_eq!(due_stage(at(1, 59), start, &[Stage::Now]), None);
        assert_eq!(due_stage(at(2, 0), start, &[]), None);
        assert_eq!(meeting_text("Sync", Stage::Soon, 44), "Sync · in 5 min");
        assert_eq!(meeting_text("Sync", Stage::Now, 44), "Sync · now");
        let long = meeting_text(&"x".repeat(80), Stage::Soon, 44);
        assert_eq!(long.chars().count(), 44);
        assert!(long.ends_with("… · in 5 min"));
    }

    #[test]
    fn parses_ical_starts() {
        assert_eq!(parse_ical_start("2026-12-15").unwrap().date(), d(2026, 12, 15));
        assert_eq!(
            parse_ical_start("2026-12-15T09:30:00").unwrap(),
            d(2026, 12, 15).and_hms_opt(9, 30, 0).unwrap()
        );
        assert!(parse_ical_start("2026-12-15T09:30:00Z").is_some());
        assert!(parse_ical_start("garbage").is_none());
    }
}
