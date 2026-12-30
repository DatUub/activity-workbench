// SPDX-License-Identifier: GPL-3.0-or-later
//! External, non-ranking VIrage camera flights. FairBench is never a fallback.
use crate::Settings;
use scene_runner::{
    convert_virage_run, parse_virage072_run_dir, sha256_file, virage_0_7_3_pin,
    ScoredEnvelope, VIRAGE_0_7_3_DLL_SHA256, VIRAGE_0_7_3_MANIFEST_SHA256,
    VIRAGE_0_7_3_TRACK_SHA256, VIRAGE_0_7_3_ZIP_SHA256,
};
pub use crate::fairbench_audit::{CacheCleanReport, FlightAuditSummary};
pub use crate::parity_preset::FlightParityMeta;
pub use scene_runner::{NativeVirageConfig, Virage072Status};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

const VERSION_DIR: &str = "virage-v0.7.3-win-x64";
const RELEASE: &str =
    "https://github.com/VIrage-bench/VIrage/releases/download/v0.7.3/virage-v0.7.3-win-x64.zip";
const MANIFEST: &str = VIRAGE_0_7_3_MANIFEST_SHA256;

fn verify(root: &Path) -> Result<(), String> {
    let manifest = root.join("manifest.json");
    if sha256_file(&manifest).as_deref().ok() != Some(MANIFEST) {
        return Err(format!(
            "Unverified VIrage 0.7.3 manifest at {}",
            root.display()
        ));
    }
    let m: serde_json::Value =
        serde_json::from_slice(&fs::read(manifest).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    for (relative, hash) in m["files"].as_object().ok_or("Missing VIrage file list")? {
        if sha256_file(&root.join(relative)).ok().as_deref() != hash.as_str() {
            return Err(format!(
                "Missing or modified VIrage file {relative} in {}",
                root.display()
            ));
        }
    }
    Ok(())
}

fn install(
    home: &Path,
    allow_download: bool,
    log: &mut impl FnMut(String),
) -> Result<PathBuf, String> {
    let tools = home.join("tools");
    let root = tools.join(VERSION_DIR);
    if !root.exists() {
        if !allow_download {
            return Err("Enable verified tool downloads (accepting the privacy notice), or place VIrage 0.7.3 under tools/virage-v0.7.3-win-x64.".into());
        }
        log("Downloading VIrage 0.7.3 from the upstream release".into());
        fs::create_dir_all(&tools).map_err(|e| e.to_string())?;
        let tmp = tempfile::tempdir_in(&tools).map_err(|e| e.to_string())?;
        let mut zip = crate::runtime::archive(RELEASE, VIRAGE_0_7_3_ZIP_SHA256)?;
        zip.extract(tmp.path()).map_err(|e| e.to_string())?;
        let extracted = tmp.path().join(VERSION_DIR);
        verify(&extracted)?;
        fs::rename(extracted, &root).map_err(|e| e.to_string())?;
    }
    log("Verifying VIrage and all six camera zones".into());
    verify(&root)?;
    Ok(root)
}

pub struct Flight {
    pub native: NativeVirageConfig,
    pub dir: PathBuf,
    pub console: String,
    pub build: String,
    pub parity: FlightParityMeta,
    pub cache_clean: Option<CacheCleanReport>,
    pub mods_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlightPassKind {
    Warmup,
    Measured,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WarmupSummary {
    pub status: String,
    pub zones_completed: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_fps: Option<f64>,
    pub elapsed_secs: u64,
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FlightBuildMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlightResult {
    pub dir: PathBuf,
    pub console: String,
    pub build: String,
    pub envelope: ScoredEnvelope,
    /// Diagnostic from the local build log only. Never part of a receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_error: Option<String>,
    #[serde(default)]
    pub claim: Option<(i64, i64)>,
    #[serde(default)]
    pub sent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warmup: Option<WarmupSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_zip: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_meta: Option<FlightBuildMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parity: Option<FlightParityMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<FlightAuditSummary>,
}

impl FlightResult {
    pub fn complete(&self) -> bool {
        self.envelope.status == Virage072Status::Complete
            && self.envelope.passes.len() == 6
            && self
                .envelope
                .passes
                .iter()
                .all(|p| p.status == Some(Virage072Status::Complete))
            && self
                .envelope
                .frames_summary
                .as_ref()
                .is_some_and(|f| f.count > 0 && f.mean_ms.is_finite() && f.mean_ms > 0.)
    }
    pub fn avg_fps(&self) -> Option<f64> {
        let mean_ms = self.envelope.frames_summary.as_ref()?.mean_ms;
        (mean_ms.is_finite() && mean_ms > 0.0).then_some(1000.0 / mean_ms)
    }
    pub fn low_1pct_fps(&self) -> Option<f64> {
        let vals: Vec<f64> = self
            .envelope
            .passes
            .iter()
            .filter_map(|p| p.low_1pct_avg_fps)
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        if !vals.is_empty() {
            return Some(vals.iter().sum::<f64>() / vals.len() as f64);
        }
        let p99_ms = self.envelope.frames_summary.as_ref()?.p99_ms;
        (p99_ms.is_finite() && p99_ms > 0.0).then_some(1000.0 / p99_ms)
    }
    pub fn save(&self) -> Result<(), String> {
        fs::write(
            self.dir.join("summary.json"),
            serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
    pub fn receipt(&self) -> Option<serde_json::Value> {
        let (claim_id, build_id) = self.claim?;
        if !self.complete()
            || self.envelope.ranking_eligible
            || self.envelope.track_sha256 != VIRAGE_0_7_3_TRACK_SHA256
            || !matches!(
                self.envelope.source.as_str(),
                scene_runner::VIRAGE072_SOURCE | scene_runner::VIRAGE073_SOURCE
            )
            || self.sent
        {
            return None;
        }
        let frames = self.envelope.frames_summary.as_ref()?;
        Some(serde_json::json!({
            "claim_id":claim_id, "build_id":build_id,"console":self.console,
            "source":self.envelope.source,"track_sha256":self.envelope.track_sha256,
            "zones":6,"frames":frames.count,"mean_ms":frames.mean_ms,
            "p95_ms":frames.p95_ms,"p99_ms":frames.p99_ms
        }))
    }
    pub fn label(&self) -> String {
        let count = self
            .envelope
            .passes
            .iter()
            .filter(|p| matches!(p.status, Some(Virage072Status::Complete)))
            .count();
        let detail = if self.complete() {
            format!(
                "{:.2} FPS",
                1000.0 / self.envelope.frames_summary.as_ref().unwrap().mean_ms
            )
        } else {
            let reason = self
                .envelope
                .failure
                .as_ref()
                .and_then(|f| f.reason.clone().or(f.code.clone()))
                .unwrap_or_default();
            if let Some(code) = &self.gpu_error {
                format!(
                    "The build lost its GPU device ({code}). See victory.log in the flight folder."
                )
            } else if let Some((exit, zone)) = self.envelope.failure.as_ref()
                .and_then(|f| Some((f.game_exit_code?, f.pass)))
            {
                let location = zone.filter(|n| (1..=6).contains(n))
                    .map(|n| format!(" in zone {n}")).unwrap_or_default();
                let diagnosis = if exit == 0xC0000005 { " (access violation)" } else { "" };
                format!("{} exited{location} with 0x{exit:08X}{diagnosis}. See victory.log.", self.build)
            } else if reason.trim().is_empty() {
                "See run.json and victory.log in the flight folder.".to_owned()
            } else {
                reason
            }
        };
        let pass_tag = if self.warmup.is_some() {
            "2-pass / "
        } else {
            ""
        };
        format!(
            "{} / Series {} / {pass_tag}{} / {count} of 6 zones / {detail}",
            self.build,
            self.console,
            self.envelope.status.as_str()
        )
    }
}

pub fn flights(home: &Path) -> Vec<FlightResult> {
    let mut out = Vec::new();
    if let Ok(items) = fs::read_dir(home.join("flights")) {
        for entry in items.flatten() {
            let path = entry.path().join("summary.json");
            if let Some(mut flight) = fs::read(&path)
                .ok()
                .and_then(|data| serde_json::from_slice::<FlightResult>(&data).ok())
            {
                flight.dir = entry.path();
                out.push(flight);
            }
        }
    }
    out.sort_by(|a, b| b.dir.cmp(&a.dir));
    out
}

fn gpu_device_error(log: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(log).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(1024 * 1024);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.take(1024 * 1024).read_to_end(&mut tail).ok()?;
    let text = String::from_utf8_lossy(&tail).to_ascii_uppercase();
    ["0x887A0006", "0x887A0007", "0x887A0005"]
        .into_iter()
        .find(|code| text.contains(&code.to_ascii_uppercase()))
        .map(str::to_owned)
}

fn is_process_running_by_image(exe: &Path) -> bool {
    let Some(image_name) = exe.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    if image_name.trim().is_empty() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let output = std::process::Command::new(crate::windows_system32_binary("tasklist.exe"))
            .creation_flags(0x0800_0000)
            .args([
                "/FI",
                &format!("IMAGENAME eq {image_name}"),
                "/FO",
                "CSV",
                "/NH",
            ])
            .output();
        let Ok(out) = output else {
            return true;
        };
        if !out.status.success() {
            return true;
        }
        let needle = format!("\"{}\"", image_name.to_ascii_lowercase());
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|line| line.trim().to_ascii_lowercase().starts_with(&needle))
    }
    #[cfg(not(windows))]
    {
        let _ = image_name;
        false
    }
}

fn recover_stale_virage_plugin_with_pin(
    mods_dir: &Path,
    exe: &Path,
    pin: &str,
    log: &mut impl FnMut(String),
) -> Result<(), String> {
    let dll = mods_dir.join("virage.dll");
    if !dll.exists() && !dll.is_symlink() {
        return Ok(());
    }
    if dll.is_symlink() || !dll.is_file() {
        return Err(format!(
            "A non-pinned virage.dll entry exists in {}. Remove it manually before starting Freecam.",
            mods_dir.display()
        ));
    }
    if sha256_file(&dll).ok().as_deref() != Some(pin) {
        return Err(format!(
            "A non-pinned virage.dll is already in {}. Refusing to remove it automatically.",
            mods_dir.display()
        ));
    }
    if is_process_running_by_image(exe) {
        return Err(format!(
            "Another flight is active or left a plugin in {}. Close the build and check that folder.",
            mods_dir.display()
        ));
    }
    remove_file_with_retry(&dll).map_err(|e| {
        format!(
            "Could not remove stale pinned virage.dll in {}: {e}",
            mods_dir.display()
        )
    })?;
    log(format!(
        "Recovered stale pinned virage.dll left by an earlier run in {}.",
        mods_dir.display()
    ));
    Ok(())
}

fn recover_stale_virage_plugin(
    mods_dir: &Path,
    exe: &Path,
    log: &mut impl FnMut(String),
) -> Result<(), String> {
    recover_stale_virage_plugin_with_pin(mods_dir, exe, VIRAGE_0_7_3_DLL_SHA256, log)
}

fn remove_file_with_retry(path: &Path) -> std::io::Result<()> {
    for attempt in 0..25 {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 24 => {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

// VIrage attempts to remove its temporary mod before stopping the
// game. Windows can still have it open. After the runner exits, retry
// only the exact file added by this launch, using the trusted command
// path rather than a path supplied by the report.
fn cleanup_loader(mods: &Path, report: &serde_json::Value, pin: &str) -> std::io::Result<()> {
    let history = &report["launch"]["mods_dir"];
    let Some(recorded) = history["path"].as_str() else {
        return Ok(());
    };
    let Some(before) = history["present"].as_array() else {
        return Ok(());
    };
    if Path::new(recorded) != mods
        || before.iter().any(|name| {
            name.as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("virage.dll"))
        })
        || history["added"] != serde_json::json!(["virage.dll"])
    {
        return Ok(());
    }
    let file = mods.join("virage.dll");
    if file.is_symlink() || !file.is_file() || sha256_file(&file)? != pin {
        return Ok(());
    }
    remove_file_with_retry(&file)
}

fn normalize_env_prefix(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('_');
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some(format!("{}_", trimmed.to_ascii_uppercase()))
}

fn push_unique_prefix(out: &mut Vec<String>, raw: &str) {
    if let Some(norm) = normalize_env_prefix(raw) {
        if !out.iter().any(|existing| existing == &norm) {
            out.push(norm);
        }
    }
}

fn sibling_build_info_prefixes(exe: &Path, build: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(dir) = exe.parent() else {
        return out;
    };
    let candidates = [
        dir.join("build-info").join(format!("{build}.json")),
        dir.parent()
            .map(|p| p.join("build-info").join(format!("{build}.json")))
            .unwrap_or_default(),
    ];
    for path in candidates {
        if path.as_os_str().is_empty() || !path.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if let Some(pfx) = val.get("envPrefix").and_then(|v| v.as_str()) {
            push_unique_prefix(&mut out, pfx);
        }
        if let Some(arr) = val.get("prefixes").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(pfx) = item.as_str() {
                    push_unique_prefix(&mut out, pfx);
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

pub const DEFAULT_FREECAM_FPS_CAP: u32 = 240;

/// Build cross-family environment overrides that unlock GTA VI's 30 FPS console
/// cap, disable VSync, and disable frame generation so Freecam measures native FPS.
///
/// NOTE: Delegates to `parity_preset::flight_parity_env_vars` as the single source of truth.
pub fn flight_unlock_env_vars(
    family: scene_runner::PortFamily,
    env_prefixes: &[String],
    fps_cap: u32,
) -> Vec<(String, String)> {
    let Ok(preset) = crate::parity_preset::kit4_preset("series-s") else {
        return Vec::new();
    };
    let (all, _) =
        crate::parity_preset::flight_parity_env_vars(preset, family, env_prefixes, fps_cap);
    all.into_iter()
        .filter(|(k, _)| {
            k.ends_with("FRAME_RATE")
                || k.ends_with("VSYNC")
                || k.ends_with("FRAME_GENERATION")
                || k.ends_with("FRAMEGEN")
                || k.ends_with("MFG_UNLOCKER")
                || k.ends_with("NO_MFG_UNLOCKER")
                || k.ends_with("FRAME_INTERVAL_MS")
                || k.ends_with("FRAME_INTERVAL_US")
                || k.ends_with("TITLE_FPS")
        })
        .collect()
}

pub fn resolve_flight_prefixes(
    exe: &Path,
    build: &str,
    family: scene_runner::PortFamily,
    probe: &scene_runner::PortBinaryProbe,
) -> Vec<String> {
    let mut prefixes = sibling_build_info_prefixes(exe, build);
    for pfx in &probe.env_prefixes {
        push_unique_prefix(&mut prefixes, pfx);
    }
    let stem = build.to_ascii_lowercase();
    for (needle, pfxs) in [
        ("mothercore", &["MOTHERCORE_", "LARP_"][..]),
        ("kelvaroq", &["KELVAROQ_", "VICTORY_"][..]),
        ("tequila", &["LARP_", "TEQUILA_"][..]),
        ("vodka", &["VODKA_", "LARP_"][..]),
        ("clancy", &["CLANCY_", "LARP_"][..]),
        ("dagorhir", &["DAGORHIR_", "LARP_"][..]),
        ("funk", &["FUNK_LARP_", "FUNK_", "LARP_"][..]),
        ("shadder", &["SHADDER_", "LARP_"][..]),
        ("kaixabank", &["KAIXABANK_", "LARP_"][..]),
        ("cnf", &["CNF_", "LARP_"][..]),
        ("vibox", &["VIBOX_", "LARP_"][..]),
        ("legend", &["LEGEND_", "LARP_"][..]),
        ("jaxe", &["JAXE_", "LARP_"][..]),
        ("vesper", &["VESPER_", "LARP_"][..]),
        ("mandy", &["LEONIDA_", "MANDY_", "LARP_"][..]),
        ("leonida", &["LEONIDA_", "MANDY_", "LARP_"][..]),
        ("sixmoon", &["SIXMOON_", "LARP_"][..]),
        ("darner", &["DARNER_", "LARP_"][..]),
        ("minixs", &["MINIXS_", "LARP_"][..]),
        ("allan", &["ALLAN_", "LARP_"][..]),
        ("slaktarnvi", &["SLAKTARNVI_", "LARP_"][..]),
        ("vigilante", &["VIGILANTE_", "LARP_"][..]),
        ("vivid", &["VIVID_", "LARP_"][..]),
        ("longroad", &["LONGROAD_", "LARP_"][..]),
        ("xel", &["XEL_", "XCL_"][..]),
        ("xcl", &["XCL_", "XEL_"][..]),
        ("victory", &["VICTORY_"][..]),
        ("oceandrive", &["VICTORY_"][..]),
        ("ocean-drive", &["VICTORY_"][..]),
        ("vertex", &["VICTORY_"][..]),
        ("vividia", &["VICTORY_"][..]),
        ("revictory", &["VICTORY_"][..]),
        ("revive", &["VICTORY_"][..]),
        ("hyphen", &["VICTORY_"][..]),
        ("qfv", &["VICTORY_"][..]),
        ("victyx", &["VICTORY_"][..]),
        ("bogdy", &["BOGDY_", "VICTORY_"][..]),
    ] {
        if stem == needle || stem.starts_with(&format!("{needle}-")) || stem.starts_with(&format!("{needle}_")) || stem.contains(needle) {
            for pfx in pfxs {
                push_unique_prefix(&mut prefixes, pfx);
            }
        }
    }
    if family != scene_runner::PortFamily::Unknown {
        for pfx in scene_runner::adapter_for_family(family).default_env_prefixes() {
            push_unique_prefix(&mut prefixes, pfx);
        }
    }
    if prefixes.is_empty() {
        push_unique_prefix(&mut prefixes, "LARP_");
        push_unique_prefix(&mut prefixes, "VICTORY_");
    }
    prefixes
}

/// Locate a `shader-replace` directory beside `exe` or up to two parent directories above.
pub fn find_shader_replace_dir(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    for cand in [
        dir.join("shader-replace"),
        dir.parent().map(|p| p.join("shader-replace")).unwrap_or_default(),
        dir.parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("shader-replace"))
            .unwrap_or_default(),
    ] {
        if !cand.as_os_str().is_empty() && cand.is_dir() {
            return Some(cand);
        }
    }
    None
}

fn sanitize_file_token(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['-', '.', '_']);
    if trimmed.is_empty() {
        "build".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// True when the pinned VIrage v0.7.3 tool directory is already present on disk.
pub fn virage_tools_ready(home: &Path) -> bool {
    home.join("tools")
        .join(VERSION_DIR)
        .join("manifest.json")
        .is_file()
}

/// Fast read-only game-folder check for UI preflight (run outside `view()`).
/// Returns a plain-English warning when a replaced `amd_fidelityfx_loader_xbox.dll`
/// (suspected TrueKeys loader) is found.
pub fn check_game_preflight(game_exe: &str) -> Option<String> {
    let trimmed = game_exe.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    let game_dir = path.parent()?;
    if !path.is_file() || !game_dir.is_dir() {
        return None;
    }
    let report = scene_runner::scan_mods_read_only(game_dir, game_dir, None, true);
    if report.suspected_truekeys_loader {
        Some(
            "Game folder amd_fidelityfx_loader_xbox.dll looks replaced (possible TrueKeys loader). Choose a clean GTA VI folder before launching Freecam."
                .to_string(),
        )
    } else if report.truekeys_detected {
        Some(
            "TrueKeys files detected in the game folder. Choose a clean GTA VI folder for accurate results."
                .to_string(),
        )
    } else {
        None
    }
}

/// Fast read-only build executable check for UI preflight (run outside `view()`).
/// Returns `(detected_family_label, warning_message)`.
pub fn check_build_preflight(build_exe: &str) -> (Option<String>, Option<String>) {
    let trimmed = build_exe.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let path = Path::new(trimmed);
    if !path.is_file() {
        return (None, None);
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if scene_runner::is_gui_launcher_exe(path) || stem == "xeleration" {
        return (
            Some("launcher".to_string()),
            Some(format!(
                "{stem}.exe is a GUI launcher, not the port runtime executable. Pick the engine .exe instead (e.g. vodka.exe, tequila.exe, larp.exe, vesper.exe, jaxe.exe)."
            )),
        );
    }
    let family = scene_runner::detect_family(path);
    let label = if family == scene_runner::PortFamily::Unknown {
        (!stem.is_empty()).then_some(stem)
    } else {
        Some(family.as_str().to_string())
    };
    (label, None)
}

/// Read build metadata from `build_ready.json` (walking up to 4 ancestors)
/// and/or `build-info/<stem>.json` beside `exe`.
pub fn detect_build_meta(exe: &Path) -> FlightBuildMeta {
    let mut meta = FlightBuildMeta::default();
    let stem = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    if let (Some(dir), Some(stem)) = (exe.parent(), stem.as_deref()) {
        for cand in [
            dir.join("build-info").join(format!("{stem}.json")),
            dir.parent()
                .map(|p| p.join("build-info").join(format!("{stem}.json")))
                .unwrap_or_default(),
        ] {
            if cand.as_os_str().is_empty() || !cand.is_file() {
                continue;
            }
            if let Ok(val) = fs::read(&cand)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .ok_or(())
            {
                if meta.name.is_none() {
                    meta.name = val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                if meta.commit.is_none() {
                    meta.commit = val
                        .get("commit")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
            }
        }
    }
    if let Some(dir) = exe.parent() {
        for ancestor in dir.ancestors().take(4) {
            let marker = ancestor.join("build_ready.json");
            if !marker.is_file() {
                continue;
            }
            if let Ok(val) = fs::read(&marker)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .ok_or(())
            {
                if meta.name.is_none() {
                    meta.name = val
                        .get("site_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                if meta.commit.is_none() {
                    meta.commit = val
                        .get("commit")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                if meta.tag.is_none() {
                    meta.tag = val
                        .get("tag")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                if meta.repo_url.is_none() {
                    meta.repo_url = val
                        .get("repo_url")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                break;
            }
        }
    }
    if meta.name.is_none() {
        meta.name = stem;
    }
    meta
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for nc in chars.by_ref() {
                if nc.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Pure read-only tail reader extracting the latest `<num> fps` reading from
/// a port's `victory.log` without touching the game process or DXGI.
pub fn parse_live_fps_from_log_tail(log_path: &Path) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(log_path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(16 * 1024);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(16 * 1024).read_to_end(&mut buf).ok()?;
    let text = strip_ansi(&String::from_utf8_lossy(&buf));
    for line in text.lines().rev() {
        let lower = line.to_ascii_lowercase();
        if let Some(pos) = lower.find(" fps") {
            let prefix = lower[..pos].trim_end();
            let token_start = prefix
                .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
                .map(|i| i + 1)
                .unwrap_or(0);
            if let Ok(fps) = prefix[token_start..].parse::<f64>() {
                if fps.is_finite() && (0.5..=2000.0).contains(&fps) {
                    return Some(fps);
                }
            }
        }
    }
    None
}

/// Locate the most recently modified `victory.log` under `run_dir` (depth 2).
pub fn find_active_victory_log(run_dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut visit = |p: PathBuf| {
        if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("victory.log")) && p.is_file() {
            if let Ok(mtime) = p.metadata().and_then(|m| m.modified()) {
                if best.as_ref().is_none_or(|(b, _)| mtime >= *b) {
                    best = Some((mtime, p));
                }
            }
        }
    };
    if let Ok(entries) = fs::read_dir(run_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                visit(p);
            } else if p.is_dir() {
                if let Ok(sub) = fs::read_dir(&p) {
                    for s in sub.flatten() {
                        let sp = s.path();
                        if sp.is_file() {
                            visit(sp);
                        } else if sp.is_dir() {
                            if let Ok(sub2) = fs::read_dir(&sp) {
                                for s2 in sub2.flatten() {
                                    visit(s2.path());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Run FairBench Kit 4 parity, 15-cut, G1–G4/Item5 gate receipt, and crash
/// auditing over the flight's warmup + measured `victory.log` files, writing
/// `fair.json`, `gate_receipt.json`, and optional `crash_report.json` under `flight.dir`.
pub fn finalize_flight_audit(
    flight: &mut FlightResult,
    cache_clean: Option<&CacheCleanReport>,
) -> Result<(), String> {
    let profile = match flight.console.trim().to_ascii_uppercase().as_str() {
        "X" => "series-x",
        _ => "series-s",
    };
    let preset = crate::parity_preset::kit4_preset(profile)?;
    let fps_cap = flight
        .parity
        .as_ref()
        .map(|p| p.fps_cap)
        .unwrap_or(DEFAULT_FREECAM_FPS_CAP);
    let sha = flight
        .parity
        .as_ref()
        .and_then(|p| p.title_settings_sha256.as_deref());
    let switches = flight
        .parity
        .as_ref()
        .map(|p| p.parity_switches)
        .unwrap_or(0);
    let measured_complete = flight.complete();
    let frames_count = flight
        .envelope
        .frames_summary
        .as_ref()
        .map(|f| f.count)
        .unwrap_or(0);
    let run_status_str = match flight.envelope.status {
        Virage072Status::Complete if measured_complete => "COMPLETED",
        Virage072Status::Contaminated => "CONTAMINATED",
        _ => "FAILED",
    };
    let exit_code = flight
        .envelope
        .failure
        .as_ref()
        .and_then(|f| f.game_exit_code)
        .map(|c| c as u32);
    let warmup_log = find_run_file_in(&flight.dir.join("warmup"), "victory.log");
    let measured_log = find_run_file(&flight.dir, "victory.log");
    let summary = crate::fairbench_audit::audit_and_write_flight_receipts(
        &flight.dir,
        preset,
        &flight.console,
        fps_cap,
        measured_complete,
        frames_count,
        run_status_str,
        cache_clean,
        sha,
        switches,
        exit_code,
        flight.gpu_error.as_deref(),
        warmup_log.as_deref(),
        measured_log.as_deref(),
    )?;
    flight.audit = Some(summary);
    Ok(())
}

fn find_run_file_in(root: &Path, filename: &str) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return None;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        let cand = if p.is_dir() { p.join(filename) } else { p };
        if cand
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(filename))
            && cand.is_file()
        {
            return Some(cand);
        }
    }
    None
}

fn find_run_file(flight_dir: &Path, filename: &str) -> Option<PathBuf> {
    for sub in [flight_dir.join("measured"), flight_dir.to_path_buf()] {
        if let Some(cand) = find_run_file_in(&sub, filename) {
            return Some(cand);
        }
    }
    None
}

/// Export a privacy-scrubbed Series S / Series X Freecam result bundle ZIP
/// (`freecam_<build>_series-<s|x>.zip`) usable by Drafts, Import result, and
/// `kit_result::inspect`. Fails closed if any PII remains after scrubbing.
pub fn export_flight_result_bundle(
    flight: &FlightResult,
    pc_info: &crate::telemetry::PcInfo,
    run_code: Option<&str>,
    build_meta: Option<&FlightBuildMeta>,
) -> Result<PathBuf, String> {
    use crate::scrub::{
        entries_to_zip_bytes, scan_payload_for_pii, scrub_pc_info, scrub_text, ScrubbedEntry,
    };
    use std::collections::BTreeMap;
    use std::io::{Read, Seek, SeekFrom, Write};

    let console = match flight.console.trim().to_ascii_uppercase().as_str() {
        "S" => "S",
        "X" => "X",
        other => return Err(format!("Unsupported console for Freecam bundle: {other}")),
    };
    let profile = if console == "S" {
        "series-s"
    } else {
        "series-x"
    };
    let meta = build_meta
        .cloned()
        .or_else(|| flight.build_meta.clone())
        .unwrap_or_else(|| FlightBuildMeta {
            name: Some(flight.build.clone()),
            ..Default::default()
        });
    let frames = flight.envelope.frames_summary.as_ref();
    let mean_ms = frames.map(|f| f.mean_ms).unwrap_or(0.0);
    let avg_fps = flight.avg_fps().unwrap_or(0.0);
    let low_1pct_fps = flight.low_1pct_fps().unwrap_or(0.0);
    let p95_ms = frames.map(|f| f.p95_ms).unwrap_or(0.0);
    let p99_ms = frames.map(|f| f.p99_ms).unwrap_or(0.0);
    let total_frames = frames.map(|f| f.count).unwrap_or(0);
    let complete = flight.complete();
    let overall_status = match flight.envelope.status {
        Virage072Status::Complete if complete => "COMPLETED",
        Virage072Status::Contaminated => "CONTAMINATED",
        _ => "FAILED",
    };
    let build_name = meta.name.as_deref().unwrap_or(&flight.build).to_string();
    let gpu_driver = pc_info
        .extra
        .get("driver_version")
        .or_else(|| pc_info.extra.get("driver"))
        .or_else(|| pc_info.extra.get("gpu_driver"))
        .or_else(|| pc_info.extra.get("gpuDriver"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let manifest_val = serde_json::json!({
        "schema": 1,
        "protocol": "virage-freecam-2pass",
        "kit_standard": "virage-freecam-2pass",
        "engine": "virage",
        "virageVersion": "0.7.3",
        "trackSha256": flight.envelope.track_sha256,
        "profile": profile,
        "console": console,
        "build": build_name,
        "buildName": build_name,
        "commit": meta.commit,
        "commitId": meta.commit,
        "tag": meta.tag,
        "repoUrl": meta.repo_url,
        "gpuName": pc_info.gpu,
        "gpuDriver": gpu_driver,
        "osBuild": pc_info.os,
        "parity": flight.parity,
        "audit": flight.audit,
        "warmup": flight.warmup,
        "passSchedule": [
            { "index": 0, "name": "warmup-6zone", "measured": false },
            { "index": 1, "name": "freecam", "measured": true }
        ]
    });
    let freecam_val = serde_json::json!({
        "protocol": "virage-freecam-2pass",
        "kit_standard": "virage-freecam-2pass",
        "console": console,
        "profile": profile,
        "build": build_name,
        "complete": complete,
        "crashed": !complete,
        "avg_fps": avg_fps,
        "median_fps": avg_fps,
        "low_1pct_fps": low_1pct_fps,
        "mean_ms": mean_ms,
        "median_ms": mean_ms,
        "p95_ms": p95_ms,
        "p99_ms": p99_ms,
        "total_frames": total_frames,
        "parity": flight.parity,
        "audit": flight.audit,
        "warmup": flight.warmup,
        "zones": flight.envelope.passes,
    });
    let openworld_val = serde_json::json!({
        "tag": "openworld",
        "protocol": "virage-freecam-2pass",
        "kit_standard": "virage-freecam-2pass",
        "source": flight.envelope.source,
        "console": console,
        "profile": profile,
        "build": build_name,
        "reached_world": complete,
        "crashed": !complete,
        "avg_fps": avg_fps,
        "median_fps": avg_fps,
        "low_1pct_fps": low_1pct_fps,
        "mean_ms": mean_ms,
        "median_ms": mean_ms,
        "p95_ms": p95_ms,
        "p99_ms": p99_ms,
        "total_frames": total_frames,
        "frame_times": {
            "source": flight.envelope.source,
            "frames": total_frames,
            "avg_fps": avg_fps,
            "mean_ms": mean_ms,
            "median_ms": mean_ms,
            "p95_ms": p95_ms,
            "p99_ms": p99_ms,
        },
        "zones": flight.envelope.passes,
    });
    let site_val = serde_json::json!({
        "console": console,
        "consoleProfile": profile,
        "profile": profile,
        "protocol": "virage-freecam-2pass",
        "kit_standard": "virage-freecam-2pass",
        "build": build_name,
    });
    let run_summary_val = serde_json::json!({
        "protocol": "virage-freecam-2pass",
        "kit_standard": "virage-freecam-2pass",
        "overallStatus": overall_status,
        "console": console,
        "profile": profile,
        "build": build_name,
        "avgFps": avg_fps,
        "low1Fps": low_1pct_fps,
        "p95Ms": p95_ms,
        "p99Ms": p99_ms,
        "totalFrames": total_frames,
        "consoleValuesHeld": flight.audit.as_ref().map(|a| a.console_values_held),
        "parityStatus": flight.audit.as_ref().map(|a| a.parity_status.as_str()),
        "parity": flight.parity,
        "audit": flight.audit,
        "warmup": flight.warmup,
        "zones": flight.envelope.passes,
    });
    let build_info_val = serde_json::json!({
        "name": build_name,
        "source": meta.repo_url,
        "commit": meta.commit,
        "tag": meta.tag,
        "repoUrl": meta.repo_url,
        "console": console,
        "profile": profile,
    });

    let mut files_map: BTreeMap<String, String> = BTreeMap::new();
    let mut entries: Vec<ScrubbedEntry> = Vec::new();
    let push_json = |name: &str,
                     val: serde_json::Value,
                     entries: &mut Vec<ScrubbedEntry>,
                     files_map: &mut BTreeMap<String, String>| {
        let (cleaned, counts) = scrub_pc_info(&val, &[]);
        let text = serde_json::to_string_pretty(&cleaned).unwrap_or_default();
        files_map.insert(name.to_string(), text.clone());
        entries.push(ScrubbedEntry {
            name: name.to_string(),
            counts,
            report: Default::default(),
            text: Some(text.clone()),
            data: text.into_bytes(),
        });
    };

    let mut pc_obj = pc_info.to_value();
    if let Some(map) = pc_obj.as_object_mut() {
        if !pc_info.gpu.trim().is_empty() && !map.contains_key("gpus") {
            let mut gpu_entry = serde_json::Map::new();
            gpu_entry.insert("name".to_string(), serde_json::Value::String(pc_info.gpu.clone()));
            if let Some(drv) = &gpu_driver {
                gpu_entry.insert("driver".to_string(), serde_json::Value::String(drv.clone()));
            }
            map.insert(
                "gpus".to_string(),
                serde_json::Value::Array(vec![serde_json::Value::Object(gpu_entry)]),
            );
        }
        if !pc_info.os.trim().is_empty() && !map.contains_key("windows") {
            map.insert("windows".to_string(), serde_json::Value::String(pc_info.os.clone()));
        }
        if pc_info.ram_mb > 0 && !map.contains_key("ramGb") {
            map.insert(
                "ramGb".to_string(),
                serde_json::json!((pc_info.ram_mb as f64) / 1024.0),
            );
        }
    }
    let (pc_cleaned, pc_counts) = scrub_pc_info(&pc_obj, &[]);
    let pc_text = serde_json::to_string_pretty(&pc_cleaned).unwrap_or_default();
    entries.push(ScrubbedEntry {
        name: "pc-info.json".to_string(),
        counts: pc_counts,
        report: Default::default(),
        text: Some(pc_text.clone()),
        data: pc_text.into_bytes(),
    });
    push_json("manifest.json", manifest_val, &mut entries, &mut files_map);
    push_json("freecam.json", freecam_val, &mut entries, &mut files_map);
    push_json("openworld.json", openworld_val, &mut entries, &mut files_map);
    push_json("site.json", site_val, &mut entries, &mut files_map);
    push_json(
        "run_summary.json",
        run_summary_val,
        &mut entries,
        &mut files_map,
    );
    push_json("build-info.json", build_info_val, &mut entries, &mut files_map);

    if let Some(code) = run_code.map(str::trim).filter(|s| !s.is_empty()) {
        let run_info_val = serde_json::json!({
            "code": code,
            "runCode": code,
            "console": console,
            "protocol": "virage-freecam-2pass",
        });
        push_json("run-info.json", run_info_val, &mut entries, &mut files_map);
    }

    for extra_json in ["fair.json", "gate_receipt.json", "crash_report.json"] {
        let p = flight.dir.join(extra_json);
        if p.is_file() {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    push_json(extra_json, val, &mut entries, &mut files_map);
                }
            }
        }
    }

    for ini_cand in [
        flight
            .dir
            .join("measured")
            .join("title-settings")
            .join(crate::parity_preset::TITLE_ID_DIR)
            .join("settings.ini"),
        flight
            .dir
            .join("title-settings")
            .join(crate::parity_preset::TITLE_ID_DIR)
            .join("settings.ini"),
    ] {
        if ini_cand.is_file() {
            if let Ok(raw) = fs::read_to_string(&ini_cand) {
                let (text, counts) = scrub_text(&raw, &[]);
                files_map.insert("title_settings.ini".to_string(), text.clone());
                entries.push(ScrubbedEntry {
                    name: "title_settings.ini".to_string(),
                    counts,
                    report: Default::default(),
                    text: Some(text.clone()),
                    data: text.into_bytes(),
                });
            }
            break;
        }
    }

    if let Some(run_json_path) = find_run_file(&flight.dir, "run.json") {
        if let Ok(raw) = fs::read_to_string(&run_json_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                push_json("virage_run.json", val, &mut entries, &mut files_map);
            } else {
                let (text, counts) = scrub_text(&raw, &[]);
                files_map.insert("virage_run.json".to_string(), text.clone());
                entries.push(ScrubbedEntry {
                    name: "virage_run.json".to_string(),
                    counts,
                    report: Default::default(),
                    text: Some(text.clone()),
                    data: text.into_bytes(),
                });
            }
        }
    }

    if let Some(log_path) = find_run_file(&flight.dir, "victory.log") {
        if let Ok(mut f) = fs::File::open(&log_path) {
            const TAIL_MAX: u64 = 256 * 1024;
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let _ = f.seek(SeekFrom::Start(len.saturating_sub(TAIL_MAX)));
            let mut tail_bytes = Vec::new();
            if f.take(TAIL_MAX).read_to_end(&mut tail_bytes).is_ok() {
                let raw = strip_ansi(&String::from_utf8_lossy(&tail_bytes));
                let (text, counts) = scrub_text(&raw, &[]);
                files_map.insert("victory_tail.log".to_string(), text.clone());
                entries.push(ScrubbedEntry {
                    name: "victory_tail.log".to_string(),
                    counts,
                    report: Default::default(),
                    text: Some(text.clone()),
                    data: text.into_bytes(),
                });
            }
        }
    }

    let probe = serde_json::json!({
        "pc_info": pc_cleaned,
        "payload": {
            "files": files_map,
        }
    });
    let pii = scan_payload_for_pii(&probe, &[]);
    if !pii.is_empty() {
        return Err(format!(
            "Freecam bundle blocked by PII check: {:?}",
            pii.keys().collect::<Vec<_>>()
        ));
    }

    let zip_bytes = entries_to_zip_bytes(&entries)
        .map_err(|e| format!("Failed packing Freecam bundle ZIP: {e}"))?;
    fs::create_dir_all(&flight.dir).map_err(|e| e.to_string())?;
    let zip_name = format!(
        "freecam_{}_series-{}.zip",
        sanitize_file_token(&flight.build),
        console.to_ascii_lowercase()
    );
    let out_path = flight.dir.join(zip_name);
    let mut tmp = tempfile::NamedTempFile::new_in(&flight.dir).map_err(|e| e.to_string())?;
    tmp.write_all(&zip_bytes).map_err(|e| e.to_string())?;
    tmp.persist(&out_path).map_err(|e| e.error.to_string())?;
    Ok(out_path)
}

impl Flight {
    pub fn allocate_flight_dir(home: &Path) -> Result<PathBuf, String> {
        let dir = home
            .join("flights")
            .join(chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ").to_string());
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    pub fn prepare(
        home: &Path,
        exe: &Path,
        settings: &Settings,
        profile: &str,
        log: &mut impl FnMut(String),
    ) -> Result<Self, String> {
        Self::prepare_for_run(home, exe, settings, profile, false, log)
    }

    pub fn prepare_for_run(
        home: &Path,
        exe: &Path,
        settings: &Settings,
        profile: &str,
        claimed: bool,
        log: &mut impl FnMut(String),
    ) -> Result<Self, String> {
        let dir = home
            .join("flights")
            .join(chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ").to_string());
        Self::prepare_pass_internal(
            home,
            exe,
            settings,
            profile,
            claimed,
            dir,
            None,
            None,
            false,
            log,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_pass_in_dir(
        home: &Path,
        exe: &Path,
        settings: &Settings,
        profile: &str,
        claimed: bool,
        parent_dir: &Path,
        pass_kind: FlightPassKind,
        log: &mut impl FnMut(String),
    ) -> Result<Self, String> {
        let cold_wipe = matches!(pass_kind, FlightPassKind::Warmup);
        Self::prepare_pass_in_dir_with_options(
            home, exe, settings, profile, claimed, parent_dir, pass_kind, None, cold_wipe, log,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_pass_in_dir_with_fps_cap(
        home: &Path,
        exe: &Path,
        settings: &Settings,
        profile: &str,
        claimed: bool,
        parent_dir: &Path,
        pass_kind: FlightPassKind,
        fps_cap: Option<u32>,
        log: &mut impl FnMut(String),
    ) -> Result<Self, String> {
        let cold_wipe = matches!(pass_kind, FlightPassKind::Warmup);
        Self::prepare_pass_in_dir_with_options(
            home, exe, settings, profile, claimed, parent_dir, pass_kind, fps_cap, cold_wipe, log,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_pass_in_dir_with_options(
        home: &Path,
        exe: &Path,
        settings: &Settings,
        profile: &str,
        claimed: bool,
        parent_dir: &Path,
        pass_kind: FlightPassKind,
        fps_cap: Option<u32>,
        cold_cache_wipe: bool,
        log: &mut impl FnMut(String),
    ) -> Result<Self, String> {
        let sub = match pass_kind {
            FlightPassKind::Warmup => parent_dir.join("warmup"),
            FlightPassKind::Measured => parent_dir.join("measured"),
        };
        Self::prepare_pass_internal(
            home,
            exe,
            settings,
            profile,
            claimed,
            sub,
            Some(pass_kind),
            fps_cap,
            cold_cache_wipe,
            log,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_pass_internal(
        home: &Path,
        exe: &Path,
        settings: &Settings,
        profile: &str,
        claimed: bool,
        dir: PathBuf,
        pass_kind: Option<FlightPassKind>,
        fps_cap: Option<u32>,
        cold_cache_wipe: bool,
        log: &mut impl FnMut(String),
    ) -> Result<Self, String> {
        let console = match profile {
            "series-s" => "S",
            "series-x" => "X",
            _ => return Err("Choose Series S or X".into()),
        };
        let preset = crate::parity_preset::kit4_preset(profile)?;
        let game = std::path::absolute(settings.game_exe.trim()).map_err(|e| e.to_string())?;
        let exe = std::path::absolute(exe).map_err(|e| e.to_string())?;
        let exe = exe.as_path();
        if !exe.is_file() || !game.is_file() || game == exe {
            return Err("Choose separate game and build executables.".into());
        }
        let build = exe
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or("Invalid build name")?
            .to_ascii_lowercase();
        if scene_runner::is_gui_launcher_exe(exe) || build == "xeleration" {
            return Err(format!(
                "{build}.exe is a GUI launcher, not the port runtime executable. Select the port engine executable instead (e.g., vesper.exe, larp.exe, tequila.exe, jaxe.exe)."
            ));
        }
        let probe = scene_runner::probe_port_binary(exe);
        let family = scene_runner::detect_family_with_probe(exe, &probe);
        let env_prefixes = resolve_flight_prefixes(exe, &build, family, &probe);
        crate::runtime::check_folders(&game, exe, claimed, true, log)?;
        let staged = crate::runtime::prepare_build_runtime(
            home,
            exe,
            settings.tool_downloads_enabled(),
            log,
        )?;
        if staged != exe {
            crate::runtime::check_folders(&game, &staged, claimed, true, log)?;
        }
        let exe = staged;
        let tools = install(home, settings.tool_downloads_enabled(), log)?;
        let cache = home.join("flight-cache").join(format!("{build}-{profile}"));
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let cache_clean = if cold_cache_wipe {
            let rep = crate::fairbench_audit::clear_cold_flight_cache(&cache, false);
            log(format!(
                "Cold cache wipe (build working cache only): cleared {} entries ({} locked)",
                rep.removed_entries, rep.skipped_locked_count
            ));
            Some(rep)
        } else {
            None
        };
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let effective_cap = crate::parity_preset::effective_fps_cap(
            fps_cap.unwrap_or(DEFAULT_FREECAM_FPS_CAP),
        );
        let (title_settings_dir, title_settings_sha, settings_ini_keys) =
            crate::parity_preset::stage_title_settings_dir(&dir, preset, effective_cap)?;

        // Never mutate the user's original directory with mods/virage.dll when direct
        // DLL injection works; only stage mods/ inside our own runtimes/ copy if a port
        // explicitly needs mods-dir early load, and ALWAYS let native runner fall back to
        // CreateRemoteThread(LoadLibraryW) when virage.dll is not yet loaded!
        let is_staged_copy = exe.starts_with(home.join("runtimes"));
        let use_mods_dir = is_staged_copy
            && (matches!(build.as_str(), "mothercore" | "tequila")
                || (probe.supports_mods_dir
                    && !matches!(
                        family,
                        scene_runner::PortFamily::Vodka
                            | scene_runner::PortFamily::Xel
                            | scene_runner::PortFamily::Xcl
                            | scene_runner::PortFamily::Vesper
                    )));
        let mods_dir_fallback = if use_mods_dir {
            fs::create_dir_all(cache.join("pipelines")).map_err(|e| e.to_string())?;
            let folder = exe.parent().unwrap().join("mods");
            fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            recover_stale_virage_plugin(&folder, &exe, log)?;
            Some(folder)
        } else {
            None
        };

        const SANITIZED_PREFIXES: &[&str] = &[
            "BENCHMARK_",
            "BENCH_RUN_CODE",
            "ACTIVITY_",
            "DISCORD_",
            "PYTHON",
            "LARP_",
            "TEQUILA_",
            "VODKA_",
            "MOTHERCORE_",
            "VICTORY_",
            "VICTORYX_",
            "VICTYX_",
            "VIC_",
            "KELVAROQ_",
            "BOGDY_",
            "JAXE_",
            "VESPER_",
            "LEONIDA_",
            "MANDY_",
            "SIXMOON_",
            "SHADDER_",
            "CLANCY_",
            "DAGORHIR_",
            "FUNK_",
            "FUNK_LARP_",
            "KAIXABANK_",
            "CNF_",
            "VIBOX_",
            "LEGEND_",
            "DARNER_",
            "MINIXS_",
            "ALLAN_",
            "SLAKTARNVI_",
            "VIGILANTE_",
            "VIVID_",
            "LONGROAD_",
            "OCEANDRIVE_",
            "VERTEX_",
            "VIVIDIA_",
            "REVIVE_",
            "REVICTORY_",
            "OREO_",
            "AURA_",
            "RAFX_",
            "DXVK_",
            "XEL_",
            "XCL_",
        ];
        let mut remove_env: Vec<String> = Vec::new();
        for (key, _) in std::env::vars_os() {
            let k = key.to_string_lossy().to_ascii_uppercase();
            if SANITIZED_PREFIXES.iter().any(|p| k.starts_with(p))
                || env_prefixes.iter().any(|p| k.starts_with(p))
                || preset
                    .wipe_env_prefixes
                    .iter()
                    .any(|p| k.starts_with(&format!("{p}_")))
            {
                remove_env.push(key.to_string_lossy().into_owned());
            }
        }
        let (mut parity_set, parity_remove) = crate::parity_preset::flight_parity_env_vars(
            preset,
            family,
            &env_prefixes,
            effective_cap,
        );
        // Always pass explicit shader-replace path when present (fixes CNF / Tequila / Vodka with cwd=run).
        if let Some(sr_dir) = find_shader_replace_dir(&exe) {
            let sr_str = sr_dir.to_string_lossy().into_owned();
            parity_set.push(("LARP_SHADER_REPLACE".to_string(), sr_str.clone()));
            for pfx in &env_prefixes {
                parity_set.push((format!("{pfx}SHADER_REPLACE"), sr_str.clone()));
            }
        }
        remove_env.extend(parity_remove);

        let bvh_quality = preset
            .rt_tier
            .get("bvh_quality")
            .cloned()
            .unwrap_or_default();
        let parity = FlightParityMeta {
            preset: crate::parity_preset::PARITY_PRESET_ID.to_string(),
            profile: preset.profile.clone(),
            device_type: preset.device_type.clone(),
            resolution: preset.resolution.clone(),
            upscaler: preset.upscaler.clone(),
            frame_generation: preset.frame_generation,
            fps_cap: effective_cap,
            bvh_quality: bvh_quality.clone(),
            settings_ini_keys,
            parity_switches: parity_set.len(),
            title_settings_sha256: Some(title_settings_sha),
        };
        let native = NativeVirageConfig {
            tools_root: tools,
            track: "virage-reference".into(),
            executable: exe,
            game_exe: game,
            profile: profile.to_string(),
            cache_dir: cache,
            runs_dir: dir.clone(),
            title_settings_dir: Some(title_settings_dir),
            env_prefixes: env_prefixes.clone(),
            extra_env: parity_set,
            remove_env,
            title_args: Vec::new(),
            startup_timeout_secs: 2400,
            mods_dir_fallback,
            use_mods_dir,
            no_inject: false,
            run_id: None,
        };
        let mods_dir = native.mods_dir_fallback.clone();
        log(format!(
            "Applied FairBench kit 4 1:1 {} parity ({} \u{00b7} BVH {} \u{00b7} upscaler off \u{00b7} FG off \u{00b7} {} INI keys \u{00b7} {} switches \u{00b7} FPS unlocked {} cap) for prefixes: {}",
            preset.profile,
            preset.resolution,
            bvh_quality,
            settings_ini_keys,
            parity.parity_switches,
            effective_cap,
            env_prefixes.join(", ")
        ));
        let start_msg = match pass_kind {
            Some(FlightPassKind::Warmup) => format!(
                "Pass 1/2 (Warmup): starting native VIrage 6-zone shader warmup on {build} / Series {console}"
            ),
            Some(FlightPassKind::Measured) => format!(
                "Pass 2/2 (Measured): starting native VIrage 6-zone measured benchmark on {build} / Series {console}"
            ),
            None => format!("Starting native VIrage reference flight on {build} / Series {console}"),
        };
        log(start_msg);
        Ok(Self {
            native,
            dir,
            console: console.into(),
            build,
            parity,
            cache_clean,
            mods_dir,
        })
    }

    /// Execute the native VIrage flight in-process with zero idle-CPU checks.
    pub fn execute(
        &self,
        cancel: &Arc<AtomicBool>,
        log: &mut impl FnMut(String),
    ) -> Result<bool, String> {
        let outcome = scene_runner::run_native_virage_flight(&self.native, cancel, log)?;
        Ok(outcome.exit_code == 0 && outcome.status == "complete")
    }

    pub fn cleanup_after_exit(&self) -> Result<(), String> {
        let Some(mods) = self.native.mods_dir_fallback.as_deref() else {
            return Ok(());
        };
        let file = mods.join("virage.dll");
        if file.is_symlink() || !file.is_file() {
            return Ok(());
        }
        let entries = match fs::read_dir(&self.dir) {
            Ok(it) => it,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        for folder in entries.flatten() {
            let Ok(data) = fs::read(folder.path().join("run.json")) else {
                continue;
            };
            if let Ok(report) = serde_json::from_slice(&data) {
                cleanup_loader(mods, &report, VIRAGE_0_7_3_DLL_SHA256).map_err(|e| {
                    format!(
                        "Could not remove the temporary camera plugin in {}. {e}",
                        mods.display()
                    )
                })?;
            }
        }
        if !file.is_symlink()
            && file.is_file()
            && sha256_file(&file).ok().as_deref() == Some(VIRAGE_0_7_3_DLL_SHA256)
        {
            remove_file_with_retry(&file).map_err(|e| {
                format!(
                    "Could not remove the temporary camera plugin in {}. {e}",
                    mods.display()
                )
            })?;
        }
        Ok(())
    }

    pub fn finish(&self, success: bool) -> Result<FlightResult, String> {
        self.finish_pass(success, true)
    }

    /// Allow single-zone/custom track flights to report exact captured frame stats cleanly.
    pub fn finish_pass(&self, success: bool, save_summary: bool) -> Result<FlightResult, String> {
        let roots: Vec<_> = fs::read_dir(&self.dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("run.json").is_file())
            .collect();
        if roots.len() != 1 {
            return Err(format!(
                "Expected one VIrage report. See {}",
                self.dir.display()
            ));
        }
        let run = parse_virage072_run_dir(&roots[0]).map_err(|e| e.to_string())?;
        let is_reference = self.native.track == "virage-reference";
        if is_reference && run.track_sha256.as_deref() != Some(VIRAGE_0_7_3_TRACK_SHA256) {
            return Err("Missing or incorrect reference track hash".into());
        }
        if run.status == Virage072Status::Complete
            && (!success
                || (is_reference && run.passes.len() != 6)
                || run.passes.is_empty()
                || run
                    .passes
                    .iter()
                    .any(|p| p.status != Some(Virage072Status::Complete))
                || run.frames_summary.is_none())
        {
            return Err(format!(
                "Incomplete VIrage evidence. See {}",
                self.dir.display()
            ));
        }
        let mut pin = virage_0_7_3_pin();
        if !is_reference {
            if let Some(sha) = run.track_sha256.as_deref() {
                if sha.len() == 64 {
                    pin.track_sha256 = sha.to_string();
                }
            }
        }
        let result = FlightResult {
            dir: self.dir.clone(),
            console: self.console.clone(),
            build: self.build.clone(),
            claim: None,
            sent: false,
            warmup: None,
            bundle_zip: None,
            build_meta: None,
            parity: Some(self.parity.clone()),
            audit: None,
            gpu_error: if run.status == Virage072Status::Complete {
                None
            } else {
                gpu_device_error(&roots[0].join("victory.log"))
            },
            envelope: convert_virage_run(&run, &pin, None).map_err(|e| e.to_string())?,
        };
        if save_summary {
            result.save()?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_is_scoped_to_the_known_plugin_and_this_launch() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("virage.dll");
        fs::write(&path, b"verified plugin fixture").unwrap();
        let hash = sha256_file(&path).unwrap();
        let mut report = serde_json::json!({"launch":{"mods_dir":{
            "path":tmp.path(), "present":[], "added":["virage.dll"]
        }}});
        cleanup_loader(tmp.path(), &report, "different").unwrap();
        assert!(path.exists());
        report["launch"]["mods_dir"]["present"] = serde_json::json!(["Virage.DLL"]);
        cleanup_loader(tmp.path(), &report, &hash).unwrap();
        assert!(path.exists());
        report["launch"]["mods_dir"]["present"] = serde_json::json!(["unrelated.dll"]);
        cleanup_loader(tmp.path(), &report, &hash).unwrap();
        assert!(!path.exists());
    }

    fn dummy_native(dir: &Path, mods: Option<PathBuf>) -> NativeVirageConfig {
        NativeVirageConfig {
            tools_root: dir.to_path_buf(),
            track: "virage-reference".into(),
            executable: dir.join("port.exe"),
            game_exe: dir.join("game.exe"),
            profile: "series-s".into(),
            cache_dir: dir.join("cache"),
            runs_dir: dir.to_path_buf(),
            title_settings_dir: None,
            env_prefixes: vec!["LARP_".into()],
            extra_env: Vec::new(),
            remove_env: Vec::new(),
            title_args: Vec::new(),
            startup_timeout_secs: 60,
            mods_dir_fallback: mods,
            use_mods_dir: false,
            no_inject: false,
            run_id: None,
        }
    }

    #[test]
    fn game_exit_names_the_selected_build_and_failing_zone() {
        let tmp = tempfile::tempdir().unwrap();
        let raw = tmp.path().join("raw");
        fs::create_dir(&raw).unwrap();
        let flight = Flight {
            native: dummy_native(tmp.path(), None),
            dir: tmp.path().to_owned(),
            build: "tequila".into(),
            console: "S".into(),
            parity: FlightParityMeta::default(),
            cache_clean: None,
            mods_dir: None,
        };
        for code in [3221225477_i64, -1073741819] {
            let report = serde_json::json!({
                "status":"failed","track_sha256":VIRAGE_0_7_3_TRACK_SHA256,
                "reason":"Victory exited during flyover (3221225477)",
                "failure":{"code":"game_exited","game_exit_code":code,"pass":2}
            });
            fs::write(raw.join("run.json"), report.to_string()).unwrap();
            let label = flight.finish(false).unwrap().label();
            assert!(label.contains("tequila exited in zone 2 with 0xC0000005 (access violation)"), "{label}");
            assert!(!label.contains("Victory"));
        }
    }

    #[test]
    fn device_hang_takes_precedence_over_secondary_error() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("raw");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("run.json"),
            serde_json::json!({
                "status":"failed","track_sha256":VIRAGE_0_7_3_TRACK_SHA256,
                "reason":"Frame capture stalled","failure":{"code":"frames_stalled"}
            })
            .to_string(),
        )
        .unwrap();
        let flight = Flight {
            native: dummy_native(tmp.path(), None),
            dir: tmp.path().to_owned(),
            build: "mothercore".into(),
            console: "S".into(),
            parity: FlightParityMeta::default(),
            cache_clean: None,
            mods_dir: None,
        };
        assert!(flight.finish(false).unwrap().label().contains("stalled"));
        fs::write(
            dir.join("victory.log"),
            b"0x887A0005 device removed: 0x887A0006",
        )
        .unwrap();
        let result = flight.finish(false).unwrap();
        assert!(result.label().contains("0x887A0006"));
        assert_eq!(
            result.envelope.failure.unwrap().reason.as_deref(),
            Some("Frame capture stalled")
        );
    }

    #[test]
    fn cleanup_after_exit_handles_abort_before_run_json() {
        let tmp = tempfile::tempdir().unwrap();
        let mods = tmp.path().join("mods");
        let run_dir = tmp.path().join("flight");
        fs::create_dir_all(&mods).unwrap();
        fs::create_dir_all(&run_dir).unwrap();
        let dll = mods.join("virage.dll");
        let flight = Flight {
            native: dummy_native(&run_dir, Some(mods.clone())),
            dir: run_dir,
            build: "tequila".into(),
            console: "S".into(),
            parity: FlightParityMeta::default(),
            cache_clean: None,
            mods_dir: Some(mods.clone()),
        };

        // Unknown bytes must be left untouched.
        fs::write(&dll, b"not the pinned plugin").unwrap();
        flight.cleanup_after_exit().unwrap();
        assert!(dll.exists());

        // Without run.json, cleanup_after_exit still checks VIRAGE_0_7_3_DLL_SHA256
        // and skips mismatches. Exact-hash removal is covered by cleanup_loader test.
        let mut report = serde_json::json!({"launch":{"mods_dir":{
            "path": &mods, "present":[], "added":["virage.dll"]
        }}});
        let hash = sha256_file(&dll).unwrap();
        cleanup_loader(&mods, &report, &hash).unwrap();
        assert!(!dll.exists());
        report["launch"]["mods_dir"]["present"] = serde_json::json!(["other.dll"]);
        fs::write(&dll, b"not the pinned plugin").unwrap();
        cleanup_loader(&mods, &report, &hash).unwrap();
        assert!(!dll.exists());
    }

    #[test]
    fn stale_virage_plugin_recovery_removes_pinned_only() {
        let tmp = tempfile::tempdir().unwrap();
        let mods = tmp.path().join("mods");
        fs::create_dir_all(&mods).unwrap();
        let dll = mods.join("virage.dll");
        let fake_exe = tmp
            .path()
            .join("activity-workbench-nonexistent-test-99999.exe");

        let mut logs = Vec::new();
        // Absent file is a no-op.
        recover_stale_virage_plugin_with_pin(&mods, &fake_exe, "unused", &mut |l| logs.push(l))
            .unwrap();
        assert!(logs.is_empty());

        // Matching pinned hash when process is not running is auto-removed.
        fs::write(&dll, b"stale pinned fixture").unwrap();
        let pin = sha256_file(&dll).unwrap();
        recover_stale_virage_plugin_with_pin(&mods, &fake_exe, &pin, &mut |l| logs.push(l))
            .unwrap();
        assert!(!dll.exists());
        assert!(logs.iter().any(|l| l.contains("Recovered stale pinned")));

        // Foreign / modified virage.dll must be preserved and return an error.
        fs::write(&dll, b"foreign user mod").unwrap();
        let err =
            recover_stale_virage_plugin_with_pin(&mods, &fake_exe, &pin, &mut |l| logs.push(l))
                .unwrap_err();
        assert!(err.contains("Refusing to remove"), "{err}");
        assert!(dll.exists());
    }

    #[test]
    fn parse_live_fps_from_log_tail_reads_latest_ansi_or_plain_fps() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("victory.log");
        fs::write(
            &log,
            "\x1b[32mINFO\x1b[0m larp_gpu::host: 24.5 fps, 40.8 ms/frame\n\
             \x1b[32mINFO\x1b[0m larp_gpu::host: 31.25 fps, 32.0 ms/frame\n\
             unrelated trailing line\n",
        )
        .unwrap();
        assert_eq!(parse_live_fps_from_log_tail(&log), Some(31.25));
    }

    #[test]
    fn two_pass_warmup_summary_roundtrips_and_legacy_summary_still_loads() {
        let tmp = tempfile::tempdir().unwrap();
        let raw = tmp.path().join("raw");
        fs::create_dir(&raw).unwrap();
        let report = serde_json::json!({
            "status":"complete",
            "track_sha256":VIRAGE_0_7_3_TRACK_SHA256,
            "passes": (1..=6).map(|i| serde_json::json!({"index":i,"part":format!("zone-{i}"),"status":"complete","fps_mean":30.0})).collect::<Vec<_>>()
        });
        fs::write(raw.join("run.json"), report.to_string()).unwrap();
        fs::write(raw.join("frames.csv"), "pass,frametime_ms\n1,33.3\n2,33.4\n").unwrap();
        let flight = Flight {
            native: dummy_native(tmp.path(), None),
            dir: tmp.path().to_owned(),
            build: "vodka".into(),
            console: "S".into(),
            parity: FlightParityMeta::default(),
            cache_clean: None,
            mods_dir: None,
        };
        let mut result = flight.finish(true).unwrap();
        let mut legacy = serde_json::to_value(&result).unwrap();
        legacy.as_object_mut().unwrap().remove("warmup");
        legacy.as_object_mut().unwrap().remove("bundle_zip");
        legacy.as_object_mut().unwrap().remove("build_meta");
        let loaded_legacy: FlightResult = serde_json::from_value(legacy).unwrap();
        assert!(loaded_legacy.warmup.is_none());
        assert!(loaded_legacy.bundle_zip.is_none());
        assert!(loaded_legacy.complete());

        result.warmup = Some(WarmupSummary {
            status: "complete".into(),
            zones_completed: 6,
            avg_fps: Some(29.4),
            elapsed_secs: 420,
            skipped: false,
        });
        result.save().unwrap();
        let reloaded: FlightResult =
            serde_json::from_slice(&fs::read(tmp.path().join("summary.json")).unwrap()).unwrap();
        assert_eq!(reloaded.warmup.as_ref().unwrap().zones_completed, 6);
        assert!(reloaded.label().contains("2-pass"));
    }

    #[test]
    fn export_flight_result_bundle_creates_scrubbed_series_s_and_x_draft_zips() {
        let tmp = tempfile::tempdir().unwrap();
        let pc_info = crate::telemetry::PcInfo {
            gpu: "AMD Radeon RX 9070 XT".into(),
            cpu: "Test CPU".into(),
            ram_mb: 32768,
            vram_mb: 16384,
            os: "Windows 11".into(),
            extra: Default::default(),
        };
        for console in ["S", "X"] {
            let fdir = tmp.path().join(format!("flight-{console}"));
            let measured_raw = fdir.join("measured").join("run-1");
            fs::create_dir_all(&measured_raw).unwrap();
            let report = serde_json::json!({
                "status":"complete",
                "track_sha256":VIRAGE_0_7_3_TRACK_SHA256,
                "path": r"C:\Users\Alice\Games\secret.exe",
                "passes": (1..=6).map(|i| serde_json::json!({"index":i,"part":format!("zone-{i}"),"status":"complete","fps_mean":30.5,"low_1pct_fps":24.2})).collect::<Vec<_>>()
            });
            fs::write(measured_raw.join("run.json"), report.to_string()).unwrap();
            fs::write(
                measured_raw.join("frames.csv"),
                "pass,frametime_ms\n1,32.5\n2,33.0\n3,33.1\n",
            )
            .unwrap();
            fs::write(
                measured_raw.join("victory.log"),
                "INFO boot path=C:\\Users\\Alice\\Downloads\\vodka.exe\nINFO 30.5 fps\n",
            )
            .unwrap();
            let f = Flight {
                native: dummy_native(&fdir.join("measured"), None),
                dir: fdir.join("measured"),
                build: "vodka".into(),
                console: console.into(),
                parity: FlightParityMeta {
                    preset: crate::parity_preset::PARITY_PRESET_ID.into(),
                    profile: if console == "S" { "series-s" } else { "series-x" }.into(),
                    device_type: if console == "S" { "series_s" } else { "series_x" }.into(),
                    resolution: if console == "S" { "1920x1080" } else { "3840x2160" }.into(),
                    upscaler: "off".into(),
                    frame_generation: false,
                    fps_cap: 240,
                    bvh_quality: if console == "S" { "low" } else { "high" }.into(),
                    settings_ini_keys: 125,
                    parity_switches: 45,
                    title_settings_sha256: Some("aa".repeat(32)),
                },
                cache_clean: None,
                mods_dir: None,
            };
            let mut result = f.finish_pass(true, false).unwrap();
            result.dir = fdir.clone();
            let preset = crate::parity_preset::kit4_preset(if console == "S" { "series-s" } else { "series-x" }).unwrap();
            let _ = crate::parity_preset::stage_title_settings_dir(&fdir.join("measured"), preset, 240).unwrap();
            finalize_flight_audit(&mut result, None).unwrap();
            assert!(fdir.join("fair.json").is_file());
            assert!(fdir.join("gate_receipt.json").is_file());
            result.warmup = Some(WarmupSummary {
                status: "complete".into(),
                zones_completed: 6,
                avg_fps: Some(29.8),
                elapsed_secs: 300,
                skipped: false,
            });
            let meta = FlightBuildMeta {
                name: Some("vodka".into()),
                commit: Some("abcdef1".into()),
                tag: Some("v0.8.1".into()),
                repo_url: Some("https://github.com/skuza-oss/vodka".into()),
            };
            let zip_path = export_flight_result_bundle(
                &result,
                &pc_info,
                Some("AV-1234"),
                Some(&meta),
            )
            .unwrap();
            assert!(zip_path.is_file());
            assert!(zip_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains(&format!("series-{}", console.to_ascii_lowercase())));

            // Inspect ZIP entries directly for site/bot/FairBench kit 4 contract.
            let mut arc = zip::ZipArchive::new(fs::File::open(&zip_path).unwrap()).unwrap();
            let mut names = std::collections::BTreeSet::new();
            for i in 0..arc.len() {
                names.insert(arc.by_index(i).unwrap().name().unwrap().into_owned());
            }
            for req in [
                "manifest.json",
                "freecam.json",
                "openworld.json",
                "site.json",
                "run_summary.json",
                "build-info.json",
                "run-info.json",
                "fair.json",
                "gate_receipt.json",
                "title_settings.ini",
                "pc-info.json",
            ] {
                assert!(names.contains(req), "missing {req} in {names:?}");
            }
            let read_zip_json = |name: &str, arc: &mut zip::ZipArchive<fs::File>| -> serde_json::Value {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut arc.by_name(name).unwrap(), &mut s).unwrap();
                serde_json::from_str(&s).unwrap()
            };
            assert_eq!(read_zip_json("run_summary.json", &mut arc)["overallStatus"], "COMPLETED");
            assert_eq!(read_zip_json("build-info.json", &mut arc)["source"], "https://github.com/skuza-oss/vodka");
            assert_eq!(read_zip_json("run-info.json", &mut arc)["code"], "AV-1234");
            let manifest = read_zip_json("manifest.json", &mut arc);
            assert_eq!(manifest["buildName"], "vodka");
            assert_eq!(manifest["commitId"], "abcdef1");
            assert_eq!(manifest["gpuName"], "AMD Radeon RX 9070 XT");
            assert_eq!(manifest["kit_standard"], "virage-freecam-2pass");
            let site = read_zip_json("site.json", &mut arc);
            assert_eq!(
                site["consoleProfile"],
                if console == "S" { "series-s" } else { "series-x" }
            );
            assert_eq!(site["kit_standard"], "virage-freecam-2pass");
            let pc = read_zip_json("pc-info.json", &mut arc);
            assert_eq!(pc["gpus"][0]["name"], "AMD Radeon RX 9070 XT");
            assert_eq!(pc["windows"], "Windows 11");
            assert_eq!(pc["ramGb"], 32.0);
            let gr = read_zip_json("gate_receipt.json", &mut arc);
            assert!(matches!(
                activity_core::gate_receipt::decode_gate_receipt(&gr.to_string()).unwrap(),
                activity_core::gate_receipt::GateReceipt::V1(_)
            ));

            let queue = crate::drafts::DraftQueue::new(tmp.path().join(format!("drafts-{console}")));
            let draft = crate::drafts::build_draft(
                &queue,
                &zip_path,
                "AV-1234",
                console,
                &crate::drafts::BuildOptions::default(),
            )
            .unwrap();
            assert_eq!(draft.status, crate::drafts::DraftStatus::Pending, "pii={:?}", draft.pii_counts);
            assert!(draft.stats.avg_fps > 29.0);
            assert_eq!(draft.stats.total_frames, 3);
            assert!(!draft.files.iter().any(|fl| fl.text.contains("Alice")));

            let wrong_console = if console == "S" { "X" } else { "S" };
            assert!(crate::drafts::build_draft(
                &queue,
                &zip_path,
                "AV-1234",
                wrong_console,
                &crate::drafts::BuildOptions::default(),
            )
            .is_err());
        }
    }

    #[test]
    fn flight_unlock_env_vars_unlocks_larp_jaxe_vesper_and_victory_families() {
        let map_for = |family, prefixes: &[&str], cap| -> std::collections::BTreeMap<String, String> {
            let pfx: Vec<String> = prefixes.iter().map(|s| s.to_string()).collect();
            flight_unlock_env_vars(family, &pfx, cap)
                .into_iter()
                .collect()
        };

        let larp = map_for(
            scene_runner::PortFamily::Tequila,
            &["LARP_", "VODKA_", "TEQUILA_"],
            240,
        );
        for p in ["LARP_", "VODKA_", "TEQUILA_"] {
            assert_eq!(larp.get(&format!("{p}FRAME_RATE")).map(String::as_str), Some("240"));
            assert_eq!(larp.get(&format!("{p}VSYNC")).map(String::as_str), Some("0"));
            assert_eq!(larp.get(&format!("{p}FRAME_GENERATION")).map(String::as_str), Some("0"));
            assert_eq!(larp.get(&format!("{p}FRAMEGEN")).map(String::as_str), Some("0"));
            assert_eq!(larp.get(&format!("{p}MFG_UNLOCKER")).map(String::as_str), Some("0"));
            assert_eq!(larp.get(&format!("{p}NO_MFG_UNLOCKER")).map(String::as_str), Some("1"));
            assert!(!larp.contains_key(&format!("{p}FRAME_INTERVAL_US")));
            assert!(!larp.contains_key(&format!("{p}TITLE_FPS")));
        }

        for (family, pfx) in [
            (scene_runner::PortFamily::Jaxe, "JAXE_"),
            (scene_runner::PortFamily::Vesper, "VESPER_"),
            (scene_runner::PortFamily::Victory, "VICTORY_"),
            (scene_runner::PortFamily::Victory, "KELVAROQ_"),
        ] {
            let m = map_for(family, &[pfx], 240);
            assert_eq!(m.get(&format!("{pfx}FRAME_RATE")).map(String::as_str), Some("240"));
            assert_eq!(m.get(&format!("{pfx}VSYNC")).map(String::as_str), Some("0"));
            assert_eq!(m.get(&format!("{pfx}FRAME_INTERVAL_MS")).map(String::as_str), Some("0"));
            assert_eq!(m.get(&format!("{pfx}FRAME_INTERVAL_US")).map(String::as_str), Some("1000"));
            assert_eq!(m.get(&format!("{pfx}TITLE_FPS")).map(String::as_str), Some("240"));
        }

        // Passing 0 must fall back to 240 so LARP_FRAME_RATE=0 never leaves the 30 FPS lock in place.
        let zero = map_for(scene_runner::PortFamily::Vodka, &["LARP_"], 0);
        assert_eq!(zero.get("LARP_FRAME_RATE").map(String::as_str), Some("240"));
    }
}
