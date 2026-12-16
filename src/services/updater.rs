//! GitHub Releases Auto-Updater for Neux (`neuxora/neux`).
//!
//! Checks `https://api.github.com/repos/neuxora/neux/releases/latest`, compares semantic versions,
//! selects the right Windows asset (Inno Setup installer vs portable `neux.exe`), validates the
//! downloaded PE binary before execution, and launches a hidden detached helper to apply the
//! update and relaunch Neux.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Deserialize;

/// GitHub Releases API endpoint for the latest Neux release.
pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/neuxora/neux/releases/latest";

const CHECK_TIMEOUT_SECS: u64 = 10;
const DOWNLOAD_TIMEOUT_SECS: u64 = 120;
const MIN_BINARY_BYTES: usize = 64 * 1024;
const PE_MAGIC: [u8; 2] = *b"MZ";

/// Parsed metadata for a published GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Normalized semantic version without leading `v` (e.g. `"1.0.2"`).
    pub version: String,
    /// Original GitHub tag name (e.g. `"v1.0.2"`).
    pub tag_name: String,
    /// Release web page URL.
    pub html_url: String,
    /// Direct download URL for the Inno Setup installer (`Neux-Setup-*.exe`), if attached.
    pub installer_url: Option<String>,
    /// Direct download URL for the portable binary (`neux.exe`), if attached.
    pub portable_url: Option<String>,
}

/// Result of checking GitHub Releases against the running Neux version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate { current: String },
    Available(ReleaseInfo),
}

#[derive(Debug, Deserialize)]
struct GitHubReleasePayload {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAssetPayload>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetPayload {
    name: String,
    browser_download_url: String,
}

static CACHED_UPDATE: OnceLock<Mutex<Option<ReleaseInfo>>> = OnceLock::new();

fn cache_slot() -> &'static Mutex<Option<ReleaseInfo>> {
    CACHED_UPDATE.get_or_init(|| Mutex::new(None))
}

/// Store or clear the latest discovered update so startup checks and Settings -> About stay in sync.
pub fn cache_available_release(info: Option<ReleaseInfo>) {
    if let Ok(mut guard) = cache_slot().lock() {
        *guard = info;
    }
}

/// Return the cached available release, if a newer version was already discovered.
pub fn cached_available_release() -> Option<ReleaseInfo> {
    cache_slot().lock().ok().and_then(|g| g.clone())
}

/// Current compiled Neux version from `Cargo.toml`.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Parse a semantic version string (`major.minor.patch`), tolerating a leading `v`/`V` and
/// stripping any `-prerelease` or `+build` suffix.
pub fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let trimmed = s.trim();
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let no_build = no_v.split('+').next()?;
    let core = no_build.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Return `true` when `latest` is strictly newer than `current` by semantic version comparison.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Detect whether `exe_path` is running from an Inno Setup installation rather than portable mode.
pub fn is_installed_mode(exe_path: &Path) -> bool {
    if let Some(dir) = exe_path.parent() {
        if dir.join("unins000.exe").exists() {
            return true;
        }
    }
    let normalized = exe_path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    normalized.contains("\\programs\\neux")
}

/// Select the best download asset URL for the current installation mode.
/// Returns `(url, is_installer)` preferring the Inno Setup installer when installed and the
/// portable `neux.exe` when portable, with fallback to whichever asset is available.
pub fn select_asset_url(info: &ReleaseInfo, installed: bool) -> Option<(&str, bool)> {
    if installed {
        info.installer_url
            .as_deref()
            .map(|u| (u, true))
            .or_else(|| info.portable_url.as_deref().map(|u| (u, false)))
    } else {
        info.portable_url
            .as_deref()
            .map(|u| (u, false))
            .or_else(|| info.installer_url.as_deref().map(|u| (u, true)))
    }
}

/// Parse a GitHub Releases API `/releases/latest` JSON body into [`ReleaseInfo`].
pub fn parse_github_release_json(body: &str) -> Result<ReleaseInfo, String> {
    let payload: GitHubReleasePayload =
        serde_json::from_str(body).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    let tag_name = payload.tag_name.trim().to_string();
    if tag_name.is_empty() || parse_semver(&tag_name).is_none() {
        return Err(format!("Unsupported release tag: {tag_name:?}"));
    }
    let version = tag_name
        .strip_prefix('v')
        .or_else(|| tag_name.strip_prefix('V'))
        .unwrap_or(&tag_name)
        .to_string();

    let mut installer_url: Option<String> = None;
    let mut portable_url: Option<String> = None;

    for asset in payload.assets {
        let lower = asset.name.trim().to_ascii_lowercase();
        let url = asset.browser_download_url.trim();
        if url.is_empty() {
            continue;
        }
        if lower.starts_with("neux-setup-") && lower.ends_with(".exe") {
            installer_url = Some(url.to_string());
        } else if lower == "neux.exe" {
            portable_url = Some(url.to_string());
        }
    }

    Ok(ReleaseInfo {
        version,
        tag_name,
        html_url: payload.html_url,
        installer_url,
        portable_url,
    })
}

/// Verify that downloaded update bytes look like a genuine Windows PE executable rather than a
/// truncated file or an HTML error page.
pub fn validate_pe_payload(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < MIN_BINARY_BYTES {
        return Err(format!(
            "Downloaded file is too small ({} bytes; expected at least {} bytes)",
            bytes.len(),
            MIN_BINARY_BYTES
        ));
    }
    if !bytes.starts_with(&PE_MAGIC) {
        return Err("Downloaded file is not a valid Windows executable (missing MZ header)".into());
    }
    Ok(())
}

fn sanitize_version_for_filename(version: &str) -> String {
    let cleaned: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cleaned.is_empty() {
        "latest".to_string()
    } else {
        cleaned
    }
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(format!("Neux/{}", current_version()))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

/// Async check against GitHub Releases API (`neuxora/neux`).
pub async fn check_latest_release_async() -> Result<UpdateStatus, String> {
    let client = build_http_client(CHECK_TIMEOUT_SECS)?;
    let resp = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", resp.status().as_u16()));
    }

    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read response: {e}"))?;
    let info = parse_github_release_json(&body)?;
    let current = current_version().to_string();

    if is_newer(&info.version, &current) {
        cache_available_release(Some(info.clone()));
        Ok(UpdateStatus::Available(info))
    } else {
        cache_available_release(None);
        Ok(UpdateStatus::UpToDate { current })
    }
}

/// Blocking wrapper for [`check_latest_release_async`] suitable for calling on a background thread.
pub fn check_latest_release() -> Result<UpdateStatus, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Runtime init failed: {e}"))?;
    rt.block_on(check_latest_release_async())
}

/// Download the selected release asset to `%TEMP%\neux-update-<version>.exe`, validate its HTTP
/// status, size, and PE magic bytes, and spawn a hidden detached updater helper.
pub async fn download_and_apply_update_async(info: &ReleaseInfo) -> Result<(), String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Cannot resolve current executable: {e}"))?;
    let installed = is_installed_mode(&current_exe);
    let (url, is_installer) = select_asset_url(info, installed)
        .ok_or_else(|| "Release contains no downloadable Windows executable asset".to_string())?;

    let client = build_http_client(DOWNLOAD_TIMEOUT_SECS)?;
    let resp = client
        .get(url)
        .header("Accept", "application/octet-stream")
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;

    if resp.status() != reqwest::StatusCode::OK {
        return Err(format!("Download returned HTTP {}", resp.status().as_u16()));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read download stream: {e}"))?;
    validate_pe_payload(&bytes)?;

    let safe_ver = sanitize_version_for_filename(&info.version);
    let temp_path: PathBuf = std::env::temp_dir().join(format!("neux-update-{safe_ver}.exe"));
    std::fs::write(&temp_path, &bytes)
        .map_err(|e| format!("Failed to write update file: {e}"))?;

    spawn_apply_helper(&temp_path, &current_exe, is_installer)
}

/// Blocking wrapper for [`download_and_apply_update_async`] suitable for calling on a background thread.
pub fn download_and_apply_update(info: &ReleaseInfo) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Runtime init failed: {e}"))?;
    rt.block_on(download_and_apply_update_async(info))
}

#[cfg(windows)]
fn ps_quote(path: &Path) -> String {
    let raw = path.to_string_lossy();
    format!("'{}'", raw.replace('\'', "''"))
}

#[cfg(windows)]
fn spawn_apply_helper(
    downloaded_exe: &Path,
    current_exe: &Path,
    is_installer: bool,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let dl = ps_quote(downloaded_exe);
    let pid = std::process::id();
    let script = if is_installer {
        let relaunch_exe = current_exe
            .parent()
            .map(|d| d.join("neux.exe"))
            .unwrap_or_else(|| current_exe.to_path_buf());
        let relaunch = ps_quote(&relaunch_exe);
        format!(
            "$pidToWait = {pid}; \
             for ($i = 0; $i -lt 40; $i++) {{ if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}; Start-Sleep -Milliseconds 250 }}; \
             $p = Start-Process -FilePath {dl} -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CLOSEAPPLICATIONS' -Wait -PassThru; \
             if ($p.ExitCode -eq 0 -and (Test-Path -LiteralPath {relaunch})) {{ Remove-Item -LiteralPath {dl} -Force -ErrorAction SilentlyContinue; Start-Process -FilePath {relaunch} }}"
        )
    } else {
        let target = ps_quote(current_exe);
        format!(
            "$pidToWait = {pid}; \
             for ($i = 0; $i -lt 60; $i++) {{ if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}; Start-Sleep -Milliseconds 250 }}; \
             for ($j = 0; $j -lt 10; $j++) {{ try {{ Move-Item -LiteralPath {dl} -Destination {target} -Force; break }} catch {{ Start-Sleep -Milliseconds 300 }} }}; \
             if (Test-Path -LiteralPath {target}) {{ Start-Process -FilePath {target} }}"
        )
    };

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map_err(|e| format!("Failed to launch update helper: {e}"))?;

    Ok(())
}

#[cfg(not(windows))]
fn spawn_apply_helper(
    _downloaded_exe: &Path,
    _current_exe: &Path,
    _is_installer: bool,
) -> Result<(), String> {
    Err("Auto-update apply is only supported on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_semver_handles_prefixes_and_suffixes() {
        assert_eq!(parse_semver("1.0.1"), Some((1, 0, 1)));
        assert_eq!(parse_semver("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("V2.10.0"), Some((2, 10, 0)));
        assert_eq!(parse_semver("v1.0.2-beta.1"), Some((1, 0, 2)));
        assert_eq!(parse_semver("1.0.2+build.42"), Some((1, 0, 2)));
        assert_eq!(parse_semver("v1.0.2-rc.1+sha.abc"), Some((1, 0, 2)));
        assert_eq!(parse_semver("  v3.4.5  "), Some((3, 4, 5)));
        assert_eq!(parse_semver("1.0"), None);
        assert_eq!(parse_semver("1.0.0.1"), None);
        assert_eq!(parse_semver("not-a-version"), None);
        assert_eq!(parse_semver(""), None);
    }

    #[test]
    fn is_newer_compares_semver_accurately() {
        assert!(is_newer("v1.0.2", "1.0.1"));
        assert!(is_newer("1.1.0", "1.0.9"));
        assert!(is_newer("2.0.0", "1.9.9"));
        assert!(!is_newer("v1.0.1", "1.0.1"));
        assert!(!is_newer("1.0.0", "1.0.1"));
        assert!(!is_newer("invalid", "1.0.1"));
        assert!(!is_newer("1.0.2", "invalid"));
    }

    #[test]
    fn select_asset_url_respects_install_mode_with_fallback() {
        let both = ReleaseInfo {
            version: "1.0.2".into(),
            tag_name: "v1.0.2".into(),
            html_url: "https://github.com/neuxora/neux/releases/tag/v1.0.2".into(),
            installer_url: Some("https://example.com/Neux-Setup-1.0.2.exe".into()),
            portable_url: Some("https://example.com/neux.exe".into()),
        };
        assert_eq!(
            select_asset_url(&both, true),
            Some(("https://example.com/Neux-Setup-1.0.2.exe", true))
        );
        assert_eq!(
            select_asset_url(&both, false),
            Some(("https://example.com/neux.exe", false))
        );

        let portable_only = ReleaseInfo {
            installer_url: None,
            ..both.clone()
        };
        assert_eq!(
            select_asset_url(&portable_only, true),
            Some(("https://example.com/neux.exe", false))
        );

        let installer_only = ReleaseInfo {
            portable_url: None,
            ..both.clone()
        };
        assert_eq!(
            select_asset_url(&installer_only, false),
            Some(("https://example.com/Neux-Setup-1.0.2.exe", true))
        );

        let empty = ReleaseInfo {
            installer_url: None,
            portable_url: None,
            ..both
        };
        assert_eq!(select_asset_url(&empty, true), None);
        assert_eq!(select_asset_url(&empty, false), None);
    }

    #[test]
    fn is_installed_mode_detects_programs_neux_path() {
        assert!(is_installed_mode(Path::new(
            r"C:\Users\Vaii\AppData\Local\Programs\Neux\neux.exe"
        )));
        assert!(!is_installed_mode(Path::new(r"D:\Portable\Neux\neux.exe")));
    }

    #[test]
    fn validate_pe_payload_rejects_small_or_non_pe_files() {
        let mut valid = vec![0u8; MIN_BINARY_BYTES + 128];
        valid[0] = b'M';
        valid[1] = b'Z';
        assert!(validate_pe_payload(&valid).is_ok());

        let html = b"<!DOCTYPE html><html>404 Not Found</html>";
        assert!(validate_pe_payload(html).is_err());

        let mut large_html = vec![b' '; MIN_BINARY_BYTES + 128];
        large_html[..6].copy_from_slice(b"<html>");
        assert!(validate_pe_payload(&large_html).is_err());

        let small_mz = b"MZ\x90\x00";
        assert!(validate_pe_payload(small_mz).is_err());
    }

    #[test]
    fn parse_github_release_json_extracts_installer_and_portable_assets() {
        let payload = r#"{
            "tag_name": "v1.0.2",
            "html_url": "https://github.com/neuxora/neux/releases/tag/v1.0.2",
            "assets": [
                {
                    "name": "Neux-Setup-1.0.2.exe",
                    "browser_download_url": "https://github.com/neuxora/neux/releases/download/v1.0.2/Neux-Setup-1.0.2.exe"
                },
                {
                    "name": "neux.exe",
                    "browser_download_url": "https://github.com/neuxora/neux/releases/download/v1.0.2/neux.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/neuxora/neux/releases/download/v1.0.2/SHA256SUMS.txt"
                }
            ]
        }"#;

        let info = parse_github_release_json(payload).expect("valid GitHub release JSON");
        assert_eq!(info.version, "1.0.2");
        assert_eq!(info.tag_name, "v1.0.2");
        assert_eq!(
            info.html_url,
            "https://github.com/neuxora/neux/releases/tag/v1.0.2"
        );
        assert_eq!(
            info.installer_url.as_deref(),
            Some("https://github.com/neuxora/neux/releases/download/v1.0.2/Neux-Setup-1.0.2.exe")
        );
        assert_eq!(
            info.portable_url.as_deref(),
            Some("https://github.com/neuxora/neux/releases/download/v1.0.2/neux.exe")
        );
    }

    #[test]
    fn parse_github_release_json_rejects_bad_tags() {
        let bad = r#"{"tag_name": "nightly", "html_url": "", "assets": []}"#;
        assert!(parse_github_release_json(bad).is_err());
    }
}
