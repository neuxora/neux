//! Full backup and restore of Neux user data as a `.zip` archive.
//!
//! Archive layout:
//! - `manifest.json` — `{ format: "neux-backup", version: 1, app_version, created_at }`
//! - `settings.json` — active settings snapshot
//! - `data/<file>` — regular files from `%APPDATA%\Neux\data\`
//!
//! Secrets (`ai.key.bin`, `ai.openai.key.bin`) and `logs/` are never included.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::services::store::{app_data_dir, migrate_settings, SettingsState, SettingsStore};

pub const BACKUP_FORMAT: &str = "neux-backup";
pub const BACKUP_VERSION: u32 = 1;
pub const MAX_BACKUP_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_BACKUP_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_BACKUP_ENTRIES: usize = 512;

const MANIFEST_NAME: &str = "manifest.json";
const SETTINGS_NAME: &str = "settings.json";
const SETTINGS_BAK_NAME: &str = "settings.json.bak";
const DATA_PREFIX: &str = "data/";
const FORBIDDEN_DATA_NAMES: [&str; 3] = ["ai.key.bin", "ai.openai.key.bin", "logs"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupManifest {
    pub format: String,
    pub version: u32,
    pub app_version: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSummary {
    pub data_files: usize,
    pub total_bytes: u64,
}

enum EntryKind {
    Manifest,
    Settings,
    Data(String),
}

/// Create a full backup archive at `dest` from `%APPDATA%\Neux`.
pub fn create_backup_zip(dest: &Path) -> Result<BackupSummary, String> {
    let base = app_data_dir();
    let store = SettingsStore::open_at(base.join(SETTINGS_NAME));
    create_backup_zip_at(dest, &base, &store.get())
}

/// Create a backup archive from `base_dir` (`settings.json` + `data/`) using `settings`.
pub fn create_backup_zip_at(
    dest: &Path,
    base_dir: &Path,
    settings: &SettingsState,
) -> Result<BackupSummary, String> {
    let manifest = BackupManifest {
        format: BACKUP_FORMAT.to_string(),
        version: BACKUP_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("serialize manifest failed: {e}"))?;
    let settings_bytes = serde_json::to_vec_pretty(settings)
        .map_err(|e| format!("serialize settings failed: {e}"))?;

    let data_dir = base_dir.join("data");
    let mut data_files: Vec<(String, Vec<u8>)> = Vec::new();
    if data_dir.is_dir() {
        let entries =
            fs::read_dir(&data_dir).map_err(|e| format!("read data directory failed: {e}"))?;
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("read data directory entry failed: {e}"))?;
            let file_type = entry
                .file_type()
                .map_err(|e| format!("read data entry type failed: {e}"))?;
            if !file_type.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !is_safe_data_file_name(&name) || is_temp_artifact(&name) {
                continue;
            }
            names.push(name);
        }
        names.sort();
        for name in names {
            let path = data_dir.join(&name);
            let meta =
                fs::symlink_metadata(&path).map_err(|e| format!("stat data/{name} failed: {e}"))?;
            if !meta.file_type().is_file() {
                continue;
            }
            let bytes = fs::read(&path).map_err(|e| format!("read data/{name} failed: {e}"))?;
            data_files.push((name, bytes));
        }
    }

    let entry_count = 2 + data_files.len();
    if entry_count > MAX_BACKUP_ENTRIES {
        return Err(format!(
            "backup has too many files ({entry_count}; max {MAX_BACKUP_ENTRIES})"
        ));
    }
    let total_bytes = manifest_bytes.len() as u64
        + settings_bytes.len() as u64
        + data_files.iter().map(|(_, b)| b.len() as u64).sum::<u64>();
    if total_bytes > MAX_BACKUP_TOTAL_BYTES {
        return Err(format!(
            "backup data exceeds the {} MB limit",
            MAX_BACKUP_TOTAL_BYTES / (1024 * 1024)
        ));
    }

    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create backup directory failed: {e}"))?;
        }
    }
    let tmp = temp_sibling(dest);
    let write_result = (|| -> Result<(), String> {
        let file = File::create(&tmp).map_err(|e| format!("create backup file failed: {e}"))?;
        let mut writer = ZipWriter::new(BufWriter::new(file));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer
            .start_file(MANIFEST_NAME, options)
            .map_err(|e| format!("write manifest.json failed: {e}"))?;
        writer
            .write_all(&manifest_bytes)
            .map_err(|e| format!("write manifest.json failed: {e}"))?;
        writer
            .start_file(SETTINGS_NAME, options)
            .map_err(|e| format!("write settings.json failed: {e}"))?;
        writer
            .write_all(&settings_bytes)
            .map_err(|e| format!("write settings.json failed: {e}"))?;
        for (name, bytes) in &data_files {
            let entry_name = format!("{DATA_PREFIX}{name}");
            writer
                .start_file(entry_name, options)
                .map_err(|e| format!("write data/{name} failed: {e}"))?;
            writer
                .write_all(bytes)
                .map_err(|e| format!("write data/{name} failed: {e}"))?;
        }
        let mut inner = writer
            .finish()
            .map_err(|e| format!("finish backup archive failed: {e}"))?;
        inner
            .flush()
            .map_err(|e| format!("flush backup archive failed: {e}"))?;
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = replace_file(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("save backup file failed: {e}"));
    }
    Ok(BackupSummary {
        data_files: data_files.len(),
        total_bytes,
    })
}

/// Restore a backup archive into `store` and the `data/` directory beside its settings file.
pub fn restore_backup_zip(src: &Path, store: &SettingsStore) -> Result<BackupSummary, String> {
    let base_dir = store_base_dir(store);
    restore_backup_zip_at(src, store, &base_dir)
}

/// Restore a backup archive into `store` and `base_dir/data/`.
pub fn restore_backup_zip_at(
    src: &Path,
    store: &SettingsStore,
    base_dir: &Path,
) -> Result<BackupSummary, String> {
    let file = File::open(src).map_err(|e| format!("open backup file failed: {e}"))?;
    let archive_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if archive_len > MAX_BACKUP_ARCHIVE_BYTES {
        return Err(format!(
            "backup archive exceeds the {} MB file limit",
            MAX_BACKUP_ARCHIVE_BYTES / (1024 * 1024)
        ));
    }
    let mut archive = ZipArchive::new(file).map_err(|e| format!("invalid backup archive: {e}"))?;
    if archive.has_duplicate_names() {
        return Err("backup contains duplicate entries".to_string());
    }
    let entry_count = archive.len();
    if entry_count == 0 {
        return Err("backup archive is empty".to_string());
    }
    if entry_count > MAX_BACKUP_ENTRIES {
        return Err(format!(
            "backup has too many entries ({entry_count}; max {MAX_BACKUP_ENTRIES})"
        ));
    }

    let mut manifest_idx: Option<usize> = None;
    let mut settings_idx: Option<usize> = None;
    let mut data_entries: Vec<(usize, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut declared_total: u64 = 0;

    for i in 0..entry_count {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("read backup entry {i} failed: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("backup entry {i} has an invalid name: {e}"))?
            .into_owned();
        if !seen.insert(name.clone()) {
            return Err(format!("backup contains duplicate entry: {name}"));
        }
        if entry.is_symlink() || entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(format!("backup entry is a symlink: {name}"));
        }
        if entry.is_dir() {
            return Err(format!("backup entry is a directory: {name}"));
        }
        if !entry.is_file() {
            return Err(format!("backup entry is not a regular file: {name}"));
        }
        let kind = classify_entry(&name)?;
        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > MAX_BACKUP_TOTAL_BYTES {
            return Err(format!(
                "backup exceeds the {} MB size limit",
                MAX_BACKUP_TOTAL_BYTES / (1024 * 1024)
            ));
        }
        match kind {
            EntryKind::Manifest => manifest_idx = Some(i),
            EntryKind::Settings => settings_idx = Some(i),
            // Ignore leftover atomic-write temp files from backups made by older versions.
            EntryKind::Data(file_name) if is_temp_artifact(&file_name) => {}
            EntryKind::Data(file_name) => data_entries.push((i, file_name)),
        }
    }

    let manifest_idx = manifest_idx.ok_or_else(|| "backup is missing manifest.json".to_string())?;
    let settings_idx = settings_idx.ok_or_else(|| "backup is missing settings.json".to_string())?;

    let mut remaining = MAX_BACKUP_TOTAL_BYTES;
    let manifest_bytes = read_entry_bounded(&mut archive, manifest_idx, &mut remaining)?;
    parse_manifest(&manifest_bytes)?;

    let settings_bytes = read_entry_bounded(&mut archive, settings_idx, &mut remaining)?;
    let settings_text = std::str::from_utf8(&settings_bytes)
        .map_err(|_| "settings.json in backup is not valid UTF-8".to_string())?;
    let settings_val: Value = serde_json::from_str(settings_text)
        .map_err(|e| format!("settings.json in backup is not valid JSON: {e}"))?;
    if !settings_val.is_object() {
        return Err("settings.json in backup must be a JSON object".to_string());
    }
    let next_settings = migrate_settings(settings_val);

    let mut data_payloads: Vec<(String, Vec<u8>)> = Vec::with_capacity(data_entries.len());
    for (idx, file_name) in data_entries {
        let bytes = read_entry_bounded(&mut archive, idx, &mut remaining)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| format!("data/{file_name} is not valid UTF-8"))?;
        serde_json::from_str::<Value>(text)
            .map_err(|e| format!("data/{file_name} is not valid JSON: {e}"))?;
        data_payloads.push((file_name, bytes));
    }

    let settings_path = base_dir.join(SETTINGS_NAME);
    if settings_path.is_file() {
        let bak_path = base_dir.join(SETTINGS_BAK_NAME);
        fs::copy(&settings_path, &bak_path)
            .map_err(|e| format!("backup current settings.json failed: {e}"))?;
    }

    let data_dir = base_dir.join("data");
    if !data_payloads.is_empty() {
        fs::create_dir_all(&data_dir).map_err(|e| format!("create data directory failed: {e}"))?;
    }
    let mut total_bytes = manifest_bytes.len() as u64 + settings_bytes.len() as u64;
    for (file_name, bytes) in &data_payloads {
        let dest = data_dir.join(file_name);
        write_bytes_atomic(&dest, bytes)
            .map_err(|e| format!("write data/{file_name} failed: {e}"))?;
        total_bytes += bytes.len() as u64;
    }

    store.replace_state(next_settings)?;

    Ok(BackupSummary {
        data_files: data_payloads.len(),
        total_bytes,
    })
}

fn store_base_dir(store: &SettingsStore) -> PathBuf {
    match store.path().parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn parse_manifest(bytes: &[u8]) -> Result<BackupManifest, String> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| "manifest.json is not valid UTF-8".to_string())?;
    let val: Value =
        serde_json::from_str(text).map_err(|e| format!("manifest.json is not valid JSON: {e}"))?;
    let obj = val
        .as_object()
        .ok_or_else(|| "manifest.json must be a JSON object".to_string())?;
    let format = obj
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| "manifest.json is missing a string `format` field".to_string())?;
    if format != BACKUP_FORMAT {
        return Err(format!(
            "unsupported backup format `{format}` (expected `{BACKUP_FORMAT}`)"
        ));
    }
    let version = obj
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| "manifest.json is missing an integer `version` field".to_string())?;
    if version != BACKUP_VERSION as u64 {
        return Err(format!(
            "unsupported backup version {version} (supported: {BACKUP_VERSION})"
        ));
    }
    Ok(BackupManifest {
        format: format.to_string(),
        version: version as u32,
        app_version: obj
            .get("app_version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        created_at: obj
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    })
}

fn classify_entry(name: &str) -> Result<EntryKind, String> {
    if name.is_empty() {
        return Err("backup contains an entry with an empty name".to_string());
    }
    if name.contains('\0') {
        return Err(format!("backup entry contains a NUL byte: {name:?}"));
    }
    if name.contains('\\') {
        return Err(format!("backup entry uses a backslash path: {name}"));
    }
    if name.starts_with('/') || name.as_bytes().get(1) == Some(&b':') {
        return Err(format!("backup entry has an absolute path: {name}"));
    }
    let parts: Vec<&str> = name.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err(format!(
            "backup entry contains an unsafe path component: {name}"
        ));
    }
    if parts.len() == 1 {
        return match parts[0] {
            MANIFEST_NAME => Ok(EntryKind::Manifest),
            SETTINGS_NAME => Ok(EntryKind::Settings),
            _ => Err(format!("backup entry is not allowed: {name}")),
        };
    }
    if parts.len() == 2 && parts[0] == "data" {
        let file_name = parts[1];
        if !is_safe_data_file_name(file_name) {
            return Err(format!("backup entry is not allowed: {name}"));
        }
        return Ok(EntryKind::Data(file_name.to_string()));
    }
    Err(format!("backup entry is not allowed: {name}"))
}

fn is_forbidden_data_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    FORBIDDEN_DATA_NAMES
        .iter()
        .any(|forbidden| lower == *forbidden)
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches([' ', '.']);
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
}

fn is_temp_artifact(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".tmp")
}

fn is_safe_data_file_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 200 {
        return false;
    }
    if name == "." || name == ".." {
        return false;
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return false;
    }
    !is_forbidden_data_name(name) && !is_windows_reserved_name(name)
}

fn read_entry_bounded(
    archive: &mut ZipArchive<File>,
    index: usize,
    remaining: &mut u64,
) -> Result<Vec<u8>, String> {
    let entry = archive
        .by_index(index)
        .map_err(|e| format!("read backup entry {index} failed: {e}"))?;
    let limit = (*remaining).min(MAX_BACKUP_TOTAL_BYTES);
    let mut buf = Vec::new();
    let mut limited = entry.take(limit.saturating_add(1));
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("read backup entry {index} failed: {e}"))?;
    if buf.len() as u64 > limit {
        return Err(format!(
            "backup exceeds the {} MB size limit",
            MAX_BACKUP_TOTAL_BYTES / (1024 * 1024)
        ));
    }
    *remaining = remaining.saturating_sub(buf.len() as u64);
    Ok(buf)
}

fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

fn replace_file(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    match fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            if dest.exists() {
                fs::remove_file(dest)?;
                fs::rename(tmp, dest)
            } else {
                Err(rename_err)
            }
        }
    }
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
        }
    }
    let tmp = temp_sibling(path);
    if let Err(e) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write tmp failed: {e}"));
    }
    if let Err(rename_err) = fs::rename(&tmp, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("rename failed after remove: {e} (orig: {rename_err})")
            })?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(format!("rename failed: {rename_err}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};
    use zip::System;

    static NEXT_ID: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "neux_backup_test_{}_{}_{}",
            label,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    fn manifest_bytes(format: &str, version: u32) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "format": format,
            "version": version,
            "app_version": "1.2.5",
            "created_at": "2026-12-22T10:00:00Z"
        }))
        .unwrap()
    }

    fn valid_settings_bytes() -> Vec<u8> {
        serde_json::to_vec(&json!({
            "schemaVersion": 2,
            "general": { "minimal": false, "profileName": "Restored" }
        }))
        .unwrap()
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    fn zip_names(path: &Path) -> Vec<String> {
        let file = File::open(path).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
            .collect()
    }

    fn read_zip_entry(path: &Path, name: &str) -> Vec<u8> {
        let file = File::open(path).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        let mut entry = archive.by_name(name).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn roundtrip_backup_restores_settings_and_data() {
        let src_base = temp_dir("roundtrip_src");
        let dst_base = temp_dir("roundtrip_dst");
        let zip_path = src_base.join("neux-backup.zip");

        let src_store = SettingsStore::open_at(src_base.join("settings.json"));
        src_store
            .update_patch(json!({
                "general": { "minimal": false, "profileName": "Vaii" },
                "appearance": { "glassTint": 42 }
            }))
            .unwrap();
        let src_state = src_store.get();

        let src_data = src_base.join("data");
        fs::create_dir_all(&src_data).unwrap();
        let notes = br#"[{"id":1,"text":"hello"}]"#;
        let todo = br#"{"items":[{"id":"a","done":false}]}"#;
        let water = br#"{"count":3}"#;
        fs::write(src_data.join("notes.json"), notes).unwrap();
        fs::write(src_data.join("todo.json"), todo).unwrap();
        fs::write(src_data.join("water.json"), water).unwrap();

        let summary = create_backup_zip_at(&zip_path, &src_base, &src_state).unwrap();
        assert_eq!(summary.data_files, 3);

        let names = zip_names(&zip_path);
        assert!(names.contains(&"manifest.json".to_string()));
        assert!(names.contains(&"settings.json".to_string()));
        assert!(names.contains(&"data/notes.json".to_string()));
        assert!(names.contains(&"data/todo.json".to_string()));
        assert!(names.contains(&"data/water.json".to_string()));

        let manifest: BackupManifest =
            serde_json::from_slice(&read_zip_entry(&zip_path, "manifest.json")).unwrap();
        assert_eq!(manifest.format, BACKUP_FORMAT);
        assert_eq!(manifest.version, BACKUP_VERSION);
        assert_eq!(manifest.app_version, env!("CARGO_PKG_VERSION"));
        assert!(!manifest.created_at.is_empty());

        let archived_settings: Value =
            serde_json::from_slice(&read_zip_entry(&zip_path, "settings.json")).unwrap();
        assert_eq!(archived_settings["general"]["profileName"], "Vaii");
        assert_eq!(archived_settings["appearance"]["glassTint"], 42);

        let dst_store = SettingsStore::open_at(dst_base.join("settings.json"));
        dst_store
            .update_patch(json!({ "general": { "profileName": "Before Restore" } }))
            .unwrap();
        let dst_data = dst_base.join("data");
        fs::create_dir_all(&dst_data).unwrap();
        fs::write(dst_data.join("keep.json"), br#"{"keep":true}"#).unwrap();

        let restored = restore_backup_zip(&zip_path, &dst_store).unwrap();
        assert_eq!(restored.data_files, 3);
        assert_eq!(dst_store.get(), src_state);
        assert_eq!(fs::read(dst_data.join("notes.json")).unwrap(), notes);
        assert_eq!(fs::read(dst_data.join("todo.json")).unwrap(), todo);
        assert_eq!(fs::read(dst_data.join("water.json")).unwrap(), water);
        assert_eq!(
            fs::read(dst_data.join("keep.json")).unwrap(),
            br#"{"keep":true}"#
        );

        let bak: Value =
            serde_json::from_slice(&fs::read(dst_base.join("settings.json.bak")).unwrap()).unwrap();
        assert_eq!(bak["general"]["profileName"], "Before Restore");

        cleanup(&src_base);
        cleanup(&dst_base);
    }

    #[test]
    fn backup_skips_leftover_tmp_files_and_restores() {
        let src_base = temp_dir("tmp_create");
        let dst_base = temp_dir("tmp_create_restore");
        let zip_path = src_base.join("backup.zip");
        let src_store = SettingsStore::open_at(src_base.join("settings.json"));
        let src_data = src_base.join("data");
        fs::create_dir_all(&src_data).unwrap();
        let notes = br#"[{"id":1,"text":"hello"}]"#;
        fs::write(src_data.join("notes.json"), notes).unwrap();
        fs::write(src_data.join("notes.json.tmp"), b"{partial").unwrap();

        let summary = create_backup_zip_at(&zip_path, &src_base, &src_store.get()).unwrap();
        assert_eq!(summary.data_files, 1);
        let names = zip_names(&zip_path);
        assert!(names.contains(&"data/notes.json".to_string()));
        assert!(
            !names.iter().any(|n| n.ends_with(".tmp")),
            "temp artifacts must be excluded: {names:?}"
        );

        let dst_store = SettingsStore::open_at(dst_base.join("settings.json"));
        let restored = restore_backup_zip(&zip_path, &dst_store).unwrap();
        assert_eq!(restored.data_files, 1);
        assert_eq!(
            fs::read(dst_base.join("data").join("notes.json")).unwrap(),
            notes
        );
        assert!(!dst_base.join("data").join("notes.json.tmp").exists());

        cleanup(&src_base);
        cleanup(&dst_base);
    }

    #[test]
    fn restore_ignores_tmp_entries_in_archive() {
        let base = temp_dir("restore_tmp");
        let zip_path = base.join("backup.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let manifest = manifest_bytes(BACKUP_FORMAT, BACKUP_VERSION);
        let settings = valid_settings_bytes();
        write_zip(
            &zip_path,
            &[
                ("manifest.json", &manifest),
                ("settings.json", &settings),
                ("data/notes.json", br#"{"notes":[]}"#),
                ("data/foo.json.tmp", b"{not valid json"),
            ],
        );

        let summary = restore_backup_zip(&zip_path, &store).unwrap();
        assert_eq!(summary.data_files, 1);
        let data = base.join("data");
        assert_eq!(
            fs::read(data.join("notes.json")).unwrap(),
            br#"{"notes":[]}"#
        );
        assert!(!data.join("foo.json.tmp").exists());

        cleanup(&base);
    }

    #[test]
    fn backup_never_includes_secrets_or_logs() {
        let base = temp_dir("secrets");
        let zip_path = base.join("backup.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let data = base.join("data");
        fs::create_dir_all(data.join("logs")).unwrap();
        fs::create_dir_all(base.join("logs")).unwrap();
        fs::write(data.join("notes.json"), br#"[]"#).unwrap();
        fs::write(data.join("ai.key.bin"), b"secret").unwrap();
        fs::write(data.join("ai.openai.key.bin"), b"secret").unwrap();
        fs::write(data.join("logs").join("neux.log"), b"log").unwrap();
        fs::write(base.join("ai.key.bin"), b"secret").unwrap();
        fs::write(base.join("ai.openai.key.bin"), b"secret").unwrap();
        fs::write(base.join("logs").join("neux.log"), b"log").unwrap();
        assert!(!is_safe_data_file_name("logs"));
        assert!(!is_safe_data_file_name("AI.KEY.BIN"));
        assert!(!is_safe_data_file_name("ai.openai.key.bin"));

        create_backup_zip_at(&zip_path, &base, &store.get()).unwrap();
        let names = zip_names(&zip_path);
        assert_eq!(
            names,
            vec![
                "manifest.json".to_string(),
                "settings.json".to_string(),
                "data/notes.json".to_string()
            ]
        );
        for name in &names {
            assert!(!name.contains("ai.key.bin"), "{name}");
            assert!(!name.contains("ai.openai.key.bin"), "{name}");
            assert!(!name.contains("logs"), "{name}");
        }
        cleanup(&base);
    }

    #[test]
    fn backup_skips_non_regular_entries_in_data_dir() {
        let base = temp_dir("nonregular");
        let zip_path = base.join("backup.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let data = base.join("data");
        fs::create_dir_all(data.join("nested")).unwrap();
        fs::write(data.join("notes.json"), br#"[]"#).unwrap();
        fs::write(data.join("nested").join("inner.json"), br#"[]"#).unwrap();

        create_backup_zip_at(&zip_path, &base, &store.get()).unwrap();
        let names = zip_names(&zip_path);
        assert!(names.contains(&"data/notes.json".to_string()));
        assert!(!names.iter().any(|n| n.contains("nested")));
        cleanup(&base);
    }

    #[test]
    fn restore_rejects_zip_slip_and_disallowed_paths() {
        let cases: [(&str, &str); 8] = [
            ("../evil.json", "unsafe path component"),
            ("/abs.json", "absolute path"),
            ("data/../../evil.json", "unsafe path component"),
            ("data\\..\\evil.json", "backslash"),
            ("C:/evil.json", "absolute path"),
            ("data/nested/evil.json", "not allowed"),
            ("other.txt", "not allowed"),
            ("data/ai.key.bin", "not allowed"),
        ];
        let manifest = manifest_bytes(BACKUP_FORMAT, BACKUP_VERSION);
        let settings = valid_settings_bytes();
        for (evil_name, expected) in cases {
            let base = temp_dir("zipslip");
            let zip_path = base.join("evil.zip");
            let store = SettingsStore::open_at(base.join("settings.json"));
            let before = store.get();
            write_zip(
                &zip_path,
                &[
                    ("manifest.json", &manifest),
                    ("settings.json", &settings),
                    (evil_name, br#"{"evil":true}"#),
                ],
            );
            let err = restore_backup_zip(&zip_path, &store).unwrap_err();
            assert!(
                err.contains(expected),
                "case {evil_name}: expected `{expected}` in `{err}`"
            );
            assert_eq!(store.get(), before);
            assert!(!base.join("evil.json").exists());
            assert!(!base.parent().unwrap().join("evil.json").exists());
            cleanup(&base);
        }
    }

    #[test]
    fn restore_rejects_symlink_entry() {
        let base = temp_dir("symlink");
        let zip_path = base.join("symlink.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let manifest = manifest_bytes(BACKUP_FORMAT, BACKUP_VERSION);
        let settings = valid_settings_bytes();
        let file = File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("manifest.json", options).unwrap();
        writer.write_all(&manifest).unwrap();
        writer.start_file("settings.json", options).unwrap();
        writer.write_all(&settings).unwrap();
        let link_options = SimpleFileOptions::default()
            .system(System::Unix)
            .external_attributes(0o120777u32 << 16);
        writer.start_file("data/link.json", link_options).unwrap();
        writer.write_all(b"target").unwrap();
        writer.finish().unwrap();

        let err = restore_backup_zip(&zip_path, &store).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        assert!(!base.join("data").join("link.json").exists());
        cleanup(&base);
    }

    #[test]
    fn restore_rejects_missing_or_invalid_manifest() {
        let settings = valid_settings_bytes();
        let cases: Vec<(Vec<(&str, Vec<u8>)>, &str)> = vec![
            (
                vec![("settings.json", settings.clone())],
                "missing manifest.json",
            ),
            (
                vec![
                    ("manifest.json", b"not json".to_vec()),
                    ("settings.json", settings.clone()),
                ],
                "manifest.json is not valid JSON",
            ),
            (
                vec![
                    ("manifest.json", manifest_bytes("other-backup", 1)),
                    ("settings.json", settings.clone()),
                ],
                "unsupported backup format",
            ),
            (
                vec![
                    ("manifest.json", manifest_bytes(BACKUP_FORMAT, 2)),
                    ("settings.json", settings.clone()),
                ],
                "unsupported backup version",
            ),
            (
                vec![
                    ("manifest.json", br#"{"version":1}"#.to_vec()),
                    ("settings.json", settings.clone()),
                ],
                "format",
            ),
            (
                vec![
                    ("manifest.json", br#"{"format":"neux-backup"}"#.to_vec()),
                    ("settings.json", settings.clone()),
                ],
                "version",
            ),
        ];
        for (entries, expected) in cases {
            let base = temp_dir("manifest");
            let zip_path = base.join("bad.zip");
            let store = SettingsStore::open_at(base.join("settings.json"));
            let before = store.get();
            let refs: Vec<(&str, &[u8])> = entries
                .iter()
                .map(|(name, bytes)| (*name, bytes.as_slice()))
                .collect();
            write_zip(&zip_path, &refs);
            let err = restore_backup_zip(&zip_path, &store).unwrap_err();
            assert!(err.contains(expected), "expected `{expected}` in `{err}`");
            assert_eq!(store.get(), before);
            cleanup(&base);
        }
    }

    #[test]
    fn restore_rejects_invalid_settings_and_data_without_writing() {
        let manifest = manifest_bytes(BACKUP_FORMAT, BACKUP_VERSION);

        let base = temp_dir("bad_settings");
        let zip_path = base.join("bad.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let before = store.get();
        write_zip(
            &zip_path,
            &[
                ("manifest.json", &manifest),
                ("settings.json", b"{not json"),
                ("data/notes.json", br#"[]"#),
            ],
        );
        let err = restore_backup_zip(&zip_path, &store).unwrap_err();
        assert!(
            err.contains("settings.json in backup is not valid JSON"),
            "{err}"
        );
        assert_eq!(store.get(), before);
        assert!(!base.join("data").join("notes.json").exists());
        cleanup(&base);

        let base = temp_dir("bad_settings_root");
        let zip_path = base.join("bad.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        write_zip(
            &zip_path,
            &[("manifest.json", &manifest), ("settings.json", b"[1,2,3]")],
        );
        let err = restore_backup_zip(&zip_path, &store).unwrap_err();
        assert!(err.contains("must be a JSON object"), "{err}");
        cleanup(&base);

        let base = temp_dir("bad_data");
        let zip_path = base.join("bad.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let before = store.get();
        let settings = valid_settings_bytes();
        write_zip(
            &zip_path,
            &[
                ("manifest.json", &manifest),
                ("settings.json", &settings),
                ("data/todo.json", br#"{"ok":true}"#),
                ("data/notes.json", b"{broken"),
            ],
        );
        let err = restore_backup_zip(&zip_path, &store).unwrap_err();
        assert!(err.contains("data/notes.json is not valid JSON"), "{err}");
        assert_eq!(store.get(), before);
        assert!(!base.join("data").join("todo.json").exists());
        assert!(!base.join("data").join("notes.json").exists());
        cleanup(&base);
    }

    #[test]
    fn restore_rejects_too_many_entries_and_oversized_archive() {
        let manifest = manifest_bytes(BACKUP_FORMAT, BACKUP_VERSION);
        let settings = valid_settings_bytes();

        let base = temp_dir("too_many");
        let zip_path = base.join("many.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let file = File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("manifest.json", options).unwrap();
        writer.write_all(&manifest).unwrap();
        writer.start_file("settings.json", options).unwrap();
        writer.write_all(&settings).unwrap();
        for i in 0..MAX_BACKUP_ENTRIES {
            writer
                .start_file(format!("data/f{i}.json"), options)
                .unwrap();
            writer.write_all(b"{}").unwrap();
        }
        writer.finish().unwrap();
        let err = restore_backup_zip(&zip_path, &store).unwrap_err();
        assert!(err.contains("too many entries"), "{err}");
        cleanup(&base);

        let base = temp_dir("oversized");
        let zip_path = base.join("big.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let big = vec![b'0'; (MAX_BACKUP_TOTAL_BYTES + 1) as usize];
        write_zip(
            &zip_path,
            &[
                ("manifest.json", &manifest),
                ("settings.json", &settings),
                ("data/big.json", &big),
            ],
        );
        let err = restore_backup_zip(&zip_path, &store).unwrap_err();
        assert!(err.contains("size limit"), "{err}");
        cleanup(&base);
    }

    #[test]
    fn restore_migrates_legacy_settings_schema() {
        let base = temp_dir("legacy");
        let zip_path = base.join("legacy.zip");
        let store = SettingsStore::open_at(base.join("settings.json"));
        let manifest = manifest_bytes(BACKUP_FORMAT, BACKUP_VERSION);
        let legacy = serde_json::to_vec(&json!({
            "schemaVersion": 0,
            "general": { "minimal": true, "size": "115" },
            "appearance": { "glassTint": 180 },
            "pages": { "order": ["prayer", "music"] }
        }))
        .unwrap();
        write_zip(
            &zip_path,
            &[("manifest.json", &manifest), ("settings.json", &legacy)],
        );
        let summary = restore_backup_zip(&zip_path, &store).unwrap();
        assert_eq!(summary.data_files, 0);
        let state = store.get();
        assert_eq!(state.schema_version, crate::services::store::CURRENT_SCHEMA_VERSION);
        assert_eq!(state.general.size, "115");
        assert_eq!(state.appearance.glass_tint, 100);
        assert_eq!(state.pages.order[0], "prayer");
        assert_eq!(state.pages.order[1], "music");
        assert_eq!(
            SettingsStore::open_at(base.join("settings.json")).get(),
            state
        );
        cleanup(&base);
    }
}
