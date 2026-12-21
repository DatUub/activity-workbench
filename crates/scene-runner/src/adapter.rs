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
    Darner,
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
            Self::Darner => "darner",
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
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    if matches!(
        name.as_str(),
        "gimzzylarp.exe"
            | "mandy-launcher.exe"
            | "larpneo.exe"
            | "revive.exe"
            | "shadder.exe"
            | "vesperlauncher.exe"
            | "tequila-launcher.exe"
            | "mothercore-launcher.exe"
            | "jaxe-launcher.exe"
            | "vodka-launcher.exe"
            | "victory-launcher.exe"
    ) {
        return true;
    }
    name.ends_with(".exe")
        && (stem == "launcher"
            || stem.ends_with("-launcher")
            || stem.ends_with("_launcher")
            || stem.ends_with("launcher"))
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
    if stem.contains("darner") {
        return PortFamily::Darner;
    }
    if stem.contains("revive")
        || stem.contains("revictory")
        || stem.starts_with("victory")
        || stem.contains("bogdy")
        || stem.contains("oceandrive")
        || stem.contains("ocean-drive")
        || stem.contains("vertex")
        || stem.contains("vividia")
        || stem == "hyphen"
        || stem.starts_with("hyphen-")
        || stem.starts_with("hyphen_")
        || stem == "qfv"
        || stem.starts_with("qfv-")
        || stem.starts_with("qfv_")
        || stem.contains("kelvaroq")
        || stem.contains("victyx")
    {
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
    if stem == "cnf"
        || stem.starts_with("cnf-")
        || stem.starts_with("cnf_")
        || lower_full.contains("cnf-inevitable")
        || lower_full.contains("cnf_")
    {
        return PortFamily::Cnf;
    }
    if stem == "larp"
        || stem.starts_with("larp-")
        || stem.starts_with("larp_")
        || stem.contains("larpcity")
        || stem.contains("larpception")
        || stem.contains("minixs")
        || stem.contains("mothercore")
        || stem.contains("clancy")
        || stem.contains("dagorhir")
        || stem.contains("funk")
        || stem.contains("kaixabank")
        || stem.contains("luna")
        || stem.contains("mythical")
        || stem.contains("gimzzy")
        || stem.contains("dilih")
        || stem.contains("whiplash")
        || stem.contains("bandaid")
        || stem.contains("valkyrie")
        || stem.contains("vicious")
        || stem.contains("leila")
        || stem.contains("miranda")
        || stem.contains("echidna")
        || stem.contains("foxhound")
        || stem.contains("allan")
        || stem.contains("slaktarnvi")
        || stem.contains("vigilante")
        || stem.contains("vivid")
        || stem.contains("longroad")
        || stem == "oreo"
        || stem.starts_with("oreo-")
        || stem.starts_with("oreo_")
        || stem == "aura"
        || stem.starts_with("aura-")
        || stem.starts_with("aura_")
    {
        return PortFamily::Larp;
    }
    PortFamily::Unknown
}

/// Upgrade `PortFamily::Unknown` using binary probe env-prefix hints.
pub fn detect_family_with_probe(exe_path: &Path, probe: &PortBinaryProbe) -> PortFamily {
    let base = detect_family(exe_path);
    if base != PortFamily::Unknown {
        return base;
    }
    for pfx in &probe.env_prefixes {
        match pfx.as_str() {
            "XEL_" => return PortFamily::Xel,
            "XCL_" => return PortFamily::Xcl,
            "VESPER_" => return PortFamily::Vesper,
            "JAXE_" => return PortFamily::Jaxe,
            "VODKA_" => return PortFamily::Vodka,
            "TEQUILA_" => return PortFamily::Tequila,
            "SIXMOON_" => return PortFamily::Sixmoon,
            "LEONIDA_" | "MANDY_" => return PortFamily::Mandy,
            "SHADDER_" => return PortFamily::Shadder,
            "VIBOX_" => return PortFamily::Vibox,
            "LEGEND_" => return PortFamily::Legend,
            "CNF_" => return PortFamily::Cnf,
            "DARNER_" => return PortFamily::Darner,
            "KELVAROQ_" | "VICTORY_" | "VICTORYX_" | "BOGDY_" | "VICTYX_" => {
                return PortFamily::Victory
            }
            "MOTHERCORE_" | "CLANCY_" | "DAGORHIR_" | "FUNK_" | "FUNK_LARP_" | "KAIXABANK_"
            | "MINIXS_" | "ALLAN_" | "SLAKTARNVI_" | "VIGILANTE_" | "VIVID_" | "LONGROAD_"
            | "LARP_" => return PortFamily::Larp,
            _ => {}
        }
    }
    PortFamily::Unknown
}

const KNOWN_BINARY_PREFIXES: &[&str] = &[
    "SLAKTARNVI_",
    "FUNK_LARP_",
    "MOTHERCORE_",
    "KAIXABANK_",
    "VIGILANTE_",
    "LONGROAD_",
    "VICTORYX_",
    "KELVAROQ_",
    "DAGORHIR_",
    "VICTORY_",
    "TEQUILA_",
    "LEONIDA_",
    "SIXMOON_",
    "SHADDER_",
    "DARNER_",
    "MINIXS_",
    "VICTYX_",
    "VESPER_",
    "CLANCY_",
    "LEGEND_",
    "MANDY_",
    "VIBOX_",
    "BOGDY_",
    "VODKA_",
    "ALLAN_",
    "VIVID_",
    "LARP_",
    "JAXE_",
    "FUNK_",
    "OREO_",
    "AURA_",
    "CNF_",
    "XEL_",
    "XCL_",
];

const BINARY_ENV_SUFFIXES: &[&str] = &[
    "DATA_DIR",
    "CACHE_DIR",
    "DATA_ROOT",
    "LOAD_DLLS",
    "MODS_DIR",
];

const NOISE_PREFIXES: &[&str] = &[
    "LOCALAPPDATA_",
    "APPDATA_",
    "USERPROFILE_",
    "PROGRAMFILES_",
    "SYSTEMROOT_",
    "WINDOWS_",
    "TEMP_",
    "TMP_",
    "SHADER_",
    "D3D_",
    "D3D12_",
    "DXVK_",
    "VKD3D_",
    "NVIDIA_",
    "AMD_",
    "INTEL_",
    "BENCHMARK_",
    "BENCHFLIGHT_",
    "VIRAGE_",
    "RUST_",
    "CARGO_",
    "WIN_",
    "TEST_",
    "PER_TEST_TITLES_",
    "XDG_",
    "PELINE_",
    "PIPELINE_",
];

/// Bounded read-only inspection results for a port executable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortBinaryProbe {
    pub is_pe: bool,
    pub env_prefixes: Vec<String>,
    pub supports_mods_dir: bool,
    pub supports_load_dlls: bool,
    pub imports_sdl3: bool,
    pub imports_d3d12: bool,
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack
        .windows(needle_lower.len())
        .any(|w| w.iter().zip(needle_lower).all(|(a, b)| a.to_ascii_lowercase() == *b))
}

/// Pure, bounded (128 MiB max) probe of a port binary for family env prefixes,
/// DLL/mods hooks, and SDL3/D3D12 runtime dependencies. Handles concatenated
/// Rust string tables without NUL separators.
pub fn probe_port_binary(exe_path: &Path) -> PortBinaryProbe {
    use std::io::Read;
    const MAX_SCAN_BYTES: usize = 128 * 1024 * 1024;
    let Ok(file) = std::fs::File::open(exe_path) else {
        return PortBinaryProbe::default();
    };
    let mut bytes = Vec::new();
    if file.take(MAX_SCAN_BYTES as u64).read_to_end(&mut bytes).is_err() {
        return PortBinaryProbe::default();
    }
    probe_port_binary_bytes(&bytes)
}

/// Byte-slice variant of [`probe_port_binary`] for deterministic unit testing.
pub fn probe_port_binary_bytes(bytes: &[u8]) -> PortBinaryProbe {
    let is_pe = bytes.starts_with(b"MZ");
    let mut env_prefixes: Vec<String> = Vec::new();
    let mut push_unique = |pfx: &str| {
        if !env_prefixes.iter().any(|existing| existing == pfx) {
            env_prefixes.push(pfx.to_string());
        }
    };

    // Pass 1: exact known family prefixes before known env suffixes anywhere in bytes.
    // This reliably catches concatenated Rust literals (e.g. `LOCALAPPDATAJAXE_CACHE_DIR`).
    let mut supports_mods_dir = false;
    let mut supports_load_dlls = false;
    for prefix in KNOWN_BINARY_PREFIXES {
        for suffix in BINARY_ENV_SUFFIXES {
            let mut needle = String::with_capacity(prefix.len() + suffix.len());
            needle.push_str(prefix);
            needle.push_str(suffix);
            if contains_bytes(bytes, needle.as_bytes()) {
                // Skip FUNK_ if FUNK_LARP_ was already matched? Keep both if actually present.
                push_unique(prefix);
                if *suffix == "MODS_DIR" {
                    supports_mods_dir = true;
                }
                if *suffix == "LOAD_DLLS" {
                    supports_load_dlls = true;
                }
            }
        }
    }
    if contains_bytes(bytes, br"apps\larp\src\mods.rs")
        || contains_bytes(bytes, b"apps/larp/src/mods.rs")
    {
        supports_mods_dir = true;
    }

    // Pass 2: delimited `<PREFIX>_(DATA_DIR|CACHE_DIR)` tokens for brand-new custom forks.
    for suffix in ["_DATA_DIR", "_CACHE_DIR", "_LOAD_DLLS", "_MODS_DIR"] {
        let sb = suffix.as_bytes();
        let mut start = 0;
        while start + sb.len() <= bytes.len() {
            let Some(rel) = bytes[start..].windows(sb.len()).position(|w| w == sb) else {
                break;
            };
            let pos = start + rel;
            start = pos + sb.len();
            // Walk backward over [A-Z0-9_] up to 20 bytes to find token start.
            let mut tok_start = pos;
            let mut steps = 0;
            while tok_start > 0 && steps < 20 {
                let b = bytes[tok_start - 1];
                if b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' {
                    tok_start -= 1;
                    steps += 1;
                } else {
                    break;
                }
            }
            if tok_start == pos {
                continue;
            }
            // Only accept delimited tokens (prev byte non-uppercase/digit/underscore) in Pass 2
            // so concatenated literals never produce garbage prefixes.
            if tok_start > 0 {
                let prev = bytes[tok_start - 1];
                if prev.is_ascii_uppercase() || prev.is_ascii_digit() || prev == b'_' {
                    continue;
                }
            }
            let raw_prefix = &bytes[tok_start..pos];
            if !(2..=18).contains(&raw_prefix.len()) || !raw_prefix[0].is_ascii_uppercase() {
                continue;
            }
            if raw_prefix.contains(&b'_') && !raw_prefix.ends_with(b"_LARP") {
                // Avoid capturing compound non-prefix identifiers like FOO_BAR_DATA_DIR.
                continue;
            }
            let Ok(pfx_str) = std::str::from_utf8(raw_prefix) else {
                continue;
            };
            let candidate = format!("{pfx_str}_");
            const OS_CONCAT_NOISE: &[&str] = &[
                "LOCALAPPDATA",
                "APPDATA",
                "USERPROFILE",
                "PROGRAMFILES",
                "SYSTEMROOT",
                "WINDIR",
                "HOMEDRIVE",
                "HOMEPATH",
            ];
            if NOISE_PREFIXES.contains(&candidate.as_str())
                || OS_CONCAT_NOISE.iter().any(|n| pfx_str.starts_with(n))
            {
                continue;
            }
            if suffix == "_LOAD_DLLS" {
                supports_load_dlls = true;
            } else if suffix == "_MODS_DIR" {
                supports_mods_dir = true;
            }
            push_unique(&candidate);
        }
    }

    let imports_sdl3 = is_pe && contains_ascii_ci(bytes, b"sdl3.dll");
    let imports_d3d12 = is_pe
        && (contains_ascii_ci(bytes, b"d3d12core.dll")
            || contains_bytes(bytes, b"D3D12SDKVersion"));

    PortBinaryProbe {
        is_pe,
        env_prefixes,
        supports_mods_dir,
        supports_load_dlls,
        imports_sdl3,
        imports_d3d12,
    }
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    #[test]
    fn probe_scans_past_16_mib_and_filters_pipeline_noise() {
        let mut buf = vec![0u8; 17 * 1024 * 1024];
        buf[0..2].copy_from_slice(b"MZ");
        let tail_offset = 16 * 1024 * 1024 + 512 * 1024;
        let payload = b"SDL3.dll\0D3D12Core.dll\0D3D12SDKVersion\0LARP_MODS_DIR\0PELINE_CACHE_DIR\0PIPELINE_CACHE_DIR\0";
        buf[tail_offset..tail_offset + payload.len()].copy_from_slice(payload);

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("big_port.exe");
        std::fs::write(&exe, &buf).unwrap();

        let probe = probe_port_binary(&exe);
        assert!(probe.is_pe);
        assert!(probe.imports_sdl3);
        assert!(probe.imports_d3d12);
        assert!(probe.supports_mods_dir);
        assert!(
            probe.env_prefixes.iter().any(|p| p == "LARP_"),
            "prefixes={:?}",
            probe.env_prefixes
        );
        assert!(
            !probe.env_prefixes.iter().any(|p| p == "PELINE_" || p == "PIPELINE_"),
            "prefixes={:?}",
            probe.env_prefixes
        );
    }
}
