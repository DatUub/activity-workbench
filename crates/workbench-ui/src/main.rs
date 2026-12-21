// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! activity-workbench GUI (pure-Rust, iced 0.14 Elm/MVU shell).
//!
//! Queue, single runs, drafts, failures, results, settings and pairing.
//! All network, disk-heavy, probe, and subprocess work runs through
//! `iced::Task` + `spawn_blocking`, never on the update/view path.
//! Activity API requests require pairing consent. Separate explicit opt-in
//! permits fetching pinned tools for local runs from GitHub and NuGet.

mod appearance;
mod camera;
#[cfg(test)]
mod flow_tests;
mod fps_bars;
mod run_queue;
mod workspace;
use run_queue::{Phase, QueueAction, RunQueue};

use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};

use iced::widget::{checkbox, column, container, pick_list, row, scrollable, space, text, toggler};
use iced::{time, Color, Element, Font, Length, Subscription, Task, Theme};
use workbench_core::build_fetch::{
    build_target_for_spec, fetch_site_builds, is_cloneable_site_url, kill_process_tree,
    parse_release_source, prepare_build_cancellable, ready_exe_for_target, site_build_for_repo_url,
    site_build_label, BuildTarget, SiteBuild, SystemCommandRunner,
};
use workbench_core::claims::{expand_assignments, RunSpec};
use workbench_core::client::{ActivityClient, AssignmentsResponse, HealthResponse, PairResponse};
use workbench_core::drafts::{
    batch_send_pending, build_draft, send_draft, BuildOptions, Draft, DraftQueue, DraftStatus,
};
use workbench_core::gate_receipt::{display_status, GateEntryView, GATE_MANUAL_REVIEW_NOTE};
use workbench_core::runs::{list_gate_runs, load_gate_run, GateRunListing, LoadedGateRun};
use workbench_core::settings::{
    Settings, DEFAULT_IDLE_TIMEOUT_SEC, DEFAULT_MAX_BACKGROUND_CPU_PCT,
    DEFAULT_MAX_BACKGROUND_GPU_PCT,
};
use workbench_core::telemetry::HwProbeSnapshot;
use workbench_core::updates::{
    fetch_latest_release, is_newer_version, launch_staged_update, stage_in_place_update,
    ReleaseInfo, StagedUpdate,
};

/// Compiled app version (the `workbench-ui` package version), compared
/// against the latest GitHub release tag by the update check.
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    AssignmentsRun,
    Single,
    Import,
    Drafts,
    Dirty,
    Gates,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

fn toast_kind_label(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Info => "info",
        ToastKind::Success => "success",
        ToastKind::Warning => "warn",
        ToastKind::Error => "error",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueueKind {
    Drafts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingToggle {
    Connect,
    Screenshots,
    AutoSend,
    GithubUpdates,
    IdlePreflight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TransparencyModalState {
    open: bool,
    check: bool,
    link_after_accept: bool,
    download_tools_after_accept: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirtyKind {
    ParityBundle,
    FailedRun,
}

#[derive(Debug, Clone)]
struct DirtyRun {
    name: String,
    path: PathBuf,
    kind: DirtyKind,
    size_bytes: u64,
    run_code: Option<String>,
    console: Option<String>,
}

#[derive(Debug, Clone)]
struct ActiveRunState {
    code: String,
    expires_at: Option<i64>,
    auto_send: bool,
    screenshots: bool,
    exe: String,
    profile: String,
    started_at: String,
    pid: Option<u32>,
}

#[derive(Debug, Clone)]
enum Message {
    SelectAccent(appearance::Accent),
    TogglePalette,
    LocalRun,
    Camera(camera::Action),
    ConnectAndLink,
    ReviewDraft(String),
    Tick(time::Instant),
    TabSelected(Tab),
    // Result messages from background tasks.
    DraftsLoaded(Vec<Draft>),
    DirtyRunsLoaded(Vec<DirtyRun>),
    GateRunsLoaded(Vec<GateRunListing>),
    GateRunLoaded(Result<LoadedGateRun, String>),
    HwProbeReady(Result<HwProbeSnapshot, String>),
    HealthChecked(Result<HealthResponse, String>),
    AssignmentsLoaded(Result<AssignmentsResponse, String>),
    Reconciled(Result<(), String>),
    SiteBuildsLoaded(Result<Vec<SiteBuild>, String>),
    BuildFetchFinished(Result<PathBuf, String>),
    PairResult(Result<PairResponse, String>),
    UnlinkResult(Result<bool, String>),
    DraftBuilt(Result<Draft, String>),
    DraftSent(String, String),
    BatchSent(String),
    DraftDeleted(String, Result<bool, String>),
    DirtySendResult(Result<String, String>),
    FairBenchFinished(bool, String, Option<String>, FairBenchRunTail),
    Queue(QueueAction),
    RunAbortResult(Result<String, String>),
    ExternalLinkResult(Result<String, String>),
    UpdateChecked(Result<ReleaseInfo, String>),
    // User actions.
    RefreshAssignments,
    RefreshSiteBuilds,
    SiteBuildSelected(String),
    CloneAndBuildClicked,
    CustomRepoUrlChanged(String),
    CloneCustomRepoClicked,
    CancelBuildFetch,
    RefreshDrafts,
    RefreshDirtyRuns,
    RefreshGateRuns,
    SelectGateRun(String),
    TestHealth,
    RunHwProbe,
    SubmitPair,
    ConfirmUnlinkClicked,
    CancelUnlink,
    DoUnlink,
    ForgetLocalPairing,
    CheckUpdates,
    InstallUpdate,
    UpdateStaged(Result<StagedUpdate, String>),
    OpenReleasePage,
    OpenTransparencyModal,
    CloseTransparencyModal,
    TransparencyCheckChanged(bool),
    AcceptTransparency(bool),
    OpenExternalLink(String),
    ToggleSetting(SettingToggle, bool),
    ToggleAdvanced,
    ToggleActivityLog,
    OpenLogFolder,
    PairCodeChanged(String),
    ApiBaseUrlChanged(String),
    DeviceLabelChanged(String),
    KitPathOverrideChanged(String),
    MaxBackgroundCpuPctChanged(String),
    MaxBackgroundGpuPctChanged(String),
    IdleTimeoutSecChanged(String),
    BrowseKitPath,
    FairbenchExeChanged(String),
    FairbenchConsoleChanged(String),
    BrowseFairbenchExe,
    InputPathChanged(String),
    BrowseInputFolder,
    BrowseInputZip,
    RunCodeChanged(String),
    ConsoleChoiceChanged(String),
    CrashedChanged(bool),
    ClearBuildExpiry,
    UseAssignment(RunSpec),
    #[allow(dead_code)]
    LaunchFairBench,
    AbortFairBench,
    BuildDraft,
    SelectDraft(String),
    SelectDraftFile(String),
    SendDraft(String),
    BatchSendPending,
    DeleteEntry(QueueKind, String),
    SendDirtyRun(String),
    ReviewFailure(PathBuf),
    FileDropped(PathBuf),
}

/// Run blocking sync work on tokio's blocking pool and deliver the result.
fn blocking<T, F>(work: F) -> impl std::future::Future<Output = Result<T, String>>
where
    F: FnOnce() -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    async move {
        match tokio::task::spawn_blocking(work).await {
            Ok(r) => r,
            Err(e) => Err(format!("worker task failed: {e}")),
        }
    }
}

fn detect_kit() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("LUNA_FAIRBENCH_KIT") {
        if !p.trim().is_empty() {
            candidates.push(PathBuf::from(p));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets").join("fairbench-kit"));
        candidates.push(cwd.join("fairbench-kit"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join("fairbench-kit"));
            candidates.push(dir.join("fairbench-kit"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("assets").join("fairbench-kit"));
            }
        }
    }
    candidates
        .into_iter()
        .find(|p| p.join("run_fairbench.ps1").exists())
}

fn fmt_countdown(secs: i64) -> String {
    if secs <= 0 {
        return "expired".to_string();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h}h {m:02}m {s:02}s")
}

fn status_color(s: &DraftStatus) -> Color {
    match s {
        DraftStatus::Pending => Color::from_rgb8(90, 140, 220),
        DraftStatus::Sent => Color::from_rgb8(60, 170, 90),
        DraftStatus::LateAccepted | DraftStatus::PendingReview | DraftStatus::NotCounted => Color::from_rgb8(190, 160, 60),
        DraftStatus::QuarantinedPii => Color::from_rgb8(210, 70, 60),
        DraftStatus::HardwareMismatch => Color::from_rgb8(210, 110, 40),
        DraftStatus::DeadExpired => Color::from_rgb8(120, 120, 130),
    }
}

/// Badge colour for a gate/overall display status (already uppercased
/// by the receipt layer or uppercased here for overall values).
fn gate_status_color(status: &str) -> Color {
    match status.trim().to_ascii_uppercase().as_str() {
        "PASS" => Color::from_rgb8(35, 95, 55),
        "FAIL" | "REJECT" => Color::from_rgb8(165, 35, 30),
        "MANUAL" => Color::from_rgb8(170, 100, 25),
        "HOLD" => Color::from_rgb8(120, 95, 25),
        _ => Color::from_rgb8(90, 90, 100),
    }
}

fn gate_run_overall_label(listing: &GateRunListing) -> String {
    listing.overall.clone().unwrap_or_else(|| "-".to_string())
}

fn console_values_held_line(held: Option<bool>) -> String {
    match held {
        Some(true) => "consoleValuesHeld: true".to_string(),
        Some(false) => "consoleValuesHeld: false".to_string(),
        None => "consoleValuesHeld: unknown".to_string(),
    }
}

fn gate_parity_line(
    receipt_parity: Option<&(String, String)>,
    fair_parity_status: Option<&str>,
) -> String {
    match receipt_parity {
        Some((status, detail)) if !detail.trim().is_empty() => {
            format!("parity: {status} - {}", detail.trim())
        }
        Some((status, _)) => format!("parity: {status}"),
        None => match fair_parity_status {
            Some(status) if !status.trim().is_empty() => {
                format!(
                    "parity: {} (from fair.json; receipt parity not recorded)",
                    status.trim()
                )
            }
            _ => "parity: not recorded (legacy receipt)".to_string(),
        },
    }
}

fn now_hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// Maximum size of `workbench.log` before it rotates to `workbench.log.1`.
const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Resolve the directory holding `workbench.log` (pure, for tests).
/// A non-empty override wins; otherwise `logs/` under the portable
/// base directory (see `Settings::app_data_dir`).
fn resolve_workbench_log_dir(override_dir: Option<&str>, base_dir: &Path) -> PathBuf {
    if let Some(dir) = override_dir {
        let dir = dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    base_dir.join("logs")
}

/// Directory for the persistent Workbench log:
/// `$ACTIVITY_WORKBENCH_LOG_DIR` when set, else `<portable base>/logs`.
fn workbench_log_dir() -> PathBuf {
    let override_dir = std::env::var("ACTIVITY_WORKBENCH_LOG_DIR").ok();
    resolve_workbench_log_dir(override_dir.as_deref(), &Settings::app_data_dir())
}

fn workbench_log_path_under(log_dir: &Path) -> PathBuf {
    log_dir.join("workbench.log")
}

fn workbench_log_path() -> PathBuf {
    workbench_log_path_under(&workbench_log_dir())
}

fn rotated_log_path(path: &Path) -> PathBuf {
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".1");
    PathBuf::from(rotated)
}

/// Rotate `path` to `path.1` (replacing any previous `.1`) when it is
/// larger than `max_bytes`. Errors are returned for the caller to
/// swallow/record, never panicked on.
fn rotate_log_if_needed(path: &Path, max_bytes: u64) -> Result<(), String> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() > max_bytes => {
            let rotated = rotated_log_path(path);
            match std::fs::remove_file(&rotated) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("remove old rotated log {}: {e}", rotated.display())),
            }
            std::fs::rename(path, &rotated).map_err(|e| {
                format!(
                    "rotate log {} -> {}: {e}",
                    path.display(),
                    rotated.display()
                )
            })
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("stat log {}: {e}", path.display())),
    }
}

/// Append one UTF-8 line (plus a trailing newline when absent) to
/// `path`, creating parent directories and rotating first when the
/// existing file exceeds `max_bytes`.
fn append_log_line_to_file_with_limit(
    path: &Path,
    line: &str,
    max_bytes: u64,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create log dir {}: {e}", parent.display()))?;
        }
    }
    rotate_log_if_needed(path, max_bytes)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("open log {}: {e}", path.display()))?;
    file.write_all(line.as_bytes())
        .map_err(|e| format!("write log {}: {e}", path.display()))?;
    if !line.ends_with('\n') {
        file.write_all(b"\n")
            .map_err(|e| format!("write log {}: {e}", path.display()))?;
    }
    Ok(())
}

fn append_log_line_to_file(path: &Path, line: &str) -> Result<(), String> {
    append_log_line_to_file_with_limit(path, line, LOG_MAX_BYTES)
}

/// `workbench.latest.log` beside a history log path: same directory,
/// truncated fresh on each launch and appended for that session.
fn latest_log_path_for(log_path: &Path) -> PathBuf {
    match log_path.parent() {
        Some(parent) => parent.join("workbench.latest.log"),
        None => PathBuf::from("workbench.latest.log"),
    }
}

/// Append without rotation (the latest-session file).
fn append_latest_log_line(path: &Path, line: &str) -> Result<(), String> {
    append_log_line_to_file_with_limit(path, line, u64::MAX)
}

/// Start the latest-session file fresh: create parent directories and
/// truncate any previous session's lines.
fn truncate_latest_log_file(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create log dir {}: {e}", parent.display()))?;
        }
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|e| format!("truncate latest log {}: {e}", path.display()))?;
    Ok(())
}

static PANIC_HOOK_ONCE: Once = Once::new();
static PANIC_LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Install the panic hook once: append `PANIC <payload>` + location to
/// the log file, then chain to the previously installed hook. All I/O
/// failures are swallowed so a panic can never cascade into a second one.
fn install_panic_hook(log_path: PathBuf) {
    PANIC_HOOK_ONCE.call_once(|| {
        let _ = PANIC_LOG_PATH.set(log_path);
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                s.to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic payload".to_string()
            };
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "unknown location".to_string());
            let line = format!("{} [error] PANIC {payload} at {location}", now_hms());
            if let Some(path) = PANIC_LOG_PATH.get() {
                let _ = append_log_line_to_file(path, &line);
                let latest = latest_log_path_for(path);
                let _ = append_latest_log_line(&latest, &line);
            }
            previous_hook(info);
        }));
    });
}

/// Parity-auditor writes dirty bundles to `<portable base>/dirty/`.
fn dirty_dir() -> PathBuf {
    Settings::app_data_dir().join("dirty")
}

/// Parse an `AV-...` run code (and an optional following S/X console token)
/// out of a bundle or folder name such as `AV-1234_S_DIRTY-PARITY.7z`.
fn parse_run_code(name: &str) -> Option<(String, Option<String>)> {
    let upper = name.to_ascii_uppercase();
    let pos = upper.find("AV-")?;
    let rest_start = pos + 3;
    let mut end = rest_start;
    for &b in name.as_bytes().iter().skip(rest_start) {
        let c = b as char;
        if c.is_ascii_alphanumeric() || c == '-' {
            end += 1;
        } else {
            break;
        }
    }
    if end - rest_start < 2 {
        return None;
    }
    let code = name.get(pos..end)?.to_string();
    let console = {
        let after = name.get(end..).unwrap_or("");
        let tok = after.trim_start_matches('_');
        let first = tok.chars().next();
        match first {
            Some(c) if c.eq_ignore_ascii_case(&'s') || c.eq_ignore_ascii_case(&'x') => {
                let second_ok = tok.len() == 1
                    || matches!(tok.as_bytes().get(1), Some(b'_') | Some(b'-') | Some(b'.'));
                if second_ok {
                    Some(c.to_ascii_uppercase().to_string())
                } else {
                    None
                }
            }
            _ => None,
        }
    };
    Some((code, console))
}

/// Parse a `FAIRBENCH_ZIP=<path>` marker from one runner stdout line.
/// The runner prints this only for a delivered (scrubbed) result ZIP,
/// including crashed-run result ZIPs. Trailing joined-tail separators
/// (`" | "`) and surrounding quotes are stripped; paths with spaces are
/// kept whole.
fn parse_fairbench_zip_line(line: &str) -> Option<String> {
    let pos = line.find("FAIRBENCH_ZIP=")?;
    let rest = &line[pos + "FAIRBENCH_ZIP=".len()..];
    let rest = rest.split(" | ").next().unwrap_or(rest).trim();
    let rest = rest.trim_matches(|c| c == '"' || c == '\'').trim();
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

/// Last `FAIRBENCH_ZIP=` value among `lines`, if any (the final delivery
/// line is authoritative when a runner prints more than one).
fn scan_fairbench_zip<'a>(lines: impl Iterator<Item = &'a str>) -> Option<String> {
    lines.filter_map(parse_fairbench_zip_line).last()
}

/// One live telemetry sample parsed from a runner stdout line. Fields are
/// optional because the kit emits partial lines: `Telemetry fps=N` (no
/// vram yet), `Telemetry fps=N vram=N MB`, and
/// `In world after Xs (draws=N, fps=N)` (no vram).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct LiveTelemetrySample {
    fps: Option<f64>,
    vram_mb: Option<f64>,
    draws: Option<u64>,
    in_world_secs: Option<f64>,
}

impl LiveTelemetrySample {
    fn has_any(&self) -> bool {
        self.fps.is_some()
            || self.vram_mb.is_some()
            || self.draws.is_some()
            || self.in_world_secs.is_some()
    }

    /// Merge a newer partial sample: fields present in `other` overwrite,
    /// fields absent in `other` keep their last known value.
    fn merge(&mut self, other: LiveTelemetrySample) {
        if other.fps.is_some() {
            self.fps = other.fps;
        }
        if other.vram_mb.is_some() {
            self.vram_mb = other.vram_mb;
        }
        if other.draws.is_some() {
            self.draws = other.draws;
        }
        if other.in_world_secs.is_some() {
            self.in_world_secs = other.in_world_secs;
        }
    }
}

fn fmt_telemetry_number(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15 {
        format!("{}", v as i64)
    } else {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

/// Compact status text for the runner card, e.g.
/// `fps=144 vram=8123 MB draws=4521`. Absent fields are omitted, so an
/// empty sample formats to an empty string (callers check `has_any`).
fn live_telemetry_line(sample: &LiveTelemetrySample) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(fps) = sample.fps {
        parts.push(format!("fps={}", fmt_telemetry_number(fps)));
    }
    if let Some(vram_mb) = sample.vram_mb {
        parts.push(format!("vram={} MB", fmt_telemetry_number(vram_mb)));
    }
    if let Some(draws) = sample.draws {
        parts.push(format!("draws={draws}"));
    }
    parts.join(" ")
}

/// Terminal/live markers accumulated from the runner stdout loop and
/// delivered with `FairBenchFinished` (the same authoritative-tail
/// pattern as `FAIRBENCH_ZIP=`): the last telemetry sample merged over
/// the whole run, plus the last scrub-failed / cancelled marker values.
#[derive(Debug, Clone, Default, PartialEq)]
struct FairBenchRunTail {
    telemetry: LiveTelemetrySample,
    scrub_failed: Option<String>,
    cancelled: Option<String>,
}

impl FairBenchRunTail {
    fn apply(&mut self, event: FairBenchLineEvent) {
        match event {
            FairBenchLineEvent::Telemetry(sample) => self.telemetry.merge(sample),
            FairBenchLineEvent::ScrubFailed(run_id) => self.scrub_failed = Some(run_id),
            FairBenchLineEvent::Cancelled(dir) => self.cancelled = Some(dir),
        }
    }
}

/// Value after a `MARKER=` prefix on one runner line. Mirrors the
/// `FAIRBENCH_ZIP=` trimming: joined-tail separators (`" | "`) and
/// surrounding quotes are stripped. With `first_token` the value ends
/// at the first whitespace (run ids); otherwise the whole rest is kept
/// because directory paths may contain spaces.
fn parse_marker_value(line: &str, marker: &str, first_token: bool) -> Option<String> {
    let pos = line.find(marker)?;
    let rest = &line[pos + marker.len()..];
    let rest = rest.split(" | ").next().unwrap_or(rest).trim();
    let rest = if first_token {
        rest.split_whitespace().next().unwrap_or("")
    } else {
        rest
    };
    let rest = rest.trim_matches(|c| c == '"' || c == '\'').trim();
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

/// Numeric value following `key=` at a token boundary (start of line or
/// preceded by whitespace, `(` or `,`), so substrings like `xfps=` do
/// not count. Thousands separators (`,`) in the value are ignored.
/// Returns `None` when the key is absent or its value is not numeric.
fn parse_number_after_key(line: &str, key: &str) -> Option<f64> {
    let bytes = line.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = line[search_from..].find(key) {
        let pos = search_from + rel;
        let boundary = pos == 0 || matches!(bytes[pos - 1], b' ' | b'\t' | b'(' | b',');
        if boundary {
            let rest = &line[pos + key.len()..];
            let token: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == ',')
                .filter(|c| *c != ',')
                .collect();
            return token.parse::<f64>().ok().filter(|v| v.is_finite());
        }
        search_from = pos + key.len();
    }
    None
}

fn parse_in_world_secs(line: &str) -> Option<f64> {
    let pos = line.find("In world after ")?;
    let rest = &line[pos + "In world after ".len()..];
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    token.parse::<f64>().ok().filter(|v| v.is_finite())
}

#[derive(Debug, Clone, PartialEq)]
enum FairBenchLineEvent {
    Telemetry(LiveTelemetrySample),
    ScrubFailed(String),
    Cancelled(String),
}

/// Parse one runner stdout line into a live/terminal event, if any.
/// Terminal markers (`FAIRBENCH_SCRUB_FAILED=<runId>`,
/// `FAIRBENCH_CANCELLED=<dir>`) win over telemetry on the same line.
/// A telemetry event requires an `fps=` or `vram=` value; the
/// `In world after Xs (draws=N, fps=N)` line qualifies via its `fps=`.
fn parse_fairbench_line(line: &str) -> Option<FairBenchLineEvent> {
    if let Some(run_id) = parse_marker_value(line, "FAIRBENCH_SCRUB_FAILED=", true) {
        return Some(FairBenchLineEvent::ScrubFailed(run_id));
    }
    if let Some(dir) = parse_marker_value(line, "FAIRBENCH_CANCELLED=", false) {
        return Some(FairBenchLineEvent::Cancelled(dir));
    }
    let sample = LiveTelemetrySample {
        fps: parse_number_after_key(line, "fps="),
        vram_mb: parse_number_after_key(line, "vram="),
        draws: parse_number_after_key(line, "draws=")
            .filter(|v| *v >= 0.0)
            .map(|v| v as u64),
        in_world_secs: parse_in_world_secs(line),
    };
    if sample.fps.is_some() || sample.vram_mb.is_some() {
        Some(FairBenchLineEvent::Telemetry(sample))
    } else {
        None
    }
}

/// Console letter for a FairBench launch profile (`series-s`/`series-x`).
fn console_from_fairbench_profile(profile: &str) -> Option<String> {
    match profile.trim().to_ascii_lowercase().as_str() {
        "series-s" | "s" => Some("S".to_string()),
        "series-x" | "x" => Some("X".to_string()),
        _ => None,
    }
}

/// Single-console letter (`"S"`/`"X"`, trimmed, case-insensitive) for a
/// spec console value; `None` for `"BOTH"`, empty, or unknown values.
fn single_console_letter(console: &str) -> Option<String> {
    match console.trim().to_ascii_uppercase().as_str() {
        "S" => Some("S".to_string()),
        "X" => Some("X".to_string()),
        _ => None,
    }
}

/// A stored console value normalized to a valid picker value: `"S"`/`"X"`
/// pass through (trimmed/uppercased), anything else falls back to `"S"`.
fn normalized_console_or_s(console: &str) -> String {
    single_console_letter(console).unwrap_or_else(|| "S".to_string())
}

/// What a loaded claim (matched by the current run code) dictates for
/// the runner console. This is the single source of truth shared by
/// the runner card UI, the draft builder, and FairBench launch.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ClaimRunnerConsole {
    /// The claim sets exactly one console; the runner must use it.
    Forced(String),
    /// The matched claim allows both consoles (a literal `"BOTH"` spec,
    /// or the expanded S+X spec pair sharing one run code): free choice.
    Both,
    /// No run code, or no loaded assignment matches it: free choice.
    NoClaim,
}

/// Derive the runner-console source for the claim matching `run_code`
/// among the loaded (expanded) `assignments`. Matching is trimmed and
/// case-insensitive, so pasting a run code from `/claim` matches even
/// before the user clicks **Use**. `"BOTH"` is always expanded into
/// separate S and X specs carrying the same run code
/// (`expand_assignments`), so a both-consoles claim shows up either as
/// a literal `"BOTH"` spec or as both letters for one code; both leave
/// the console a free choice.
fn claim_runner_console(assignments: &[RunSpec], run_code: &str) -> ClaimRunnerConsole {
    let current = run_code.trim();
    if current.is_empty() {
        return ClaimRunnerConsole::NoClaim;
    }
    let (mut seen_s, mut seen_x, mut seen_both, mut seen_unknown, mut matched) =
        (false, false, false, false, false);
    for a in assignments
        .iter()
        .filter(|a| a.run_code.trim().eq_ignore_ascii_case(current))
    {
        matched = true;
        match a.console.trim().to_ascii_uppercase().as_str() {
            "S" => seen_s = true,
            "X" => seen_x = true,
            "BOTH" => seen_both = true,
            _ => seen_unknown = true,
        }
    }
    if !matched {
        ClaimRunnerConsole::NoClaim
    } else if seen_both || (seen_s && seen_x) {
        ClaimRunnerConsole::Both
    } else if seen_unknown {
        // Unrecognized console on the matched claim: never force.
        ClaimRunnerConsole::NoClaim
    } else if seen_s {
        ClaimRunnerConsole::Forced("S".to_string())
    } else if seen_x {
        ClaimRunnerConsole::Forced("X".to_string())
    } else {
        ClaimRunnerConsole::NoClaim
    }
}

/// The console letter forced by the claim matching `run_code`, if any
/// (`"S"`/`"X"`); `None` leaves the runner console a free choice.
fn forced_console_for_run_code(assignments: &[RunSpec], run_code: &str) -> Option<String> {
    match claim_runner_console(assignments, run_code) {
        ClaimRunnerConsole::Forced(c) => Some(c),
        _ => None,
    }
}

/// Console fields to store after **Use** loads `spec`: a single-console
/// spec syncs both the runner console and the draft `console_choice`
/// to its console; a `"BOTH"`/unknown spec leaves both fields at their
/// current (normalized) values so the pickers stay usable.
fn consoles_after_using_assignment(
    spec: &RunSpec,
    fairbench_console: &str,
    console_choice: &str,
) -> (String, String) {
    if let Some(c) = single_console_letter(&spec.console) {
        (c.clone(), c)
    } else {
        (
            normalized_console_or_s(fairbench_console),
            normalized_console_or_s(console_choice),
        )
    }
}

/// Console fields after the run-code field changes: when the new code
/// matches a single-console claim, sync both fields to the claim
/// console; otherwise (no match, both-consoles claim, cleared field)
/// leave both fields untouched so manual picks are never fought.
fn sync_consoles_for_run_code(
    assignments: &[RunSpec],
    run_code: &str,
    fairbench_console: &str,
    console_choice: &str,
) -> (String, String) {
    match forced_console_for_run_code(assignments, run_code) {
        Some(c) => (c.clone(), c),
        None => (fairbench_console.to_string(), console_choice.to_string()),
    }
}

/// FairBench launch profile (`series-s`/`series-x`) for a console
/// letter; anything other than `"X"` launches Series S, as before.
fn fairbench_profile_for_console(console: &str) -> &'static str {
    if single_console_letter(console).as_deref() == Some("X") {
        "series-x"
    } else {
        "series-s"
    }
}

/// Human label for a console letter or `"BOTH"`, shown next to the runner picker.
fn fairbench_profile_label(console: &str) -> &'static str {
    if console.trim().eq_ignore_ascii_case("BOTH") {
        "Both \u{2014} Series S (1080p) then Series X (4K), 2-pass each"
    } else {
        match fairbench_profile_for_console(console) {
            "series-x" => "Series X 4K (series-x)",
            _ => "Series S 1080p (series-s)",
        }
    }
}

/// Read-only badge text for a claim-forced runner console, e.g.
/// `S — Series S 1080p (series-s) (from claim)`.
fn forced_console_badge_label(console: &str) -> String {
    let c = normalized_console_or_s(console);
    format!("{c} — {} (from claim)", fairbench_profile_label(&c))
}

/// Effective runner console for a launch: the claim-forced console
/// when the current run code matches a single-console claim, else the
/// (normalized) dropdown/manual console.
fn resolve_fairbench_console(
    assignments: &[RunSpec],
    run_code: &str,
    dropdown_console: &str,
) -> String {
    forced_console_for_run_code(assignments, run_code)
        .unwrap_or_else(|| normalized_console_or_s(dropdown_console))
}

/// Effective FairBench launch profile: the forced claim console wins
/// over the dropdown whenever a single-console claim matches.
fn resolve_fairbench_launch_profile(
    assignments: &[RunSpec],
    run_code: &str,
    dropdown_console: &str,
) -> &'static str {
    fairbench_profile_for_console(&resolve_fairbench_console(
        assignments,
        run_code,
        dropdown_console,
    ))
}

/// Upper bounds mirroring the kit script's `ValidateRange` attributes
/// (`-MaxBackgroundCpuPct`/`-MaxBackgroundGpuPct` 0-100,
/// `-IdleTimeoutSec` 0-3600).
const MAX_IDLE_PCT: f64 = 100.0;
const MAX_IDLE_TIMEOUT_SEC: u32 = 3600;

/// Format a background-load percent for a text field or a launch arg
/// (`15.0` -> `"15"`, `12.5` -> `"12.5"`).
fn format_idle_pct(value: f64) -> String {
    value.to_string()
}

/// Clamp a background-load percent into the kit script's 0-100 range.
/// Non-finite values (only reachable via a hand-edited settings file)
/// fall back to the supplied kit default.
fn clamp_idle_pct(value: f64, default: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, MAX_IDLE_PCT)
    } else {
        default
    }
}

/// Parse a percent text field; `None` keeps the last valid setting.
fn parse_idle_pct(text: &str) -> Option<f64> {
    let value: f64 = text.trim().parse().ok()?;
    if value.is_finite() {
        Some(value.clamp(0.0, MAX_IDLE_PCT))
    } else {
        None
    }
}

/// Parse the idle-timeout seconds text field (clamped to the kit
/// script's 0-3600 range); `None` keeps the last valid setting.
fn parse_idle_timeout_sec(text: &str) -> Option<u32> {
    let value: u32 = text.trim().parse().ok()?;
    Some(value.min(MAX_IDLE_TIMEOUT_SEC))
}

/// Idle-preflight arguments for `run_fairbench.ps1`. Following the
/// existing always-explicit `-ExePath`/`-Profile` style only for the
/// mandatory pair, the optional idle settings are passed only when
/// they differ from the kit defaults (on, CPU 15%, GPU 20%, 120s), so
/// a default launch stays byte-identical for older kit copies.
/// Disabling passes the canonical `-NoIdlePreflight` opt-out.
fn idle_preflight_launch_args(settings: &Settings) -> Vec<String> {
    let mut args = Vec::new();
    if !settings.idle_preflight {
        args.push("-NoIdlePreflight".to_string());
    }
    let cpu_pct = clamp_idle_pct(
        settings.max_background_cpu_pct,
        DEFAULT_MAX_BACKGROUND_CPU_PCT,
    );
    if cpu_pct != DEFAULT_MAX_BACKGROUND_CPU_PCT {
        args.push("-MaxBackgroundCpuPct".to_string());
        args.push(format_idle_pct(cpu_pct));
    }
    let gpu_pct = clamp_idle_pct(
        settings.max_background_gpu_pct,
        DEFAULT_MAX_BACKGROUND_GPU_PCT,
    );
    if gpu_pct != DEFAULT_MAX_BACKGROUND_GPU_PCT {
        args.push("-MaxBackgroundGpuPct".to_string());
        args.push(format_idle_pct(gpu_pct));
    }
    let timeout_sec = settings.idle_timeout_sec.min(MAX_IDLE_TIMEOUT_SEC);
    if timeout_sec != DEFAULT_IDLE_TIMEOUT_SEC {
        args.push("-IdleTimeoutSec".to_string());
        args.push(timeout_sec.to_string());
    }
    args
}

/// Full PowerShell argument tail for a FairBench launch:
/// `-ExecutionPolicy Bypass -File <script> -ExePath <exe>
/// -Profile <profile>` plus any non-default idle-preflight args.
fn fairbench_launch_args(
    script: &Path,
    exe: &str,
    profile: &str,
    settings: &Settings,
) -> Vec<String> {
    let mut args = vec![
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-File".to_string(),
        script.display().to_string(),
        "-ExePath".to_string(),
        exe.to_string(),
        "-Profile".to_string(),
        profile.to_string(),
    ];
    args.extend(idle_preflight_launch_args(settings));
    args
}

fn launch_args_for_run(
    script: &Path,
    exe: &str,
    profile: &str,
    settings: &Settings,
    code: &str,
) -> Vec<String> {
    let mut args = fairbench_launch_args(script, exe, profile, settings);
    args.extend(["-GameExe".into(), settings.game_exe.trim().to_string()]);
    if !code.is_empty() {
        args.extend(["-RunCode".into(), code.to_string()]);
    }
    args.push(
        if settings.send_screenshots {
            "-IncludeScreenshotsInZip"
        } else {
            "-NoScreenshots"
        }
        .into(),
    );
    args
}

// FairBench names a cancelled folder with a run ID. The code and profile
// are stored separately, sometimes with a UTF-8 BOM by Windows PowerShell.
fn failed_run_identity(dir: &Path, name: &str) -> Option<(String, Option<String>)> {
    fn metadata(path: PathBuf) -> Option<serde_json::Value> {
        let mut data = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(1024 * 1024)
            .read_to_end(&mut data)
            .ok()?;
        serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data)).ok()
    }
    let manifest = metadata(dir.join("manifest.json")).unwrap_or_default();
    let info = metadata(dir.join("run-info.json")).unwrap_or_default();
    let file_id = parse_run_code(name);
    let mut code = None;
    for raw in [
        manifest["runCode"].as_str(),
        info["code"].as_str(),
        file_id.as_ref().map(|id| id.0.as_str()),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .filter(|v| !v.is_empty())
    {
        if !run_queue::valid_code(raw)
            || code
                .as_deref()
                .is_some_and(|c: &str| !c.eq_ignore_ascii_case(raw))
        {
            return None;
        }
        code = Some(raw.to_ascii_uppercase());
    }
    let profile = manifest["profile"]
        .as_str()
        .and_then(console_from_fairbench_profile);
    let fallback = file_id.and_then(|id| id.1);
    if profile.is_some() && fallback.is_some() && profile != fallback {
        return None;
    }
    Some((code?, profile.or(fallback)))
}

/// List dirty-parity bundles plus failed-run folders from local sources.
/// Runs on a blocking worker; the filesystem reads must stay off update/view.
fn list_dirty_runs(kit: Option<PathBuf>) -> Vec<DirtyRun> {
    let mut out: Vec<DirtyRun> = Vec::new();
    let dir = dirty_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut bundles: Vec<DirtyRun> = Vec::new();
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.to_ascii_uppercase().ends_with("_DIRTY-PARITY.7Z") {
                continue;
            }
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let (run_code, console) = match parse_run_code(&name) {
                Some((c, s)) => (Some(c), s),
                None => (None, None),
            };
            bundles.push(DirtyRun {
                name,
                path,
                kind: DirtyKind::ParityBundle,
                size_bytes: size,
                run_code,
                console,
            });
        }
        bundles.sort_by(|a, b| a.name.cmp(&b.name));
        out.extend(bundles);
    }
    // Failed runs: every subfolder of a local failed_runs source.
    let mut failed_sources: Vec<PathBuf> = vec![Settings::app_data_dir().join("failed_runs")];
    if let Some(k) = &kit {
        failed_sources.push(k.join("failed_runs"));
    }
    if let Some(k) = detect_kit() {
        failed_sources.push(k.join("failed_runs"));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut failed: Vec<DirtyRun> = Vec::new();
    for src in failed_sources {
        if !src.is_dir() {
            continue;
        }
        if let Ok(rd) = std::fs::read_dir(&src) {
            for entry in rd.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let key = path.display().to_string();
                if !seen.insert(key) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let (run_code, console) = match failed_run_identity(&path, &name) {
                    Some((c, s)) => (Some(c), s),
                    None => (None, None),
                };
                failed.push(DirtyRun {
                    name,
                    path,
                    kind: DirtyKind::FailedRun,
                    size_bytes: 0,
                    run_code,
                    console,
                });
            }
        }
    }
    failed.sort_by(|a, b| a.name.cmp(&b.name));
    out.extend(failed);
    out
}

fn push_shared_line(buffer: &Arc<Mutex<VecDeque<String>>>, line: String) {
    if let Ok(mut q) = buffer.lock() {
        q.push_back(line);
        while q.len() > 400 {
            q.pop_front();
        }
    }
}

fn extract_entry(
    raw_name: &str,
    declared_size: u64,
    reader: &mut dyn Read,
    dest_dir: &Path,
    budget: &mut usize,
    count: &mut usize,
) -> Result<(), String> {
    use workbench_core::scrub::{
        validate_archive_entry_path, MAX_ZIP_ENTRIES, MAX_ZIP_MEMBER_BYTES,
        MAX_ZIP_TOTAL_UNCOMPRESSED,
    };
    let safe_name = validate_archive_entry_path(raw_name).map_err(|e| e.to_string())?;
    if declared_size > MAX_ZIP_MEMBER_BYTES as u64 {
        return Err(format!("Archive member {raw_name:?} exceeds size limit."));
    }
    *count += 1;
    if *count > MAX_ZIP_ENTRIES {
        return Err(format!(
            "Archive exceeds maximum entry count ({MAX_ZIP_ENTRIES})."
        ));
    }
    let limit = (MAX_ZIP_MEMBER_BYTES as u64).saturating_add(1);
    let mut data: Vec<u8> = Vec::new();
    reader
        .take(limit)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > MAX_ZIP_MEMBER_BYTES {
        return Err("Archive member exceeds size limit.".to_string());
    }
    *budget += data.len();
    if *budget > MAX_ZIP_TOTAL_UNCOMPRESSED {
        return Err("Archive total uncompressed size limit exceeded.".to_string());
    }
    let mut dest = dest_dir.to_path_buf();
    for part in safe_name.split('/') {
        dest.push(part);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&dest, &data).map_err(|e| e.to_string())?;
    Ok(())
}

/// Extract one solid `.7z` dirty bundle into `dest_dir` with the same
/// caps and path validation as activity-core's archive scanner. The
/// extracted tree is then fed to the normal draft builder, which scrubs
/// it again fail-closed before anything can be sent.
fn extract_7z_bundle(bundle: &Path, dest_dir: &Path) -> Result<(), String> {
    use sevenz_rust2::{ArchiveReader, EntryDecision, Password};
    use workbench_core::scrub::MAX_ZIP_BYTES;
    let raw = std::fs::read(bundle).map_err(|e| format!("read bundle: {e}"))?;
    if raw.len() > MAX_ZIP_BYTES {
        return Err(format!(
            "Archive exceeds maximum compressed size ({MAX_ZIP_BYTES} bytes)."
        ));
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let mut reader = ArchiveReader::new(Cursor::new(raw), Password::empty())
        .map_err(|e| format!("7z error: {e}"))?;
    let mut stored: Option<String> = None;
    let mut budget = 0usize;
    let mut count = 0usize;
    let result = reader.for_each_entries_with_decision(|entry, r| {
        if stored.is_some() {
            return Ok(EntryDecision::Stop);
        }
        if entry.is_directory || entry.is_anti_item {
            return Ok(EntryDecision::Continue);
        }
        let name = entry.name.clone();
        let size = entry.size;
        match extract_entry(&name, size, r, dest_dir, &mut budget, &mut count) {
            Ok(()) => Ok(EntryDecision::Continue),
            Err(e) => {
                stored = Some(e);
                Ok(EntryDecision::Stop)
            }
        }
    });
    if let Some(e) = stored {
        return Err(e);
    }
    result.map_err(|e| format!("7z error: {e}"))?;
    if count == 0 {
        return Err("dirty bundle contains no files".to_string());
    }
    Ok(())
}

/// Open a workspace source file (transparency modal links) with the
/// platform opener. Paths are internal constants, verified on disk first.
fn open_source_file(rel: &str) -> Result<String, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(rel));
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..5 {
            if let Some(d) = &dir {
                candidates.push(d.join(rel));
                dir = d.parent().map(|p| p.to_path_buf());
            } else {
                break;
            }
        }
    }
    let found = candidates.into_iter().find(|p| p.is_file());
    let path = match found {
        Some(p) => p,
        None => {
            return Err(format!(
                "source file not found: {rel} (searched relative to the working directory and executable folder)"
            ))
        }
    };
    #[cfg(windows)]
    let spawned = Command::new("cmd")
        .arg("/C")
        .arg("start")
        .arg("")
        .arg(&path)
        .spawn();
    #[cfg(target_os = "macos")]
    let spawned = Command::new("open").arg(&path).spawn();
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let spawned = Command::new("xdg-open").arg(&path).spawn();
    spawned.map_err(|e| format!("failed to open {rel}: {e}"))?;
    Ok(format!("opened {rel}"))
}

/// Folder containing `log_path` (its parent), falling back to the
/// resolved log directory when the path has no usable parent.
fn log_folder_for(log_path: &Path) -> PathBuf {
    match log_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => workbench_log_dir(),
    }
}

/// Open the logs folder with the platform file manager. Create-dir
/// and spawn failures become `Err` strings for a warning toast; this
/// never panics.
fn open_log_folder(dir: &Path) -> Result<String, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("create log folder {}: {e}", dir.display()))?;
    #[cfg(windows)]
    let spawned = Command::new("explorer.exe").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let spawned = Command::new("open").arg(dir).spawn();
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let spawned = Command::new("xdg-open").arg(dir).spawn();
    spawned.map_err(|e| format!("failed to open log folder {}: {e}", dir.display()))?;
    Ok(format!("opened log folder {}", dir.display()))
}

fn file_drop_filter(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::FileDropped(path)) => {
            Some(Message::FileDropped(path))
        }
        _ => None,
    }
}

/// Site builds the manual picker may offer: every non-removed build with a
/// fetchable git or release URL (verified first in site rank order, followed
/// by unverified labeled `[unverified]`). File-host links (`gofile`, `fluxer`)
/// and Radicle web links are excluded.
fn buildable_site_builds(site_builds: &[SiteBuild]) -> Vec<SiteBuild> {
    let mut kept: Vec<SiteBuild> = site_builds
        .iter()
        .filter(|b| {
            !b.removed
                && b.repo_url
                    .as_deref()
                    .map(is_cloneable_site_url)
                    .unwrap_or(false)
        })
        .cloned()
        .collect();
    kept.sort_by_key(|b| !b.verified);
    kept
}

/// One-line, length-capped status text (build errors carry a whole
/// output tail; the status label shows only the first line, clipped).
fn truncate_status_line(text: &str, max_chars: usize) -> String {
    let first = text.lines().next().unwrap_or("").trim();
    if first.chars().count() <= max_chars {
        first.to_string()
    } else {
        let clipped: String = first.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{clipped}…")
    }
}

/// A newer GitHub release found by the update check, stored for the
/// persistent banner and optional verified in-place self-update.
#[derive(Debug, Clone, PartialEq)]
struct UpdateInfo {
    tag_name: String,
    html_url: String,
    windows_zip_url: Option<String>,
    windows_zip_name: Option<String>,
    windows_zip_sha256: Option<String>,
    sha256sums_url: Option<String>,
}

impl UpdateInfo {
    fn can_update_in_place(&self) -> bool {
        self.windows_zip_url.is_some()
    }

    fn to_release_info(&self) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: self.tag_name.clone(),
            name: None,
            html_url: self.html_url.clone(),
            published_at: None,
            prerelease: false,
            draft: false,
            windows_zip_url: self.windows_zip_url.clone(),
            windows_zip_name: self.windows_zip_name.clone(),
            windows_zip_sha256: self.windows_zip_sha256.clone(),
            sha256sums_url: self.sha256sums_url.clone(),
        }
    }
}

impl From<&ReleaseInfo> for UpdateInfo {
    fn from(info: &ReleaseInfo) -> Self {
        Self {
            tag_name: info.tag_name.clone(),
            html_url: info.html_url.clone(),
            windows_zip_url: info.windows_zip_url.clone(),
            windows_zip_name: info.windows_zip_name.clone(),
            windows_zip_sha256: info.windows_zip_sha256.clone(),
            sha256sums_url: info.sha256sums_url.clone(),
        }
    }
}

/// `0.6.1` / `v0.6.1` / `V0.6.1` all display as `v0.6.1`.
fn normalize_version_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    let core = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    format!("v{core}")
}

/// Toast text for a newer release, e.g.
/// `Update available: v0.6.1 (you have v0.6.0) — <url>`.
fn update_available_toast(latest_tag: &str, current_version: &str, html_url: &str) -> String {
    format!(
        "Update available: {} (you have {}) — {}",
        normalize_version_tag(latest_tag),
        normalize_version_tag(current_version),
        html_url.trim()
    )
}

/// Toast text when the compiled version is already the latest, e.g.
/// `activity-workbench v0.6.0 is up to date`.
fn up_to_date_toast(current_version: &str) -> String {
    format!(
        "activity-workbench {} is up to date",
        normalize_version_tag(current_version)
    )
}

/// Banner text for a stored update, e.g. `Update available: v0.6.1`
/// (paired with the "Open release page" button in the banner).
fn update_banner_text(latest_tag: &str) -> String {
    format!("Update available: {}", normalize_version_tag(latest_tag))
}

/// Open a release page URL in the OS browser. Spawn failures become
/// `Err` strings for a warning toast; this never panics and never
/// downloads anything itself.
fn open_release_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("no release page URL to open".to_string());
    }
    #[cfg(windows)]
    let spawned = Command::new("cmd")
        .arg("/C")
        .arg("start")
        .arg("")
        .arg(url)
        .spawn();
    #[cfg(target_os = "macos")]
    let spawned = Command::new("open").arg(url).spawn();
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let spawned = Command::new("xdg-open").arg(url).spawn();
    spawned.map_err(|e| format!("failed to open release page {url}: {e}"))?;
    Ok(format!("opened release page {url}"))
}

struct AppState {
    runner: RunQueue,
    active_tab: Tab,
    palette_open: bool,
    waves: appearance::Waves,
    settings: Settings,
    settings_path: PathBuf,
    settings_warning: Option<String>,
    saved_at: Option<String>,
    pair_code: String,
    advanced_open: bool,
    activity_log_open: bool,
    transparency_modal: TransparencyModalState,
    health_text: String,
    health_ok: Option<bool>,
    confirm_unlink: bool,
    hw_probe: Option<HwProbeSnapshot>,
    hw_probe_error: Option<String>,
    assignments: Vec<RunSpec>,
    assignments_discord: String,
    /// Public activity.wtf build list (see `buildable_site_builds`
    /// for the picker subset), fetched only under the same network
    /// opt-ins as assignments.
    site_builds: Vec<SiteBuild>,
    /// Picker selection as its label (`#id (tag)`); stored (not
    /// derived in `view`) so the `pick_list` can borrow it from
    /// `&self`, like `fairbench_console`.
    selected_site_build_label: Option<String>,
    /// Optional direct git repo URL for standalone clone & build.
    custom_repo_url: String,
    /// Clone/build status label: `idle`, `cloning…`,
    /// `building from claim AV-…`, `ready: <exe>`, or `error: …`.
    build_status: String,
    /// Last streamed clone/build output line while a build runs.
    build_last_line: Option<String>,
    /// Portable base under which `builds/<slug>/` lives. Defaults to
    /// `Settings::app_data_dir()`; tests point it at a temp dir.
    builds_base_dir: PathBuf,
    build_log_buffer: Arc<Mutex<VecDeque<String>>>,
    build_cancel: Arc<AtomicBool>,
    build_pid: Arc<Mutex<Option<u32>>>,
    camera: camera::CameraState,
    game_truekeys_warning: Option<String>,
    build_preflight_warning: Option<String>,
    build_detected_family: Option<String>,
    fairbench_exe: String,
    fairbench_console: String,
    input_path: String,
    run_code: String,
    console_choice: String,
    crashed: bool,
    build_expires_at: Option<i64>,
    queue: DraftQueue,
    drafts: Vec<Draft>,
    dirty_runs: Vec<DirtyRun>,
    gate_runs: Vec<GateRunListing>,
    selected_gate_run: Option<String>,
    gate_run: Option<LoadedGateRun>,
    gate_runs_loading: bool,
    gate_run_loading: bool,
    gate_runs_loaded: bool,
    selected_draft: Option<String>,
    selected_file: Option<String>,
    active_ops: BTreeSet<String>,
    active_run: Option<ActiveRunState>,
    /// Last merged FairBench telemetry sample (live while a run is
    /// active, kept afterwards as the last observed sample).
    fairbench_live_telemetry: Option<LiveTelemetrySample>,
    fairbench_pid: Arc<Mutex<Option<u32>>>,
    fairbench_log_buffer: Arc<Mutex<VecDeque<String>>>,
    log_lines: VecDeque<String>,
    log_path: PathBuf,
    latest_log_path: PathBuf,
    log_write_warned: bool,
    toast: Option<(ToastKind, String)>,
    /// Newer-release banner state: set when the update check finds a
    /// release newer than `APP_VERSION`, cleared when a later check
    /// reports up to date.
    update_info: Option<UpdateInfo>,
    /// Last update-check status shown in Settings near "Check now"
    /// (`not checked`, `checking…`, up-to-date / available / failed).
    update_status_text: String,
    update_progress_buffer: Arc<Mutex<VecDeque<String>>>,
    now_unix: i64,
    kit_path_override_text: String,
    idle_cpu_text: String,
    idle_gpu_text: String,
    idle_timeout_text: String,
}

impl AppState {
    fn boot() -> (Self, Task<Message>) {
        Self::boot_with_log_path(workbench_log_path())
    }

    fn boot_with_log_path(log_path: PathBuf) -> (Self, Task<Message>) {
        install_panic_hook(log_path.clone());
        let latest_log_path = latest_log_path_for(&log_path);
        let settings_path = Settings::default_path();
        let (settings, settings_warning) = Settings::load_from_with_warning(&settings_path);
        let queue = DraftQueue::new(DraftQueue::default_dir());
        let kit_override_text = settings.kit_path_override.clone().unwrap_or_default();
        let idle_cpu_text = format_idle_pct(settings.max_background_cpu_pct);
        let idle_gpu_text = format_idle_pct(settings.max_background_gpu_pct);
        let idle_timeout_text = settings.idle_timeout_sec.to_string();
        let mut state = Self {
            active_tab: Tab::AssignmentsRun,
            palette_open: false,
            waves: Default::default(),
            runner: RunQueue::default(),
            settings,
            settings_path,
            settings_warning,
            saved_at: None,
            pair_code: String::new(),
            advanced_open: false,
            activity_log_open: false,
            transparency_modal: TransparencyModalState::default(),
            health_text: "not checked".to_string(),
            health_ok: None,
            confirm_unlink: false,
            hw_probe: None,
            hw_probe_error: None,
            assignments: Vec::new(),
            assignments_discord: String::new(),
            site_builds: Vec::new(),
            selected_site_build_label: None,
            custom_repo_url: String::new(),
            build_status: "idle".to_string(),
            build_last_line: None,
            builds_base_dir: Settings::app_data_dir(),
            build_log_buffer: Arc::new(Mutex::new(VecDeque::new())),
            build_cancel: Arc::new(AtomicBool::new(false)),
            build_pid: Arc::new(Mutex::new(None)),
            camera: camera::CameraState::default(),
            game_truekeys_warning: None,
            build_preflight_warning: None,
            build_detected_family: None,
            fairbench_exe: String::new(),
            fairbench_console: "S".to_string(),
            input_path: String::new(),
            run_code: String::new(),
            console_choice: "S".to_string(),
            crashed: false,
            build_expires_at: None,
            queue,
            drafts: Vec::new(),
            dirty_runs: Vec::new(),
            gate_runs: Vec::new(),
            selected_gate_run: None,
            gate_run: None,
            gate_runs_loading: false,
            gate_run_loading: false,
            gate_runs_loaded: false,
            selected_draft: None,
            selected_file: None,
            active_ops: BTreeSet::new(),
            active_run: None,
            fairbench_live_telemetry: None,
            fairbench_pid: Arc::new(Mutex::new(None)),
            fairbench_log_buffer: Arc::new(Mutex::new(VecDeque::new())),
            log_lines: VecDeque::new(),
            log_path: log_path.clone(),
            latest_log_path,
            log_write_warned: false,
            toast: None,
            update_info: None,
            update_status_text: "not checked".to_string(),
            update_progress_buffer: Arc::new(Mutex::new(VecDeque::new())),
            now_unix: chrono::Utc::now().timestamp(),
            kit_path_override_text: kit_override_text,
            idle_cpu_text,
            idle_gpu_text,
            idle_timeout_text,
        };
        // Fresh latest-session file for this launch; a failure here
        // surfaces through the warn-once path on the startup append.
        let _ = truncate_latest_log_file(&state.latest_log_path);
        state.refresh_game_preflight();
        state.refresh_build_preflight();
        let startup_line = format!(
            "{} [info] workbench started, settings={}, log={}",
            now_hms(),
            state.settings_path.display(),
            state.log_path.display()
        );
        state.push_log_line(startup_line);
        if let Some(w) = state.settings_warning.clone() {
            state.log(ToastKind::Warning, w);
        }
        // Initial loads run as tasks on worker threads, never in boot/view.
        state.active_ops.insert("list-drafts".to_string());
        state.active_ops.insert("list-dirty".to_string());
        state.active_ops.insert("hw-probe".to_string());
        let queue_dir = state.queue.dir.clone();
        let kit = state.effective_kit_path();
        let drafts_task = Task::perform(
            blocking(move || Ok::<Vec<Draft>, String>(DraftQueue::new(queue_dir).list())),
            |r: Result<Vec<Draft>, String>| Message::DraftsLoaded(r.unwrap_or_default()),
        );
        let dirty_task = Task::perform(
            blocking(move || Ok::<Vec<DirtyRun>, String>(list_dirty_runs(kit))),
            |r: Result<Vec<DirtyRun>, String>| Message::DirtyRunsLoaded(r.unwrap_or_default()),
        );
        let probe_task = Task::perform(
            blocking(move || hw_probe::probe_hardware().map_err(|e| e.to_string())),
            Message::HwProbeReady,
        );
        // Public build list, opportunistically: silently skipped
        // unless Connect + transparency are already on (no sockets
        // and no warning toast at boot when opted out).
        let site_builds_task = state.site_builds_task(false);
        let assignments = if state.linked() {
            state.assignments_task()
        } else {
            Task::none()
        };
        // GitHub update check: one background task after boot, only
        // when `check_github_updates` is on and the network opt-ins
        // pass (see `update_check_task`); never blocks startup.
        let update_task = state.update_check_task(false);
        (
            state,
            Task::batch([
                drafts_task.chain(assignments),
                dirty_task,
                probe_task,
                site_builds_task,
                update_task,
            ]),
        )
    }

    fn subscription(state: &AppState) -> Subscription<Message> {
        let drop_sub = iced::event::listen_with(file_drop_filter);
        if state.needs_tick() {
            Subscription::batch([
                time::every(time::Duration::from_secs(1)).map(Message::Tick),
                drop_sub,
            ])
        } else {
            drop_sub
        }
    }

    fn needs_tick(&self) -> bool {
        self.active_run.is_some()
            || !self.active_ops.is_empty()
            || !self.assignments.is_empty()
            || self.build_expires_at.is_some()
            || self.drafts.iter().any(|d| d.expires_at.is_some())
    }

    fn log(&mut self, kind: ToastKind, msg: impl Into<String>) {
        let m = msg.into();
        self.toast = Some((kind, m.clone()));
        self.push_log_line(format!("{} [{}] {m}", now_hms(), toast_kind_label(kind)));
    }

    fn trim_log_lines(&mut self) {
        while self.log_lines.len() > 100 {
            self.log_lines.pop_front();
        }
    }

    fn push_log_line(&mut self, line: String) {
        self.log_lines.push_back(line.clone());
        self.trim_log_lines();
        // Persistent copies are best-effort and prompt: each append
        // opens, writes, and closes the file, so lines land on disk
        // immediately (useful even if the app later crashes). The
        // history file rotates at 2 MiB; the latest-session file
        // never rotates. Failures are swallowed (never crash the UI)
        // and surfaced once in the in-memory panel only.
        let history_result = append_log_line_to_file(&self.log_path, &line);
        let latest_result = append_latest_log_line(&self.latest_log_path, &line);
        let failure = match (history_result, latest_result) {
            (Ok(()), Ok(())) => None,
            (Err(e), Ok(())) => Some(format!("history log {}: {e}", self.log_path.display())),
            (Ok(()), Err(e)) => Some(format!(
                "latest log {}: {e}",
                self.latest_log_path.display()
            )),
            (Err(history_err), Err(latest_err)) => Some(format!(
                "history log {}: {history_err}; latest log {}: {latest_err}",
                self.log_path.display(),
                self.latest_log_path.display()
            )),
        };
        if let Some(detail) = failure {
            if !self.log_write_warned {
                self.log_write_warned = true;
                let warning = format!("{} [warn] persistent log write failed: {detail}", now_hms());
                self.log_lines.push_back(warning);
                self.trim_log_lines();
            }
        }
    }

    fn drain_fairbench_log(&mut self) {
        let lines: Vec<String> = match self.fairbench_log_buffer.lock() {
            Ok(mut buf) => buf.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        for line in lines {
            // Live telemetry updates UI state as lines drain (the 1s
            // tick while a run is active). Terminal markers are handled
            // authoritatively from the launch task's tail at finish
            // (same pattern as FAIRBENCH_ZIP=), not toasted here.
            if let Some(FairBenchLineEvent::Telemetry(sample)) = parse_fairbench_line(&line) {
                self.fairbench_live_telemetry
                    .get_or_insert_with(Default::default)
                    .merge(sample);
            }
            if self.camera.active && !line.trim().is_empty() {
                self.camera.observe(&line);
            }
            self.push_log_line(format!("{} {line}", now_hms()));
        }
        if let Some(run) = &mut self.active_run {
            if let Ok(slot) = self.fairbench_pid.lock() {
                if slot.is_some() {
                    run.pid = *slot;
                }
            }
        }
    }

    /// Drain streamed clone/build lines into the persistent activity
    /// log (same pattern as the FairBench runner log).
    fn drain_build_log(&mut self) {
        let lines: Vec<String> = match self.build_log_buffer.lock() {
            Ok(mut buf) => buf.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        for line in lines {
            self.build_last_line = Some(line.clone());
            self.push_log_line(format!("{} {line}", now_hms()));
        }
    }

    fn drain_update_progress(&mut self) {
        let lines: Vec<String> = match self.update_progress_buffer.lock() {
            Ok(mut buf) => buf.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        for line in lines {
            self.update_status_text = line.clone();
            self.push_log_line(format!("{} [update] {line}", now_hms()));
        }
    }

    fn refresh_game_preflight(&mut self) {
        self.game_truekeys_warning =
            workbench_core::flight::check_game_preflight(&self.settings.game_exe);
    }

    fn refresh_build_preflight(&mut self) {
        let (family, warning) = workbench_core::flight::check_build_preflight(&self.fairbench_exe);
        self.build_detected_family = family;
        self.build_preflight_warning = warning;
    }

    fn save_settings(&mut self) {
        match self.settings.save_to(&self.settings_path) {
            Ok(()) => self.saved_at = Some(now_hms()),
            Err(e) => self.log(ToastKind::Error, format!("settings save failed: {e}")),
        }
    }

    fn client(&self) -> ActivityClient {
        ActivityClient::new(self.settings.clone())
    }

    /// UI-side socket gate mirroring the ActivityClient pre-socket guards:
    /// no network task is spawned unless the tester opted in (Connect)
    /// and accepted the transparency screen.
    fn network_allowed(&mut self, what: &str) -> bool {
        if !self.settings.connect_activity {
            self.log(
                ToastKind::Warning,
                format!("{what} skipped: Connect is OFF in Settings; no network call made"),
            );
            false
        } else if !self.settings.transparency_accepted {
            self.log(
                ToastKind::Warning,
                format!("{what} skipped: transparency screen not accepted; no network call made"),
            );
            false
        } else {
            true
        }
    }

    /// Gate for public, unauthenticated downloads (verified tools, public
    /// `activity.wtf` build list, and public git clones) so standalone users
    /// can work without enabling Discord-bot Connect.
    fn public_network_allowed(&mut self, what: &str) -> bool {
        if !self.settings.connect_activity && !self.settings.download_tools {
            self.log(
                ToastKind::Warning,
                format!(
                    "{what} skipped: enable verified tool downloads (or Connect in Settings); no network call made"
                ),
            );
            false
        } else if !self.settings.transparency_accepted {
            self.log(
                ToastKind::Warning,
                format!("{what} skipped: transparency screen not accepted; no network call made"),
            );
            false
        } else {
            true
        }
    }

    /// Runner-console source for the claim matching the current run
    /// code (see the free `claim_runner_console` helper).
    fn current_claim_runner_console(&self) -> ClaimRunnerConsole {
        claim_runner_console(&self.assignments, &self.run_code)
    }

    /// Console letter forced by the claim matching the current run
    /// code, if any; the thing sets it itself, the user does not pick.
    fn forced_runner_console(&self) -> Option<String> {
        forced_console_for_run_code(&self.assignments, &self.run_code)
    }

    /// Console a draft build must use: the claim-forced console when
    /// one matches the current run code, else the draft picker's
    /// `console_choice` as-is.
    fn effective_draft_console(&self) -> String {
        self.forced_runner_console()
            .unwrap_or_else(|| self.console_choice.clone())
    }

    fn effective_kit_path(&self) -> Option<PathBuf> {
        if let Some(o) = &self.settings.kit_path_override {
            let t = o.trim();
            if !t.is_empty() {
                return Some(PathBuf::from(t));
            }
        }
        detect_kit()
    }

    /// Kit `logs/` directory holding per-run `gate_receipt.json` folders.
    fn gate_logs_dir(&self) -> Option<PathBuf> {
        self.effective_kit_path().map(|k| k.join("logs"))
    }

    fn refresh_gate_runs_task(&mut self) -> Task<Message> {
        Task::batch([self.refresh_flights(), self.refresh_standard_gates()])
    }

    fn refresh_standard_gates(&mut self) -> Task<Message> {
        if self.gate_runs_loading {
            return Task::none();
        }
        self.gate_runs_loading = true;
        self.active_ops.insert("list-gates".to_string());
        let logs_dir = self.gate_logs_dir();
        Task::perform(
            blocking(move || {
                Ok::<Vec<GateRunListing>, String>(match &logs_dir {
                    Some(dir) => list_gate_runs(dir),
                    None => Vec::new(),
                })
            }),
            |r: Result<Vec<GateRunListing>, String>| Message::GateRunsLoaded(r.unwrap_or_default()),
        )
    }

    fn load_gate_run_task(&mut self, name: String) -> Task<Message> {
        if self.gate_run_loading {
            return Task::none();
        }
        let dir = match self.gate_runs.iter().find(|r| r.name == name) {
            Some(r) => r.dir.clone(),
            None => {
                self.log(
                    ToastKind::Warning,
                    "gate run no longer listed; refresh the Gates tab",
                );
                return Task::none();
            }
        };
        self.selected_gate_run = Some(name);
        self.gate_run_loading = true;
        self.active_ops.insert("load-gate".to_string());
        Task::perform(
            blocking(move || load_gate_run(&dir)),
            Message::GateRunLoaded,
        )
    }

    fn open_transparency(&mut self) {
        // Every opening starts unchecked; Accept/Cancel close immediately.
        self.transparency_modal = TransparencyModalState {
            open: true,
            check: false,
            link_after_accept: false,
            download_tools_after_accept: false,
        };
    }

    fn can_quick_link(&self) -> bool {
        !self.runner_busy()
            && self.settings.token.is_none()
            && !self.pair_code.trim().is_empty()
            && !self.settings.api_base_url.trim().is_empty()
            && !["pair", "unlink", "assignments", "hw-probe"]
                .iter()
                .any(|op| self.active_ops.contains(*op))
    }

    fn pair_task(&mut self) -> Task<Message> {
        if self.runner_busy()
            || self.active_ops.contains("pair")
            || self.active_ops.contains("unlink")
            || self.active_ops.contains("assignments")
        {
            self.log(
                ToastKind::Warning,
                "Wait for the current operation before pairing.",
            );
            return Task::none();
        }
        if self.pair_code.trim().is_empty() {
            self.log(ToastKind::Warning, "enter a pairing code first");
            return Task::none();
        }
        if !self.settings.connect_activity {
            self.log(
                ToastKind::Warning,
                "pairing failed: connect_activity is off (opt-in disabled); no network call made",
            );
            return Task::none();
        }
        if !self.settings.transparency_accepted {
            self.open_transparency();
            self.transparency_modal.link_after_accept = true;
            return Task::none();
        }
        self.active_ops.insert("pair".to_string());
        let client = self.client();
        let code = self.pair_code.trim().to_string();
        let label = self.settings.device_label.clone();
        let hw_value = self
            .hw_probe
            .as_ref()
            .map(|s| serde_json::to_value(s).unwrap_or(serde_json::Value::Null));
        Task::perform(
            blocking(move || {
                client
                    .pair_with_hw_probe(&code, &label, hw_value)
                    .map_err(|e| e.to_string())
            }),
            Message::PairResult,
        )
    }

    fn health_task(&mut self) -> Task<Message> {
        if !self.network_allowed("health check") {
            self.health_text = "not checked".to_string();
            self.health_ok = None;
            return Task::none();
        }
        self.active_ops.insert("health".to_string());
        let client = self.client();
        Task::perform(
            blocking(move || client.health().map_err(|e| e.to_string())),
            Message::HealthChecked,
        )
    }

    fn reconcile_claims(&mut self, resp: AssignmentsResponse) -> Option<Task<Message>> {
        if !self.linked()
            || resp.discord_id.is_empty()
            || self.settings.discord_id.as_deref() != Some(resp.discord_id.as_str())
        {
            return None;
        }
        let mut changed = false;
        for job in &mut self.settings.run_queue {
            if let Some(fresh) = self.assignments.iter().find(|a| run_queue::same_revision(a, job)) {
                if fresh.expires_at != job.expires_at {
                    job.expires_at = fresh.expires_at;
                    changed = true;
                }
            }
        }
        if changed {
            self.save_settings();
        }
        if let Some(spec) = self.assignments.iter().find(|a| {
            a.run_code.eq_ignore_ascii_case(self.run_code.trim()) && a.console == self.console_choice
        }) {
            self.build_expires_at = Some(spec.expires_at);
        }
        if self.draft_busy() {
            return None;
        }
        let now = chrono::Utc::now().timestamp();
        let mut ids = Vec::new();
        for draft in &mut self.drafts {
            if draft.reconcile(&self.settings, &resp, now) {
                ids.push(draft.id.clone());
            }
        }
        if ids.is_empty() {
            return None;
        }
        self.active_ops.insert("sync-drafts".into());
        let settings = self.settings.clone();
        let dir = self.queue.dir.clone();
        Some(Task::perform(
            blocking(move || {
                let queue = DraftQueue::new(dir);
                for id in ids {
                    let mut draft = queue.load(&id).map_err(|e| e.to_string())?;
                    if draft.reconcile(&settings, &resp, now) {
                        queue.save(&draft).map_err(|e| e.to_string())?;
                    }
                }
                Ok::<(), String>(())
            }),
            Message::Reconciled,
        ))
    }

    fn assignments_task(&mut self) -> Task<Message> {
        if self.active_ops.contains("assignments")
            || self.active_ops.contains("pair")
            || self.active_ops.contains("unlink")
        {
            return Task::none();
        }
        if !self.network_allowed("assignments fetch") {
            return Task::none();
        }
        self.active_ops.insert("assignments".to_string());
        let client = self.client();
        Task::perform(
            blocking(move || client.assignments().map_err(|e| e.to_string())),
            Message::AssignmentsLoaded,
        )
    }

    /// Fetch the public activity.wtf build list. Allowed when either
    /// Connect or verified tool downloads is opted in alongside the
    /// transparency notice, so standalone users need no Discord bot.
    fn site_builds_task(&mut self, announce: bool) -> Task<Message> {
        if self.active_ops.contains("site-builds") {
            return Task::none();
        }
        if !(self.settings.connect_activity || self.settings.download_tools)
            || !self.settings.transparency_accepted
        {
            if announce {
                let _ = self.public_network_allowed("site builds fetch");
            }
            return Task::none();
        }
        self.active_ops.insert("site-builds".to_string());
        Task::perform(
            blocking(move || fetch_site_builds().map_err(|e| e.to_string())),
            Message::SiteBuildsLoaded,
        )
    }

    /// One GitHub update check (a single `releases/latest` GET on a
    /// worker thread). Boot (`manual=false`) fires only when
    /// `check_github_updates` is on and `network_allowed` passes —
    /// with the toggle OFF no socket is opened and nothing is toasted.
    /// The manual "Check now" button (`manual=true`) runs the same
    /// check on demand and explains via toast when either gate is off.
    /// Results land in `Message::UpdateChecked`; nothing is ever
    /// auto-downloaded or auto-installed.
    fn update_check_task(&mut self, manual: bool) -> Task<Message> {
        if self.active_ops.contains("update-check") {
            if manual {
                self.log(ToastKind::Warning, "update check already in progress");
            }
            return Task::none();
        }
        if !self.settings.check_github_updates {
            if manual {
                self.log(
                    ToastKind::Warning,
                    "update check skipped: Check GitHub for updates is OFF in Settings; \
                     no network call made",
                );
            }
            return Task::none();
        }
        if !self.public_network_allowed("update check") {
            return Task::none();
        }
        self.active_ops.insert("update-check".to_string());
        self.update_status_text = "checking…".to_string();
        let version = APP_VERSION.to_string();
        Task::perform(
            blocking(move || fetch_latest_release(&version)),
            Message::UpdateChecked,
        )
    }

    fn selected_site_build(&self) -> Option<&SiteBuild> {
        let label = self.selected_site_build_label.as_deref()?;
        self.site_builds
            .iter()
            .find(|b| site_build_label(b) == label)
    }

    /// Start (or reuse) a clone & build for `target`. A ready
    /// `build_ready.json` exe is loaded immediately with no task;
    /// a second start while one runs is refused. On success the
    /// exe is auto-filled into `fairbench_exe` (see
    /// `BuildFetchFinished`), enabling Launch.
    fn start_build_fetch(&mut self, target: BuildTarget, status: String) -> Task<Message> {
        if self.active_ops.contains("fetch-build") {
            self.log(
                ToastKind::Warning,
                "a build is already running; not starting another",
            );
            return Task::none();
        }
        let base_dir = self.builds_base_dir.clone();
        let is_pinned = target.commit.is_some() || target.version.is_some();
        if is_pinned {
            if let Some(exe) = ready_exe_for_target(&base_dir, &target) {
                self.fairbench_exe = exe.display().to_string();
                self.refresh_build_preflight();
                self.build_status = format!("ready: {}", exe.display());
                self.log(
                    ToastKind::Info,
                    format!(
                        "ready build already available: {} (skipping clone/build)",
                        exe.display()
                    ),
                );
                return Task::none();
            }
        }
        if !self.public_network_allowed("Clone and build") {
            self.build_status =
                "Enable verified tool downloads (or Connect in Settings) and accept the privacy notice."
                    .into();
            return Task::none();
        }
        if let Ok(mut buf) = self.build_log_buffer.lock() {
            buf.clear();
        }
        self.build_cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut pid) = self.build_pid.lock() {
            *pid = None;
        }
        self.fairbench_exe.clear();
        self.build_last_line = None;
        self.build_status = status.clone();
        self.active_ops.insert("fetch-build".to_string());
        self.log(ToastKind::Info, status);
        let buffer = self.build_log_buffer.clone();
        let cancel = self.build_cancel.clone();
        let pid_slot = self.build_pid.clone();
        Task::perform(
            blocking(move || {
                let mut runner = SystemCommandRunner::new();
                let mut on_line = |line: String| push_shared_line(&buffer, line);
                prepare_build_cancellable(
                    &target,
                    &base_dir,
                    false,
                    &mut runner,
                    &cancel,
                    Some(&pid_slot),
                    &mut on_line,
                )
                .map_err(|e| e.to_string())
            }),
            Message::BuildFetchFinished,
        )
    }

    /// Auto-build for a claim spec (Use click / pasted run code):
    /// match the site build by repo_url when listed (and select it
    /// in the picker), else synthesize the target from the claim.
    /// No repo_url means nothing to clone — manual Browse still works.
    fn maybe_start_build_for_spec(&mut self, spec: &RunSpec) -> Task<Message> {
        if self.active_ops.contains("fetch-build") {
            self.log(
                ToastKind::Warning,
                format!(
                    "build already in progress; not starting another for claim {}",
                    spec.run_code
                ),
            );
            return Task::none();
        }
        let Some(target) = build_target_for_spec(spec, &self.site_builds) else {
            self.log(
                ToastKind::Info,
                format!(
                    "claim {} has no repo_url; use Browse… for an exe, or Clone & build a site build",
                    spec.run_code
                ),
            );
            return Task::none();
        };
        if let Some(site) = site_build_for_repo_url(&self.site_builds, &spec.repo_url) {
            self.selected_site_build_label = Some(site_build_label(site));
        }
        self.start_build_fetch(target, format!("building from claim {}…", spec.run_code))
    }

    /// Manual "Clone & build" for the picker selection.
    fn clone_and_build_selected_task(&mut self) -> Task<Message> {
        let Some(site) = self.selected_site_build().cloned() else {
            self.log(
                ToastKind::Warning,
                "pick a site build first (Refresh site builds, then choose one)",
            );
            return Task::none();
        };
        let Some(target) = BuildTarget::from_site_build_latest(&site) else {
            self.log(
                ToastKind::Warning,
                format!(
                    "site build {} has no repo_url (not a git repo?); cannot clone — download it manually and use Browse…",
                    site.id
                ),
            );
            return Task::none();
        };
        if !self.run_code.trim().is_empty() {
            if let Some(spec) = self
                .assignments
                .iter()
                .find(|s| s.run_code.eq_ignore_ascii_case(self.run_code.trim()))
                .cloned()
            {
                return self.maybe_start_build_for_spec(&spec);
            }
            self.log(
                ToastKind::Warning,
                "Clear the unmatched run code before cloning a site build.",
            );
            return Task::none();
        }
        self.start_build_fetch(target, "fetching latest release…".to_string())
    }

    /// Standalone "Clone URL" for a user-supplied public git repo or release URL.
    fn clone_custom_repo_task(&mut self) -> Task<Message> {
        let trimmed = self.custom_repo_url.trim().to_string();
        if trimmed.is_empty() {
            self.log(ToastKind::Warning, "enter a git repository or release URL first");
            return Task::none();
        }
        let target = BuildTarget::from_user_url(&trimmed);
        let status = if parse_release_source(&trimmed).is_some() {
            "fetching release…".to_string()
        } else {
            "cloning custom repo…".to_string()
        };
        self.start_build_fetch(target, status)
    }

    fn can_unlink(&self) -> bool {
        !self.runner_busy()
            && !self.draft_busy()
            && !["pair", "unlink", "assignments", "send-dirty"]
                .iter()
                .any(|op| self.active_ops.contains(*op))
    }

    fn unlink_task(&mut self) -> Task<Message> {
        if !self.can_unlink() {
            self.log(
                ToastKind::Warning,
                "Wait for the current operation before unlinking.",
            );
            return Task::none();
        }
        if !self.network_allowed("unlink") {
            self.confirm_unlink = false;
            return Task::none();
        }
        self.active_ops.insert("unlink".to_string());
        let client = self.client();
        Task::perform(
            blocking(move || client.unlink().map_err(|e| e.to_string())),
            Message::UnlinkResult,
        )
    }

    fn refresh_drafts_task(&mut self) -> Task<Message> {
        self.active_ops.insert("list-drafts".to_string());
        let dir = self.queue.dir.clone();
        Task::perform(
            blocking(move || Ok::<Vec<Draft>, String>(DraftQueue::new(dir).list())),
            |r: Result<Vec<Draft>, String>| Message::DraftsLoaded(r.unwrap_or_default()),
        )
    }

    fn refresh_dirty_task(&mut self) -> Task<Message> {
        self.active_ops.insert("list-dirty".to_string());
        let kit = self.effective_kit_path();
        Task::perform(
            blocking(move || Ok::<Vec<DirtyRun>, String>(list_dirty_runs(kit))),
            |r: Result<Vec<DirtyRun>, String>| Message::DirtyRunsLoaded(r.unwrap_or_default()),
        )
    }

    fn hw_probe_task(&mut self) -> Task<Message> {
        self.active_ops.insert("hw-probe".to_string());
        Task::perform(
            blocking(move || hw_probe::probe_hardware().map_err(|e| e.to_string())),
            Message::HwProbeReady,
        )
    }

    fn launch_fairbench_task(&mut self) -> Task<Message> {
        if self.active_run.is_some() {
            return Task::none();
        }
        if let Some(issue) = self.manual_issue() {
            if self.runner.busy() {
                return self.pause_run(issue);
            }
            self.log(ToastKind::Warning, issue);
            return Task::none();
        }
        self.runner.aborting = false;
        let exe = self.fairbench_exe.trim().to_string();
        if !Path::new(&exe).exists() {
            self.log(ToastKind::Error, format!("executable not found: {exe}"));
            return Task::none();
        }
        let kit_path = match self.effective_kit_path() {
            Some(k) => k,
            None => {
                self.log(
                    ToastKind::Error,
                    "FairBench kit not found; set a kit path override in Settings",
                );
                return Task::none();
            }
        };
        // A single-console claim matching the loaded run code forces
        // the launch profile regardless of the dropdown; a both/no
        // claim leaves the dropdown (normalized) in charge.
        let dropdown_console = normalized_console_or_s(&self.fairbench_console);
        let profile =
            resolve_fairbench_launch_profile(&self.assignments, &self.run_code, &dropdown_console);
        if let Some(forced) = self.forced_runner_console() {
            if forced != dropdown_console {
                self.log(
                    ToastKind::Warning,
                    format!(
                        "runner console forced by claim {}: launching {forced} ({profile}) \
                         instead of dropdown {dropdown_console}",
                        self.run_code.trim()
                    ),
                );
            }
            self.fairbench_console = forced.clone();
            self.console_choice = forced;
        }
        if let Ok(mut slot) = self.fairbench_pid.lock() {
            *slot = None;
        }
        if let Ok(mut buf) = self.fairbench_log_buffer.lock() {
            buf.clear();
        }
        self.fairbench_live_telemetry = None;
        self.active_ops.insert("fairbench".to_string());
        let code = self.run_code.trim().to_ascii_uppercase();
        self.active_run = Some(ActiveRunState {
            code: code.clone(),
            expires_at: self.build_expires_at,
            auto_send: self.settings.auto_send_runs,
            screenshots: self.settings.send_screenshots,
            exe: exe.clone(),
            profile: profile.to_string(),
            started_at: now_hms(),
            pid: None,
        });
        let script = kit_path.join("run_fairbench.ps1");
        let settings = self.settings.clone();
        let home = self.builds_base_dir.clone();
        let profile = profile.to_string();
        self.camera.cancel = Default::default();
        let cancel = self.camera.cancel.clone();
        let log_buffer = self.fairbench_log_buffer.clone();
        let pid_slot = self.fairbench_pid.clone();
        Task::perform(
            blocking(
                move || -> Result<(bool, String, Option<String>, FairBenchRunTail), String> {
                    let game = Path::new(settings.game_exe.trim());
                    let check = |path: &Path| workbench_core::runtime::check_run_folders(
                        game, path, !code.is_empty(), &mut |line| push_shared_line(&log_buffer, line),
                    );
                    check(Path::new(&exe))?;
                    let staged = workbench_core::runtime::prepare_build_runtime(
                        &home,
                        Path::new(&exe),
                        settings.tool_downloads_enabled(),
                        &mut |line| push_shared_line(&log_buffer, line),
                    )?;
                    if staged != Path::new(&exe) {
                        check(&staged)?;
                    }
                    let launch_args = launch_args_for_run(
                        &script,
                        &staged.to_string_lossy(),
                        &profile,
                        &settings,
                        &code,
                    );
                    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err("Stopped during preparation".into());
                    }
                    let mut command = Command::new("powershell.exe");
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        command.creation_flags(0x08000000);
                    }
                    let mut pid_guard = pid_slot.lock().map_err(|_| "Runner lock unavailable")?;
                    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err("Stopped during preparation".into());
                    }
                    let spawned = command
                        .args(["-NoProfile", "-NonInteractive"])
                        // A PowerShell 7 parent can export incompatible modules to
                        // Windows PowerShell 5.1, hiding built-ins such as Get-FileHash.
                        // Let powershell.exe initialize its own module search path.
                        .env_remove("PSModulePath")
                        .env_remove("BENCH_RUN_CODE")
                        // Mothercore reports G1-G4 at INFO. A parent's RUST_LOG=warn
                        // otherwise turns completed runs into missing-evidence holds.
                        .env_remove("RUST_LOG")
                        .args(&launch_args)
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .spawn();
                    let mut child = match spawned {
                        Ok(c) => c,
                        Err(e) => {
                            return Ok((
                                false,
                                format!("FairBench launch failed: {e}"),
                                None,
                                FairBenchRunTail::default(),
                            ))
                        }
                    };
                    *pid_guard = Some(child.id());
                    drop(pid_guard);
                    if let Some(stderr) = child.stderr.take() {
                        let buf = log_buffer.clone();
                        std::thread::spawn(move || {
                            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                                push_shared_line(&buf, line);
                            }
                        });
                    }
                    let mut tail: Vec<String> = Vec::new();
                    let mut fairbench_zip: Option<String> = None;
                    let mut run_tail = FairBenchRunTail::default();
                    if let Some(stdout) = child.stdout.take() {
                        for line in BufReader::new(stdout).lines() {
                            match line {
                                Ok(l) => {
                                    if let Some(zip) = parse_fairbench_zip_line(&l) {
                                        fairbench_zip = Some(zip);
                                    }
                                    if let Some(event) = parse_fairbench_line(&l) {
                                        run_tail.apply(event);
                                    }
                                    if !l.trim().is_empty() {
                                        tail.push(l.clone());
                                        if tail.len() > 40 {
                                            tail.remove(0);
                                        }
                                    }
                                    push_shared_line(&log_buffer, l);
                                }
                                Err(_) => break,
                            }
                        }
                    }
                    match child.wait() {
                        Ok(status) => Ok((
                            status.success(),
                            format!(
                                "FairBench finished (exit {:?}): {}",
                                status.code(),
                                tail.join(" | ")
                            ),
                            fairbench_zip,
                            run_tail,
                        )),
                        Err(e) => Ok((
                            false,
                            format!("FairBench wait failed: {e}"),
                            fairbench_zip,
                            run_tail,
                        )),
                    }
                },
            ),
            |r: Result<(bool, String, Option<String>, FairBenchRunTail), String>| match r {
                Ok((ok, text, zip, run_tail)) => {
                    Message::FairBenchFinished(ok, text, zip, run_tail)
                }
                Err(e) => Message::FairBenchFinished(false, e, None, FairBenchRunTail::default()),
            },
        )
    }

    fn abort_fairbench_task(&mut self) -> Task<Message> {
        self.camera.cancel.store(true, Ordering::SeqCst);
        self.camera.pending_consoles.clear();
        let pid = self
            .active_run
            .as_ref()
            .and_then(|r| r.pid)
            .or_else(|| self.fairbench_pid.lock().ok().and_then(|s| *s));
        let pid = match pid {
            Some(p) => p,
            None => {
                if self.camera.active {
                    self.runner.aborting = true;
                    self.log(
                        ToastKind::Warning,
                        "Freecam stop requested; cancelling current setup/pass...",
                    );
                } else {
                    self.log(
                        ToastKind::Warning,
                        "no FairBench run pid recorded yet; nothing to abort",
                    );
                }
                return Task::none();
            }
        };
        self.runner.aborting = true;
        Task::perform(
            blocking(move || -> Result<String, String> {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let st = Command::new("taskkill")
                        .creation_flags(0x08000000)
                        .arg("/PID")
                        .arg(pid.to_string())
                        .arg("/T")
                        .arg("/F")
                        .status()
                        .map_err(|e| e.to_string())?;
                    return Ok(format!(
                        "abort requested for FairBench pid {pid} (taskkill exit {:?})",
                        st.code()
                    ));
                }
                #[cfg(not(windows))]
                {
                    return Ok(format!(
                        "abort unsupported on this platform for FairBench pid {pid}"
                    ));
                }
            }),
            Message::RunAbortResult,
        )
    }

    fn build_draft_task(&mut self) -> Task<Message> {
        self.active_ops.insert("build-draft".to_string());
        let queue_dir = self.queue.dir.clone();
        let input = PathBuf::from(self.input_path.clone());
        let code = self.run_code.trim().to_ascii_uppercase();
        let console = self.effective_draft_console();
        let crashed = self.crashed;
        let expires_at = self.build_expires_at;
        let include = self.settings.send_screenshots;
        Task::perform(
            blocking(move || {
                let queue = DraftQueue::new(queue_dir);
                build_draft(
                    &queue,
                    &input,
                    &code,
                    &console,
                    &BuildOptions {
                        include_screenshots: include,
                        crashed,
                        expires_at,
                    },
                )
                .map_err(|e| e.to_string())
            }),
            Message::DraftBuilt,
        )
    }

    fn save_result(&mut self, run: ActiveRunState, zip: String) -> Task<Message> {
        self.active_ops.insert("fairbench-auto-send".into());
        let queue = DraftQueue::new(self.queue.dir.clone());
        let send = run.auto_send && self.settings.auto_send_runs && self.linked();
        let include_screenshots = run.screenshots && self.settings.send_screenshots;
        let client = self.client();
        Task::perform(
            blocking(move || {
                let console =
                    console_from_fairbench_profile(&run.profile).ok_or("Invalid console")?;
                let mut draft = build_draft(
                    &queue,
                    Path::new(&zip),
                    &run.code,
                    &console,
                    &BuildOptions {
                        include_screenshots,
                        crashed: false,
                        expires_at: run.expires_at,
                    },
                )
                .map_err(|e| e.to_string())?;
                let error = if send && draft.status == DraftStatus::Pending {
                    send_draft(&queue, &client, &mut draft)
                        .err()
                        .map(|e| e.to_string())
                } else {
                    None
                };
                Ok((draft, error))
            }),
            |result| Message::Queue(QueueAction::Delivery(result)),
        )
    }

    fn send_draft_task(&mut self, id: String) -> Task<Message> {
        if !self.network_allowed("draft send") {
            return Task::none();
        }
        self.active_ops.insert("send-draft".to_string());
        let client = self.client();
        let queue_dir = self.queue.dir.clone();
        let id_for_result = id.clone();
        Task::perform(
            blocking(move || -> Result<(String, String), String> {
                let queue = DraftQueue::new(queue_dir);
                let outcome = match queue.load(&id) {
                    Ok(mut d) => match send_draft(&queue, &client, &mut d) {
                        Ok(st) => format!("status={}", st.as_str()),
                        Err(e) => format!("error: {e} (status={})", d.status.as_str()),
                    },
                    Err(e) => format!("load error: {e}"),
                };
                Ok((id, outcome))
            }),
            move |r: Result<(String, String), String>| match r {
                Ok((id, outcome)) => Message::DraftSent(id, outcome),
                Err(e) => Message::DraftSent(id_for_result, format!("error: {e}")),
            },
        )
    }

    fn batch_send_task(&mut self) -> Task<Message> {
        let pending = self
            .drafts
            .iter()
            .filter(|d| d.status == DraftStatus::Pending)
            .count();
        if pending == 0 {
            self.log(ToastKind::Info, "batch send: 0 attempted, 0 ok, 0 errors");
            return Task::none();
        }
        if !self.network_allowed("batch send") {
            return Task::none();
        }
        self.active_ops.insert("batch-send".to_string());
        let client = self.client();
        let queue_dir = self.queue.dir.clone();
        Task::perform(
            blocking(move || -> Result<String, String> {
                let queue = DraftQueue::new(queue_dir);
                let results = batch_send_pending(&queue, &client);
                let sent = results.iter().filter(|r| r.error.is_none()).count();
                Ok(format!(
                    "batch send: {} attempted, {} ok, {} errors",
                    results.len(),
                    sent,
                    results.len() - sent
                ))
            }),
            |r: Result<String, String>| {
                Message::BatchSent(r.unwrap_or_else(|e| format!("batch send failed: {e}")))
            },
        )
    }

    fn delete_draft_task(&mut self, id: String) -> Task<Message> {
        self.active_ops.insert("delete-draft".to_string());
        let queue_dir = self.queue.dir.clone();
        let id_for_result = id.clone();
        Task::perform(
            blocking(move || -> Result<(String, Result<bool, String>), String> {
                let queue = DraftQueue::new(queue_dir);
                Ok((id.clone(), queue.delete(&id).map_err(|e| e.to_string())))
            }),
            move |r: Result<(String, Result<bool, String>), String>| match r {
                Ok((id, res)) => Message::DraftDeleted(id, res),
                Err(e) => Message::DraftDeleted(id_for_result, Err(e)),
            },
        )
    }

    /// Explicit opt-in dirty send. Uses only the existing crashed-draft
    /// client path: build a crashed draft (extracting `.7z` bundles to a
    /// temp tree first so the builder can scrub their contents), then
    /// `send_draft`. No new bot endpoint is invented.
    fn send_dirty_task(&mut self, path_key: &str) -> Task<Message> {
        let entry = match self
            .dirty_runs
            .iter()
            .find(|d| d.path.display().to_string() == path_key)
        {
            Some(e) => e.clone(),
            None => {
                self.log(
                    ToastKind::Warning,
                    "dirty run no longer listed; refresh the Dirty tab",
                );
                return Task::none();
            }
        };
        let run_code = match &entry.run_code {
            Some(c) => c.clone(),
            None => {
                self.log(
                    ToastKind::Warning,
                    format!("send disabled for {}: no confirmed run code", entry.name),
                );
                return Task::none();
            }
        };
        let Some(console) = entry.console.clone() else {
            self.log(
                ToastKind::Warning,
                "No console found. Import this folder from Single run and select a console.",
            );
            return Task::none();
        };
        if self.active_ops.contains("send-dirty")
            || !self.linked()
            || !self.network_allowed("dirty run send")
        {
            return Task::none();
        }
        self.active_ops.insert("send-dirty".to_string());
        let client = self.client();
        let queue_dir = self.queue.dir.clone();
        let include_screenshots = self.settings.send_screenshots;
        let kind = entry.kind;
        let path = entry.path.clone();
        Task::perform(
            blocking(move || -> Result<String, String> {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let tmp_root = std::env::temp_dir().join(format!(
                    "activity-workbench-dirty-{}-{nanos}",
                    std::process::id()
                ));
                let (input_path, cleanup) = if kind == DirtyKind::ParityBundle {
                    extract_7z_bundle(&path, &tmp_root)?;
                    (tmp_root.clone(), Some(tmp_root))
                } else {
                    (path.clone(), None)
                };
                let queue = DraftQueue::new(queue_dir);
                let built = build_draft(
                    &queue,
                    &input_path,
                    &run_code,
                    &console,
                    &BuildOptions {
                        include_screenshots,
                        crashed: true,
                        expires_at: None,
                    },
                );
                let result = match built {
                    Ok(mut draft) => match send_draft(&queue, &client, &mut draft) {
                        Ok(st) => Ok(format!(
                            "dirty run sent via crashed-draft path: draft {} status={} (NON-SCORING)",
                            draft.id,
                            st.as_str()
                        )),
                        Err(e) => Err(format!(
                            "dirty send failed for draft {}: {e} (status={})",
                            draft.id,
                            draft.status.as_str()
                        )),
                    },
                    Err(e) => Err(format!("dirty draft build failed: {e}")),
                };
                if let Some(dir) = cleanup {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                result
            }),
            Message::DirtySendResult,
        )
    }

    fn draft_busy(&self) -> bool {
        [
            "list-drafts",
            "sync-drafts",
            "send-draft",
            "batch-send",
            "delete-draft",
            "fairbench-auto-send",
            "build-draft",
        ]
        .iter()
        .any(|op| self.active_ops.contains(*op))
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if self.draft_busy()
            && matches!(
                &message,
                Message::SendDraft(_)
                    | Message::BatchSendPending
                    | Message::BuildDraft
                    | Message::DeleteEntry(..)
                    | Message::RefreshDrafts
            )
        {
            return Task::none();
        }
        if (self.active_ops.contains("pair") || self.active_ops.contains("unlink"))
            && matches!(
                &message,
                Message::LaunchFairBench | Message::SendDraft(_) | Message::BatchSendPending
            )
        {
            return Task::none();
        }
        if self.runner_busy()
            && matches!(
                &message,
                Message::UseAssignment(_)
                    | Message::RunCodeChanged(_)
                    | Message::SiteBuildSelected(_)
                    | Message::LaunchFairBench
                    | Message::FairbenchExeChanged(_)
                    | Message::BrowseFairbenchExe
                    | Message::CloneAndBuildClicked
                    | Message::CustomRepoUrlChanged(_)
                    | Message::CloneCustomRepoClicked
                    | Message::FairbenchConsoleChanged(_)
                    | Message::ConsoleChoiceChanged(_)
                    | Message::ClearBuildExpiry
                    | Message::DoUnlink
                    | Message::ForgetLocalPairing
                    | Message::ApiBaseUrlChanged(_)
                    | Message::SubmitPair
                    | Message::FileDropped(_)
                    | Message::BrowseKitPath
                    | Message::KitPathOverrideChanged(_)
                    | Message::RefreshAssignments
            )
        {
            self.log(
                ToastKind::Warning,
                "Finish the current operation before changing this selection.",
            );
            return Task::none();
        }
        match message {
            Message::SelectAccent(accent) => {
                self.settings.accent = accent.0.to_string();
                self.waves.0.clear();
                self.save_settings();
                Task::none()
            }
            Message::Camera(action) => self.camera_action(action),
            Message::LocalRun => {
                if !self.runner_busy() {
                    self.reset_selection();
                    self.active_tab = Tab::Single;
                }
                Task::none()
            }
            Message::TogglePalette => {
                self.palette_open = !self.palette_open;
                Task::none()
            }
            Message::ConnectAndLink => {
                if !self.can_quick_link() {
                    return Task::none();
                }
                if !self.settings.transparency_accepted {
                    self.open_transparency();
                    self.transparency_modal.link_after_accept = true;
                    return Task::none();
                }
                self.settings.connect_activity = true;
                self.save_settings();
                self.pair_task()
            }
            Message::ReviewDraft(id) => {
                self.active_tab = Tab::Drafts;
                self.update(Message::SelectDraft(id))
            }
            Message::Queue(action) => self.handle_queue(action),
            Message::Tick(instant) => {
                let _ = instant;
                self.now_unix = chrono::Utc::now().timestamp();
                self.drain_fairbench_log();
                if self.camera.active {
                    self.camera.live_fps =
                        self.camera.live_fps_slot.lock().ok().and_then(|g| *g);
                }
                self.drain_build_log();
                self.drain_update_progress();
                Task::none()
            }
            Message::TabSelected(tab) => {
                self.palette_open = false;
                self.active_tab = tab;
                if tab == Tab::Dirty && !self.active_ops.contains("list-dirty") {
                    return self.refresh_dirty_task();
                }
                if tab == Tab::Gates && !self.gate_runs_loaded && !self.gate_runs_loading {
                    self.refresh_gate_runs_task()
                } else {
                    Task::none()
                }
            }
            Message::DraftsLoaded(list) => {
                self.active_ops.remove("list-drafts");
                if let Some(id) = &self.selected_draft {
                    if !list.iter().any(|d| &d.id == id) {
                        self.selected_draft = None;
                        self.selected_file = None;
                    }
                }
                self.drafts = list;
                self.assignments
                    .retain(|s| !run_queue::submitted(&self.drafts, s));
                Task::none()
            }
            Message::DirtyRunsLoaded(list) => {
                self.active_ops.remove("list-dirty");
                self.dirty_runs = list;
                Task::none()
            }
            Message::GateRunsLoaded(list) => {
                self.active_ops.remove("list-gates");
                self.gate_runs_loading = false;
                self.gate_runs_loaded = true;
                let selected_still_listed = self
                    .selected_gate_run
                    .as_ref()
                    .map(|name| list.iter().any(|r| &r.name == name))
                    .unwrap_or(false);
                self.gate_runs = list;
                if selected_still_listed {
                    Task::none()
                } else {
                    self.selected_gate_run = None;
                    self.gate_run = None;
                    match self.gate_runs.first() {
                        Some(first) => {
                            let name = first.name.clone();
                            self.load_gate_run_task(name)
                        }
                        None => Task::none(),
                    }
                }
            }
            Message::GateRunLoaded(result) => {
                self.active_ops.remove("load-gate");
                self.gate_run_loading = false;
                match result {
                    Ok(loaded) => {
                        self.gate_run = Some(loaded);
                        Task::none()
                    }
                    Err(e) => {
                        self.gate_run = None;
                        self.log(ToastKind::Error, format!("gate run load failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::HwProbeReady(result) => {
                self.active_ops.remove("hw-probe");
                match result {
                    Ok(snap) => {
                        self.hw_probe = Some(snap);
                        self.hw_probe_error = None;
                    }
                    Err(e) => {
                        self.hw_probe_error = Some(e.clone());
                        self.log(ToastKind::Warning, format!("hardware probe failed: {e}"));
                    }
                }
                Task::none()
            }
            Message::HealthChecked(result) => {
                self.active_ops.remove("health");
                match result {
                    Ok(h) => {
                        self.health_ok = Some(h.ok);
                        self.health_text =
                            format!("ok={} athena_configured={}", h.ok, h.athena_configured);
                    }
                    Err(e) => {
                        self.health_ok = Some(false);
                        self.health_text = format!("health failed: {e}");
                        self.log(ToastKind::Warning, format!("health check failed: {e}"));
                    }
                }
                Task::none()
            }
            Message::Reconciled(result) => {
                self.active_ops.remove("sync-drafts");
                if let Err(e) = result {
                    let paused = self.pause_run(format!("Could not save draft updates. {e}"));
                    return Task::batch([paused, self.refresh_drafts_task()]);
                }
                self.prepare_front()
            }
            Message::AssignmentsLoaded(result) => {
                self.active_ops.remove("assignments");
                match result {
                    Ok(resp) => {
                        if self
                            .settings
                            .discord_id
                            .as_ref()
                            .is_some_and(|id| !resp.discord_id.is_empty() && id != &resp.discord_id)
                        {
                            return self.pause_run(
                                "Assignments belong to another account. Relink in Settings.",
                            );
                        }
                        self.assignments_discord = resp.discord_id.clone();
                        self.assignments = expand_assignments(&resp.assignments);
                        let sync = self.reconcile_claims(resp);
                        self.assignments
                            .retain(|s| !run_queue::submitted(&self.drafts, s));
                        // A run code pasted before Fetch now matches its
                        // claim: a single-console claim syncs both
                        // console fields to itself (see the view/launch
                        // derivation, which uses the same helper).
                        let (fairbench_console, console_choice) = sync_consoles_for_run_code(
                            &self.assignments,
                            &self.run_code,
                            &self.fairbench_console,
                            &self.console_choice,
                        );
                        self.fairbench_console = fairbench_console;
                        self.console_choice = console_choice;
                        self.log(
                            ToastKind::Success,
                            format!("Loaded {} console assignments", self.assignments.len()),
                        );
                        if let Some(task) = sync {
                            return task;
                        }
                    }
                    Err(e) if self.runner.phase == Phase::Checking => {
                        return self.pause_run(format!("Cannot verify assignment. {e}"))
                    }
                    Err(e) => self.log(ToastKind::Error, format!("assignments failed: {e}")),
                }
                if self.runner.phase == Phase::Checking {
                    return self.prepare_front();
                }
                Task::none()
            }
            Message::SiteBuildsLoaded(result) => {
                self.active_ops.remove("site-builds");
                match result {
                    Ok(list) => {
                        let buildable_count = buildable_site_builds(&list).len();
                        self.site_builds = list;
                        // Keep a still-valid selection; otherwise default
                        // to the first buildable verified build.
                        let selection_valid = self
                            .selected_site_build_label
                            .as_deref()
                            .map(|label| {
                                buildable_site_builds(&self.site_builds)
                                    .iter()
                                    .any(|b| site_build_label(b) == label)
                            })
                            .unwrap_or(false);
                        if !selection_valid {
                            self.selected_site_build_label =
                                buildable_site_builds(&self.site_builds)
                                    .into_iter()
                                    .next()
                                    .map(|b| site_build_label(&b));
                        }
                        self.log(
                            ToastKind::Info,
                            format!(
                                "loaded {} site build(s) ({} ready to fetch)",
                                self.site_builds.len(),
                                buildable_count
                            ),
                        );
                    }
                    Err(e) => self.log(
                        ToastKind::Warning,
                        format!("site builds fetch failed (continuing without it): {e}"),
                    ),
                }
                Task::none()
            }
            Message::BuildFetchFinished(result) => {
                self.active_ops.remove("fetch-build");
                // Persist any lines the 1s tick had not drained yet.
                self.drain_build_log();
                let built = result.is_ok();
                match result {
                    Ok(exe) => {
                        self.fairbench_exe = exe.display().to_string();
                        self.refresh_build_preflight();
                        self.build_status = format!("ready: {}", exe.display());
                        self.log(
                            ToastKind::Success,
                            format!(
                                "build ready: {} (loaded into Freecam runner)",
                                exe.display()
                            ),
                        );
                    }
                    Err(e) => {
                        self.build_status = format!("error: {}", truncate_status_line(&e, 120));
                        self.log(
                            ToastKind::Error,
                            format!("clone & build failed: {}", e.replace('\n', " | ")),
                        );
                    }
                }
                if self.runner.phase == Phase::Preparing {
                    if built {
                        return self.launch_front();
                    }
                    return self.pause_run(self.build_status.clone());
                }
                Task::none()
            }
            Message::PairResult(result) => {
                self.active_ops.remove("pair");
                match result {
                    Ok(resp) => {
                        if self.settings.discord_id.as_deref() != Some(&resp.discord_id) {
                            self.reset_account();
                        }
                        self.settings.token = Some(resp.token);
                        self.settings.discord_id = Some(resp.discord_id);
                        self.pair_code.clear();
                        self.save_settings();
                        self.log(ToastKind::Success, "paired; token saved locally");
                        // Pairing implies both network opt-ins are on:
                        // opportunistically load the public build list.
                        self.active_tab = Tab::AssignmentsRun;
                        Task::batch([self.site_builds_task(false), self.assignments_task()])
                    }
                    Err(e) => {
                        self.log(ToastKind::Error, format!("pairing failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::UnlinkResult(result) => {
                self.active_ops.remove("unlink");
                self.confirm_unlink = false;
                match result {
                    Ok(true) => {
                        self.settings.token = None;
                        self.settings.discord_id = None;
                        self.reset_account();
                        self.save_settings();
                        self.log(ToastKind::Success, "unlinked; local token removed");
                    }
                    Ok(false) => self.log(ToastKind::Warning, "unlink complete (unlinked=false)"),
                    Err(e) => self.log(ToastKind::Error, format!("unlink failed: {e}")),
                }
                Task::none()
            }
            Message::DraftBuilt(result) => {
                self.active_ops.remove("build-draft");
                match result {
                    Ok(d) => {
                        self.log(
                            ToastKind::Success,
                            format!("built draft {} [{}]", d.id, d.status.as_str()),
                        );
                        self.selected_draft = Some(d.id.clone());
                        self.selected_file = d.files.first().map(|f| f.name.clone());
                        self.active_tab = Tab::Drafts;
                        self.refresh_drafts_task()
                    }
                    Err(e) => {
                        self.log(ToastKind::Error, format!("draft build failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::DraftSent(id, outcome) => {
                self.active_ops.remove("send-draft");
                self.log(
                    if outcome.starts_with("error") {
                        ToastKind::Error
                    } else {
                        ToastKind::Info
                    },
                    format!("draft {id}: {outcome}"),
                );
                self.refresh_drafts_task()
            }
            Message::BatchSent(summary) => {
                self.active_ops.remove("batch-send");
                self.log(ToastKind::Info, summary);
                self.refresh_drafts_task()
            }
            Message::DraftDeleted(id, result) => {
                self.active_ops.remove("delete-draft");
                match result {
                    Ok(true) => {
                        if self.selected_draft.as_deref() == Some(id.as_str()) {
                            self.selected_draft = None;
                            self.selected_file = None;
                        }
                        self.log(ToastKind::Success, format!("deleted draft {id}"));
                        self.refresh_drafts_task()
                    }
                    Ok(false) => {
                        self.log(ToastKind::Warning, "draft not found (already deleted?)");
                        self.refresh_drafts_task()
                    }
                    Err(e) => {
                        self.log(ToastKind::Error, format!("delete failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::DirtySendResult(result) => {
                self.active_ops.remove("send-dirty");
                match result {
                    Ok(text) => {
                        self.log(ToastKind::Success, text);
                        self.refresh_drafts_task()
                    }
                    Err(e) => {
                        self.log(ToastKind::Error, e);
                        Task::none()
                    }
                }
            }
            Message::FairBenchFinished(ok, text, zip_hint, run_tail) => {
                self.active_ops.remove("fairbench");
                let Some(run) = self.active_run.take() else {
                    return Task::none();
                };
                if let Ok(mut slot) = self.fairbench_pid.lock() {
                    *slot = None;
                }
                self.drain_fairbench_log();
                if run_tail.telemetry.has_any() {
                    self.fairbench_live_telemetry
                        .get_or_insert_with(Default::default)
                        .merge(run_tail.telemetry);
                }
                self.push_log_line(text.clone());
                let queued = self.runner.phase == Phase::Running;
                self.gate_runs_loaded = false;
                // Never search previous log lines or pick the first same-console claim.
                let zip = zip_hint
                    .filter(|z| !z.is_empty())
                    .or_else(|| scan_fairbench_zip(text.split(" | ")));
                let failure = if self.runner.aborting || run_tail.cancelled.is_some() {
                    Some("Run stopped. No result was submitted.".to_string())
                } else if run_tail.scrub_failed.is_some() {
                    Some("Scrubbing failed. Nothing was submitted.".into())
                } else if !ok {
                    Some(format!(
                        "FairBench failed. {}",
                        truncate_status_line(&text, 150)
                    ))
                } else if !zip.as_ref().is_some_and(|p| Path::new(p).is_file()) {
                    Some("FairBench did not deliver a result ZIP. Check the activity log.".into())
                } else {
                    None
                };
                self.runner.aborting = false;
                if let Some(reason) = failure {
                    if queued {
                        return self.pause_run(reason);
                    }
                    self.log(ToastKind::Error, reason);
                    return Task::none();
                }
                let zip = zip.unwrap();
                self.input_path = zip.clone();
                self.console_choice =
                    console_from_fairbench_profile(&run.profile).unwrap_or_else(|| "S".into());
                self.run_code = run.code.clone();
                self.build_expires_at = run.expires_at;
                self.crashed = false;
                if run.code.is_empty() {
                    self.active_tab = Tab::Gates;
                    self.log(
                        ToastKind::Success,
                        format!("Local run complete. Results loaded; scrubbed ZIP: {zip}"),
                    );
                    return self.refresh_gate_runs_task();
                }
                if queued {
                    self.runner.phase = Phase::Saving;
                }
                self.save_result(run, zip)
            }
            Message::RunAbortResult(result) => match result {
                Ok(text) => {
                    self.log(ToastKind::Info, text);
                    Task::none()
                }
                Err(e) => {
                    self.log(ToastKind::Error, format!("abort failed: {e}"));
                    Task::none()
                }
            },
            Message::ExternalLinkResult(result) => match result {
                Ok(text) => {
                    self.log(ToastKind::Info, text);
                    Task::none()
                }
                Err(e) => {
                    self.log(ToastKind::Warning, e);
                    Task::none()
                }
            },
            Message::UpdateChecked(result) => {
                self.active_ops.remove("update-check");
                match result {
                    Ok(info) => {
                        if is_newer_version(&info.tag_name, APP_VERSION) {
                            let toast =
                                update_available_toast(&info.tag_name, APP_VERSION, &info.html_url);
                            self.update_status_text = toast.clone();
                            self.update_info = Some(UpdateInfo::from(&info));
                            self.log(ToastKind::Info, toast);
                        } else {
                            self.update_info = None;
                            let toast = up_to_date_toast(APP_VERSION);
                            self.update_status_text = toast.clone();
                            self.log(ToastKind::Info, toast);
                        }
                    }
                    Err(e) => {
                        // Keep any previously found banner; a transient
                        // failure (offline, rate limit) is not news.
                        let toast = if e.starts_with("update check failed:") {
                            e
                        } else {
                            format!("update check failed: {e}")
                        };
                        self.update_status_text = toast.clone();
                        self.log(ToastKind::Warning, toast);
                    }
                }
                Task::none()
            }
            Message::CheckUpdates => self.update_check_task(true),
            Message::InstallUpdate => {
                if self.active_ops.contains("install-update") {
                    self.log(ToastKind::Warning, "in-place update already in progress");
                    return Task::none();
                }
                if self.runner_busy() {
                    self.log(
                        ToastKind::Warning,
                        "Wait for the active benchmark run to finish before updating.",
                    );
                    return Task::none();
                }
                if !self.public_network_allowed("in-place update") {
                    return Task::none();
                }
                let Some(info) = self.update_info.clone() else {
                    self.log(ToastKind::Warning, "No update available to install.");
                    return Task::none();
                };
                if !info.can_update_in_place() {
                    self.log(
                        ToastKind::Warning,
                        "This release has no Windows portable ZIP for in-place update; use View release instead.",
                    );
                    return Task::none();
                }
                let Some(install_dir) = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
                else {
                    self.log(
                        ToastKind::Warning,
                        "Could not determine installation folder for in-place update.",
                    );
                    return Task::none();
                };
                if let Ok(mut buf) = self.update_progress_buffer.lock() {
                    buf.clear();
                }
                let tag = normalize_version_tag(&info.tag_name);
                self.active_ops.insert("install-update".to_string());
                self.update_status_text = format!("downloading {tag}…");
                self.log(ToastKind::Info, format!("Starting verified update to {tag}…"));
                let release = info.to_release_info();
                let version = APP_VERSION.to_string();
                let buffer = self.update_progress_buffer.clone();
                Task::perform(
                    blocking(move || {
                        let mut on_progress = |line: String| push_shared_line(&buffer, line);
                        stage_in_place_update(&release, &install_dir, &version, &mut on_progress)
                    }),
                    Message::UpdateStaged,
                )
            }
            Message::UpdateStaged(result) => {
                self.active_ops.remove("install-update");
                self.drain_update_progress();
                match result {
                    Ok(staged) => {
                        let tag = normalize_version_tag(&staged.tag_name);
                        match launch_staged_update(&staged) {
                            Ok(()) => {
                                self.update_status_text =
                                    format!("Applying update {tag} and restarting…");
                                self.log(
                                    ToastKind::Success,
                                    format!("Applying update {tag} and restarting…"),
                                );
                                iced::exit()
                            }
                            Err(e) => {
                                let msg = format!("update failed: {e}");
                                self.update_status_text = msg.clone();
                                self.log(ToastKind::Warning, msg);
                                Task::none()
                            }
                        }
                    }
                    Err(e) => {
                        let msg = if e.starts_with("update failed:") {
                            e
                        } else {
                            format!("update failed: {e}")
                        };
                        self.update_status_text = msg.clone();
                        self.log(ToastKind::Warning, msg);
                        Task::none()
                    }
                }
            }
            Message::OpenReleasePage => {
                let Some(info) = self.update_info.clone() else {
                    return Task::none();
                };
                // Spawn failures land in ExternalLinkResult as a
                // warning toast; the UI never crashes on them.
                Task::perform(
                    blocking(move || open_release_url(&info.html_url)),
                    Message::ExternalLinkResult,
                )
            }
            Message::RefreshAssignments => self.assignments_task(),
            Message::RefreshSiteBuilds => self.site_builds_task(true),
            Message::SiteBuildSelected(label) => {
                if buildable_site_builds(&self.site_builds)
                    .iter()
                    .any(|b| site_build_label(b) == label)
                {
                    self.reset_selection();
                    self.selected_site_build_label = Some(label);
                }
                Task::none()
            }
            Message::CloneAndBuildClicked => self.clone_and_build_selected_task(),
            Message::CustomRepoUrlChanged(v) => {
                self.custom_repo_url = v;
                Task::none()
            }
            Message::CloneCustomRepoClicked => self.clone_custom_repo_task(),
            Message::CancelBuildFetch => {
                if self.active_ops.contains("fetch-build") {
                    self.build_cancel.store(true, Ordering::SeqCst);
                    self.build_status = "cancelling build…".to_string();
                    if let Ok(guard) = self.build_pid.lock() {
                        if let Some(pid) = *guard {
                            kill_process_tree(pid);
                        }
                    }
                    self.log(ToastKind::Info, "Cancelling build…");
                }
                Task::none()
            }
            Message::RefreshDrafts => self.refresh_drafts_task(),
            Message::RefreshDirtyRuns => self.refresh_dirty_task(),
            Message::RefreshGateRuns => self.refresh_gate_runs_task(),
            Message::SelectGateRun(name) => self.load_gate_run_task(name),
            Message::TestHealth => self.health_task(),
            Message::RunHwProbe => self.hw_probe_task(),
            Message::SubmitPair => self.pair_task(),
            Message::ConfirmUnlinkClicked => {
                self.confirm_unlink = true;
                Task::none()
            }
            Message::CancelUnlink => {
                self.confirm_unlink = false;
                Task::none()
            }
            Message::DoUnlink => self.unlink_task(),
            Message::ForgetLocalPairing => {
                if self.confirm_unlink && self.can_unlink() {
                    self.settings.token = None;
                    self.settings.discord_id = None;
                    self.reset_account();
                    self.pair_code.clear();
                    self.confirm_unlink = false;
                    self.save_settings();
                    self.log(ToastKind::Info,"Pairing forgotten on this PC. Use /workbench unlink in Discord to revoke it on the server.");
                }
                Task::none()
            }
            Message::OpenTransparencyModal => {
                self.open_transparency();
                Task::none()
            }
            Message::CloseTransparencyModal => {
                self.transparency_modal.open = false;
                Task::none()
            }
            Message::TransparencyCheckChanged(v) => {
                self.transparency_modal.check = v;
                Task::none()
            }
            Message::AcceptTransparency(accepted) => {
                if !self.transparency_modal.open {
                    return Task::none();
                }
                let link = self.transparency_modal.link_after_accept;
                let enable_downloads = self.transparency_modal.download_tools_after_accept;
                if accepted && self.transparency_modal.check {
                    if link {
                        self.settings.connect_activity = true;
                    }
                    if enable_downloads {
                        self.settings.download_tools = true;
                    }
                    self.settings.transparency_accepted = true;
                    self.save_settings();
                    self.transparency_modal.open = false;
                    self.transparency_modal.link_after_accept = false;
                    self.transparency_modal.download_tools_after_accept = false;
                    self.log(ToastKind::Success, "transparency accepted");
                    if link {
                        return self.pair_task();
                    }
                    if self.linked() && !self.runner_busy() {
                        return Task::batch([
                            self.site_builds_task(false),
                            self.assignments_task(),
                        ]);
                    }
                    if enable_downloads && self.site_builds.is_empty() && !self.runner_busy() {
                        return self.site_builds_task(false);
                    }
                } else {
                    self.transparency_modal.open = false;
                    self.transparency_modal.link_after_accept = false;
                    self.transparency_modal.download_tools_after_accept = false;
                }
                Task::none()
            }
            Message::OpenExternalLink(rel) => Task::perform(
                blocking(move || open_source_file(&rel)),
                Message::ExternalLinkResult,
            ),
            Message::ToggleSetting(which, v) => {
                match which {
                    SettingToggle::Connect => self.settings.connect_activity = v,
                    SettingToggle::Screenshots => self.settings.send_screenshots = v,
                    SettingToggle::AutoSend => self.settings.auto_send_runs = v,
                    SettingToggle::GithubUpdates => self.settings.check_github_updates = v,
                    SettingToggle::IdlePreflight => self.settings.idle_preflight = v,
                }
                self.save_settings();
                if which == SettingToggle::Connect && v {
                    if !self.settings.transparency_accepted {
                        self.open_transparency();
                    } else if self.linked() && !self.runner_busy() {
                        return Task::batch([
                            self.site_builds_task(false),
                            self.assignments_task(),
                        ]);
                    }
                }
                Task::none()
            }
            Message::ToggleAdvanced => {
                self.advanced_open = !self.advanced_open;
                Task::none()
            }
            Message::ToggleActivityLog => {
                self.activity_log_open = !self.activity_log_open;
                Task::none()
            }
            Message::OpenLogFolder => {
                let dir = log_folder_for(&self.log_path);
                // Spawn failures land in ExternalLinkResult as a
                // warning toast; the UI never crashes on them.
                Task::perform(
                    blocking(move || open_log_folder(&dir)),
                    Message::ExternalLinkResult,
                )
            }
            Message::PairCodeChanged(v) => {
                self.pair_code = v;
                Task::none()
            }
            Message::ApiBaseUrlChanged(v) => {
                if self.settings.token.is_some() || self.active_ops.contains("pair") {
                    self.log(
                        ToastKind::Warning,
                        "Unlink this device before changing the server.",
                    );
                    return Task::none();
                }
                self.settings.api_base_url = v.trim().to_string();
                self.health_text = "not checked".to_string();
                self.health_ok = None;
                self.save_settings();
                Task::none()
            }
            Message::DeviceLabelChanged(v) => {
                self.settings.device_label = v;
                self.save_settings();
                Task::none()
            }
            Message::KitPathOverrideChanged(v) => {
                self.kit_path_override_text = v.clone();
                self.settings.kit_path_override = Some(v);
                self.save_settings();
                Task::none()
            }
            Message::MaxBackgroundCpuPctChanged(v) => {
                self.idle_cpu_text = v.clone();
                if let Some(pct) = parse_idle_pct(&v) {
                    self.settings.max_background_cpu_pct = pct;
                    self.save_settings();
                }
                Task::none()
            }
            Message::MaxBackgroundGpuPctChanged(v) => {
                self.idle_gpu_text = v.clone();
                if let Some(pct) = parse_idle_pct(&v) {
                    self.settings.max_background_gpu_pct = pct;
                    self.save_settings();
                }
                Task::none()
            }
            Message::IdleTimeoutSecChanged(v) => {
                self.idle_timeout_text = v.clone();
                if let Some(secs) = parse_idle_timeout_sec(&v) {
                    self.settings.idle_timeout_sec = secs;
                    self.save_settings();
                }
                Task::none()
            }
            Message::BrowseKitPath => {
                // Native picker dialog, as in the previous GUI. The dialog
                // itself is interactive; no heavy work runs here.
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    let text = path.display().to_string();
                    self.kit_path_override_text = text.clone();
                    self.settings.kit_path_override = Some(text);
                    self.save_settings();
                }
                Task::none()
            }
            Message::FairbenchExeChanged(v) => {
                self.fairbench_exe = v;
                self.refresh_build_preflight();
                Task::none()
            }
            Message::FairbenchConsoleChanged(v) => {
                let upper = v.trim().to_ascii_uppercase();
                self.fairbench_console = if upper == "BOTH" {
                    "BOTH".to_string()
                } else {
                    normalized_console_or_s(&upper)
                };
                Task::none()
            }
            Message::BrowseFairbenchExe => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Executable", &["exe"])
                    .pick_file()
                {
                    self.fairbench_exe = path.display().to_string();
                    self.refresh_build_preflight();
                }
                Task::none()
            }
            Message::InputPathChanged(v) => {
                self.input_path = v;
                Task::none()
            }
            Message::BrowseInputFolder => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.input_path = path.display().to_string();
                }
                Task::none()
            }
            Message::BrowseInputZip => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("ZIP archive", &["zip"])
                    .pick_file()
                {
                    self.input_path = path.display().to_string();
                }
                Task::none()
            }
            Message::RunCodeChanged(v) => {
                if !self.run_code.eq_ignore_ascii_case(v.trim()) {
                    self.fairbench_exe.clear();
                    self.build_preflight_warning = None;
                    self.build_detected_family = None;
                }
                self.build_expires_at = self
                    .assignments
                    .iter()
                    .find(|a| a.run_code.eq_ignore_ascii_case(v.trim()))
                    .map(|a| a.expires_at);
                self.run_code = v;
                // Pasting/typing a run code that matches a loaded
                // single-console claim auto-switches both console
                // fields to the claim console; when the code stops
                // matching (or is cleared) the fields are left alone
                // so manual picks are never fought.
                let (fairbench_console, console_choice) = sync_consoles_for_run_code(
                    &self.assignments,
                    &self.run_code,
                    &self.fairbench_console,
                    &self.console_choice,
                );
                self.fairbench_console = fairbench_console;
                self.console_choice = console_choice;
                // Reviewing existing evidence must never start a clone or compile.
                if self.active_tab == Tab::Import {
                    return Task::none();
                }
                // A pasted run code matching a loaded claim also
                // kicks off that claim's clone & build (same path as
                // clicking Use; reuse/double-start guards inside).
                if let Some(spec) = self
                    .assignments
                    .iter()
                    .find(|s| s.run_code.trim().eq_ignore_ascii_case(self.run_code.trim()))
                    .cloned()
                {
                    return self.maybe_start_build_for_spec(&spec);
                }
                Task::none()
            }
            Message::ConsoleChoiceChanged(v) => {
                self.console_choice = v;
                Task::none()
            }
            Message::CrashedChanged(v) => {
                self.crashed = v;
                Task::none()
            }
            Message::ClearBuildExpiry => {
                self.build_expires_at = None;
                Task::none()
            }
            Message::UseAssignment(spec) => {
                self.active_tab = Tab::Single;
                if self.run_code != spec.run_code || self.console_choice != spec.console {
                    self.reset_selection();
                }
                self.run_code = spec.run_code.clone();
                // Single-console spec: the claim sets the console, so
                // sync the runner console and the draft choice to it.
                // BOTH spec: leave both fields (normalized) so the
                // pickers remain the user's choice.
                let (fairbench_console, console_choice) = consoles_after_using_assignment(
                    &spec,
                    &self.fairbench_console,
                    &self.console_choice,
                );
                self.fairbench_console = fairbench_console;
                self.console_choice = console_choice;
                self.build_expires_at = Some(spec.expires_at);
                self.log(
                    ToastKind::Info,
                    format!(
                        "loaded run code {} ({}) into the draft builder",
                        spec.run_code, spec.console
                    ),
                );
                // Clone & build this claim's repo automatically
                // (ready-marker reuse / double-start guards inside).
                self.maybe_start_build_for_spec(&spec)
            }
            Message::LaunchFairBench => self.launch_fairbench_task(),
            Message::AbortFairBench => {
                self.camera
                    .cancel
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                self.camera.pending_consoles.clear();
                if self.active_run.is_some() && self.fairbench_pid.lock().is_ok_and(|p| p.is_none())
                {
                    self.runner.aborting = true;
                    self.log(ToastKind::Info, "Stopping after preparation.");
                    return Task::none();
                }
                self.abort_fairbench_task()
            }
            Message::BuildDraft => {
                if self.input_path.trim().is_empty() || self.run_code.trim().is_empty() {
                    self.log(
                        ToastKind::Warning,
                        "enter an input folder/ZIP and a run code to build",
                    );
                    Task::none()
                } else {
                    self.build_draft_task()
                }
            }
            Message::SelectDraft(id) => {
                self.selected_draft = Some(id.clone());
                self.selected_file = self
                    .drafts
                    .iter()
                    .find(|d| d.id == id)
                    .and_then(|d| d.files.first().map(|f| f.name.clone()));
                Task::none()
            }
            Message::SelectDraftFile(name) => {
                self.selected_file = Some(name);
                Task::none()
            }
            Message::SendDraft(id) => self.send_draft_task(id),
            Message::BatchSendPending => self.batch_send_task(),
            Message::DeleteEntry(QueueKind::Drafts, id) => self.delete_draft_task(id),
            Message::SendDirtyRun(path_key) => self.send_dirty_task(&path_key),
            Message::ReviewFailure(path) => {
                if !self.runner_busy() {
                    self.reset_selection();
                    self.input_path = path.display().to_string();
                    self.crashed = true;
                    self.active_tab = Tab::Import;
                }
                Task::none()
            }
            Message::FileDropped(path) => {
                if self.active_tab != Tab::Import {
                    self.reset_selection();
                }
                self.input_path = path.display().to_string();
                self.active_tab = Tab::Import;
                self.log(
                    ToastKind::Info,
                    format!("dropped path loaded: {}", self.input_path),
                );
                Task::none()
            }
        }
    }

    fn single_view(&self) -> Element<'_, Message> {
        let importing = self.active_tab == Tab::Import;
        let accent = appearance::Accent::for_settings(&self.settings).1;
        fn compact_card<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
            container(content)
                .width(Length::Fill)
                .padding([8, 12])
                .style(|_| container::Style {
                    background: Some(iced::Background::Color(appearance::SURFACE)),
                    border: iced::Border::default()
                        .rounded(12)
                        .width(1)
                        .color(appearance::EDGE),
                    ..Default::default()
                })
                .into()
        }
        let mut col = column![row![
            text(if importing {
                "Import result"
            } else {
                "Single run"
            })
            .font(appearance::DISPLAY)
            .size(24),
            space().width(Length::Fill),
            button(if importing {
                "Back to single run"
            } else {
                "Import result"
            })
            .padding([5, 10])
            .on_press(Message::TabSelected(if importing {
                Tab::Single
            } else {
                Tab::Import
            })),
            button("Clear selection")
                .padding([5, 10])
                .on_press_maybe(
                    (!self.runner_busy()).then_some(Message::Queue(QueueAction::ClearSelection))
                )
        ]
        .align_y(iced::Alignment::Center)
        .spacing(8),]
        .width(Length::Fill)
        .spacing(6);
        if importing {
            col = col.push(text("Select a folder or ZIP (Freecam 2-pass bundle or legacy FairBench ZIP), then confirm its claim code and console before reviewing the scrubbed draft.").size(14).color(appearance::MUTED));
            return scrollable(col.push(self.import_view()).padding([4, 14]))
                .height(Length::Fill)
                .width(Length::Fill)
                .into();
        }

        // Compact 2-pass Freecam explainer banner.
        col = col.push(compact_card(
            row![
                text("2-Pass Freecam (VIrage v0.7.3)")
                    .font(appearance::DISPLAY)
                    .size(14),
                text("Warmup (6 zones) \u{2192} Measured (6 zones) \u{2192} Series S/X ZIP + FPS Bars")
                    .size(12)
                    .color(appearance::MUTED),
                space().width(Length::Fill),
                fps_bars::pill_badge("Kit 4 1:1 Parity + G1\u{2013}G4".into(), accent),
                fps_bars::pill_badge("FPS unlocked \u{00b7} 240 cap \u{00b7} VSync off".into(), appearance::SUCCESS),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .width(Length::Fill)
            .into(),
        ));

        // Step 1: GTA VI Game Folder.
        let game_path = Path::new(self.settings.game_exe.trim());
        let game_exists = game_path.is_file();
        let game_clean = game_exists && self.game_truekeys_warning.is_none();
        let game_badge = if game_clean {
            fps_bars::pill_badge("Clean".into(), appearance::SUCCESS)
        } else if game_exists {
            fps_bars::pill_badge("TrueKeys warning".into(), appearance::DANGER)
        } else {
            fps_bars::pill_badge("Required".into(), appearance::AMBER)
        };
        let mut step1 = column![
            row![
                text("Step 1 \u{00b7} GTA VI game folder")
                    .font(appearance::DISPLAY)
                    .size(15),
                space().width(Length::Fill),
                game_badge,
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            row![
                text_input("Browse to game_scarlett_master.exe", &self.settings.game_exe)
                    .padding([5, 8])
                    .size(13)
                    .on_input(|v| Message::Queue(QueueAction::Game(v)))
                    .width(Length::Fill),
                button("Browse").padding([5, 10]).on_press_maybe(
                    (!self.runner_busy()).then_some(Message::Queue(QueueAction::BrowseGame))
                ),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(8),
        ]
        .spacing(5)
        .width(Length::Fill);
        if let Some(warn) = &self.game_truekeys_warning {
            step1 = step1.push(text(warn.as_str()).size(12).color(appearance::DANGER));
        } else if !self.settings.game_exe.trim().is_empty() && !game_exists {
            step1 = step1.push(
                text("File not found. Choose your GTA VI game_scarlett_master.exe.")
                    .size(12)
                    .color(appearance::AMBER),
            );
        }
        col = col.push(compact_card(step1.into()));

        // Step 2: Port Build (Site build, Git URL, or local .exe).
        let buildable = buildable_site_builds(&self.site_builds);
        let build_labels: Vec<String> = buildable.iter().map(site_build_label).collect();
        let has_build_selection = self
            .selected_site_build_label
            .as_deref()
            .map(|label| buildable.iter().any(|b| site_build_label(b) == label))
            .unwrap_or(false);
        let build_running = self.active_ops.contains("fetch-build");
        let build_status_text = if build_running {
            match &self.build_last_line {
                Some(last) if !last.trim().is_empty() => {
                    format!("{} \u{2014} {last}", self.build_status)
                }
                _ => self.build_status.clone(),
            }
        } else {
            self.build_status.clone()
        };
        let can_clone_build = has_build_selection && !self.runner_busy() && !build_running;
        let build_exe_exists = Path::new(self.fairbench_exe.trim()).is_file();
        let build_badge = if let Some(warn) = &self.build_preflight_warning {
            if warn.contains("GUI launcher") {
                fps_bars::pill_badge("Launcher .exe".into(), appearance::DANGER)
            } else {
                fps_bars::pill_badge("Unsupported".into(), appearance::AMBER)
            }
        } else if let Some(family) = &self.build_detected_family {
            fps_bars::pill_badge(format!("Family: {family}"), appearance::SUCCESS)
        } else if build_exe_exists {
            fps_bars::pill_badge("Ready".into(), appearance::SUCCESS)
        } else {
            fps_bars::pill_badge("Required".into(), appearance::AMBER)
        };
        let mut step2 = column![
            row![
                text("Step 2 \u{00b7} Port build")
                    .font(appearance::DISPLAY)
                    .size(15),
                space().width(Length::Fill),
                build_badge,
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            row![
                text("Site build").width(86).size(13),
                pick_list(
                    build_labels,
                    self.selected_site_build_label.as_ref(),
                    Message::SiteBuildSelected,
                )
                .placeholder("Choose a site build")
                .padding([5, 8])
                .text_size(13)
                .style(|theme, status| {
                    let mut s = iced::widget::pick_list::default(theme, status);
                    s.placeholder_color = appearance::MUTED;
                    s.border = s.border.rounded(10);
                    s
                })
                .width(Length::Fill),
                button("Refresh").padding([5, 10]).on_press(Message::RefreshSiteBuilds),
                button("Clone & build").padding([5, 10]).on_press_maybe(if can_clone_build {
                    Some(Message::CloneAndBuildClicked)
                } else {
                    None
                }),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(8),
        ]
        .spacing(5)
        .width(Length::Fill);

        if let Some(sb) = self.selected_site_build() {
            let mut meta_parts = Vec::new();
            if !sb.author.trim().is_empty() {
                meta_parts.push(format!("by {}", sb.author.trim()));
            }
            if !sb.status.trim().is_empty() {
                meta_parts.push(sb.status.trim().to_string());
            }
            if sb.verified {
                meta_parts.push("verified".to_string());
            }
            if let Some(tag) = sb.tag.as_deref().filter(|t| !t.trim().is_empty()) {
                meta_parts.push(format!("tag {tag}"));
            } else if let Some(v) = sb.version_raw.as_deref().filter(|t| !t.trim().is_empty()) {
                meta_parts.push(format!("v{v}"));
            }
            if let Some(c) = sb.commit.as_deref().filter(|t| !t.trim().is_empty()) {
                meta_parts.push(c.chars().take(9).collect::<String>());
            }
            if let Some(host) = sb.repo_host.as_deref().filter(|t| !t.trim().is_empty()) {
                meta_parts.push(host.to_string());
            }
            if !meta_parts.is_empty() {
                step2 = step2.push(
                    text(meta_parts.join(" \u{00b7} "))
                        .size(11)
                        .color(appearance::MUTED),
                );
            }
        }

        // Latest local Series S / X FPS bar preview for the selected build or exe.
        let match_name = self
            .selected_site_build()
            .map(|b| b.name.clone())
            .or_else(|| self.build_detected_family.clone())
            .or_else(|| {
                Path::new(self.fairbench_exe.trim())
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string())
            });
        if let Some(needle) = match_name.filter(|s| !s.trim().is_empty()) {
            let needle_l = needle.trim().to_ascii_lowercase();
            let preview_rows: Vec<_> =
                fps_bars::build_comparison_rows(&self.camera.history, fps_bars::ResultsConsoleFilter::All)
                    .into_iter()
                    .filter(|r| {
                        let b = r.build.trim().to_ascii_lowercase();
                        b == needle_l || b.contains(&needle_l) || needle_l.contains(&b)
                    })
                    .take(2)
                    .collect();
            if !preview_rows.is_empty() {
                let pmax = preview_rows
                    .iter()
                    .map(|r| r.avg_fps)
                    .fold(60.0_f64, f64::max)
                    * 1.1;
                for pr in preview_rows {
                    let c_color = if pr.console == "X" {
                        iced::color!(0x4d9fff)
                    } else {
                        accent
                    };
                    step2 = step2.push(fps_bars::fps_bar_row(
                        format!("Last local: {}", pr.build),
                        Some((format!("Series {}", pr.console), c_color)),
                        pr.avg_fps,
                        pmax,
                        format!("{} frames", pr.frames),
                        accent,
                    ));
                }
            }
        }

        let mut git_row = row![
            text("Git URL").width(86).size(13),
            text_input(
                "https://github.com/owner/repo or .../releases/tag/v1.0",
                &self.custom_repo_url,
            )
            .padding([5, 8])
            .size(13)
            .on_input(Message::CustomRepoUrlChanged)
            .width(Length::Fill),
            button("Clone URL").padding([5, 10]).on_press_maybe(
                (!self.custom_repo_url.trim().is_empty() && !self.runner_busy() && !build_running)
                    .then_some(Message::CloneCustomRepoClicked)
            ),
        ]
        .align_y(iced::Alignment::Center)
        .spacing(8);
        if build_running {
            git_row = git_row.push(
                button("Cancel")
                    .padding([5, 10])
                    .style(iced::widget::button::danger)
                    .on_press(Message::CancelBuildFetch),
            );
        }
        step2 = step2.push(git_row).push(
            row![
                text("Build exe").width(86).size(13),
                text_input("Choose or compile the port .exe", &self.fairbench_exe)
                    .padding([5, 8])
                    .size(13)
                    .on_input(Message::FairbenchExeChanged)
                    .width(Length::Fill),
                button("Browse").padding([5, 10]).on_press_maybe(
                    (!self.runner_busy()).then_some(Message::BrowseFairbenchExe)
                ),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(8),
        );
        if let Some(warn) = &self.build_preflight_warning {
            step2 = step2.push(text(warn.as_str()).size(12).color(appearance::DANGER));
        }
        if build_status_text != "idle" {
            step2 = step2.push(
                text(truncate_status_line(&build_status_text, 120))
                    .size(12)
                    .color(appearance::MUTED),
            );
        }
        col = col.push(compact_card(step2.into()));

        // Step 3: Console target & optional Discord run code.
        let claim_console = self.current_claim_runner_console();
        let forced_console = match &claim_console {
            ClaimRunnerConsole::Forced(c) => Some(c.clone()),
            _ => None,
        };
        let is_both = forced_console.is_none()
            && self.fairbench_console.trim().eq_ignore_ascii_case("BOTH");
        let effective_label = if is_both {
            "BOTH".to_string()
        } else {
            forced_console
                .clone()
                .unwrap_or_else(|| normalized_console_or_s(&self.fairbench_console))
        };
        let mut console_row = row![text("Console").width(86).size(13)]
            .align_y(iced::Alignment::Center)
            .spacing(6);
        if let Some(forced) = &forced_console {
            console_row = console_row.push(badge(
                &forced_console_badge_label(forced),
                Color::from_rgb8(35, 95, 55),
            ));
        } else {
            for (val, label) in [
                ("S", "Series S (1080p)"),
                ("X", "Series X (4K)"),
                ("BOTH", "Both (S + X)"),
            ] {
                let selected = effective_label == val;
                let value_owned = val.to_string();
                console_row = console_row.push(
                    button(text(label).size(12))
                        .padding([5, 11])
                        .style(move |theme: &Theme, status| {
                            if selected {
                                appearance::primary(theme, status)
                            } else {
                                appearance::secondary(theme, status)
                            }
                        })
                        .on_press_maybe(
                            (!self.runner_busy())
                                .then_some(Message::FairbenchConsoleChanged(value_owned)),
                        ),
                );
            }
            console_row = console_row.push(
                text(fairbench_profile_label(&effective_label))
                    .size(11)
                    .color(appearance::MUTED),
            );
        }
        let step3 = column![
            row![
                text("Step 3 \u{00b7} Console target & claim")
                    .font(appearance::DISPLAY)
                    .size(15),
                space().width(Length::Fill),
                text(if matches!(claim_console, ClaimRunnerConsole::Both) {
                    "Claim allows both consoles"
                } else {
                    "Exports scrubbed Series S/X bundle"
                })
                .size(11)
                .color(if matches!(claim_console, ClaimRunnerConsole::Both) {
                    accent
                } else {
                    appearance::MUTED
                }),
            ]
            .align_y(iced::Alignment::Center)
            .width(Length::Fill),
            console_row,
            text(workbench_core::parity_preset::preset_summary_line(
                &effective_label,
                workbench_core::flight::DEFAULT_FREECAM_FPS_CAP,
            ))
            .size(11)
            .color(appearance::MUTED),
            row![
                text("Run code").width(86).size(13),
                text_input("Optional \u{2014} leave blank for local run", &self.run_code)
                    .padding([5, 8])
                    .size(13)
                    .on_input(Message::RunCodeChanged)
                    .width(Length::Fixed(270.0)),
                text("Discord claim code auto-loads the assigned build.")
                    .size(11)
                    .color(appearance::MUTED),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(8),
        ]
        .spacing(5)
        .width(Length::Fill);
        col = col.push(compact_card(step3.into()));

        // Step 4: Tools & Launch (Freecam-only!).
        let tools_on_disk = workbench_core::flight::virage_tools_ready(&self.builds_base_dir);
        let tools_badge = if tools_on_disk {
            fps_bars::pill_badge("VIrage v0.7.3 ready".into(), appearance::SUCCESS)
        } else if self.settings.tool_downloads_enabled() {
            fps_bars::pill_badge("Auto-download enabled".into(), accent)
        } else {
            fps_bars::pill_badge("Enable downloads".into(), appearance::AMBER)
        };
        let cta_label = if is_both {
            "Start freecam (Series S + X \u{00b7} 2-pass each)"
        } else if effective_label == "X" {
            "Start freecam (Series X \u{00b7} 2-pass)"
        } else {
            "Start freecam (Series S \u{00b7} 2-pass)"
        };
        let camera_issue = self.camera_issue();
        let mut actions = row![button(cta_label)
            .style(appearance::primary)
            .padding([8, 16])
            .on_press_maybe(
                (camera_issue.is_none() && !self.runner_busy())
                    .then_some(Message::Camera(camera::Action::Launch))
            )]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        if self.active_run.is_some() {
            actions = actions.push(
                button("Stop run")
                    .padding([8, 14])
                    .style(iced::widget::button::danger)
                    .on_press(Message::AbortFairBench),
            );
        } else if build_running {
            actions = actions.push(text("Preparing the build\u{2026}").size(12).color(appearance::MUTED));
        } else if let Some(issue) = camera_issue {
            actions = actions.push(text(issue).size(12).color(appearance::AMBER));
        }

        let mut step4 = column![
            row![
                text("Step 4 \u{00b7} Tools & launch")
                    .font(appearance::DISPLAY)
                    .size(15),
                space().width(Length::Fill),
                tools_badge,
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            row![
                self.downloads_control(),
                space().width(Length::Fill),
                checkbox(self.settings.idle_preflight)
                    .label("Wait for idle CPU/GPU")
                    .on_toggle(|v| Message::ToggleSetting(SettingToggle::IdlePreflight, v))
                    .size(16)
                    .text_size(13),
                button("Preferences")
                    .padding([4, 9])
                    .on_press(Message::TabSelected(Tab::Settings)),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(10),
            actions,
        ]
        .spacing(6)
        .width(Length::Fill);

        if let Some(run) = &self.active_run {
            step4 = step4.push(
                text(format!(
                    "{} running since {}: {} [{}]{}",
                    if self.camera.active {
                        "VIrage"
                    } else {
                        "Runner"
                    },
                    run.started_at,
                    run.exe,
                    run.profile,
                    run.pid.map(|p| format!(" pid {p}")).unwrap_or_default()
                ))
                .size(12)
                .color(appearance::MUTED),
            );
            if self.camera.active {
                step4 = step4.push(fps_bars::progress_bar(
                    self.camera.overall_fraction(),
                    self.camera.progress_title(),
                    self.camera.progress(),
                    accent,
                ));
                if let Some(fps) = self.camera.live_fps {
                    step4 = step4.push(fps_bars::fps_bar_row(
                        "Live FPS".into(),
                        Some(("Live".into(), accent)),
                        fps,
                        fps.max(60.0) * 1.1,
                        "Read-only victory.log".into(),
                        accent,
                    ));
                } else {
                    step4 = step4.push(
                        text("Measuring via VIrage DXGI\u{2026}")
                            .size(12)
                            .color(appearance::MUTED),
                    );
                }
            }
            let mut pane = column![text("Live log").size(13)]
                .spacing(2)
                .width(Length::Fill);
            for line in &self.log_lines {
                pane = pane.push(text(line.as_str()).font(Font::MONOSPACE).size(11));
            }
            step4 = step4.push(
                scrollable(pane)
                    .height(Length::Fixed(120.0))
                    .width(Length::Fill),
            );
        }
        col = col.push(compact_card(step4.into()));

        if let Some(last) = &self.runner.last_result {
            col = col.push(
                row![
                    text(truncate_status_line(last, 95))
                        .size(13)
                        .width(Length::Fill),
                    button("View drafts")
                        .padding([5, 10])
                        .on_press(Message::TabSelected(Tab::Drafts))
                ]
                .spacing(10),
            );
        }
        scrollable(col.padding([2, 10]))
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    fn import_view(&self) -> Element<'_, Message> {
        let now = self.now_unix;
        let forced_console = self.forced_runner_console();
        let build_valid = !self.input_path.trim().is_empty()
            && !self.run_code.trim().is_empty()
            && !self.runner_busy()
            && !self.draft_busy();
        // Same claim derivation as the runner card: a single-console
        // claim matching the run code pins the draft console too
        // (read-only badge, value synced by Use/paste/Fetch); a
        // both/no claim keeps the manual draft picker.
        let mut draft_code_row = row![
            text("Run code"),
            text_input("Code from Discord", &self.run_code)
                .on_input(Message::RunCodeChanged)
                .width(Length::Fixed(235.0)),
            text("Console"),
        ]
        .spacing(8);
        if let Some(forced) = &forced_console {
            draft_code_row = draft_code_row.push(badge(
                &forced_console_badge_label(forced),
                Color::from_rgb8(35, 95, 55),
            ));
        } else {
            draft_code_row = draft_code_row.push(
                pick_list(
                    vec!["S".to_string(), "X".to_string()],
                    Some(&self.console_choice),
                    Message::ConsoleChoiceChanged,
                )
                .width(Length::Fixed(80.0)),
            );
        }
        let draft_code_row = draft_code_row
            .push(
                checkbox(self.crashed)
                    .label("Crashed run")
                    .on_toggle(Message::CrashedChanged),
            )
            .width(Length::Fill);
        let mut builder = column![
            text("Result details").font(appearance::DISPLAY).size(19),
            row![
                text("Result folder or ZIP"),
                text_input("C:\\path\\run-folder or run.zip", &self.input_path)
                    .on_input(Message::InputPathChanged)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .width(Length::Fill),
            row![
                button("Browse folder").on_press(Message::BrowseInputFolder),
                button("Browse ZIP").on_press(Message::BrowseInputZip),
                text("You can also drop the result here.")
                    .size(14)
                    .color(appearance::MUTED),
            ]
            .spacing(8),
            draft_code_row,
        ]
        .spacing(8);
        if let Some(exp) = self.build_expires_at {
            builder = builder.push(
                row![
                    text(format!(
                        "expires_at {exp} - countdown {}",
                        fmt_countdown(exp - now)
                    )),
                    button("Clear expiry").on_press_maybe(
                        (!self
                            .assignments
                            .iter()
                            .any(|s| s.run_code.eq_ignore_ascii_case(self.run_code.trim())))
                        .then_some(Message::ClearBuildExpiry)
                    ),
                ]
                .spacing(8),
            );
        }
        if !build_valid {
            builder =
                builder.push(text("Enter an input folder/ZIP and a run code to build.").size(12));
        }
        builder = builder.push(
            button("Build scrubbed draft")
                .style(appearance::primary)
                .on_press_maybe(if build_valid {
                    Some(Message::BuildDraft)
                } else {
                    None
                }),
        );
        builder = builder.push(text(
            "Workbench strips memory dumps and traces. Screenshots are excluded unless you enable them in Settings.",
        ));
        card(builder)
    }

    fn drafts_view(&self) -> Element<'_, Message> {
        let now = self.now_unix;
        let pending_count = self
            .drafts
            .iter()
            .filter(|d| d.status == DraftStatus::Pending)
            .count();
        let selected = self
            .selected_draft
            .as_ref()
            .and_then(|id| self.drafts.iter().find(|d| &d.id == id));
        let available = !self.draft_busy();
        let can_send = available
            && self.linked()
            && selected.is_some_and(|d| {
                d.status == DraftStatus::Pending && d.expires_at.is_none_or(|expiry| expiry > now)
            });
        let mut col = column![
            text("Drafts").font(appearance::DISPLAY).size(27),
            hrule(),
            row![
                button("Refresh").on_press_maybe(available.then_some(Message::RefreshDrafts)),
                button("Send selected")
                    .style(appearance::primary)
                    .on_press_maybe(if can_send {
                        selected.map(|d| Message::SendDraft(d.id.clone()))
                    } else {
                        None
                    }),
                button(text(format!("Send all pending ({pending_count})"))).on_press_maybe(
                    (available && self.linked() && pending_count > 0)
                        .then_some(Message::BatchSendPending)
                ),
                button("Delete").on_press_maybe(
                    selected
                        .filter(|_| available)
                        .map(|d| Message::DeleteEntry(QueueKind::Drafts, d.id.clone()))
                ),
            ]
            .spacing(8),
        ]
        .spacing(10)
        .width(Length::Fill);

        if !self.linked() && pending_count > 0 {
            col = col.push(
                text("Link your account and turn on Connect in Settings to send pending drafts.")
                    .size(14),
            );
        } else if !available {
            col = col.push(text("Updating drafts...").size(14));
        }
        let mut list = column![].spacing(6).width(Length::Fill);
        for d in &self.drafts {
            let is_selected = self.selected_draft.as_deref() == Some(d.id.as_str());
            let mut r = row![
                button(
                    text(format!("{}   /   Series {}", d.run_code, d.console))
                        .width(Length::Fixed(320.0))
                )
                .on_press(Message::SelectDraft(d.id.clone()))
                .style(move |theme: &Theme, status| {
                    if is_selected {
                        iced::widget::button::primary(theme, status)
                    } else {
                        iced::widget::button::secondary(theme, status)
                    }
                }),
                badge(d.status.as_str(), status_color(&d.status)),
            ]
            .spacing(8);
            if let Some(cd) = d.countdown_secs(now) {
                r = r.push(text(fmt_countdown(cd)));
            }
            r = r.push(text(format!("replacements: {}", d.total_replacements())));
            list = list.push(r);
        }
        if self.drafts.is_empty() {
            list = list.push(text(
                "Claimed runs save drafts here. You can also import a ZIP from Single run.",
            ));
        }
        if let Some(draft) = selected {
            list = list.push(hrule());
            list = list.push(
                text(format!(
                    "Draft {} - {} console {}",
                    draft.id, draft.run_code, draft.console
                ))
                .size(16),
            );
            list = list.push(badge(draft.status.as_str(), status_color(&draft.status)));
            list = list.push(text(format!(
                "crashed: {} | total replacements: {}",
                draft.crashed,
                draft.total_replacements()
            )));
            if let Some(summary) = &draft.crash_summary {
                list = list.push(text(format!("crash_summary: {summary}")));
            }
            if matches!(draft.status, DraftStatus::LateAccepted | DraftStatus::PendingReview) {
                if let Some(review) = &draft.review {
                    list = list.push(row![
                        text(format!("Bot draft #{}", review.draft_id)),
                        button("Check decision").on_press_maybe(
                            (available && self.linked() && !self.runner_busy()
                                && !self.active_ops.contains("assignments"))
                                .then_some(Message::RefreshAssignments)
                        )
                    ].spacing(10));
                } else {
                    list = list.push(text("This upload has no review ID. Ask a Tester Lead for the decision."));
                }
            }
            if draft.status == DraftStatus::LateAccepted {
                list = list.push(text("Received after the deadline. A lead must approve this run before it counts."));
            }
            if draft.status == DraftStatus::PendingReview {
                list = list.push(text("Received by the bot. A lead needs to review the files before this run can count."));
            }
            if draft.status == DraftStatus::NotCounted {
                list = list.push(text("Received for diagnostics. The claim still needs a clean run."));
            }
            if draft.status == DraftStatus::QuarantinedPii {
                let counts_txt = draft
                    .pii_counts
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                list = list.push(
                    text(format!(
                        "QUARANTINED (PII counts: {counts_txt}). Remediation: inspect the scrubbed \
                         preview below, fix the source log, rebuild the draft, then send the new \
                         pending draft. Nothing was published."
                    ))
                    .color(Color::from_rgb8(230, 110, 90)),
                );
            }
            if draft.status == DraftStatus::HardwareMismatch {
                list = list.push(
                    text(format!(
                        "HARDWARE MISMATCH on field '{}'. Rebuild the draft on the claimed hardware \
                         class or ask a Lead in Discord. Nothing was published.",
                        draft.mismatch_field.clone().unwrap_or_default()
                    ))
                    .color(Color::from_rgb8(230, 160, 80)),
                );
            }
            if draft.status == DraftStatus::DeadExpired {
                list = list.push(
                    text("EXPIRED: Send is blocked. A Lead late-draft override in Discord is required.")
                        .color(Color::from_rgb8(180, 180, 190)),
                );
            }
            if let Some(err) = &draft.last_error {
                list = list.push(text(format!("last error: {err}")));
            }
            list = list.push(text("Per-file replacement counts:"));
            for f in &draft.files {
                let counts_txt = f
                    .counts
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let label = if counts_txt.is_empty() {
                    f.name.clone()
                } else {
                    format!("{} ({})", f.name, counts_txt)
                };
                let f_selected = self.selected_file.as_deref() == Some(f.name.as_str());
                list = list.push(
                    button(text(label).width(Length::Fill))
                        .width(Length::Fill)
                        .on_press(Message::SelectDraftFile(f.name.clone()))
                        .style(move |theme: &Theme, status| {
                            if f_selected {
                                iced::widget::button::primary(theme, status)
                            } else {
                                iced::widget::button::secondary(theme, status)
                            }
                        }),
                );
            }
            if let Some(fname) = &self.selected_file {
                if let Some(file) = draft.files.iter().find(|f| &f.name == fname) {
                    let source = if !file.text.is_empty() {
                        file.text.as_str()
                    } else {
                        file.preview.as_str()
                    };
                    let total_chars = source.chars().count();
                    let mut shown: String = source.chars().take(20_000).collect();
                    if total_chars > 20_000 {
                        shown.push_str(&format!(
                            "\n... [display truncated at 20000 of {total_chars} chars; \
                             the full scrubbed text remains in the draft manifest]"
                        ));
                    }
                    list = list.push(hrule());
                    list = list.push(text(format!("Scrubbed preview: {fname}")).size(16));
                    if shown.is_empty() {
                        list = list.push(text("(no scrubbed text for this file)"));
                    } else {
                        list = list.push(
                            text(shown)
                                .font(Font::MONOSPACE)
                                .size(12)
                                .width(Length::Fill)
                                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                        );
                    }
                }
            }
        }
        col = col.push(scrollable(list).height(Length::Fill).width(Length::Fill));
        col.into()
    }

    fn dirty_view(&self) -> Element<'_, Message> {
        let mut col = column![
            text("Dirty / Failed Runs").size(24),
            hrule(),
            container(
                text("DIRTY / FAILED - NON-SCORING")
                    .color(Color::WHITE)
                    .size(18)
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(10)
            .style(|_| container::Style {
                background: Some(iced::Background::Color(Color::from_rgb8(165, 35, 30))),
                ..Default::default()
            }),
            text(
                "Parity failed or crashed bundles are never publishable and never count toward \
                 coverage. Sending is explicit opt-in per bundle, below.",
            ),
            row![
                button("Refresh").on_press(Message::RefreshDirtyRuns),
                text(format!("dirty dir: {}", dirty_dir().display())).size(12),
            ]
            .spacing(8),
        ]
        .spacing(10)
        .width(Length::Fill);

        let mut list = column![].spacing(8).width(Length::Fill);
        for entry in &self.dirty_runs {
            let (kind_label, kind_color) = match entry.kind {
                DirtyKind::ParityBundle => ("DIRTY-PARITY bundle", Color::from_rgb8(165, 35, 30)),
                DirtyKind::FailedRun => ("Failed run", Color::from_rgb8(170, 100, 25)),
            };
            let size_label = if entry.kind == DirtyKind::ParityBundle {
                format!("{} bytes", entry.size_bytes)
            } else {
                "-".to_string()
            };
            let mut card_col = column![
                row![
                    text(entry.name.as_str()).size(14).width(Length::Fill),
                    badge(kind_label, kind_color),
                ]
                .spacing(8)
                .width(Length::Fill),
                row![
                    text(format!(
                        "run_code: {}",
                        entry.run_code.clone().unwrap_or_else(|| "-".to_string())
                    )),
                    text(format!(
                        "console: {}",
                        entry.console.clone().unwrap_or_else(|| "-".to_string())
                    )),
                    text(size_label),
                    text(entry.path.display().to_string()).size(11),
                ]
                .spacing(12),
            ]
            .spacing(6);
            let path_key = entry.path.display().to_string();
            match (&entry.run_code, &entry.console) {
                (Some(_), Some(_)) => {
                    card_col = card_col.push(
                        row![
                            button("Send for Quota & Dev Diagnostics").on_press_maybe(
                                (self.linked() && !self.active_ops.contains("send-dirty"))
                                    .then_some(Message::SendDirtyRun(path_key))
                            ),
                            text(
                                "Uses the existing crashed-draft upload path only (build crashed \
                                 draft, then send). NON-SCORING server-side.",
                            )
                            .size(12),
                        ]
                        .spacing(8),
                    );
                }
                _ => {
                    card_col = card_col.push(
                        row![
                            button("Review in Single run").on_press_maybe(
                                (entry.kind == DirtyKind::FailedRun && !self.runner_busy())
                                    .then(|| Message::ReviewFailure(entry.path.clone()))
                            ),
                            text("Choose the run code and console before sending diagnostics.")
                                .size(12),
                        ]
                        .spacing(8),
                    );
                }
            }
            list = list.push(card(card_col));
        }
        if self.dirty_runs.is_empty() {
            list = list.push(text(
                "No dirty parity bundles or failed runs found. Dirty bundles are written to \
                 <program folder>/dirty/*_DIRTY-PARITY.7z by parity-auditor (no .ready marker); \
                 failed runs are listed from local failed_runs folders when present.",
            ));
        }
        col = col.push(scrollable(list).height(Length::Fill).width(Length::Fill));
        col.into()
    }

    fn gates_view(&self) -> Element<'_, Message> {
        let mut col = column![
            text("Results").font(appearance::DISPLAY).size(27),
            hrule(),
            row![button("Refresh").on_press_maybe(if self.gate_runs_loading {
                None
            } else {
                Some(Message::RefreshGateRuns)
            })]
            .spacing(8),
        ]
        .spacing(10)
        .width(Length::Fill);

        col = col.push(self.camera_view());
        if self.gate_runs.is_empty() {
            // Keep Results focused on Freecam FPS bars unless legacy FairBench receipts exist.
        } else {
            col = col.push(
                text("Legacy standard runs")
                    .font(appearance::DISPLAY)
                    .size(21),
            );
            // Left: run list (name + overall badge).
            let mut left = column![text("Runs").size(16)]
                .spacing(6)
                .width(Length::Fixed(320.0));
            for listing in &self.gate_runs {
                let is_selected = self.selected_gate_run.as_deref() == Some(listing.name.as_str());
                let overall_label = gate_run_overall_label(listing);
                left = left.push(
                    row![
                        button(text(listing.name.as_str()).width(Length::Fill))
                            .width(Length::Fill)
                            .on_press(Message::SelectGateRun(listing.name.clone()))
                            .style(move |theme: &Theme, status| {
                                if is_selected {
                                    iced::widget::button::primary(theme, status)
                                } else {
                                    iced::widget::button::secondary(theme, status)
                                }
                            }),
                        badge(&overall_label, gate_status_color(&overall_label)),
                    ]
                    .spacing(8)
                    .width(Length::Fill),
                );
            }

            // Right: selected run detail.
            let mut right = column![].spacing(8).width(Length::Fill);
            match &self.gate_run {
                Some(loaded) => {
                    let receipt = &loaded.receipt;
                    let overall_label = receipt.overall().unwrap_or_else(|| "-".to_string());
                    let run_status_label = receipt
                        .run_status()
                        .or_else(|| loaded.run_summary_overall.clone())
                        .unwrap_or_else(|| "-".to_string());
                    let mut heading = row![
                        badge(&overall_label, gate_status_color(&overall_label)),
                        text(format!("runStatus: {run_status_label}")),
                    ]
                    .spacing(8);
                    if receipt.is_legacy() {
                        heading =
                            heading.push(badge("legacy receipt", Color::from_rgb8(90, 90, 100)));
                    }
                    right = right.push(heading);
                    let parity = receipt.parity();
                    right = right.push(text(gate_parity_line(
                        parity.as_ref(),
                        loaded.parity_status.as_deref(),
                    )));
                    right = right.push(text(console_values_held_line(loaded.console_values_held)));
                    if let Some(summary) = &loaded.run_summary_overall {
                        right =
                            right.push(text(format!("run_summary overall: {summary}")).size(12));
                    }
                    let entries: Vec<GateEntryView> = receipt.gate_entries();
                    let any_manual = entries.iter().any(|e| e.effective_manual_review);
                    for entry in &entries {
                        let disp = display_status(entry);
                        let mut head_row = row![
                            badge(&disp, gate_status_color(&disp)),
                            text(entry.caption.clone()).size(15).width(Length::Fill),
                        ]
                        .spacing(8)
                        .width(Length::Fill);
                        if disp == "MANUAL" {
                            head_row =
                                head_row.push(text(format!("raw: {}", entry.status)).size(12));
                        }
                        let detail = if entry.detail.trim().is_empty() {
                            "-".to_string()
                        } else {
                            entry.detail.clone()
                        };
                        let entry_col = column![
                            head_row,
                            text(detail)
                                .width(Length::Fill)
                                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                        ]
                        .spacing(4)
                        .width(Length::Fill);
                        right = right.push(card(entry_col));
                    }
                    if any_manual {
                        right = right.push(
                            text(GATE_MANUAL_REVIEW_NOTE)
                                .size(12)
                                .color(Color::from_rgb8(230, 180, 80)),
                        );
                    }
                }
                None => {
                    if self.gate_run_loading {
                        right = right.push(text("Loading gate run..."));
                    } else {
                        right = right.push(text("Select a run on the left."));
                    }
                }
            }

            let content = row![left, right].spacing(12).width(Length::Fill);
            col = col.push(content);
        }
        scrollable(col)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn settings_view(&self) -> Element<'_, Message> {
        let mut col = column![].spacing(10).width(Length::Fill);
        let mut heading = row![text("Settings").font(appearance::DISPLAY).size(27)]
            .align_y(iced::Alignment::Center)
            .spacing(10);
        if let Some(saved) = &self.saved_at {
            heading = heading.push(
                text(format!("Saved {saved}"))
                    .color(Color::from_rgb8(90, 200, 120))
                    .size(12),
            );
        }
        col = col.push(heading);
        col = col.push(card(
            row![
                text("Accent color").font(appearance::DISPLAY).size(18),
                space().width(Length::Fill),
                appearance::picker(appearance::Accent::for_settings(&self.settings))
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center),
        ));
        if let Some(w) = &self.settings_warning {
            col = col.push(text(w.as_str()).color(Color::from_rgb8(230, 180, 80)));
        }
        col = col.push(text("Testing server").font(appearance::DISPLAY).size(20));
        col = col.push(
            text(if self.settings.token.is_some() {
                "Unlink this device to change the server address."
            } else {
                "Use the server address from staff. The default address works for a local bot."
            })
            .size(14),
        );
        let address = text_input("Server URL", &self.settings.api_base_url).width(Length::Fill);
        let address = if self.settings.token.is_some() || self.active_ops.contains("pair") {
            address
        } else {
            address.on_input(Message::ApiBaseUrlChanged)
        };
        col = col.push(
            row![
                address,
                button("Test connection").on_press_maybe(
                    (self.settings.connect_activity && self.settings.transparency_accepted)
                        .then_some(Message::TestHealth)
                ),
                text(truncate_status_line(&self.health_text, 55)).size(14)
            ]
            .spacing(10),
        );
        col = col.push(
            toggler(self.settings.connect_activity)
                .label("Connect to actiVIty")
                .on_toggle(|v| Message::ToggleSetting(SettingToggle::Connect, v)),
        );
        if self.settings.token.is_none() {
            col = col.push(
                text("Get a code with /workbench link in Discord and enter it here.").size(15),
            );
            col = col.push(
                row![
                    text("Pairing code"),
                    text_input("10-minute code", &self.pair_code)
                        .secure(true)
                        .on_input(Message::PairCodeChanged)
                        .on_submit(Message::SubmitPair)
                        .width(Length::Fixed(220.0)),
                    button(if self.active_ops.contains("pair") {
                        "Linking..."
                    } else {
                        "Link"
                    })
                    .on_press_maybe(
                        (self.settings.connect_activity
                            && !self.active_ops.contains("pair")
                            && !self.pair_code.trim().is_empty()
                            && !self.runner_busy())
                        .then_some(Message::SubmitPair)
                    ),
                    button("View Transparency").on_press(Message::OpenTransparencyModal),
                ]
                .spacing(8),
            );
        } else {
            col = col.push(button("View privacy notice").on_press(Message::OpenTransparencyModal));
        }
        if self.confirm_unlink {
            col = col.push(
                row![
                    text("Both options clear this queue and pairing. Forget locally leaves the server link active.")
                        .size(14).width(Length::Fill).color(Color::from_rgb8(255,198,109)),
                    button("Forget locally").on_press_maybe(self.can_unlink().then_some(Message::ForgetLocalPairing))
                        .style(iced::widget::button::secondary),
                    button("Unlink on server")
                        .on_press_maybe((self.can_unlink() && self.linked()).then_some(Message::DoUnlink))
                        .style(|theme: &Theme, status| iced::widget::button::danger(theme, status)),
                    button("Cancel").on_press(Message::CancelUnlink),
                ]
                .spacing(8),
            );
        } else if self.settings.token.is_some() {
            col = col.push(
                row![
                    button("Unlink")
                        .on_press_maybe(self.can_unlink().then_some(Message::ConfirmUnlinkClicked))
                        .style(|theme: &Theme, status| iced::widget::button::danger(theme, status)),
                    text(format!(
                        "paired discord_id: {}",
                        self.settings
                            .discord_id
                            .clone()
                            .unwrap_or_else(|| "-".to_string())
                    )),
                    text(format!(
                        "transparency accepted: {}",
                        if self.settings.transparency_accepted {
                            "yes"
                        } else {
                            "no"
                        }
                    ))
                    .size(12),
                ]
                .spacing(8),
            );
        }

        col = col.push(hrule());
        col = col.push(text("Run preferences").size(18));
        col = col.push(
            toggler(self.settings.send_screenshots)
                .label("Capture screenshots and include them in local result ZIPs")
                .on_toggle(|v| Message::ToggleSetting(SettingToggle::Screenshots, v)),
        );
        col = col.push(
            toggler(self.settings.auto_send_runs)
                .label("Send claimed runs automatically after saving a scrubbed draft")
                .on_toggle(|v| Message::ToggleSetting(SettingToggle::AutoSend, v)),
        );
        let mut update_row = row![
            toggler(self.settings.check_github_updates)
                .label("Check GitHub for updates")
                .on_toggle(|v| Message::ToggleSetting(SettingToggle::GithubUpdates, v)),
            button(text("Check now")).on_press(Message::CheckUpdates),
        ]
        .spacing(8);
        if let Some(info) = &self.update_info {
            if info.can_update_in_place() {
                let updating = self.active_ops.contains("install-update");
                let label = if updating {
                    "Updating…"
                } else {
                    "Update in place"
                };
                update_row = update_row.push(
                    button(text(label))
                        .on_press_maybe((!updating && !self.runner_busy()).then_some(Message::InstallUpdate)),
                );
            }
            update_row = update_row.push(button(text("View release")).on_press(Message::OpenReleasePage));
        }
        col = col.push(update_row);
        col = col.push(text(format!("update check: {}", self.update_status_text)).size(12));
        col = col.push(hrule());
        col = col.push(text("FairBench idle preflight").size(16));
        col = col.push(
            toggler(self.settings.idle_preflight)
                .label("Wait for idle CPU and GPU before starting a run")
                .on_toggle(|v| Message::ToggleSetting(SettingToggle::IdlePreflight, v)),
        );
        col = col.push(
            row![
                text("Max background CPU %:"),
                text_input("15", &self.idle_cpu_text)
                    .on_input(Message::MaxBackgroundCpuPctChanged)
                    .width(Length::Fixed(90.0)),
                text("Max background GPU %:"),
                text_input("20", &self.idle_gpu_text)
                    .on_input(Message::MaxBackgroundGpuPctChanged)
                    .width(Length::Fixed(90.0)),
                text("Idle timeout sec:"),
                text_input("120", &self.idle_timeout_text)
                    .on_input(Message::IdleTimeoutSecChanged)
                    .width(Length::Fixed(90.0)),
            ]
            .spacing(8),
        );
        col = col.push(
            text("Kit defaults: CPU 15%, GPU 20%, timeout 120s. Non-default values are passed to run_fairbench.ps1 on launch and saved in settings.json.")
                .size(12),
        );
        col = col.push(hrule());
        // Hardware probe card (privacy-clean snapshot, sent once on pairing).
        col = col.push(hrule());
        col = col.push(text("Hardware probe (hw-probe)").size(16));
        let mut probe_col = column![].spacing(6).width(Length::Fill);
        match &self.hw_probe {
            Some(snap) => {
                let vendor =
                    workbench_core::hardware::vendor_from_pci_id(snap.vendor_id).unwrap_or("-");
                probe_col = probe_col.push(text(format!(
                    "GPU: {} (vendor {} 0x{:04x}, device 0x{:04x})",
                    snap.gpu_name, vendor, snap.vendor_id, snap.device_id
                )));
                probe_col = probe_col.push(text(format!(
                    "VRAM: {} MiB   driver: {}",
                    snap.vram_mb,
                    snap.driver_version
                        .clone()
                        .unwrap_or_else(|| "-".to_string())
                )));
                probe_col = probe_col.push(text(format!(
                    "CPU: {} ({} physical / {} logical cores)",
                    snap.cpu_model, snap.physical_cores, snap.logical_cores
                )));
                probe_col = probe_col.push(text(format!("RAM: {} MiB", snap.ram_mb)));
                probe_col =
                    probe_col.push(text(format!("OS: {} {}", snap.os_name, snap.os_version)));
                probe_col =
                    probe_col.push(text(format!("probe source: {}", snap.probe_source)).size(12));
                probe_col = probe_col.push(
                    text("Sent once with the pairing code (Link). Never collected: hostname, username, serials, MACs, IPs.")
                        .size(12),
                );
            }
            None => {
                if let Some(e) = &self.hw_probe_error {
                    probe_col = probe_col.push(text(format!("probe failed: {e}")));
                } else {
                    probe_col = probe_col.push(text("Not probed yet."));
                }
            }
        }
        probe_col = probe_col.push(button("Re-run hardware probe").on_press(Message::RunHwProbe));
        col = col.push(card(probe_col));

        col = col.push(hrule());
        let advanced_label = if self.advanced_open {
            "Advanced [-]"
        } else {
            "Advanced [+]"
        };
        col = col.push(button(text(advanced_label)).on_press(Message::ToggleAdvanced));
        if self.advanced_open {
            col = col.push(
                row![
                    text("Device label:"),
                    text_input("activity-workbench", &self.settings.device_label)
                        .on_input(Message::DeviceLabelChanged)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .width(Length::Fill),
            );
            col = col.push(
                row![
                    text("Custom kit path override:"),
                    text_input("", &self.kit_path_override_text)
                        .on_input(Message::KitPathOverrideChanged)
                        .width(Length::Fill),
                    button("Browse...").on_press(Message::BrowseKitPath),
                ]
                .spacing(8)
                .width(Length::Fill),
            );
        }
        col = col.push(hrule());
        col = col.push(card(
            column![
                text("License & legal notices").size(16),
                text(
                    "Copyright (C) 2026 actiVIty Workbench contributors. \
                     actiVIty Workbench is free software licensed under the GNU General Public \
                     License v3.0 or later (GPL-3.0-or-later). It is distributed WITHOUT ANY \
                     WARRANTY. You may redistribute and modify it under the GPL-3.0-or-later \
                     terms. Embedded fonts (Urbanist, Questrial, Numans) remain under SIL OFL \
                     1.1; bundled Intel PresentMon is MIT. Opt-in external downloads (VIrage \
                     GPL-3.0-or-later / NativeDB CC BY 4.0, SDL3 Zlib, Microsoft DirectX 12 \
                     Agility SDK under Microsoft license terms) are fetched directly by the \
                     user and are not bundled."
                )
                .size(12),
                row![
                    button(text("View LICENSE"))
                        .on_press(Message::OpenExternalLink("LICENSE".to_string())),
                    button(text("View third-party notices"))
                        .on_press(Message::OpenExternalLink("THIRD_PARTY_NOTICES.md".to_string())),
                ]
                .spacing(8),
            ]
            .spacing(6)
            .width(Length::Fill),
        ));
        col = col.push(text(format!("settings file: {}", self.settings_path.display())).size(12));
        col = col.push(text(format!("log file: {}", self.log_path.display())).size(12));
        scrollable(col.width(Length::Fill).padding([4, 14]))
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    fn transparency_view(&self) -> Element<'_, Message> {
        let collected: Vec<String> = vec![
            "Hardware probe at pairing (once, with Link): GPU model, vendor and device IDs, VRAM, driver version, CPU model and core counts, system RAM, OS name and version."
                .to_string(),
            "Hardware class info in drafts: GPU model/vendor, CPU model, system RAM, VRAM, OS name/build (pc_info, private fields removed).".to_string(),
            "FPS, frametime and pacing metrics per pass (avg/min/max FPS, 1% and 0.1% lows, frame counts, durations).".to_string(),
            "With verified tool downloads enabled, Workbench fetches missing VIrage and Mothercore packages from GitHub and NuGet. The optional Share with bot button sends only camera statistics and claim, build, console and track identifiers.".to_string(),
            "Gate receipts G1-G4 and Item 5 with the overall verdict, and consoleValuesHeld fair-check status.".to_string(),
            "Crash flags (crashed/cancelled, failure kind), a crash_summary of error codes and module names, and scrubbed crash log lines such as DXGI_ERROR_DEVICE_REMOVED / 0x887A0005.".to_string(),
            "On-device scrubbing replaces only private substrings: [folder] for home/user paths, [user] for usernames/host values, [redacted] for emails, tokens, serials, MAC and IP addresses.".to_string(),
        ];
        let never_sent: Vec<String> = vec![
            "Windows usernames and user-domain values.".to_string(),
            "PC/host names and home folder paths.".to_string(),
            "Serial numbers, MAC addresses, and IP addresses.".to_string(),
            "Unscrubbed logs (anything that has not passed through the scrubber).".to_string(),
            "Memory dumps (.dmp/.mdmp) and trace captures (.etl/.evtx) - always stripped."
                .to_string(),
        ];
        let mut collected_col =
            column![text("Collected and sent in a scrubbed draft").size(16)].spacing(6);
        for line in &collected {
            collected_col = collected_col.push(text(format!("- {line}")));
        }
        let mut never_col = column![text("What never leaves this machine").size(16)].spacing(6);
        for line in &never_sent {
            never_col = never_col.push(text(format!("- {line}")));
        }
        let card_col = column![
            text("Transparency Screen").size(24),
            row![
                collected_col.width(Length::Fill),
                never_col.width(Length::Fill)
            ]
            .spacing(16),
            hrule(),
            text(
                "The server re-scans every upload. PII hits quarantine the upload (422, nothing \
                 publishes). Late drafts (202) count only with a Lead override in Discord. \
                 Expired unsent drafts become dead_expired.",
            ),
            text("Open the sources yourself:").size(14),
            row![
                source_link_button("docs/TELEMETRY-SCHEMA.md", "docs/TELEMETRY-SCHEMA.md"),
                source_link_button(
                    "crates/activity-core/src/scrub.rs",
                    "crates/activity-core/src/scrub.rs"
                ),
                source_link_button(
                    "crates/activity-core/src/archive7z.rs",
                    "crates/activity-core/src/archive7z.rs",
                ),
            ]
            .spacing(8),
        ]
        .spacing(10)
        .width(Length::Fill);
        let controls = row![
            checkbox(self.transparency_modal.check)
                .label("I have read this screen and accept it")
                .on_toggle(Message::TransparencyCheckChanged),
            space().width(Length::Fill),
            row![
                button(if self.transparency_modal.link_after_accept {
                    "Accept and link"
                } else if self.transparency_modal.download_tools_after_accept {
                    "Accept and enable downloads"
                } else {
                    "Accept"
                })
                .on_press_maybe(if self.transparency_modal.check {
                    Some(Message::AcceptTransparency(true))
                } else {
                    None
                })
                .style(|theme: &Theme, status| iced::widget::button::primary(theme, status)),
                button("Cancel").on_press(Message::CloseTransparencyModal),
            ]
            .spacing(8),
        ]
        .align_y(iced::Alignment::Center)
        .spacing(12);
        let card_el = container(
            column![
                scrollable(card_col.padding([12, 18])).height(Length::Fill),
                hrule(),
                controls.padding([10, 16]),
            ]
            .spacing(8)
            .width(Length::Fixed(970.0))
            .height(Length::Fixed(610.0)),
        )
        .style(|_| container::Style {
            background: Some(iced::Background::Color(appearance::SURFACE)),
            border: iced::Border::default()
                .rounded(16)
                .width(1)
                .color(appearance::EDGE),
            ..Default::default()
        })
        .padding(4);
        container(card_el)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(|_| container::Style {
                background: Some(iced::Background::Color(Color::from_rgba8(0, 0, 0, 0.55))),
                ..Default::default()
            })
            .into()
    }
}

fn text_input<'a>(placeholder: &str, value: &str) -> iced::widget::TextInput<'a, Message> {
    iced::widget::text_input(placeholder, value)
        .padding([8, 10])
        .style(|theme, status| {
            let mut style = iced::widget::text_input::default(theme, status);
            style.placeholder = appearance::MUTED;
            style.value = appearance::TEXT;
            style.border = style.border.rounded(10);
            style
        })
}

fn button<'a>(content: impl Into<Element<'a, Message>>) -> iced::widget::Button<'a, Message> {
    iced::widget::button(content)
        .padding([7, 13])
        .style(appearance::secondary)
}

fn source_link_button(label: &'static str, rel: &'static str) -> Element<'static, Message> {
    button(text(label).size(13))
        .on_press(Message::OpenExternalLink(rel.to_string()))
        .style(|theme: &Theme, status| iced::widget::button::text(theme, status))
        .into()
}

fn badge(label: &str, bg: Color) -> Element<'static, Message> {
    container(text(label.to_string()).color(Color::WHITE).size(12))
        .padding(4)
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(bg)),
            ..Default::default()
        })
        .into()
}

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content.into())
        .width(Length::Fill)
        .padding(10)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(appearance::SURFACE)),
            border: iced::Border::default()
                .rounded(16)
                .width(1)
                .color(appearance::EDGE),
            ..Default::default()
        })
        .into()
}

fn hrule() -> Element<'static, Message> {
    container(space().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(appearance::EDGE)),
            ..Default::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::build_fetch::build_dir_for;

    fn listing(overall: Option<&str>) -> GateRunListing {
        GateRunListing {
            dir: PathBuf::from("logs/fairbench_x"),
            name: "fairbench_x".to_string(),
            overall: overall.map(|s| s.to_string()),
            run_status: Some("COMPLETED".to_string()),
            modified_unix: 1,
        }
    }

    #[test]
    fn console_values_held_line_formats_all_states() {
        assert_eq!(
            console_values_held_line(Some(true)),
            "consoleValuesHeld: true"
        );
        assert_eq!(
            console_values_held_line(Some(false)),
            "consoleValuesHeld: false"
        );
        assert_eq!(console_values_held_line(None), "consoleValuesHeld: unknown");
    }

    fn release_info(tag: &str) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: tag.to_string(),
            name: None,
            html_url: format!("https://github.com/DatUub/activity-workbench/releases/tag/{tag}"),
            published_at: None,
            prerelease: false,
            draft: false,
            windows_zip_url: Some(format!(
                "https://github.com/DatUub/activity-workbench/releases/download/{tag}/activity-workbench-{tag}-windows-x64.zip"
            )),
            windows_zip_name: Some(format!("activity-workbench-{tag}-windows-x64.zip")),
            windows_zip_sha256: Some("a".repeat(64)),
            sha256sums_url: Some(format!(
                "https://github.com/DatUub/activity-workbench/releases/download/{tag}/SHA256SUMS.txt"
            )),
        }
    }

    #[test]
    fn update_text_helpers_normalize_v_prefix() {
        assert_eq!(update_banner_text("v0.6.1"), "Update available: v0.6.1");
        assert_eq!(update_banner_text("0.6.1"), "Update available: v0.6.1");
        assert_eq!(update_banner_text("V0.7.0"), "Update available: v0.7.0");
        assert_eq!(
            update_available_toast(
                "0.6.1",
                "0.6.0",
                "https://github.com/DatUub/activity-workbench/releases/tag/v0.6.1",
            ),
            "Update available: v0.6.1 (you have v0.6.0) — \
             https://github.com/DatUub/activity-workbench/releases/tag/v0.6.1"
        );
        assert_eq!(
            up_to_date_toast("0.6.0"),
            "activity-workbench v0.6.0 is up to date"
        );
        assert_eq!(
            up_to_date_toast("v0.6.0"),
            "activity-workbench v0.6.0 is up to date"
        );
        assert!(APP_VERSION.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    }

    #[test]
    fn update_checked_newer_stores_banner_and_toasts() {
        let dir = temp_log_test_dir("update-newer");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        // v9.9.9 is newer than the current package.
        let _ = state.update(Message::UpdateChecked(Ok(release_info("v9.9.9"))));
        assert!(!state.active_ops.contains("update-check"));
        let info = state.update_info.expect("banner info stored");
        assert_eq!(info.tag_name, "v9.9.9");
        assert_eq!(
            info.html_url,
            "https://github.com/DatUub/activity-workbench/releases/tag/v9.9.9"
        );
        assert_eq!(
            update_banner_text(&info.tag_name),
            "Update available: v9.9.9"
        );
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Info);
        assert_eq!(
            toast,
            format!(
                "Update available: v9.9.9 (you have v{APP_VERSION}) — \
             https://github.com/DatUub/activity-workbench/releases/tag/v9.9.9"
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_checked_up_to_date_clears_banner_and_toasts() {
        let dir = temp_log_test_dir("update-uptodate");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.update_info = Some(UpdateInfo {
            tag_name: "v9.9.9".to_string(),
            html_url: "https://example.invalid/v9.9.9".to_string(),
            windows_zip_url: None,
            windows_zip_name: None,
            windows_zip_sha256: None,
            sha256sums_url: None,
        });
        let current_tag = format!("v{APP_VERSION}");
        let _ = state.update(Message::UpdateChecked(Ok(release_info(&current_tag))));
        assert!(state.update_info.is_none());
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Info);
        assert_eq!(
            toast,
            format!("activity-workbench v{APP_VERSION} is up to date")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_checked_error_toasts_warning_and_keeps_banner() {
        let dir = temp_log_test_dir("update-error");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.update_info = Some(UpdateInfo {
            tag_name: "v9.9.9".to_string(),
            html_url: "https://example.invalid/v9.9.9".to_string(),
            windows_zip_url: None,
            windows_zip_name: None,
            windows_zip_sha256: None,
            sha256sums_url: None,
        });
        let _ = state.update(Message::UpdateChecked(Err(
            "update check failed: GitHub rate limit (HTTP 403)".to_string(),
        )));
        assert!(state.update_info.is_some());
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Warning);
        assert_eq!(toast, "update check failed: GitHub rate limit (HTTP 403)");
        // Bare errors get the same prefix.
        let _ = state.update(Message::UpdateChecked(Err("boom".to_string())));
        let (_, toast) = state.toast.clone().expect("toast");
        assert_eq!(toast, "update check failed: boom");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_updates_without_optins_starts_no_task() {
        let dir = temp_log_test_dir("update-gated");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.check_github_updates = false;
        state.settings.connect_activity = false;
        state.settings.transparency_accepted = false;
        let _ = state.update(Message::CheckUpdates);
        assert!(!state.active_ops.contains("update-check"));
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Warning);
        assert!(
            toast.contains("Check GitHub for updates is OFF"),
            "toast={toast}"
        );

        // Toggle ON but Connect & downloads OFF: public_network_allowed toasts, no task.
        state.settings.check_github_updates = true;
        state.settings.download_tools = false;
        let _ = state.update(Message::CheckUpdates);
        assert!(!state.active_ops.contains("update-check"));
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Warning);
        assert!(toast.contains("update check skipped"), "toast={toast}");
        assert!(
            toast.contains("enable verified tool downloads"),
            "toast={toast}"
        );

        // Standalone mode (verified tool downloads + transparency, Connect OFF) allows update check.
        state.settings.download_tools = true;
        state.settings.transparency_accepted = true;
        let _ = state.update(Message::CheckUpdates);
        assert!(state.active_ops.contains("update-check"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_update_gates_and_error_handling() {
        let dir = temp_log_test_dir("install-update-gates");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.update_info = Some(UpdateInfo::from(&release_info("v9.9.9")));

        // Refused without downloads/Connect opt-in.
        state.settings.connect_activity = false;
        state.settings.download_tools = false;
        state.settings.transparency_accepted = false;
        let _ = state.update(Message::InstallUpdate);
        assert!(!state.active_ops.contains("install-update"));
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Warning);
        assert!(
            toast.contains("enable verified tool downloads"),
            "toast={toast}"
        );

        // Refused while a benchmark run is active.
        state.settings.download_tools = true;
        state.settings.transparency_accepted = true;
        state.active_run = Some(ActiveRunState {
            code: "AV-1".into(),
            expires_at: None,
            auto_send: false,
            screenshots: false,
            exe: "build.exe".into(),
            profile: "series-s".into(),
            started_at: "0".into(),
            pid: None,
        });
        let _ = state.update(Message::InstallUpdate);
        assert!(!state.active_ops.contains("install-update"));
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Warning);
        assert!(
            toast.contains("Wait for the active benchmark run to finish"),
            "toast={toast}"
        );

        // Error clears active op and records warning toast/status.
        state.active_run = None;
        state.active_ops.insert("install-update".to_string());
        let _ = state.update(Message::UpdateStaged(Err("checksum mismatch".to_string())));
        assert!(!state.active_ops.contains("install-update"));
        assert_eq!(state.update_status_text, "update failed: checksum mismatch");
        let (kind, toast) = state.toast.clone().expect("toast");
        assert_eq!(kind, ToastKind::Warning);
        assert_eq!(toast, "update failed: checksum mismatch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_release_url_empty_is_error_not_panic() {
        assert!(open_release_url("").is_err());
        assert!(open_release_url("   ").is_err());
    }

    #[test]
    fn gate_parity_line_covers_receipt_fair_and_absent() {
        let parity = ("PASS".to_string(), "all counters held".to_string());
        assert_eq!(
            gate_parity_line(Some(&parity), None),
            "parity: PASS - all counters held"
        );
        let bare = ("HOLD".to_string(), String::new());
        assert_eq!(gate_parity_line(Some(&bare), Some("PASS")), "parity: HOLD");
        assert_eq!(
            gate_parity_line(None, Some("PASS")),
            "parity: PASS (from fair.json; receipt parity not recorded)"
        );
        assert_eq!(
            gate_parity_line(None, None),
            "parity: not recorded (legacy receipt)"
        );
    }

    #[test]
    fn gate_run_overall_label_and_status_colors() {
        assert_eq!(gate_run_overall_label(&listing(Some("PASS"))), "PASS");
        assert_eq!(gate_run_overall_label(&listing(None)), "-");
        assert_ne!(gate_status_color("PASS"), gate_status_color("FAIL"));
        assert_ne!(gate_status_color("MANUAL"), gate_status_color("HOLD"));
        assert_eq!(gate_status_color("REJECT"), gate_status_color("FAIL"));
        assert_eq!(gate_status_color("-"), gate_status_color("other"));
    }

    fn spec(code: &str, console: &str) -> RunSpec {
        RunSpec {
            claim_id: 1,
            build_id: 2,
            owner: "owner".to_string(),
            repo: "repo".to_string(),
            repo_url: String::new(),
            console: console.to_string(),
            run_code: code.to_string(),
            snapshot_tag: "v1".to_string(),
            snapshot_commit: "abc".to_string(),
            expires_at: 4102444800,
        }
    }

    #[test]
    fn parse_fairbench_zip_line_extracts_path_with_spaces() {
        assert_eq!(
            parse_fairbench_zip_line(r"FAIRBENCH_ZIP=C:\Users\A\One Drive\fairbench_run.zip")
                .as_deref(),
            Some(r"C:\Users\A\One Drive\fairbench_run.zip")
        );
        assert_eq!(
            parse_fairbench_zip_line(r#"12:00:01 FAIRBENCH_ZIP="C:\runs\a.zip""#).as_deref(),
            Some(r"C:\runs\a.zip")
        );
        assert_eq!(parse_fairbench_zip_line("no marker here"), None);
        assert_eq!(parse_fairbench_zip_line("FAIRBENCH_ZIP=  "), None);
        assert_eq!(
            parse_fairbench_zip_line("FAIRBENCH_SCRUB_FAILED=run1"),
            None
        );
    }

    #[test]
    fn scan_fairbench_zip_takes_last_marker() {
        let lines = vec![
            "noise".to_string(),
            r"FAIRBENCH_ZIP=C:\runs\first.zip".to_string(),
            r"FAIRBENCH_ZIP=C:\runs\final.zip".to_string(),
        ];
        assert_eq!(
            scan_fairbench_zip(lines.iter().map(|s| s.as_str())).as_deref(),
            Some(r"C:\runs\final.zip")
        );
        // Joined tail text is scanned segment-wise too.
        let tail = r"FairBench finished (exit Some(0)): a | FAIRBENCH_ZIP=C:\runs\tail.zip | done";
        assert_eq!(
            scan_fairbench_zip(tail.split(" | ")).as_deref(),
            Some(r"C:\runs\tail.zip")
        );
    }

    #[test]
    fn parse_fairbench_line_extracts_telemetry_samples() {
        assert_eq!(
            parse_fairbench_line("  Telemetry fps=144 vram=8123 MB"),
            Some(FairBenchLineEvent::Telemetry(LiveTelemetrySample {
                fps: Some(144.0),
                vram_mb: Some(8123.0),
                draws: None,
                in_world_secs: None,
            }))
        );
        // vram is absent until the collector reports it.
        assert_eq!(
            parse_fairbench_line("  Telemetry fps=60"),
            Some(FairBenchLineEvent::Telemetry(LiveTelemetrySample {
                fps: Some(60.0),
                vram_mb: None,
                draws: None,
                in_world_secs: None,
            }))
        );
        // Fractional fps and a timestamp prefix are accepted.
        match parse_fairbench_line("12:00:01 Telemetry fps=59.94 vram=8123.5 MB") {
            Some(FairBenchLineEvent::Telemetry(s)) => {
                assert_eq!(s.fps, Some(59.94));
                assert_eq!(s.vram_mb, Some(8123.5));
            }
            other => panic!("expected telemetry, got {other:?}"),
        }
        // The world-entry line carries draws and elapsed seconds.
        assert_eq!(
            parse_fairbench_line("  In world after 12.5s (draws=4521, fps=60)"),
            Some(FairBenchLineEvent::Telemetry(LiveTelemetrySample {
                fps: Some(60.0),
                vram_mb: None,
                draws: Some(4521),
                in_world_secs: Some(12.5),
            }))
        );
    }

    #[test]
    fn parse_fairbench_line_extracts_terminal_markers() {
        assert_eq!(
            parse_fairbench_line("FAIRBENCH_SCRUB_FAILED=run-2026-001"),
            Some(FairBenchLineEvent::ScrubFailed("run-2026-001".to_string()))
        );
        // Prefixed / joined-tail scrub markers stop at the run id token.
        assert_eq!(
            parse_fairbench_line("12:00:01 FAIRBENCH_SCRUB_FAILED=run1 | tail"),
            Some(FairBenchLineEvent::ScrubFailed("run1".to_string()))
        );
        // Cancelled directories may contain spaces and stay whole.
        assert_eq!(
            parse_fairbench_line(r"FAIRBENCH_CANCELLED=C:\Users\A\failed runs\run1"),
            Some(FairBenchLineEvent::Cancelled(
                r"C:\Users\A\failed runs\run1".to_string()
            ))
        );
        assert_eq!(
            parse_fairbench_line(r#"FAIRBENCH_CANCELLED="C:\runs\a""#),
            Some(FairBenchLineEvent::Cancelled(r"C:\runs\a".to_string()))
        );
        assert_eq!(parse_fairbench_line("FAIRBENCH_SCRUB_FAILED="), None);
        assert_eq!(parse_fairbench_line("FAIRBENCH_CANCELLED=  "), None);
    }

    #[test]
    fn parse_fairbench_line_ignores_non_telemetry_lines() {
        assert_eq!(parse_fairbench_line("no marker here"), None);
        assert_eq!(parse_fairbench_line(r"FAIRBENCH_ZIP=C:\runs\a.zip"), None);
        // Non-numeric fps and non-boundary `xfps=` do not count.
        assert_eq!(parse_fairbench_line("Telemetry fps=abc"), None);
        assert_eq!(parse_fairbench_line("xfps=60"), None);
        // draws without fps/vram is not a telemetry event on its own.
        assert_eq!(parse_fairbench_line("draws=4521"), None);
    }

    #[test]
    fn live_telemetry_merge_keeps_last_values_and_formats() {
        let mut sample = LiveTelemetrySample::default();
        assert!(!sample.has_any());
        assert_eq!(live_telemetry_line(&sample), "");
        sample.merge(LiveTelemetrySample {
            fps: Some(144.0),
            vram_mb: Some(8123.0),
            draws: None,
            in_world_secs: None,
        });
        assert_eq!(live_telemetry_line(&sample), "fps=144 vram=8123 MB");
        // A partial in-world sample overwrites fps and adds draws but
        // keeps the last vram.
        sample.merge(LiveTelemetrySample {
            fps: Some(60.0),
            vram_mb: None,
            draws: Some(4521),
            in_world_secs: Some(12.5),
        });
        assert_eq!(sample.in_world_secs, Some(12.5));
        assert_eq!(
            live_telemetry_line(&sample),
            "fps=60 vram=8123 MB draws=4521"
        );
        // Fractional values drop trailing zeros.
        let fractional = LiveTelemetrySample {
            fps: Some(59.9),
            vram_mb: None,
            draws: None,
            in_world_secs: None,
        };
        assert_eq!(live_telemetry_line(&fractional), "fps=59.9");
    }

    #[test]
    fn fairbench_run_tail_applies_events_last_marker_wins() {
        let mut tail = FairBenchRunTail::default();
        tail.apply(FairBenchLineEvent::Telemetry(LiveTelemetrySample {
            fps: Some(144.0),
            vram_mb: Some(8123.0),
            draws: None,
            in_world_secs: None,
        }));
        tail.apply(FairBenchLineEvent::ScrubFailed("run1".to_string()));
        tail.apply(FairBenchLineEvent::ScrubFailed("run2".to_string()));
        tail.apply(FairBenchLineEvent::Cancelled(
            r"C:\runs\cancelled".to_string(),
        ));
        assert_eq!(tail.telemetry.fps, Some(144.0));
        assert_eq!(tail.telemetry.vram_mb, Some(8123.0));
        assert_eq!(tail.scrub_failed.as_deref(), Some("run2"));
        assert_eq!(tail.cancelled.as_deref(), Some(r"C:\runs\cancelled"));
    }

    #[test]
    fn console_from_profile_maps_series_profiles() {
        assert_eq!(
            console_from_fairbench_profile("series-s").as_deref(),
            Some("S")
        );
        assert_eq!(
            console_from_fairbench_profile("series-x").as_deref(),
            Some("X")
        );
        assert_eq!(
            console_from_fairbench_profile("Series-X").as_deref(),
            Some("X")
        );
        assert_eq!(console_from_fairbench_profile("both"), None);
    }

    #[test]
    fn forced_console_single_console_claim_forces_s_and_x() {
        let assignments = vec![spec("AV-SSSS", "S"), spec("AV-XXXX", "X")];
        assert_eq!(
            forced_console_for_run_code(&assignments, "AV-SSSS").as_deref(),
            Some("S")
        );
        assert_eq!(
            forced_console_for_run_code(&assignments, "AV-XXXX").as_deref(),
            Some("X")
        );
        assert_eq!(
            claim_runner_console(&assignments, "AV-XXXX"),
            ClaimRunnerConsole::Forced("X".to_string())
        );
        // Pasting a run code (trimmed, case-insensitive) also matches.
        assert_eq!(
            forced_console_for_run_code(&assignments, "  av-xxxx ").as_deref(),
            Some("X")
        );
        assert_eq!(
            forced_console_badge_label("S"),
            "S — Series S 1080p (series-s) (from claim)"
        );
        assert_eq!(
            forced_console_badge_label("X"),
            "X — Series X 4K (series-x) (from claim)"
        );
    }

    #[test]
    fn forced_console_both_claim_leaves_free_choice() {
        // Literal BOTH spec (unexpanded).
        let literal = vec![spec("AV-BOTH1", "BOTH")];
        assert_eq!(forced_console_for_run_code(&literal, "AV-BOTH1"), None);
        assert_eq!(
            claim_runner_console(&literal, "AV-BOTH1"),
            ClaimRunnerConsole::Both
        );
        // Expanded BOTH: separate S and X specs sharing one run code.
        let expanded = vec![spec("AV-BOTH1", "S"), spec("AV-BOTH1", "X")];
        assert_eq!(forced_console_for_run_code(&expanded, "av-both1"), None);
        assert_eq!(
            claim_runner_console(&expanded, "AV-BOTH1"),
            ClaimRunnerConsole::Both
        );
    }

    #[test]
    fn forced_console_no_match_or_empty_code_leaves_free_choice() {
        let assignments = vec![spec("AV-XXXX", "X")];
        assert_eq!(
            forced_console_for_run_code(&assignments, "AV-UNKNOWN"),
            None
        );
        assert_eq!(
            claim_runner_console(&assignments, "AV-UNKNOWN"),
            ClaimRunnerConsole::NoClaim
        );
        assert_eq!(forced_console_for_run_code(&assignments, ""), None);
        assert_eq!(forced_console_for_run_code(&assignments, "   "), None);
        assert_eq!(forced_console_for_run_code(&[], "AV-XXXX"), None);
        assert_eq!(
            claim_runner_console(&[], "AV-XXXX"),
            ClaimRunnerConsole::NoClaim
        );
    }

    #[test]
    fn consoles_after_using_assignment_syncs_single_and_leaves_both() {
        // Single-console spec syncs runner + draft to the claim console.
        assert_eq!(
            consoles_after_using_assignment(&spec("AV-XXXX", "X"), "S", "S"),
            ("X".to_string(), "X".to_string())
        );
        assert_eq!(
            consoles_after_using_assignment(&spec("AV-SSSS", " s "), "X", "X"),
            ("S".to_string(), "S".to_string())
        );
        // BOTH spec leaves the current picks (normalized) usable.
        assert_eq!(
            consoles_after_using_assignment(&spec("AV-BOTH1", "BOTH"), "X", "X"),
            ("X".to_string(), "X".to_string())
        );
        assert_eq!(
            consoles_after_using_assignment(&spec("AV-BOTH1", "both"), "bogus", ""),
            ("S".to_string(), "S".to_string())
        );
    }

    #[test]
    fn sync_consoles_for_pasted_run_code_only_when_single_claim_matches() {
        let assignments = vec![spec("AV-SSSS", "S"), spec("AV-XXXX", "X")];
        // Paste of an X-claim run code auto-switches both fields.
        assert_eq!(
            sync_consoles_for_run_code(&assignments, " av-xxxx ", "S", "S"),
            ("X".to_string(), "X".to_string())
        );
        // Stops matching / cleared: manual picks are left alone.
        assert_eq!(
            sync_consoles_for_run_code(&assignments, "AV-UNKNOWN", "S", "S"),
            ("S".to_string(), "S".to_string())
        );
        assert_eq!(
            sync_consoles_for_run_code(&assignments, "", "X", "S"),
            ("X".to_string(), "S".to_string())
        );
    }

    #[test]
    fn launch_profile_resolution_uses_forced_console_over_dropdown() {
        let single_x = vec![spec("AV-XXXX", "X")];
        assert_eq!(
            resolve_fairbench_launch_profile(&single_x, "AV-XXXX", "S"),
            "series-x"
        );
        let single_s = vec![spec("AV-SSSS", "S")];
        assert_eq!(
            resolve_fairbench_launch_profile(&single_s, "AV-SSSS", "X"),
            "series-s"
        );
        // BOTH-expanded code: the dropdown decides again.
        let both = vec![spec("AV-BOTH1", "S"), spec("AV-BOTH1", "X")];
        assert_eq!(
            resolve_fairbench_launch_profile(&both, "AV-BOTH1", "X"),
            "series-x"
        );
        assert_eq!(
            resolve_fairbench_launch_profile(&both, "AV-BOTH1", "S"),
            "series-s"
        );
        // No claim: dropdown as before.
        assert_eq!(
            resolve_fairbench_launch_profile(&single_x, "AV-MANUAL", "X"),
            "series-x"
        );
        assert_eq!(resolve_fairbench_launch_profile(&[], "", "S"), "series-s");
        assert_eq!(resolve_fairbench_console(&single_x, "AV-XXXX", "S"), "X");
    }

    #[test]
    fn use_assignment_message_syncs_runner_and_draft_consoles() {
        let dir = temp_log_test_dir("useassignment");
        let log_path = dir.join("logs").join("workbench.log");
        let (mut state, _task) = AppState::boot_with_log_path(log_path);
        state.assignments = vec![spec("AV-SSSS", "S"), spec("AV-XXXX", "X")];
        state.fairbench_console = "S".to_string();
        state.console_choice = "S".to_string();

        let _ = state.update(Message::UseAssignment(spec("AV-XXXX", "X")));
        assert_eq!(state.run_code, "AV-XXXX");
        assert_eq!(state.fairbench_console, "X");
        assert_eq!(state.console_choice, "X");
        assert_eq!(state.build_expires_at, Some(4102444800));

        // BOTH spec leaves both fields at their current picks.
        let _ = state.update(Message::UseAssignment(spec("AV-BOTH1", "BOTH")));
        assert_eq!(state.run_code, "AV-BOTH1");
        assert_eq!(state.fairbench_console, "X");
        assert_eq!(state.console_choice, "X");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_code_changed_message_paste_autosyncs_and_clear_leaves_manual() {
        let dir = temp_log_test_dir("pastecode");
        let log_path = dir.join("logs").join("workbench.log");
        let (mut state, _task) = AppState::boot_with_log_path(log_path);
        state.assignments = vec![spec("AV-SSSS", "S"), spec("AV-XXXX", "X")];
        state.fairbench_console = "S".to_string();
        state.console_choice = "S".to_string();

        // Pasted X-claim code (lowercase, padded) auto-switches both.
        let _ = state.update(Message::RunCodeChanged(" av-xxxx ".to_string()));
        assert_eq!(state.fairbench_console, "X");
        assert_eq!(state.console_choice, "X");

        // Code stops matching: fields are not rewritten.
        let _ = state.update(Message::RunCodeChanged("AV-UNKNOWN".to_string()));
        assert_eq!(state.fairbench_console, "X");
        assert_eq!(state.console_choice, "X");

        // Manual pick returns for the no-claim code...
        let _ = state.update(Message::FairbenchConsoleChanged("S".to_string()));
        assert_eq!(state.fairbench_console, "S");
        // ...and clearing the code does not fight it.
        let _ = state.update(Message::RunCodeChanged(String::new()));
        assert_eq!(state.fairbench_console, "S");
        assert_eq!(state.console_choice, "X");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_code_changed_message_both_expanded_code_leaves_free_choice() {
        let dir = temp_log_test_dir("bothcode");
        let log_path = dir.join("logs").join("workbench.log");
        let (mut state, _task) = AppState::boot_with_log_path(log_path);
        // BOTH claim expanded into S+X specs sharing one run code.
        state.assignments = vec![spec("AV-BOTH1", "S"), spec("AV-BOTH1", "X")];
        state.fairbench_console = "X".to_string();
        state.console_choice = "X".to_string();

        let _ = state.update(Message::RunCodeChanged("AV-BOTH1".to_string()));
        // Free choice: the manual X pick is preserved, not forced to S.
        assert_eq!(state.fairbench_console, "X");
        assert_eq!(state.console_choice, "X");
        assert_eq!(state.forced_runner_console(), None);
        assert_eq!(
            state.current_claim_runner_console(),
            ClaimRunnerConsole::Both
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ui_site_build(
        id: &str,
        repo_url: Option<&str>,
        verified: bool,
        tag: Option<&str>,
        commit: Option<&str>,
    ) -> SiteBuild {
        SiteBuild {
            id: id.to_string(),
            name: id.to_string(),
            author: "someone".to_string(),
            repo_url: repo_url.map(|s| s.to_string()),
            repo_host: Some("github.com".to_string()),
            status: "Playable".to_string(),
            verified,
            version_raw: tag.map(|s| s.to_string()),
            tag: tag.map(|s| s.to_string()),
            commit: commit.map(|s| s.to_string()),
            removed: false,
        }
    }

    fn spec_with_repo(code: &str, console: &str, repo_url: &str) -> RunSpec {
        RunSpec {
            repo_url: repo_url.to_string(),
            ..spec(code, console)
        }
    }

    pub(super) fn write_ready_marker_for(
        base: &Path,
        target: &BuildTarget,
        exe_rel: &str,
    ) -> PathBuf {
        let dir = build_dir_for(base, target);
        let exe = dir.join(exe_rel);
        if let Some(parent) = exe.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&exe, "fake-exe").unwrap();
        std::fs::write(
            dir.join("build_ready.json"),
            serde_json::json!({
                "site_id": target.site_id,
                "repo_url": target.repo_url,
                "commit": target.commit,
                "tag": target.version,
                "exe": exe_rel,
                "built_at": "2026-12-20T00:00:00Z",
                "strict_checkout": true,
                "tool": "cargo"
            })
            .to_string(),
        )
        .unwrap();
        exe
    }

    #[test]
    fn buildable_site_builds_filters_unverified_removed_and_repocless() {
        let mut removed = ui_site_build(
            "gone",
            Some("https://github.com/a/gone"),
            true,
            Some("v1"),
            None,
        );
        removed.removed = true;
        let builds = vec![
            ui_site_build(
                "larp-rtx",
                Some("https://github.com/cixxwastaken/larp-rtx"),
                false,
                Some("v0.3.2"),
                None,
            ),
            ui_site_build(
                "mothercore",
                Some("https://github.com/motherforge/mothercore"),
                true,
                Some("v0.3.6"),
                Some("f0e9a92"),
            ),
            ui_site_build(
                "gimzzy",
                Some("https://gofile.io/d/xcniqJn7"),
                false,
                None,
                None,
            ),
            ui_site_build(
                "cnf",
                Some("https://fluxerusercontent.com/attachments/1/2/src.zip"),
                false,
                None,
                None,
            ),
            ui_site_build(
                "mythical",
                Some("https://iris.radicle.network/z2tadPKSM3uTodtWFW6Fxwco7aksS"),
                false,
                None,
                None,
            ),
            removed,
            ui_site_build("whiplash", None, true, None, None),
        ];
        let kept = buildable_site_builds(&builds);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].id, "mothercore");
        assert_eq!(site_build_label(&kept[0]), "#mothercore (v0.3.6)");
        assert_eq!(kept[1].id, "larp-rtx");
        assert_eq!(site_build_label(&kept[1]), "#larp-rtx (v0.3.2) [unverified]");
        assert_eq!(
            truncate_status_line("error: first\nsecond line", 120),
            "error: first"
        );
        assert!(truncate_status_line("error: a very long failure message here", 10).ends_with('…'));
    }

    #[test]
    fn site_builds_loaded_defaults_selection_to_first_buildable() {
        let dir = temp_log_test_dir("sitebuildsloaded");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        let _ = state.update(Message::SiteBuildsLoaded(Ok(vec![
            ui_site_build(
                "larp-rtx",
                Some("https://github.com/cixxwastaken/larp-rtx"),
                false,
                Some("v0.3.2"),
                None,
            ),
            ui_site_build(
                "vodka",
                Some("https://github.com/skuza-oss/vodka"),
                true,
                Some("v0.7.7"),
                Some("6a4f304"),
            ),
        ])));
        assert_eq!(state.site_builds.len(), 2);
        assert_eq!(
            state.selected_site_build_label.as_deref(),
            Some("#vodka (v0.7.7)")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn use_assignment_with_repo_url_starts_build_and_selects_site_match() {
        let dir = temp_log_test_dir("useassignmentbuilds");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.connect_activity = true;
        state.settings.transparency_accepted = true;
        state.builds_base_dir = dir.join("portable");
        state.site_builds = vec![ui_site_build(
            "mothercore",
            Some("https://github.com/motherforge/mothercore"),
            true,
            Some("v0.3.6"),
            Some("f0e9a92"),
        )];
        let claimed = spec_with_repo("AV-XXXX", "X", "https://github.com/motherforge/mothercore/");
        let _ = state.update(Message::UseAssignment(claimed));
        assert!(state.active_ops.contains("fetch-build"));
        assert_eq!(state.build_status, "building from claim AV-XXXX…");
        assert_eq!(
            state.selected_site_build_label.as_deref(),
            Some("#mothercore (v0.3.6)")
        );
        assert!(state.fairbench_exe.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn use_assignment_reuses_ready_marker_without_starting_build() {
        let dir = temp_log_test_dir("useassignmentreuse");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.connect_activity = true;
        state.settings.transparency_accepted = true;
        state.builds_base_dir = dir.join("portable");
        let claimed = spec_with_repo("AV-XXXX", "X", "https://github.com/owner/repo");
        let target = build_target_for_spec(&claimed, &[]).unwrap();
        let exe = write_ready_marker_for(
            &state.builds_base_dir,
            &target,
            "target/release/mothercore.exe",
        );
        let _ = state.update(Message::UseAssignment(claimed));
        assert!(!state.active_ops.contains("fetch-build"));
        assert_eq!(state.fairbench_exe, exe.display().to_string());
        assert!(
            state.build_status.starts_with("ready: "),
            "status={}",
            state.build_status
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn use_assignment_while_build_running_does_not_double_start() {
        let dir = temp_log_test_dir("useassignmentdouble");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.connect_activity = true;
        state.settings.transparency_accepted = true;
        state.builds_base_dir = dir.join("portable");
        let first = spec_with_repo("AV-FIRST", "S", "https://github.com/owner/repo");
        let _ = state.update(Message::UseAssignment(first));
        assert_eq!(state.build_status, "building from claim AV-FIRST…");
        let second = spec_with_repo("AV-SECOND", "X", "https://github.com/owner/other");
        let _ = state.update(Message::UseAssignment(second));
        // Selection stays attached to the in-flight build.
        assert_eq!(state.run_code, "AV-FIRST");
        assert_eq!(state.build_status, "building from claim AV-FIRST…");
        assert!(state.active_ops.contains("fetch-build"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_code_pasted_matching_claim_starts_build() {
        let dir = temp_log_test_dir("pastebuilds");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.connect_activity = true;
        state.settings.transparency_accepted = true;
        state.builds_base_dir = dir.join("portable");
        state.assignments = vec![spec_with_repo(
            "AV-XXXX",
            "X",
            "https://github.com/owner/repo",
        )];
        let _ = state.update(Message::RunCodeChanged("AV-XXXX".to_string()));
        assert!(state.active_ops.contains("fetch-build"));
        assert_eq!(state.build_status, "building from claim AV-XXXX…");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_clone_and_build_without_selection_starts_nothing() {
        let dir = temp_log_test_dir("manualbuildnone");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.connect_activity = true;
        state.settings.transparency_accepted = true;
        state.builds_base_dir = dir.join("portable");
        let _ = state.update(Message::CloneAndBuildClicked);
        assert!(!state.active_ops.contains("fetch-build"));
        assert_eq!(state.build_status, "idle");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_clone_and_build_reuses_ready_marker() {
        let dir = temp_log_test_dir("manualbuildreuse");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.settings.connect_activity = true;
        state.settings.transparency_accepted = true;
        state.builds_base_dir = dir.join("portable");
        state.site_builds = vec![ui_site_build(
            "mothercore",
            Some("https://github.com/motherforge/mothercore"),
            true,
            Some("v0.3.6"),
            Some("f0e9a92"),
        )];
        state.selected_site_build_label = Some("#mothercore (v0.3.6)".to_string());
        let target = BuildTarget::from_site_build(&state.site_builds[0]).unwrap();
        let exe = write_ready_marker_for(
            &state.builds_base_dir,
            &target,
            "target/release/mothercore.exe",
        );
        let _ = state.update(Message::CloneAndBuildClicked);
        assert!(state.active_ops.contains("fetch-build"));
        assert_eq!(state.build_status, "fetching latest release…");

        // Pinned claims still reuse build_ready.json synchronously without spawning fetch-build.
        state.active_ops.remove("fetch-build");
        let spec = RunSpec {
            claim_id: 100,
            build_id: 1,
            owner: "motherforge".into(),
            repo: "mothercore".into(),
            repo_url: "https://github.com/motherforge/mothercore".into(),
            console: "S".into(),
            run_code: "AV-100".into(),
            snapshot_tag: "v0.3.6".into(),
            snapshot_commit: "f0e9a92".into(),
            expires_at: 0,
        };
        let _ = state.maybe_start_build_for_spec(&spec);
        assert!(!state.active_ops.contains("fetch-build"));
        assert_eq!(state.fairbench_exe, exe.display().to_string());
        assert!(state.build_status.starts_with("ready: "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_fetch_finished_fills_exe_and_error_sets_status() {
        let dir = temp_log_test_dir("buildfinished");
        let (mut state, _task) =
            AppState::boot_with_log_path(dir.join("logs").join("workbench.log"));
        state.active_ops.insert("fetch-build".to_string());
        push_shared_line(
            &state.build_log_buffer,
            "build: cargo build --release".to_string(),
        );
        let exe = dir.join("builds").join("mothercore.exe");
        let _ = state.update(Message::BuildFetchFinished(Ok(exe.clone())));
        assert!(!state.active_ops.contains("fetch-build"));
        assert_eq!(state.fairbench_exe, exe.display().to_string());
        assert!(state.build_status.starts_with("ready: "));
        // Streamed lines were drained into the persistent log.
        assert_eq!(
            state.build_last_line.as_deref(),
            Some("build: cargo build --release")
        );
        assert!(state
            .log_lines
            .iter()
            .any(|l| l.contains("build: cargo build --release")));

        let _ = state.update(Message::BuildFetchFinished(Err(
            "command failed: cargo build --release\nerror[E0432]: boom".to_string(),
        )));
        assert!(
            state
                .build_status
                .starts_with("error: command failed: cargo build"),
            "status={}",
            state.build_status
        );
        assert!(!state.build_status.contains('\n'));
        assert!(state
            .log_lines
            .iter()
            .any(|l| l.contains("clone & build failed")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gate_entry_line_inputs_display_manual() {
        let entry = GateEntryView {
            key: "G2".to_string(),
            caption: "G2 RT Geometry".to_string(),
            status: "HOLD".to_string(),
            detail: "rt counters missing".to_string(),
            manual_review_required: None,
            effective_manual_review: true,
            extra: Default::default(),
        };
        assert_eq!(display_status(&entry), "MANUAL");
        assert_eq!(entry.status, "HOLD");
        assert_eq!(
            gate_status_color(&display_status(&entry)),
            gate_status_color("MANUAL")
        );
    }

    #[test]
    fn idle_preflight_settings_default_to_kit_defaults() {
        let s = Settings::default();
        assert!(s.idle_preflight);
        assert_eq!(s.max_background_cpu_pct, 15.0);
        assert_eq!(s.max_background_gpu_pct, 20.0);
        assert_eq!(s.idle_timeout_sec, 120);
    }

    #[test]
    fn idle_preflight_settings_roundtrip_and_partial_json_defaults() {
        let mut s = Settings::default();
        s.idle_preflight = false;
        s.max_background_cpu_pct = 12.5;
        s.max_background_gpu_pct = 33.0;
        s.idle_timeout_sec = 45;
        let text = serde_json::to_string(&s).unwrap();
        let loaded: Settings = serde_json::from_str(&text).unwrap();
        assert!(!loaded.idle_preflight);
        assert_eq!(loaded.max_background_cpu_pct, 12.5);
        assert_eq!(loaded.max_background_gpu_pct, 33.0);
        assert_eq!(loaded.idle_timeout_sec, 45);

        // Old settings files without the idle keys load the kit defaults.
        let partial: Settings = serde_json::from_str(r#"{"connect_activity":true}"#).unwrap();
        assert!(partial.connect_activity);
        assert!(partial.idle_preflight);
        assert_eq!(partial.max_background_cpu_pct, 15.0);
        assert_eq!(partial.max_background_gpu_pct, 20.0);
        assert_eq!(partial.idle_timeout_sec, 120);
        let empty: Settings = serde_json::from_str("{}").unwrap();
        assert!(empty.idle_preflight);
        assert_eq!(empty.idle_timeout_sec, 120);
    }

    #[test]
    fn fairbench_launch_args_default_settings_add_no_idle_args() {
        let args = fairbench_launch_args(
            Path::new(r"C:\kit\run_fairbench.ps1"),
            r"C:\game\app.exe",
            "series-s",
            &Settings::default(),
        );
        assert_eq!(
            args,
            vec![
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                r"C:\kit\run_fairbench.ps1",
                "-ExePath",
                r"C:\game\app.exe",
                "-Profile",
                "series-s",
            ]
        );
    }

    #[test]
    fn fairbench_launch_args_disabled_passes_no_idle_preflight() {
        let mut s = Settings::default();
        s.idle_preflight = false;
        let args = fairbench_launch_args(
            Path::new(r"C:\kit\run_fairbench.ps1"),
            r"C:\game\app.exe",
            "series-x",
            &s,
        );
        assert!(
            args.iter().any(|a| a == "-NoIdlePreflight"),
            "args={args:?}"
        );
        assert!(!args.iter().any(|a| a == "-IdlePreflight"), "args={args:?}");
        assert!(
            !args.iter().any(|a| a == "-MaxBackgroundCpuPct"),
            "args={args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "-MaxBackgroundGpuPct"),
            "args={args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "-IdleTimeoutSec"),
            "args={args:?}"
        );
    }

    #[test]
    fn fairbench_launch_args_nondefault_thresholds_pass_clamped_values() {
        let mut s = Settings::default();
        s.max_background_cpu_pct = 12.5;
        s.max_background_gpu_pct = 33.0;
        s.idle_timeout_sec = 45;
        let args = fairbench_launch_args(
            Path::new(r"C:\kit\run_fairbench.ps1"),
            r"C:\game\app.exe",
            "series-s",
            &s,
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["-MaxBackgroundCpuPct", "12.5"]),
            "args={args:?}"
        );
        assert!(
            args.windows(2).any(|w| w == ["-MaxBackgroundGpuPct", "33"]),
            "args={args:?}"
        );
        assert!(
            args.windows(2).any(|w| w == ["-IdleTimeoutSec", "45"]),
            "args={args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "-NoIdlePreflight"),
            "args={args:?}"
        );

        // Out-of-range stored values clamp into the kit ValidateRange.
        let mut s2 = Settings::default();
        s2.max_background_cpu_pct = 150.0;
        s2.max_background_gpu_pct = -5.0;
        s2.idle_timeout_sec = 99999;
        let args2 = fairbench_launch_args(
            Path::new(r"C:\kit\run_fairbench.ps1"),
            r"C:\game\app.exe",
            "series-s",
            &s2,
        );
        assert!(
            args2
                .windows(2)
                .any(|w| w == ["-MaxBackgroundCpuPct", "100"]),
            "args={args2:?}"
        );
        assert!(
            args2.windows(2).any(|w| w == ["-MaxBackgroundGpuPct", "0"]),
            "args={args2:?}"
        );
        assert!(
            args2.windows(2).any(|w| w == ["-IdleTimeoutSec", "3600"]),
            "args={args2:?}"
        );
    }

    #[test]
    fn idle_pct_and_timeout_text_parsing_clamps_and_rejects_garbage() {
        assert_eq!(format_idle_pct(15.0), "15");
        assert_eq!(format_idle_pct(12.5), "12.5");
        assert_eq!(parse_idle_pct(" 12.5 "), Some(12.5));
        assert_eq!(parse_idle_pct("150"), Some(100.0));
        assert_eq!(parse_idle_pct("-1"), Some(0.0));
        assert_eq!(parse_idle_pct(""), None);
        assert_eq!(parse_idle_pct("abc"), None);
        assert_eq!(parse_idle_pct("NaN"), None);
        assert_eq!(parse_idle_timeout_sec("120"), Some(120));
        assert_eq!(parse_idle_timeout_sec(" 45 "), Some(45));
        assert_eq!(parse_idle_timeout_sec("99999"), Some(MAX_IDLE_TIMEOUT_SEC));
        assert_eq!(parse_idle_timeout_sec(""), None);
        assert_eq!(parse_idle_timeout_sec("abc"), None);
        assert_eq!(parse_idle_timeout_sec("-5"), None);
    }

    fn temp_log_test_dir(label: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "activity-workbench-log-test-{label}-{}-{nanos}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn workbench_log_dir_resolution_prefers_override_then_portable_base() {
        let base = Path::new("/opt/activity-workbench");
        assert_eq!(
            resolve_workbench_log_dir(Some("/portable/logs"), base),
            PathBuf::from("/portable/logs")
        );
        // Blank overrides are ignored; the log dir is `<base>/logs`,
        // the same portable base `Settings::app_data_dir` resolves.
        assert_eq!(
            resolve_workbench_log_dir(Some("  "), base),
            base.join("logs")
        );
        assert_eq!(resolve_workbench_log_dir(None, base), base.join("logs"));
        assert_eq!(
            workbench_log_path_under(Path::new("/opt/activity-workbench/logs")),
            PathBuf::from("/opt/activity-workbench/logs/workbench.log")
        );
        assert_eq!(
            log_folder_for(Path::new("/opt/activity-workbench/logs/workbench.log")),
            PathBuf::from("/opt/activity-workbench/logs")
        );
        assert_eq!(LOG_MAX_BYTES, 2 * 1024 * 1024);
        assert_eq!(
            rotated_log_path(Path::new("/x/logs/workbench.log")),
            PathBuf::from("/x/logs/workbench.log.1")
        );
    }

    #[test]
    fn append_log_line_creates_parent_dirs_and_appends() {
        let dir = temp_log_test_dir("append");
        let path = dir.join("nested").join("logs").join("workbench.log");
        append_log_line_to_file(&path, "first line").unwrap();
        append_log_line_to_file(&path, "second ünïcode").unwrap();
        append_log_line_to_file(&path, "third\n").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "first line\nsecond ünïcode\nthird\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_log_line_rotates_over_limit_replacing_old_rotated() {
        let dir = temp_log_test_dir("rotate");
        let path = dir.join("logs").join("workbench.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Exactly at the limit does not rotate (rotation is size > limit).
        std::fs::write(&path, "12345").unwrap();
        append_log_line_to_file_with_limit(&path, "at-limit", 5).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "12345at-limit\n");
        assert!(!rotated_log_path(&path).exists());

        // Over the limit: previous `.1` is replaced by the rotated file.
        std::fs::write(&path, "0123456789ABCDEF").unwrap();
        std::fs::write(rotated_log_path(&path), "stale rotated").unwrap();
        append_log_line_to_file_with_limit(&path, "fresh", 5).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fresh\n");
        assert_eq!(
            std::fs::read_to_string(rotated_log_path(&path)).unwrap(),
            "0123456789ABCDEF"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_log_folder_create_failure_is_an_error_not_a_panic() {
        // A regular file where the logs directory must be created
        // fails before any file-manager spawn is attempted.
        let dir = temp_log_test_dir("openfolder");
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, "not a directory").unwrap();
        let result = open_log_folder(&blocker.join("logs"));
        let err = result.expect_err("creating the folder under a file must fail");
        assert!(err.contains("create log folder"), "err={err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_state_log_writes_startup_toast_and_raw_lines_to_temp_log() {
        let dir = temp_log_test_dir("appstate");
        let log_path = dir.join("logs").join("workbench.log");
        let (mut state, _task) = AppState::boot_with_log_path(log_path.clone());
        state.log(ToastKind::Warning, "hello toast");
        state.push_log_line("12:00:00 raw runner stdout".to_string());

        assert!(
            state
                .log_lines
                .iter()
                .any(|l| l.contains("[warn] hello toast")),
            "log_lines={:?}",
            state.log_lines
        );
        assert!(
            state
                .log_lines
                .iter()
                .any(|l| l.contains("raw runner stdout")),
            "log_lines={:?}",
            state.log_lines
        );

        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(text.contains("workbench started, settings="), "log={text}");
        assert!(
            text.contains(&format!("log={}", log_path.display())),
            "log={text}"
        );
        assert!(text.contains("[warn] hello toast"), "log={text}");
        assert!(text.contains("12:00:00 raw runner stdout"), "log={text}");

        // The latest-session file receives the same lines.
        let latest_path = latest_log_path_for(&log_path);
        let latest = std::fs::read_to_string(&latest_path).unwrap();
        assert!(
            latest.contains("workbench started, settings="),
            "latest={latest}"
        );
        assert!(latest.contains("[warn] hello toast"), "latest={latest}");
        assert!(
            latest.contains("12:00:00 raw runner stdout"),
            "latest={latest}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn latest_log_path_and_truncate_start_fresh() {
        assert_eq!(
            latest_log_path_for(Path::new("/opt/activity-workbench/logs/workbench.log")),
            PathBuf::from("/opt/activity-workbench/logs/workbench.latest.log")
        );
        assert_eq!(
            latest_log_path_for(Path::new("workbench.log")),
            PathBuf::from("workbench.latest.log")
        );
        let dir = temp_log_test_dir("latesttruncate");
        let path = dir.join("logs").join("workbench.latest.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "old session\n").unwrap();
        truncate_latest_log_file(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        append_latest_log_line(&path, "new session").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new session\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn latest_log_truncates_on_each_launch_while_history_keeps_all_sessions() {
        let dir = temp_log_test_dir("latestlaunch");
        let log_path = dir.join("logs").join("workbench.log");
        let latest_path = latest_log_path_for(&log_path);
        let (mut first, _task1) = AppState::boot_with_log_path(log_path.clone());
        first.log(ToastKind::Info, "session one");
        let latest1 = std::fs::read_to_string(&latest_path).unwrap();
        assert!(latest1.contains("session one"), "latest={latest1}");

        let (mut second, _task2) = AppState::boot_with_log_path(log_path.clone());
        second.push_log_line("session two raw".to_string());
        let latest2 = std::fs::read_to_string(&latest_path).unwrap();
        assert!(latest2.contains("session two raw"), "latest={latest2}");
        assert!(!latest2.contains("session one"), "latest={latest2}");

        let history = std::fs::read_to_string(&log_path).unwrap();
        assert!(history.contains("session one"), "history={history}");
        assert!(history.contains("session two raw"), "history={history}");
        assert_eq!(history.matches("workbench started").count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_state_log_write_failure_warns_once_in_memory_only() {
        let dir = temp_log_test_dir("warnonce");
        // A regular file where the logs directory must be created makes
        // every append fail without panicking.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, "not a directory").unwrap();
        let log_path = blocker.join("logs").join("workbench.log");
        let (mut state, _task) = AppState::boot_with_log_path(log_path);
        state.log(ToastKind::Error, "after failure");
        state.push_log_line("raw after failure".to_string());
        let warnings = state
            .log_lines
            .iter()
            .filter(|l| l.contains("persistent log write failed"))
            .count();
        assert_eq!(warnings, 1, "log_lines={:?}", state.log_lines);
        assert!(
            state
                .log_lines
                .iter()
                .any(|l| l.contains("[error] after failure")),
            "log_lines={:?}",
            state.log_lines
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn main() -> iced::Result {
    install_panic_hook(workbench_log_path());
    iced::application(AppState::boot, AppState::update, AppState::view)
        .title("actiVIty Workbench")
        .font(appearance::FONTS[0])
        .font(appearance::FONTS[1])
        .font(appearance::FONTS[2])
        .default_font(appearance::UI)
        .theme(appearance::theme)
        .window(iced::window::Settings {
            size: iced::Size::new(1180.0, 790.0),
            min_size: Some(iced::Size::new(1040.0, 690.0)),
            ..Default::default()
        })
        .centered()
        .subscription(AppState::subscription)
        .run()
}
