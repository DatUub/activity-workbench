// SPDX-License-Identifier: GPL-3.0-or-later
//! activity-workbench-cli
//!
//! Subcommands:
//!   scrub <input> [-o <output>] [--include-screenshots]
//!   scan <input>
//!   draft build --input <path> --code <AV-...> --console <S|X> [--crashed] [--include-screenshots] [--out <dir>] [--expires-at <unix>]
//!   draft list [--out <dir>]
//!   draft send <draft-id> [--out <dir>]
//!   draft batch-send [--out <dir>]
//!   draft send-zip <zip> --code <AV-...> [--console <S|X>] [--crashed]
//!   status
//!   hw-probe
//!   pack-7z <input-dir> -o <out.7z>
//!   run --exe <path> [--kit <path>] [--console <S|X>] [--profile <series-s|series-x>] [--dry-run] [--build-pin <pin.json> | --expect-exe-sha256 <hex>] [--mods-dir <path>] [--mod-manifest <path>]

use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use workbench_core::client::{ActivityClient, ClientError, MAX_DRAFT_ZIP_BYTES};
use workbench_core::drafts::{batch_send_pending, build_draft, send_draft, BuildOptions, DraftQueue};
use serde_json::Value;
use workbench_core::scrub::{
    decode_text_bytes, extension_of, is_binary_ext, is_stripped_entry, is_text_ext, pack_solid_7z_from_entries,
    scan_7z_bytes, scan_pii, scan_zip_bytes, scrub_pc_info, scrub_payload, scrub_text, scrub_zip_bytes,
    ScrubOptions, MAX_FILE_BYTES,
};
use workbench_core::settings::Settings;

#[derive(Parser)]
#[command(
    name = "activity-workbench-cli",
    version,
    about = "actiVIty Workbench CLI: PII scrubber, draft builder and opt-in client",
    after_help = "Copyright (C) 2026 actiVIty Workbench contributors. Licensed under GPL-3.0-or-later; distributed WITHOUT ANY WARRANTY. See LICENSE and THIRD_PARTY_NOTICES.md."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Scrub a ZIP archive, text file, or directory.
    Scrub {
        input: PathBuf,
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
        #[arg(long = "include-screenshots")]
        include_screenshots: bool,
    },
    /// Scan only: print PII hit counts as JSON.
    Scan {
        input: PathBuf,
    },
    /// Local draft queue operations.
    Draft {
        #[command(subcommand)]
        action: DraftAction,
    },
    /// Settings + connection status (no socket when connect_activity is off).
    Status,
    /// Print a privacy-clean hardware probe snapshot as JSON (hw-probe crate).
    #[command(name = "hw-probe")]
    HwProbe,
    /// Scrub a directory and solid-pack it as a .7z archive (fail-closed scan).
    #[command(name = "pack-7z")]
    Pack7z {
        input_dir: PathBuf,
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
    },
    /// Print a JSON FairBench launch plan, or spawn the kit runner.
    /// With --dry-run nothing is launched and the exit code is 0; the
    /// pin/manifest verdicts ride in the plan JSON either way. A real
    /// launch refuses to spawn when a supplied build pin does not
    /// verify against the exe, or a supplied mod declaration fails.
    Run {
        #[arg(long = "exe")]
        exe: PathBuf,
        #[arg(long = "kit")]
        kit: Option<PathBuf>,
        #[arg(long = "game-exe")]
        game_exe: Option<PathBuf>,
        #[arg(long = "family")]
        family: Option<String>,
        #[arg(long = "no-screenshots", conflicts_with = "include_screenshots")]
        no_screenshots: bool,
        #[arg(long = "include-screenshots", conflicts_with = "no_screenshots")]
        include_screenshots: bool,
        #[arg(long = "console")]
        console: Option<String>,
        #[arg(long = "profile")]
        profile: Option<String>,
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// JSON BuildPin file whose expected SHA-256 must match --exe.
        #[arg(long = "build-pin")]
        build_pin: Option<PathBuf>,
        /// Expected SHA-256 of --exe (shortcut pin; exclusive with --build-pin).
        #[arg(long = "expect-exe-sha256")]
        expect_exe_sha256: Option<String>,
        /// Mods directory scanned for mod.json declarations.
        #[arg(long = "mods-dir")]
        mods_dir: Option<PathBuf>,
        /// Explicit mod.json declaration file (repeatable).
        #[arg(long = "mod-manifest")]
        mod_manifest: Vec<PathBuf>,
    },
    /// Run a standalone 2-pass VIrage 0.7.3 six-zone freecam benchmark (warmup + measured).
    Flight {
        #[arg(long = "exe")]
        exe: PathBuf,
        #[arg(long = "game-exe")]
        game_exe: PathBuf,
        /// Console target: S, X, or BOTH.
        #[arg(long = "console")]
        console: Option<String>,
        #[arg(long = "profile")]
        profile: Option<String>,
        #[arg(long = "home")]
        home: Option<PathBuf>,
        /// Explicitly allow downloading verified pinned tools (VIrage / Agility SDK / SDL3).
        #[arg(long = "download-tools")]
        download_tools: bool,
        /// Skip Pass 1 (6-zone shader warmup) and run Pass 2 (measured) only.
        #[arg(long = "skip-warmup")]
        skip_warmup: bool,
        /// Preserve the build's existing shader cache instead of wiping it before Pass 1 (Warmup).
        #[arg(long = "warm-cache")]
        warm_cache: bool,
        /// Optional claim run code stamped in run-info.json inside the exported bundle.
        #[arg(long = "run-code")]
        run_code: Option<String>,
        /// FPS cap passed to unlock GTA VI's 30 FPS console lock (1-1000, default 240).
        #[arg(long = "fps-cap", default_value_t = workbench_core::flight::DEFAULT_FREECAM_FPS_CAP, value_parser = clap::value_parser!(u32).range(1..=1000))]
        fps_cap: u32,
        #[arg(long = "dry-run")]
        dry_run: bool,
        #[arg(long = "max-background-cpu")]
        max_background_cpu: Option<f64>,
        #[arg(long = "max-background-gpu")]
        max_background_gpu: Option<f64>,
        #[arg(long = "idle-timeout")]
        idle_timeout: Option<u32>,
    },
    /// Clone and compile a public git repository standalone without a Discord bot.
    Build {
        #[arg(long = "repo")]
        repo: String,
        #[arg(long = "commit")]
        commit: Option<String>,
        #[arg(long = "tag")]
        tag: Option<String>,
        #[arg(long = "home")]
        home: Option<PathBuf>,
        #[arg(long = "force")]
        force: bool,
    },
}

#[derive(Subcommand)]
enum DraftAction {
    Build {
        #[arg(long = "input")]
        input: PathBuf,
        #[arg(long = "code")]
        code: String,
        #[arg(long = "console")]
        console: String,
        #[arg(long = "crashed")]
        crashed: bool,
        #[arg(long = "include-screenshots")]
        include_screenshots: bool,
        #[arg(long = "out")]
        out: Option<PathBuf>,
        #[arg(long = "expires-at")]
        expires_at: Option<i64>,
    },
    List {
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
    Send {
        draft_id: String,
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
    BatchSend {
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
    /// Upload a raw result ZIP (e.g. a FairBench `FAIRBENCH_ZIP` file) as
    /// multipart to `POST /api/v1/drafts/zip`. FairBench ZIPs carry no run
    /// code inside, so `--code` is required; `--console` and `--crashed`
    /// are optional fields (omitted when unset so the bot can derive them
    /// from the ZIP). Requires `connect_activity` and a pairing token in
    /// settings, exactly like `draft send`.
    ///
    /// Known tester-bot dependency (Lane H): FairBench ZIPs since kit
    /// commit `360f1d1` carry a top-level `build-info.json`, which the
    /// bot currently treats as official-kit layout, so a raw FairBench
    /// ZIP may be rejected (`400 missing_run_code` / `missing_pc_info`)
    /// until the proposed manifest-first bot fix lands. The GUI
    /// auto-send path is unaffected: it uses JSON `POST /luna/drafts`
    /// via `build_draft` + `send_draft`.
    SendZip {
        zip: PathBuf,
        #[arg(long = "code")]
        code: String,
        #[arg(long = "console")]
        console: Option<String>,
        #[arg(long = "crashed")]
        crashed: bool,
    },
}

fn queue_dir(out: Option<PathBuf>) -> PathBuf {
    out.unwrap_or_else(DraftQueue::default_dir)
}

fn default_scrub_output(input: &Path) -> PathBuf {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".to_string());
    let ext = extension_of(&input.to_string_lossy());
    let parent = input.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    if input.is_dir() {
        parent.join(format!("{stem}-scrubbed.zip"))
    } else if ext.is_empty() {
        parent.join(format!("{stem}-scrubbed"))
    } else {
        parent.join(format!("{stem}-scrubbed{ext}"))
    }
}

fn read_limited(path: &Path) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let meta = std::fs::metadata(path)?;
    if meta.len() as usize > MAX_FILE_BYTES {
        return Err(format!("Input file exceeds limit ({MAX_FILE_BYTES} bytes).").into());
    }
    Ok(std::fs::read(path)?)
}

/// Binary detection for single-file scrub: known text extensions and UTF-16
/// BOMs are text; binary extensions are binary; otherwise a NUL byte in the
/// first 512 bytes marks the file as binary instead of lossy-decoding it.
fn is_binary_file(path: &Path, raw: &[u8]) -> bool {
    let ext = extension_of(&path.to_string_lossy());
    if is_text_ext(&ext) || raw.starts_with(b"\xff\xfe") || raw.starts_with(b"\xfe\xff") {
        return false;
    }
    if is_binary_ext(&ext) {
        return true;
    }
    raw.iter().take(512).any(|&b| b == 0)
}

/// Walk a directory collecting files, guarding symlink cycles via the set
/// of canonical directory paths already visited.
fn walk_files(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    use std::collections::BTreeSet;
    fn walk(p: &Path, acc: &mut Vec<PathBuf>, visited: &mut BTreeSet<PathBuf>) -> std::io::Result<()> {
        if !visited.insert(std::fs::canonicalize(p)?) {
            return Ok(());
        }
        for e in std::fs::read_dir(p)? {
            let e = e?;
            let path = e.path();
            let is_dir = match e.file_type() {
                Ok(ft) if ft.is_dir() => true,
                Ok(ft) if ft.is_symlink() => path.is_dir(),
                _ => false,
            };
            if is_dir {
                walk(&path, acc, visited)?;
            } else {
                acc.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    let mut visited = BTreeSet::new();
    walk(root, &mut files, &mut visited)?;
    files.sort();
    Ok(files)
}


/// FairBench kit detection, mirroring the workbench-ui GUI candidates:
/// `LUNA_FAIRBENCH_KIT`, then `<cwd>/assets/fairbench-kit`, `<cwd>/fairbench-kit`,
/// then the same layouts relative to the current executable.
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
    candidates.into_iter().find(|p| p.join("run_fairbench.ps1").exists())
}

fn effective_kit(cli_kit: Option<&Path>) -> Option<PathBuf> {
    if let Some(k) = cli_kit {
        return Some(k.to_path_buf());
    }
    if let Some(override_path) = Settings::load().kit_path_override {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    detect_kit()
}

/// `pack-7z <input-dir> -o <out.7z>`: scrub every text member (same strip
/// list as `scrub`: dumps/traces always stripped, screenshots stripped by
/// default), solid-pack via activity-core, then fail-closed `scan_7z_bytes`
/// verification of the packed bytes before anything is written.
fn pack_7z_command(input_dir: &Path, output: &Path) -> Result<i32, Box<dyn std::error::Error>> {
    if !input_dir.exists() {
        return Err(format!("input not found: {}", input_dir.display()).into());
    }
    if !input_dir.is_dir() {
        return Err(format!("pack-7z input must be a directory: {}", input_dir.display()).into());
    }
    let opts = ScrubOptions::default();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut report: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut total_replacements: u64 = 0;
    for f in walk_files(input_dir)? {
        let rel = f.strip_prefix(input_dir).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        if is_stripped_entry(&rel, &opts) {
            continue;
        }
        let raw = read_limited(&f)?;
        let base = rel.rsplit('/').next().unwrap_or(&rel).to_ascii_lowercase();
        let (data, counts) = if base == "pc-info.json" {
            let decoded = decode_text_bytes(&raw);
            match serde_json::from_str::<Value>(&decoded) {
                Ok(parsed) if parsed.is_object() => {
                    let (cleaned, c) = scrub_pc_info(&parsed, &[]);
                    (serde_json::to_string_pretty(&cleaned).unwrap_or_default().into_bytes(), c)
                }
                Ok(parsed) => {
                    let (cleaned, c) = scrub_payload(&parsed, &[]);
                    (serde_json::to_string_pretty(&cleaned).unwrap_or_default().into_bytes(), c)
                }
                Err(_) => {
                    let (text, c) = scrub_text(&decoded, &[]);
                    (text.into_bytes(), c)
                }
            }
        } else if !is_binary_file(&f, &raw) {
            let (text, c) = scrub_text(&decode_text_bytes(&raw), &[]);
            (text.into_bytes(), c)
        } else {
            (raw, BTreeMap::new())
        };
        total_replacements += counts.values().sum::<u64>();
        if !counts.is_empty() {
            report.insert(rel.clone(), counts);
        }
        entries.push((rel, data));
    }
    let entry_names: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
    let packed = pack_solid_7z_from_entries(&entries)
        .map_err(|e| format!("pack-7z solid pack failed: {e}"))?;
    // Fail-closed: never write an archive that still scans dirty.
    let findings = scan_7z_bytes(&packed, &[])
        .map_err(|e| format!("pack-7z post-pack scan failed: {e}"))?;
    if !findings.is_empty() {
        return Err(format!("pack-7z post-pack scan found PII, refusing to write output: {}", findings.join(", ")).into());
    }
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(output, &packed)?;
    let sha256 = workbench_core::claims::sha256_file(output)?;
    println!(
        "{}",
        serde_json::json!({
            "input": input_dir.display().to_string(),
            "output": output.display().to_string(),
            "sha256": sha256,
            "size": packed.len(),
            "replacements": report,
            "total_replacements": total_replacements,
            "entries": entry_names,
        })
    );
    Ok(0)
}

/// `run --exe <path> [--kit <path>] [--console S|X] [--profile series-s]
/// [--dry-run] [--build-pin <pin.json> | --expect-exe-sha256 <hex>]
/// [--mods-dir <path>] [--mod-manifest <path>...]`.
///
/// Prints a single-line JSON launch plan (with `exe`, `kit`, `profile`,
/// `console`, `dry_run` and the full `command` vector, plus additive
/// `build_pin` / `mod_manifests` verdict objects when the matching
/// inputs were supplied). Without `--dry-run` it spawns
/// `<kit>/run_fairbench.ps1` exactly like the GUI launch path
/// (`powershell -ExecutionPolicy Bypass -File <script> -ExePath <exe>
/// -Profile <series-s|series-x>`) and propagates its exit code.
/// `--dry-run` launches nothing and always exits 0; a failed pin or
/// manifest verdict is still printed in the plan. On a real launch a
/// non-verified pin, a manifest mismatch, or an undeclared DLL refuses
/// the spawn (plan printed first, then exit 1 via error).
fn resolve_console_profile(
    console_arg: Option<&str>,
    profile_arg: Option<&str>,
) -> Result<(&'static str, String), Box<dyn std::error::Error>> {
    let console_from_arg: Option<String> = match console_arg {
        Some(c) => {
            let up = c.trim().to_ascii_uppercase();
            if up != "S" && up != "X" {
                return Err(format!("invalid --console {c:?}: expected S or X").into());
            }
            Some(up)
        }
        None => None,
    };
    Ok(match profile_arg {
        Some(p) => match p.trim().to_ascii_lowercase().as_str() {
            "series-s" => ("series-s", "S".to_string()),
            "series-x" => ("series-x", "X".to_string()),
            other => {
                return Err(
                    format!("invalid --profile {other:?}: expected series-s or series-x").into(),
                )
            }
        },
        None => match console_from_arg.as_deref() {
            Some("X") => ("series-x", "X".to_string()),
            _ => ("series-s", "S".to_string()),
        },
    })
}

fn run_fairbench_command(
    exe: &Path,
    kit_arg: Option<&Path>,
    game_exe_arg: Option<&Path>,
    family_arg: Option<&str>,
    no_screenshots: bool,
    include_screenshots: bool,
    console_arg: Option<&str>,
    profile_arg: Option<&str>,
    dry_run: bool,
    build_pin_arg: Option<&Path>,
    expect_exe_sha256_arg: Option<&str>,
    mods_dir_arg: Option<&Path>,
    mod_manifest_args: &[PathBuf],
) -> Result<i32, Box<dyn std::error::Error>> {
    // Validate both selectors when given; an explicit --profile wins.
    let (profile, console) = resolve_console_profile(console_arg, profile_arg)?;
    // Resolve the optional build pin. A JSON-syntax-broken pin file or
    // a non-hex --expect-exe-sha256 is a CLI usage error (no plan);
    // a well-formed pin that fails verification is plan evidence.
    let mut pin_source: Option<&'static str> = None;
    let mut pin_path_str: Option<String> = None;
    let resolved_pin: Option<activity_core::BuildPin> = match (build_pin_arg, expect_exe_sha256_arg) {
        (Some(_), Some(_)) => {
            return Err("--build-pin and --expect-exe-sha256 are mutually exclusive".into())
        }
        (Some(path), None) => {
            pin_source = Some("build-pin-file");
            pin_path_str = Some(path.display().to_string());
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read --build-pin {}: {e}", path.display()))?;
            let parsed: activity_core::BuildPin = serde_json::from_str(&text)
                .map_err(|e| format!("invalid --build-pin {}: {e}", path.display()))?;
            Some(parsed)
        }
        (None, Some(hex)) => {
            pin_source = Some("expect-exe-sha256");
            if !activity_core::is_valid_sha256_hex(hex) {
                return Err(
                    format!("invalid --expect-exe-sha256 {hex:?}: expected 64 hex chars").into(),
                );
            }
            Some(activity_core::BuildPin::new(
                "cli:expect-exe-sha256",
                "https://invalid.local/exe-sha256",
                hex.trim().to_ascii_lowercase(),
                None,
                activity_core::SaveMigrationState::Unknown,
            ))
        }
        (None, None) => None,
    };
    let pin_eval = resolved_pin
        .as_ref()
        .map(|pin| scene_runner::evaluate_build_pin(exe, pin));

    // Resolve mod declarations: explicit --mod-manifest files (based
    // in their own parent dir) plus mod.json discovery under
    // --mods-dir. Load failures become mismatch records, not exits.
    let manifest_eval: Option<scene_runner::ModManifestVerification> =
        if mods_dir_arg.is_some() || !mod_manifest_args.is_empty() {
            let mut declarations: Vec<scene_runner::DeclaredModManifest> = Vec::new();
            let mut discovery_mismatches: Vec<scene_runner::ModManifestMismatch> = Vec::new();
            if let Some(md) = mods_dir_arg {
                let (found, errors) = scene_runner::discover_mod_manifests(md);
                declarations.extend(found);
                discovery_mismatches = errors;
            }
            for path in mod_manifest_args {
                let base_dir = path
                    .parent()
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| PathBuf::from("."));
                match activity_core::load_mod_manifest_file(path) {
                    Ok(manifest) => {
                        declarations.push(scene_runner::DeclaredModManifest {
                            base_dir,
                            manifest,
                        })
                    }
                    Err(e) => discovery_mismatches.push(scene_runner::ModManifestMismatch {
                        mod_id: path.display().to_string(),
                        entry: "mod.json".to_string(),
                        expected_sha256: None,
                        actual_sha256: None,
                        detail: format!("mod.json failed to load: {e}"),
                    }),
                }
            }
            Some(scene_runner::evaluate_declared_mod_manifests(
                &declarations,
                discovery_mismatches,
                mods_dir_arg,
            ))
        } else {
            None
        };

    let kit = effective_kit(kit_arg);
    let script = kit.as_ref().map(|k| k.join("run_fairbench.ps1"));
    let exe_str = exe.display().to_string();
    let kit_str = kit.as_ref().map(|k| k.display().to_string());
    let script_str = script.as_ref().map(|s| s.display().to_string());
    let mut extra_args: Vec<String> = Vec::new();
    if let Some(game) = game_exe_arg {
        extra_args.push("-GameExe".to_string());
        extra_args.push(game.display().to_string());
    }
    if let Some(fam) = family_arg.map(str::trim).filter(|s| !s.is_empty()) {
        extra_args.push("-Family".to_string());
        extra_args.push(fam.to_string());
    }
    if include_screenshots {
        extra_args.push("-IncludeScreenshotsInZip".to_string());
    } else if no_screenshots {
        extra_args.push("-NoScreenshots".to_string());
    }
    let mut command: Vec<String> = vec![
        "powershell".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-File".to_string(),
        script_str.clone().unwrap_or_default(),
        "-ExePath".to_string(),
        exe_str.clone(),
        "-Profile".to_string(),
        profile.to_string(),
    ];
    command.extend(extra_args.iter().cloned());
    let mut plan = serde_json::json!({
        "exe": exe_str,
        "exe_path": exe_str,
        "kit": kit_str,
        "kit_path": kit_str,
        "script": script_str,
        "console": console,
        "profile": profile,
        "dry_run": dry_run,
        "command": command,
    });
    if let Some(eval) = &pin_eval {
        let mut obj = serde_json::to_value(eval).unwrap_or(Value::Null);
        if let Some(map) = obj.as_object_mut() {
            map.insert("source".to_string(), serde_json::json!(pin_source.unwrap_or_default()));
            if let Some(p) = &pin_path_str {
                map.insert("path".to_string(), serde_json::json!(p));
            }
        }
        plan["build_pin"] = obj;
    }
    if let Some(eval) = &manifest_eval {
        let mut obj = serde_json::to_value(eval).unwrap_or(Value::Null);
        if let Some(md) = mods_dir_arg {
            if let Some(map) = obj.as_object_mut() {
                map.insert("mods_dir".to_string(), serde_json::json!(md.display().to_string()));
            }
        }
        plan["mod_manifests"] = obj;
    }
    if dry_run {
        println!("{plan}");
        return Ok(0);
    }
    // Real launch: the plan (with verdicts) is the record of what was
    // refused and why, so print it before the refusal checks.
    println!("{plan}");
    if let Some(eval) = &pin_eval {
        if eval.status != scene_runner::BuildPinVerificationStatus::Verified {
            return Err(format!(
                "build pin verification failed ({}): {}; refusing to launch",
                eval.status.as_str(),
                eval.detail
            )
            .into());
        }
    }
    if let Some(eval) = &manifest_eval {
        if !eval.is_clean() {
            return Err(format!(
                "mod manifest verification failed: {} mismatch(es), undeclared_dlls={:?}; refusing to launch",
                eval.mismatches.len(),
                eval.undeclared_dlls
            )
            .into());
        }
    }
    if !exe.exists() {
        return Err(format!("executable not found: {}", exe.display()).into());
    }
    let script_path = match &script {
        Some(s) if s.exists() => s.clone(),
        _ => {
            return Err(format!(
                "FairBench kit not found (no run_fairbench.ps1 under {}); pass --kit <path>",
                kit_str.clone().unwrap_or_else(|| "<undetected>".to_string())
            )
            .into())
        }
    };
    let check_game = game_exe_arg
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("FAIRBENCH_GAME_EXE").map(PathBuf::from));
    if let Some(game) = check_game {
        let claimed = std::env::var("BENCH_RUN_CODE").is_ok_and(|v| !v.trim().is_empty());
        workbench_core::runtime::check_run_folders(&game, exe, claimed, &mut |line| eprintln!("{line}"))?;
    }
    let status = std::process::Command::new("powershell")
        .env_remove("PSModulePath")
        .env_remove("RUST_LOG")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-File")
        .arg(&script_path)
        .arg("-ExePath")
        .arg(exe)
        .arg("-Profile")
        .arg(profile)
        .args(&extra_args)
        .status()?;
    Ok(status.code().unwrap_or(1))
}

#[allow(clippy::too_many_arguments)]
fn flight_command(
    exe: &Path,
    game_exe: &Path,
    console_arg: Option<&str>,
    profile_arg: Option<&str>,
    home_arg: Option<&Path>,
    download_tools: bool,
    skip_warmup: bool,
    warm_cache: bool,
    run_code: Option<&str>,
    fps_cap: u32,
    dry_run: bool,
    max_background_cpu: Option<f64>,
    max_background_gpu: Option<f64>,
    idle_timeout: Option<u32>,
) -> Result<i32, Box<dyn std::error::Error>> {
    let effective_fps_cap = if fps_cap == 0 {
        workbench_core::flight::DEFAULT_FREECAM_FPS_CAP
    } else {
        fps_cap.clamp(1, 1000)
    };
    let targets: Vec<(&'static str, String)> =
        if console_arg.is_some_and(|c| c.trim().eq_ignore_ascii_case("BOTH")) {
            vec![("series-s", "S".to_string()), ("series-x", "X".to_string())]
        } else {
            vec![resolve_console_profile(console_arg, profile_arg)?]
        };
    let (profile, console) = (targets[0].0, targets[0].1.as_str());
    let passes = if skip_warmup {
        vec!["measured-6zone"]
    } else {
        vec!["warmup-6zone", "measured-6zone"]
    };
    let consoles: Vec<&str> = targets.iter().map(|(_, c)| c.as_str()).collect();
    let exe = std::path::absolute(exe)?;
    let game_exe = std::path::absolute(game_exe)?;
    if !exe.is_file() || !game_exe.is_file() || exe == game_exe {
        return Err("Choose separate existing game and build executables.".into());
    }
    let build = exe
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or("Invalid build name")?
        .to_ascii_lowercase();
    if scene_runner::is_gui_launcher_exe(&exe) || build == "xeleration" {
        return Err(format!(
            "{build}.exe is a GUI launcher, not the port runtime executable. Select the port engine executable instead (e.g., vesper.exe, larp.exe, tequila.exe, jaxe.exe)."
        )
        .into());
    }
    let family = scene_runner::detect_family(&exe);
    if matches!(
        family,
        scene_runner::PortFamily::Xel | scene_runner::PortFamily::Xcl
    ) {
        return Err("VIrage v0.7.3 passes --execute, which XEL/XCL does not support. XEL/XCL is not yet supported by VIrage.".into());
    }
    if dry_run {
        let probe = scene_runner::probe_port_binary(&exe);
        let env_prefixes =
            workbench_core::flight::resolve_flight_prefixes(&exe, &build, family, &probe);
        let preset = workbench_core::parity_preset::kit4_preset(profile)?;
        let (ini_text, ini_keys) =
            workbench_core::parity_preset::render_title_settings_ini(preset, effective_fps_cap);
        let ini_sha = workbench_core::parity_preset::sha256_str(&ini_text);
        let (parity_set, _) = workbench_core::parity_preset::flight_parity_env_vars(
            preset,
            family,
            &env_prefixes,
            effective_fps_cap,
        );
        let parity_env: serde_json::Map<String, serde_json::Value> = parity_set
            .into_iter()
            .map(|(k, v)| (k, serde_json::Value::String(v)))
            .collect();
        let unlock_env: serde_json::Map<String, serde_json::Value> =
            workbench_core::flight::flight_unlock_env_vars(family, &env_prefixes, effective_fps_cap)
                .into_iter()
                .map(|(k, v)| (k, serde_json::Value::String(v)))
                .collect();
        let use_mods_dir =
            matches!(build.as_str(), "mothercore" | "tequila" | "vodka") || probe.supports_mods_dir;
        println!(
            "{}",
            serde_json::json!({
                "exe": exe.display().to_string(),
                "game_exe": game_exe.display().to_string(),
                "profile": profile,
                "console": console,
                "consoles": consoles,
                "passes": passes,
                "fps_cap": effective_fps_cap,
                "parity_preset": workbench_core::parity_preset::PARITY_PRESET_ID,
                "resolution": preset.resolution,
                "device_type": preset.device_type,
                "bvh_quality": preset.rt_tier.get("bvh_quality"),
                "cold_cache_wipe": !skip_warmup && !warm_cache,
                "title_settings_keys": ini_keys,
                "title_settings_sha256": ini_sha,
                "parity_env": parity_env,
                "unlock_env": unlock_env,
                "family": family.as_str(),
                "supports_mods_dir": use_mods_dir,
                "supports_load_dlls": probe.supports_load_dlls,
                "env_prefixes": env_prefixes,
                "download_tools": download_tools,
                "dry_run": true,
            })
        );
        return Ok(0);
    }
    let home = home_arg
        .map(Path::to_path_buf)
        .unwrap_or_else(Settings::app_data_dir);
    let mut settings = Settings {
        game_exe: game_exe.display().to_string(),
        download_tools,
        transparency_accepted: download_tools,
        connect_activity: false,
        token: None,
        ..Settings::default()
    };
    if let Some(cpu) = max_background_cpu {
        settings.max_background_cpu_pct = cpu.clamp(0.0, 100.0);
    }
    if let Some(gpu) = max_background_gpu {
        settings.max_background_gpu_pct = gpu.clamp(0.0, 100.0);
    }
    if let Some(timeout) = idle_timeout {
        settings.idle_timeout_sec = timeout.min(3600);
    }
    let build_meta = workbench_core::flight::detect_build_meta(&exe);
    let pc_info = hw_probe::probe_hardware()
        .map(|s| s.to_pc_info())
        .unwrap_or_default();
    let mut all_ok = true;
    let mut outputs = Vec::new();
    for (target_profile, _target_console) in targets {
        let flight_dir = workbench_core::flight::Flight::allocate_flight_dir(&home)?;
        let (warmup, cache_clean) = if skip_warmup {
            (
                Some(workbench_core::flight::WarmupSummary {
                    status: "skipped".into(),
                    zones_completed: 0,
                    avg_fps: None,
                    elapsed_secs: 0,
                    skipped: true,
                }),
                None,
            )
        } else {
            let started = std::time::Instant::now();
            let mut warm = workbench_core::flight::Flight::prepare_pass_in_dir_with_options(
                &home,
                &exe,
                &settings,
                target_profile,
                false,
                &flight_dir,
                workbench_core::flight::FlightPassKind::Warmup,
                Some(effective_fps_cap),
                !warm_cache,
                &mut |line| eprintln!("{line}"),
            )?;
            let cache_clean = warm.cache_clean.clone();
            let status = warm.command.status()?;
            if let Err(reason) = warm.cleanup_after_exit() {
                eprintln!("{reason}");
            }
            let wres = warm.finish_pass(status.success(), false)?;
            let w_done = wres
                .envelope
                .passes
                .iter()
                .filter(|p| p.status == Some(scene_runner::Virage072Status::Complete))
                .count();
            if wres.envelope.status == scene_runner::Virage072Status::Failed && w_done == 0 {
                return Err(wres.label().into());
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
            (
                Some(workbench_core::flight::WarmupSummary {
                    status: wres.envelope.status.as_str().to_string(),
                    zones_completed: w_done,
                    avg_fps: wres.avg_fps(),
                    elapsed_secs: started.elapsed().as_secs(),
                    skipped: false,
                }),
                cache_clean,
            )
        };
        let mut measured = workbench_core::flight::Flight::prepare_pass_in_dir_with_options(
            &home,
            &exe,
            &settings,
            target_profile,
            false,
            &flight_dir,
            workbench_core::flight::FlightPassKind::Measured,
            Some(effective_fps_cap),
            false,
            &mut |line| eprintln!("{line}"),
        )?;
        let status = measured.command.status()?;
        if let Err(reason) = measured.cleanup_after_exit() {
            eprintln!("{reason}");
        }
        let mut result = measured.finish_pass(status.success(), false)?;
        result.dir = flight_dir;
        result.warmup = warmup;
        result.build_meta = Some(build_meta.clone());
        if let Err(e) =
            workbench_core::flight::finalize_flight_audit(&mut result, cache_clean.as_ref())
        {
            eprintln!("warning: could not write FairBench kit 4 audit receipts: {e}");
        }
        match workbench_core::flight::export_flight_result_bundle(
            &result,
            &pc_info,
            run_code,
            Some(&build_meta),
        ) {
            Ok(zip) => result.bundle_zip = Some(zip),
            Err(e) => eprintln!("warning: could not export Freecam bundle: {e}"),
        }
        result.save()?;
        let complete = result.complete();
        all_ok &= complete;
        outputs.push(serde_json::json!({
            "dir": result.dir.display().to_string(),
            "bundle_zip": result.bundle_zip.as_ref().map(|p| p.display().to_string()),
            "build": result.build,
            "console": result.console,
            "status": result.envelope.status.as_str(),
            "complete": complete,
            "label": result.label(),
            "parity": result.parity,
            "audit": result.audit,
            "warmup": result.warmup,
            "passes": result.envelope.passes,
            "frames_summary": result.envelope.frames_summary,
        }));
    }
    if outputs.len() == 1 {
        println!("{}", outputs[0]);
    } else {
        println!("{}", serde_json::json!({ "runs": outputs }));
    }
    Ok(if all_ok { 0 } else { 1 })
}

fn build_command(
    repo: &str,
    commit: Option<&str>,
    tag: Option<&str>,
    home_arg: Option<&Path>,
    force: bool,
) -> Result<i32, Box<dyn std::error::Error>> {
    let trimmed = repo.trim().to_string();
    if trimmed.is_empty() {
        return Err("--repo must be a non-empty git repository URL".into());
    }
    let mut target = workbench_core::build_fetch::BuildTarget::from_user_url(&trimmed);
    if let Some(t) = tag.map(str::trim).filter(|s| !s.is_empty()) {
        target.version = Some(t.to_string());
    }
    if let Some(c) = commit.map(str::trim).filter(|s| !s.is_empty()) {
        target.commit = Some(c.to_string());
    }
    let home = home_arg
        .map(Path::to_path_buf)
        .unwrap_or_else(Settings::app_data_dir);
    let mut runner = workbench_core::build_fetch::SystemCommandRunner::new();
    let exe = workbench_core::build_fetch::prepare_build(
        &target,
        &home,
        force,
        &mut runner,
        &mut |line| eprintln!("{line}"),
    )?;
    println!(
        "{}",
        serde_json::json!({
            "exe": exe.display().to_string(),
            "repo_url": trimmed,
            "commit": target.commit,
            "tag": target.version,
        })
    );
    Ok(0)
}

/// `draft send-zip <zip> --code <AV-...> [--console <S|X>] [--crashed]`:
/// upload the raw ZIP as multipart (`zip` file part with the original
/// filename, `run_code` text, optional `console` / `crashed`) to the
/// configured `POST /api/v1/drafts/zip` via
/// [`ActivityClient::send_draft_zip`]. Prints the HTTP status code and
/// response body. The upload is opt-in gated in the client (no socket
/// when `connect_activity` is off), like `draft send`.
fn send_zip_command(
    zip: &Path,
    code: &str,
    console: Option<&str>,
    crashed: bool,
) -> Result<i32, Box<dyn std::error::Error>> {
    let console_norm: Option<String> = match console {
        Some(c) => Some(
            workbench_core::claims::normalize_draft_console(c)
                .ok_or_else(|| format!("invalid --console {c:?}: expected S or X"))?,
        ),
        None => None,
    };
    if code.trim().is_empty() {
        return Err("--code must be a non-empty AV-... run code".into());
    }
    if !zip.is_file() {
        return Err(format!("zip input not found: {}", zip.display()).into());
    }
    let meta = std::fs::metadata(zip)?;
    if meta.len() as usize > MAX_DRAFT_ZIP_BYTES {
        return Err(format!(
            "zip exceeds maximum size ({MAX_DRAFT_ZIP_BYTES} bytes): {}",
            zip.display()
        )
        .into());
    }
    let bytes = std::fs::read(zip)?;
    let file_name = zip
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "draft.zip".to_string());
    let client = ActivityClient::new(Settings::load());
    match client.send_draft_zip(&bytes, &file_name, code, console_norm.as_deref(), crashed) {
        Ok(resp) => {
            println!("HTTP {}", resp.status);
            println!("{}", resp.body);
            Ok(0)
        }
        Err(ClientError::Status { status, body }) => {
            println!("HTTP {status}");
            println!("{body}");
            Ok(1)
        }
        Err(e) => Err(Box::new(e)),
    }
}

fn run() -> Result<i32, Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Scrub { input, output, include_screenshots } => {
            let opts = ScrubOptions { include_screenshots };
            let out_path = output.clone().unwrap_or_else(|| default_scrub_output(&input));
            if !input.exists() {
                return Err(format!("input not found: {}", input.display()).into());
            }
            if input.is_dir() {
                // Scrub a directory by packing it through the draft queue
                // collector is lossy; instead pack with the core scrubber:
                // create a staging archive in memory via per-file scrubbing.
                let (bytes, report) = scrub_directory(&input, &opts)?;
                std::fs::write(&out_path, bytes)?;
                println!("{}", serde_json::json!({"output": out_path.display().to_string(), "replacements": report}));
                return Ok(0);
            }
            let raw = read_limited(&input)?;
            if extension_of(&input.to_string_lossy()) == ".zip" {
                let (bytes, report) = scrub_zip_bytes(&raw, &opts, &[])?;
                std::fs::write(&out_path, bytes)?;
                println!("{}", serde_json::json!({"output": out_path.display().to_string(), "replacements": report}));
            } else if is_binary_file(&input, &raw) {
                // Never lossy-decode binary files: copy bytes verbatim so
                // the output is not corrupted.
                std::fs::write(&out_path, &raw)?;
                println!(
                    "{}",
                    serde_json::json!({"output": out_path.display().to_string(), "replacements": BTreeMap::<String, BTreeMap<String, u64>>::new(), "binary": true})
                );
            } else {
                let text = decode_text_bytes(&raw);
                let (scrubbed, counts) = scrub_text(&text, &[]);
                std::fs::write(&out_path, scrubbed.as_bytes())?;
                let mut report: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
                if !counts.is_empty() {
                    let name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".to_string());
                    report.insert(name, counts);
                }
                println!("{}", serde_json::json!({"output": out_path.display().to_string(), "replacements": report}));
            }
            Ok(0)
        }
        Commands::Scan { input } => {
            if !input.exists() {
                return Err(format!("input not found: {}", input.display()).into());
            }
            let opts = ScrubOptions::default();
            if input.is_dir() {
                // Scan every text file under the directory with true
                // scan_pii findings (percent-decoding included).
                let mut totals: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
                for f in walk_files(&input)? {
                    let rel = f.strip_prefix(&input).unwrap_or(&f).to_string_lossy().replace('\\', "/");
                    let raw = read_limited(&f)?;
                    if extension_of(&rel) == ".zip" {
                        let report = scan_zip_bytes(&raw, &opts)?;
                        for (k, v) in report {
                            totals.insert(format!("{rel}/{k}"), v);
                        }
                    } else if !is_binary_file(&f, &raw) {
                        let counts = scan_pii(&decode_text_bytes(&raw), &[]);
                        if !counts.is_empty() {
                            totals.insert(rel, counts);
                        }
                    }
                }
                println!("{}", serde_json::to_string_pretty(&totals)?);
                return Ok(0);
            }
            let raw = read_limited(&input)?;
            if extension_of(&input.to_string_lossy()) == ".zip" {
                // True scan findings, not the scrub replacement report.
                let report = scan_zip_bytes(&raw, &opts)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if is_binary_file(&input, &raw) {
                println!("{{}}");
            } else {
                let counts = scan_pii(&decode_text_bytes(&raw), &[]);
                println!("{}", serde_json::to_string_pretty(&counts)?);
            }
            Ok(0)
        }
        Commands::Draft { action } => match action {
            DraftAction::Build { input, code, console, crashed, include_screenshots, out, expires_at } => {
                let queue = DraftQueue::new(queue_dir(out));
                let draft = build_draft(
                    &queue,
                    &input,
                    &code,
                    &console,
                    &BuildOptions { include_screenshots, crashed, expires_at },
                )?;
                println!(
                    "{}",
                    serde_json::json!({
                        "id": draft.id,
                        "status": draft.status.as_str(),
                        "run_code": draft.run_code,
                        "console": draft.console,
                        "crashed": draft.crashed,
                        "replacement_counts": draft.replacement_counts,
                        "total_replacements": draft.total_replacements(),
                        "files": draft.files.iter().map(|f| serde_json::json!({"name": f.name, "counts": f.counts, "preview": f.preview})).collect::<Vec<_>>(),
                    })
                );
                Ok(0)
            }
            DraftAction::List { out } => {
                let queue = DraftQueue::new(queue_dir(out));
                let drafts = queue.list();
                let rows: Vec<_> = drafts
                    .iter()
                    .map(|d| {
                        serde_json::json!({
                            "id": d.id,
                            "status": d.status.as_str(),
                            "run_code": d.run_code,
                            "console": d.console,
                            "crashed": d.crashed,
                            "expires_at": d.expires_at,
                            "replacement_counts": d.replacement_counts,
                            "pii_counts": d.pii_counts,
                            "mismatch_field": d.mismatch_field,
                            "files": d.files.len(),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
                Ok(0)
            }
            DraftAction::Send { draft_id, out } => {
                let queue = DraftQueue::new(queue_dir(out));
                let mut draft = match queue.load(&draft_id) {
                    Ok(d) => d,
                    Err(e) => {
                        println!(
                            "{}",
                            serde_json::json!({"id": draft_id, "status": Value::Null, "error": e.to_string()})
                        );
                        return Ok(1);
                    }
                };
                let client = ActivityClient::new(Settings::load());
                match send_draft(&queue, &client, &mut draft) {
                    Ok(status) => {
                        println!("{}", serde_json::json!({"id": draft.id, "status": status.as_str()}));
                        Ok(0)
                    }
                    Err(e) => {
                        println!("{}", serde_json::json!({"id": draft.id, "status": draft.status.as_str(), "error": e.to_string()}));
                        Ok(1)
                    }
                }
            }
            DraftAction::SendZip { zip, code, console, crashed } => {
                send_zip_command(&zip, &code, console.as_deref(), crashed)
            }
            DraftAction::BatchSend { out } => {
                let queue = DraftQueue::new(queue_dir(out));
                let client = ActivityClient::new(Settings::load());
                let results = batch_send_pending(&queue, &client);
                let rows: Vec<_> = results
                    .iter()
                    .map(|r| serde_json::json!({"id": r.draft_id, "status": r.status.as_ref().map(|s| s.as_str()), "error": r.error}))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
                if results.iter().any(|r| r.error.is_some()) {
                    Ok(1)
                } else {
                    Ok(0)
                }
            }
        },
        Commands::Status => {
            let (settings, settings_warning) = Settings::load_with_warning();
            let mut out = serde_json::json!({
                "connect_activity": settings.connect_activity,
                "send_screenshots": settings.send_screenshots,
                "auto_send_runs": settings.auto_send_runs,
                "check_github_updates": settings.check_github_updates,
                "api_base_url": settings.api_base_url,
                "device_label": settings.device_label,
                "paired": settings.token.is_some(),
                "discord_id": settings.discord_id,
                "transparency_accepted": settings.transparency_accepted,
                "kit_path_override": settings.kit_path_override,
                "settings_warning": settings_warning,
                "health": Value::Null,
            });
            if settings.connect_activity {
                let client = ActivityClient::new(settings);
                match client.health() {
                    Ok(h) => out["health"] = serde_json::json!({"ok": h.ok, "athena_configured": h.athena_configured}),
                    Err(e) => out["health_error"] = serde_json::json!(e.to_string()),
                }
            }
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(0)
        }
        Commands::HwProbe => {
            let snapshot = hw_probe::probe_hardware()?;
            println!("{}", serde_json::to_string_pretty(&snapshot)?);
            Ok(0)
        }
        Commands::Pack7z { input_dir, output } => pack_7z_command(&input_dir, &output),
        Commands::Run {
            exe,
            kit,
            game_exe,
            family,
            no_screenshots,
            include_screenshots,
            console,
            profile,
            dry_run,
            build_pin,
            expect_exe_sha256,
            mods_dir,
            mod_manifest,
        } => run_fairbench_command(
            &exe,
            kit.as_deref(),
            game_exe.as_deref(),
            family.as_deref(),
            no_screenshots,
            include_screenshots,
            console.as_deref(),
            profile.as_deref(),
            dry_run,
            build_pin.as_deref(),
            expect_exe_sha256.as_deref(),
            mods_dir.as_deref(),
            &mod_manifest,
        ),
        Commands::Flight {
            exe,
            game_exe,
            console,
            profile,
            home,
            download_tools,
            skip_warmup,
            warm_cache,
            run_code,
            fps_cap,
            dry_run,
            max_background_cpu,
            max_background_gpu,
            idle_timeout,
        } => flight_command(
            &exe,
            &game_exe,
            console.as_deref(),
            profile.as_deref(),
            home.as_deref(),
            download_tools,
            skip_warmup,
            warm_cache,
            run_code.as_deref(),
            fps_cap,
            dry_run,
            max_background_cpu,
            max_background_gpu,
            idle_timeout,
        ),
        Commands::Build {
            repo,
            commit,
            tag,
            home,
            force,
        } => build_command(
            &repo,
            commit.as_deref(),
            tag.as_deref(),
            home.as_deref(),
            force,
        ),
    }
}

fn scrub_directory(
    input: &Path,
    opts: &ScrubOptions,
) -> Result<(Vec<u8>, BTreeMap<String, BTreeMap<String, u64>>), Box<dyn std::error::Error>> {
    // Serialize per-file scrubbing into a ZIP using the draft collector on a
    // staging representation: reuse core zip scrubbing by first packing the
    // raw files with a minimal stored-method writer implemented here.
    let files = walk_files(input)?;

    // Build a stored (uncompressed) ZIP in memory, then let the core
    // scrubber rewrite it (handles nesting, pc-info, stripping, deflate).
    // File sizes are bounded before anything is read into RAM.
    let mut staging: Vec<u8> = Vec::new();
    {
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        for f in &files {
            let rel = f.strip_prefix(input).unwrap_or(f).to_string_lossy().replace('\\', "/");
            if workbench_core::scrub::is_stripped_entry(&rel, opts) {
                continue;
            }
            entries.push((rel, read_limited(f)?));
        }
        write_stored_zip(&mut staging, &entries);
    }
    let (bytes, report) = scrub_zip_bytes(&staging, opts, &[])?;
    Ok((bytes, report))
}

/// Minimal ZIP writer (stored method) sufficient for staging directory input
/// before core scrubbing. Avoids a direct `zip` dependency in the CLI crate.
fn write_stored_zip(out: &mut Vec<u8>, entries: &[(String, Vec<u8>)]) {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    let mut central: Vec<Vec<u8>> = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_bytes = name.as_bytes();
        // Local file header
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        // Central directory entry
        let mut c: Vec<u8> = Vec::new();
        c.extend_from_slice(&0x02014b50u32.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // extra
        c.extend_from_slice(&0u16.to_le_bytes()); // comment
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        c.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name_bytes);
        central.push(c);
    }
    let cd_start = out.len() as u32;
    for c in &central {
        out.extend_from_slice(c);
    }
    let cd_size = out.len() as u32 - cd_start;
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
