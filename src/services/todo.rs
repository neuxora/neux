//! To-do tasks with optional start/end times, ordered mode and snoozable reminders (`data/todo.json`).
//!
//! All timestamps are "naive local" seconds (local wall clock read as if UTC), so day math is
//! plain integer arithmetic and the file stays timezone independent.

use std::path::PathBuf;

use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::services::ical::IcalEvent;
use crate::services::store::{app_data_dir, write_json_atomic};

const DAY: i64 = 86_400;
/// Reminders overdue by more than this are dropped silently (app was closed / asleep).
pub const STALE_SECS: i64 = 6 * 3600;
/// Done tasks older than this many days are purged.
const KEEP_DONE_DAYS: i64 = 1;
pub const MAX_TASKS: usize = 200;

/// Current local wall clock as naive seconds.
pub fn now_naive() -> i64 {
    Local::now().naive_local().and_utc().timestamp()
}

pub fn day_of(secs: i64) -> i64 {
    secs.div_euclid(DAY)
}

pub fn date_of(secs: i64) -> NaiveDate {
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|d| d.date_naive())
        .unwrap_or_default()
}

pub fn midnight_of(date: NaiveDate) -> i64 {
    date.and_hms_opt(0, 0, 0).map(|d| d.and_utc().timestamp()).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderKind {
    Start,
    End,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Task {
    pub id: u64,
    pub title: String,
    pub done: bool,
    pub done_at: Option<i64>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// Next time the start / end reminder fires (None = nothing pending).
    pub start_fire: Option<i64>,
    pub end_fire: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TodoData {
    next_id: u64,
    tasks: Vec<Task>,
}

/// `Title @14:30` or `Title @14:30-15:00` -> (title, start, end). A start already past today
/// rolls to tomorrow. Returns None for an empty title.
pub fn parse_task_input(input: &str, now: i64) -> Option<(String, Option<i64>, Option<i64>)> {
    let input = input.trim();
    let (title, time) = match input.rfind('@') {
        Some(i) if i == 0 || input.as_bytes()[i - 1] == b' ' => (input[..i].trim(), Some(&input[i + 1..])),
        _ => (input, None),
    };
    let parsed = time.and_then(|t| {
        let (a, b) = match t.split_once('-') {
            Some((a, b)) => (a, Some(b)),
            None => (t, None),
        };
        let a = parse_hm(a)?;
        Some((a, b.and_then(parse_hm)))
    });
    let title = if parsed.is_some() { title } else { input };
    if title.is_empty() {
        return None;
    }
    let Some((s, e)) = parsed else {
        return Some((title.to_string(), None, None));
    };
    let mut start = day_of(now) * DAY + s;
    if start < now {
        start += DAY;
    }
    let end = e.map(|e| day_of(start) * DAY + e).filter(|&e| e > start);
    Some((title.to_string(), Some(start), end))
}

/// `H:MM` / `HH:MM` / `H` -> seconds after midnight.
fn parse_hm(s: &str) -> Option<i64> {
    let s = s.trim();
    let (h, m) = s.split_once(':').unwrap_or((s, "0"));
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 3600 + m * 60)
}

/// Indices of `tasks` in display order. Unordered: pending by start time (untimed last, then
/// insertion), done last. Ordered: insertion order untouched.
pub fn display_order(tasks: &[Task], ordered: bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..tasks.len()).collect();
    if !ordered {
        idx.sort_by_key(|&i| {
            let t = &tasks[i];
            (t.done, t.start.unwrap_or(i64::MAX), i)
        });
    }
    idx
}

/// Ordered mode: only the first unfinished task may be completed; any task may be un-done.
pub fn can_toggle(tasks: &[Task], id: u64, ordered: bool) -> bool {
    if !ordered {
        return true;
    }
    match tasks.iter().find(|t| !t.done) {
        Some(first) => first.id == id || tasks.iter().any(|t| t.id == id && t.done),
        None => true,
    }
}

pub struct TodoService {
    path: Option<PathBuf>,
    data: TodoData,
}

impl TodoService {
    pub fn open_default() -> Self {
        Self::open_at(app_data_dir().join("data").join("todo.json"))
    }

    pub fn open_at(path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|r| serde_json::from_str(&r).ok())
            .unwrap_or_default();
        let mut s = Self { path: Some(path), data };
        s.purge_old(now_naive());
        s
    }

    pub fn tasks(&self) -> &[Task] {
        &self.data.tasks
    }

    pub fn save(&self) {
        if let Some(p) = &self.path {
            let _ = write_json_atomic(p, &self.data);
        }
    }

    fn purge_old(&mut self, now: i64) {
        let cutoff = day_of(now) - KEEP_DONE_DAYS;
        self.data.tasks.retain(|t| !t.done || t.done_at.is_none_or(|d| day_of(d) >= cutoff));
    }

    /// Add from raw input text; returns the new id.
    pub fn add(&mut self, input: &str, now: i64) -> Option<u64> {
        if self.data.tasks.len() >= MAX_TASKS {
            return None;
        }
        let (title, start, end) = parse_task_input(input, now)?;
        self.data.next_id += 1;
        let id = self.data.next_id;
        self.data.tasks.push(Task {
            id,
            title,
            start,
            end,
            start_fire: start,
            end_fire: end,
            ..Default::default()
        });
        self.save();
        Some(id)
    }

    pub fn toggle(&mut self, id: u64, ordered: bool, now: i64) -> bool {
        if !can_toggle(&self.data.tasks, id, ordered) {
            return false;
        }
        let Some(t) = self.data.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        t.done = !t.done;
        t.done_at = t.done.then_some(now);
        self.save();
        true
    }

    pub fn delete(&mut self, id: u64) {
        self.data.tasks.retain(|t| t.id != id);
        self.save();
    }

    /// Pop every reminder whose fire time has come (done tasks never fire). Stale ones are
    /// cleared without being returned.
    pub fn take_due(&mut self, now: i64, remind_start: bool, remind_end: bool) -> Vec<(u64, ReminderKind)> {
        let mut out = Vec::new();
        for t in self.data.tasks.iter_mut().filter(|t| !t.done) {
            for (kind, fire, enabled) in [
                (ReminderKind::Start, &mut t.start_fire, remind_start),
                (ReminderKind::End, &mut t.end_fire, remind_end),
            ] {
                let Some(at) = *fire else { continue };
                if at > now || !enabled {
                    continue;
                }
                *fire = None;
                if now - at <= STALE_SECS {
                    out.push((t.id, kind));
                }
            }
        }
        if !out.is_empty() {
            self.save();
        }
        out
    }

    pub fn snooze(&mut self, id: u64, kind: ReminderKind, now: i64, minutes: u32) {
        if let Some(t) = self.data.tasks.iter_mut().find(|t| t.id == id) {
            let at = Some(now + minutes as i64 * 60);
            match kind {
                ReminderKind::Start => t.start_fire = at,
                ReminderKind::End => t.end_fire = at,
            }
            self.save();
        }
    }

    pub fn find(&self, id: u64) -> Option<&Task> {
        self.data.tasks.iter().find(|t| t.id == id)
    }

    /// (done today, total relevant today) for the status ring: all pending + done today.
    pub fn progress_today(&self, now: i64) -> (usize, usize) {
        let done = self
            .data
            .tasks
            .iter()
            .filter(|t| t.done && t.done_at.is_some_and(|d| day_of(d) == day_of(now)))
            .count();
        let pending = self.data.tasks.iter().filter(|t| !t.done).count();
        (done, done + pending)
    }

    /// Tasks whose start falls on `date`.
    pub fn on_date(&self, date: NaiveDate) -> impl Iterator<Item = &Task> {
        let d = day_of(midnight_of(date));
        self.data.tasks.iter().filter(move |t| t.start.is_some_and(|s| day_of(s) == d))
    }
}

// ---- Calendar helpers (pure) -------------------------------------------------------------

/// First day of the week containing `date`.
pub fn week_start(date: NaiveDate, monday_first: bool) -> NaiveDate {
    let back = if monday_first {
        date.weekday().num_days_from_monday()
    } else {
        date.weekday().num_days_from_sunday()
    };
    date - chrono::Duration::days(back as i64)
}

/// First cell of the 6-row month grid showing `date`'s month.
pub fn month_grid_start(date: NaiveDate, monday_first: bool) -> NaiveDate {
    week_start(date.with_day(1).unwrap_or(date), monday_first)
}

/// Move the calendar anchor one month / week back (`dir < 0`) or forward.
pub fn shift_anchor(anchor: NaiveDate, week_view: bool, dir: i32) -> NaiveDate {
    if week_view {
        return anchor + chrono::Duration::days(7 * dir.signum() as i64);
    }
    let m = chrono::Months::new(1);
    let moved = if dir < 0 { anchor.checked_sub_months(m) } else { anchor.checked_add_months(m) };
    moved.unwrap_or(anchor)
}

/// Local start date and minutes-after-midnight of an iCal event (None minutes = all day).
pub fn event_local_start(ev: &IcalEvent) -> Option<(NaiveDate, Option<u32>)> {
    use chrono::{TimeZone, Timelike};
    let s = ev.start.trim();
    if ev.all_day || s.len() <= 10 {
        return NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok().map(|d| (d, None));
    }
    let utc = s.ends_with('Z');
    let dt = chrono::NaiveDateTime::parse_from_str(s.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S").ok()?;
    let dt = if utc {
        chrono::Utc.from_utc_datetime(&dt).with_timezone(&Local).naive_local()
    } else {
        dt
    };
    Some((dt.date(), Some(dt.hour() * 60 + dt.minute())))
}

/// One line in a day's agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayItem {
    pub minute: Option<u32>,
    pub title: String,
    pub event: bool,
}

/// Tasks and calendar events starting on `date`, timed ones in time order, untimed first.
pub fn items_on(date: NaiveDate, tasks: &[Task], events: &[IcalEvent]) -> Vec<DayItem> {
    let d = day_of(midnight_of(date));
    let mut out: Vec<DayItem> = tasks
        .iter()
        .filter(|t| t.start.is_some_and(|s| day_of(s) == d))
        .map(|t| DayItem {
            minute: t.start.map(|s| (s.rem_euclid(DAY) / 60) as u32),
            title: t.title.clone(),
            event: false,
        })
        .collect();
    out.extend(events.iter().filter_map(|e| {
        let (ed, minute) = event_local_start(e)?;
        (ed == date).then(|| DayItem { minute, title: e.summary.clone(), event: true })
    }));
    out.sort_by_key(|i| i.minute.map_or(-1, |m| m as i32));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_math() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        // 2026-03-10 is a Tuesday; March 1 is a Sunday.
        assert_eq!(week_start(d("2026-03-10"), true), d("2026-03-09"));
        assert_eq!(week_start(d("2026-03-10"), false), d("2026-03-08"));
        assert_eq!(month_grid_start(d("2026-03-10"), true), d("2026-02-23"));
        assert_eq!(month_grid_start(d("2026-03-10"), false), d("2026-03-01"));
        assert_eq!(shift_anchor(d("2026-03-10"), false, 1), d("2026-04-10"));
        assert_eq!(shift_anchor(d("2026-03-31"), false, -1), d("2026-02-28"));
        assert_eq!(shift_anchor(d("2026-03-10"), true, -1), d("2026-03-03"));
    }

    #[test]
    fn day_agenda_merges_tasks_and_events() {
        let mut s = TodoService { path: None, data: TodoData::default() };
        s.add("Task @15:00", NOW - 3 * 3600).unwrap();
        s.add("Untimed", NOW).unwrap();
        let ev = |start: &str, all_day: bool, name: &str| IcalEvent {
            uid: None,
            summary: name.into(),
            start: start.into(),
            end: None,
            location: None,
            all_day,
            join_url: None,
        };
        let events = [
            ev("2026-03-10T09:30:00", false, "Standup"),
            ev("2026-03-10", true, "Holiday"),
            ev("2026-03-11T09:30:00", false, "Tomorrow"),
        ];
        let items = items_on(date_of(NOW), s.tasks(), &events);
        let got: Vec<(Option<u32>, &str, bool)> =
            items.iter().map(|i| (i.minute, i.title.as_str(), i.event)).collect();
        assert_eq!(
            got,
            [(None, "Holiday", true), (Some(570), "Standup", true), (Some(900), "Task", false)]
        );
        assert_eq!(event_local_start(&events[2]).unwrap().0, date_of(NOW) + chrono::Duration::days(1));
    }

    // 2026-03-10 12:00 naive.
    const NOW: i64 = 1_773_144_000;

    fn svc() -> TodoService {
        TodoService { path: None, data: TodoData::default() }
    }

    fn at(h: i64, m: i64) -> i64 {
        day_of(NOW) * DAY + h * 3600 + m * 60
    }

    #[test]
    fn parses_time_suffix() {
        assert_eq!(parse_task_input("Buy milk", NOW), Some(("Buy milk".into(), None, None)));
        assert_eq!(parse_task_input("  ", NOW), None);
        assert_eq!(parse_task_input("@14:30", NOW), None);
        assert_eq!(parse_task_input("Call @14:30", NOW), Some(("Call".into(), Some(at(14, 30)), None)));
        assert_eq!(
            parse_task_input("Gym @13:00-14:15", NOW),
            Some(("Gym".into(), Some(at(13, 0)), Some(at(14, 15))))
        );
        // Already past today -> tomorrow.
        assert_eq!(parse_task_input("Run @9:00", NOW).unwrap().1, Some(at(9, 0) + DAY));
        // End before start is ignored; bad time stays in the title; e-mail style @ is not a time.
        assert_eq!(parse_task_input("X @15:00-14:00", NOW).unwrap().2, None);
        assert_eq!(parse_task_input("mail a@b.com", NOW), Some(("mail a@b.com".into(), None, None)));
        assert_eq!(parse_task_input("Hi @25:00", NOW), Some(("Hi @25:00".into(), None, None)));
    }

    #[test]
    fn ordering_and_ordered_lock() {
        let mut s = svc();
        let a = s.add("late @18:00", NOW).unwrap();
        let b = s.add("plain", NOW).unwrap();
        let c = s.add("early @13:00", NOW).unwrap();
        let titles = |o: Vec<usize>, s: &TodoService| -> Vec<String> {
            o.into_iter().map(|i| s.tasks()[i].title.clone()).collect()
        };
        assert_eq!(titles(display_order(s.tasks(), false), &s), ["early", "late", "plain"]);
        assert_eq!(titles(display_order(s.tasks(), true), &s), ["late", "plain", "early"]);
        // Ordered: only the first unfinished (a) can be completed.
        assert!(!s.toggle(c, true, NOW));
        assert!(s.toggle(a, true, NOW));
        assert!(!s.toggle(c, true, NOW)); // b is first now
        assert!(s.toggle(b, true, NOW));
        assert!(s.toggle(a, true, NOW)); // un-done always allowed
        // Unordered: done sink to the bottom.
        let o = display_order(s.tasks(), false);
        assert_eq!(s.tasks()[*o.last().unwrap()].done, true);
    }

    #[test]
    fn reminders_due_snooze_and_stale() {
        let mut s = svc();
        let id = s.add("Call @14:00-15:00", NOW).unwrap();
        assert!(s.take_due(NOW, true, true).is_empty());
        let due = s.take_due(at(14, 0), true, true);
        assert_eq!(due, [(id, ReminderKind::Start)]);
        assert!(s.take_due(at(14, 0), true, true).is_empty()); // fired once
        s.snooze(id, ReminderKind::Start, at(14, 0), 10);
        assert!(s.take_due(at(14, 9), true, true).is_empty());
        assert_eq!(s.take_due(at(14, 10), true, false), [(id, ReminderKind::Start)]);
        // End reminder disabled -> keeps pending, fires once enabled.
        assert_eq!(s.take_due(at(15, 1), true, true), [(id, ReminderKind::End)]);
        // Stale: cleared without firing.
        let id2 = s.add("Old @13:00", NOW).unwrap();
        assert!(s.take_due(at(13, 0) + STALE_SECS + 60, true, true).is_empty());
        assert!(s.find(id2).unwrap().start_fire.is_none());
        // Done tasks never fire.
        let id3 = s.add("Done @16:00", NOW).unwrap();
        s.toggle(id3, false, NOW);
        assert!(s.take_due(at(16, 0), true, true).is_empty());
    }

    #[test]
    fn progress_and_purge() {
        let mut s = svc();
        let a = s.add("a", NOW).unwrap();
        s.add("b", NOW).unwrap();
        s.toggle(a, false, NOW);
        assert_eq!(s.progress_today(NOW), (1, 2));
        s.purge_old(NOW + 3 * DAY);
        assert_eq!(s.tasks().len(), 1);
        assert_eq!(date_of(NOW).to_string(), "2026-03-10");
        assert_eq!(s.on_date(date_of(NOW)).count(), 0);
    }
}
