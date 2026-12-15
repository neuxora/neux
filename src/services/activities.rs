//! Live Activities (F2): progress items pushed by `xarrisland.exe activity ...` (WM_COPYDATA JSON).
//! Pure state + CLI parsing; no Win32 here so it is unit-testable.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// `COPYDATASTRUCT.dwData` tag ("XACT") identifying an activity payload.
pub const COPYDATA_TAG: usize = 0x5841_4354;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub id: String,
    pub label: String,
    pub value: Option<u8>,
    pub state: ActState,
    pub updated: Instant,
    pub action: Option<ActAction>,
}

#[derive(Debug, Default)]
pub struct Activities {
    items: Vec<Activity>,
}

impl Activities {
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
            self.items.push(Activity { id: m.id, label: m.label, value, state: m.state, updated: now, action: m.action });
        }
    }

    /// Drop expired entries; true when something was removed.
    pub fn prune(&mut self, now: Instant) -> bool {
        let n = self.items.len();
        self.items.retain(|a| {
            let age = now.saturating_duration_since(a.updated);
            match a.state {
                ActState::Running => age < STALE_TTL,
                _ => age < FINISHED_TTL,
            }
        });
        self.items.len() != n
    }

    /// Most recently updated activity and the number of others.
    pub fn primary(&self) -> Option<(&Activity, usize)> {
        self.items.iter().max_by_key(|a| a.updated).map(|a| (a, self.items.len() - 1))
    }

    /// True while the primary entry is an indeterminate running spinner.
    pub fn spinner_visible(&self) -> bool {
        self.primary().is_some_and(|(a, _)| a.state == ActState::Running && a.value.is_none())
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
        assert!(a.primary().is_none());
        a.apply(msg("a", Some(10), ActState::Running), t0);
        a.apply(msg("b", None, ActState::Running), t0 + Duration::from_secs(1));
        let (p, others) = a.primary().unwrap();
        assert_eq!((p.id.as_str(), others), ("b", 1));
        assert!(a.spinner_visible());
        a.apply(msg("a", Some(50), ActState::Running), t0 + Duration::from_secs(2));
        let (p, _) = a.primary().unwrap();
        assert_eq!((p.id.as_str(), p.value), ("a", Some(50)));
        assert!(!a.spinner_visible());
    }

    #[test]
    fn done_keeps_value_and_expires() {
        let t0 = Instant::now();
        let mut a = Activities::default();
        a.apply(msg("a", Some(80), ActState::Running), t0);
        a.apply(ActivityMsg { value: None, ..msg("a", None, ActState::Done) }, t0);
        assert_eq!(a.primary().unwrap().0.value, Some(80));
        assert!(!a.prune(t0 + Duration::from_secs(3)));
        assert!(a.prune(t0 + Duration::from_secs(5)));
        assert!(a.primary().is_none());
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
        assert!(a.primary().is_none());
    }
}
