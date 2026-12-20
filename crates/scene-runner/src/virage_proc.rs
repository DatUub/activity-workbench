// SPDX-License-Identifier: GPL-3.0-or-later
//! External `VIrage` (`dev-v1`) subprocess contract helpers: env builder,
//! marker hygiene, `BenchFlight.log` byte-offset slicing, run JSON parser,
//! XEL profile copier (never copies saves), and `BenchFlightRunner verify`.

use crate::adapter::{
    clean_inherited_env, BenchFlightSliceSummary, BootVerdict, LaunchPlan, RunContext, RunPhase,
    RunnerError,
};
use activity_core::mod_manifest::{is_valid_sha256_hex, normalize_sha256_hex};
use activity_core::port_manifest::PortSettings;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// Build clean `VIrage` headless environment variables for a launch plan.
/// Enforces `warmup_runs >= 1` for `MeasuredFlight` unless explicitly overridden.
pub fn build_virage_env(plan: &LaunchPlan, ctx: &RunContext) -> Vec<(String, String)> {
    let mut env = clean_inherited_env(&plan.env);
    let warmup = ctx.warmup_runs.unwrap_or(match ctx.phase {
        RunPhase::MeasuredFlight => 1,
        RunPhase::PreMap | RunPhase::CacheWarmup => 0,
    });
    env.push((
        "BENCHFLIGHT_ROUTE".to_string(),
        ctx.route_path.to_string_lossy().into_owned(),
    ));
    env.push((
        "BENCHFLIGHT_SERIES_DIR".to_string(),
        ctx.series_dir.to_string_lossy().into_owned(),
    ));
    env.push((
        "BENCHMARK_METRICS_DIR".to_string(),
        ctx.metrics_dir.to_string_lossy().into_owned(),
    ));
    env.push(("BENCHFLIGHT_WARMUP_RUNS".to_string(), warmup.to_string()));
    env.push((
        "BENCHFLIGHT_MEASURED_RUNS".to_string(),
        ctx.measured_runs.to_string(),
    ));
    env.push(("BENCHFLIGHT_AUTO_START".to_string(), "1".to_string()));
    env.push(("BENCHFLIGHT_EXIT_ON_COMPLETE".to_string(), "1".to_string()));
    env.push(("BENCHFLIGHT_OVERLAY".to_string(), "0".to_string()));
    env
}

/// Remove a stale `virage-loaded.txt` marker prior to launch.
pub fn clear_stale_marker(run_dir: &Path) -> Result<bool, RunnerError> {
    let marker = run_dir.join("virage-loaded.txt");
    if marker.exists() {
        std::fs::remove_file(&marker).map_err(|e| RunnerError::Io(e.to_string()))?;
        return Ok(true);
    }
    Ok(false)
}

/// Capture pre-run byte offset of `BenchFlight.log` (0 if absent).
pub fn log_byte_offset(log_path: &Path) -> u64 {
    std::fs::metadata(log_path).map(|m| m.len()).unwrap_or(0)
}

/// Read only bytes appended to `BenchFlight.log` after `pre_run_offset`.
pub fn slice_benchflight_log(log_path: &Path, pre_run_offset: u64) -> Result<String, RunnerError> {
    if !log_path.exists() {
        return Ok(String::new());
    }
    let mut f = std::fs::File::open(log_path).map_err(|e| RunnerError::Io(e.to_string()))?;
    let len = f
        .metadata()
        .map_err(|e| RunnerError::Io(e.to_string()))?
        .len();
    let start = if pre_run_offset <= len {
        pre_run_offset
    } else {
        0
    };
    f.seek(SeekFrom::Start(start))
        .map_err(|e| RunnerError::Io(e.to_string()))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)
        .map_err(|e| RunnerError::Io(e.to_string()))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Parse a per-run `BenchFlight.log` slice into structured boot/world/background facts.
pub fn parse_benchflight_slice(slice_text: &str) -> BenchFlightSliceSummary {
    static TIME_PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    static PATCHES_RE: OnceLock<Regex> = OnceLock::new();
    static BG_RE: OnceLock<Regex> = OnceLock::new();
    static SETTINGS_RE: OnceLock<Regex> = OnceLock::new();

    let time_re = TIME_PREFIX_RE
        .get_or_init(|| Regex::new(r"^\[\s*([0-9]+(?:\.[0-9]+)?)\]\s+").expect("regex"));
    let patches_re = PATCHES_RE.get_or_init(|| {
        Regex::new(r"VIrage direct boot applied (\d+) patch\(es\)").expect("regex")
    });
    let bg_re = BG_RE.get_or_init(|| {
        Regex::new(r"background before run_\d+:\s*([A-Z_]+)(?:\s*\(background_cpu_avg=([0-9.]+)%\))?")
            .expect("regex")
    });
    let settings_re = SETTINGS_RE
        .get_or_init(|| Regex::new(r"settings before run_\d+:\s*(.+)$").expect("regex"));

    let mut summary = BenchFlightSliceSummary::default();
    let mut saw_gate = false;
    let mut saw_already_running = false;

    for line in slice_text.lines() {
        summary.raw_line_count += 1;
        let t_s = time_re
            .captures(line)
            .and_then(|c| c[1].parse::<f64>().ok());

        if line.contains("gate set on the title's entry point") {
            saw_gate = true;
        }
        if let Some(cap) = patches_re.captures(line) {
            if let Ok(n) = cap[1].parse::<u32>() {
                summary.boot_verdict = Some(BootVerdict::DirectBootPatched { patch_count: n });
            }
        }
        if line.contains("title code already running") {
            saw_already_running = true;
        }
        if line.contains("the world is visible") {
            summary.world_active = true;
            if summary.world_visible_slice_s.is_none() {
                summary.world_visible_slice_s = t_s;
            }
        }
        if let Some(cap) = bg_re.captures(line) {
            summary.background_verdict = Some(cap[1].to_string());
            summary.background_cpu_avg_pct = cap.get(2).and_then(|m| m.as_str().parse::<f64>().ok());
        }
        if let Some(cap) = settings_re.captures(line) {
            summary.settings_label = Some(cap[1].trim().to_string());
        }
        if line.contains("first flight of this game process") {
            summary.first_flight_cold_warning = true;
        }
        if line.contains("run_01 started") {
            summary.run_started = true;
        }
        if line.contains("waiting for a live world") || line.contains("harness: waiting") {
            summary.harness_waiting = true;
        }
    }

    if summary.boot_verdict.is_none() {
        summary.boot_verdict = Some(if saw_already_running {
            BootVerdict::DirectBootSkippedAlreadyRunning
        } else if saw_gate {
            BootVerdict::GateSetNoCallback
        } else {
            BootVerdict::Unknown
        });
    }
    summary
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirageRunSummary {
    pub avg_fps: Option<f64>,
    pub low_1pct_avg_fps: Option<f64>,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub frames: Option<u64>,
    pub valid: bool,
    pub suspected_cold_cache: bool,
    pub is_warmup_run: bool,
    pub settings_label: Option<String>,
    pub settings_fingerprint_short: Option<String>,
    pub port_settings: Option<PortSettings>,
}

/// Extract key telemetry fields from a `VIrage` `run_NN.json` document.
pub fn parse_virage_run_json(json_text: &str) -> Result<VirageRunSummary, RunnerError> {
    let val: Value =
        serde_json::from_str(json_text).map_err(|e| RunnerError::Json(e.to_string()))?;
    let port_settings = val
        .get("port_settings")
        .and_then(|v| serde_json::from_value::<PortSettings>(v.clone()).ok());
    Ok(VirageRunSummary {
        avg_fps: val.get("avg_fps").and_then(Value::as_f64),
        low_1pct_avg_fps: val.get("low_1pct_avg_fps").and_then(Value::as_f64),
        p50_ms: val.get("p50_ms").and_then(Value::as_f64),
        p95_ms: val.get("p95_ms").and_then(Value::as_f64),
        p99_ms: val.get("p99_ms").and_then(Value::as_f64),
        frames: val.get("frames").and_then(Value::as_u64),
        valid: val.get("valid").and_then(Value::as_bool).unwrap_or(false),
        suspected_cold_cache: val
            .get("suspected_cold_cache")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        is_warmup_run: val
            .get("is_warmup_run")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        settings_label: val
            .get("settings")
            .and_then(|s| s.get("label"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        settings_fingerprint_short: val
            .get("settings")
            .and_then(|s| s.get("fingerprint_short"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        port_settings,
    })
}

fn copy_dir_recursive_hashed(
    root: &Path,
    src: &Path,
    dst: &Path,
    file_hashes: &mut Vec<(String, String)>,
) -> Result<(), RunnerError> {
    std::fs::create_dir_all(dst).map_err(|e| RunnerError::Io(e.to_string()))?;
    let mut entries: Vec<_> = std::fs::read_dir(src)
        .map_err(|e| RunnerError::Io(e.to_string()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let p = entry.path();
        let meta = std::fs::symlink_metadata(&p).map_err(|e| RunnerError::Io(e.to_string()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive_hashed(root, &p, &target, file_hashes)?;
        } else if meta.is_file() {
            let bytes = std::fs::read(&p).map_err(|e| RunnerError::Io(e.to_string()))?;
            let digest = hex::encode(Sha256::digest(&bytes));
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            std::fs::write(&target, &bytes).map_err(|e| RunnerError::Io(e.to_string()))?;
            file_hashes.push((rel, digest));
        }
    }
    Ok(())
}

/// Copy ONLY `pipeline-libraries/` and `cache/` from an XEL profile folder
/// into `dest_data_root` (NEVER copies `saves/`). Returns deterministic
/// `xel_profile_sha256` over relative paths and file hashes.
pub fn prepare_xel_profile(src_profile: &Path, dest_data_root: &Path) -> Result<String, RunnerError> {
    let mut file_hashes: Vec<(String, String)> = Vec::new();
    for subdir in ["pipeline-libraries", "cache"] {
        let src = src_profile.join(subdir);
        if src.is_dir() {
            let dst = dest_data_root.join(subdir);
            copy_dir_recursive_hashed(src_profile, &src, &dst, &mut file_hashes)?;
        }
    }
    file_hashes.sort();
    let mut hasher = Sha256::new();
    for (rel, digest) in file_hashes {
        hasher.update(rel.as_bytes());
        hasher.update(b"=");
        hasher.update(digest.as_bytes());
        hasher.update(b"\n");
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyOutput {
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViragePinError {
    MissingVersion,
    InvalidVersion(String),
    InvalidSha256 { field: &'static str, value: String },
    VersionMismatch { expected: String, actual: String },
    HashMismatch {
        field: &'static str,
        expected: String,
        actual: String,
    },
}

impl std::fmt::Display for ViragePinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingVersion => write!(f, "VIrage pin missing version"),
            Self::InvalidVersion(v) => write!(f, "VIrage pin invalid version: {v:?}"),
            Self::InvalidSha256 { field, value } => {
                write!(f, "VIrage pin {field} must be 64 hex chars: {value:?}")
            }
            Self::VersionMismatch { expected, actual } => {
                write!(f, "VIrage pin version mismatch: expected {expected}, actual {actual}")
            }
            Self::HashMismatch {
                field,
                expected,
                actual,
            } => write!(
                f,
                "VIrage pin {field} mismatch: expected {expected}, actual {actual}"
            ),
        }
    }
}

impl std::error::Error for ViragePinError {}

/// Hash pin for one pinned external `VIrage` release: the tool version
/// plus the SHA-256 of the release zip, `virage.dll`, the runner exe,
/// and the track file. Library type only. No upstream hash is baked in,
/// and no existing launch helper changes behavior because of this type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViragePin {
    pub version: String,
    pub zip_sha256: String,
    pub dll_sha256: String,
    pub runner_sha256: String,
    pub track_sha256: String,
}

impl ViragePin {
    const HASH_FIELDS: [&'static str; 4] = ["zip_sha256", "dll_sha256", "runner_sha256", "track_sha256"];

    fn hash_field(&self, field: &str) -> &str {
        match field {
            "zip_sha256" => &self.zip_sha256,
            "dll_sha256" => &self.dll_sha256,
            "runner_sha256" => &self.runner_sha256,
            _ => &self.track_sha256,
        }
    }

    /// Validate the version text and the four sha256 hex shapes.
    pub fn validate(&self) -> Result<(), ViragePinError> {
        if self.version.trim().is_empty() {
            return Err(ViragePinError::MissingVersion);
        }
        if self.version.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ViragePinError::InvalidVersion(self.version.clone()));
        }
        for field in Self::HASH_FIELDS {
            let value = self.hash_field(field);
            if !is_valid_sha256_hex(value) {
                return Err(ViragePinError::InvalidSha256 {
                    field,
                    value: value.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Refuse a comparison across pins. Errors when the versions
    /// differ, or when any pinned hash differs, including the track
    /// hash. Hash compares are case-insensitive on the hex shape.
    pub fn check_compatible_with(&self, other: &ViragePin) -> Result<(), ViragePinError> {
        self.validate()?;
        other.validate()?;
        if self.version.trim() != other.version.trim() {
            return Err(ViragePinError::VersionMismatch {
                expected: self.version.trim().to_string(),
                actual: other.version.trim().to_string(),
            });
        }
        for field in Self::HASH_FIELDS {
            let expected = normalize_sha256_hex(self.hash_field(field))
                .expect("validate above guarantees the hex shape");
            let actual = normalize_sha256_hex(other.hash_field(field))
                .expect("validate above guarantees the hex shape");
            if expected != actual {
                return Err(ViragePinError::HashMismatch {
                    field,
                    expected,
                    actual,
                });
            }
        }
        Ok(())
    }
}

/// Invoke external `BenchFlightRunner.exe verify <target>`.
pub fn invoke_verify(runner_exe: &Path, target_path: &Path) -> Result<VerifyOutput, RunnerError> {
    let out = Command::new(runner_exe)
        .arg("verify")
        .arg(target_path)
        .output()
        .map_err(|e| RunnerError::Process(format!("failed to run verify: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Ok(VerifyOutput {
        passed: out.status.success(),
        exit_code: out.status.code(),
        stdout,
        stderr,
    })
}
