// SPDX-License-Identifier: GPL-3.0-or-later
//! Core types, traits, and helpers for Module 1 (`scene-runner`).
//!
//! License boundary: invokes external GPL-3.0 `VIrage` (`virage.dll` /
//! `BenchFlightRunner.exe`) strictly across process/env/CLI boundaries.

use activity_core::build_pin::BuildPin;
use activity_core::mod_manifest::ModManifest;
use activity_core::port_manifest::PortSettings;
use crate::launch_verify::BuildPinVerification;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortFamily {
    Victory,
    Vodka,
    Larp,
    LarpNeo,
    Cnf,
    Jaxe,
    Vibox,
    Legend,
    Shadder,
    Mandy,
    Tequila,
    Sixmoon,
    Xel,
    Xcl,
    Vesper,
    Unknown,
}

impl PortFamily {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Victory => "victory",
            Self::Vodka => "vodka",
            Self::Larp => "larp",
            Self::LarpNeo => "larp_neo",
            Self::Cnf => "cnf",
            Self::Jaxe => "jaxe",
            Self::Vibox => "vibox",
            Self::Legend => "legend",
            Self::Shadder => "shadder",
            Self::Mandy => "mandy",
            Self::Tequila => "tequila",
            Self::Sixmoon => "sixmoon",
            Self::Xel => "xel",
            Self::Xcl => "xcl",
            Self::Vesper => "vesper",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsoleProfile {
    SeriesS,
    SeriesX,
}

impl ConsoleProfile {
    pub fn cli_flag_value(&self) -> &'static str {
        match self {
            Self::SeriesS => "series-s",
            Self::SeriesX => "series-x",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    PreMap,
    CacheWarmup,
    MeasuredFlight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    Warning,
    Blocking,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreFlightIssue {
    pub code: String,
    pub severity: IssueSeverity,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case")]
pub enum AttachStrategy {
    LoadDllsEnv {
        vars: Vec<String>,
        fallback_inject: bool,
    },
    EarlyCreateRemoteThread,
    /// Used when a port never calls `on_title_mapped` (`vodka-rdna`) or injects
    /// after title code is already running (`XEL`).
    HooksOnly {
        reason: String,
    },
    ModsDir {
        mods_dir: PathBuf,
    },
    XelChildHostPid {
        stop_file_env: String,
        prepare_wait_secs: u64,
        stop_grace_secs: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunContext {
    pub exe_path: PathBuf,
    pub game_exe: PathBuf,
    pub run_dir: PathBuf,
    pub metrics_dir: PathBuf,
    pub series_dir: PathBuf,
    pub route_path: PathBuf,
    pub console: ConsoleProfile,
    pub phase: RunPhase,
    pub title_args: Vec<String>,
    pub cache_profile_dir: Option<PathBuf>,
    pub mods_dir: Option<PathBuf>,
    pub warmup_runs: Option<u32>,
    pub measured_runs: u32,
    pub allow_diagnostic_mods: bool,
    pub rdna4_host: bool,
    pub has_pr3699_fix: bool,
    pub inherited_env: Vec<(String, String)>,
    /// Optional pinned build. When supplied, launch-plan building
    /// hashes `exe_path` from disk and refuses the plan unless the
    /// expected SHA-256 matches. Absent means no pin check, exactly
    /// as before this field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_pin: Option<BuildPin>,
    /// Caller-supplied mod declarations. Combined with any `mod.json`
    /// files discovered under `mods_dir` during the mod scan. Empty
    /// means no manifest verification beyond on-disk discovery.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mod_manifests: Vec<ModManifest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub family: PortFamily,
    pub exe_path: PathBuf,
    pub cwd: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub attach: AttachStrategy,
    pub phase: RunPhase,
    pub pre_map_timeout_secs: u64,
    pub startup_timeout_secs: u64,
    pub cache_profile_dir: Option<PathBuf>,
    pub enable_present_stall_watch: bool,
    pub preflight_issues: Vec<PreFlightIssue>,
    /// Present only when the run context supplied a `BuildPin` and
    /// verification passed (a failed pin refuses the plan instead).
    /// Skipped when absent so the default plan shape is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_pin_verification: Option<BuildPinVerification>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModScanReport {
    pub truekeys_detected: bool,
    /// The loader itself looks replaced, independent of old logs or settings.
    #[serde(default)]
    pub suspected_truekeys_loader: bool,
    pub truekeys_markers: Vec<String>,
    pub stray_dlls: Vec<String>,
    pub leftover_virage_dll: bool,
    pub blocking_violation: bool,
    /// A `vicerpf-modloader` fingerprint was found. Like `truekeys`, a
    /// hit here sets `blocking_violation` on official runs because the
    /// loader redirects archive and loose-file reads.
    #[serde(default)]
    pub vicerpf_detected: bool,
    #[serde(default)]
    pub vicerpf_markers: Vec<String>,
    /// `or_loader.dll` was found. This is a collision-risk warning only:
    /// a lone hit never sets `blocking_violation` by itself. When it
    /// appears together with `truekeys`, `vicerpf`, a leftover
    /// `virage.dll`, or stray mods, those hits block the run.
    #[serde(default)]
    pub or_loader_detected: bool,
    #[serde(default)]
    pub or_loader_markers: Vec<String>,
    /// Mod ids whose declared entry SHA-256 matched the file on disk.
    /// Empty when no manifest declarations were supplied or found.
    #[serde(default)]
    pub verified_mod_ids: Vec<String>,
    /// One line per failed manifest declaration: id, entry, and the
    /// expected-versus-actual detail. Any entry here blocks official
    /// runs exactly like a stray mod.
    #[serde(default)]
    pub mod_manifest_mismatches: Vec<String>,
    /// Top-level mods-directory DLLs that no manifest declaration
    /// names. These stay in `stray_dlls` as before; this list is the
    /// declaration-relative view of the same evidence.
    #[serde(default)]
    pub undeclared_dlls: Vec<String>,
}

/// Privacy-safe foreground sample: strictly ZERO window titles recorded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FocusSample {
    pub t_secs: f64,
    pub hwnd: u64,
    pub pid: u32,
    pub is_game_fg: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootVerdict {
    DirectBootPatched { patch_count: u32 },
    DirectBootSkippedAlreadyRunning,
    GateSetNoCallback,
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BenchFlightSliceSummary {
    pub boot_verdict: Option<BootVerdict>,
    pub world_visible_slice_s: Option<f64>,
    pub world_active: bool,
    pub background_verdict: Option<String>,
    pub background_cpu_avg_pct: Option<f64>,
    pub settings_label: Option<String>,
    pub first_flight_cold_warning: bool,
    pub run_started: bool,
    pub harness_waiting: bool,
    pub raw_line_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShutdownReport {
    pub root_pid: u32,
    pub stop_file_written: bool,
    pub graceful_exit: bool,
    pub killed_pids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunOutcome {
    pub exit_code: Option<i32>,
    /// Always paired with `exit_code` so timeout kills never masquerade as port exits.
    pub timed_out: bool,
    pub shutdown: ShutdownReport,
    pub slice: Option<BenchFlightSliceSummary>,
    pub port_settings: Option<PortSettings>,
    pub effective_fg_ratio: f32,
    pub metrics: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerError {
    GuiLauncherRejected(String),
    InvalidExecutable(String),
    MissingBootstrap(String),
    ModViolation(String),
    Io(String),
    Process(String),
    VerifyFailed(String),
    Json(String),
    /// A supplied `BuildPin` did not verify against the exe on disk:
    /// invalid pin shape, unreadable exe, or hash mismatch. The
    /// launch plan is refused.
    BuildPinMismatch(String),
    /// A declared `ModManifest` entry hash did not match the file on
    /// disk, or a declaration could not be verified.
    ModManifestMismatch(String),
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GuiLauncherRejected(m) => write!(f, "GUI launcher rejected: {m}"),
            Self::InvalidExecutable(m) => write!(f, "invalid executable: {m}"),
            Self::MissingBootstrap(m) => write!(f, "missing vendor bootstrap: {m}"),
            Self::ModViolation(m) => write!(f, "pre-flight mod violation: {m}"),
            Self::Io(m) => write!(f, "I/O error: {m}"),
            Self::Process(m) => write!(f, "process error: {m}"),
            Self::VerifyFailed(m) => write!(f, "verify failed: {m}"),
            Self::Json(m) => write!(f, "JSON error: {m}"),
            Self::BuildPinMismatch(m) => write!(f, "build pin verification failed: {m}"),
            Self::ModManifestMismatch(m) => write!(f, "mod manifest verification failed: {m}"),
        }
    }
}

impl std::error::Error for RunnerError {}

pub trait FamilyAdapter: Send + Sync {
    fn family(&self) -> PortFamily;
    fn default_env_prefixes(&self) -> &'static [&'static str];
    fn build_launch_plan(&self, ctx: &RunContext) -> Result<LaunchPlan, RunnerError>;
    fn scan_mods(&self, ctx: &RunContext) -> ModScanReport;
}

/// Reject GUI launcher binaries that mutate saved user settings outside runner control.
pub fn is_gui_launcher_exe(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        name.as_str(),
        "gimzzylarp.exe"
            | "mandy-launcher.exe"
            | "larpneo.exe"
            | "revive.exe"
            | "shadder.exe"
            | "vesperlauncher.exe"
    )
}

/// Strip inherited `BENCHMARK_*` and `BENCHFLIGHT_*` variables to prevent stale contamination.
pub fn clean_inherited_env(env: &[(String, String)]) -> Vec<(String, String)> {
    env.iter()
        .filter(|(k, _)| {
            let up = k.to_ascii_uppercase();
            !up.starts_with("BENCHMARK_") && !up.starts_with("BENCHFLIGHT_")
        })
        .cloned()
        .collect()
}

/// Infer `PortFamily` from executable path and filename stem.
pub fn detect_family(exe_path: &Path) -> PortFamily {
    let lower_full = exe_path.to_string_lossy().to_ascii_lowercase();
    let base = exe_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let stem = base.strip_suffix(".exe").unwrap_or(&base);

    if stem == "xel" || stem.starts_with("xel-") || stem.starts_with("xel_") {
        return PortFamily::Xel;
    }
    if stem == "xcl" || stem.starts_with("xcl-") || stem.starts_with("xcl_") {
        return PortFamily::Xcl;
    }
    if stem.contains("vodka") {
        return PortFamily::Vodka;
    }
    if stem.contains("revive") || stem.starts_with("victory") || stem.contains("bogdy") {
        return PortFamily::Victory;
    }
    if stem.contains("leonida") || stem.contains("mandy") {
        return PortFamily::Mandy;
    }
    if stem.contains("sixmoon") {
        return PortFamily::Sixmoon;
    }
    if stem.contains("vesper") {
        return PortFamily::Vesper;
    }
    if stem.contains("jaxe") {
        return PortFamily::Jaxe;
    }
    if stem.contains("vibox") {
        return PortFamily::Vibox;
    }
    if stem.contains("legend") {
        return PortFamily::Legend;
    }
    if stem.contains("shadder") {
        return PortFamily::Shadder;
    }
    if stem.contains("tequila") {
        return PortFamily::Tequila;
    }
    if lower_full.contains("larpneo") || lower_full.contains("larpcity-neo") {
        return PortFamily::LarpNeo;
    }
    if lower_full.contains("cnf-inevitable") || lower_full.contains("cnf_") {
        return PortFamily::Cnf;
    }
    if stem == "larp"
        || stem.starts_with("larp-")
        || stem.starts_with("larp_")
        || stem.contains("minixs")
        || stem.contains("mothercore")
        || stem.contains("clancy")
        || stem.contains("dagorhir")
    {
        return PortFamily::Larp;
    }
    PortFamily::Unknown
}
