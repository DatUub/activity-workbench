// SPDX-License-Identifier: GPL-3.0-or-later
//! GitHub release update check behind the `check_github_updates` setting.
//!
//! Pure helpers ([`parse_latest_release_json`], [`is_newer_version`]) are
//! unit-testable without network. [`fetch_latest_release`] performs one
//! blocking GET of the GitHub `releases/latest` endpoint with a 15s
//! timeout; callers gate it behind their opt-ins and run it off the UI
//! thread. [`stage_in_place_update`] downloads and SHA-256-verifies the
//! official portable Windows ZIP before staging `apply_update.ps1`, and
//! [`launch_staged_update`] runs that helper after the app exits.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// GitHub API endpoint for the latest published release.
pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/DatUub/activity-workbench/releases/latest";

/// Release page base used to build the fallback URL when GitHub omits
/// `html_url`.
pub const GITHUB_RELEASE_TAG_URL_BASE: &str =
    "https://github.com/DatUub/activity-workbench/releases/tag";

/// Official GitHub release download URL prefix accepted by in-place updates.
pub const GITHUB_RELEASE_DOWNLOAD_PREFIX: &str =
    "https://github.com/DatUub/activity-workbench/releases/download/";

/// Upper bound for the release JSON body read into memory.
const MAX_RELEASE_BODY_BYTES: u64 = 4 * 1024 * 1024;
/// Upper bound for `SHA256SUMS.txt`.
const MAX_SHA256SUMS_BYTES: u64 = 256 * 1024;
/// Upper bound for downloaded portable release ZIP.
const MAX_UPDATE_ZIP_BYTES: u64 = 128 * 1024 * 1024;
/// Upper bound for extracted entry count and total uncompressed size.
const MAX_UPDATE_ENTRIES: usize = 500;
const MAX_UPDATE_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
const UPDATE_PROGRESS_BYTES: u64 = 2 * 1024 * 1024;

/// One GitHub release, reduced to the fields the update check and in-place
/// updater need.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: Option<String>,
    pub html_url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
    pub draft: bool,
    pub windows_zip_url: Option<String>,
    pub windows_zip_name: Option<String>,
    pub windows_zip_sha256: Option<String>,
    pub sha256sums_url: Option<String>,
}

/// Verified, extracted update bundle ready for [`launch_staged_update`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedUpdate {
    pub tag_name: String,
    pub install_dir: PathBuf,
    pub source_dir: PathBuf,
    pub staging_dir: PathBuf,
    pub script_path: PathBuf,
    pub sha256: String,
}

fn opt_string(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_sha256_digest(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    let hex = s
        .strip_prefix("sha256:")
        .or_else(|| s.strip_prefix("SHA256:"))
        .unwrap_or(s)
        .trim();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Require an exact official GitHub release asset download URL with no
/// whitespace, control characters, or `..` path traversal segments.
pub fn validate_official_release_asset_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix(GITHUB_RELEASE_DOWNLOAD_PREFIX) else {
        return Err(format!(
            "in-place update refused: asset URL is not an official release download: {trimmed}"
        ));
    };
    if rest.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("in-place update refused: invalid asset URL".to_string());
    }
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    if path.split('/').any(|seg| seg == "..") {
        return Err("in-place update refused: asset URL contains traversal segment".to_string());
    }
    Ok(())
}

/// Parse a `SHA256SUMS.txt` body (`<64-hex>  <name>` or `<64-hex> *<name>`)
/// and return the lowercased SHA-256 digest matching `filename`.
pub fn parse_sha256sums_for_file(body: &str, filename: &str) -> Option<String> {
    let wanted = filename.trim();
    if wanted.is_empty() {
        return None;
    }
    let wanted_base = wanted.rsplit(['/', '\\']).next().unwrap_or(wanted);
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, |c: char| c.is_ascii_whitespace());
        let Some(hash_raw) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let Some(hash) = parse_sha256_digest(Some(hash_raw)) else {
            continue;
        };
        let name = name_raw.trim().trim_start_matches('*').trim();
        let name_base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if name.eq_ignore_ascii_case(wanted) || name_base.eq_ignore_ascii_case(wanted_base) {
            return Some(hash);
        }
    }
    None
}

/// PowerShell script that waits for the parent Workbench PID to exit, copies
/// every file from `-SourceDir` into `-InstallDir` with retries (never
/// deleting user data folders), logs the outcome, removes `-StagingDir`, and
/// relaunches `activity-workbench.exe` unless `-NoRelaunch` is supplied.
pub fn render_apply_update_script() -> &'static str {
    r#"# SPDX-License-Identifier: GPL-3.0-or-later
param(
    [int]$ParentPid,
    [string]$SourceDir,
    [string]$InstallDir,
    [string]$StagingDir,
    [switch]$NoRelaunch
)
$ErrorActionPreference = 'Stop'

function Write-UpdateLog([string]$Message) {
    try {
        $logDir = Join-Path $InstallDir 'logs'
        if (-not (Test-Path -LiteralPath $logDir)) {
            New-Item -ItemType Directory -Path $logDir -Force | Out-Null
        }
        $ts = [DateTime]::UtcNow.ToString('o')
        Add-Content -LiteralPath (Join-Path $logDir 'update.log') -Value "$ts $Message" -Encoding UTF8
    } catch {
    }
}

Write-UpdateLog "starting in-place update from $SourceDir into $InstallDir"

if ($ParentPid -gt 0) {
    for ($i = 0; $i -lt 60; $i++) {
        $proc = Get-Process -Id $ParentPid -ErrorAction SilentlyContinue
        if ($null -eq $proc) { break }
        Start-Sleep -Milliseconds 500
    }
    $stillRunning = Get-Process -Id $ParentPid -ErrorAction SilentlyContinue
    if ($null -ne $stillRunning) {
        Write-UpdateLog "aborted: parent PID $ParentPid did not exit within 30s"
        exit 2
    }
}

$srcRoot = (Resolve-Path -LiteralPath $SourceDir).Path.TrimEnd('\', '/')
$dstRoot = (Resolve-Path -LiteralPath $InstallDir).Path.TrimEnd('\', '/')
$files = Get-ChildItem -LiteralPath $srcRoot -Recurse -File
foreach ($file in $files) {
    $rel = $file.FullName.Substring($srcRoot.Length).TrimStart('\', '/')
    $destPath = Join-Path $dstRoot $rel
    $destDir = Split-Path -Parent $destPath
    if (-not (Test-Path -LiteralPath $destDir)) {
        New-Item -ItemType Directory -Path $destDir -Force | Out-Null
    }
    $copied = $false
    for ($attempt = 1; $attempt -le 25; $attempt++) {
        try {
            Copy-Item -LiteralPath $file.FullName -Destination $destPath -Force
            $copied = $true
            break
        } catch {
            if ($attempt -eq 25) {
                Write-UpdateLog "failed copying ${rel}: $($_.Exception.Message)"
                throw
            }
            Start-Sleep -Milliseconds 200
        }
    }
    if (-not $copied) {
        Write-UpdateLog "failed copying $rel"
        exit 3
    }
}

Write-UpdateLog "copied $($files.Count) file(s) successfully"

if ($StagingDir -and (Test-Path -LiteralPath $StagingDir)) {
    try {
        Remove-Item -LiteralPath $StagingDir -Recurse -Force
    } catch {
        Write-UpdateLog "warning: could not remove staging dir ${StagingDir}: $($_.Exception.Message)"
    }
}

if (-not $NoRelaunch) {
    $exe = Join-Path $dstRoot 'activity-workbench.exe'
    Start-Process -FilePath $exe -WorkingDirectory $dstRoot | Out-Null
    Write-UpdateLog "relaunched $exe"
}
"#
}

/// Parse a GitHub `GET /repos/DatUub/activity-workbench/releases/latest`
/// response body.
///
/// Reads `tag_name` (required), `name`, `html_url`, `published_at`,
/// `prerelease`, `draft`, and optional `assets[]` for in-place updates.
/// When `html_url` is missing or empty the canonical release URL is
/// synthesized from the tag:
/// `https://github.com/DatUub/activity-workbench/releases/tag/<tag>`.
pub fn parse_latest_release_json(body: &str) -> Result<ReleaseInfo, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("invalid release JSON: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "release JSON is not an object".to_string())?;
    let tag_name = opt_string(obj.get("tag_name"))
        .ok_or_else(|| "release JSON missing \"tag_name\"".to_string())?;
    let html_url = opt_string(obj.get("html_url"))
        .unwrap_or_else(|| format!("{GITHUB_RELEASE_TAG_URL_BASE}/{tag_name}"));
    let mut windows_zip_url = None;
    let mut windows_zip_name = None;
    let mut windows_zip_sha256 = None;
    let mut sha256sums_url = None;
    if let Some(assets) = obj.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let Some(aobj) = asset.as_object() else {
                continue;
            };
            let Some(name) = opt_string(aobj.get("name")) else {
                continue;
            };
            let Some(url) = opt_string(aobj.get("browser_download_url")) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if windows_zip_url.is_none()
                && lower.starts_with("activity-workbench-")
                && lower.ends_with("-windows-x64.zip")
            {
                windows_zip_name = Some(name);
                windows_zip_url = Some(url);
                windows_zip_sha256 =
                    parse_sha256_digest(aobj.get("digest").and_then(|v| v.as_str()));
            } else if sha256sums_url.is_none() && lower == "sha256sums.txt" {
                sha256sums_url = Some(url);
            }
        }
    }
    Ok(ReleaseInfo {
        tag_name,
        name: opt_string(obj.get("name")),
        html_url,
        published_at: opt_string(obj.get("published_at")),
        prerelease: obj
            .get("prerelease")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        draft: obj.get("draft").and_then(|v| v.as_bool()).unwrap_or(false),
        windows_zip_url,
        windows_zip_name,
        windows_zip_sha256,
        sha256sums_url,
    })
}

/// Parse a version string into a `(major, minor, patch)` core.
///
/// Trims whitespace, strips one leading `v`/`V`, and ignores any
/// pre-release suffix (`-beta`, `-rc.1`, …) and build metadata (`+…`):
/// `v0.6.0-beta+build` parses as `0.6.0`. Missing minor/patch components
/// default to `0` (`0.6` == `0.6.0`). Anything with a non-numeric or
/// empty component, more than three components, or no components at all
/// is unparsable (`None`).
fn parse_version_core(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if without_v.is_empty() {
        return None;
    }
    // Ignore build metadata first, then any pre-release suffix.
    let without_build = without_v.split('+').next().unwrap_or(without_v);
    let core = without_build.split('-').next().unwrap_or(without_build);
    if core.is_empty() {
        return None;
    }
    let mut parts = [0u64; 3];
    for (idx, part) in core.split('.').enumerate() {
        if idx >= parts.len() {
            return None;
        }
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts[idx] = part.parse::<u64>().ok()?;
    }
    Some((parts[0], parts[1], parts[2]))
}

/// Whether `latest_tag` names a strictly newer version than `current`.
///
/// Both sides go through [`parse_version_core`]: an optional leading
/// `v`/`V` is stripped, pre-release suffixes and build metadata are
/// ignored (`v0.6.0-beta` counts as `0.6.0`), and the numeric
/// major.minor.patch tuples are compared. An unparsable version on
/// either side yields `false` (never a false "update available").
pub fn is_newer_version(latest_tag: &str, current: &str) -> bool {
    match (parse_version_core(latest_tag), parse_version_core(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

fn read_body_limited(resp: ureq::Response) -> Result<String, String> {
    let mut buf: Vec<u8> = Vec::new();
    resp.into_reader()
        .take(MAX_RELEASE_BODY_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("update check failed: network error reading response: {e}"))?;
    if buf.len() as u64 > MAX_RELEASE_BODY_BYTES {
        return Err("update check failed: release response exceeds maximum size".to_string());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Fetch the latest release from `url`, identifying the app as
/// `activity-workbench/<current_version>` in the User-Agent. 15s
/// timeout; rate limiting (HTTP 403/429) and other failures map to
/// friendly error strings. Never panics.
pub fn fetch_latest_release_from(url: &str, current_version: &str) -> Result<ReleaseInfo, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let user_agent = format!("activity-workbench/{current_version}");
    let request = agent
        .get(url)
        .set("User-Agent", &user_agent)
        .set("Accept", "application/vnd.github+json");
    match request.call() {
        Ok(resp) => {
            let body = read_body_limited(resp)?;
            parse_latest_release_json(&body)
        }
        Err(ureq::Error::Status(status, resp)) => {
            let mut buf: Vec<u8> = Vec::new();
            let _ = resp.into_reader().take(64 * 1024).read_to_end(&mut buf);
            let detail = String::from_utf8_lossy(&buf).trim().to_string();
            if status == 403 || status == 429 {
                Err(format!(
                    "update check failed: GitHub rate limit (HTTP {status}){}",
                    if detail.is_empty() {
                        String::new()
                    } else {
                        format!(": {detail}")
                    }
                ))
            } else if detail.is_empty() {
                Err(format!("update check failed: HTTP {status}"))
            } else {
                Err(format!("update check failed: HTTP {status}: {detail}"))
            }
        }
        Err(e) => Err(format!("update check failed: network error: {e}")),
    }
}

/// Blocking fetch of the latest published release of
/// `DatUub/activity-workbench` from GitHub. Callers gate this behind
/// the `check_github_updates` + connect opt-ins and run it off the UI
/// thread; this function itself only makes the one GET.
pub fn fetch_latest_release(current_version: &str) -> Result<ReleaseInfo, String> {
    fetch_latest_release_from(GITHUB_LATEST_RELEASE_URL, current_version)
}

fn sanitize_tag_component(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', '-']);
    if trimmed.is_empty() {
        "latest".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn is_portable_install_dir(install_dir: &Path) -> bool {
    let has_app = install_dir.join("activity-workbench.exe").is_file();
    let has_layout = install_dir.join("activity-workbench-cli.exe").is_file()
        || install_dir.join("fairbench-kit").is_dir();
    if !has_app || !has_layout {
        return false;
    }
    if install_dir.join("deps").is_dir() {
        return false;
    }
    if let (Some(leaf), Some(parent)) = (
        install_dir
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase()),
        install_dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase()),
    ) {
        if parent == "target" && matches!(leaf.as_str(), "debug" | "release") {
            return false;
        }
    }
    true
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

fn fetch_sha256sums(url: &str, current_version: &str) -> Result<String, String> {
    validate_official_release_asset_url(url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let user_agent = format!("activity-workbench/{current_version}");
    let resp = agent
        .get(url)
        .set("User-Agent", &user_agent)
        .call()
        .map_err(|e| format!("failed downloading SHA256SUMS.txt: {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_SHA256SUMS_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed reading SHA256SUMS.txt: {e}"))?;
    if buf.len() as u64 > MAX_SHA256SUMS_BYTES {
        return Err("SHA256SUMS.txt exceeds maximum allowed size".to_string());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_update_zip_safe(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = fs::File::open(zip_path).map_err(|e| format!("open update zip failed: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("invalid update zip archive: {e}"))?;
    if archive.len() > MAX_UPDATE_ENTRIES {
        return Err(format!(
            "update archive exceeds max entry count ({MAX_UPDATE_ENTRIES})"
        ));
    }
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let mut total_bytes: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry error: {e}"))?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err(format!(
                "unsafe path in update archive: {}",
                entry.name().unwrap_or_default()
            ));
        };
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        total_bytes = total_bytes.saturating_add(entry.size());
        if total_bytes > MAX_UPDATE_UNCOMPRESSED_BYTES {
            return Err("update archive exceeds 256 MiB uncompressed limit".to_string());
        }
        let mut out_file = fs::File::create(&out_path).map_err(|e| e.to_string())?;
        let entry_name = entry.name().unwrap_or_default().into_owned();
        std::io::copy(&mut entry, &mut out_file)
            .map_err(|e| format!("extracting {entry_name}: {e}"))?;
    }
    Ok(())
}

/// Download, SHA-256-verify (fail-closed), extract, and stage an official
/// portable Windows update into `<install_dir>/.update-staging/<tag>/`.
pub fn stage_in_place_update(
    info: &ReleaseInfo,
    install_dir: &Path,
    current_version: &str,
    on_progress: &mut impl FnMut(String),
) -> Result<StagedUpdate, String> {
    if !is_portable_install_dir(install_dir) {
        return Err(
            "in-place update requires a portable activity-workbench folder (not a cargo target directory)"
                .to_string(),
        );
    }
    let zip_url = info
        .windows_zip_url
        .as_deref()
        .ok_or_else(|| "release has no Windows portable ZIP asset".to_string())?;
    let zip_name = info
        .windows_zip_name
        .as_deref()
        .ok_or_else(|| "release has no Windows portable ZIP filename".to_string())?;
    validate_official_release_asset_url(zip_url)?;

    let expected_sha256 = if let Some(hash) = parse_sha256_digest(info.windows_zip_sha256.as_deref())
    {
        hash
    } else if let Some(sums_url) = info.sha256sums_url.as_deref() {
        on_progress("fetching SHA256SUMS.txt…".to_string());
        let body = fetch_sha256sums(sums_url, current_version)?;
        parse_sha256sums_for_file(&body, zip_name).ok_or_else(|| {
            "in-place update refused: release has no verifiable SHA-256 checksum".to_string()
        })?
    } else {
        return Err(
            "in-place update refused: release has no verifiable SHA-256 checksum".to_string(),
        );
    };

    let safe_tag = sanitize_tag_component(&info.tag_name);
    let staging_dir = install_dir.join(".update-staging").join(&safe_tag);
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("failed creating update staging dir: {e}"))?;
    let cleanup = |dir: &Path| {
        let _ = fs::remove_dir_all(dir);
    };

    let zip_path = staging_dir.join(format!("{safe_tag}.zip"));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .build();
    let user_agent = format!("activity-workbench/{current_version}");
    let resp = match agent.get(zip_url).set("User-Agent", &user_agent).call() {
        Ok(resp) => resp,
        Err(e) => {
            cleanup(&staging_dir);
            return Err(format!("update download failed: {e}"));
        }
    };
    let total_bytes = resp
        .header("content-length")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(0);
    if total_bytes > MAX_UPDATE_ZIP_BYTES {
        cleanup(&staging_dir);
        return Err("update download exceeds 128 MiB limit".to_string());
    }

    let mut file = match fs::File::create(&zip_path) {
        Ok(f) => f,
        Err(e) => {
            cleanup(&staging_dir);
            return Err(format!("failed creating update file: {e}"));
        }
    };
    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut done: u64 = 0;
    let mut last_report_bytes: u64 = 0;
    let mut last_report_time = Instant::now();
    on_progress(if total_bytes > 0 {
        format!("downloading {zip_name} — 0.0 / {} MB (0%)", format_mb(total_bytes))
    } else {
        format!("downloading {zip_name} — 0.0 MB")
    });
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(file);
                cleanup(&staging_dir);
                return Err(format!("update download interrupted: {e}"));
            }
        };
        done = done.saturating_add(n as u64);
        if done > MAX_UPDATE_ZIP_BYTES {
            drop(file);
            cleanup(&staging_dir);
            return Err("update download exceeds 128 MiB limit".to_string());
        }
        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            cleanup(&staging_dir);
            return Err(format!("failed writing update file: {e}"));
        }
        hasher.update(&buf[..n]);
        if done.saturating_sub(last_report_bytes) >= UPDATE_PROGRESS_BYTES
            || last_report_time.elapsed() >= Duration::from_millis(500)
        {
            last_report_bytes = done;
            last_report_time = Instant::now();
            on_progress(if total_bytes > 0 {
                let pct = ((done as f64 / total_bytes as f64) * 100.0).min(100.0) as u32;
                format!(
                    "downloading {zip_name} — {} / {} MB ({pct}%)",
                    format_mb(done),
                    format_mb(total_bytes)
                )
            } else {
                format!("downloading {zip_name} — {} MB", format_mb(done))
            });
        }
    }
    drop(file);

    let actual_sha256 = hex::encode(hasher.finalize());
    if !actual_sha256.eq_ignore_ascii_case(&expected_sha256) {
        cleanup(&staging_dir);
        return Err(format!(
            "SHA-256 mismatch for {zip_name} (expected {expected_sha256}, got {actual_sha256})"
        ));
    }
    on_progress(format!("verified SHA-256 for {zip_name}; extracting…"));

    let extracted_dir = staging_dir.join("extracted");
    if let Err(e) = extract_update_zip_safe(&zip_path, &extracted_dir) {
        cleanup(&staging_dir);
        return Err(e);
    }
    let nested = extracted_dir.join("activity-workbench");
    let source_dir = if nested.join("activity-workbench.exe").is_file() {
        nested
    } else {
        extracted_dir
    };
    let has_new_layout = source_dir.join("activity-workbench-cli.exe").is_file()
        || source_dir
            .join("fairbench-kit")
            .join("run_fairbench.ps1")
            .is_file();
    if !source_dir.join("activity-workbench.exe").is_file() || !has_new_layout {
        cleanup(&staging_dir);
        return Err(
            "extracted update is missing activity-workbench.exe or runtime companion files"
                .to_string(),
        );
    }

    let script_path = staging_dir.join("apply_update.ps1");
    if let Err(e) = fs::write(&script_path, render_apply_update_script()) {
        cleanup(&staging_dir);
        return Err(format!("failed writing updater script: {e}"));
    }
    let _ = fs::remove_file(&zip_path);
    on_progress(format!("update {} ready to apply", info.tag_name));

    Ok(StagedUpdate {
        tag_name: info.tag_name.clone(),
        install_dir: install_dir.to_path_buf(),
        source_dir,
        staging_dir,
        script_path,
        sha256: actual_sha256,
    })
}

/// Spawn the staged PowerShell helper detached so it replaces files after the
/// current Workbench process exits, then relaunches the updated binary.
pub fn launch_staged_update(staged: &StagedUpdate) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let pid = std::process::id().to_string();
        Command::new(crate::windows_system32_binary(
            r"WindowsPowerShell\v1.0\powershell.exe",
        ))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&staged.script_path)
            .arg("-ParentPid")
            .arg(&pid)
            .arg("-SourceDir")
            .arg(&staged.source_dir)
            .arg("-InstallDir")
            .arg(&staged.install_dir)
            .arg("-StagingDir")
            .arg(&staged.staging_dir)
            .spawn()
            .map_err(|e| format!("failed launching in-place updater: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = staged;
        Err("in-place self-update is only supported on Windows portable bundles".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_newer_version_compares_numeric_cores() {
        assert!(is_newer_version("v0.6.1", "0.6.0"));
        assert!(!is_newer_version("v0.6.0", "0.6.0"));
        assert!(!is_newer_version("v0.5.9", "0.6.0"));
        assert!(is_newer_version("v0.10.0", "0.9.9"));
        assert!(is_newer_version("0.6.0", "0.5.9"));
        assert!(is_newer_version("V0.7.0", "0.6.0"));
        assert!(!is_newer_version("garbage", "0.6.0"));
        assert!(!is_newer_version("", "0.6.0"));
        assert!(!is_newer_version("v0.6.0", ""));
        assert!(!is_newer_version("v0.6.0", "garbage"));
    }

    #[test]
    fn is_newer_version_ignores_prerelease_and_build_metadata() {
        // v0.6.0-beta counts as 0.6.0: not newer than 0.6.0, newer than 0.5.9.
        assert!(!is_newer_version("v0.6.0-beta", "0.6.0"));
        assert!(is_newer_version("v0.6.0-beta", "0.5.9"));
        assert!(!is_newer_version("v0.6.0+build.42", "0.6.0"));
        assert!(is_newer_version("v0.6.1-rc.1+build", "0.6.0"));
        assert!(!is_newer_version("v0.6.x", "0.6.0"));
        assert!(!is_newer_version("v", "0.6.0"));
    }

    #[test]
    fn parse_latest_release_json_reads_all_fields() {
        let body = r#"{
            "tag_name": "v0.6.0",
            "name": "activity-workbench v0.6.0",
            "html_url": "https://github.com/DatUub/activity-workbench/releases/tag/v0.6.0",
            "published_at": "2026-12-20T12:00:00Z",
            "prerelease": false,
            "draft": false
        }"#;
        let info = parse_latest_release_json(body).unwrap();
        assert_eq!(info.tag_name, "v0.6.0");
        assert_eq!(info.name.as_deref(), Some("activity-workbench v0.6.0"));
        assert_eq!(
            info.html_url,
            "https://github.com/DatUub/activity-workbench/releases/tag/v0.6.0"
        );
        assert_eq!(info.published_at.as_deref(), Some("2026-12-20T12:00:00Z"));
        assert!(!info.prerelease);
        assert!(!info.draft);
    }

    #[test]
    fn parse_latest_release_json_falls_back_when_html_url_missing() {
        let body = r#"{"tag_name": "v0.6.1", "prerelease": true}"#;
        let info = parse_latest_release_json(body).unwrap();
        assert_eq!(info.tag_name, "v0.6.1");
        assert_eq!(
            info.html_url,
            "https://github.com/DatUub/activity-workbench/releases/tag/v0.6.1"
        );
        assert_eq!(info.name, None);
        assert_eq!(info.published_at, None);
        assert!(info.prerelease);
        assert!(!info.draft);

        // Empty/blank html_url gets the same fallback.
        let blank = r#"{"tag_name": "v0.6.2", "html_url": "  "}"#;
        let info = parse_latest_release_json(blank).unwrap();
        assert_eq!(
            info.html_url,
            "https://github.com/DatUub/activity-workbench/releases/tag/v0.6.2"
        );
    }

    #[test]
    fn parse_latest_release_json_errors_on_missing_tag_and_garbage() {
        assert!(parse_latest_release_json(r#"{"name": "no tag"}"#).is_err());
        assert!(parse_latest_release_json(r#"{"tag_name": ""}"#).is_err());
        assert!(parse_latest_release_json(r#"{"tag_name": "   "}"#).is_err());
        assert!(parse_latest_release_json("not json").is_err());
        assert!(parse_latest_release_json(r#"["v0.6.0"]"#).is_err());
        let err = parse_latest_release_json(r#"{"name": "no tag"}"#).unwrap_err();
        assert!(err.contains("tag_name"), "err={err}");
    }

    #[test]
    fn parse_latest_release_json_reads_assets_and_digest() {
        let digest = "a".repeat(64);
        let body = format!(
            r#"{{
                "tag_name": "v0.9.7",
                "html_url": "https://github.com/DatUub/activity-workbench/releases/tag/v0.9.7",
                "assets": [
                    {{
                        "name": "fairbench-kit-v0.9.7.zip",
                        "browser_download_url": "https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/fairbench-kit-v0.9.7.zip"
                    }},
                    {{
                        "name": "activity-workbench-v0.9.7-windows-x64.zip",
                        "browser_download_url": "https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/activity-workbench-v0.9.7-windows-x64.zip",
                        "digest": "sha256:{digest}"
                    }},
                    {{
                        "name": "SHA256SUMS.txt",
                        "browser_download_url": "https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/SHA256SUMS.txt"
                    }}
                ]
            }}"#
        );
        let info = parse_latest_release_json(&body).unwrap();
        assert_eq!(
            info.windows_zip_name.as_deref(),
            Some("activity-workbench-v0.9.7-windows-x64.zip")
        );
        assert_eq!(
            info.windows_zip_url.as_deref(),
            Some("https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/activity-workbench-v0.9.7-windows-x64.zip")
        );
        assert_eq!(info.windows_zip_sha256.as_deref(), Some(digest.as_str()));
        assert_eq!(
            info.sha256sums_url.as_deref(),
            Some("https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/SHA256SUMS.txt")
        );
    }

    #[test]
    fn parse_sha256sums_for_file_parses_standard_and_binary_lines() {
        let h1 = "0123456789abcdef".repeat(4);
        let h2 = "fedcba9876543210".repeat(4);
        let body = format!(
            "# comment\n{h1}  activity-workbench-v0.9.7-windows-x64.zip\n{h2} *dir/fairbench-kit-v0.9.7.zip\n"
        );
        assert_eq!(
            parse_sha256sums_for_file(&body, "activity-workbench-v0.9.7-windows-x64.zip"),
            Some(h1)
        );
        assert_eq!(
            parse_sha256sums_for_file(&body, "fairbench-kit-v0.9.7.zip"),
            Some(h2)
        );
        assert_eq!(parse_sha256sums_for_file(&body, "missing.zip"), None);
    }

    #[test]
    fn validate_official_release_asset_url_accepts_only_official_downloads() {
        assert!(validate_official_release_asset_url(
            "https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/activity-workbench-v0.9.7-windows-x64.zip"
        )
        .is_ok());
        assert!(validate_official_release_asset_url(
            "https://evil.example/DatUub/activity-workbench/releases/download/v0.9.7/app.zip"
        )
        .is_err());
        assert!(validate_official_release_asset_url(
            "https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/../evil.zip"
        )
        .is_err());
        assert!(validate_official_release_asset_url(
            "https://github.com/DatUub/activity-workbench/releases/download/"
        )
        .is_err());
    }

    #[test]
    fn stage_in_place_update_refuses_missing_checksum_and_non_portable_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let info = ReleaseInfo {
            tag_name: "v0.9.7".into(),
            name: None,
            html_url: "https://github.com/DatUub/activity-workbench/releases/tag/v0.9.7".into(),
            published_at: None,
            prerelease: false,
            draft: false,
            windows_zip_url: Some(
                "https://github.com/DatUub/activity-workbench/releases/download/v0.9.7/activity-workbench-v0.9.7-windows-x64.zip"
                    .into(),
            ),
            windows_zip_name: Some("activity-workbench-v0.9.7-windows-x64.zip".into()),
            windows_zip_sha256: None,
            sha256sums_url: None,
        };
        let mut prog = |_: String| {};
        let err = stage_in_place_update(&info, tmp.path(), "0.9.6", &mut prog).unwrap_err();
        assert!(err.contains("portable"), "err={err}");

        let portable = tmp.path().join("portable");
        fs::create_dir_all(portable.join("fairbench-kit")).unwrap();
        fs::write(portable.join("activity-workbench.exe"), b"old").unwrap();
        let err = stage_in_place_update(&info, &portable, "0.9.6", &mut prog).unwrap_err();
        assert!(err.contains("SHA-256 checksum"), "err={err}");

        let cargo_release = tmp.path().join("target").join("release");
        fs::create_dir_all(cargo_release.join("fairbench-kit")).unwrap();
        fs::write(cargo_release.join("activity-workbench.exe"), b"dev").unwrap();
        let err = stage_in_place_update(&info, &cargo_release, "0.9.6", &mut prog).unwrap_err();
        assert!(err.contains("portable"), "err={err}");
    }

    #[cfg(windows)]
    #[test]
    fn apply_update_script_updates_files_and_preserves_user_data() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("install");
        let staging = install.join(".update-staging").join("v0.9.7");
        let source = staging.join("extracted").join("activity-workbench");
        fs::create_dir_all(install.join("fairbench-kit").join("out")).unwrap();
        fs::create_dir_all(install.join("logs")).unwrap();
        fs::create_dir_all(install.join("drafts")).unwrap();
        fs::create_dir_all(install.join("builds")).unwrap();
        fs::create_dir_all(install.join("flights")).unwrap();
        fs::create_dir_all(source.join("fairbench-kit")).unwrap();

        fs::write(install.join("activity-workbench.exe"), b"old-exe").unwrap();
        fs::write(install.join("fairbench-kit/run_fairbench.ps1"), b"old-ps1").unwrap();
        fs::write(install.join("settings.json"), b"{\"keep\":true}").unwrap();
        fs::write(install.join("logs/keep.log"), b"keep-log").unwrap();
        fs::write(install.join("drafts/d1.json"), b"keep-draft").unwrap();
        fs::write(install.join("builds/b1.txt"), b"keep-build").unwrap();
        fs::write(install.join("flights/f1.txt"), b"keep-flight").unwrap();
        fs::write(install.join("fairbench-kit/out/r1.txt"), b"keep-out").unwrap();

        fs::write(source.join("activity-workbench.exe"), b"new-exe").unwrap();
        fs::write(source.join("fairbench-kit/run_fairbench.ps1"), b"new-ps1").unwrap();
        let script = staging.join("apply_update.ps1");
        fs::write(&script, render_apply_update_script()).unwrap();

        let status = Command::new(crate::windows_system32_binary(
            r"WindowsPowerShell\v1.0\powershell.exe",
        ))
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .arg("-ParentPid")
            .arg("0")
            .arg("-SourceDir")
            .arg(&source)
            .arg("-InstallDir")
            .arg(&install)
            .arg("-StagingDir")
            .arg(&staging)
            .arg("-NoRelaunch")
            .status()
            .unwrap();
        assert!(status.success(), "updater failed: {status}");
        assert_eq!(fs::read(install.join("activity-workbench.exe")).unwrap(), b"new-exe");
        assert_eq!(
            fs::read(install.join("fairbench-kit/run_fairbench.ps1")).unwrap(),
            b"new-ps1"
        );
        assert!(!staging.exists(), "staging dir should be cleaned up");
        assert_eq!(fs::read(install.join("settings.json")).unwrap(), b"{\"keep\":true}");
        assert_eq!(fs::read(install.join("logs/keep.log")).unwrap(), b"keep-log");
        assert_eq!(fs::read(install.join("drafts/d1.json")).unwrap(), b"keep-draft");
        assert_eq!(fs::read(install.join("builds/b1.txt")).unwrap(), b"keep-build");
        assert_eq!(fs::read(install.join("flights/f1.txt")).unwrap(), b"keep-flight");
        assert_eq!(fs::read(install.join("fairbench-kit/out/r1.txt")).unwrap(), b"keep-out");
    }
}
