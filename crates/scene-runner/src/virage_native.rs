// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Rust VIrage v0.7.3 `virage.dll` runner.
//!
//! Replaces `virage.exe` / `sample-load.ps1` / `LoadMonitor` so Freecam runs:
//! - have ZERO idle-CPU / background CPU-GPU preflight or WMI perf-counter crashes;
//! - never emit `host_busy` or `contaminated` from background desktop activity;
//! - support EVERY GTA 6 port CLI (`--execute`, `--console`, bare `run <game>` for
//!   XEL/XCL, etc.) by probing `<exe> run --help` once per binary;
//! - manage a full Windows Job Object process tree and inject `virage.dll` safely
//!   into every child host process executing the title's code (including XEL/XCL
//!   child hosts and launcher-spawned engines) without double-injecting or
//!   mutating the user's port directory.
//!
//! Outputs exact VIrage schema-2 `run.json` and `frames.csv` documents so all
//! downstream parsers, audits, bundles, and `activity-bot` ingestion stay 1:1.
//!
//! Portions of the track-CSV parsing, flight-recording, and DLL-injection
//! runner logic are ported from `VIrage-bench/VIrage` v0.7.3
//! (<https://github.com/VIrage-bench/VIrage>, `GPL-3.0-or-later`).
//! Modifications and Rust implementation Copyright (C) 2026 DatUub.

use crate::adapter::{detect_family, PortFamily};
use crate::virage072::VIRAGE_0_7_3_TRACK_SHA256;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const HOOK_TIMEOUT_SECS: u64 = 90;
const XEL_PREPARE_EXTRA_SECS: u64 = 3 * 3600;
const XEL_STOP_GRACE_SECS: u64 = 20;
const PASS_TRANSITION_SECS: u64 = 120;
const FRAME_STALL_SECS: u64 = 12;
const DEFAULT_ENV_PREFIXES: &[&str] = &["VICTORY_", "KELVAROQ_", "LARP_"];
const PATH_COLUMNS: &str = "seconds,x,y,z,pitch_deg,yaw_deg";

const EXPECTED_PASS_EVENTS: &[(&str, &str)] = &[
    ("setup", "teleport"),
    ("phase", "warmup"),
    ("phase", "flight"),
    ("checkpoint", "quarter"),
    ("checkpoint", "half"),
    ("checkpoint", "three_quarters"),
    ("finish", "flyover"),
];

fn flight_weather_hash(name: &str) -> u32 {
    match name {
        "sunny" => 0x614A_1F91,
        "overcast" => 0xBB89_8D2D,
        "fog" => 0xD61B_DE01,
        _ => 0,
    }
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn sha256_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn qpc_now_ns() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
        let mut count = 0i64;
        let mut freq = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut count);
            let _ = QueryPerformanceFrequency(&mut freq);
        }
        if count > 0 && freq > 0 {
            return ((count as u128) * 1_000_000_000u128 / (freq as u128)) as u64;
        }
    }
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

// ---------------------------------------------------------------------
// Track loader (1:1 with virage/track_config.py)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct TrackPass {
    pub track: String,
    pub track_sha256: String,
    pub part: Option<String>,
    pub part_sha256: Option<String>,
    pub pass_name: String,
    pub port_environment: BTreeMap<String, String>,
    pub densities: BTreeMap<String, f64>,
    pub seconds: u64,
    pub requested_speed_mps: Option<f64>,
    pub anchor: Option<[f64; 3]>,
    pub anchor_radius: f64,
    pub flight_start: [f64; 3],
    pub flight_via: Vec<[f64; 3]>,
    pub flight_end: [f64; 3],
    pub flight_path: Option<Vec<[f64; 6]>>,
    pub flight_step_ms: u64,
    pub flight_hour: i64,
    pub flight_hour_after_half: Option<i64>,
    pub flight_weather: Option<String>,
    pub flight_weather_after_half: Option<String>,
    pub flight_hour_changes: Vec<(f64, i64)>,
    pub camera_nudge_s: Option<f64>,
    pub flight_trace: bool,
}

fn as_f64(v: &toml::Value, label: &str) -> Result<f64, String> {
    let n = match v {
        toml::Value::Integer(i) => *i as f64,
        toml::Value::Float(f) => *f,
        _ => return Err(format!("{label} must be a number")),
    };
    if !n.is_finite() {
        return Err(format!("{label} must be finite"));
    }
    Ok(n)
}

fn as_i64(v: &toml::Value, label: &str) -> Result<i64, String> {
    v.as_integer()
        .ok_or_else(|| format!("{label} must be an integer"))
}

fn parse_point(v: &toml::Value, label: &str) -> Result<[f64; 3], String> {
    let arr = v
        .as_array()
        .ok_or_else(|| format!("{label} must be a 3-element array"))?;
    if arr.len() != 3 {
        return Err(format!("{label} must contain three coordinates"));
    }
    let pt = [as_f64(&arr[0], label)?, as_f64(&arr[1], label)?, as_f64(&arr[2], label)?];
    if pt.iter().all(|c| *c == 0.0) {
        return Err(format!("{label} must be non-zero world coordinates"));
    }
    Ok(pt)
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn camera_path_csv(samples: &[[f64; 6]]) -> Vec<u8> {
    let mut out = String::from(PATH_COLUMNS);
    out.push('\n');
    for s in samples {
        out.push_str(&format!(
            "{},{},{},{},{},{}\n",
            s[0], s[1], s[2], s[3], s[4], s[5]
        ));
    }
    out.into_bytes()
}

fn include_path(parent: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains('\\') {
        return Err("Paths in a track must be relative, with forward slashes".into());
    }
    let base = parent.parent().unwrap_or_else(|| Path::new("."));
    let mut candidate = base.join(name);
    if candidate.extension().is_none() {
        candidate.set_extension("toml");
    }
    if !candidate.is_file() {
        return Err(format!("Track include not found: {}", candidate.display()));
    }
    fs::canonicalize(&candidate).map_err(|e| format!("{}: {e}", candidate.display()))
}

fn parse_environment(table: Option<&toml::value::Table>) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let Some(tbl) = table else {
        return Ok(out);
    };
    const RESERVED: &[&str] = &[
        "VICTORY_GAME_DIR",
        "VICTORY_DATA_DIR",
        "VICTORY_LOAD_DLLS",
        "VICTORY_CACHE_DIR",
        "VICTORY_CONTROLS",
        "VICTORY_KEYS",
        "VICTORY_KEYS_FROM",
        "VICTORY_KEYS_FILE",
        "VICTORY_INPUT_REPLAY",
    ];
    for (k, v) in tbl {
        let up = k.to_ascii_uppercase();
        if RESERVED.contains(&up.as_str()) || up.starts_with("BENCHMARK_") {
            return Err(format!("Reserved track environment variable: {k}"));
        }
        let s = v
            .as_str()
            .ok_or_else(|| format!("Track environment variable {k} must be a string"))?;
        out.insert(k.clone(), s.to_string());
    }
    Ok(out)
}

/// Resolve a track name (e.g. `"virage-reference"` or `"zones/jason-house"`) or path
/// relative to `tools_root/tracks/`.
pub fn resolve_track_path(tools_root: &Path, track: &str) -> Result<PathBuf, String> {
    let p = Path::new(track);
    if p.is_file() {
        return Ok(p.to_path_buf());
    }
    let tracks_dir = tools_root.join("tracks");
    let mut cand = tracks_dir.join(track);
    if cand.extension().is_none() {
        cand.set_extension("toml");
    }
    if cand.is_file() {
        return Ok(cand);
    }
    let zone_cand = tracks_dir.join("zones").join(if p.extension().is_none() {
        format!("{track}.toml")
    } else {
        track.to_string()
    });
    if zone_cand.is_file() {
        return Ok(zone_cand);
    }
    Err(format!(
        "Track '{track}' not found under {}",
        tracks_dir.display()
    ))
}

/// Parse a VIrage single or composite TOML track, producing the exact upstream
/// `track_sha256` hash (`2bac4a40...` for `virage-reference.toml`).
pub fn parse_virage_track(path: &Path) -> Result<Vec<TrackPass>, String> {
    parse_virage_track_inner(path, &toml::value::Table::new(), &[])
}

fn parse_virage_track_inner(
    path: &Path,
    outer_override: &toml::value::Table,
    stack: &[PathBuf],
) -> Result<Vec<TrackPass>, String> {
    let canon = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if stack.contains(&canon) {
        return Err(format!("Track includes itself: {}", canon.display()));
    }
    let raw = fs::read(&canon).map_err(|e| format!("{}: {e}", canon.display()))?;
    let text = std::str::from_utf8(&raw).map_err(|e| format!("{}: {e}", canon.display()))?;
    let root: toml::value::Table =
        toml::from_str(text).map_err(|e| format!("{}: {e}", canon.display()))?;
    let stem = canon
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track")
        .to_string();

    if let Some(includes_val) = root.get("include") {
        let mut combined_override = root
            .get("override")
            .and_then(|v| v.as_table())
            .cloned()
            .unwrap_or_default();
        for (k, v) in outer_override {
            combined_override.insert(k.clone(), v.clone());
        }
        let env = parse_environment(root.get("environment").and_then(|v| v.as_table()))?;
        let includes = includes_val
            .as_array()
            .ok_or("[[include]] must be an array")?;
        let mut next_stack = stack.to_vec();
        next_stack.push(canon.clone());
        let mut passes = Vec::new();
        for entry in includes {
            let tbl = entry
                .as_table()
                .ok_or("[[include]] entry must be a table")?;
            let child_name = tbl
                .get("track")
                .and_then(|v| v.as_str())
                .ok_or("[[include]] missing track name")?;
            let child_path = include_path(&canon, child_name)?;
            let mut found = parse_virage_track_inner(&child_path, &combined_override, &next_stack)?;
            if let Some(wanted_val) = tbl.get("passes") {
                let wanted: BTreeSet<&str> = wanted_val
                    .as_array()
                    .ok_or("include.passes must be an array")?
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect();
                found.retain(|p| wanted.contains(p.pass_name.as_str()));
            }
            for item in &mut found {
                if item.part.is_none() {
                    item.part = Some(item.track.clone());
                    item.part_sha256 = Some(item.track_sha256.clone());
                }
                for (k, v) in &env {
                    item.port_environment.insert(k.clone(), v.clone());
                }
            }
            passes.extend(found);
        }
        if passes.is_empty() {
            return Err(format!("Composite track {} resolved 0 passes", canon.display()));
        }
        // Compute composite hash identically to virage/track_config.py::read_composite.
        let mut hasher = Sha256::new();
        hasher.update(&raw);
        for item in &passes {
            let part = item.part.as_deref().unwrap_or(&item.track);
            let psha = item.part_sha256.as_deref().unwrap_or(&item.track_sha256);
            hasher.update(format!("\n{part}:{psha}").as_bytes());
        }
        let composite_sha = hex::encode(hasher.finalize());
        for item in &mut passes {
            item.track = stem.clone();
            item.track_sha256 = composite_sha.clone();
        }
        return Ok(passes);
    }

    let route = root
        .get("route")
        .and_then(|v| v.as_table())
        .ok_or_else(|| format!("{}: missing [route]", canon.display()))?;
    let mut ov = outer_override.clone();
    let raw_motion = ov
        .remove("motion")
        .and_then(|v| v.as_str().map(str::to_string))
        .or_else(|| route.get("motion").and_then(|v| v.as_str().map(str::to_string)))
        .unwrap_or_else(|| "camera".to_string());
    let legacy_motion = matches!(raw_motion.as_str(), "actor" | "position" | "smooth");
    if !legacy_motion && raw_motion != "camera" {
        return Err(format!("{}: route.motion must be camera", canon.display()));
    }
    let mut step_ms = route
        .get("step_ms")
        .and_then(|v| v.as_integer())
        .unwrap_or(500);
    if legacy_motion && step_ms == 0 {
        step_ms = 500;
    }
    if !(50..=1000).contains(&step_ms) {
        return Err(format!("{}: route.step_ms out of [50, 1000]", canon.display()));
    }

    let (flight_start, flight_end, flight_via, flight_path, path_seconds, route_length) =
        if let Some(path_tbl) = root.get("path").and_then(|v| v.as_table()) {
            let rows = path_tbl
                .get("samples")
                .and_then(|v| v.as_array())
                .ok_or("path.samples must be an array")?;
            let mut samples = Vec::with_capacity(rows.len());
            for row in rows {
                let arr = row.as_array().ok_or("path sample must be a 6-number array")?;
                if arr.len() != 6 {
                    return Err("path sample must contain 6 numbers".into());
                }
                samples.push([
                    as_f64(&arr[0], "sample.t")?,
                    as_f64(&arr[1], "sample.x")?,
                    as_f64(&arr[2], "sample.y")?,
                    as_f64(&arr[3], "sample.z")?,
                    as_f64(&arr[4], "sample.pitch")?,
                    as_f64(&arr[5], "sample.yaw")?,
                ]);
            }
            if samples.len() < 2 {
                return Err("path needs at least 2 samples".into());
            }
            let first = samples[0];
            let last = *samples.last().unwrap();
            let dur = last[0] - first[0];
            let len: f64 = samples
                .windows(2)
                .map(|w| dist3([w[0][1], w[0][2], w[0][3]], [w[1][1], w[1][2], w[1][3]]))
                .sum();
            (
                [first[1], first[2], first[3]],
                [last[1], last[2], last[3]],
                Vec::new(),
                Some(samples),
                Some(dur),
                len,
            )
        } else {
            let start = parse_point(
                route.get("start").ok_or("missing route.start")?,
                "route.start",
            )?;
            let end = parse_point(
                route.get("end").ok_or("missing route.end")?,
                "route.end",
            )?;
            let mut vias = Vec::new();
            if let Some(arr) = route.get("waypoints").and_then(|v| v.as_array()) {
                for v in arr {
                    vias.push(parse_point(v, "route.waypoint")?);
                }
            }
            let mut pts = Vec::with_capacity(vias.len() + 2);
            pts.push(start);
            pts.extend(vias.iter().copied());
            pts.push(end);
            let len: f64 = pts.windows(2).map(|w| dist3(w[0], w[1])).sum();
            (start, end, vias, None, None, len)
        };

    let state = root.get("start_state").and_then(|v| v.as_table());
    let anchor = state
        .and_then(|s| s.get("position"))
        .map(|v| parse_point(v, "start_state.position"))
        .transpose()?;
    let anchor_radius = state
        .and_then(|s| s.get("radius_m"))
        .map(|v| as_f64(v, "start_state.radius_m"))
        .transpose()?
        .unwrap_or(2.0);
    let environment = parse_environment(root.get("environment").and_then(|v| v.as_table()))?;
    let fingerprint = sha256_bytes(&raw);

    let pass_arr = root
        .get("passes")
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("{}: missing [[passes]]", canon.display()))?;
    let mut out = Vec::new();
    for entry_val in pass_arr {
        let mut entry = entry_val
            .as_table()
            .cloned()
            .ok_or("[[passes]] entry must be a table")?;
        for (k, v) in &ov {
            entry.insert(k.clone(), v.clone());
        }
        let pass_name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or("pass missing name")?
            .to_string();
        let (seconds, requested_speed_mps) = if let Some(dur) = path_seconds {
            (dur.round().max(1.0) as u64, None)
        } else if let Some(spd_val) = entry.get("speed_mps") {
            let spd = as_f64(spd_val, "speed_mps")?;
            ((route_length / spd).round().max(1.0) as u64, Some(spd))
        } else {
            let s = entry
                .get("seconds")
                .map(|v| as_i64(v, "seconds"))
                .transpose()?
                .unwrap_or(300);
            (s.max(1) as u64, None)
        };
        let flight_hour = entry
            .get("hour")
            .map(|v| as_i64(v, "hour"))
            .transpose()?
            .unwrap_or(22);
        let flight_hour_after_half = entry
            .get("hour_after_half")
            .map(|v| as_i64(v, "hour_after_half"))
            .transpose()?;
        let flight_weather = entry
            .get("weather")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let flight_weather_after_half = entry
            .get("weather_after_half")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let mut flight_hour_changes = Vec::new();
        if let Some(hc) = entry.get("hour_changes").and_then(|v| v.as_array()) {
            for pair in hc {
                if let Some(arr) = pair.as_array() {
                    if arr.len() == 2 {
                        flight_hour_changes.push((
                            as_f64(&arr[0], "hour_changes.at")?,
                            as_i64(&arr[1], "hour_changes.hour")?,
                        ));
                    }
                }
            }
        }
        let camera_nudge_s = entry
            .get("camera_nudge_s")
            .map(|v| as_f64(v, "camera_nudge_s"))
            .transpose()?;
        let flight_trace = entry
            .get("trace")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut densities = BTreeMap::new();
        for key in ["pedestrian_density", "vehicle_density"] {
            if let Some(v) = entry.get(key) {
                densities.insert(key.to_string(), as_f64(v, key)?);
            }
        }
        out.push(TrackPass {
            track: stem.clone(),
            track_sha256: fingerprint.clone(),
            part: None,
            part_sha256: None,
            pass_name,
            port_environment: environment.clone(),
            densities,
            seconds,
            requested_speed_mps,
            anchor,
            anchor_radius,
            flight_start,
            flight_via: flight_via.clone(),
            flight_end,
            flight_path: flight_path.clone(),
            flight_step_ms: step_ms as u64,
            flight_hour,
            flight_hour_after_half,
            flight_weather,
            flight_weather_after_half,
            flight_hour_changes,
            camera_nudge_s,
            flight_trace,
        });
    }
    Ok(out)
}

fn format_point(pt: [f64; 3]) -> String {
    format!("{} {} {}", pt[0], pt[1], pt[2])
}

fn pass_environment(index: usize, s: &TrackPass, run_dir: &Path) -> Result<Vec<(String, String)>, String> {
    let mut vals = vec![
        ("SCENARIO_SECONDS", s.seconds.to_string()),
        ("FLIGHT_START", format_point(s.flight_start)),
        ("FLIGHT_END", format_point(s.flight_end)),
        ("FLIGHT_TRACE", if s.flight_trace { "1" } else { "0" }.to_string()),
        ("FLIGHT_STATIONARY", "0".to_string()),
        ("FLIGHT_FROM_SPAWN", "0".to_string()),
        ("FLIGHT_INPUT", "0".to_string()),
        ("FLIGHT_INPUT_REPOSITION", "0".to_string()),
        ("FLIGHT_SMOOTH", "1".to_string()),
        ("FLIGHT_ACTOR", "0".to_string()),
        ("FLIGHT_CAMERA", "1".to_string()),
        ("FLIGHT_HOUR", s.flight_hour.to_string()),
        (
            "FLIGHT_HOUR_AFTER_HALF",
            s.flight_hour_after_half.unwrap_or(s.flight_hour).to_string(),
        ),
        (
            "FLIGHT_WEATHER",
            s.flight_weather
                .as_deref()
                .map(flight_weather_hash)
                .unwrap_or(0)
                .to_string(),
        ),
        (
            "FLIGHT_WEATHER_AFTER_HALF",
            s.flight_weather_after_half
                .as_deref()
                .map(flight_weather_hash)
                .unwrap_or(0)
                .to_string(),
        ),
        ("FLIGHT_STEP_MS", s.flight_step_ms.to_string()),
    ];
    if !s.flight_hour_changes.is_empty() {
        let joined = s
            .flight_hour_changes
            .iter()
            .map(|(at, h)| format!("{}:{h}", (*at * 1000.0).round() as i64))
            .collect::<Vec<_>>()
            .join(";");
        vals.push(("FLIGHT_HOUR_CHANGES", joined));
    }
    if let Some(samples) = &s.flight_path {
        let path_file = strip_verbatim_prefix(run_dir.join(format!("p{index}-path.csv")));
        fs::write(&path_file, camera_path_csv(samples)).map_err(|e| e.to_string())?;
        vals.push(("FLIGHT_PATH", path_file.to_string_lossy().into_owned()));
    }
    if !s.flight_via.is_empty() {
        let joined = s
            .flight_via
            .iter()
            .copied()
            .map(format_point)
            .collect::<Vec<_>>()
            .join(";");
        vals.push(("FLIGHT_VIA", joined));
    }
    if let Some(&ped) = s.densities.get("pedestrian_density") {
        vals.push(("FLIGHT_PEDESTRIAN_DENSITY", (ped * 1000.0).round().to_string()));
    }
    if let Some(&veh) = s.densities.get("vehicle_density") {
        vals.push(("FLIGHT_VEHICLE_DENSITY", (veh * 1000.0).round().to_string()));
    }
    Ok(vals
        .into_iter()
        .map(|(k, v)| (format!("BENCHMARK_P{index}_{k}"), v))
        .collect())
}

// ---------------------------------------------------------------------
// Universal port CLI builder (cached `<exe> run --help` probe)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PortCliCaps {
    pub has_execute: bool,
    pub has_console: bool,
}

fn cli_caps_cache() -> &'static Mutex<HashMap<(PathBuf, Option<SystemTime>), PortCliCaps>> {
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, Option<SystemTime>), PortCliCaps>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn probe_port_cli_caps(exe: &Path, family: PortFamily) -> PortCliCaps {
    if matches!(family, PortFamily::Xel | PortFamily::Xcl) {
        return PortCliCaps {
            has_execute: false,
            has_console: false,
        };
    }
    let mtime = fs::metadata(exe).ok().and_then(|m| m.modified().ok());
    let key = (exe.to_path_buf(), mtime);
    if let Ok(guard) = cli_caps_cache().lock() {
        if let Some(caps) = guard.get(&key) {
            return *caps;
        }
    }
    let caps = probe_port_cli_caps_uncached(exe);
    if let Ok(mut guard) = cli_caps_cache().lock() {
        guard.insert(key, caps);
    }
    caps
}

fn probe_port_cli_caps_uncached(exe: &Path) -> PortCliCaps {
    let mut cmd = Command::new(exe);
    cmd.args(["run", "--help"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = cmd.spawn() else {
        return PortCliCaps {
            has_execute: true,
            has_console: true,
        };
    };
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(p) = stdout_pipe {
            let _ = p.take(64 * 1024).read_to_string(&mut s);
        }
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(p) = stderr_pipe {
            let _ = p.take(64 * 1024).read_to_string(&mut s);
        }
        s
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut finished = false;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => {
                finished = true;
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
    }
    let out = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    let combined = format!("{out}\n{err}");
    // If `--help` didn't print a usage block at all, default safely to standard flags.
    let lower = combined.to_ascii_lowercase();
    if !lower.contains("usage") && !lower.contains("options") {
        return PortCliCaps {
            has_execute: true,
            has_console: true,
        };
    }
    PortCliCaps {
        has_execute: combined.contains("--execute"),
        has_console: combined.contains("--console"),
    }
}

/// Build the argv to launch any GTA 6 port executable directly.
/// Returns `(subcommand, args_after_program)`.
pub fn build_universal_port_command(
    exe: &Path,
    game_exe: &Path,
    profile: &str,
    family: PortFamily,
    title_args: &[String],
) -> (String, Vec<String>) {
    let caps = probe_port_cli_caps(exe, family);
    build_universal_port_command_with_caps(game_exe, profile, family, caps, title_args)
}

pub fn build_universal_port_command_with_caps(
    game_exe: &Path,
    profile: &str,
    family: PortFamily,
    caps: PortCliCaps,
    title_args: &[String],
) -> (String, Vec<String>) {
    let mut args = vec!["run".to_string(), game_exe.to_string_lossy().into_owned()];
    if !matches!(family, PortFamily::Xel | PortFamily::Xcl) {
        if caps.has_execute {
            args.push("--execute".to_string());
        }
        if caps.has_console {
            args.push("--console".to_string());
            args.push(profile.to_string());
        }
    }
    if !title_args.is_empty() {
        args.push("--".to_string());
        args.extend(title_args.iter().cloned());
    }
    ("run".to_string(), args)
}

// ---------------------------------------------------------------------
// Runner request / outcome types
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct NativeVirageConfig {
    pub tools_root: PathBuf,
    pub track: String,
    pub executable: PathBuf,
    pub game_exe: PathBuf,
    pub profile: String,
    pub cache_dir: PathBuf,
    pub runs_dir: PathBuf,
    pub title_settings_dir: Option<PathBuf>,
    pub env_prefixes: Vec<String>,
    pub extra_env: Vec<(String, String)>,
    pub remove_env: Vec<String>,
    pub title_args: Vec<String>,
    pub startup_timeout_secs: u64,
    pub mods_dir_fallback: Option<PathBuf>,
    pub use_mods_dir: bool,
    pub no_inject: bool,
    /// Optional explicit directory name under `runs_dir`; if None, generates UTC timestamp + nonce.
    pub run_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeVirageOutcome {
    pub run_dir: PathBuf,
    pub status: String,
    pub exit_code: i32,
    pub track_sha256: String,
    pub injected_pids: Vec<u32>,
    pub reason: Option<String>,
}

// ---------------------------------------------------------------------
// Windows Job Object, PE identity, thread RIP check, DLL injection
// ---------------------------------------------------------------------

fn pe_identity(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 0x40 {
        return None;
    }
    let pe = u32::from_le_bytes([data[0x3C], data[0x3D], data[0x3E], data[0x3F]]) as usize;
    if data.len() < pe.checked_add(0x18 + 0x3C)? || &data[pe..pe + 4] != b"PE\0\0" {
        return None;
    }
    let stamp = u32::from_le_bytes([data[pe + 8], data[pe + 9], data[pe + 10], data[pe + 11]]);
    let size = u32::from_le_bytes([
        data[pe + 0x18 + 0x38],
        data[pe + 0x18 + 0x39],
        data[pe + 0x18 + 0x3A],
        data[pe + 0x18 + 0x3B],
    ]);
    Some((stamp, size))
}

#[cfg(windows)]
mod win_inject {
    use super::pe_identity;
    use std::ffi::c_void;
    use std::path::Path;
    use windows::core::{s, w};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Diagnostics::Debug::{
        GetThreadContext, ReadProcessMemory, WriteProcessMemory, CONTEXT, CONTEXT_CONTROL_AMD64,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
        Thread32First, Thread32Next, MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, QueryInformationJobObject, TerminateJobObject,
        JobObjectBasicProcessIdList, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT,
        MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows::Win32::System::Threading::{
        CreateRemoteThread, GetExitCodeThread, OpenProcess, OpenThread, ResumeThread,
        SuspendThread, TerminateProcess, WaitForSingleObject, PROCESS_CREATE_THREAD,
        PROCESS_QUERY_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_OPERATION, PROCESS_VM_READ,
        PROCESS_VM_WRITE, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
    };

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationThread(
            thread_handle: HANDLE,
            thread_information_class: i32,
            thread_information: *mut c_void,
            thread_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    pub struct JobGuard {
        handle: HANDLE,
    }

    unsafe impl Send for JobGuard {}

    impl JobGuard {
        pub fn new_for_pid(pid: u32) -> Option<Self> {
            unsafe {
                let job = CreateJobObjectW(None, None).ok()?;
                let proc_h =
                    OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_INFORMATION | windows::Win32::System::Threading::PROCESS_SET_QUOTA, false, pid)
                        .ok();
                let Some(proc_h) = proc_h else {
                    let _ = CloseHandle(job);
                    return None;
                };
                let ok = AssignProcessToJobObject(job, proc_h).is_ok();
                let _ = CloseHandle(proc_h);
                if !ok {
                    let _ = CloseHandle(job);
                    return None;
                }
                Some(Self { handle: job })
            }
        }

        pub fn pids(&self) -> Vec<u32> {
            // Buffer fits up to 128 PIDs in the job.
            #[repr(C)]
            struct Buf {
                header: JOBOBJECT_BASIC_PROCESS_ID_LIST,
                extra: [usize; 127],
            }
            unsafe {
                let mut buf: Buf = std::mem::zeroed();
                buf.header.NumberOfAssignedProcesses = 128;
                let ok = QueryInformationJobObject(
                    Some(self.handle),
                    JobObjectBasicProcessIdList,
                    (&mut buf as *mut Buf).cast(),
                    std::mem::size_of::<Buf>() as u32,
                    None,
                )
                .is_ok();
                if !ok {
                    return Vec::new();
                }
                let count = (buf.header.NumberOfProcessIdsInList as usize).min(128);
                let slice =
                    std::slice::from_raw_parts(buf.header.ProcessIdList.as_ptr(), count);
                slice.iter().map(|&p| p as u32).collect()
            }
        }

        pub fn terminate_all(&self) {
            unsafe {
                let _ = TerminateJobObject(self.handle, 1);
            }
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }

    pub fn process_tree_pids(root_pid: u32, job: Option<&JobGuard>) -> Vec<u32> {
        let mut set = std::collections::BTreeSet::new();
        set.insert(root_pid);
        if let Some(j) = job {
            for p in j.pids() {
                if p != 0 {
                    set.insert(p);
                }
            }
        }
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                let mut procs = Vec::new();
                if Process32FirstW(snap, &mut entry).is_ok() {
                    loop {
                        procs.push((entry.th32ProcessID, entry.th32ParentProcessID));
                        if Process32NextW(snap, &mut entry).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snap);
                let mut changed = true;
                while changed {
                    changed = false;
                    for &(pid, ppid) in &procs {
                        if set.contains(&ppid) && set.insert(pid) {
                            changed = true;
                        }
                    }
                }
            }
        }
        set.into_iter().collect()
    }

    pub fn process_alive(pid: u32) -> bool {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) else {
                return false;
            };
            let mut code = 0u32;
            let ok = windows::Win32::System::Threading::GetExitCodeProcess(h, &mut code).is_ok();
            let _ = CloseHandle(h);
            ok && code == 259 // STILL_ACTIVE
        }
    }

    pub fn kill_pid(pid: u32) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }

    pub fn module_loaded(pid: u32, dll_filename_lower: &str) -> bool {
        unsafe {
            let Ok(snap) =
                CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)
            else {
                return false;
            };
            let mut entry = MODULEENTRY32W {
                dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = false;
            if Module32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let end = entry
                        .szModule
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szModule.len());
                    let name = String::from_utf16_lossy(&entry.szModule[..end])
                        .to_ascii_lowercase();
                    if name == dll_filename_lower {
                        found = true;
                        break;
                    }
                    if Module32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    pub fn title_code_running(pid: u32, identity: (u32, u32)) -> bool {
        unsafe {
            let Ok(process) =
                OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid)
            else {
                return false;
            };
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else {
                let _ = CloseHandle(process);
                return false;
            };
            let mut threads = Vec::new();
            let mut te = THREADENTRY32 {
                dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            if Thread32First(snap, &mut te).is_ok() {
                loop {
                    if te.th32OwnerProcessID == pid {
                        threads.push(te.th32ThreadID);
                    }
                    if Thread32Next(snap, &mut te).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);

            let in_title = |addr: usize, seen: &mut std::collections::HashSet<usize>| -> bool {
                if addr == 0 {
                    return false;
                }
                let mut mbi = MEMORY_BASIC_INFORMATION::default();
                let got = VirtualQueryEx(
                    process,
                    Some(addr as *const c_void),
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if got == 0 || mbi.AllocationBase.is_null() {
                    return false;
                }
                let base = mbi.AllocationBase as usize;
                if !seen.insert(base) {
                    return false;
                }
                let mut page = [0u8; 0x1000];
                let mut read = 0usize;
                if ReadProcessMemory(
                    process,
                    mbi.AllocationBase,
                    page.as_mut_ptr().cast(),
                    page.len(),
                    Some(&mut read),
                )
                .is_err()
                {
                    return false;
                }
                pe_identity(&page[..read]) == Some(identity)
            };

            let mut seen = std::collections::HashSet::new();
            for &tid in &threads {
                if let Ok(th) = OpenThread(THREAD_QUERY_INFORMATION, false, tid) {
                    let mut start: *mut c_void = std::ptr::null_mut();
                    let status = NtQueryInformationThread(
                        th,
                        9, // ThreadQuerySetWin32StartAddress
                        (&mut start as *mut *mut c_void).cast(),
                        std::mem::size_of::<*mut c_void>() as u32,
                        std::ptr::null_mut(),
                    );
                    let _ = CloseHandle(th);
                    if status >= 0 && in_title(start as usize, &mut seen) {
                        let _ = CloseHandle(process);
                        return true;
                    }
                }
            }

            // VODKA / LARP-style launchers run title code on their own threads: check live RIP.
            seen.clear();
            for &tid in &threads {
                if let Ok(th) =
                    OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT, false, tid)
                {
                    let mut rip = 0usize;
                    if SuspendThread(th) != u32::MAX {
                        #[repr(C, align(16))]
                        struct AlignedCtx(CONTEXT);
                        let mut ctx: AlignedCtx = std::mem::zeroed();
                        ctx.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                        if GetThreadContext(th, &mut ctx.0).is_ok() {
                            rip = ctx.0.Rip as usize;
                        }
                        let _ = ResumeThread(th);
                    }
                    let _ = CloseHandle(th);
                    if in_title(rip, &mut seen) {
                        let _ = CloseHandle(process);
                        return true;
                    }
                }
            }

            let _ = CloseHandle(process);
            false
        }
    }

    pub fn inject_dll(pid: u32, dll_path: &Path) -> Result<(), String> {
        let mut wide: Vec<u16> = dll_path.to_string_lossy().encode_utf16().collect();
        wide.push(0);
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        unsafe {
            let access = PROCESS_CREATE_THREAD
                | PROCESS_QUERY_INFORMATION
                | PROCESS_VM_OPERATION
                | PROCESS_VM_WRITE
                | PROCESS_VM_READ;
            let process = OpenProcess(access, false, pid)
                .map_err(|e| format!("OpenProcess({pid}): {e}"))?;
            let remote = VirtualAllocEx(
                process,
                None,
                byte_len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if remote.is_null() {
                let _ = CloseHandle(process);
                return Err(format!("VirtualAllocEx({pid}) returned null"));
            }
            if let Err(e) = WriteProcessMemory(
                process,
                remote,
                wide.as_ptr().cast(),
                byte_len,
                None,
            ) {
                let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                let _ = CloseHandle(process);
                return Err(format!("WriteProcessMemory({pid}): {e}"));
            }
            let k32 = match GetModuleHandleW(w!("kernel32.dll")) {
                Ok(h) => h,
                Err(e) => {
                    let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                    let _ = CloseHandle(process);
                    return Err(format!("GetModuleHandleW(kernel32): {e}"));
                }
            };
            let Some(load_lib) = GetProcAddress(k32, s!("LoadLibraryW")) else {
                let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                let _ = CloseHandle(process);
                return Err("GetProcAddress(LoadLibraryW) returned None".into());
            };
            let start_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(load_lib);
            let thread = match CreateRemoteThread(
                process,
                None,
                0,
                Some(start_fn),
                Some(remote),
                0,
                None,
            ) {
                Ok(t) => t,
                Err(e) => {
                    let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                    let _ = CloseHandle(process);
                    return Err(format!("CreateRemoteThread({pid}): {e}"));
                }
            };
            let wait = WaitForSingleObject(thread, 10_000);
            let mut module_lo = 0u32;
            let _ = GetExitCodeThread(thread, &mut module_lo);
            let _ = CloseHandle(thread);
            let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            let _ = CloseHandle(process);
            if wait.0 != 0 {
                return Err(format!("LoadLibraryW did not return in PID {pid}"));
            }
            if module_lo == 0 {
                return Err(format!("LoadLibraryW returned null module in PID {pid}"));
            }
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------
// Frame CSV & pass summary computation (1:1 with virage/record.py)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
struct IntervalSummary {
    swap_chain: String,
    samples: usize,
    fps_mean: f64,
    frametime_p50_ms: f64,
    frametime_p95_ms: f64,
    frametime_p99_ms: f64,
}

fn summarize_intervals(map: &HashMap<String, Vec<f64>>) -> Option<IntervalSummary> {
    let (chain, raw) = map.iter().max_by_key(|(_, v)| v.len())?;
    if raw.is_empty() {
        return None;
    }
    let mut samples = raw.clone();
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let sum: f64 = samples.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        return None;
    }
    let pct = |p: f64| {
        samples[((p * n as f64).ceil() as usize)
            .saturating_sub(1)
            .min(n - 1)]
    };
    Some(IntervalSummary {
        swap_chain: chain.clone(),
        samples: n,
        fps_mean: 1000.0 * (n as f64) / sum,
        frametime_p50_ms: pct(0.50),
        frametime_p95_ms: pct(0.95),
        frametime_p99_ms: pct(0.99),
    })
}

fn pass_windows(entry: &serde_json::Value, end_ns: u64) -> Vec<(String, u64, u64)> {
    let is_flyover = entry["id"]
        .as_str()
        .is_some_and(|s| s.starts_with("flyover-"));
    let mut starts: Vec<(String, u64)> = Vec::new();
    if let Some(events) = entry["events"].as_array() {
        for ev in events {
            let kind = ev["event"].as_str().unwrap_or("");
            let name = ev["name"].as_str().unwrap_or("");
            if (kind == "phase" || kind == "checkpoint") && name != "warmup" {
                if let Some(ts) = event_time_ns(ev) {
                    starts.push((name.to_string(), ts));
                }
            }
        }
    }
    if is_flyover {
        starts = starts
            .into_iter()
            .enumerate()
            .map(|(i, (_, ts))| (format!("flight_{}", i + 1), ts))
            .collect();
    }
    let len = starts.len();
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let next = if i + 1 < len { starts[i + 1].1 } else { end_ns };
        out.push((starts[i].0.clone(), starts[i].1, next));
    }
    out
}

fn event_time_ns(ev: &serde_json::Value) -> Option<u64> {
    let ticks = ev["qpc_ticks"].as_u64()?;
    let hz = ev["qpc_hz"].as_u64()?;
    if ticks == 0 || hz == 0 {
        return None;
    }
    Some(((ticks as u128) * 1_000_000_000u128 / (hz as u128)) as u64)
}

fn compute_capture_summary(
    raw_presents: &Path,
    frames_csv: &Path,
    windows: &[(usize, String, u64, u64)],
) -> Result<Option<(serde_json::Value, HashMap<usize, serde_json::Value>)>, String> {
    if !raw_presents.is_file() || windows.is_empty() {
        return Ok(None);
    }
    let origin = windows[0].2;
    let file = fs::File::open(raw_presents).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let mut out = fs::File::create(frames_csv).map_err(|e| e.to_string())?;
    writeln!(
        out,
        "elapsed_seconds,qpc_ticks,qpc_hz,swap_chain,frametime_ms,pass,phase"
    )
    .map_err(|e| e.to_string())?;

    let mut lines = reader.lines();
    let Some(Ok(header)) = lines.next() else {
        return Ok(None);
    };
    let cols: Vec<String> = header
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let idx_ticks = cols.iter().position(|c| c == "qpc_ticks");
    let idx_hz = cols.iter().position(|c| c == "qpc_hz");
    let idx_chain = cols.iter().position(|c| c == "swap_chain");
    let (Some(it), Some(ih), Some(ic)) = (idx_ticks, idx_hz, idx_chain) else {
        return Ok(None);
    };

    let mut previous: HashMap<String, (u64, (usize, String))> = HashMap::new();
    let mut overall: HashMap<String, Vec<f64>> = HashMap::new();
    let mut per_pass: HashMap<usize, HashMap<String, Vec<f64>>> = HashMap::new();
    let mut per_phase: HashMap<(usize, String), HashMap<String, Vec<f64>>> = HashMap::new();

    for line_res in lines {
        let Ok(line) = line_res else {
            continue;
        };
        let cells: Vec<&str> = line.split(',').collect();
        let (Some(t_s), Some(h_s), Some(c_s)) = (cells.get(it), cells.get(ih), cells.get(ic))
        else {
            continue;
        };
        let (Ok(ticks), Ok(hz)) = (t_s.trim().parse::<u64>(), h_s.trim().parse::<u64>()) else {
            continue;
        };
        let chain = c_s.trim();
        if hz == 0 || chain.is_empty() {
            continue;
        }
        let ts = ((ticks as u128) * 1_000_000_000u128 / (hz as u128)) as u64;
        let found = windows
            .iter()
            .find(|(_, _, begin, end)| ts >= *begin && ts < *end)
            .map(|(pidx, ph, _, _)| (*pidx, ph.clone()));
        let Some((pidx, phase)) = found else {
            previous.remove(chain);
            continue;
        };
        let interval = match previous.get(chain) {
            Some((last_ticks, (last_pidx, last_phase))) if *last_pidx == pidx && ticks > *last_ticks => {
                let iv = ((ticks - last_ticks) as f64) * 1000.0 / (hz as f64);
                overall.entry(chain.to_string()).or_default().push(iv);
                per_pass
                    .entry(pidx)
                    .or_default()
                    .entry(chain.to_string())
                    .or_default()
                    .push(iv);
                if last_phase == &phase {
                    per_phase
                        .entry((pidx, phase.clone()))
                        .or_default()
                        .entry(chain.to_string())
                        .or_default()
                        .push(iv);
                }
                Some(iv)
            }
            _ => None,
        };
        previous.insert(chain.to_string(), (ticks, (pidx, phase.clone())));
        let elapsed = (ts as f64 - origin as f64) / 1e9;
        match interval {
            Some(iv) => writeln!(out, "{elapsed},{ticks},{hz},{chain},{iv},{pidx},{phase}"),
            None => writeln!(out, "{elapsed},{ticks},{hz},{chain},,{pidx},{phase}"),
        }
        .map_err(|e| e.to_string())?;
    }

    let Some(overall_sum) = summarize_intervals(&overall) else {
        return Ok(None);
    };
    let mut pass_summaries = HashMap::new();
    let pass_indices: BTreeSet<usize> = windows.iter().map(|w| w.0).collect();
    for pidx in pass_indices {
        if let Some(p_sum) = per_pass.get(&pidx).and_then(summarize_intervals) {
            let mut val = serde_json::to_value(&p_sum).unwrap();
            let mut phases_obj = serde_json::Map::new();
            for (wi, ph, _, _) in windows {
                if *wi == pidx {
                    let ph_sum = per_phase
                        .get(&(pidx, ph.clone()))
                        .and_then(summarize_intervals)
                        .and_then(|s| serde_json::to_value(s).ok())
                        .unwrap_or(serde_json::Value::Null);
                    phases_obj.insert(ph.clone(), ph_sum);
                }
            }
            val["phases"] = serde_json::Value::Object(phases_obj);
            pass_summaries.insert(pidx, val);
        }
    }
    Ok(Some((serde_json::to_value(overall_sum).unwrap(), pass_summaries)))
}

fn save_report(path: &Path, report: &serde_json::Value) {
    let tmp = path.with_extension("tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(report) {
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

fn expected_events(pass_count: usize) -> Vec<(String, String)> {
    let mut out = vec![("anchor".to_string(), "player".to_string())];
    for idx in 1..=pass_count {
        out.push(("pass".to_string(), idx.to_string()));
        for &(k, n) in EXPECTED_PASS_EVENTS {
            out.push((k.to_string(), n.to_string()));
        }
    }
    out.push(("finish".to_string(), "session".to_string()));
    out
}

fn pass_report_entry(index: usize, s: &TrackPass) -> serde_json::Value {
    let length: f64 = if let Some(samples) = &s.flight_path {
        samples
            .windows(2)
            .map(|w| dist3([w[0][1], w[0][2], w[0][3]], [w[1][1], w[1][2], w[1][3]]))
            .sum()
    } else {
        let mut pts = vec![s.flight_start];
        pts.extend(s.flight_via.iter().copied());
        pts.push(s.flight_end);
        pts.windows(2).map(|w| dist3(w[0], w[1])).sum()
    };
    let mut route = serde_json::json!({
        "start": s.flight_start,
        "end": s.flight_end,
        "hour": s.flight_hour,
        "step_ms": s.flight_step_ms,
        "motion": "camera",
        "target_speed_mps": length / (s.seconds.max(1) as f64),
        "route_tolerance_m": 6,
        "checkpoint_tolerance_m": 2,
    });
    if !s.flight_via.is_empty() {
        route["via"] = serde_json::json!(s.flight_via);
    }
    if let Some(h2) = s.flight_hour_after_half {
        route["hour_after_half"] = serde_json::json!(h2);
    }
    if let Some(w) = &s.flight_weather {
        route["weather"] = serde_json::json!(w);
    }
    if let Some(w2) = &s.flight_weather_after_half {
        route["weather_after_half"] = serde_json::json!(w2);
    }
    if let Some(samples) = &s.flight_path {
        route["path"] = serde_json::json!({
            "sha256": sha256_bytes(&camera_path_csv(samples)),
            "samples": samples.len(),
        });
    }
    let mut entry = serde_json::json!({
        "index": index,
        "name": s.pass_name,
        "id": if s.flight_path.is_some() { "camera-path-v1" } else { "camera-flyover-v1" },
        "requested_seconds": s.seconds,
        "route": route,
        "status": "not_run",
        "events": [],
    });
    if let Some(part) = &s.part {
        entry["part"] = serde_json::json!(part);
    }
    if let Some(psha) = &s.part_sha256 {
        entry["part_sha256"] = serde_json::json!(psha);
    }
    entry
}

fn check_save_failure(log_path: &Path, offset: &mut u64) -> Option<String> {
    let mut f = fs::File::open(log_path).ok()?;
    let len = f.metadata().ok()?.len();
    if len <= *offset {
        return None;
    }
    let read_len = (len - *offset).min(2 * 1024 * 1024);
    f.seek(SeekFrom::Start(*offset)).ok()?;
    let mut buf = Vec::with_capacity(read_len as usize);
    f.take(read_len).read_to_end(&mut buf).ok()?;
    *offset += buf.len() as u64;
    let text = String::from_utf8_lossy(&buf);
    const MARKER: &str = "xgamesave: game save dir=";
    text.lines()
        .find(|line| line.contains(MARKER))
        .map(|line| {
            let idx = line.find(MARKER).unwrap_or(0);
            line[idx..].chars().take(160).collect()
        })
}

fn stage_title_settings(src: &Path, data_dir: &Path, is_xel: bool) -> Result<Option<String>, String> {
    let src_ini = src.join("settings.ini");
    let has_storage = src.join("storage").join("settings").exists();
    if !src_ini.is_file() && !has_storage {
        return Ok(None);
    }
    let title_id = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("7952987A");
    let mut copied = Vec::new();
    let targets: Vec<PathBuf> = if is_xel {
        vec![
            data_dir.join(title_id),
            data_dir.join("RockstarGamesInc.28872443D20A7"),
        ]
    } else {
        vec![data_dir.join(title_id)]
    };
    for dst_root in targets {
        fs::create_dir_all(&dst_root).map_err(|e| e.to_string())?;
        if src_ini.is_file() {
            let dst = dst_root.join("settings.ini");
            fs::copy(&src_ini, &dst).map_err(|e| e.to_string())?;
            if copied.is_empty() {
                copied.push(("settings.ini".to_string(), sha256_file_hex(&dst)?));
            }
        }
    }
    if copied.is_empty() {
        return Ok(None);
    }
    Ok(Some(sha256_bytes(
        serde_json::to_string(&copied).unwrap_or_default().as_bytes(),
    )))
}

fn copy_mods_loader(dll: &Path, mods_dir: &Path) -> Result<(Vec<String>, PathBuf), String> {
    fs::create_dir_all(mods_dir).map_err(|e| e.to_string())?;
    let mut present = Vec::new();
    for entry in fs::read_dir(mods_dir).map_err(|e| e.to_string())?.flatten() {
        present.push(entry.file_name().to_string_lossy().into_owned());
    }
    present.sort();
    let target = mods_dir.join("virage.dll");
    fs::copy(dll, &target).map_err(|e| e.to_string())?;
    Ok((present, target))
}

/// Run a complete VIrage v0.7.3 camera flight natively from Rust using `virage.dll`,
/// with zero idle-CPU / WMI perf-counter checks and universal CLI + child-host injection.
pub fn run_native_virage_flight(
    cfg: &NativeVirageConfig,
    cancel: &Arc<AtomicBool>,
    log: &mut impl FnMut(String),
) -> Result<NativeVirageOutcome, String> {
    let executable = strip_verbatim_prefix(
        fs::canonicalize(&cfg.executable)
            .map_err(|e| format!("executable {}: {e}", cfg.executable.display()))?,
    );
    let game_exe = strip_verbatim_prefix(
        fs::canonicalize(&cfg.game_exe)
            .map_err(|e| format!("game {}: {e}", cfg.game_exe.display()))?,
    );
    let tools_root = strip_verbatim_prefix(cfg.tools_root.clone());
    let cache_dir = strip_verbatim_prefix(cfg.cache_dir.clone());
    let runs_dir = strip_verbatim_prefix(cfg.runs_dir.clone());
    let boot_dll = tools_root.join("tools").join("virage.dll");
    if !boot_dll.is_file() {
        return Err(format!("Missing virage.dll at {}", boot_dll.display()));
    }
    let track_path = resolve_track_path(&tools_root, &cfg.track)?;
    let passes = parse_virage_track(&track_path)?;
    let first = &passes[0];
    let family = detect_family(&executable);
    let is_xel = matches!(family, PortFamily::Xel | PortFamily::Xcl);

    let exe_sha = sha256_file_hex(&executable)?;
    let dll_sha = sha256_file_hex(&boot_dll)?;

    let run_id = cfg.run_id.clone().unwrap_or_else(|| {
        format!(
            "{}-{}",
            Utc::now().format("%Y%m%dT%H%M%SZ"),
            &sha256_bytes(format!("{}-{:?}", std::process::id(), Instant::now()).as_bytes())[..8]
        )
    });
    let run_dir = runs_dir.join(&run_id);
    let metrics_dir = run_dir.join("metrics");
    let data_dir = run_dir.join("data");
    fs::create_dir_all(&metrics_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    log(format!("Run: {}", run_dir.display()));

    let (subcommand, args) =
        build_universal_port_command(&executable, &game_exe, &cfg.profile, family, &cfg.title_args);
    let mut env_prefixes: Vec<String> = DEFAULT_ENV_PREFIXES
        .iter()
        .map(|s| s.to_string())
        .collect();
    for p in &cfg.env_prefixes {
        let norm = if p.ends_with('_') {
            p.to_ascii_uppercase()
        } else {
            format!("{}_", p.to_ascii_uppercase())
        };
        if !env_prefixes.contains(&norm) {
            env_prefixes.push(norm);
        }
    }
    let load_dlls_envs: Vec<String> = env_prefixes
        .iter()
        .map(|p| format!("{p}LOAD_DLLS"))
        .collect();

    let report_path = run_dir.join("run.json");
    let raw_frames = run_dir.join("presents.csv");
    let mut report = serde_json::json!({
        "schema": 2,
        "id": run_id,
        "status": "starting",
        "requested_seconds": passes.iter().map(|p| p.seconds).sum::<u64>(),
        "build": {
            "executable_sha256": exe_sha,
            "victory_sha256": exe_sha,
            "virage_dll_sha256": dll_sha,
        },
        "boot_dll_sha256": dll_sha,
        "frame_source": "virage.dll DXGI Present/Present1 vtable, dominant swap chain",
        "launch": {
            "launcher": "activity-workbench-native",
            "subcommand": subcommand,
            "args": args,
            "title_args": cfg.title_args,
            "load_dlls_env": load_dlls_envs,
            "env_prefix": env_prefixes,
            "inject": !cfg.no_inject && !cfg.use_mods_dir,
        },
        "save_mode": "direct",
        "metrics": { "schema": 1, "directory": "metrics", "clock": "qpc_ns" },
        "track": { "name": first.track, "sha256": first.track_sha256 },
        "scenario": { "expected_anchor": first.anchor, "events": [] },
        "passes": passes.iter().enumerate().map(|(i, p)| pass_report_entry(i + 1, p)).collect::<Vec<_>>(),
    });
    if first.anchor.is_some() {
        report["scenario"]["expected_anchor_radius_m"] = serde_json::json!(first.anchor_radius);
    }
    if let Some(src_settings) = &cfg.title_settings_dir {
        if let Some(tsha) = stage_title_settings(src_settings, &data_dir, is_xel)? {
            report["title_settings_sha256"] = serde_json::json!(tsha);
        }
    }

    let run_dll = run_dir.join("virage.dll");
    fs::copy(&boot_dll, &run_dll).map_err(|e| e.to_string())?;
    let mut added_mod_dll: Option<PathBuf> = None;
    if cfg.use_mods_dir {
        if let Some(mods_dir) = &cfg.mods_dir_fallback {
            let (present, target) = copy_mods_loader(&boot_dll, mods_dir)?;
            report["launch"]["mods_dir"] = serde_json::json!({
                "path": mods_dir.display().to_string(),
                "present": present,
                "added": ["virage.dll"],
            });
            added_mod_dll = Some(target);
        }
    }
    save_report(&report_path, &report);

    for (idx, p) in passes.iter().enumerate() {
        let label = match &p.part {
            Some(part) => format!("{part}/{}", p.pass_name),
            None => p.pass_name.clone(),
        };
        log(format!("Track {}: pass {}/{} {label}", p.track, idx + 1, passes.len()));
    }

    // Build clean child environment.
    let mut cmd = Command::new(&executable);
    cmd.args(&args)
        .current_dir(&run_dir)
        .stdin(Stdio::null());
    for (k, _) in std::env::vars_os() {
        let up = k.to_string_lossy().to_ascii_uppercase();
        if up.starts_with("BENCHMARK_")
            || up.starts_with("BENCHFLIGHT_")
            || up == "RUST_LOG"
            || up == "PSMODULEPATH"
            || up.ends_with("_NO_MODS")
            || up.ends_with("_KEYS_FILE")
            || up.ends_with("_KEYS_FROM")
            || up.ends_with("_INPUT_REPLAY")
            || up.ends_with("_INPUT_SCRIPT")
            || up.ends_with("_PRELOAD")
        {
            cmd.env_remove(k);
        }
    }
    for k in &cfg.remove_env {
        cmd.env_remove(k);
    }
    for (k, v) in &first.port_environment {
        cmd.env(k, v);
    }
    for (k, v) in &cfg.extra_env {
        cmd.env(k, v);
    }
    let game_dir = game_exe.parent().unwrap_or_else(|| Path::new("."));
    cmd.env("BENCHMARK_RUN_DIR", &run_dir)
        .env("BENCHMARK_METRICS_DIR", &metrics_dir)
        .env("BENCHMARK_GAME_EXE", &game_exe)
        .env("BENCHMARK_FRAME_FILE", &raw_frames)
        .env("BENCHMARK_SCENARIO_STARTUP_TIMEOUT", cfg.startup_timeout_secs.to_string())
        .env("BENCHMARK_PASS_COUNT", passes.len().to_string())
        .env("BENCHMARK_CAMERA_ONLY", "1")
        .env("VIRAGE_FLIGHT", "1")
        .env("BENCHMARK_BOOT_FALLBACK", "1");
    for (idx, p) in passes.iter().enumerate() {
        for (k, v) in pass_environment(idx + 1, p, &run_dir)? {
            cmd.env(k, v);
        }
    }
    let xel_stop_file = run_dir.join("xel-stop");
    if is_xel {
        let pfx = if family == PortFamily::Xcl { "XCL_" } else { "XEL_" };
        cmd.env(format!("{pfx}DATA_ROOT"), &data_dir)
            .env(format!("{pfx}DXIL_CACHE"), &cache_dir)
            .env(format!("{pfx}STOP_FILE"), &xel_stop_file);
    }
    for pfx in &env_prefixes {
        cmd.env(format!("{pfx}GAME_DIR"), game_dir)
            .env(format!("{pfx}DATA_DIR"), &data_dir)
            .env(format!("{pfx}CACHE_DIR"), &cache_dir)
            .env(format!("{pfx}CONTROLS"), "keyboard")
            .env(format!("{pfx}KEYS"), "");
    }
    for var in &load_dlls_envs {
        cmd.env(var, &run_dll);
    }
    let _ = fs::write(run_dir.join("flight-input.txt"), b"");
    let log_path = run_dir.join("victory.log");
    let log_file = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let log_file_err = log_file.try_clone().map_err(|e| e.to_string())?;
    cmd.stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_file_err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let mut child: Child = cmd
        .spawn()
        .map_err(|e| format!("Failed launching {}: {e}", executable.display()))?;
    let root_pid = child.id();

    #[cfg(windows)]
    let job = win_inject::JobGuard::new_for_pid(root_pid);
    let mut injected_pids: Vec<u32> = Vec::new();
    let mut known_tree: BTreeSet<u32> = BTreeSet::new();
    known_tree.insert(root_pid);

    let game_identity = fs::File::open(&game_exe)
        .ok()
        .and_then(|mut f| {
            let mut hdr = [0u8; 0x1000];
            let n = f.read(&mut hdr).ok()?;
            pe_identity(&hdr[..n])
        });

    let hook_log = run_dir.join("virage-loaded.txt");
    let event_file = run_dir.join("scenario.jsonl");
    let order = expected_events(passes.len());
    let mut events_seen: Vec<serde_json::Value> = Vec::new();
    let mut current_pass: Option<usize> = None;
    let mut last_event_count = 0usize;
    let mut last_frame_bytes = 0u64;
    let mut last_frame_change = Instant::now();
    let mut save_offset = 0u64;
    let startup_budget = cfg.startup_timeout_secs + if is_xel { XEL_PREPARE_EXTRA_SECS } else { 0 };
    let mut deadline = Instant::now() + Duration::from_secs(startup_budget);
    let mut hook_deadline: Option<Instant> = Some(Instant::now() + Duration::from_secs(HOOK_TIMEOUT_SECS));
    let mut waiting_for = "the game to load".to_string();
    let nudge_s = passes
        .iter()
        .filter_map(|p| p.camera_nudge_s)
        .reduce(f64::min);
    let mut next_nudge: Option<Instant> = None;
    let mut capture_started = false;
    let mut restart_count = 0usize;
    let mut final_failure: Option<(String, String, Option<serde_json::Value>)> = None;
    let mut final_status = "failed".to_string();
    let mut last_inject_scan = Instant::now() - Duration::from_secs(1);

    loop {
        if cancel.load(Ordering::SeqCst) {
            final_status = "cancelled".to_string();
            final_failure = Some(("cancelled".into(), "Interrupted by operator".into(), None));
            break;
        }

        // Track whole process tree & inject virage.dll into any child executing title code.
        #[cfg(windows)]
        if last_inject_scan.elapsed() >= Duration::from_millis(50) {
            last_inject_scan = Instant::now();
            let tree = win_inject::process_tree_pids(root_pid, job.as_ref());
            for pid in tree {
                known_tree.insert(pid);
                if cfg.no_inject || cfg.use_mods_dir || injected_pids.contains(&pid) {
                    continue;
                }
                if win_inject::module_loaded(pid, "virage.dll") {
                    injected_pids.push(pid);
                    continue;
                }
                if let Some(ident) = game_identity {
                    if win_inject::title_code_running(pid, ident) {
                        if win_inject::module_loaded(pid, "virage.dll") {
                            injected_pids.push(pid);
                        } else {
                            match win_inject::inject_dll(pid, &run_dll) {
                                Ok(()) => {
                                    injected_pids.push(pid);
                                    log(format!("Injected virage.dll into PID {pid}"));
                                }
                                Err(e) => {
                                    log(format!("Injection attempt on PID {pid}: {e}"));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Verify hook loaded before HOOK_TIMEOUT_SECS once title starts running (or overall).
        if let Some(hd) = hook_deadline {
            if hook_log.is_file() {
                hook_deadline = None;
            } else if Instant::now() >= hd && !is_xel && child.try_wait().ok().flatten().is_none() {
                // Only fail if no process is still compiling shaders on first run (XEL can compile for hours).
                final_failure = Some((
                    "hook_not_loaded".into(),
                    format!("virage.dll did not load into the port: no virage-loaded.txt after {HOOK_TIMEOUT_SECS} s."),
                    None,
                ));
                break;
            }
        }

        let exited_status = child.try_wait().ok().flatten();
        if event_file.is_file() {
            if let Ok(raw) = fs::read_to_string(&event_file) {
                let complete_text = raw.rfind('\n').map(|i| &raw[..i]).unwrap_or("");
                let lines: Vec<&str> = complete_text.lines().collect();
                // Support scenario restart before first flight (PR #118).
                if lines.len() < last_event_count && !capture_started {
                    events_seen.clear();
                    last_event_count = 0;
                    current_pass = None;
                    restart_count += 1;
                    report["scenario"]["restarts"] = serde_json::json!(restart_count);
                    if let Some(arr) = report["passes"].as_array_mut() {
                        for p in arr.iter_mut() {
                            p["status"] = serde_json::json!("not_run");
                            p["events"] = serde_json::json!([]);
                        }
                    }
                }
                if lines.len() > last_event_count {
                    for line in &lines[last_event_count..] {
                        let Ok(ev) = serde_json::from_str::<serde_json::Value>(line) else {
                            continue;
                        };
                        let kind = ev["event"].as_str().unwrap_or("");
                        let name = ev["name"].as_str().unwrap_or("");
                        let Some(ts) = event_time_ns(&ev) else {
                            final_failure = Some((
                                "scenario_mismatch".into(),
                                "Invalid scenario timestamp".into(),
                                None,
                            ));
                            break;
                        };
                        if kind == "error" {
                            let err_name = name.to_string();
                            events_seen.push(ev.clone());
                            if let Some(cp) = current_pass {
                                if let Some(arr) = report["passes"][cp]["events"].as_array_mut() {
                                    arr.push(ev);
                                }
                            }
                            final_failure = Some((
                                "scenario_error".into(),
                                format!("The flyover failed: {err_name}"),
                                Some(serde_json::json!({ "event": err_name })),
                            ));
                            break;
                        }
                        let expected_pair = if (kind, name) == ("setup", "spawn") {
                            ("setup", "teleport")
                        } else {
                            (kind, name)
                        };
                        if events_seen.len() >= order.len()
                            || (expected_pair.0 != order[events_seen.len()].0
                                || expected_pair.1 != order[events_seen.len()].1)
                        {
                            final_failure = Some((
                                "scenario_mismatch".into(),
                                format!("Unexpected flyover event: {kind}/{name}"),
                                None,
                            ));
                            break;
                        }
                        events_seen.push(ev.clone());
                        report["scenario"]["events"] = serde_json::json!(events_seen);
                        if kind == "pass" {
                            let idx = name.parse::<usize>().unwrap_or(1).saturating_sub(1);
                            current_pass = Some(idx);
                            report["passes"][idx]["status"] = serde_json::json!("running");
                        } else if let Some(cp) = current_pass {
                            if (kind, name) != ("finish", "session") {
                                if let Some(arr) = report["passes"][cp]["events"].as_array_mut() {
                                    arr.push(ev.clone());
                                }
                            }
                        }
                        let label = current_pass
                            .map(|i| format!("pass {}/{} ", i + 1, passes.len()))
                            .unwrap_or_default();
                        log(format!("Flyover: {label}{kind} {name}"));

                        if name == "flight" {
                            if let Some(cp) = current_pass {
                                capture_started = true;
                                report["passes"][cp]["capture_start_qpc_ns"] = serde_json::json!(ts);
                                if report.get("capture_start_qpc_ns").is_none() {
                                    report["capture_start_qpc_ns"] = serde_json::json!(ts);
                                }
                                report["status"] = serde_json::json!("recording");
                                last_frame_change = Instant::now();
                                deadline = Instant::now() + Duration::from_secs(passes[cp].seconds + 15);
                                waiting_for = format!("pass {} to finish", cp + 1);
                            }
                        }
                        if (kind, name) == ("finish", "flyover") {
                            if let Some(cp) = current_pass {
                                report["passes"][cp]["capture_end_qpc_ns"] = serde_json::json!(ts);
                                report["capture_end_qpc_ns"] = serde_json::json!(ts);
                                let wins = pass_windows(&report["passes"][cp], ts);
                                let expected_s =
                                    passes[cp].seconds as f64 / (wins.len().max(1) as f64);
                                let bad_dur = wins.iter().any(|(_, b, e)| {
                                    ((*e as f64 - *b as f64) / 1e9 - expected_s).abs() > 1.5
                                });
                                if bad_dur {
                                    final_failure = Some((
                                        "scenario_mismatch".into(),
                                        format!("Pass {}: phase duration outside tolerance", cp + 1),
                                        None,
                                    ));
                                    break;
                                }
                                report["passes"][cp]["status"] = serde_json::json!("complete");
                                deadline = Instant::now() + Duration::from_secs(PASS_TRANSITION_SECS);
                                waiting_for = if cp + 1 == passes.len() {
                                    "the session to end".to_string()
                                } else {
                                    format!("pass {} to start", cp + 2)
                                };
                            }
                        }
                        if (kind, name) == ("finish", "session") {
                            final_status = "complete".to_string();
                            save_report(&report_path, &report);
                            break;
                        }
                    }
                    last_event_count = lines.len();
                    save_report(&report_path, &report);
                }
            }
        }

        if final_status == "complete" || final_failure.is_some() {
            break;
        }
        if let Some(st) = exited_status {
            let code = st.code().unwrap_or(1);
            final_failure = Some((
                "game_exited".into(),
                format!("Port exited during flyover ({code})"),
                Some(serde_json::json!({ "game_exit_code": code as u32 })),
            ));
            break;
        }
        if let Some(save_err) = check_save_failure(&log_path, &mut save_offset) {
            report["save_failure"] = serde_json::json!(save_err);
            final_failure = Some((
                "save_failed".into(),
                format!("Port could not write a game save ({save_err})"),
                None,
            ));
            break;
        }
        if let Some(ns) = nudge_s {
            if !events_seen.is_empty() {
                let now = Instant::now();
                if next_nudge.is_none() {
                    next_nudge = Some(now + Duration::from_secs_f64(ns));
                } else if now >= next_nudge.unwrap() {
                    let _ = fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(run_dir.join("flight-input.txt"))
                        .and_then(|mut f| f.write_all(b"J 0.150 0.000\nL 0.150 0.150\n"));
                    next_nudge = Some(now + Duration::from_secs_f64(ns));
                }
            }
        }
        if capture_started {
            let cur_bytes = fs::metadata(&raw_frames).map(|m| m.len()).unwrap_or(0);
            if cur_bytes != last_frame_bytes {
                last_frame_bytes = cur_bytes;
                last_frame_change = Instant::now();
            } else if last_frame_change.elapsed() >= Duration::from_secs(FRAME_STALL_SECS) {
                final_failure = Some((
                    "frames_stalled".into(),
                    format!("No frames presented for {FRAME_STALL_SECS} s during flyover"),
                    None,
                ));
                break;
            }
        }
        if Instant::now() >= deadline {
            let code = if capture_started {
                "scenario_timeout"
            } else {
                "startup_timeout"
            };
            final_failure = Some((
                code.into(),
                format!("Flyover timed out waiting for {waiting_for}; see scenario.jsonl and victory.log"),
                None,
            ));
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    // Graceful stop for XEL/XCL, then kill entire Job Object / PPID tree.
    if is_xel {
        let _ = fs::write(&xel_stop_file, b"stop\n");
        let grace = Instant::now() + Duration::from_secs(XEL_STOP_GRACE_SECS);
        while Instant::now() < grace {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    #[cfg(windows)]
    {
        if let Some(j) = &job {
            j.terminate_all();
        }
        for &pid in &known_tree {
            if pid != root_pid && win_inject::process_alive(pid) {
                win_inject::kill_pid(pid);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();

    // Remove temporary mods/virage.dll only after all processes exited.
    if let Some(added_path) = added_mod_dll {
        for attempt in 0..25 {
            match fs::remove_file(&added_path) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) if attempt < 24 => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => {
                    log(format!("Warning: could not remove {}: {e}", added_path.display()));
                    break;
                }
            }
        }
    }

    let stopped_ns = qpc_now_ns();
    if let Some((code, msg, extra)) = &final_failure {
        report["status"] = serde_json::json!(final_status);
        report["reason"] = serde_json::json!(msg);
        let mut fail_obj = extra
            .as_ref()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        fail_obj.insert("code".into(), serde_json::json!(code));
        if let Some(cp) = current_pass {
            fail_obj.insert("pass".into(), serde_json::json!(cp + 1));
        }
        report["failure"] = serde_json::Value::Object(fail_obj);
    } else {
        report["status"] = serde_json::json!(final_status);
    }

    if let Some(arr) = report["passes"].as_array_mut() {
        for p in arr.iter_mut() {
            if p["status"].as_str() == Some("running") {
                p["status"] = serde_json::json!(if final_status == "cancelled" {
                    "cancelled"
                } else {
                    "failed"
                });
                if p.get("capture_start_qpc_ns").is_some() && p.get("capture_end_qpc_ns").is_none() {
                    p["capture_end_qpc_ns"] = serde_json::json!(stopped_ns);
                }
            }
        }
    }

    report["launch"]["process_tree"] = serde_json::json!(known_tree.into_iter().collect::<Vec<_>>());
    report["launch"]["inject_targets"] = serde_json::json!(injected_pids);

    // Aggregate frames.csv across recorded windows.
    let mut windows: Vec<(usize, String, u64, u64)> = Vec::new();
    if let Some(arr) = report["passes"].as_array() {
        for (i, entry) in arr.iter().enumerate() {
            if let Some(end_ns) = entry["capture_end_qpc_ns"].as_u64() {
                for (ph, b, e) in pass_windows(entry, end_ns) {
                    windows.push((i + 1, ph, b, e));
                }
            }
        }
    }
    if !windows.is_empty() {
        let max_end = windows.iter().map(|w| w.3).max().unwrap_or(stopped_ns);
        report["capture_end_qpc_ns"] = serde_json::json!(max_end);
        match compute_capture_summary(&raw_frames, &run_dir.join("frames.csv"), &windows)? {
            Some((mut summary, per_pass)) => {
                let mut finished_means = Vec::new();
                if let Some(arr) = report["passes"].as_array_mut() {
                    for (i, entry) in arr.iter_mut().enumerate() {
                        if let Some(ps) = per_pass.get(&(i + 1)) {
                            if let Some(m) = ps["fps_mean"].as_f64() {
                                finished_means.push(m);
                            }
                            entry["summary"] = ps.clone();
                        }
                    }
                }
                if finished_means.len() == passes.len() {
                    summary["fps_mean_of_passes"] = serde_json::json!(
                        finished_means.iter().sum::<f64>() / finished_means.len() as f64
                    );
                }
                report["summary"] = summary;
            }
            None if final_status == "complete" => {
                final_status = "failed".to_string();
                report["status"] = serde_json::json!("failed");
                report["reason"] =
                    serde_json::json!("The frame producer did not record frame intervals");
                report["failure"] = serde_json::json!({ "code": "frame_data" });
            }
            None => {}
        }
    }

    report["finished_utc"] = serde_json::json!(Utc::now().to_rfc3339());
    save_report(&report_path, &report);
    log(format!("{final_status}: {}", report_path.display()));
    if let Some(r) = report["reason"].as_str() {
        log(r.to_string());
    }

    let exit_code = match final_status.as_str() {
        "complete" => 0,
        "cancelled" => 4,
        _ => 1,
    };
    Ok(NativeVirageOutcome {
        run_dir,
        status: final_status,
        exit_code,
        track_sha256: first.track_sha256.clone(),
        injected_pids,
        reason: report["reason"].as_str().map(str::to_string),
    })
}

/// Convenience helper confirming the bundled `virage-reference.toml` matches the pinned SHA.
pub fn reference_track_matches_pin(tools_root: &Path) -> bool {
    resolve_track_path(tools_root, "virage-reference")
        .ok()
        .and_then(|p| parse_virage_track(&p).ok())
        .and_then(|v| v.first().map(|p| p.track_sha256 == VIRAGE_0_7_3_TRACK_SHA256))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn universal_port_command_omits_execute_and_console_for_xel_and_xcl() {
        let game = Path::new(r"D:\Games\WalkingSimGame\game_scarlett_master.exe");
        let caps = PortCliCaps {
            has_execute: true,
            has_console: true,
        };
        let (sub, args) =
            build_universal_port_command_with_caps(game, "series-s", PortFamily::Xel, caps, &[]);
        assert_eq!(sub, "run");
        assert_eq!(args, vec!["run", game.to_string_lossy().as_ref()]);

        let (_, xcl_args) =
            build_universal_port_command_with_caps(game, "series-x", PortFamily::Xcl, caps, &["-skip".into()]);
        assert_eq!(
            xcl_args,
            vec!["run", game.to_string_lossy().as_ref(), "--", "-skip"]
        );

        let (_, std_args) =
            build_universal_port_command_with_caps(game, "series-s", PortFamily::Vodka, caps, &[]);
        assert_eq!(
            std_args,
            vec!["run", game.to_string_lossy().as_ref(), "--execute", "--console", "series-s"]
        );

        let exec_only = PortCliCaps {
            has_execute: true,
            has_console: false,
        };
        let (_, eo_args) =
            build_universal_port_command_with_caps(game, "series-s", PortFamily::Unknown, exec_only, &[]);
        assert_eq!(
            eo_args,
            vec!["run", game.to_string_lossy().as_ref(), "--execute"]
        );
    }

    #[test]
    fn parse_virage_reference_track_matches_exact_pinned_hash_if_present() {
        let cand = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/real-lab/tequila-local/tools/virage-v0.7.3-win-x64");
        if !cand.join("tracks/virage-reference.toml").is_file() {
            return;
        }
        let passes = parse_virage_track(&cand.join("tracks/virage-reference.toml")).unwrap();
        assert_eq!(passes.len(), 6);
        assert_eq!(passes[0].track_sha256, VIRAGE_0_7_3_TRACK_SHA256);
    }

    #[test]
    fn compute_capture_summary_computes_dominant_chain_and_per_pass_stats() {
        let tmp = tempfile::tempdir().unwrap();
        let raw = tmp.path().join("presents.csv");
        let out = tmp.path().join("frames.csv");
        fs::write(
            &raw,
            "qpc_ticks,qpc_hz,swap_chain\n\
             1000,1000,0xA\n\
             1010,1000,0xA\n\
             1020,1000,0xA\n\
             1030,1000,0xA\n",
        )
        .unwrap();
        let windows = vec![(1usize, "flight".to_string(), 1_000_000_000u64, 1_100_000_000u64)];
        let (summary, per_pass) = compute_capture_summary(&raw, &out, &windows)
            .unwrap()
            .unwrap();
        assert_eq!(summary["samples"], 3);
        assert!((summary["fps_mean"].as_f64().unwrap() - 100.0).abs() < 0.01);
        assert!(per_pass.contains_key(&1));
    }

    #[cfg(windows)]
    #[test]
    fn strip_verbatim_prefix_normalizes_drive_and_unc_paths() {
        assert_eq!(
            strip_verbatim_prefix(PathBuf::from(r"\\?\D:\Games\game.exe")),
            PathBuf::from(r"D:\Games\game.exe")
        );
        assert_eq!(
            strip_verbatim_prefix(PathBuf::from(r"\\?\UNC\srv\share\game.exe")),
            PathBuf::from(r"\\srv\share\game.exe")
        );
        assert_eq!(
            strip_verbatim_prefix(PathBuf::from(r"D:\Games\game.exe")),
            PathBuf::from(r"D:\Games\game.exe")
        );
    }
}
