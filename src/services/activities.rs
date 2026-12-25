//! Live Activities (F2): progress items pushed by `neux.exe activity ...` (WM_COPYDATA JSON).
//! Pure state + CLI parsing; no Win32 here so it is unit-testable.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// `COPYDATASTRUCT.dwData` tag ("XACT") identifying an activity payload.
pub const COPYDATA_TAG: usize = 0x5841_4354;
/// `COPYDATASTRUCT.dwData` tag ("XCMD") identifying a JSON CLI command payload.
pub const COPYDATA_CMD_TAG: usize = 0x5843_4D44;
/// Longest accepted timer duration (24 hours).
pub const MAX_TIMER_SECONDS: u64 = 86_400;
/// Longest accepted timer label (characters).
pub const MAX_TIMER_LABEL_CHARS: usize = 80;
/// Settings sections accepted by the CLI and Local API (canonical titles).
pub const SETTINGS_SECTIONS: [&str; 8] = [
    "General",
    "Dock",
    "Menu Bar",
    "Notch",
    "Media",
    "Productivity",
    "Widgets",
    "About",
];
/// Done / Failed entries disappear after this long.
pub const FINISHED_TTL: Duration = Duration::from_secs(4);
/// Running entries with no update for this long are dropped.
pub const STALE_TTL: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActState {
    Running,
    Done,
    Failed,
}

/// What clicking the activity pill does (G3). In-process only, never on the CLI wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActAction {
    OpenPath(std::path::PathBuf),
}

/// Wire message (CLI -> running instance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityMsg {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: Option<u8>,
    pub state: ActState,
    #[serde(default)]
    pub clear: bool,
    #[serde(skip)]
    pub action: Option<ActAction>,
}

/// Page navigation target shared by the CLI and Local API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageTarget {
    Next,
    Prev,
    Named(String),
}

/// Parsed one-shot CLI command (after argv[0]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Activity(ActivityMsg),
    Notify { title: String, body: String },
    Timer { seconds: u64, label: Option<String> },
    Page(PageTarget),
    Settings { section: String },
}

/// JSON payload sent with `COPYDATA_CMD_TAG` (`{"cmd":"notify",...}` etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
pub enum CommandPayload {
    Notify {
        title: String,
        #[serde(default)]
        body: String,
    },
    Timer {
        seconds: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Page {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    Settings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
    },
}

pub fn validate_timer_seconds(seconds: i64) -> Result<u64, String> {
    if (1..=MAX_TIMER_SECONDS as i64).contains(&seconds) {
        Ok(seconds as u64)
    } else {
        Err(format!("seconds must be 1-{MAX_TIMER_SECONDS}"))
    }
}

pub fn normalize_timer_label(label: Option<String>) -> Result<Option<String>, String> {
    match label {
        None => Ok(None),
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err("label must not be empty".into());
            }
            if trimmed.chars().count() > MAX_TIMER_LABEL_CHARS {
                return Err(format!(
                    "label must be at most {MAX_TIMER_LABEL_CHARS} characters"
                ));
            }
            Ok(Some(trimmed.to_string()))
        }
    }
}

pub fn parse_direction(direction: &str) -> Result<PageTarget, String> {
    match direction.trim().to_ascii_lowercase().as_str() {
        "next" => Ok(PageTarget::Next),
        "prev" => Ok(PageTarget::Prev),
        _ => Err("direction must be next or prev".into()),
    }
}

pub fn normalize_page_name(name: &str) -> Result<String, String> {
    let normalized = name.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err("page name is required".into());
    }
    if crate::services::store::DEFAULT_PAGE_ORDER.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(format!("unknown page: {name}"))
    }
}

pub fn parse_page_target(
    direction: Option<String>,
    name: Option<String>,
) -> Result<PageTarget, String> {
    match (direction, name) {
        (Some(d), None) => parse_direction(&d),
        (None, Some(n)) => Ok(PageTarget::Named(normalize_page_name(&n)?)),
        (Some(_), Some(_)) => Err("page accepts either direction or name, not both".into()),
        (None, None) => Err("page requires direction or name".into()),
    }
}

pub fn normalize_settings_section(section: &str) -> Result<String, String> {
    let trimmed = section.trim();
    if trimmed.is_empty() {
        return Err("section must not be empty".into());
    }
    SETTINGS_SECTIONS
        .iter()
        .find(|s| s.eq_ignore_ascii_case(trimmed))
        .map(|s| (*s).to_string())
        .ok_or_else(|| format!("unknown settings section: {section}"))
}

impl CommandPayload {
    fn into_command(self) -> Result<CliCommand, String> {
        match self {
            CommandPayload::Notify { title, body } => {
                if title.trim().is_empty() {
                    return Err("title is required".into());
                }
                Ok(CliCommand::Notify { title, body })
            }
            CommandPayload::Timer { seconds, label } => {
                let seconds = validate_timer_seconds(seconds)?;
                let label = normalize_timer_label(label)?;
                Ok(CliCommand::Timer { seconds, label })
            }
            CommandPayload::Page { direction, name } => {
                Ok(CliCommand::Page(parse_page_target(direction, name)?))
            }
            CommandPayload::Settings { section } => {
                let section = match section {
                    Some(s) => normalize_settings_section(&s)?,
                    None => "General".to_string(),
                };
                Ok(CliCommand::Settings { section })
            }
        }
    }
}

impl CliCommand {
    /// Wire payload for `COPYDATA_CMD_TAG` (`None` for the legacy activity tag).
    pub fn to_payload(&self) -> Option<CommandPayload> {
        match self {
            CliCommand::Activity(_) => None,
            CliCommand::Notify { title, body } => Some(CommandPayload::Notify {
                title: title.clone(),
                body: body.clone(),
            }),
            CliCommand::Timer { seconds, label } => Some(CommandPayload::Timer {
                seconds: *seconds as i64,
                label: label.clone(),
            }),
            CliCommand::Page(PageTarget::Next) => Some(CommandPayload::Page {
                direction: Some("next".into()),
                name: None,
            }),
            CliCommand::Page(PageTarget::Prev) => Some(CommandPayload::Page {
                direction: Some("prev".into()),
                name: None,
            }),
            CliCommand::Page(PageTarget::Named(name)) => Some(CommandPayload::Page {
                direction: None,
                name: Some(name.clone()),
            }),
            CliCommand::Settings { section } => Some(CommandPayload::Settings {
                section: Some(section.clone()),
            }),
        }
    }
}

/// Parse a `COPYDATA_CMD_TAG` JSON payload into a validated CLI command.
pub fn parse_command_payload(bytes: &[u8]) -> Result<CliCommand, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid utf-8".to_string())?;
    let raw: CommandPayload =
        serde_json::from_str(text.trim()).map_err(|e| format!("invalid json: {e}"))?;
    raw.into_command()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub id: String,
    pub label: String,
    pub value: Option<u8>,
    pub state: ActState,
    pub updated: Instant,
    pub action: Option<ActAction>,
    /// G6 countdown: (end, total). Exempt from the stale rule; `value` = elapsed fraction.
    pub countdown: Option<(Instant, Duration)>,
}

impl Activity {
    /// Whole seconds left on a running countdown (rounded up).
    pub fn remaining_secs(&self, now: Instant) -> Option<u64> {
        let (end, _) = self.countdown?;
        Some(end.saturating_duration_since(now).as_secs_f64().ceil() as u64)
    }
}

#[derive(Debug, Default)]
pub struct Activities {
    items: Vec<Activity>,
    timer_seq: u32,
}

impl Activities {
    /// G6: add a countdown activity `timer:<n>`.
    pub fn start_timer(&mut self, label: Option<String>, dur: Duration, now: Instant) {
        self.timer_seq += 1;
        self.items.push(Activity {
            id: format!("timer:{}", self.timer_seq),
            label: label.unwrap_or_else(|| "Timer".into()),
            value: Some(0),
            state: ActState::Running,
            updated: now,
            action: None,
            countdown: Some((now + dur, dur)),
        });
    }

    pub fn clear_timers(&mut self) {
        self.items.retain(|a| a.countdown.is_none());
    }

    /// 1 Hz: refresh countdown rings. Returns the labels of timers that just reached zero.
    pub fn tick_timers(&mut self, now: Instant) -> Vec<String> {
        let mut fired = Vec::new();
        for a in self.items.iter_mut().filter(|a| a.state == ActState::Running) {
            let Some((end, total)) = a.countdown else { continue };
            if now >= end {
                a.state = ActState::Done;
                a.value = Some(100);
                a.updated = now; // starts the FINISHED_TTL
                fired.push(a.label.clone());
            } else {
                let left = end.saturating_duration_since(now).as_secs_f64();
                a.value = Some((100.0 * (1.0 - left / total.as_secs_f64())).clamp(0.0, 99.0) as u8);
            }
        }
        fired
    }

    pub fn apply(&mut self, m: ActivityMsg, now: Instant) {
        if m.clear {
            self.items.retain(|a| a.id != m.id);
            return;
        }
        let value = m.value.map(|v| v.min(100));
        if let Some(a) = self.items.iter_mut().find(|a| a.id == m.id) {
            if !m.label.is_empty() {
                a.label = m.label;
            }
            // A bare `--done` / `--fail` keeps the last known value.
            if value.is_some() || m.state == ActState::Running {
                a.value = value;
            }
            a.state = m.state;
            a.updated = now;
            if m.action.is_some() {
                a.action = m.action;
            }
        } else {
            self.items.push(Activity { id: m.id, label: m.label, value, state: m.state, updated: now, action: m.action, countdown: None });
        }
    }

    /// Drop expired entries; true when something was removed.
    pub fn prune(&mut self, now: Instant) -> bool {
        let n = self.items.len();
        self.items.retain(|a| {
            let age = now.saturating_duration_since(a.updated);
            match a.state {
                ActState::Running => a.countdown.is_some() || age < STALE_TTL,
                _ => age < FINISHED_TTL,
            }
        });
        self.items.len() != n
    }

    /// Most recently updated visible activity and the number of others.
    /// G6 countdown timers remain visible even when `include_external` (`general.live_activities`) is false.
    pub fn primary(&self, include_external: bool) -> Option<(&Activity, usize)> {
        let mut count = 0usize;
        let mut best: Option<&Activity> = None;
        for a in self.items.iter().filter(|a| include_external || a.countdown.is_some()) {
            count += 1;
            if best.is_none_or(|b| a.updated >= b.updated) {
                best = Some(a);
            }
        }
        best.map(|a| (a, count - 1))
    }

    /// True while the primary visible entry is an indeterminate running spinner.
    pub fn spinner_visible(&self, include_external: bool) -> bool {
        self.primary(include_external)
            .is_some_and(|(a, _)| a.state == ActState::Running && a.value.is_none())
    }
}

/// Parse CLI args (after argv[0]). `None` = not an `activity` invocation (normal launch).
pub fn parse_cli(args: &[String]) -> Option<Result<ActivityMsg, String>> {
    if args.first().map(String::as_str) != Some("activity") {
        return None;
    }
    Some(parse_activity_args(&args[1..]))
}

fn parse_activity_args(args: &[String]) -> Result<ActivityMsg, String> {
    let mut m = ActivityMsg { id: String::new(), label: String::new(), value: None, state: ActState::Running, clear: false, action: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--id" => m.id = it.next().ok_or("--id needs a value")?.clone(),
            "--label" => m.label = it.next().ok_or("--label needs a value")?.clone(),
            "--value" => {
                let v: u8 = it
                    .next()
                    .ok_or("--value needs a value")?
                    .parse()
                    .map_err(|_| "--value must be 0-100")?;
                if v > 100 {
                    return Err("--value must be 0-100".into());
                }
                m.value = Some(v);
            }
            "--done" => m.state = ActState::Done,
            "--fail" => m.state = ActState::Failed,
            "--clear" => m.clear = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if m.id.is_empty() {
        return Err("--id is required".into());
    }
    Ok(m)
}

/// Parse CLI args (after argv[0]) for any one-shot command.
/// `None` = not a recognized CLI invocation (normal GUI launch).
pub fn parse_cli_command(args: &[String]) -> Option<Result<CliCommand, String>> {
    let first = args.first()?.as_str();
    match first {
        "activity" => Some(parse_activity_args(&args[1..]).map(CliCommand::Activity)),
        "notify" => Some(parse_notify_args(&args[1..])),
        "timer" => Some(parse_timer_args(&args[1..])),
        "page" => Some(parse_page_args(&args[1..])),
        "settings" => Some(parse_settings_args(&args[1..])),
        _ => None,
    }
}

fn parse_notify_args(args: &[String]) -> Result<CliCommand, String> {
    let mut title: Option<String> = None;
    let mut body = String::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--title" => title = Some(it.next().ok_or("--title needs a value")?.clone()),
            "--body" => body = it.next().ok_or("--body needs a value")?.clone(),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let title = title.ok_or("--title is required")?;
    if title.trim().is_empty() {
        return Err("--title is required".into());
    }
    Ok(CliCommand::Notify { title, body })
}

fn parse_timer_args(args: &[String]) -> Result<CliCommand, String> {
    let mut duration: Option<String> = None;
    let mut label: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--label" => label = Some(it.next().ok_or("--label needs a value")?.clone()),
            other if other.starts_with('-') => return Err(format!("unknown argument: {other}")),
            other => {
                if duration.is_some() {
                    return Err(format!("unknown argument: {other}"));
                }
                duration = Some(other.to_string());
            }
        }
    }
    let duration = duration.ok_or("timer duration is required")?;
    let (dur, embedded_label) = crate::services::ask::parse_timer(&duration)
        .ok_or_else(|| format!("invalid duration: {duration}"))?;
    let seconds = validate_timer_seconds(dur.as_secs() as i64)?;
    let label = normalize_timer_label(label.or(embedded_label))?;
    Ok(CliCommand::Timer { seconds, label })
}

fn parse_page_args(args: &[String]) -> Result<CliCommand, String> {
    let target = args.first().ok_or("page target is required")?;
    if let Some(extra) = args.get(1) {
        return Err(format!("unknown argument: {extra}"));
    }
    if target.starts_with('-') {
        return Err(format!("unknown argument: {target}"));
    }
    let target = match target.trim().to_ascii_lowercase().as_str() {
        "next" => PageTarget::Next,
        "prev" => PageTarget::Prev,
        _ => PageTarget::Named(normalize_page_name(target)?),
    };
    Ok(CliCommand::Page(target))
}

fn parse_settings_args(args: &[String]) -> Result<CliCommand, String> {
    match args {
        [] => Ok(CliCommand::Settings { section: "General".to_string() }),
        [section] => {
            if section.starts_with('-') {
                return Err(format!("unknown argument: {section}"));
            }
            Ok(CliCommand::Settings { section: normalize_settings_section(section)? })
        }
        [_, extra, ..] => Err(format!("unknown argument: {extra}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn msg(id: &str, value: Option<u8>, state: ActState) -> ActivityMsg {
        ActivityMsg { id: id.into(), label: id.into(), value, state, clear: false, action: None }
    }

    #[test]
    fn cli_parses_flags() {
        assert!(parse_cli(&s(&[])).is_none());
        assert!(parse_cli(&s(&["--other"])).is_none());
        let m = parse_cli(&s(&["activity", "--id", "b", "--label", "Build", "--value", "42"])).unwrap().unwrap();
        assert_eq!((m.id.as_str(), m.label.as_str(), m.value, m.state), ("b", "Build", Some(42), ActState::Running));
        let m = parse_cli(&s(&["activity", "--id", "b", "--fail"])).unwrap().unwrap();
        assert_eq!(m.state, ActState::Failed);
        let m = parse_cli(&s(&["activity", "--id", "b", "--clear"])).unwrap().unwrap();
        assert!(m.clear);
        assert!(parse_cli(&s(&["activity", "--label", "x"])).unwrap().is_err());
        assert!(parse_cli(&s(&["activity", "--id", "b", "--value", "101"])).unwrap().is_err());
        assert!(parse_cli(&s(&["activity", "--id", "b", "--value"])).unwrap().is_err());
        assert!(parse_cli(&s(&["activity", "--id", "b", "--bogus"])).unwrap().is_err());
    }

    #[test]
    fn json_round_trip() {
        let m = msg("a", Some(7), ActState::Done);
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<ActivityMsg>(&j).unwrap(), m);
    }

    #[test]
    fn upsert_and_primary() {
        let t0 = Instant::now();
        let mut a = Activities::default();
        assert!(a.primary(true).is_none());
        a.apply(msg("a", Some(10), ActState::Running), t0);
        a.apply(msg("b", None, ActState::Running), t0 + Duration::from_secs(1));
        let (p, others) = a.primary(true).unwrap();
        assert_eq!((p.id.as_str(), others), ("b", 1));
        assert!(a.spinner_visible(true));
        a.apply(msg("a", Some(50), ActState::Running), t0 + Duration::from_secs(2));
        let (p, _) = a.primary(true).unwrap();
        assert_eq!((p.id.as_str(), p.value), ("a", Some(50)));
        assert!(!a.spinner_visible(true));
    }

    #[test]
    fn done_keeps_value_and_expires() {
        let t0 = Instant::now();
        let mut a = Activities::default();
        a.apply(msg("a", Some(80), ActState::Running), t0);
        a.apply(ActivityMsg { value: None, ..msg("a", None, ActState::Done) }, t0);
        assert_eq!(a.primary(true).unwrap().0.value, Some(80));
        assert!(!a.prune(t0 + Duration::from_secs(3)));
        assert!(a.prune(t0 + Duration::from_secs(5)));
        assert!(a.primary(true).is_none());
    }

    #[test]
    fn countdown_ticks_fires_and_survives_stale() {
        let t0 = Instant::now();
        let mut a = Activities::default();
        a.start_timer(None, Duration::from_secs(1000), t0);
        a.start_timer(Some("tea".into()), Duration::from_secs(100), t0);
        assert!(a.tick_timers(t0 + Duration::from_secs(50)).is_empty());
        assert!(!a.prune(t0 + Duration::from_secs(700)), "countdown not stale");
        let p = a.primary(true).unwrap().0;
        assert_eq!((p.id.as_str(), p.label.as_str(), p.value), ("timer:2", "tea", Some(50)));
        assert_eq!(p.remaining_secs(t0 + Duration::from_secs(50)), Some(50));
        assert_eq!(a.tick_timers(t0 + Duration::from_secs(100)), vec!["tea".to_string()]);
        assert!(a.tick_timers(t0 + Duration::from_secs(101)).is_empty(), "fires once");
        a.clear_timers();
        assert!(a.primary(true).is_none());
    }

    #[test]
    fn timers_stay_visible_when_live_activities_off() {
        let t0 = Instant::now();
        let mut a = Activities::default();
        a.apply(msg("dl:file.zip", None, ActState::Running), t0);
        assert!(a.primary(false).is_none());
        a.start_timer(Some("tea".into()), Duration::from_secs(60), t0 + Duration::from_secs(1));
        let (p, extra) = a.primary(false).unwrap();
        assert_eq!((p.id.as_str(), extra), ("timer:1", 0));
        let (_, extra_all) = a.primary(true).unwrap();
        assert_eq!(extra_all, 1);
    }

    #[test]
    fn stale_running_dropped_and_clear() {
        let t0 = Instant::now();
        let mut a = Activities::default();
        a.apply(msg("a", None, ActState::Running), t0);
        assert!(!a.prune(t0 + Duration::from_secs(599)));
        assert!(a.prune(t0 + Duration::from_secs(601)));
        a.apply(msg("b", None, ActState::Running), t0);
        a.apply(ActivityMsg { clear: true, ..msg("b", None, ActState::Running) }, t0);
        assert!(a.primary(true).is_none());
    }

    #[test]
    fn cli_edge_cases_missing_values_and_unknown_args() {
        assert_eq!(
            parse_cli(&s(&["activity"])).unwrap().unwrap_err(),
            "--id is required"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id"])).unwrap().unwrap_err(),
            "--id needs a value"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", "x", "--label"])).unwrap().unwrap_err(),
            "--label needs a value"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", "x", "--value"])).unwrap().unwrap_err(),
            "--value needs a value"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", ""])).unwrap().unwrap_err(),
            "--id is required"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", "x", "positional"])).unwrap().unwrap_err(),
            "unknown argument: positional"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", "x", "--ID", "y"])).unwrap().unwrap_err(),
            "unknown argument: --ID"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", "x", "-id", "y"])).unwrap().unwrap_err(),
            "unknown argument: -id"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--id", "x", "--bogus"])).unwrap().unwrap_err(),
            "unknown argument: --bogus"
        );
        assert!(parse_cli(&s(&["Activity", "--id", "x"])).is_none());
        assert!(parse_cli(&s(&["--id", "x"])).is_none());
        assert!(parse_cli(&s(&["activity", "--id", "x", "--"])).unwrap().is_err());

        // A flag-looking token after --label is consumed as the label value.
        let m = parse_cli(&s(&["activity", "--id", "x", "--label", "--done"])).unwrap().unwrap();
        assert_eq!((m.label.as_str(), m.state), ("--done", ActState::Running));

        // Direct parser call without the leading "activity" token.
        assert_eq!(parse_activity_args(&s(&[])).unwrap_err(), "--id is required");
        assert_eq!(parse_activity_args(&s(&["--id", "direct"])).unwrap().id, "direct");
    }

    #[test]
    fn cli_value_bounds_and_parse_errors() {
        let zero = parse_cli(&s(&["activity", "--id", "x", "--value", "0"])).unwrap().unwrap();
        assert_eq!(zero.value, Some(0));
        let hundred = parse_cli(&s(&["activity", "--id", "x", "--value", "100"])).unwrap().unwrap();
        assert_eq!(hundred.value, Some(100));

        for bad in ["101", "255", "256", "-1", "abc", "1.5", "", " 5"] {
            let err = parse_cli(&s(&["activity", "--id", "x", "--value", bad]))
                .unwrap()
                .unwrap_err();
            assert_eq!(err, "--value must be 0-100", "value {bad:?}");
        }
    }

    #[test]
    fn cli_done_fail_clear_combinations_and_order() {
        let done = parse_cli(&s(&["activity", "--id", "x", "--done"])).unwrap().unwrap();
        assert_eq!((done.state, done.clear), (ActState::Done, false));
        let fail = parse_cli(&s(&["activity", "--id", "x", "--fail"])).unwrap().unwrap();
        assert_eq!((fail.state, fail.clear), (ActState::Failed, false));

        // Last state flag wins.
        let done_then_fail =
            parse_cli(&s(&["activity", "--id", "x", "--done", "--fail"])).unwrap().unwrap();
        assert_eq!(done_then_fail.state, ActState::Failed);
        let fail_then_done =
            parse_cli(&s(&["activity", "--id", "x", "--fail", "--done"])).unwrap().unwrap();
        assert_eq!(fail_then_done.state, ActState::Done);

        let all = parse_cli(&s(&["activity", "--id", "x", "--done", "--fail", "--clear"]))
            .unwrap()
            .unwrap();
        assert_eq!((all.state, all.clear), (ActState::Failed, true));
        let clear_done = parse_cli(&s(&["activity", "--clear", "--id", "x", "--done"]))
            .unwrap()
            .unwrap();
        assert_eq!((clear_done.state, clear_done.clear), (ActState::Done, true));
        let clear_only = parse_cli(&s(&["activity", "--id", "x", "--clear"])).unwrap().unwrap();
        assert_eq!((clear_only.state, clear_only.clear), (ActState::Running, true));

        assert_eq!(
            parse_cli(&s(&["activity", "--clear"])).unwrap().unwrap_err(),
            "--id is required"
        );
        assert_eq!(
            parse_cli(&s(&["activity", "--done"])).unwrap().unwrap_err(),
            "--id is required"
        );
    }

    #[test]
    fn cli_accepts_any_argument_order_and_last_value_wins() {
        let m = parse_cli(&s(&["activity", "--value", "30", "--label", "Build", "--id", "job-1"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            (m.id.as_str(), m.label.as_str(), m.value, m.state, m.clear),
            ("job-1", "Build", Some(30), ActState::Running, false)
        );

        let m = parse_cli(&s(&[
            "activity", "--done", "--id", "job-2", "--label", "Deploy", "--value", "100",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            (m.id.as_str(), m.label.as_str(), m.value, m.state),
            ("job-2", "Deploy", Some(100), ActState::Done)
        );

        let dup = parse_cli(&s(&[
            "activity", "--id", "a", "--id", "b", "--label", "first", "--label", "second",
            "--value", "10", "--value", "20",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            (dup.id.as_str(), dup.label.as_str(), dup.value),
            ("b", "second", Some(20))
        );

        let unicode = parse_cli(&s(&[
            "activity", "--clear", "--id", "unduh:laporan", "--label", "Laporan 📄", "--fail",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            (unicode.id.as_str(), unicode.label.as_str(), unicode.state, unicode.clear),
            ("unduh:laporan", "Laporan 📄", ActState::Failed, true)
        );
    }

    #[test]
    fn cli_command_parses_notify() {
        assert_eq!(
            parse_cli_command(&s(&["notify", "--title", "Hi"])).unwrap().unwrap(),
            CliCommand::Notify { title: "Hi".into(), body: String::new() }
        );
        assert_eq!(
            parse_cli_command(&s(&["notify", "--body", "there", "--title", "Hi"]))
                .unwrap()
                .unwrap(),
            CliCommand::Notify { title: "Hi".into(), body: "there".into() }
        );
        assert_eq!(
            parse_cli_command(&s(&[
                "notify", "--title", "A", "--title", "B", "--body", "x", "--body", "y",
            ]))
            .unwrap()
            .unwrap(),
            CliCommand::Notify { title: "B".into(), body: "y".into() }
        );
        assert_eq!(
            parse_cli_command(&s(&["notify"])).unwrap().unwrap_err(),
            "--title is required"
        );
        assert_eq!(
            parse_cli_command(&s(&["notify", "--title", "   "])).unwrap().unwrap_err(),
            "--title is required"
        );
        assert_eq!(
            parse_cli_command(&s(&["notify", "--title"])).unwrap().unwrap_err(),
            "--title needs a value"
        );
        assert_eq!(
            parse_cli_command(&s(&["notify", "--title", "Hi", "--body"])).unwrap().unwrap_err(),
            "--body needs a value"
        );
        assert_eq!(
            parse_cli_command(&s(&["notify", "--title", "Hi", "--bogus"])).unwrap().unwrap_err(),
            "unknown argument: --bogus"
        );
        assert_eq!(
            parse_cli_command(&s(&["notify", "--title", "Hi", "extra"])).unwrap().unwrap_err(),
            "unknown argument: extra"
        );
    }

    #[test]
    fn cli_command_parses_timer() {
        assert_eq!(
            parse_cli_command(&s(&["timer", "5m"])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 300, label: None }
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "90s", "--label", "Tea"])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 90, label: Some("Tea".into()) }
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "--label", "Pasta", "1h30m"])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 5400, label: Some("Pasta".into()) }
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "24h"])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 86_400, label: None }
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "5m", "--label", "  Tea  "])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 300, label: Some("Tea".into()) }
        );
        // ask::parse_timer supports an inline label; --label wins when both are present.
        assert_eq!(
            parse_cli_command(&s(&["timer", "10m tea"])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 600, label: Some("tea".into()) }
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "10m tea", "--label", "Coffee"])).unwrap().unwrap(),
            CliCommand::Timer { seconds: 600, label: Some("Coffee".into()) }
        );
        let max_label = "a".repeat(MAX_TIMER_LABEL_CHARS);
        assert_eq!(
            parse_cli_command(&s(&["timer", "1s", "--label", max_label.as_str()]))
                .unwrap()
                .unwrap(),
            CliCommand::Timer { seconds: 1, label: Some(max_label) }
        );
        let too_long = "a".repeat(MAX_TIMER_LABEL_CHARS + 1);
        assert_eq!(
            parse_cli_command(&s(&["timer", "1s", "--label", too_long.as_str()]))
                .unwrap()
                .unwrap_err(),
            "label must be at most 80 characters"
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "1s", "--label", "  "])).unwrap().unwrap_err(),
            "label must not be empty"
        );
        assert_eq!(
            parse_cli_command(&s(&["timer"])).unwrap().unwrap_err(),
            "timer duration is required"
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "--label", "Tea"])).unwrap().unwrap_err(),
            "timer duration is required"
        );
        for bad in ["0m", "25h", "5", "abc", ""] {
            assert_eq!(
                parse_cli_command(&s(&["timer", bad])).unwrap().unwrap_err(),
                format!("invalid duration: {bad}"),
                "{bad:?}"
            );
        }
        assert_eq!(
            parse_cli_command(&s(&["timer", "5m", "--label"])).unwrap().unwrap_err(),
            "--label needs a value"
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "5m", "extra"])).unwrap().unwrap_err(),
            "unknown argument: extra"
        );
        assert_eq!(
            parse_cli_command(&s(&["timer", "5m", "--bogus"])).unwrap().unwrap_err(),
            "unknown argument: --bogus"
        );
    }

    #[test]
    fn cli_command_parses_page() {
        assert_eq!(
            parse_cli_command(&s(&["page", "next"])).unwrap().unwrap(),
            CliCommand::Page(PageTarget::Next)
        );
        assert_eq!(
            parse_cli_command(&s(&["page", "prev"])).unwrap().unwrap(),
            CliCommand::Page(PageTarget::Prev)
        );
        assert_eq!(
            parse_cli_command(&s(&["page", "NEXT"])).unwrap().unwrap(),
            CliCommand::Page(PageTarget::Next)
        );
        assert_eq!(
            parse_cli_command(&s(&["page", "music"])).unwrap().unwrap(),
            CliCommand::Page(PageTarget::Named("music".into()))
        );
        assert_eq!(
            parse_cli_command(&s(&["page", "Music"])).unwrap().unwrap(),
            CliCommand::Page(PageTarget::Named("music".into()))
        );
        for name in crate::services::store::DEFAULT_PAGE_ORDER {
            assert_eq!(
                parse_cli_command(&s(&["page", name])).unwrap().unwrap(),
                CliCommand::Page(PageTarget::Named(name.to_string())),
                "{name}"
            );
        }
        assert_eq!(
            parse_cli_command(&s(&["page", "nope"])).unwrap().unwrap_err(),
            "unknown page: nope"
        );
        assert_eq!(
            parse_cli_command(&s(&["page"])).unwrap().unwrap_err(),
            "page target is required"
        );
        assert_eq!(
            parse_cli_command(&s(&["page", ""])).unwrap().unwrap_err(),
            "page name is required"
        );
        assert_eq!(
            parse_cli_command(&s(&["page", "next", "extra"])).unwrap().unwrap_err(),
            "unknown argument: extra"
        );
        assert_eq!(
            parse_cli_command(&s(&["page", "--bogus"])).unwrap().unwrap_err(),
            "unknown argument: --bogus"
        );
    }

    #[test]
    fn cli_command_parses_settings() {
        assert_eq!(
            parse_cli_command(&s(&["settings"])).unwrap().unwrap(),
            CliCommand::Settings { section: "General".into() }
        );
        assert_eq!(
            parse_cli_command(&s(&["settings", "notch"])).unwrap().unwrap(),
            CliCommand::Settings { section: "Notch".into() }
        );
        assert_eq!(
            parse_cli_command(&s(&["settings", "PRODUCTIVITY"])).unwrap().unwrap(),
            CliCommand::Settings { section: "Productivity".into() }
        );
        for section in SETTINGS_SECTIONS {
            assert_eq!(
                parse_cli_command(&s(&["settings", section])).unwrap().unwrap(),
                CliCommand::Settings { section: section.to_string() },
                "{section}"
            );
        }
        assert_eq!(
            parse_cli_command(&s(&["settings", "nope"])).unwrap().unwrap_err(),
            "unknown settings section: nope"
        );
        assert_eq!(
            parse_cli_command(&s(&["settings", ""])).unwrap().unwrap_err(),
            "section must not be empty"
        );
        assert_eq!(
            parse_cli_command(&s(&["settings", "notch", "extra"])).unwrap().unwrap_err(),
            "unknown argument: extra"
        );
        assert_eq!(
            parse_cli_command(&s(&["settings", "--bogus"])).unwrap().unwrap_err(),
            "unknown argument: --bogus"
        );
    }

    #[test]
    fn cli_command_parses_activity_and_ignores_unknown_commands() {
        assert!(parse_cli_command(&s(&[])).is_none());
        assert!(parse_cli_command(&s(&["--other"])).is_none());
        assert!(parse_cli_command(&s(&["Activity", "--id", "x"])).is_none());
        let cmd = parse_cli_command(&s(&[
            "activity", "--id", "x", "--label", "Build", "--value", "42",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            cmd,
            CliCommand::Activity(ActivityMsg {
                id: "x".into(),
                label: "Build".into(),
                value: Some(42),
                state: ActState::Running,
                clear: false,
                action: None,
            })
        );
        assert_eq!(
            parse_cli_command(&s(&["activity", "--label", "x"])).unwrap().unwrap_err(),
            "--id is required"
        );
    }

    #[test]
    fn command_payload_roundtrip_and_validation() {
        let cases = [
            (
                CliCommand::Notify { title: "Hi".into(), body: "there".into() },
                r#"{"cmd":"notify","title":"Hi","body":"there"}"#,
            ),
            (
                CliCommand::Timer { seconds: 300, label: Some("Tea".into()) },
                r#"{"cmd":"timer","seconds":300,"label":"Tea"}"#,
            ),
            (
                CliCommand::Timer { seconds: 1, label: None },
                r#"{"cmd":"timer","seconds":1}"#,
            ),
            (
                CliCommand::Page(PageTarget::Next),
                r#"{"cmd":"page","direction":"next"}"#,
            ),
            (
                CliCommand::Page(PageTarget::Prev),
                r#"{"cmd":"page","direction":"prev"}"#,
            ),
            (
                CliCommand::Page(PageTarget::Named("music".into())),
                r#"{"cmd":"page","name":"music"}"#,
            ),
            (
                CliCommand::Settings { section: "Notch".into() },
                r#"{"cmd":"settings","section":"Notch"}"#,
            ),
        ];
        for (cmd, json) in cases {
            let payload = cmd.to_payload().expect("payload");
            assert_eq!(serde_json::to_string(&payload).unwrap(), json);
            assert_eq!(parse_command_payload(json.as_bytes()).unwrap(), cmd);
        }
        assert!(CliCommand::Activity(msg("a", None, ActState::Running)).to_payload().is_none());

        assert_eq!(
            parse_command_payload(br#"{"cmd":"notify","title":"Hi"}"#).unwrap(),
            CliCommand::Notify { title: "Hi".into(), body: String::new() }
        );
        assert_eq!(
            parse_command_payload(br#"{"cmd":"settings"}"#).unwrap(),
            CliCommand::Settings { section: "General".into() }
        );
        assert_eq!(
            parse_command_payload(br#"{"cmd":"settings","section":"notch"}"#).unwrap(),
            CliCommand::Settings { section: "Notch".into() }
        );
        assert_eq!(
            parse_command_payload(br#"{"cmd":"page","name":"Music"}"#).unwrap(),
            CliCommand::Page(PageTarget::Named("music".into()))
        );
        assert_eq!(
            parse_command_payload(br#"{"cmd":"timer","seconds":86400}"#).unwrap(),
            CliCommand::Timer { seconds: 86_400, label: None }
        );

        assert_eq!(parse_command_payload(&[0xff, 0xfe]).unwrap_err(), "invalid utf-8");
        for bad in ["", "not json", "{}", r#"{"cmd":"nope"}"#, r#"{"cmd":"notify"}"#] {
            let err = parse_command_payload(bad.as_bytes()).unwrap_err();
            assert!(err.starts_with("invalid json:"), "{bad:?} -> {err}");
        }
        let err_cases = [
            (r#"{"cmd":"notify","title":" "}"#, "title is required"),
            (r#"{"cmd":"timer","seconds":0}"#, "seconds must be 1-86400"),
            (r#"{"cmd":"timer","seconds":-1}"#, "seconds must be 1-86400"),
            (r#"{"cmd":"timer","seconds":86401}"#, "seconds must be 1-86400"),
            (r#"{"cmd":"timer","seconds":300,"label":""}"#, "label must not be empty"),
            (r#"{"cmd":"timer","seconds":300,"label":"   "}"#, "label must not be empty"),
            (r#"{"cmd":"page"}"#, "page requires direction or name"),
            (
                r#"{"cmd":"page","direction":"next","name":"music"}"#,
                "page accepts either direction or name, not both",
            ),
            (r#"{"cmd":"page","direction":"up"}"#, "direction must be next or prev"),
            (r#"{"cmd":"page","name":"nope"}"#, "unknown page: nope"),
            (r#"{"cmd":"page","name":""}"#, "page name is required"),
            (r#"{"cmd":"settings","section":"nope"}"#, "unknown settings section: nope"),
            (r#"{"cmd":"settings","section":""}"#, "section must not be empty"),
        ];
        for (json, expected) in err_cases {
            assert_eq!(parse_command_payload(json.as_bytes()).unwrap_err(), expected, "{json}");
        }
        let too_long = format!(
            r#"{{"cmd":"timer","seconds":300,"label":"{}"}}"#,
            "a".repeat(MAX_TIMER_LABEL_CHARS + 1)
        );
        assert_eq!(
            parse_command_payload(too_long.as_bytes()).unwrap_err(),
            "label must be at most 80 characters"
        );
    }
}
