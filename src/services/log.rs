//! Rotating file logger and diagnostics helpers.
//!
//! Logs live in `%APPDATA%\Neux\logs\neux.log` with simple size-based rotation
//! (`neux.log`, `neux.log.1`, `neux.log.2` — at most 3 files, 1 MiB each).
//! All I/O failures are ignored so logging can never crash or panic the app.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::services::store::SettingsState;

const LOG_DIR_NAME: &str = "logs";
const LOG_FILE_NAME: &str = "neux.log";
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const MAX_ROTATED_INDEX: usize = 2;
const DIAGNOSTICS_LOG_TAIL_LINES: usize = 200;

struct LogInner {
    dir: PathBuf,
    file: Option<File>,
    size: u64,
    initialized: bool,
}

static LOGGER: OnceLock<Mutex<LogInner>> = OnceLock::new();

fn state() -> &'static Mutex<LogInner> {
    LOGGER.get_or_init(|| {
        Mutex::new(LogInner {
            dir: logs_dir(),
            file: None,
            size: 0,
            initialized: false,
        })
    })
}

fn lock_state() -> MutexGuard<'static, LogInner> {
    state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Directory holding `neux.log` and crash reports: `%APPDATA%\Neux\logs`.
pub fn logs_dir() -> PathBuf {
    crate::services::store::app_data_dir().join(LOG_DIR_NAME)
}

/// Full path of the active log file.
pub fn log_file_path() -> PathBuf {
    logs_dir().join(LOG_FILE_NAME)
}

/// Initialize the logger as early as possible during startup. Idempotent.
pub fn init() {
    let newly = {
        let mut inner = lock_state();
        ensure_open(&mut inner)
    };
    if newly {
        info(
            "app",
            format!(
                "Neux v{} starting (pid {})",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            ),
        );
    }
}

/// Append an `INFO` line to the log file.
pub fn info(target: &str, msg: impl AsRef<str>) {
    log_line("INFO", target, msg.as_ref());
}

/// Append a `WARN` line to the log file.
pub fn warn(target: &str, msg: impl AsRef<str>) {
    log_line("WARN", target, msg.as_ref());
}

/// Append an `ERROR` line to the log file.
pub fn error(target: &str, msg: impl AsRef<str>) {
    log_line("ERROR", target, msg.as_ref());
}

/// Best-effort `ERROR` write that skips logging if another thread holds the log lock.
/// Safe to call from the panic hook without risking a deadlock.
pub fn try_error(target: &str, msg: impl AsRef<str>) {
    let Some(mutex) = LOGGER.get() else {
        return;
    };
    let Ok(mut inner) = mutex.try_lock() else {
        return;
    };
    ensure_open(&mut inner);
    let line = format_line("ERROR", target, msg.as_ref());
    write_line(&mut inner, &line);
}

fn log_line(level: &str, target: &str, msg: &str) {
    let line = format_line(level, target, msg);
    let mut inner = lock_state();
    ensure_open(&mut inner);
    write_line(&mut inner, &line);
}

fn ensure_open(inner: &mut LogInner) -> bool {
    if inner.initialized {
        return false;
    }
    inner.initialized = true;
    let _ = fs::create_dir_all(&inner.dir);
    inner.file = open_log_file(&inner.dir);
    inner.size = file_len(inner.file.as_ref());
    true
}

fn open_log_file(dir: &Path) -> Option<File> {
    let path = dir.join(LOG_FILE_NAME);
    if fs::metadata(&path)
        .map(|m| m.len() > MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        rotate_files_in(dir);
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()
}

fn file_len(file: Option<&File>) -> u64 {
    file.and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .unwrap_or(0)
}

fn write_line(inner: &mut LogInner, line: &str) {
    if inner.size > MAX_LOG_BYTES {
        inner.file = None;
        rotate_files_in(&inner.dir);
        inner.file = open_log_file(&inner.dir);
        inner.size = file_len(inner.file.as_ref());
    }
    if inner.file.is_none() {
        inner.file = open_log_file(&inner.dir);
        inner.size = file_len(inner.file.as_ref());
    }
    if let Some(file) = inner.file.as_mut() {
        if file.write_all(line.as_bytes()).is_ok() {
            inner.size = inner.size.saturating_add(line.len() as u64);
        } else {
            inner.file = None;
        }
    }
}

fn format_line(level: &str, target: &str, msg: &str) -> String {
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    format_line_at(&ts, level, target, msg)
}

fn format_line_at(ts: &str, level: &str, target: &str, msg: &str) -> String {
    let clean: String = msg
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    format!("{ts} [{level}] {target}: {clean}\n")
}

fn rotate_files_in(dir: &Path) {
    let _ = fs::remove_file(dir.join(format!("{LOG_FILE_NAME}.{MAX_ROTATED_INDEX}")));
    for idx in (1..MAX_ROTATED_INDEX).rev() {
        let _ = fs::rename(
            dir.join(format!("{LOG_FILE_NAME}.{idx}")),
            dir.join(format!("{LOG_FILE_NAME}.{}", idx + 1)),
        );
    }
    let _ = fs::rename(
        dir.join(LOG_FILE_NAME),
        dir.join(format!("{LOG_FILE_NAME}.1")),
    );
}

/// Read the last `max_lines` lines of `path` (lossy UTF-8; missing file returns empty).
pub fn tail_lines_from(path: &Path, max_lines: usize) -> Vec<String> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if lines.len() > max_lines {
        lines.drain(..lines.len() - max_lines);
    }
    lines
}

/// Last `max_lines` lines of the active `neux.log`.
pub fn tail_lines(max_lines: usize) -> Vec<String> {
    tail_lines_from(&log_file_path(), max_lines)
}

fn crash_log_files_in(dir: &Path) -> Vec<(String, u64)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, u64)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !(name.starts_with("crash-") && name.ends_with(".log")) {
                return None;
            }
            let meta = entry.metadata().ok()?;
            meta.is_file().then_some((name, meta.len()))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Existing crash reports in the log directory as `(file_name, size_bytes)`.
pub fn crash_log_files() -> Vec<(String, u64)> {
    crash_log_files_in(&logs_dir())
}

/// Human-readable OS version, e.g. `Windows 11 Pro 24H2 build 26100 (x86_64)`.
pub fn os_summary() -> String {
    #[cfg(windows)]
    if let Some(win) = windows_os_version() {
        return format!("{win} ({})", std::env::consts::ARCH);
    }
    format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

#[cfg(windows)]
fn windows_os_version() -> Option<String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };

    fn read_sz(name: PCWSTR) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut size = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let err = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
                name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                Some(&mut size),
            )
        };
        if err.is_err() {
            return None;
        }
        let len = (size as usize / std::mem::size_of::<u16>()).min(buf.len());
        let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
        let text = String::from_utf16_lossy(&buf[..end]);
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    fn read_dword(name: PCWSTR) -> Option<u32> {
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let err = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
                name,
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut core::ffi::c_void),
                Some(&mut size),
            )
        };
        err.is_ok().then_some(value)
    }

    let product = read_sz(w!("ProductName"));
    let display = read_sz(w!("DisplayVersion"));
    let build = read_sz(w!("CurrentBuildNumber"));
    let major = read_dword(w!("CurrentMajorVersionNumber"));
    let minor = read_dword(w!("CurrentMinorVersionNumber"));

    let mut parts = Vec::new();
    if let Some(product) = product {
        // Windows 11 still reports "Windows 10 ..." in ProductName; build >= 22000 is Windows 11.
        let product = if build
            .as_deref()
            .and_then(|b| b.parse::<u32>().ok())
            .is_some_and(|b| b >= 22000)
            && product.starts_with("Windows 10")
        {
            product.replacen("Windows 10", "Windows 11", 1)
        } else {
            product
        };
        parts.push(product);
    }
    if let Some(display) = display {
        parts.push(display);
    }
    if let Some(build) = build {
        parts.push(format!("build {build}"));
    } else if let (Some(major), Some(minor)) = (major, minor) {
        parts.push(format!("{major}.{minor}"));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Safe, whitelisted settings summary for diagnostics export.
/// Never includes API keys, tokens, clipboard/notes content, or user file paths.
pub fn diagnostics_summary(settings: &SettingsState) -> String {
    let mut out = String::new();
    let mut push = |key: &str, value: String| {
        out.push_str(&format!("{key}: {value}\n"));
    };
    push("schema_version", settings.schema_version.to_string());
    push(
        "island_enabled",
        settings.general.island_enabled.to_string(),
    );
    push("island_size", settings.general.size.clone());
    push("island_minimal", settings.general.minimal.to_string());
    push(
        "island_mascot_idle",
        settings.general.mascot_idle.to_string(),
    );
    push("language", settings.general.language.clone());
    push("theme", settings.appearance.theme_id.clone());
    push("font_family", settings.appearance.font_family.clone());
    push("dock_enabled", settings.dock.enabled.to_string());
    push("dock_bar_size", format!("{:.1}", settings.dock.bar_size));
    push("dock_auto_hide", settings.dock.auto_hide.to_string());
    push("update_channel", settings.updates.channel.clone());
    push("update_auto_check", settings.updates.auto_check.to_string());
    push(
        "update_auto_install",
        settings.updates.auto_install.to_string(),
    );
    push("local_api", settings.general.local_api.to_string());
    push(
        "download_activities",
        settings.general.download_activities.to_string(),
    );
    out
}

fn replace_ascii_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let lower_hay = haystack.to_ascii_lowercase();
    let lower_needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut last = 0;
    let mut search_from = 0;
    while let Some(rel) = lower_hay[search_from..].find(&lower_needle) {
        let start = search_from + rel;
        let end = start + needle.len();
        out.push_str(&haystack[last..start]);
        out.push_str(replacement);
        last = end;
        search_from = end;
    }
    out.push_str(&haystack[last..]);
    out
}

fn redact_users_segments(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let rest_lower = &lower[i..];
        let next = rest_lower
            .find(":\\users\\")
            .map(|p| (p, 8usize))
            .or_else(|| rest_lower.find(":/users/").map(|p| (p, 8usize)));
        let Some((rel, sep_len)) = next else {
            out.push_str(&line[i..]);
            break;
        };
        let start = i + rel;
        let has_drive = start > 0 && bytes[start - 1].is_ascii_alphabetic();
        if !has_drive {
            out.push_str(&line[i..start + 1]);
            i = start + 1;
            continue;
        }
        let user_start = start + sep_len;
        let mut user_end = user_start;
        while user_end < line.len() {
            let b = bytes[user_end];
            if matches!(
                b,
                b'\\' | b'/' | b'"' | b'\'' | b')' | b']' | b',' | b';' | b'\r' | b'\n' | b'\t'
            ) {
                break;
            }
            user_end += 1;
        }
        if user_end == user_start {
            out.push_str(&line[i..user_start]);
            i = user_start;
            continue;
        }
        out.push_str(&line[i..user_start]);
        out.push_str("<user>");
        i = user_end;
    }
    out
}

/// Redact Windows user-profile paths from a log line before it is copied into a shareable
/// diagnostics report (e.g. `C:\Users\Alice\...` -> `C:\Users\<user>\...`).
fn redact_paths_in_line(line: &str) -> String {
    let mut out = line.to_string();
    for (var, placeholder) in [
        ("LOCALAPPDATA", "%LOCALAPPDATA%"),
        ("APPDATA", "%APPDATA%"),
        ("USERPROFILE", "%USERPROFILE%"),
        ("TEMP", "%TEMP%"),
        ("TMP", "%TMP%"),
    ] {
        if let Ok(value) = std::env::var(var) {
            let trimmed = value.trim_end_matches(['\\', '/']);
            if trimmed.len() >= 4 {
                out = replace_ascii_case_insensitive(&out, trimmed, placeholder);
                let forward = trimmed.replace('\\', "/");
                if forward != trimmed {
                    out = replace_ascii_case_insensitive(&out, &forward, placeholder);
                }
            }
        }
    }
    redact_users_segments(&out)
}

fn build_diagnostics_report_with(
    settings: &SettingsState,
    generated_at: &str,
    os: &str,
    log_tail: &[String],
    crash_logs: &[(String, u64)],
) -> String {
    let mut out = String::new();
    out.push_str("Neux Diagnostics\n================\n");
    out.push_str(&format!("Generated: {generated_at}\n"));
    out.push_str(&format!("Neux version: {}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!("OS: {os}\n"));
    out.push_str(&format!("Architecture: {}\n", std::env::consts::ARCH));
    out.push_str("\nSettings summary (safe fields only)\n-----------------------------------\n");
    out.push_str(&diagnostics_summary(settings));
    out.push_str(
        "\nRecent log (last 200 lines of neux.log)\n---------------------------------------\n",
    );
    if log_tail.is_empty() {
        out.push_str("(no log entries)\n");
    } else {
        for line in log_tail {
            out.push_str(&redact_paths_in_line(line));
            out.push('\n');
        }
    }
    out.push_str("\nCrash logs\n----------\n");
    if crash_logs.is_empty() {
        out.push_str("(none)\n");
    } else {
        for (name, size) in crash_logs {
            out.push_str(&format!("{name} ({size} bytes)\n"));
        }
    }
    out
}

/// Build the full diagnostics report text (version, OS, safe settings, log tail, crash logs).
pub fn build_diagnostics_report(settings: &SettingsState) -> String {
    let generated_at = chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string();
    let os = os_summary();
    let log_tail = tail_lines(DIAGNOSTICS_LOG_TAIL_LINES);
    let crash_logs = crash_log_files();
    build_diagnostics_report_with(settings, &generated_at, &os, &log_tail, &crash_logs)
}

/// Write the diagnostics report to `dest`.
pub fn export_diagnostics(dest: &Path, settings: &SettingsState) -> Result<(), String> {
    let report = build_diagnostics_report(settings);
    fs::write(dest, report).map_err(|e| format!("write diagnostics failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "neux_log_test_{tag}_{}_{}",
            std::process::id(),
            nanos
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn format_line_matches_expected_shape_and_flattens_newlines() {
        let line = format_line_at(
            "2026-12-22 16:30:00",
            "WARN",
            "updater",
            "hello\nworld\r\n!",
        );
        assert_eq!(line, "2026-12-22 16:30:00 [WARN] updater: hello world  !\n");
    }

    #[test]
    fn rotation_keeps_at_most_three_files() {
        let dir = temp_dir("rotate");
        fs::write(dir.join("neux.log"), "active").unwrap();
        fs::write(dir.join("neux.log.1"), "older").unwrap();
        fs::write(dir.join("neux.log.2"), "oldest").unwrap();

        rotate_files_in(&dir);

        assert!(!dir.join("neux.log").exists());
        assert_eq!(
            fs::read_to_string(dir.join("neux.log.1")).unwrap(),
            "active"
        );
        assert_eq!(fs::read_to_string(dir.join("neux.log.2")).unwrap(), "older");
        assert!(!dir.join("neux.log.3").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_lines_returns_only_the_last_requested_lines() {
        let dir = temp_dir("tail");
        let path = dir.join("neux.log");
        fs::write(&path, "one\ntwo\nthree\nfour\n").unwrap();
        assert_eq!(tail_lines_from(&path, 2), vec!["three", "four"]);
        assert_eq!(tail_lines_from(&path, 10).len(), 4);
        assert!(tail_lines_from(&dir.join("missing.log"), 5).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_log_listing_filters_and_sorts() {
        let dir = temp_dir("crash");
        fs::write(dir.join("crash-20261222-160000.log"), "abc").unwrap();
        fs::write(dir.join("crash-20261221-090000.log"), "12345").unwrap();
        fs::write(dir.join("neux.log"), "ignored").unwrap();
        fs::write(dir.join("crash-not-a-log.txt"), "ignored").unwrap();

        let files = crash_log_files_in(&dir);
        assert_eq!(
            files,
            vec![
                ("crash-20261221-090000.log".to_string(), 5),
                ("crash-20261222-160000.log".to_string(), 3),
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn diagnostics_summary_contains_only_safe_fields() {
        let mut settings = SettingsState::default();
        settings.general.island_enabled = true;
        settings.general.size = "130".into();
        settings.dock.enabled = true;
        settings.updates.channel = "beta".into();
        settings.general.local_api = true;

        let summary = diagnostics_summary(&settings);
        assert!(summary.contains("island_enabled: true"));
        assert!(summary.contains("island_size: 130"));
        assert!(summary.contains("dock_enabled: true"));
        assert!(summary.contains("update_channel: beta"));
        assert!(summary.contains("local_api: true"));

        let lower = summary.to_lowercase();
        for forbidden in [
            "api_key",
            "apikey",
            "token",
            "clipboard",
            "notes",
            "password",
            "secret",
            "calendar_ics_url",
            "profile_name",
            "profile_avatar",
        ] {
            assert!(
                !lower.contains(forbidden),
                "diagnostics summary must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn diagnostics_report_includes_all_sections() {
        let settings = SettingsState::default();
        let report = build_diagnostics_report_with(
            &settings,
            "2026-12-22 16:30:00 +07:00",
            "Windows 11 Pro build 26100 (x86_64)",
            &["2026-12-22 16:29:00 [INFO] app: hello".to_string()],
            &[("crash-20261222-160000.log".to_string(), 42)],
        );
        assert!(report.contains(&format!("Neux version: {}", env!("CARGO_PKG_VERSION"))));
        assert!(report.contains("OS: Windows 11 Pro build 26100 (x86_64)"));
        assert!(report.contains(&format!("Architecture: {}", std::env::consts::ARCH)));
        assert!(report.contains("Settings summary (safe fields only)"));
        assert!(report.contains("Recent log (last 200 lines of neux.log)"));
        assert!(report.contains("2026-12-22 16:29:00 [INFO] app: hello"));
        assert!(report.contains("crash-20261222-160000.log (42 bytes)"));
    }

    #[test]
    fn redact_paths_in_line_hides_windows_user_segments() {
        let line = "loaded C:\\Users\\Alice\\AppData\\Roaming\\Neux\\settings.json and C:/Users/Bob/Desktop/out.txt";
        let redacted = redact_paths_in_line(line);
        assert!(!redacted.contains("Alice"));
        assert!(!redacted.contains("Bob"));
        assert!(redacted.contains("<user>"));
        assert!(redacted.contains("settings.json"));
        assert!(redacted.contains("out.txt"));
    }

    #[test]
    fn diagnostics_report_redacts_user_paths_in_log_tail() {
        let settings = SettingsState::default();
        let tail = vec![
            "2026-12-22 09:00:00 [INFO] store: Settings loaded from C:\\Users\\Alice\\AppData\\Roaming\\Neux\\settings.json (existing=true)".to_string(),
            "2026-12-22 09:01:00 [INFO] diagnostics: Diagnostics exported to C:\\Users\\Alice\\Desktop\\neux-diagnostics-2026-12-22.txt".to_string(),
        ];
        let report = build_diagnostics_report_with(
            &settings,
            "2026-12-22 09:02:00 +07:00",
            "Windows 11 Pro build 26100 (x86_64)",
            &tail,
            &[],
        );
        assert!(!report.contains("Alice"));
        assert!(report.contains("<user>"));
        assert!(report.contains("neux-diagnostics-2026-12-22.txt"));
    }
}
