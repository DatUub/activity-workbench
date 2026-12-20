// SPDX-License-Identifier: GPL-3.0-or-later
//! GitHub release update check behind the `check_github_updates` setting.
//!
//! Pure helpers ([`parse_latest_release_json`], [`is_newer_version`]) are
//! unit-testable without network. [`fetch_latest_release`] performs one
//! blocking GET of the GitHub `releases/latest` endpoint with a 15s
//! timeout; callers gate it behind their opt-ins (the UI only calls it
//! when `check_github_updates` and `connect_activity` + transparency are
//! on) and run it off the UI thread. This module never downloads or
//! installs anything — it only reports the latest release's tag and URL.

use std::io::Read;
use std::time::Duration;

/// GitHub API endpoint for the latest published release.
pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/DatUub/activity-workbench/releases/latest";

/// Release page base used to build the fallback URL when GitHub omits
/// `html_url`.
pub const GITHUB_RELEASE_TAG_URL_BASE: &str =
    "https://github.com/DatUub/activity-workbench/releases/tag";

/// Upper bound for the release JSON body read into memory.
const MAX_RELEASE_BODY_BYTES: u64 = 4 * 1024 * 1024;

/// One GitHub release, reduced to the fields the update check needs.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: Option<String>,
    pub html_url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
    pub draft: bool,
}

fn opt_string(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Parse a GitHub `GET /repos/DatUub/activity-workbench/releases/latest`
/// response body.
///
/// Reads `tag_name` (required), `name`, `html_url`, `published_at`,
/// `prerelease` and `draft`. When `html_url` is missing or empty the
/// canonical release URL is synthesized from the tag:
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
}
