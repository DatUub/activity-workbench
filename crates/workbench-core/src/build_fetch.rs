// SPDX-License-Identifier: GPL-3.0-or-later
//! Clone & compile a build straight from its repo.
//!
//! Testers used to have to hand the Workbench a pre-built `game.exe`.
//! This module closes that gap: it fetches the public build list from
//! `activity.wtf`, turns a site build (or a Discord claim) into a
//! [`BuildTarget`], clones the repo under the portable app dir
//! (`<app_data_dir>/builds/<slug>/`), checks out the pinned
//! tag/commit, detects the build system (Cargo / CMake / `.sln`),
//! compiles it, and records the result in `build_ready.json` so a
//! later run reuses the exe instead of rebuilding.
//!
//! All subprocess work goes through the [`CommandRunner`] trait so
//! tests can simulate git/cargo success and failure without network
//! or a real compile. The production runner is [`SystemCommandRunner`].
//!
//! Only `http(s)` repo URLs are accepted, URL credentials are never
//! printed (log lines are redacted), and obvious download links
//! (gofile/fluxer ZIPs, `.zip` files) are rejected with a clear
//! message instead of a confusing git failure.

use crate::claims::RunSpec;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Public site build list endpoint (`{builds: [...]}`).
pub const SITE_BUILDS_URL: &str = "https://activity.wtf/api/builds";

/// How many trailing output lines an error keeps for diagnosis.
pub const COMMAND_TAIL_LINES: usize = 25;

/// One row of the public `activity.wtf` build list, reduced to the
/// fields the Workbench needs to clone & build it. `tag`/`commit`
/// are derived from the raw `fair.integrity.version` string by
/// [`parse_version_info`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SiteBuild {
    pub id: String,
    pub name: String,
    pub author: String,
    pub repo_url: Option<String>,
    pub repo_host: Option<String>,
    pub status: String,
    pub verified: bool,
    pub version_raw: Option<String>,
    pub tag: Option<String>,
    pub commit: Option<String>,
    pub removed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BuildFetchError {
    InvalidRepoUrl(String),
    /// The URL looks like a download link, not a git repository.
    NotGitUrl(String),
    ToolMissing(String),
    CommandFailed {
        command: String,
        tail: String,
    },
    UnsupportedBuildSystem(PathBuf),
    ExeNotFound(PathBuf),
    Io(String),
    Network(String),
    Json(String),
}

impl std::fmt::Display for BuildFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildFetchError::InvalidRepoUrl(m) => write!(f, "invalid repo_url: {m}"),
            BuildFetchError::NotGitUrl(m) => write!(f, "{m}"),
            BuildFetchError::ToolMissing(m) => write!(f, "{m}"),
            BuildFetchError::CommandFailed { command, tail } => {
                write!(f, "command failed: {command}\n--- output tail ---\n{tail}")
            }
            BuildFetchError::UnsupportedBuildSystem(dir) => write!(
                f,
                "unsupported build system (no Cargo.toml/CMakeLists.txt/.sln/.vcxproj/.csproj/meson.build/build.zig/go.mod/Makefile found) in {}",
                dir.display()
            ),
            BuildFetchError::ExeNotFound(dir) => {
                write!(
                    f,
                    "build finished but no game exe was found under {}",
                    dir.display()
                )
            }
            BuildFetchError::Io(m) => write!(f, "io error: {m}"),
            BuildFetchError::Network(m) => write!(f, "network error: {m}"),
            BuildFetchError::Json(m) => write!(f, "json error: {m}"),
        }
    }
}
impl std::error::Error for BuildFetchError {}

/// Split a raw `fair.integrity.version` string into (tag, commit).
///
/// Real shapes seen on activity.wtf:
/// - `v0.3.6 (f0e9a92)` -> tag `v0.3.6`, commit `f0e9a92`
/// - `v1.5.5` -> tag only
/// - `267a2c3` (bare short hash) -> commit only
/// - `v11.5 (release source)` -> tag only (parenthetical is prose)
/// - `v0.3.2-dev (ef095dfc, not pushed yet)` -> tag + commit
/// - `None`/empty -> neither
pub fn parse_version_info(raw: Option<&str>) -> (Option<String>, Option<String>) {
    let raw = match raw {
        Some(r) => r.trim(),
        None => return (None, None),
    };
    if raw.is_empty() {
        return (None, None);
    }
    let (head, paren) = match raw.find('(') {
        Some(idx) => {
            let inside = &raw[idx + 1..];
            let inside = inside.strip_suffix(')').unwrap_or(inside).trim();
            (&raw[..idx], Some(inside))
        }
        None => (raw, None),
    };
    let head_token = head.trim().split_whitespace().next().unwrap_or("").trim();
    let paren_token = paren
        .and_then(|p| p.split([',', ' ', '\t']).find(|t| !t.trim().is_empty()))
        .map(|t| t.trim().to_string());
    let paren_commit = paren_token.filter(|t| is_hex_shorthand(t));

    if is_hex_shorthand(head_token) {
        // Bare commit hash, e.g. `267a2c3`.
        (None, paren_commit.or_else(|| Some(head_token.to_string())))
    } else if head_token.is_empty() {
        (None, paren_commit)
    } else {
        (Some(head_token.to_string()), paren_commit)
    }
}

fn is_hex_shorthand(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn opt_str_field(obj: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Parse a `{builds: [...]}` response body into typed rows. Tolerant
/// of missing optional fields (a build may have no `repoUrl`, no
/// `fair.integrity.version`, or a `removedAt` timestamp).
pub fn parse_site_builds(body: &str) -> Result<Vec<SiteBuild>, BuildFetchError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| BuildFetchError::Json(e.to_string()))?;
    let builds = value
        .get("builds")
        .and_then(|v| v.as_array())
        .ok_or_else(|| BuildFetchError::Json("response missing \"builds\" array".to_string()))?;
    Ok(builds.iter().map(parse_site_build_value).collect())
}

fn parse_site_build_value(v: &serde_json::Value) -> SiteBuild {
    let empty = serde_json::Map::new();
    let obj = v.as_object().unwrap_or(&empty);
    let version_raw = obj
        .get("fair")
        .and_then(|f| f.get("integrity"))
        .and_then(|i| i.get("version"))
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (tag, commit) = parse_version_info(version_raw.as_deref());
    SiteBuild {
        id: opt_str_field(obj, "id").unwrap_or_default(),
        name: opt_str_field(obj, "name").unwrap_or_default(),
        author: opt_str_field(obj, "author").unwrap_or_default(),
        repo_url: opt_str_field(obj, "repoUrl"),
        repo_host: opt_str_field(obj, "repoHost"),
        status: opt_str_field(obj, "status").unwrap_or_default(),
        verified: obj
            .get("verified")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        version_raw,
        tag,
        commit,
        removed: opt_str_field(obj, "removedAt").is_some(),
    }
}

/// Fetch the public site build list with a 20s timeout. This is a
/// public, unauthenticated endpoint on a different host than the
/// tester-bot API, so callers gate it themselves (the UI only calls
/// it under the same Connect + transparency opt-ins as every other
/// network call).
pub fn fetch_site_builds() -> Result<Vec<SiteBuild>, BuildFetchError> {
    fetch_site_builds_from(SITE_BUILDS_URL)
}

pub fn fetch_site_builds_from(url: &str) -> Result<Vec<SiteBuild>, BuildFetchError> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    match agent.get(url).call() {
        Ok(resp) => {
            let mut buf: Vec<u8> = Vec::new();
            resp.into_reader()
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut buf)
                .map_err(|e| BuildFetchError::Network(e.to_string()))?;
            if buf.len() > 4 * 1024 * 1024 {
                return Err(BuildFetchError::Network(
                    "site builds response exceeds maximum size".to_string(),
                ));
            }
            parse_site_builds(&String::from_utf8_lossy(&buf))
        }
        Err(ureq::Error::Status(status, resp)) => {
            let mut buf: Vec<u8> = Vec::new();
            let _ = resp.into_reader().take(64 * 1024).read_to_end(&mut buf);
            Err(BuildFetchError::Network(format!(
                "HTTP {status}: {}",
                String::from_utf8_lossy(&buf).trim()
            )))
        }
        Err(e) => Err(BuildFetchError::Network(e.to_string())),
    }
}

/// Short picker label for a site build, e.g. `#mothercore (v0.3.6)`.
pub fn site_build_label(b: &SiteBuild) -> String {
    let id = if b.id.trim().is_empty() {
        b.name.trim()
    } else {
        b.id.trim()
    };
    match (&b.tag, &b.commit) {
        (Some(tag), _) => format!("#{id} ({tag})"),
        (None, Some(commit)) => format!("#{id} ({commit})"),
        _ => format!("#{id}"),
    }
}

/// What to clone & build: one repo at one optional tag/commit.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildTarget {
    pub site_id: Option<String>,
    pub name: String,
    pub repo_url: String,
    pub version: Option<String>,
    pub commit: Option<String>,
}

impl BuildTarget {
    pub fn from_site_build(b: &SiteBuild) -> Option<Self> {
        let repo_url = b.repo_url.as_deref()?.trim().to_string();
        if repo_url.is_empty() {
            return None;
        }
        Some(BuildTarget {
            site_id: Some(b.id.clone()).filter(|s| !s.trim().is_empty()),
            name: {
                let n = b.name.trim();
                if n.is_empty() {
                    b.id.clone()
                } else {
                    n.to_string()
                }
            },
            repo_url,
            version: b.tag.clone(),
            commit: b.commit.clone(),
        })
    }

    /// Synthesize a target from a Discord claim alone (snapshot
    /// tag/commit pin the checkout).
    pub fn from_run_spec(spec: &RunSpec) -> Option<Self> {
        let repo_url = spec.repo_url.trim().to_string();
        if repo_url.is_empty() {
            return None;
        }
        let name = match (spec.owner.trim(), spec.repo.trim()) {
            ("", "") => spec.repo_url.clone(),
            (owner, "") => owner.to_string(),
            ("", repo) => repo.to_string(),
            (owner, repo) => format!("{owner}/{repo}"),
        };
        Some(BuildTarget {
            site_id: None,
            name,
            repo_url,
            version: Some(spec.snapshot_tag.trim().to_string()).filter(|s| !s.is_empty()),
            commit: Some(spec.snapshot_commit.trim().to_string()).filter(|s| !s.is_empty()),
        })
    }
}

/// Normalize a repo URL for equality matching (case, trailing `/`,
/// trailing `.git`).
pub fn normalize_repo_url(url: &str) -> String {
    let mut s = canonical_clone_url(url).to_ascii_lowercase();
    while s.ends_with('/') {
        s.pop();
    }
    if let Some(stripped) = s.strip_suffix(".git") {
        s = stripped.to_string();
    }
    s
}

/// Strip web-view suffixes (`/releases`, `/tags`, `/tree/...`, `/blob/...`,
/// `/src/branch/...`, `/src/commit/...`, `/commits/...`) so `git clone`
/// targets the repository root instead of a web listing page.
pub fn canonical_clone_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let Some(scheme_end) = trimmed.find("://") else {
        return trimmed.to_string();
    };
    let after_scheme = &trimmed[scheme_end + 3..];
    let Some(slash_idx) = after_scheme.find('/') else {
        return trimmed.to_string();
    };
    let origin = &trimmed[..scheme_end + 3 + slash_idx];
    let path = &after_scheme[slash_idx + 1..];
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        return trimmed.to_string();
    }
    let head = parts[2].to_ascii_lowercase();
    // Preserve /releases/download/... untouched so download rejection still catches it.
    if head == "releases"
        && parts
            .get(3)
            .is_some_and(|p| p.eq_ignore_ascii_case("download"))
    {
        return trimmed.to_string();
    }
    let strip = matches!(
        head.as_str(),
        "releases" | "release" | "tags" | "tag" | "tree" | "blob" | "commits" | "commit"
    ) || (head == "src"
        && parts
            .get(3)
            .is_some_and(|p| matches!(p.to_ascii_lowercase().as_str(), "branch" | "commit" | "tag")));
    if strip {
        format!("{origin}/{}/{}", parts[0], parts[1])
    } else {
        trimmed.to_string()
    }
}

/// Find the site build whose repo matches `url` (normalized).
pub fn site_build_for_repo_url<'a>(builds: &'a [SiteBuild], url: &str) -> Option<&'a SiteBuild> {
    let needle = normalize_repo_url(url);
    if needle.is_empty() {
        return None;
    }
    builds
        .iter()
        .find(|b| b.repo_url.as_deref().map(normalize_repo_url).as_deref() == Some(needle.as_str()))
}

/// Build target for a claim: the matching site build when one is
/// listed, retaining the claim snapshot even if the site moved on, otherwise a
/// target synthesized from the claim's own owner/repo/snapshot.
/// `None` when the claim carries no repo_url.
pub fn build_target_for_spec(spec: &RunSpec, site_builds: &[SiteBuild]) -> Option<BuildTarget> {
    if let Some(site) = site_build_for_repo_url(site_builds, &spec.repo_url) {
        if let Some(mut t) = BuildTarget::from_site_build(site) {
            // Site metadata may have advanced since the tester claimed this run.
            if let Some(pin) = BuildTarget::from_run_spec(spec) {
                if pin.version.is_some() || pin.commit.is_some() {
                    t.version = pin.version;
                    t.commit = pin.commit;
                }
            }
            return Some(t);
        }
    }
    BuildTarget::from_run_spec(spec)
}

/// Sanitize one slug component: keep `[A-Za-z0-9._-]`, map everything
/// else to `-`, collapse repeats, trim separators from the ends.
pub fn sanitize_slug(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
            out.push(c);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches(['-', '.', '_']).to_string();
    let truncated: String = trimmed.chars().take(80).collect();
    let truncated = truncated.trim_matches(['-', '.', '_']).to_string();
    if truncated.is_empty() {
        "build".to_string()
    } else {
        truncated
    }
}

fn owner_repo_from_url(url: &str) -> Option<String> {
    let canonical = canonical_clone_url(url);
    // Drop scheme + host, then take the last two path segments.
    let path_part = canonical
        .split("://")
        .nth(1)
        .unwrap_or(&canonical)
        .split('/')
        .skip(1)
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>();
    if path_part.is_empty() {
        return None;
    }
    let take = &path_part[path_part.len().saturating_sub(2)..];
    let joined = take
        .iter()
        .map(|s| s.strip_suffix(".git").unwrap_or(s))
        .collect::<Vec<_>>()
        .join("-");
    if joined.trim().is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Directory slug for a target: site id (or owner-repo) plus `-` and
/// the short commit (first 7 chars) or sanitized tag.
pub fn build_slug(target: &BuildTarget) -> String {
    let base_raw = target
        .site_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| owner_repo_from_url(target.repo_url.trim()))
        .unwrap_or_else(|| target.name.clone());
    let base = sanitize_slug(&base_raw);
    let suffix = target
        .commit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|c| sanitize_slug(&c.chars().take(7).collect::<String>()))
        .or_else(|| {
            target
                .version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(sanitize_slug)
        });
    match suffix {
        Some(s) if !s.is_empty() && s != base => format!("{base}-{s}"),
        _ => base,
    }
}

/// `<base>/builds/<slug>/` — builds live inside the portable folder.
pub fn build_dir_for(base_dir: &Path, target: &BuildTarget) -> PathBuf {
    base_dir.join("builds").join(build_slug(target))
}

/// Validate a repo URL for cloning: http(s) only, no whitespace or
/// control characters, non-empty host. Returns the trimmed URL.
pub fn validate_repo_url(url: &str) -> Result<String, BuildFetchError> {
    let url = url.trim().to_string();
    let lower = url.to_ascii_lowercase();
    let rest: &str = if lower.starts_with("https://") {
        &url["https://".len()..]
    } else if lower.starts_with("http://") {
        &url["http://".len()..]
    } else {
        return Err(BuildFetchError::InvalidRepoUrl(format!(
            "only http(s) repo URLs can be cloned, got: {}",
            redact_url(&url)
        )));
    };
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(BuildFetchError::InvalidRepoUrl(
            "repo_url is empty or contains whitespace".to_string(),
        ));
    }
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') && host.trim_matches(':').is_empty() {
        return Err(BuildFetchError::InvalidRepoUrl(format!(
            "repo_url has no host: {}",
            redact_url(&url)
        )));
    }
    Ok(url)
}

/// Replace any `user:password@` userinfo in a URL with `***` so log
/// lines never carry credentials.
pub fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let authority_start = scheme_end + 3;
    let authority_end = url[authority_start..]
        .find('/')
        .map(|i| authority_start + i)
        .unwrap_or(url.len());
    let authority = &url[authority_start..authority_end];
    match authority.rfind('@') {
        Some(at) => {
            format!("{}***@{}", &url[..authority_start], &authority[at + 1..])
                + &url[authority_end..]
        }
        None => url.to_string(),
    }
}

/// True for URLs that are plainly file downloads rather than git
/// repositories (gofile/fluxer links, `.zip`/`.7z` archives).
pub fn is_obvious_download_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let host = lower
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("");
    if host.contains("gofile.io") || host.contains("fluxerusercontent.com") {
        return true;
    }
    let path = lower.split(['?', '#']).next().unwrap_or("");
    path.ends_with(".zip")
        || path.ends_with(".7z")
        || path.ends_with(".tar.gz")
        || path.ends_with(".tgz")
}

/// Record written after a successful compile (`build_ready.json`
/// inside the build dir). `exe` is relative to the build dir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildReadyMarker {
    /// Older versions could write the requested pin after a failed checkout.
    #[serde(default)]
    pub strict_checkout: bool,
    pub site_id: Option<String>,
    pub repo_url: String,
    pub commit: Option<String>,
    pub tag: Option<String>,
    pub exe: String,
    pub built_at: String,
    pub tool: String,
}

pub fn read_build_ready_marker(dir: &Path) -> Option<BuildReadyMarker> {
    let text = std::fs::read_to_string(dir.join("build_ready.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn marker_matches_target(marker: &BuildReadyMarker, target: &BuildTarget) -> bool {
    if !marker.strict_checkout && (target.commit.is_some() || target.version.is_some()) {
        return false;
    }
    if normalize_repo_url(&marker.repo_url) != normalize_repo_url(&target.repo_url) {
        return false;
    }
    match (&marker.commit, &target.commit) {
        (Some(m), Some(t)) => {
            let (m, t) = (m.trim().to_ascii_lowercase(), t.trim().to_ascii_lowercase());
            !m.is_empty() && !t.is_empty() && (m.starts_with(&t) || t.starts_with(&m))
        }
        (None, Some(_)) => false,
        (_, None) => target.version.is_none() || marker.tag == target.version,
    }
}

fn is_tequila(target: &BuildTarget) -> bool {
    normalize_repo_url(&target.repo_url) == "https://github.com/recompdev/tequila"
}

fn ready_exe_in_dir(dir: &Path, target: &BuildTarget) -> Option<PathBuf> {
    let marker = read_build_ready_marker(dir)?;
    if !marker_matches_target(&marker, target) {
        return None;
    }
    // Older clients could cache a helper instead of the engine.
    if is_tequila(target) && Path::new(&marker.exe) != Path::new("target/release/tequila.exe") {
        return None;
    }
    if marker.exe.trim().is_empty() {
        return None;
    }
    if Path::new(&marker.exe).components().any(|part| !matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
        return None;
    }
    let exe = dir.join(&marker.exe);
    if exe.is_file() {
        Some(exe)
    } else {
        None
    }
}

/// The ready exe for `target` under `base_dir`, if a previous
/// compile left a `build_ready.json` whose exe still exists (and
/// still pins the same commit).
pub fn ready_exe_for_target(base_dir: &Path, target: &BuildTarget) -> Option<PathBuf> {
    ready_exe_in_dir(&build_dir_for(base_dir, target), target)
}

#[derive(Debug, Clone, PartialEq)]
pub enum BuildSystem {
    Cargo,
    CMake,
    Solution(PathBuf),
    MsBuildProject(PathBuf),
    Meson,
    Zig,
    Go,
    Make,
}

impl BuildSystem {
    pub fn tool_name(&self) -> &'static str {
        match self {
            BuildSystem::Cargo => "cargo",
            BuildSystem::CMake => "cmake",
            BuildSystem::Solution(_) => "msbuild",
            BuildSystem::MsBuildProject(p) => {
                if p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("csproj"))
                {
                    "dotnet"
                } else {
                    "msbuild"
                }
            }
            BuildSystem::Meson => "meson",
            BuildSystem::Zig => "zig",
            BuildSystem::Go => "go",
            BuildSystem::Make => "make",
        }
    }
}

fn detect_build_system_at(dir: &Path) -> Option<BuildSystem> {
    if dir.join("Cargo.toml").is_file() {
        return Some(BuildSystem::Cargo);
    }
    if dir.join("CMakeLists.txt").is_file() {
        return Some(BuildSystem::CMake);
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        if let Some(first_sln) = files.iter().find(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sln"))
        }) {
            return Some(BuildSystem::Solution(first_sln.clone()));
        }
        if dir.join("meson.build").is_file() {
            return Some(BuildSystem::Meson);
        }
        if dir.join("build.zig").is_file() {
            return Some(BuildSystem::Zig);
        }
        if dir.join("go.mod").is_file() {
            return Some(BuildSystem::Go);
        }
        if let Some(first_proj) = files.iter().find(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("vcxproj") || e.eq_ignore_ascii_case("csproj"))
        }) {
            return Some(BuildSystem::MsBuildProject(first_proj.clone()));
        }
    } else {
        if dir.join("meson.build").is_file() {
            return Some(BuildSystem::Meson);
        }
        if dir.join("build.zig").is_file() {
            return Some(BuildSystem::Zig);
        }
        if dir.join("go.mod").is_file() {
            return Some(BuildSystem::Go);
        }
    }
    if dir.join("Makefile").is_file() || dir.join("makefile").is_file() {
        return Some(BuildSystem::Make);
    }
    None
}

/// Detect the build system at a repo root, falling back to immediate
/// non-hidden subdirectories sorted deterministically.
pub fn detect_build_system_with_root(dir: &Path) -> Result<(BuildSystem, PathBuf), BuildFetchError> {
    if let Some(sys) = detect_build_system_at(dir) {
        return Ok((sys, dir.to_path_buf()));
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with('.'))
            })
            .collect();
        subdirs.sort();
        for sub in subdirs {
            if let Some(sys) = detect_build_system_at(&sub) {
                return Ok((sys, sub));
            }
        }
    }
    Err(BuildFetchError::UnsupportedBuildSystem(dir.to_path_buf()))
}

/// Detect the build system at a repo root (or 1-level subdirectory).
pub fn detect_build_system(dir: &Path) -> Result<BuildSystem, BuildFetchError> {
    detect_build_system_with_root(dir).map(|(sys, _)| sys)
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandResult {
    pub success: bool,
    pub exit_code: Option<i32>,
    /// Last [`COMMAND_TAIL_LINES`] output lines (stdout+stderr).
    pub tail: Vec<String>,
}

/// Runs external tools (`git`, `cargo`, …) and streams their output
/// line by line. `Err` from [`CommandRunner::run`] means the process
/// could not be spawned at all (e.g. tool missing); a non-zero exit
/// is `Ok(CommandResult { success: false, .. })`.
pub trait CommandRunner {
    fn which(&self, program: &str) -> bool;
    fn run(
        &mut self,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        on_line: &mut dyn FnMut(String),
    ) -> Result<CommandResult, String>;
}

/// Production [`CommandRunner`] over `std::process::Command`.
/// On Windows every child gets `CREATE_NO_WINDOW` so no console
/// window pops up behind the GUI.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemCommandRunner;

impl SystemCommandRunner {
    pub fn new() -> Self {
        Self
    }
}

fn tool_candidate_names(program: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        let mut names = vec![program.to_string()];
        for ext in [".exe", ".cmd", ".bat"] {
            let cand = format!("{program}{ext}");
            if !names.contains(&cand) {
                names.push(cand);
            }
        }
        names
    }
    #[cfg(not(windows))]
    {
        vec![program.to_string()]
    }
}

impl CommandRunner for SystemCommandRunner {
    fn which(&self, program: &str) -> bool {
        let names = tool_candidate_names(program);
        // Direct path (contains a separator): check it as-is.
        if program.contains('/') || program.contains('\\') {
            return names.iter().any(|n| Path::new(n).exists());
        }
        let Some(path_var) = std::env::var_os("PATH") else {
            return false;
        };
        for dir in std::env::split_paths(&path_var) {
            for name in &names {
                if dir.join(name).exists() {
                    return true;
                }
            }
        }
        false
    }

    fn run(
        &mut self,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        on_line: &mut dyn FnMut(String),
    ) -> Result<CommandResult, String> {
        let mut collected: VecDeque<String> = VecDeque::new();
        let forward =
            |line: String, on_line: &mut dyn FnMut(String), collected: &mut VecDeque<String>| {
                let line = line.trim_end_matches(['\r', '\n']).to_string();
                collected.push_back(line.clone());
                while collected.len() > 200 {
                    collected.pop_front();
                }
                on_line(line);
            };

        let mut cmd = Command::new(program);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to run {program}: {e}"))?;

        // Drain stderr on a thread into a channel; stdout is read on
        // this thread. Both forward to the callback in arrival order
        // (approximately, per stream).
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let stderr_thread = child.stderr.take().map(|stderr| {
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    match line {
                        Ok(l) => {
                            if tx.send(l).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            })
        });
        if let Some(stdout) = child.stdout.take() {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(l) => forward(l, on_line, &mut collected),
                    Err(_) => break,
                }
            }
        }
        for line in rx {
            forward(line, on_line, &mut collected);
        }
        if let Some(thread) = stderr_thread {
            let _ = thread.join();
        }
        let status = child
            .wait()
            .map_err(|e| format!("failed to wait for {program}: {e}"))?;
        let tail: Vec<String> = collected
            .iter()
            .skip(collected.len().saturating_sub(COMMAND_TAIL_LINES))
            .cloned()
            .collect();
        Ok(CommandResult {
            success: status.success(),
            exit_code: status.code(),
            tail,
        })
    }
}

fn tool_missing_message(program: &str) -> String {
    match program {
        "git" => {
            "git not found on PATH — install Git for Windows (https://git-scm.com/download/win) \
             and reopen the Workbench so PATH refreshes"
                .to_string()
        }
        "cargo" => "cargo not found on PATH — install Rust with rustup (https://rustup.rs), \
             then reopen the Workbench. Builds with a rust-toolchain.toml will \
             fetch the pinned toolchain automatically on first build"
            .to_string(),
        "cmake" => "cmake not found on PATH — install CMake (https://cmake.org/download/) \
             and reopen the Workbench so PATH refreshes"
            .to_string(),
        "msbuild" => "msbuild not found on PATH — install the Visual Studio Build Tools \
             (\"Desktop development with C++\" includes MSBuild) and reopen the Workbench"
            .to_string(),
        "dotnet" => "dotnet not found on PATH — install the .NET SDK (https://dotnet.microsoft.com) \
             and reopen the Workbench so PATH refreshes"
            .to_string(),
        "meson" => "meson not found on PATH — install Meson + Ninja and reopen the Workbench"
            .to_string(),
        "zig" => "zig not found on PATH — install Zig (https://ziglang.org/download/) and reopen the Workbench"
            .to_string(),
        "go" => "go not found on PATH — install Go (https://go.dev/dl/) and reopen the Workbench"
            .to_string(),
        "make" => "make not found on PATH — install GNU Make and reopen the Workbench"
            .to_string(),
        other => format!("{other} not found on PATH"),
    }
}

fn redact_command(program: &str, args: &[String], raw_url: &str, redacted_url: &str) -> String {
    let joined = format!("{} {}", program, args.join(" "));
    if !raw_url.is_empty() && raw_url != redacted_url {
        joined.replace(raw_url, redacted_url)
    } else {
        joined
    }
}

fn run_step(
    runner: &mut dyn CommandRunner,
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<CommandResult, BuildFetchError> {
    let raw_url = target.repo_url.trim().to_string();
    let redacted_url = redact_url(&raw_url);
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let mut wrapped = |line: String| {
        let line = if !raw_url.is_empty() && raw_url != redacted_url {
            line.replace(&raw_url, &redacted_url)
        } else {
            line
        };
        on_line(line);
    };
    match runner.run(program, &arg_refs, cwd, &mut wrapped) {
        Ok(result) => Ok(result),
        Err(spawn_err) => {
            if matches!(
                program,
                "git" | "cargo" | "cmake" | "msbuild" | "dotnet" | "meson" | "zig" | "go" | "make"
            ) {
                Err(BuildFetchError::ToolMissing(tool_missing_message(program)))
            } else {
                Err(BuildFetchError::Io(spawn_err))
            }
        }
    }
}

fn command_failed(
    program: &str,
    args: &[String],
    target: &BuildTarget,
    result: &CommandResult,
) -> BuildFetchError {
    BuildFetchError::CommandFailed {
        command: redact_command(
            program,
            args,
            target.repo_url.trim(),
            &redact_url(target.repo_url.trim()),
        ),
        tail: if result.tail.is_empty() {
            "(no output)".to_string()
        } else {
            result.tail.join("\n")
        },
    }
}

fn run_ok(
    runner: &mut dyn CommandRunner,
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<CommandResult, BuildFetchError> {
    let result = run_step(runner, program, args, cwd, target, on_line)?;
    if result.success {
        Ok(result)
    } else {
        Err(command_failed(program, args, target, &result))
    }
}

/// Checkout `ref_name` in `dir`, deepening the clone and retrying as
/// needed. A failed checkout stops the build before compilation.
fn checkout_ref(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    ref_name: &str,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<(), BuildFetchError> {
    let dir_s = dir.to_string_lossy().into_owned();
    if ref_name.is_empty() || ref_name.starts_with('-') || ref_name.chars().any(char::is_control) {
        return Err(BuildFetchError::CommandFailed { command: "git checkout".into(), tail: "Invalid revision".into() });
    }
    for stage in 0..3 {
        match stage {
            1 => {
                on_line("fetch: git fetch --all --tags --prune".to_string());
                let args: Vec<String> = ["-C", &dir_s, "fetch", "--all", "--tags", "--prune"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                let _ = run_step(runner, "git", &args, None, target, on_line);
            }
            2 => {
                on_line("fetch: git fetch --unshallow --all --tags --prune".to_string());
                let args: Vec<String> = [
                    "-C",
                    &dir_s,
                    "fetch",
                    "--unshallow",
                    "--all",
                    "--tags",
                    "--prune",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect();
                let _ = run_step(runner, "git", &args, None, target, on_line);
            }
            _ => {}
        }
        on_line(format!("checkout: git checkout {ref_name}"));
        let args: Vec<String> = ["-C", &dir_s, "checkout", "--detach", ref_name, "--"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let result = run_step(runner, "git", &args, None, target, on_line)?;
        if result.success {
            return Ok(());
        }
        on_line(format!(
            "warning: checkout of {ref_name} failed (exit {:?}){}",
            result.exit_code,
            result
                .tail
                .last()
                .map(|l| format!(": {l}"))
                .unwrap_or_default()
        ));
    }
    Err(BuildFetchError::CommandFailed {
        command: format!("git checkout {ref_name}"),
        tail: "Assigned revision unavailable. Stopped before compiling a different revision.".into(),
    })
}

fn is_exe_candidate(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => ext.eq_ignore_ascii_case("exe"),
        None => !cfg!(windows),
    }
}

fn walk_files(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    fn rec(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
        if depth > max_depth {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if path.is_dir() {
                if name.starts_with('.') || name == "obj" {
                    continue;
                }
                rec(&path, depth + 1, max_depth, out);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    rec(root, 0, max_depth, &mut out);
    out
}

fn collect_exe_candidates(dir: &Path, system: &BuildSystem) -> Vec<PathBuf> {
    match system {
        BuildSystem::Cargo => {
            // Direct children of target/release only — deps/, build
            // scripts and .d/.pdb sidecars live elsewhere or carry
            // other extensions.
            match std::fs::read_dir(dir.join("target").join("release")) {
                Ok(entries) => {
                    let mut v: Vec<PathBuf> = entries
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| is_exe_candidate(p))
                        .collect();
                    v.sort();
                    v
                }
                Err(_) => Vec::new(),
            }
        }
        BuildSystem::CMake | BuildSystem::Meson => {
            let mut v: Vec<PathBuf> = walk_files(&dir.join("build"), 4)
                .into_iter()
                .filter(|p| is_exe_candidate(p))
                .collect();
            if let Ok(entries) = std::fs::read_dir(dir) {
                v.extend(
                    entries
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| is_exe_candidate(p)),
                );
            }
            v.sort();
            v
        }
        BuildSystem::Zig => {
            let mut v: Vec<PathBuf> = walk_files(&dir.join("zig-out").join("bin"), 3)
                .into_iter()
                .filter(|p| is_exe_candidate(p))
                .collect();
            v.sort();
            v
        }
        BuildSystem::Go | BuildSystem::Make => {
            let mut v: Vec<PathBuf> = walk_files(dir, 3)
                .into_iter()
                .filter(|p| is_exe_candidate(p))
                .collect();
            v.sort();
            v
        }
        BuildSystem::Solution(_) | BuildSystem::MsBuildProject(_) => walk_files(dir, 5)
            .into_iter()
            .filter(|p| {
                if !is_exe_candidate(p) {
                    return false;
                }
                p.parent() == Some(dir)
                    || p.components()
                        .any(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase() == "release")
            })
            .collect(),
    }
}

fn is_excluded_exe_stem(stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    const SUBSTRINGS: [&str; 16] = [
        "launcher",
        "setup",
        "updater",
        "crash",
        "helper",
        "build-script",
        "build_script",
        "uninstall",
        "installer",
        "modman",
        "mod-manager",
        "mod_manager",
        "xeleration",
        "gimzzylarp",
        "vesperlauncher",
        "larpneo",
    ];
    if SUBSTRINGS.iter().any(|t| s.contains(t)) {
        return true;
    }
    let tokens: Vec<&str> = s
        .split(['-', '_', '.', ' '])
        .filter(|t| !t.is_empty())
        .collect();
    tokens.iter().any(|t| {
        matches!(
            *t,
            "cli"
                | "tool"
                | "tools"
                | "test"
                | "tests"
                | "example"
                | "examples"
                | "dep"
                | "deps"
                | "mods"
                | "gui"
                | "overlay"
                | "bench"
                | "benchmark"
        )
    })
}

fn exe_name_score(stem: &str, target: &BuildTarget) -> i32 {
    let s = stem.to_ascii_lowercase();
    let canonical = canonical_clone_url(&target.repo_url);
    let last_seg = canonical
        .trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    let repo_segment = last_seg.strip_suffix(".git").unwrap_or(last_seg).to_string();
    let needles = [
        target.site_id.clone().unwrap_or_default(),
        target.name.clone(),
        repo_segment,
    ];
    for needle in &needles {
        let n = needle.trim().to_ascii_lowercase();
        if n.is_empty() {
            continue;
        }
        if s == n {
            return 100;
        }
        if s.contains(&n) {
            return 60;
        }
    }
    let stem_tokens: Vec<&str> = s.split(['-', '_', '.']).collect();
    for needle in &needles {
        for token in needle
            .trim()
            .to_ascii_lowercase()
            .split(['-', '_', '/', '.'])
        {
            if token.len() >= 3 && stem_tokens.contains(&token) {
                return 40;
            }
        }
    }
    0
}

/// Pick the game exe among build outputs: launcher/setup/updater/
/// crash/helper/test/tool-shaped names are excluded, then the
/// candidate whose stem best matches the site id / name / repo wins
/// (ties: shallowest path, then lexicographic — deterministic).
pub fn pick_best_exe(candidates: &[PathBuf], target: &BuildTarget) -> Option<PathBuf> {
    let mut scored: Vec<(i32, usize, PathBuf)> = candidates
        .iter()
        .filter(|p| p.is_file())
        .filter(|p| {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            !is_excluded_exe_stem(&stem)
        })
        .map(|p| {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            (
                exe_name_score(&stem, target),
                p.components().count(),
                p.clone(),
            )
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    scored.into_iter().next().map(|(_, _, p)| p)
}

/// Locate the built game exe for `system` under `dir`.
pub fn find_built_exe(dir: &Path, system: &BuildSystem, target: &BuildTarget) -> Option<PathBuf> {
    let candidates = collect_exe_candidates(dir, system);
    pick_best_exe(&candidates, target)
}

fn build_with_cargo(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("cargo") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("cargo")));
    }
    // The official Tequila workspace also builds tools and a mod manager.
    // Select the engine binary explicitly, including when stale tools exist.
    if is_tequila(target) {
        let args = ["build", "--release", "--locked", "-p", "larp", "--bin", "tequila"]
            .map(str::to_owned);
        on_line(format!("build: cargo {}", args.join(" ")));
        let result = run_step(runner, "cargo", &args, Some(dir), target, on_line)?;
        if !result.success {
            return Err(command_failed("cargo", &args, target, &result));
        }
        let exe = dir.join("target/release/tequila.exe");
        return if exe.is_file() {
            Ok(exe)
        } else {
            Err(BuildFetchError::ExeNotFound(exe))
        };
    }
    // Real builds (mothercore/vodka/clancy-larp) are virtual
    // workspaces with members `crates/*` + `apps/*` and no
    // `default-members`, where plain `cargo build --release`
    // already builds every member including the game bin. The
    // `--workspace` retry covers repos that do pin
    // `default-members` to libraries, or single crates where the
    // plain build left no exe in target/release.
    let attempts: [Vec<String>; 2] = [
        vec!["build".to_string(), "--release".to_string()],
        vec![
            "build".to_string(),
            "--release".to_string(),
            "--workspace".to_string(),
        ],
    ];
    let mut last_failure: Option<BuildFetchError> = None;
    for (i, args) in attempts.iter().enumerate() {
        if i == 1 {
            on_line("build: retrying with cargo build --release --workspace".to_string());
        } else {
            on_line("build: cargo build --release".to_string());
        }
        let result = run_step(runner, "cargo", args, Some(dir), target, on_line)?;
        if result.success {
            if let Some(exe) = find_built_exe(dir, &BuildSystem::Cargo, target) {
                return Ok(exe);
            }
            on_line(
                "build: cargo build finished but no game exe found in target/release yet"
                    .to_string(),
            );
        } else {
            on_line(format!(
                "build: cargo build failed (exit {:?})",
                result.exit_code
            ));
            last_failure = Some(command_failed("cargo", args, target, &result));
        }
    }
    match last_failure {
        Some(e) => Err(e),
        None => Err(BuildFetchError::ExeNotFound(
            dir.join("target").join("release"),
        )),
    }
}

fn build_with_cmake(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("cmake") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("cmake")));
    }
    on_line("build: cmake -S . -B build -DCMAKE_BUILD_TYPE=Release".to_string());
    let configure: Vec<String> = ["-S", ".", "-B", "build", "-DCMAKE_BUILD_TYPE=Release"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_ok(runner, "cmake", &configure, Some(dir), target, on_line)?;
    on_line("build: cmake --build build --config Release".to_string());
    let build: Vec<String> = ["--build", "build", "--config", "Release"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_ok(runner, "cmake", &build, Some(dir), target, on_line)?;
    find_built_exe(dir, &BuildSystem::CMake, target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.join("build")))
}

fn build_with_msbuild(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    sln: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("msbuild") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message(
            "msbuild",
        )));
    }
    let sln_name = sln
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| sln.to_string_lossy().into_owned());
    on_line(format!(
        "build: msbuild {sln_name} /p:Configuration=Release /m"
    ));
    let args: Vec<String> = [sln_name.as_str(), "/p:Configuration=Release", "/m"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_ok(runner, "msbuild", &args, Some(dir), target, on_line)?;
    find_built_exe(dir, &BuildSystem::Solution(sln.to_path_buf()), target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.to_path_buf()))
}

fn build_with_msbuild_project(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    project: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    let is_csproj = project
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csproj"));
    let name = project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| project.to_string_lossy().into_owned());
    if is_csproj {
        if !runner.which("dotnet") {
            return Err(BuildFetchError::ToolMissing(tool_missing_message("dotnet")));
        }
        on_line(format!("build: dotnet build {name} -c Release --nologo"));
        let args: Vec<String> = ["build", name.as_str(), "-c", "Release", "--nologo"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        run_ok(runner, "dotnet", &args, Some(dir), target, on_line)?;
    } else {
        if !runner.which("msbuild") {
            return Err(BuildFetchError::ToolMissing(tool_missing_message("msbuild")));
        }
        on_line(format!("build: msbuild {name} /p:Configuration=Release /m"));
        let args: Vec<String> = [name.as_str(), "/p:Configuration=Release", "/m"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        run_ok(runner, "msbuild", &args, Some(dir), target, on_line)?;
    }
    find_built_exe(dir, &BuildSystem::MsBuildProject(project.to_path_buf()), target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.to_path_buf()))
}

fn build_with_meson(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("meson") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("meson")));
    }
    on_line("build: meson setup build --buildtype=release".to_string());
    let setup: Vec<String> = ["setup", "build", "--buildtype=release"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_ok(runner, "meson", &setup, Some(dir), target, on_line)?;
    on_line("build: meson compile -C build".to_string());
    let compile: Vec<String> = ["compile", "-C", "build"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_ok(runner, "meson", &compile, Some(dir), target, on_line)?;
    find_built_exe(dir, &BuildSystem::Meson, target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.join("build")))
}

fn build_with_zig(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("zig") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("zig")));
    }
    on_line("build: zig build -Doptimize=ReleaseFast".to_string());
    let args: Vec<String> = ["build", "-Doptimize=ReleaseFast"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_ok(runner, "zig", &args, Some(dir), target, on_line)?;
    find_built_exe(dir, &BuildSystem::Zig, target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.join("zig-out").join("bin")))
}

fn build_with_go(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("go") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("go")));
    }
    on_line("build: go build ./...".to_string());
    let args: Vec<String> = ["build", "./..."].iter().map(|s| s.to_string()).collect();
    run_ok(runner, "go", &args, Some(dir), target, on_line)?;
    find_built_exe(dir, &BuildSystem::Go, target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.to_path_buf()))
}

fn build_with_make(
    runner: &mut dyn CommandRunner,
    dir: &Path,
    target: &BuildTarget,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    if !runner.which("make") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("make")));
    }
    on_line("build: make".to_string());
    let args: Vec<String> = Vec::new();
    run_ok(runner, "make", &args, Some(dir), target, on_line)?;
    find_built_exe(dir, &BuildSystem::Make, target)
        .ok_or_else(|| BuildFetchError::ExeNotFound(dir.to_path_buf()))
}

fn write_ready_marker(
    dir: &Path,
    target: &BuildTarget,
    exe: &Path,
    tool: &str,
    on_line: &mut dyn FnMut(String),
) {
    let rel = exe
        .strip_prefix(dir)
        .unwrap_or(exe)
        .to_string_lossy()
        .into_owned();
    let marker = BuildReadyMarker {
        strict_checkout: true,
        site_id: target.site_id.clone(),
        repo_url: redact_url(target.repo_url.trim()),
        commit: target.commit.clone(),
        tag: target.version.clone(),
        exe: rel.replace('\\', "/"),
        built_at: chrono::Utc::now().to_rfc3339(),
        tool: tool.to_string(),
    };
    match serde_json::to_string_pretty(&marker)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(dir.join("build_ready.json"), text))
    {
        Ok(()) => {}
        Err(e) => on_line(format!(
            "warning: could not write build_ready.json ({e}); the exe was still built"
        )),
    }
}

/// Clone (or update) `target`'s repo under
/// `<base_dir>/builds/<slug>/`, check out its pinned tag/commit,
/// compile it, and return the absolute exe path.
///
/// Reuse first: when `rebuild` is false and a prior compile left a
/// matching `build_ready.json` whose exe still exists, that exe is
/// returned without touching git or a compiler. Output lines from
/// every subprocess are streamed to `on_line` as they arrive.
pub fn prepare_build(
    target: &BuildTarget,
    base_dir: &Path,
    rebuild: bool,
    runner: &mut dyn CommandRunner,
    on_line: &mut dyn FnMut(String),
) -> Result<PathBuf, BuildFetchError> {
    let repo_url = validate_repo_url(&target.repo_url)?;
    if is_obvious_download_url(&repo_url) {
        return Err(BuildFetchError::NotGitUrl(format!(
            "repo_url {} looks like a download link, not a git repository; \
             Clone & build needs a git repo URL (GitHub/Gitea/…). \
             Download this build manually and use Browse… instead",
            redact_url(&repo_url)
        )));
    }
    let dir = build_dir_for(base_dir, target);
    if !rebuild {
        if let Some(exe) = ready_exe_in_dir(&dir, target) {
            on_line(format!(
                "ready build already exists, reusing: {}",
                exe.display()
            ));
            return Ok(exe);
        }
    }
    if !runner.which("git") {
        return Err(BuildFetchError::ToolMissing(tool_missing_message("git")));
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| BuildFetchError::Io(e.to_string()))?;
    }

    if dir.join(".git").exists() {
        on_line(format!(
            "fetch: updating existing clone in {}",
            dir.display()
        ));
        let dir_s = dir.to_string_lossy().into_owned();
        let args: Vec<String> = ["-C", &dir_s, "fetch", "--all", "--tags", "--prune"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        match run_step(runner, "git", &args, None, target, on_line) {
            Ok(r) if r.success => {}
            Ok(r) => on_line(format!(
                "warning: git fetch failed (exit {:?}); continuing with the local clone{}",
                r.exit_code,
                r.tail.last().map(|l| format!(": {l}")).unwrap_or_default()
            )),
            Err(e) => on_line(format!(
                "warning: git fetch failed ({e}); continuing with the local clone"
            )),
        }
    } else {
        let clone_url = canonical_clone_url(&repo_url);
        on_line(format!(
            "clone: git clone {} -> {}",
            redact_url(&clone_url),
            dir.display()
        ));
        // Shallow first; the checkout step deepens the clone when
        // the pinned commit/tag is not reachable yet.
        let args: Vec<String> = vec![
            "clone".to_string(),
            "--depth".to_string(),
            "1".to_string(),
            clone_url,
            dir.to_string_lossy().into_owned(),
        ];
        run_ok(runner, "git", &args, None, target, on_line)?;
    }

    let checkout_target = target
        .commit
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| target.version.clone().filter(|s| !s.trim().is_empty()));
    if let Some(ref_name) = checkout_target {
        checkout_ref(runner, &dir, &ref_name, target, on_line)?;
    }

    let (system, build_root) = detect_build_system_with_root(&dir)?;
    on_line(format!(
        "build: detected {} in {}",
        system.tool_name(),
        build_root.display()
    ));
    let exe = match &system {
        BuildSystem::Cargo => build_with_cargo(runner, &build_root, target, on_line)?,
        BuildSystem::CMake => build_with_cmake(runner, &build_root, target, on_line)?,
        BuildSystem::Solution(sln) => build_with_msbuild(runner, &build_root, sln, target, on_line)?,
        BuildSystem::MsBuildProject(proj) => {
            build_with_msbuild_project(runner, &build_root, proj, target, on_line)?
        }
        BuildSystem::Meson => build_with_meson(runner, &build_root, target, on_line)?,
        BuildSystem::Zig => build_with_zig(runner, &build_root, target, on_line)?,
        BuildSystem::Go => build_with_go(runner, &build_root, target, on_line)?,
        BuildSystem::Make => build_with_make(runner, &build_root, target, on_line)?,
    };
    on_line(format!("build: exe ready: {}", exe.display()));
    write_ready_marker(&dir, target, &exe, system.tool_name(), on_line);
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    type FakeHandler = Box<dyn FnMut(&str, &[String], Option<&Path>) -> (bool, Vec<String>)>;

    struct FakeRunner {
        available: Vec<String>,
        calls: Vec<(String, Vec<String>, Option<PathBuf>)>,
        handler: FakeHandler,
    }

    impl FakeRunner {
        fn new(available: &[&str], handler: FakeHandler) -> Self {
            Self {
                available: available.iter().map(|s| s.to_string()).collect(),
                calls: Vec::new(),
                handler,
            }
        }
        fn succeeding(available: &[&str]) -> Self {
            Self::new(available, Box::new(|_, _, _| (true, Vec::new())))
        }
        fn called(&self, needle: &str) -> bool {
            self.calls
                .iter()
                .any(|(p, a, _)| p == needle || a.iter().any(|x| x == needle))
        }
    }

    impl CommandRunner for FakeRunner {
        fn which(&self, program: &str) -> bool {
            self.available.iter().any(|p| p == program)
        }
        fn run(
            &mut self,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
            on_line: &mut dyn FnMut(String),
        ) -> Result<CommandResult, String> {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            self.calls.push((
                program.to_string(),
                args.clone(),
                cwd.map(|p| p.to_path_buf()),
            ));
            let (success, lines) = (self.handler)(program, &args, cwd);
            for line in &lines {
                on_line(line.clone());
            }
            Ok(CommandResult {
                success,
                exit_code: Some(if success { 0 } else { 1 }),
                tail: lines
                    .iter()
                    .skip(lines.len().saturating_sub(COMMAND_TAIL_LINES))
                    .cloned()
                    .collect(),
            })
        }
    }

    fn dummy_target() -> BuildTarget {
        BuildTarget {
            site_id: Some("mothercore".to_string()),
            name: "mothercore".to_string(),
            repo_url: "https://github.com/motherforge/mothercore".to_string(),
            version: Some("v0.3.6".to_string()),
            commit: Some("f0e9a92".to_string()),
        }
    }

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    /// Handler that simulates a real clone+build of a Cargo repo:
    /// creates `<dir>` with a Cargo.toml on clone, and
    /// `target/release/mothercore.exe` on cargo success.
    fn cargo_repo_handler(
        extra: impl FnMut(&str, &[String], Option<&Path>) -> Option<(bool, Vec<String>)> + 'static,
    ) -> FakeHandler {
        let mut extra = extra;
        Box::new(move |program, args, cwd| {
            if let Some(r) = extra(program, args, cwd) {
                return r;
            }
            if program == "git" && args.iter().any(|a| a == "clone") {
                let dir = PathBuf::from(args.last().unwrap());
                write_file(&dir.join("Cargo.toml"), "[workspace]\n");
                (true, vec!["Cloning into...".to_string()])
            } else if program == "cargo" {
                let root = cwd.unwrap().to_path_buf();
                write_file(&root.join("target/release/mothercore.exe"), "fake-exe");
                (true, vec!["Finished release".to_string()])
            } else {
                (true, Vec::new())
            }
        })
    }

    #[test]
    fn parse_version_info_cases() {
        assert_eq!(
            parse_version_info(Some("v0.3.6 (f0e9a92)")),
            (Some("v0.3.6".to_string()), Some("f0e9a92".to_string()))
        );
        assert_eq!(
            parse_version_info(Some("v1.5.5")),
            (Some("v1.5.5".to_string()), None)
        );
        assert_eq!(
            parse_version_info(Some("267a2c3")),
            (None, Some("267a2c3".to_string()))
        );
        assert_eq!(parse_version_info(None), (None, None));
        assert_eq!(parse_version_info(Some("  ")), (None, None));
        assert_eq!(
            parse_version_info(Some("v11.5 (release source)")),
            (Some("v11.5".to_string()), None)
        );
        assert_eq!(
            parse_version_info(Some("v0.3.2-dev (ef095dfc, not pushed yet)")),
            (Some("v0.3.2-dev".to_string()), Some("ef095dfc".to_string()))
        );
        assert_eq!(
            parse_version_info(Some("v1.9.9 (90b62a5)")),
            (Some("v1.9.9".to_string()), Some("90b62a5".to_string()))
        );
    }

    #[test]
    fn parse_site_builds_realistic_payload() {
        let body = r#"{"builds":[
          {"id":"mothercore","name":"mothercore","author":"motherforge",
           "repoUrl":"https://github.com/motherforge/mothercore","repoHost":"github.com",
           "status":"Playable","verified":true,"removedAt":null,
           "fair":{"integrity":{"version":"v0.3.6 (f0e9a92)"}}},
          {"id":"funk","name":"funk-larp","author":"funkyraptorzz",
           "repoUrl":"https://github.com/funkyraptorzz/funk-larp","repoHost":"github.com",
           "status":"Playable","verified":true,"removedAt":null,
           "fair":{"integrity":{"version":"v1.5.5"}}},
          {"id":"cnf","name":"cnf","author":"someone","repoUrl":null,
           "status":"Playable","verified":false,"removedAt":"2026-12-01T00:00:00Z"}
        ]}"#;
        let builds = parse_site_builds(body).unwrap();
        assert_eq!(builds.len(), 3);
        assert_eq!(builds[0].id, "mothercore");
        assert_eq!(builds[0].tag.as_deref(), Some("v0.3.6"));
        assert_eq!(builds[0].commit.as_deref(), Some("f0e9a92"));
        assert!(builds[0].verified && !builds[0].removed);
        assert_eq!(builds[1].version_raw.as_deref(), Some("v1.5.5"));
        assert_eq!(builds[1].commit, None);
        assert_eq!(builds[2].repo_url, None);
        assert!(builds[2].removed);
        assert_eq!(site_build_label(&builds[0]), "#mothercore (v0.3.6)");
        assert!(matches!(
            parse_site_builds("not json"),
            Err(BuildFetchError::Json(_))
        ));
        assert!(matches!(
            parse_site_builds(r#"{"nope":[]}"#),
            Err(BuildFetchError::Json(_))
        ));
    }

    #[test]
    fn slug_sanitize_and_dir_layout() {
        assert_eq!(sanitize_slug("  Mother Core!!/v1 "), "Mother-Core-v1");
        assert_eq!(sanitize_slug(""), "build");
        assert_eq!(sanitize_slug("---"), "build");
        let t = dummy_target();
        assert_eq!(build_slug(&t), "mothercore-f0e9a92");
        let base = Path::new("/portable");
        assert_eq!(
            build_dir_for(base, &t),
            PathBuf::from("/portable/builds/mothercore-f0e9a92")
        );
        // Claim-synthesized target: owner-repo from the URL + short commit.
        let mut spec_target = BuildTarget {
            site_id: None,
            name: "motherforge/mothercore".to_string(),
            repo_url: "https://github.com/motherforge/mothercore.git".to_string(),
            version: Some("v0.3.6".to_string()),
            commit: Some("f0e9a92deadbeef".to_string()),
        };
        assert_eq!(build_slug(&spec_target), "motherforge-mothercore-f0e9a92");
        spec_target.commit = None;
        assert_eq!(build_slug(&spec_target), "motherforge-mothercore-v0.3.6");
        spec_target.version = None;
        assert_eq!(build_slug(&spec_target), "motherforge-mothercore");
    }

    #[test]
    fn repo_url_validation_and_redaction() {
        assert!(validate_repo_url("https://github.com/a/b").is_ok());
        assert!(validate_repo_url("https://git.gtahub.st/a/b").is_ok());
        assert!(matches!(
            validate_repo_url("git@github.com:a/b.git"),
            Err(BuildFetchError::InvalidRepoUrl(_))
        ));
        assert!(matches!(
            validate_repo_url("ftp://example.com/a"),
            Err(BuildFetchError::InvalidRepoUrl(_))
        ));
        assert!(matches!(
            validate_repo_url("https://github.com/a b"),
            Err(BuildFetchError::InvalidRepoUrl(_))
        ));
        assert_eq!(
            redact_url("https://user:s3cret@github.com/a/b"),
            "https://***@github.com/a/b"
        );
        assert_eq!(
            redact_url("https://github.com/a/b"),
            "https://github.com/a/b"
        );
        assert!(is_obvious_download_url("https://gofile.io/d/xcniqJn7"));
        assert!(is_obvious_download_url(
            "https://fluxerusercontent.com/attachments/1/2/src.zip?ex=1"
        ));
        assert!(!is_obvious_download_url("https://github.com/a/b"));
    }

    #[test]
    fn build_target_for_spec_keeps_claim_pin_and_site_identity() {
        let site = SiteBuild {
            id: "mothercore".to_string(),
            name: "mothercore".to_string(),
            author: "motherforge".to_string(),
            repo_url: Some("https://github.com/motherforge/mothercore".to_string()),
            repo_host: Some("github.com".to_string()),
            status: "Playable".to_string(),
            verified: true,
            version_raw: Some("v0.3.6 (f0e9a92)".to_string()),
            tag: Some("v0.3.6".to_string()),
            commit: Some("f0e9a92".to_string()),
            removed: false,
        };
        let spec = RunSpec {
            claim_id: 1,
            build_id: 2,
            owner: "motherforge".to_string(),
            repo: "mothercore".to_string(),
            // Trailing slash + case differ from the site row.
            repo_url: "https://GitHub.com/motherforge/mothercore/".to_string(),
            console: "S".to_string(),
            run_code: "AV-1".to_string(),
            snapshot_tag: "snapshot".to_string(),
            snapshot_commit: "snapshotcommit".to_string(),
            expires_at: 1,
        };
        let t = build_target_for_spec(&spec, std::slice::from_ref(&site)).unwrap();
        assert_eq!(t.site_id.as_deref(), Some("mothercore"));
        assert_eq!(t.version.as_deref(), Some("snapshot"));
        assert_eq!(t.commit.as_deref(), Some("snapshotcommit"));
        // No site match: synthesized from the claim snapshot.
        let t = build_target_for_spec(&spec, &[]).unwrap();
        assert_eq!(t.site_id, None);
        assert_eq!(t.version.as_deref(), Some("snapshot"));
        assert_eq!(t.commit.as_deref(), Some("snapshotcommit"));
        // No repo_url anywhere: no target.
        let bare = RunSpec {
            repo_url: String::new(),
            ..spec.clone()
        };
        assert!(build_target_for_spec(&bare, &[]).is_none());
    }

    #[test]
    fn detect_build_system_kinds() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(matches!(
            detect_build_system(tmp.path()),
            Err(BuildFetchError::UnsupportedBuildSystem(_))
        ));
        write_file(&tmp.path().join("game.sln"), "Microsoft");
        assert!(matches!(
            detect_build_system(tmp.path()),
            Ok(BuildSystem::Solution(_))
        ));
        write_file(&tmp.path().join("CMakeLists.txt"), "cmake_minimum_required");
        assert_eq!(detect_build_system(tmp.path()).unwrap(), BuildSystem::CMake);
        write_file(&tmp.path().join("Cargo.toml"), "[workspace]");
        assert_eq!(detect_build_system(tmp.path()).unwrap(), BuildSystem::Cargo);
    }

    #[test]
    fn pick_best_exe_excludes_launchers_and_prefers_name() {
        let tmp = tempfile::tempdir().unwrap();
        let rel = tmp.path().join("target/release");
        for name in [
            "mothercore.exe",
            "mothercore-launcher.exe",
            "setup.exe",
            "crash-handler.exe",
            "larp.exe",
            "helper.exe",
        ] {
            write_file(&rel.join(name), "x");
        }
        let picked = pick_best_exe(
            &[
                rel.join("mothercore-launcher.exe"),
                rel.join("larp.exe"),
                rel.join("mothercore.exe"),
                rel.join("setup.exe"),
            ],
            &dummy_target(),
        )
        .unwrap();
        assert_eq!(picked, rel.join("mothercore.exe"));
        // Only excluded names: nothing to launch.
        assert!(pick_best_exe(&[rel.join("mothercore-launcher.exe")], &dummy_target()).is_none());
        // Excluded stems, including token-shaped cli/tool names.
        assert!(is_excluded_exe_stem("mothercore-launcher"));
        assert!(is_excluded_exe_stem("game_setup"));
        assert!(is_excluded_exe_stem("larp-cli"));
        assert!(is_excluded_exe_stem("build-tool"));
        assert!(!is_excluded_exe_stem("mothercore"));
        assert!(!is_excluded_exe_stem("clancy"));
    }

    #[test]
    fn reuse_marker_skips_all_tools() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        let dir = build_dir_for(tmp.path(), &target);
        let exe_rel = "target/release/mothercore.exe";
        write_file(&dir.join(exe_rel), "fake");
        write_file(
            &dir.join("build_ready.json"),
            &serde_json::json!({
                "site_id": "mothercore",
                "repo_url": target.repo_url,
                "commit": "f0e9a92",
                "tag": "v0.3.6",
                "exe": exe_rel,
                "built_at": "2026-12-20T00:00:00Z",
                "strict_checkout": true,
                "tool": "cargo"
            })
            .to_string(),
        );
        // Even with git "missing", reuse returns before any tool check.
        let mut runner = FakeRunner::succeeding(&[]);
        let mut lines: Vec<String> = Vec::new();
        let exe = prepare_build(&target, tmp.path(), false, &mut runner, &mut |l| {
            lines.push(l)
        })
        .unwrap();
        assert_eq!(exe, dir.join(exe_rel));
        assert!(
            runner.calls.is_empty(),
            "reuse must not run tools: {:?}",
            runner.calls
        );
        assert!(lines.iter().any(|l| l.contains("reusing")));
        let mut marker = read_build_ready_marker(&dir).unwrap();
        marker.strict_checkout = false;
        assert!(!marker_matches_target(&marker, &target));
        marker.strict_checkout = true;
        marker.repo_url = "https://github.com/elsewhere/another-repo".into();
        assert!(!marker_matches_target(&marker, &target));
        // A marker pinning a different commit does not reuse.
        let other = BuildTarget {
            commit: Some("deadbee".to_string()),
            ..target.clone()
        };
        let other_dir = build_dir_for(tmp.path(), &other);
        assert_ne!(other_dir, dir);
        assert!(ready_exe_for_target(tmp.path(), &other).is_none());
    }

    #[test]
    fn tequila_build_requires_the_locked_engine_and_ignores_stale_helpers() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let target = BuildTarget {
            site_id: Some("tequila".into()),
            name: "Tequila".into(),
            repo_url: "https://github.com/RecompDev/Tequila.git".into(),
            version: None,
            commit: None,
        };
        write_file(&dir.join("Cargo.lock"), "# fixture");
        write_file(&dir.join("apps/larp/Cargo.toml"), "[[bin]]\nname = \"tequila\"");
        write_file(&dir.join("target/release/tequila-mods.exe"), "stale helper");
        let cached = |exe: &str| {
            write_file(
                &dir.join("build_ready.json"),
                &serde_json::json!({
                    "repo_url": target.repo_url,
                    "exe": exe,
                    "built_at": "2026-12-20T00:00:00Z",
                    "tool": "cargo"
                }).to_string(),
            );
            ready_exe_in_dir(dir, &target)
        };
        assert!(cached("target/release/tequila-mods.exe").is_none());
        let mut runner = FakeRunner::succeeding(&["cargo"]);
        let missing = build_with_cargo(&mut runner, dir, &target, &mut |_| {});
        assert!(matches!(missing, Err(BuildFetchError::ExeNotFound(_))));
        let engine = dir.join("target/release/tequila.exe");
        write_file(&engine, "engine");
        assert_eq!(cached("target/release/tequila.exe"), Some(engine.clone()));
        assert_eq!(
            build_with_cargo(&mut runner, dir, &target, &mut |_| {}).unwrap(),
            engine
        );
        assert_eq!(runner.calls.len(), 2);
        for (_, args, _) in runner.calls {
            assert_eq!(args.join(" "), "build --release --locked -p larp --bin tequila");
        }
    }

    #[test]
    fn cargo_happy_path_clone_checkout_build_and_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        let mut runner = FakeRunner::new(
            &["git", "cargo"],
            cargo_repo_handler(|program, args, _| {
                if program == "git" && args.iter().any(|a| a == "checkout") {
                    return Some((true, vec!["Note: switching to f0e9a92".to_string()]));
                }
                None
            }),
        );
        let mut lines: Vec<String> = Vec::new();
        let exe = prepare_build(&target, tmp.path(), false, &mut runner, &mut |l| {
            lines.push(l)
        })
        .unwrap();
        let dir = build_dir_for(tmp.path(), &target);
        assert_eq!(exe, dir.join("target/release/mothercore.exe"));
        assert!(runner.called("clone"));
        let clone_args = runner
            .calls
            .iter()
            .find(|(p, a, _)| p == "git" && a.iter().any(|x| x == "clone"))
            .unwrap()
            .1
            .clone();
        assert!(
            clone_args.iter().any(|a| a == "--depth"),
            "args={clone_args:?}"
        );
        assert!(runner
            .calls
            .iter()
            .any(|(p, a, _)| p == "git" && a.iter().any(|x| x == "f0e9a92")));
        assert!(runner.calls.iter().any(|(p, a, _)| {
            p == "cargo" && a == &["build".to_string(), "--release".to_string()]
        }));
        assert!(lines.iter().any(|l| l.starts_with("clone:")));
        assert!(lines.iter().any(|l| l.starts_with("build:")));
        // Marker landed with relative exe + pin + tool.
        let marker: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("build_ready.json")).unwrap())
                .unwrap();
        assert_eq!(marker["exe"], "target/release/mothercore.exe");
        assert_eq!(marker["commit"], "f0e9a92");
        assert_eq!(marker["tag"], "v0.3.6");
        assert_eq!(marker["tool"], "cargo");
        assert_eq!(marker["site_id"], "mothercore");
        // Second run reuses without new tool calls.
        let calls_before = runner.calls.len();
        let exe2 = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap();
        assert_eq!(exe2, exe);
        assert_eq!(runner.calls.len(), calls_before);
    }

    #[test]
    fn checkout_failure_stops_before_compile() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        let mut runner = FakeRunner::new(
            &["git", "cargo"],
            cargo_repo_handler(|program, args, _| {
                if program == "git" && args.iter().any(|a| a == "checkout") {
                    return Some((
                        false,
                        vec!["error: pathspec 'f0e9a92' did not match".to_string()],
                    ));
                }
                None
            }),
        );
        let mut lines: Vec<String> = Vec::new();
        let error = prepare_build(&target, tmp.path(), false, &mut runner, &mut |l| {
            lines.push(l)
        })
        .unwrap_err();
        assert!(error.to_string().contains("revision"));
        assert!(!runner.called("build"));
        assert!(runner.called("--unshallow"));
        assert!(lines
            .iter()
            .any(|l| l.contains("checkout of f0e9a92 failed")));
    }

    #[test]
    fn cargo_workspace_retry_when_plain_build_yields_no_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        let mut runner = FakeRunner::new(
            &["git", "cargo"],
            cargo_repo_handler(|program, args, cwd| {
                if program == "cargo" && !args.iter().any(|a| a == "--workspace") {
                    // Plain build "succeeds" (libraries only here).
                    let _ = cwd;
                    return Some((true, vec!["Finished".to_string()]));
                }
                None
            }),
        );
        let exe = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap();
        assert!(exe.is_file());
        assert!(runner
            .calls
            .iter()
            .any(|(p, a, _)| { p == "cargo" && a.iter().any(|x| x == "--workspace") }));
    }

    #[test]
    fn cargo_failure_error_includes_output_tail() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        let mut runner = FakeRunner::new(
            &["git", "cargo"],
            cargo_repo_handler(|program, _, _| {
                if program == "cargo" {
                    return Some((
                        false,
                        vec![
                            "error[E0432]: unresolved import".to_string(),
                            "error: could not compile `mothercore`".to_string(),
                        ],
                    ));
                }
                None
            }),
        );
        let err = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap_err();
        let text = err.to_string();
        assert!(
            matches!(err, BuildFetchError::CommandFailed { .. }),
            "err={err:?}"
        );
        assert!(text.contains("cargo build"), "text={text}");
        assert!(text.contains("unresolved import"), "text={text}");
    }

    #[test]
    fn missing_git_and_cargo_and_unsupported_and_download_url() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        // git missing: clear message, no clone attempted.
        let mut runner = FakeRunner::succeeding(&["cargo"]);
        let err = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap_err();
        assert!(
            err.to_string()
                .contains("git not found on PATH — install Git for Windows"),
            "err={err}"
        );
        assert!(runner.calls.is_empty());

        // cargo missing (after a good clone): clear message.
        let mut runner = FakeRunner::new(&["git"], cargo_repo_handler(|_, _, _| None));
        let err = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap_err();
        assert!(
            err.to_string().contains("cargo not found on PATH"),
            "err={err}"
        );
        assert!(runner.called("clone"));

        // Unsupported build system at the repo root (fresh dir: the
        // subcases above already cloned a Cargo.toml into `tmp`).
        let tmp = tempfile::tempdir().unwrap();
        let target = BuildTarget {
            site_id: Some("unsupportedx".to_string()),
            ..dummy_target()
        };
        let mut runner = FakeRunner::new(
            &["git", "cargo"],
            Box::new(|program, args, _| {
                if program == "git" && args.iter().any(|a| a == "clone") {
                    let dir = PathBuf::from(args.last().unwrap());
                    write_file(&dir.join("README.md"), "no build here");
                }
                (true, Vec::new())
            }),
        );
        let err = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap_err();
        assert!(
            err.to_string()
                .contains("unsupported build system (no Cargo.toml/CMakeLists.txt/.sln"),
            "err={err}"
        );

        // Download-link repo_url: refused before any tool runs.
        let dl = BuildTarget {
            repo_url: "https://gofile.io/d/xcniqJn7".to_string(),
            ..dummy_target()
        };
        let mut runner = FakeRunner::succeeding(&["git", "cargo"]);
        let err = prepare_build(&dl, tmp.path(), false, &mut runner, &mut |_| {}).unwrap_err();
        assert!(matches!(err, BuildFetchError::NotGitUrl(_)), "err={err:?}");
        assert!(runner.calls.is_empty());

        // Non-http(s) URL refused pre-flight.
        let ssh = BuildTarget {
            repo_url: "git@github.com:motherforge/mothercore.git".to_string(),
            ..dummy_target()
        };
        let err = prepare_build(&ssh, tmp.path(), false, &mut runner, &mut |_| {}).unwrap_err();
        assert!(matches!(err, BuildFetchError::InvalidRepoUrl(_)));
    }

    #[test]
    fn existing_clone_fetch_path_skips_clone() {
        let tmp = tempfile::tempdir().unwrap();
        let target = dummy_target();
        let dir = build_dir_for(tmp.path(), &target);
        write_file(&dir.join(".git/HEAD"), "ref: refs/heads/main");
        write_file(&dir.join("Cargo.toml"), "[workspace]");
        let mut runner = FakeRunner::new(&["git", "cargo"], cargo_repo_handler(|_, _, _| None));
        let exe = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap();
        assert!(exe.is_file());
        assert!(!runner.called("clone"), "calls={:?}", runner.calls);
        assert!(runner
            .calls
            .iter()
            .any(|(p, a, _)| { p == "git" && a.iter().any(|x| x == "fetch") }));
    }

    #[test]
    fn cmake_path_builds_and_finds_release_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let target = BuildTarget {
            site_id: Some("oceandrive".to_string()),
            name: "oceandrive".to_string(),
            repo_url: "https://example.com/oceandrive/oceandrive".to_string(),
            version: None,
            commit: None,
        };
        let mut runner = FakeRunner::new(
            &["git", "cmake"],
            Box::new(|program, args, cwd| {
                if program == "git" && args.iter().any(|a| a == "clone") {
                    let dir = PathBuf::from(args.last().unwrap());
                    write_file(
                        &dir.join("CMakeLists.txt"),
                        "cmake_minimum_required(VERSION 3.20)",
                    );
                    (true, Vec::new())
                } else if program == "cmake" && args.iter().any(|a| a == "--build") {
                    let root = cwd.unwrap().to_path_buf();
                    write_file(&root.join("build/Release/oceandrive.exe"), "fake");
                    (true, Vec::new())
                } else {
                    (true, Vec::new())
                }
            }),
        );
        let exe = prepare_build(&target, tmp.path(), false, &mut runner, &mut |_| {}).unwrap();
        assert_eq!(exe.file_name().unwrap(), "oceandrive.exe");
        assert!(runner
            .calls
            .iter()
            .any(|(p, a, _)| p == "cmake" && a.iter().any(|x| x == "-DCMAKE_BUILD_TYPE=Release")));
    }

    #[test]
    fn canonical_clone_url_and_extended_build_systems_and_exclusions() {
        assert_eq!(
            canonical_clone_url("https://git.leonida.now/leonida/mandy/releases"),
            "https://git.leonida.now/leonida/mandy"
        );
        assert_eq!(
            canonical_clone_url("https://github.com/org/port/tree/main"),
            "https://github.com/org/port"
        );
        assert_eq!(
            canonical_clone_url("https://git.gtahub.st/user/port/src/branch/dev"),
            "https://git.gtahub.st/user/port"
        );
        assert_eq!(
            canonical_clone_url("https://github.com/org/port/releases/download/v1/port.zip"),
            "https://github.com/org/port/releases/download/v1/port.zip"
        );
        assert!(is_obvious_download_url(
            "https://github.com/org/port/releases/download/v1/port.zip"
        ));

        for (marker, expected) in [
            ("meson.build", "meson"),
            ("build.zig", "zig"),
            ("go.mod", "go"),
            ("Makefile", "make"),
            ("engine.vcxproj", "msbuild"),
            ("app.csproj", "dotnet"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            write_file(&tmp.path().join(marker), "stub");
            let sys = detect_build_system(tmp.path()).unwrap();
            assert_eq!(sys.tool_name(), expected, "{marker}");
        }

        // 1-level subdirectory fallback (e.g. engine/Cargo.toml).
        let sub_tmp = tempfile::tempdir().unwrap();
        write_file(&sub_tmp.path().join("README.md"), "root");
        write_file(&sub_tmp.path().join("engine/Cargo.toml"), "[package]\nname='p'");
        let (sys, root) = detect_build_system_with_root(sub_tmp.path()).unwrap();
        assert_eq!(sys, BuildSystem::Cargo);
        assert_eq!(root, sub_tmp.path().join("engine"));

        // Expanded GUI launcher / mod tool exclusions.
        for bad in [
            "vesperlauncher",
            "xeleration",
            "gimzzylarp",
            "larpneo",
            "tequila-modman",
            "port-installer",
            "port-mods",
            "port-gui",
            "port-overlay",
            "port-bench",
        ] {
            assert!(is_excluded_exe_stem(bad), "{bad}");
        }
        for good in ["tequila", "vodka", "jaxe", "vesper", "leonida", "xel", "oceandrive"] {
            assert!(!is_excluded_exe_stem(good), "{good}");
        }
    }

    #[test]
    fn system_runner_smoke_when_git_present() {
        let mut runner = SystemCommandRunner::new();
        // A nonsense tool is never found, on any PATH.
        assert!(!runner.which("activity-workbench-nonexistent-tool-xyz"));
        if runner.which("git") {
            let mut lines: Vec<String> = Vec::new();
            let result = runner
                .run("git", &["--version"], None, &mut |l| lines.push(l))
                .unwrap();
            assert!(result.success);
            assert!(
                lines.iter().any(|l| l.contains("git version")),
                "lines={lines:?}"
            );
        }
    }
}
