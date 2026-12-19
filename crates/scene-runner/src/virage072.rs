//! Pinned external VIrage v0.7.2 runner support behind the scene-runner
//! process boundary: a pure command builder, a tolerant parser for the
//! v0.7.2 run directory, and a converter to a non-ranking telemetry
//! envelope.
//!
//! Source labeling is fixed to `virage-v0.7.2-dxgi` because v0.7.2
//! measures DXGI Present intervals. The dev-v1 native frame source in
//! the local checkout is a different measurement and must never share
//! this label. Nothing here executes the runner.

use crate::virage_proc::{ViragePin, ViragePinError};
use activity_core::mod_manifest::normalize_sha256_hex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Envelope engine label for VIrage runs.
pub const VIRAGE072_ENGINE: &str = "virage";
/// Envelope source label for the pinned v0.7.2 DXGI frame source.
pub const VIRAGE072_SOURCE: &str = "virage-v0.7.2-dxgi";
/// The only VIrage version this module builds commands for.
pub const VIRAGE072_PINNED_VERSION: &str = "0.7.2";

fn normalized_version(version: &str) -> String {
    let trimmed = version.trim();
    let bare = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    bare.trim().to_string()
}

fn require_pinned_version(version: &str) -> Result<(), String> {
    if normalized_version(version) == VIRAGE072_PINNED_VERSION {
        Ok(())
    } else {
        Err(version.trim().to_string())
    }
}

// ---------------------------------------------------------------------
// Command builder
// ---------------------------------------------------------------------

/// Inputs for one pinned v0.7.2 runner invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct Virage072CommandSpec {
    pub pin: ViragePin,
    pub virage_exe: PathBuf,
    pub track: String,
    pub executable: PathBuf,
    pub game_exe: PathBuf,
    pub cache_dir: Option<PathBuf>,
    pub runs_dir: Option<PathBuf>,
    pub env_prefixes: Vec<String>,
    pub target_args: Vec<String>,
    pub title_args: Vec<String>,
    pub load_dlls_envs: Vec<String>,
    pub mods_dir: Option<PathBuf>,
    pub no_inject: bool,
}

/// A built runner command. The builder is pure and never executes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Virage072Command {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Virage072Command {
    /// Full argv with the program path first.
    pub fn argv(&self) -> Vec<String> {
        let mut argv = vec![self.program.to_string_lossy().into_owned()];
        argv.extend(self.args.iter().cloned());
        argv
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Virage072BuildError {
    Pin(ViragePinError),
    UnsupportedVersion { expected: String, actual: String },
    EmptyValue { field: &'static str },
    InvalidValue { field: &'static str, value: String },
}

impl std::fmt::Display for Virage072BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pin(e) => write!(f, "{e}"),
            Self::UnsupportedVersion { expected, actual } => {
                write!(
                    f,
                    "VIrage v0.7.2 builder refuses version {actual:?} (expected {expected})"
                )
            }
            Self::EmptyValue { field } => {
                write!(f, "VIrage v0.7.2 command {field} must not be empty")
            }
            Self::InvalidValue { field, value } => {
                write!(f, "VIrage v0.7.2 command {field} is invalid: {value:?}")
            }
        }
    }
}

impl std::error::Error for Virage072BuildError {}

impl From<ViragePinError> for Virage072BuildError {
    fn from(e: ViragePinError) -> Self {
        Self::Pin(e)
    }
}

fn path_str(field: &'static str, path: &Path) -> Result<String, Virage072BuildError> {
    if path.as_os_str().is_empty() {
        return Err(Virage072BuildError::EmptyValue { field });
    }
    Ok(path.to_string_lossy().into_owned())
}

fn check_prefix(field: &'static str, value: &str) -> Result<(), Virage072BuildError> {
    if value.trim().is_empty() {
        return Err(Virage072BuildError::EmptyValue { field });
    }
    if value
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '=')
    {
        return Err(Virage072BuildError::InvalidValue {
            field,
            value: value.to_string(),
        });
    }
    Ok(())
}

fn check_env_name(field: &'static str, value: &str) -> Result<(), Virage072BuildError> {
    if value.trim().is_empty() {
        return Err(Virage072BuildError::EmptyValue { field });
    }
    let valid = value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !value.starts_with(|c: char| c.is_ascii_digit());
    if !valid {
        return Err(Virage072BuildError::InvalidValue {
            field,
            value: value.to_string(),
        });
    }
    Ok(())
}

/// Build the v0.7.2 runner argv for a validated pin.
///
/// Argument order and spelling follow the v0.7.2 usage:
///
/// `virage.exe --track ... --executable ... --game ... [--cache ...]
/// [--runs ...] [--env-prefix ...]* [--arg=...]* [--title-arg=...]*
/// [--load-dlls-env ...]* [--mods-dir ...] [--no-inject]`.
///
/// The pin must validate and name version 0.7.2. Empty or invalid pin
/// fields, empty paths, and malformed prefixes or env names refuse.
pub fn build_virage072_command(
    spec: &Virage072CommandSpec,
) -> Result<Virage072Command, Virage072BuildError> {
    spec.pin.validate()?;
    require_pinned_version(&spec.pin.version).map_err(|actual| {
        Virage072BuildError::UnsupportedVersion {
            expected: VIRAGE072_PINNED_VERSION.to_string(),
            actual,
        }
    })?;

    let program = PathBuf::from(path_str("virage_exe", &spec.virage_exe)?);
    if spec.track.trim().is_empty() {
        return Err(Virage072BuildError::EmptyValue { field: "track" });
    }
    if spec.track.starts_with('-') || spec.track.chars().any(|c| c.is_control()) {
        return Err(Virage072BuildError::InvalidValue {
            field: "track",
            value: spec.track.clone(),
        });
    }
    let executable = path_str("executable", &spec.executable)?;
    let game = path_str("game_exe", &spec.game_exe)?;
    let cache = match &spec.cache_dir {
        Some(p) => Some(path_str("cache_dir", p)?),
        None => None,
    };
    let runs = match &spec.runs_dir {
        Some(p) => Some(path_str("runs_dir", p)?),
        None => None,
    };
    let mods_dir = match &spec.mods_dir {
        Some(p) => Some(path_str("mods_dir", p)?),
        None => None,
    };
    for prefix in &spec.env_prefixes {
        check_prefix("env_prefixes", prefix)?;
    }
    for name in &spec.load_dlls_envs {
        check_env_name("load_dlls_envs", name)?;
    }

    let mut args: Vec<String> = vec![
        "--track".to_string(),
        spec.track.clone(),
        "--executable".to_string(),
        executable,
        "--game".to_string(),
        game,
    ];
    if let Some(cache) = cache {
        args.push("--cache".to_string());
        args.push(cache);
    }
    if let Some(runs) = runs {
        args.push("--runs".to_string());
        args.push(runs);
    }
    for prefix in &spec.env_prefixes {
        args.push("--env-prefix".to_string());
        args.push(prefix.clone());
    }
    for arg in &spec.target_args {
        args.push(format!("--arg={arg}"));
    }
    for arg in &spec.title_args {
        args.push(format!("--title-arg={arg}"));
    }
    for name in &spec.load_dlls_envs {
        args.push("--load-dlls-env".to_string());
        args.push(name.clone());
    }
    if let Some(mods_dir) = mods_dir {
        args.push("--mods-dir".to_string());
        args.push(mods_dir);
    }
    if spec.no_inject {
        args.push("--no-inject".to_string());
    }

    Ok(Virage072Command { program, args })
}

// ---------------------------------------------------------------------
// Tolerant run output parser
// ---------------------------------------------------------------------

/// Run or pass status. Unrecognized source text is kept verbatim in
/// `Unknown` so parsing never fails on a new status word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Virage072Status {
    Complete,
    Contaminated,
    Failed,
    Cancelled,
    Unknown(String),
}

impl Default for Virage072Status {
    fn default() -> Self {
        Self::Unknown(String::new())
    }
}

impl Virage072Status {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Complete => "complete",
            Self::Contaminated => "contaminated",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Unknown(raw) => raw.as_str(),
        }
    }
}

impl From<&str> for Virage072Status {
    fn from(raw: &str) -> Self {
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "complete" => Self::Complete,
            "contaminated" => Self::Contaminated,
            "failed" => Self::Failed,
            "cancelled" | "canceled" => Self::Cancelled,
            _ => Self::Unknown(trimmed.to_string()),
        }
    }
}

impl Serialize for Virage072Status {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Virage072Status {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from(raw.as_str()))
    }
}

/// Failure block from `run.json` when present. Each part is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Virage072Failure {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One pass from `run.json`. Every field is optional in the source and
/// stays `None` when the source omits it. Numeric fields accept the
/// v0.7.2 summary keys (`fps_mean`, `frametime_p95_ms`, and friends)
/// and the run document keys (`avg_fps`, `p95_ms`, and friends).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Virage072Pass {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Virage072Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_1pct_avg_fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p50_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p95_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p99_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples: Option<u64>,
}

/// Frame interval summary recomputed from `frames.csv`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Virage072FramesSummary {
    pub count: u64,
    pub mean_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
}

impl Virage072FramesSummary {
    fn from_samples(mut samples: Vec<f64>) -> Option<Self> {
        samples.retain(|v| v.is_finite() && *v > 0.0);
        if samples.is_empty() {
            return None;
        }
        samples.sort_by(f64::total_cmp);
        let n = samples.len();
        let pct = |p: f64| {
            samples[((p * n as f64).ceil() as usize)
                .saturating_sub(1)
                .min(n - 1)]
        };
        Some(Self {
            count: n as u64,
            mean_ms: samples.iter().sum::<f64>() / n as f64,
            p95_ms: pct(0.95),
            p99_ms: pct(0.99),
        })
    }
}

/// Parsed v0.7.2 run directory. Missing source fields become `None`
/// instead of failing the whole parse.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Virage072Run {
    pub status: Virage072Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Virage072Failure>,
    #[serde(default)]
    pub passes: Vec<Virage072Pass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_summary: Option<Virage072FramesSummary>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Virage072ParseError {
    Io { path: PathBuf, message: String },
    Json(String),
}

impl std::fmt::Display for Virage072ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, message } => {
                write!(f, "VIrage v0.7.2 run file {}: {message}", path.display())
            }
            Self::Json(message) => write!(f, "VIrage v0.7.2 run.json: {message}"),
        }
    }
}

impl std::error::Error for Virage072ParseError {}

fn num(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|k| obj.get(*k))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}

fn uint(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|k| obj.get(*k)).and_then(|v| {
        v.as_u64().or_else(|| {
            v.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f as u64)
        })
    })
}

fn text(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| obj.get(*k))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_pass(entry: &Value) -> Option<Virage072Pass> {
    let obj = entry.as_object()?;
    let summary = obj.get("summary").and_then(Value::as_object);
    let pick_num = |keys: &[&str]| -> Option<f64> {
        summary
            .and_then(|s| num(s, keys))
            .or_else(|| num(obj, keys))
    };
    let pick_uint = |keys: &[&str]| -> Option<u64> {
        summary
            .and_then(|s| uint(s, keys))
            .or_else(|| uint(obj, keys))
    };
    Some(Virage072Pass {
        index: uint(obj, &["index", "pass", "pass_index"]),
        name: text(obj, &["name", "pass_name"]),
        status: text(obj, &["status"]).map(|s| Virage072Status::from(s.as_str())),
        avg_fps: pick_num(&["avg_fps", "fps_mean", "mean_fps", "fps_avg", "mean"]),
        low_1pct_avg_fps: pick_num(&[
            "low_1pct_avg_fps",
            "low_1pct_fps",
            "fps_low_1pct",
            "low_1pct",
        ]),
        p50_ms: pick_num(&["p50_ms", "frametime_p50_ms", "median_ms"]),
        p95_ms: pick_num(&["p95_ms", "frametime_p95_ms"]),
        p99_ms: pick_num(&["p99_ms", "frametime_p99_ms"]),
        samples: pick_uint(&["samples", "frames", "count", "total_frames"]),
    })
}

fn parse_failure(value: Option<&Value>) -> Option<Virage072Failure> {
    let value = value?;
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        return if trimmed.is_empty() {
            None
        } else {
            Some(Virage072Failure {
                code: None,
                reason: Some(trimmed.to_string()),
            })
        };
    }
    let obj = value.as_object()?;
    let code = obj
        .get("code")
        .and_then(|v| {
            v.as_str()
                .map(ToOwned::to_owned)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let reason = text(obj, &["reason", "message", "error"]);
    if code.is_none() && reason.is_none() {
        None
    } else {
        Some(Virage072Failure { code, reason })
    }
}

/// Interval column names accepted in `frames.csv`, in priority order.
/// `frametime_ms` is the column the v0.7.2 runner writes.
const INTERVAL_COLUMNS: [&str; 4] = ["frametime_ms", "interval_ms", "delta_ms", "frame_ms"];

/// Summarize a `frames.csv` document. Returns `None` when the header
/// has no accepted interval column or no usable values remain. Blank
/// and unparsable cells are skipped.
pub fn parse_virage072_frames_csv(csv_text: &str) -> Option<Virage072FramesSummary> {
    let mut lines = csv_text.lines();
    let header = lines.next()?;
    let headers: Vec<String> = header
        .split(',')
        .map(|h| h.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let col = INTERVAL_COLUMNS
        .iter()
        .find_map(|name| headers.iter().position(|h| h == name))?;
    let mut samples = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        let Some(cell) = cells.get(col) else {
            continue;
        };
        let cell = cell.trim().trim_matches('"');
        if let Ok(v) = cell.parse::<f64>() {
            samples.push(v);
        }
    }
    Virage072FramesSummary::from_samples(samples)
}

/// Parse a v0.7.2 `run.json` document plus an optional `frames.csv`
/// document. Malformed JSON is the only fatal condition here. Every
/// missing field becomes `None`, an unknown status word is kept, and
/// a pass entry that is not an object is skipped.
pub fn parse_virage072_run_json(
    json_text: &str,
    frames_csv_text: Option<&str>,
) -> Result<Virage072Run, Virage072ParseError> {
    let value: Value =
        serde_json::from_str(json_text).map_err(|e| Virage072ParseError::Json(e.to_string()))?;
    let obj = value
        .as_object()
        .ok_or_else(|| Virage072ParseError::Json("top level must be a JSON object".to_string()))?;

    let (mut track_name, mut track_sha256) = (None, None);
    match obj.get("track") {
        Some(Value::Object(track)) => {
            track_name = text(track, &["name"]);
            track_sha256 = text(track, &["sha256", "hash"]);
        }
        Some(Value::String(name)) => {
            track_name = Some(name.trim().to_string()).filter(|s| !s.is_empty());
        }
        _ => {}
    }
    if track_name.is_none() {
        track_name = text(obj, &["track_name"]);
    }
    if track_sha256.is_none() {
        track_sha256 = text(obj, &["track_sha256"]);
    }

    let passes = obj
        .get("passes")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(parse_pass).collect())
        .unwrap_or_default();

    Ok(Virage072Run {
        status: text(obj, &["status"])
            .map(|s| Virage072Status::from(s.as_str()))
            .unwrap_or_default(),
        track_name,
        track_sha256,
        failure: parse_failure(obj.get("failure")),
        passes,
        frames_summary: frames_csv_text.and_then(parse_virage072_frames_csv),
    })
}

/// Parse a v0.7.2 run directory. A missing `run.json` is an error. A
/// missing `frames.csv` leaves `frames_summary` as `None`.
pub fn parse_virage072_run_dir(run_dir: &Path) -> Result<Virage072Run, Virage072ParseError> {
    let run_json_path = run_dir.join("run.json");
    let run_json_bytes = std::fs::read(&run_json_path).map_err(|e| Virage072ParseError::Io {
        path: run_json_path.clone(),
        message: e.to_string(),
    })?;
    let frames_path = run_dir.join("frames.csv");
    let frames_text = std::fs::read(&frames_path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    parse_virage072_run_json(
        &String::from_utf8_lossy(&run_json_bytes),
        frames_text.as_deref(),
    )
}

// ---------------------------------------------------------------------
// Telemetry envelope converter
// ---------------------------------------------------------------------

/// Non-ranking telemetry envelope for one pinned VIrage v0.7.2 run.
/// `ranking_eligible` is always `false`. VIrage numbers describe a
/// camera scene under a pinned tool and track, so they never enter
/// FairBench ranking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredEnvelope {
    pub engine: String,
    pub source: String,
    pub virage_version: String,
    pub track_sha256: String,
    pub status: Virage072Status,
    pub ranking_eligible: bool,
    #[serde(default)]
    pub passes: Vec<Virage072Pass>,
    pub frames_summary: Option<Virage072FramesSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Virage072Failure>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Virage072ConvertError {
    Pin(ViragePinError),
    IncompatiblePin(ViragePinError),
    UnsupportedVersion { expected: String, actual: String },
    TrackShaMismatch { expected: String, actual: String },
}

impl std::fmt::Display for Virage072ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pin(e) => write!(f, "{e}"),
            Self::IncompatiblePin(e) => write!(f, "VIrage pin incompatible with expected pin: {e}"),
            Self::UnsupportedVersion { expected, actual } => {
                write!(
                    f,
                    "VIrage v0.7.2 converter refuses version {actual:?} (expected {expected})"
                )
            }
            Self::TrackShaMismatch { expected, actual } => write!(
                f,
                "VIrage run track sha256 mismatch: expected {expected}, actual {actual}"
            ),
        }
    }
}

impl std::error::Error for Virage072ConvertError {}

impl From<ViragePinError> for Virage072ConvertError {
    fn from(e: ViragePinError) -> Self {
        Self::Pin(e)
    }
}

/// Convert a parsed v0.7.2 run into the telemetry envelope.
///
/// Refuses when the pin is invalid, when the pin is incompatible with
/// `expected_pin`, when the pin version is not 0.7.2, or when the run
/// track sha256 is present and differs from the pin track sha256.
pub fn convert_virage072_run(
    run: &Virage072Run,
    pin: &ViragePin,
    expected_pin: Option<&ViragePin>,
) -> Result<ScoredEnvelope, Virage072ConvertError> {
    pin.validate()?;
    if let Some(expected) = expected_pin {
        pin.check_compatible_with(expected)
            .map_err(Virage072ConvertError::IncompatiblePin)?;
    }
    require_pinned_version(&pin.version).map_err(|actual| {
        Virage072ConvertError::UnsupportedVersion {
            expected: VIRAGE072_PINNED_VERSION.to_string(),
            actual,
        }
    })?;

    let pin_track =
        normalize_sha256_hex(&pin.track_sha256).unwrap_or_else(|| pin.track_sha256.clone());
    let run_track = run
        .track_sha256
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let track_sha256 = match run_track {
        Some(raw) => {
            let normalized = normalize_sha256_hex(raw);
            match &normalized {
                Some(n) if *n == pin_track => n.clone(),
                _ => {
                    return Err(Virage072ConvertError::TrackShaMismatch {
                        expected: pin_track,
                        actual: normalized.unwrap_or_else(|| raw.to_string()),
                    });
                }
            }
        }
        None => pin_track,
    };

    Ok(ScoredEnvelope {
        engine: VIRAGE072_ENGINE.to_string(),
        source: VIRAGE072_SOURCE.to_string(),
        virage_version: pin.version.trim().to_string(),
        track_sha256,
        status: run.status.clone(),
        ranking_eligible: false,
        passes: run.passes.clone(),
        frames_summary: run.frames_summary.clone(),
        track_name: run.track_name.clone(),
        failure: run.failure.clone(),
    })
}
