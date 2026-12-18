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

/// GitHub Releases API endpoint for the latest stable Neux release.
pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/neuxora/neux/releases/latest";

/// GitHub Releases API endpoint for recent Neux releases (used by the Beta channel).
pub const GITHUB_RELEASES_LIST_URL: &str =
    "https://api.github.com/repos/neuxora/neux/releases?per_page=15";

/// Update release channel configured in `UpdatesSettings::channel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateChannel {
    Stable,
    Beta,
}

impl UpdateChannel {
    pub fn from_setting(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("beta") {
            Self::Beta
        } else {
            Self::Stable
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }
}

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
    /// True when the release is marked as a GitHub pre-release or carries a SemVer pre-release suffix.
    pub prerelease: bool,
    /// Trimmed release notes summary from GitHub Release `body`.
    pub body: String,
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
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => std::cmp::Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => std::cmp::Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FullSemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreIdent>,
}

impl Ord for FullSemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let core = (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != std::cmp::Ordering::Equal {
            return core;
        }
        // SemVer 2.0.0: a normal version has higher precedence than a pre-release version.
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => self.pre.cmp(&other.pre),
        }
    }
}

impl PartialOrd for FullSemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver_full(s: &str) -> Option<FullSemVer> {
    let trimmed = s.trim();
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let no_build = no_v.split('+').next()?;
    let (core, pre_str) = match no_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let mut pre = Vec::new();
    if let Some(p) = pre_str {
        if p.is_empty() {
            return None;
        }
        for seg in p.split('.') {
            if seg.is_empty() {
                return None;
            }
            if let Ok(num) = seg.parse::<u64>() {
                pre.push(PreIdent::Numeric(num));
            } else {
                pre.push(PreIdent::Alpha(seg.to_ascii_lowercase()));
            }
        }
    }
    Some(FullSemVer {
        major,
        minor,
        patch,
        pre,
    })
}

/// Parse a semantic version string (`major.minor.patch`), tolerating a leading `v`/`V` and
/// stripping any `-prerelease` or `+build` suffix.
pub fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let parsed = parse_semver_full(s)?;
    Some((parsed.major, parsed.minor, parsed.patch))
}

/// Return `true` when `latest` is strictly newer than `current` by SemVer 2.0 comparison
/// (including pre-release ordering: `1.1.0 > 1.1.0-beta.2 > 1.1.0-beta.1 > 1.0.5`).
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver_full(latest), parse_semver_full(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Detect whether `exe_path` is running from a local Cargo build directory (`target\debug` or
/// `target\release`) so silent startup auto-install never overwrites a developer's local build.
pub fn is_dev_build_path(exe_path: &Path) -> bool {
    let normalized = exe_path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    normalized.contains("\\target\\debug\\") || normalized.contains("\\target\\release\\")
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

fn release_info_from_payload(payload: GitHubReleasePayload) -> Result<ReleaseInfo, String> {
    let tag_name = payload.tag_name.trim().to_string();
    let parsed = parse_semver_full(&tag_name)
        .ok_or_else(|| format!("Unsupported release tag: {tag_name:?}"))?;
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

    let prerelease = payload.prerelease || !parsed.pre.is_empty();
    let body = payload.body.unwrap_or_default().trim().to_string();

    Ok(ReleaseInfo {
        version,
        tag_name,
        html_url: payload.html_url,
        installer_url,
        portable_url,
        prerelease,
        body,
    })
}

/// Parse a GitHub Releases API `/releases/latest` JSON body into [`ReleaseInfo`].
pub fn parse_github_release_json(body: &str) -> Result<ReleaseInfo, String> {
    let payload: GitHubReleasePayload =
        serde_json::from_str(body).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    release_info_from_payload(payload)
}

/// Parse a GitHub Releases API `/releases` array JSON body and pick the highest SemVer release
/// eligible for `channel` (ignoring drafts; skipping pre-releases on [`UpdateChannel::Stable`]).
pub fn parse_github_releases_list_json(
    body: &str,
    channel: UpdateChannel,
) -> Result<ReleaseInfo, String> {
    let payloads: Vec<GitHubReleasePayload> =
        serde_json::from_str(body).map_err(|e| format!("Invalid GitHub releases JSON: {e}"))?;

    let mut best: Option<(FullSemVer, ReleaseInfo)> = None;
    for payload in payloads {
        if payload.draft {
            continue;
        }
        let Some(ver) = parse_semver_full(&payload.tag_name) else {
            continue;
        };
        let is_pre = payload.prerelease || !ver.pre.is_empty();
        if channel == UpdateChannel::Stable && is_pre {
            continue;
        }
        let Ok(info) = release_info_from_payload(payload) else {
            continue;
        };
        if best.as_ref().map(|(b, _)| ver > *b).unwrap_or(true) {
            best = Some((ver, info));
        }
    }

    best.map(|(_, info)| info)
        .ok_or_else(|| format!("No eligible releases found for {} channel", channel.as_str()))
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

/// Async check against GitHub Releases API (`neuxora/neux`) for the requested [`UpdateChannel`].
pub async fn check_latest_release_for_channel_async(
    channel: UpdateChannel,
) -> Result<UpdateStatus, String> {
    let url = match channel {
        UpdateChannel::Stable => GITHUB_LATEST_RELEASE_URL,
        UpdateChannel::Beta => GITHUB_RELEASES_LIST_URL,
    };
    let client = build_http_client(CHECK_TIMEOUT_SECS)?;
    let resp = client
        .get(url)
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
    let info = match channel {
        UpdateChannel::Stable => parse_github_release_json(&body)?,
        UpdateChannel::Beta => parse_github_releases_list_json(&body, UpdateChannel::Beta)?,
    };
    let current = current_version().to_string();

    if is_newer(&info.version, &current) {
        cache_available_release(Some(info.clone()));
        Ok(UpdateStatus::Available(info))
    } else {
        cache_available_release(None);
        Ok(UpdateStatus::UpToDate { current })
    }
}

/// Async check against GitHub Releases API (`neuxora/neux`) on the Stable channel.
pub async fn check_latest_release_async() -> Result<UpdateStatus, String> {
    check_latest_release_for_channel_async(UpdateChannel::Stable).await
}

/// Blocking wrapper for [`check_latest_release_for_channel_async`] suitable for calling on a background thread.
pub fn check_latest_release_for_channel(channel: UpdateChannel) -> Result<UpdateStatus, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Runtime init failed: {e}"))?;
    rt.block_on(check_latest_release_for_channel_async(channel))
}

/// Blocking wrapper for [`check_latest_release_async`] suitable for calling on a background thread.
pub fn check_latest_release() -> Result<UpdateStatus, String> {
    check_latest_release_for_channel(UpdateChannel::Stable)
}

/// Download the selected release asset to `%TEMP%\neux-update-<version>.exe` while streaming
/// chunk progress (`0.0..=1.0`) to `on_progress`, validate its HTTP status, size, and PE magic
/// bytes, and spawn a hidden detached updater helper.
pub async fn download_and_apply_update_with_progress_async<F>(
    info: &ReleaseInfo,
    on_progress: F,
) -> Result<(), String>
where
    F: Fn(f32) + Send + Sync,
{
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Cannot resolve current executable: {e}"))?;
    let installed = is_installed_mode(&current_exe);
    let (url, is_installer) = select_asset_url(info, installed)
        .ok_or_else(|| "Release contains no downloadable Windows executable asset".to_string())?;

    let client = build_http_client(DOWNLOAD_TIMEOUT_SECS)?;
    let mut resp = client
        .get(url)
        .header("Accept", "application/octet-stream")
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;

    if resp.status() != reqwest::StatusCode::OK {
        return Err(format!("Download returned HTTP {}", resp.status().as_u16()));
    }

    let total_len = resp.content_length();
    let cap = total_len
        .map(|n| (n as usize).min(64 * 1024 * 1024))
        .unwrap_or(512 * 1024);
    let mut bytes = Vec::with_capacity(cap);
    on_progress(0.0);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed to read download stream: {e}"))?
    {
        bytes.extend_from_slice(&chunk);
        let progress = match total_len {
            Some(total) if total > 0 => (bytes.len() as f32 / total as f32).clamp(0.0, 0.99),
            _ => (bytes.len() as f32 / (8.0 * 1024.0 * 1024.0)).clamp(0.0, 0.95),
        };
        on_progress(progress);
    }
    on_progress(1.0);
    validate_pe_payload(&bytes)?;

    let safe_ver = sanitize_version_for_filename(&info.version);
    let temp_path: PathBuf = std::env::temp_dir().join(format!("neux-update-{safe_ver}.exe"));
    std::fs::write(&temp_path, &bytes)
        .map_err(|e| format!("Failed to write update file: {e}"))?;

    spawn_apply_helper(&temp_path, &current_exe, is_installer)
}

/// Download the selected release asset to `%TEMP%\neux-update-<version>.exe`, validate its HTTP
/// status, size, and PE magic bytes, and spawn a hidden detached updater helper.
pub async fn download_and_apply_update_async(info: &ReleaseInfo) -> Result<(), String> {
    download_and_apply_update_with_progress_async(info, |_| {}).await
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
fn build_apply_script(
    pid: u32,
    downloaded_exe: &Path,
    current_exe: &Path,
    is_installer: bool,
    log_path: &Path,
) -> String {
    let dl = ps_quote(downloaded_exe);
    let log = ps_quote(log_path);
    let header = format!(
        "$log = {log}\r\n\
         function Write-Log([string]$msg) {{\r\n\
           $ts = Get-Date -Format 'yyyy-MM-dd HH:mm:ss.fff'\r\n\
           Add-Content -LiteralPath $log -Value \"$ts $msg\" -ErrorAction SilentlyContinue\r\n\
         }}\r\n\
         Write-Log \"Updater helper started (old PID {pid}, installer={is_installer})\"\r\n\
         $pidToWait = {pid}\r\n\
         for ($i = 0; $i -lt 60; $i++) {{\r\n\
           if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\r\n\
           Start-Sleep -Milliseconds 250\r\n\
         }}\r\n\
         Start-Sleep -Milliseconds 400\r\n\
         Write-Log \"Old process exited and single-instance mutex released\"\r\n"
    );

    if is_installer {
        let install_dir_path = current_exe
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let install_dir = ps_quote(&install_dir_path);
        let primary_exe = ps_quote(&install_dir_path.join("neux.exe"));
        format!(
            "{header}\
             $dl = {dl}\r\n\
             $installDir = {install_dir}\r\n\
             $primaryExe = {primary_exe}\r\n\
             $fallbackExe = Join-Path $env:LOCALAPPDATA 'Programs\\Neux\\neux.exe'\r\n\
             try {{\r\n\
               Write-Log \"Running installer $dl with /DIR=$installDir\"\r\n\
               $p = Start-Process -FilePath $dl -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CLOSEAPPLICATIONS',\"/DIR=$installDir\" -Wait -PassThru\r\n\
               Write-Log \"Installer finished with exit code $($p.ExitCode)\"\r\n\
             }} catch {{\r\n\
               Write-Log \"Installer invocation error: $_\"\r\n\
             }}\r\n\
             Start-Sleep -Milliseconds 300\r\n\
             $relaunch = $null\r\n\
             if (Test-Path -LiteralPath $primaryExe) {{ $relaunch = $primaryExe }}\r\n\
             elseif (Test-Path -LiteralPath $fallbackExe) {{ $relaunch = $fallbackExe }}\r\n\
             if ($relaunch) {{\r\n\
               Write-Log \"Relaunching Neux: $relaunch\"\r\n\
               Start-Process -FilePath $relaunch -WindowStyle Normal -ErrorAction SilentlyContinue\r\n\
             }} else {{\r\n\
               Write-Log \"ERROR: Could not find neux.exe to relaunch\"\r\n\
             }}\r\n\
             Remove-Item -LiteralPath $dl -Force -ErrorAction SilentlyContinue\r\n\
             Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\r\n"
        )
    } else {
        let target = ps_quote(current_exe);
        format!(
            "{header}\
             $dl = {dl}\r\n\
             $target = {target}\r\n\
             $moved = $false\r\n\
             for ($j = 0; $j -lt 15; $j++) {{\r\n\
               try {{\r\n\
                 Move-Item -LiteralPath $dl -Destination $target -Force\r\n\
                 $moved = $true\r\n\
                 Write-Log \"Replaced portable binary at $target\"\r\n\
                 break\r\n\
               }} catch {{\r\n\
                 Start-Sleep -Milliseconds 300\r\n\
               }}\r\n\
             }}\r\n\
             if (-not $moved) {{ Write-Log \"WARNING: Failed to replace portable binary; relaunching existing target\" }}\r\n\
             if (Test-Path -LiteralPath $target) {{\r\n\
               Write-Log \"Relaunching portable Neux: $target\"\r\n\
               Start-Process -FilePath $target -WindowStyle Normal -ErrorAction SilentlyContinue\r\n\
             }}\r\n\
             Remove-Item -LiteralPath $dl -Force -ErrorAction SilentlyContinue\r\n\
             Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\r\n"
        )
    }
}

#[cfg(windows)]
const APPLY_HELPER_CREATION_FLAGS: u32 = 0x0800_0000 | 0x0000_0200; // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP

#[cfg(windows)]
fn spawn_apply_helper(
    downloaded_exe: &Path,
    current_exe: &Path,
    is_installer: bool,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let temp_dir = std::env::temp_dir();
    let script_path = temp_dir.join("neux-apply-update.ps1");
    let log_path = temp_dir.join("neux-updater.log");
    let script = build_apply_script(
        std::process::id(),
        downloaded_exe,
        current_exe,
        is_installer,
        &log_path,
    );
    std::fs::write(&script_path, script)
        .map_err(|e| format!("Failed to write update helper script: {e}"))?;

    // Note: NEVER combine DETACHED_PROCESS (0x8) with CREATE_NO_WINDOW (0x08000000) —
    // Windows CreateProcessInternalW rejects that combination with ERROR_INVALID_PARAMETER (87).
    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(APPLY_HELPER_CREATION_FLAGS)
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
        // SemVer 2.0 pre-release ordering:
        assert!(is_newer("1.1.0-beta.1", "1.0.5"));
        assert!(is_newer("1.1.0-beta.2", "1.1.0-beta.1"));
        assert!(is_newer("1.1.0-beta.10", "1.1.0-beta.2"));
        assert!(is_newer("1.1.0-rc.1", "1.1.0-beta.10"));
        assert!(is_newer("1.1.0", "1.1.0-beta.1"));
        assert!(is_newer("1.1.0", "1.1.0-rc.1"));
        assert!(!is_newer("1.1.0-beta.1", "1.1.0"));
        assert!(!is_newer("1.1.0-beta.1", "1.1.0-beta.1"));
    }

    #[test]
    fn update_channel_parses_settings_cleanly() {
        assert_eq!(UpdateChannel::from_setting("beta"), UpdateChannel::Beta);
        assert_eq!(UpdateChannel::from_setting("BETA"), UpdateChannel::Beta);
        assert_eq!(UpdateChannel::from_setting("stable"), UpdateChannel::Stable);
        assert_eq!(UpdateChannel::from_setting(""), UpdateChannel::Stable);
    }

    #[test]
    fn select_asset_url_respects_install_mode_with_fallback() {
        let both = ReleaseInfo {
            version: "1.0.2".into(),
            tag_name: "v1.0.2".into(),
            html_url: "https://github.com/neuxora/neux/releases/tag/v1.0.2".into(),
            installer_url: Some("https://example.com/Neux-Setup-1.0.2.exe".into()),
            portable_url: Some("https://example.com/neux.exe".into()),
            prerelease: false,
            body: String::new(),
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

    #[test]
    fn parse_github_releases_list_respects_channel_and_drafts() {
        let list = r#"[
            {
                "tag_name": "v1.2.0-beta.1",
                "html_url": "https://github.com/neuxora/neux/releases/tag/v1.2.0-beta.1",
                "draft": true,
                "prerelease": true,
                "assets": []
            },
            {
                "tag_name": "v1.0.6",
                "html_url": "https://github.com/neuxora/neux/releases/tag/v1.0.6",
                "draft": false,
                "prerelease": false,
                "assets": [
                    { "name": "Neux-Setup-1.0.6.exe", "browser_download_url": "https://example.com/Neux-Setup-1.0.6.exe" }
                ]
            },
            {
                "tag_name": "v1.1.0-beta.2",
                "html_url": "https://github.com/neuxora/neux/releases/tag/v1.1.0-beta.2",
                "draft": false,
                "prerelease": true,
                "assets": [
                    { "name": "Neux-Setup-1.1.0-beta.2.exe", "browser_download_url": "https://example.com/Neux-Setup-1.1.0-beta.2.exe" }
                ]
            }
        ]"#;

        let beta = parse_github_releases_list_json(list, UpdateChannel::Beta)
            .expect("beta channel should select highest non-draft release");
        assert_eq!(beta.version, "1.1.0-beta.2");
        assert!(beta.prerelease);

        let stable = parse_github_releases_list_json(list, UpdateChannel::Stable)
            .expect("stable channel should ignore prereleases and drafts");
        assert_eq!(stable.version, "1.0.6");
        assert!(!stable.prerelease);
    }

    #[test]
    fn parse_github_release_json_extracts_trimmed_body_and_handles_null() {
        let with_body = r#"{
            "tag_name": "v1.2.1",
            "html_url": "https://github.com/neuxora/neux/releases/tag/v1.2.1",
            "body": "  - Bulletproof auto-updater relaunch\n- Native Update Popup  ",
            "assets": []
        }"#;
        let info = parse_github_release_json(with_body).expect("parse with body");
        assert_eq!(info.body, "- Bulletproof auto-updater relaunch\n- Native Update Popup");

        let null_body = r#"{
            "tag_name": "v1.2.1",
            "html_url": "https://github.com/neuxora/neux/releases/tag/v1.2.1",
            "body": null,
            "assets": []
        }"#;
        let info_null = parse_github_release_json(null_body).expect("parse with null body");
        assert_eq!(info_null.body, "");
    }

    #[cfg(windows)]
    #[test]
    fn build_apply_script_includes_dir_logging_and_unconditional_relaunch() {
        let script = build_apply_script(
            4242,
            Path::new(r"C:\Temp\neux-update-1.2.1.exe"),
            Path::new(r"C:\Users\Alex\AppData\Local\Programs\Neux\neux.exe"),
            true,
            Path::new(r"C:\Temp\neux-updater.log"),
        );
        assert!(script.contains("$pidToWait = 4242"));
        assert!(script.contains("Start-Sleep -Milliseconds 400"));
        assert!(script.contains("/DIR=$installDir"));
        assert!(script.contains("neux-updater.log"));
        assert!(script.contains("Start-Process -FilePath $relaunch -WindowStyle Normal"));
        assert!(script.contains("$fallbackExe"));
    }

    #[cfg(windows)]
    #[test]
    fn apply_helper_creation_flags_spawn_powershell_successfully() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        // Regression test: DETACHED_PROCESS | CREATE_NO_WINDOW fails with ERROR_INVALID_PARAMETER (87).
        assert_eq!(APPLY_HELPER_CREATION_FLAGS & 0x0000_0008, 0);
        let status = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "exit 0",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(APPLY_HELPER_CREATION_FLAGS)
            .status()
            .expect("powershell.exe must spawn with APPLY_HELPER_CREATION_FLAGS");
        assert!(status.success());
    }
}
