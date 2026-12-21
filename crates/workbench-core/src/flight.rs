// SPDX-License-Identifier: GPL-3.0-or-later
//! External, non-ranking VIrage camera flights. FairBench is never a fallback.
use crate::Settings;
use scene_runner::{
    build_virage_command, convert_virage_run, parse_virage072_run_dir, sha256_file,
    virage_0_7_3_pin, ScoredEnvelope, Virage072CommandSpec, Virage072Status,
    VIRAGE_0_7_3_DLL_SHA256, VIRAGE_0_7_3_MANIFEST_SHA256, VIRAGE_0_7_3_TRACK_SHA256,
    VIRAGE_0_7_3_ZIP_SHA256,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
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

/// Return a targeted diagnostic before launching when all Windows counters are disabled.
/// The runner itself checks for missing providers and measures background CPU and GPU.
fn verify_windows_counters() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(system) = std::env::var_os("SystemRoot") {
            let result = Command::new(Path::new(&system).join("System32/reg.exe"))
                .args([
                    "query",
                    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Perflib",
                    "/v",
                    "Disable Performance Counters",
                ])
                .creation_flags(0x08000000)
                .output();
            if let Ok(output) = result {
                if output.status.success()
                    && String::from_utf8_lossy(&output.stdout)
                        .split_whitespace()
                        .last()
                        == Some("0x1")
                {
                    return Err("Windows performance counters are disabled system-wide. VIrage needs CPU and GPU counters. Enable them in Windows or run Standard.".into());
                }
            }
        }
    }
    Ok(())
}

pub struct Flight {
    pub command: Command,
    pub dir: PathBuf,
    pub console: String,
    pub build: String,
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
            } else if reason.contains("Windows load counters") {
                "Windows CPU/GPU counters are unavailable. Check Windows performance counters before retrying.".into()
            } else if self.envelope.status == Virage072Status::Contaminated {
                let zones = self.envelope.passes.iter().enumerate()
                    .filter(|(_, p)| p.status == Some(Virage072Status::Contaminated))
                    .map(|(i, _)| (i + 1).to_string())
                    .collect::<Vec<_>>();
                let scope = match zones.len() {
                    0 => "during capture".to_owned(),
                    1 => format!("in zone {}", zones[0]),
                    _ => format!("in zones {}", zones.join(", ")),
                };
                format!("Background load exceeded the limit {scope}. Pause other work and retry the flight.")
            } else if reason.trim().is_empty() {
                "See run.json and victory.log in the flight folder.".to_owned()
            } else {
                reason
            }
        };
        format!(
            "{} / Series {} / {} / {count} of 6 zones / {detail}",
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
    // Preserve port-specific prefixes ahead of shared family prefixes.
    for pfx in match build {
        "mothercore" => &["MOTHERCORE_", "LARP_"][..],
        "kelvaroq" => &["KELVAROQ_", "VICTORY_"][..],
        "tequila" => &["LARP_"][..],
        "vodka" => &["VODKA_", "LARP_"][..],
        "clancy" | "clancy-larp" => &["CLANCY_", "LARP_"][..],
        "dagorhir" => &["DAGORHIR_", "LARP_"][..],
        "funk" | "funk-larp" => &["FUNK_LARP_", "FUNK_", "LARP_"][..],
        "shadder" => &["SHADDER_", "LARP_"][..],
        "kaixabank" => &["KAIXABANK_", "LARP_"][..],
        "cnf" => &["CNF_", "LARP_"][..],
        "vibox" => &["VIBOX_", "LARP_"][..],
        "legend" => &["LEGEND_", "LARP_"][..],
        "jaxe" => &["JAXE_", "LARP_"][..],
        "vesper" => &["VESPER_", "LARP_"][..],
        "mandy" | "leonida" => &["LEONIDA_", "MANDY_", "LARP_"][..],
        "sixmoon" => &["SIXMOON_", "LARP_"][..],
        "victory" | "oceandrive" | "ocean-drive" | "vertex" | "darner" | "vividia"
        | "revictory" | "revive" | "hyphen" | "qfv" | "victyx" | "bogdy" => &["VICTORY_"][..],
        _ => &[][..],
    } {
        push_unique_prefix(&mut prefixes, pfx);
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

impl Flight {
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
        let console = match profile {
            "series-s" => "S",
            "series-x" => "X",
            _ => return Err("Choose Series S or X".into()),
        };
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
        let family = scene_runner::detect_family(exe);
        if matches!(
            family,
            scene_runner::PortFamily::Xel | scene_runner::PortFamily::Xcl
        ) {
            return Err("VIrage v0.7.3 passes --execute, which XEL/XCL does not support. Use Standard (FairBench) for XEL/XCL until VIrage releases XEL support.".into());
        }
        let probe = scene_runner::probe_port_binary(exe);
        let env_prefixes = resolve_flight_prefixes(exe, &build, family, &probe);
        let load_dlls_envs: Vec<String> = env_prefixes
            .iter()
            .map(|p| format!("{p}LOAD_DLLS"))
            .collect();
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
        verify_windows_counters()?;
        let dir = home
            .join("flights")
            .join(chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ").to_string());
        let cache = home.join("flight-cache").join(format!("{build}-{profile}"));
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let use_mods_dir =
            matches!(build.as_str(), "mothercore" | "tequila" | "vodka") || probe.supports_mods_dir;
        let (mods, no_inject) = if use_mods_dir {
            fs::create_dir_all(cache.join("pipelines")).map_err(|e| e.to_string())?;
            let folder = exe.parent().unwrap().join("mods");
            fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            if folder.join("virage.dll").exists() {
                return Err(format!("Another flight is active or left a plugin in {}. Close the build and check that folder.",folder.display()));
            }
            (Some(folder), true)
        } else {
            (None, probe.supports_load_dlls)
        };
        let spec = Virage072CommandSpec {
            pin: virage_0_7_3_pin(),
            virage_exe: tools.join("virage.exe"),
            track: "virage-reference".into(),
            executable: exe,
            game_exe: game,
            cache_dir: Some(cache),
            runs_dir: Some(dir.clone()),
            env_prefixes: env_prefixes.clone(),
            target_args: vec!["--console".into(), profile.into()],
            title_args: vec![],
            load_dlls_envs,
            mods_dir: mods,
            no_inject,
        };
        let cmd = build_virage_command(&spec).map_err(|e| e.to_string())?;
        let mut command = Command::new(cmd.program);
        command
            .args(cmd.args)
            .env_remove("RUST_LOG")
            .env_remove("PSModulePath")
            .current_dir(&tools)
            .args([
                "--startup-timeout",
                "2400",
                "--idle-timeout",
                &settings.idle_timeout_sec.max(30).to_string(),
            ])
            .args([
                "--max-background-cpu",
                &settings.max_background_cpu_pct.to_string(),
                "--max-background-gpu",
                &settings.max_background_gpu_pct.to_string(),
            ]);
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
            "OREO_",
            "AURA_",
            "XEL_",
            "XCL_",
        ];
        for (key, _) in std::env::vars_os() {
            let k = key.to_string_lossy().to_ascii_uppercase();
            if SANITIZED_PREFIXES.iter().any(|p| k.starts_with(p))
                || env_prefixes.iter().any(|p| k.starts_with(p))
            {
                command.env_remove(key);
            }
        }
        log(format!(
            "Starting VIrage reference flight on {build} / Series {console}"
        ));
        Ok(Self {
            command,
            dir,
            console: console.into(),
            build,
        })
    }

    pub fn cleanup_after_exit(&self) -> Result<(), String> {
        let mut args = self.command.get_args();
        let Some(mods) = args
            .find(|arg| *arg == "--mods-dir")
            .and_then(|_| args.next())
        else {
            return Ok(());
        };
        let mods = Path::new(mods);
        let file = mods.join("virage.dll");
        if file.is_symlink() || !file.is_file() {
            return Ok(());
        }
        let entries = match fs::read_dir(&self.dir) {
            Ok(it) => it,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        let mut saw_run_json = false;
        for folder in entries.flatten() {
            let Ok(data) = fs::read(folder.path().join("run.json")) else {
                continue;
            };
            saw_run_json = true;
            if let Ok(report) = serde_json::from_slice(&data) {
                cleanup_loader(mods, &report, VIRAGE_0_7_3_DLL_SHA256).map_err(|e| {
                    format!(
                        "Could not remove the temporary camera plugin in {}. {e}",
                        mods.display()
                    )
                })?;
            }
        }
        // If the run was aborted before virage.exe wrote run.json, prepare_for_run
        // guaranteed mods/virage.dll was absent before launch, so remove only an
        // exact pinned copy.
        if !saw_run_json
            && !file.is_symlink()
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
        if run.track_sha256.as_deref() != Some(VIRAGE_0_7_3_TRACK_SHA256) {
            return Err("Missing or incorrect reference track hash".into());
        }
        if run.status == Virage072Status::Complete
            && (!success
                || run.passes.len() != 6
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
        let result = FlightResult {
            dir: self.dir.clone(),
            console: self.console.clone(),
            build: self.build.clone(),
            claim: None,
            sent: false,
            gpu_error: if run.status == Virage072Status::Complete {
                None
            } else {
                gpu_device_error(&roots[0].join("victory.log"))
            },
            envelope: convert_virage_run(&run, &virage_0_7_3_pin(), None)
                .map_err(|e| e.to_string())?,
        };
        result.save()?;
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

    #[test]
    fn game_exit_names_the_selected_build_and_failing_zone() {
        let tmp = tempfile::tempdir().unwrap();
        let raw = tmp.path().join("raw");
        fs::create_dir(&raw).unwrap();
        let flight = Flight {
            command: Command::new("unused"),
            dir: tmp.path().to_owned(),
            build: "tequila".into(),
            console: "S".into(),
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
    fn device_hang_takes_precedence_over_secondary_counter_timeout() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("raw");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("run.json"),
            serde_json::json!({
                "status":"failed","track_sha256":VIRAGE_0_7_3_TRACK_SHA256,
                "reason":"Windows load counters stopped responding","failure":{"code":"tooling"}
            })
            .to_string(),
        )
        .unwrap();
        let flight = Flight {
            command: Command::new("unused"),
            dir: tmp.path().to_owned(),
            build: "mothercore".into(),
            console: "S".into(),
        };
        assert!(flight.finish(false).unwrap().label().contains("counters"));
        fs::write(
            dir.join("victory.log"),
            b"0x887A0005 device removed: 0x887A0006",
        )
        .unwrap();
        let result = flight.finish(false).unwrap();
        assert!(result.label().contains("0x887A0006"));
        assert_eq!(
            result.envelope.failure.unwrap().reason.as_deref(),
            Some("Windows load counters stopped responding")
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
        let mut command = Command::new("unused");
        command.arg("--mods-dir").arg(&mods);
        let flight = Flight {
            command,
            dir: run_dir,
            build: "tequila".into(),
            console: "S".into(),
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
}
