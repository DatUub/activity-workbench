// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only pre-flight scanner for `truekeys`, `vicerpf-modloader`,
//! `or_loader`, stray DLL/ASI mods, and leftover `virage.dll` /
//! `BenchFlight.asi` files.
//!
//! Strictly read-only: never creates, edits, or deletes anything inside
//! `game_dir`.
//!
//! Detection rules added for `vicerpf-modloader`, spec-inspired only:
//! the loader file `vicerpf_mods.dll`, the `mods\rpf` and `mods\loose`
//! directory trees under a `mods` directory, and the log file
//! `vicerpf_mods.log`. Any hit is blocking on official runs, exactly
//! like `truekeys`, because the loader redirects what the title reads.
//!
//! `or_loader.dll` is recorded as a collision-risk warning only. It
//! shares the loose-file `mods` space, so two loaders can fight over
//! the same file, but a lone `or_loader.dll` does not block a run. If
//! it appears together with `truekeys`, `vicerpf`, a leftover
//! `virage.dll`, or any stray mod, those hits block the run as before.

use activity_core::mod_manifest::ModManifest;
use crate::adapter::ModScanReport;
use crate::launch_verify::{
    declared_from_supplied, discover_mod_manifests, evaluate_declared_mod_manifests,
};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const TRUEKEYS_LOADER_DLL: &str = "amd_fidelityfx_loader_xbox.dll";
const TRUEKEYS_SIZE_THRESHOLD: u64 = 64 * 1024;
const MAX_SIGNATURE_READ_BYTES: u64 = 4 * 1024 * 1024;
const VICERPF_LOADER_DLL: &str = "vicerpf_mods.dll";
const VICERPF_LOG: &str = "vicerpf_mods.log";
const OR_LOADER_DLL: &str = "or_loader.dll";
const VICERPF_TREE_SEGMENTS: [&str; 2] = ["rpf", "loose"];

fn contains_ascii_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn check_loader_dll_signature(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > TRUEKEYS_SIZE_THRESHOLD {
        return Some(format!(
            "{TRUEKEYS_LOADER_DLL} size {} bytes exceeds stock threshold",
            meta.len()
        ));
    }
    let mut f = std::fs::File::open(path).ok()?;
    let to_read = meta.len().min(MAX_SIGNATURE_READ_BYTES) as usize;
    let mut buf = vec![0u8; to_read];
    let n = f.read(&mut buf).ok()?;
    let slice = &buf[..n];
    if contains_ascii_bytes(slice, b"truekeys-runtime")
        || contains_ascii_bytes(slice, b"truekeys_dll_main")
    {
        return Some(format!("{TRUEKEYS_LOADER_DLL} contains truekeys marker"));
    }
    None
}

fn is_named_mods_dir(path: &Path) -> bool {
    path.file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case("mods"))
        .unwrap_or(false)
}

/// Candidate `mods` roots whose `rpf` and `loose` subtrees are a
/// `vicerpf-modloader` fingerprint: `game_dir\mods`, `exe_dir\mods`,
/// the optional `mods_dir`, and any scanned root that is itself
/// named `mods`.
fn mods_roots(
    game_dir: &Path,
    exe_dir: &Path,
    mods_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |path: PathBuf| {
        if path.is_dir() && !roots.contains(&path) {
            roots.push(path);
        }
    };
    push(game_dir.join("mods"));
    push(exe_dir.join("mods"));
    if let Some(md) = mods_dir {
        push(md.join("mods"));
        push(md.to_path_buf());
    }
    if is_named_mods_dir(game_dir) {
        push(game_dir.to_path_buf());
    }
    if is_named_mods_dir(exe_dir) {
        push(exe_dir.to_path_buf());
    }
    roots
}

/// Scan `game_dir`, `exe_dir`, and optional `mods_dir` without modifying files.
///
/// Official runs (`allow_diagnostic_mods = false`) set `blocking_violation = true`
/// when `truekeys`, `vicerpf`, stray mods, or leftover `virage.dll` are
/// found. A lone `or_loader.dll` is a warning only and never blocks.
pub fn scan_mods_read_only(
    game_dir: &Path,
    exe_dir: &Path,
    mods_dir: Option<&Path>,
    allow_diagnostic_mods: bool,
) -> ModScanReport {
    let mut report = ModScanReport::default();

    // 1. Check game_dir for truekeys artifacts (read-only).
    if game_dir.is_dir() {
        let ini_path = game_dir.join("truekeys.ini");
        if ini_path.exists() {
            report.truekeys_detected = true;
            report.truekeys_markers.push("truekeys.ini".to_string());
        }
        let loader_path = game_dir.join(TRUEKEYS_LOADER_DLL);
        if let Some(reason) = check_loader_dll_signature(&loader_path) {
            report.truekeys_detected = true;
            report.suspected_truekeys_loader = true;
            report.truekeys_markers.push(reason);
        }
        if let Ok(entries) = std::fs::read_dir(game_dir) {
            let mut found_run_log = false;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !found_run_log && name.starts_with("truekeys-run") && name.ends_with(".log") {
                    found_run_log = true;
                    report.truekeys_detected = true;
                    report.truekeys_markers.push("truekeys-run*.log".to_string());
                }
            }
        }
        // vicerpf-modloader and or_loader artifacts sitting in the game
        // folder, next to the title executable.
        if game_dir.join(VICERPF_LOADER_DLL).is_file() {
            report.vicerpf_detected = true;
            report.vicerpf_markers.push(VICERPF_LOADER_DLL.to_string());
        }
        if game_dir.join(VICERPF_LOG).is_file() {
            report.vicerpf_detected = true;
            report.vicerpf_markers.push(VICERPF_LOG.to_string());
        }
        if game_dir.join(OR_LOADER_DLL).is_file() {
            report.or_loader_detected = true;
            report.or_loader_markers.push(OR_LOADER_DLL.to_string());
        }
    }

    // 1b. Check `mods` trees for the `rpf` and `loose` subtrees that
    // vicerpf-modloader uses for rebuilt archives and loose files.
    for root in mods_roots(game_dir, exe_dir, mods_dir) {
        for segment in VICERPF_TREE_SEGMENTS {
            if root.join(segment).is_dir() {
                report.vicerpf_detected = true;
                report.vicerpf_markers.push(format!("mods/{segment}"));
            }
        }
    }

    // 2. Check exe_dir and optional mods_dir for leftover virage / stray ASI/DLLs.
    let mut dirs_to_check: Vec<(&Path, bool)> = Vec::new();
    if exe_dir.is_dir() {
        dirs_to_check.push((exe_dir, false));
    }
    if let Some(md) = mods_dir {
        if md.is_dir() {
            dirs_to_check.push((md, true));
        }
    }
    let exe_mods = exe_dir.join("mods");
    if exe_mods.is_dir() && mods_dir != Some(exe_mods.as_path()) {
        dirs_to_check.push((exe_mods.as_path(), true));
    }

    for (dir, is_mods_dir) in dirs_to_check {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let low = name.to_ascii_lowercase();
            if low == VICERPF_LOADER_DLL || low == VICERPF_LOG {
                // Recorded as a vicerpf hit, not as a stray. The
                // blocking flag below treats it like truekeys.
                report.vicerpf_detected = true;
                report.vicerpf_markers.push(low);
                continue;
            }
            if low == OR_LOADER_DLL {
                // Collision-risk warning only. Kept out of stray_dlls so
                // a lone or_loader.dll never blocks a run by itself.
                report.or_loader_detected = true;
                report.or_loader_markers.push(low);
                continue;
            }
            if low == "virage.dll" || low == "benchflight.asi" {
                report.leftover_virage_dll = true;
                report.stray_dlls.push(name);
                continue;
            }
            if low.ends_with(".asi") || (is_mods_dir && low.ends_with(".dll")) {
                report.stray_dlls.push(name);
            }
        }
    }
    report.stray_dlls.sort();
    report.stray_dlls.dedup();
    report.vicerpf_markers.sort();
    report.vicerpf_markers.dedup();
    report.or_loader_markers.sort();
    report.or_loader_markers.dedup();

    // or_loader_detected is deliberately absent here. A lone or_loader
    // is a warning. Combined with any hit below, the run still blocks
    // on that other hit, and the warning stays in the report.
    let has_violation = report.truekeys_detected
        || report.vicerpf_detected
        || report.leftover_virage_dll
        || !report.stray_dlls.is_empty();
    report.blocking_violation = has_violation && !allow_diagnostic_mods;
    report
}

/// [`scan_mods_read_only`] plus `ModManifest` declaration evidence.
///
/// Declarations come from the caller-supplied list (based in
/// `mods_dir`, or `<exe_dir>/mods` when no mods dir is set) and from
/// any `mod.json` files discovered under `mods_dir`. When at least
/// one declaration exists (including a `mod.json` that failed to
/// load), each declared entry is hashed and compared with its pin:
/// verified ids land in `verified_mod_ids` and their entry files are
/// removed from `stray_dlls`; failures land in
/// `mod_manifest_mismatches` and block official runs; top-level
/// mods-directory DLLs no declaration names land in
/// `undeclared_dlls` (and stay in `stray_dlls` as before). With no
/// declarations at all this returns the plain scan report unchanged.
pub fn scan_mods_with_manifests(
    game_dir: &Path,
    exe_dir: &Path,
    mods_dir: Option<&Path>,
    allow_diagnostic_mods: bool,
    supplied_manifests: &[ModManifest],
) -> ModScanReport {
    let mut report = scan_mods_read_only(game_dir, exe_dir, mods_dir, allow_diagnostic_mods);

    let mut declarations = declared_from_supplied(mods_dir, exe_dir, supplied_manifests);
    let mut discovery_mismatches = Vec::new();
    if let Some(md) = mods_dir {
        let (found, errors) = discover_mod_manifests(md);
        declarations.extend(found);
        discovery_mismatches = errors;
    }
    if declarations.is_empty() && discovery_mismatches.is_empty() {
        return report;
    }

    let eval = evaluate_declared_mod_manifests(
        &declarations,
        discovery_mismatches,
        mods_dir,
    );
    let verified_set: BTreeSet<String> = eval.verified_ids.iter().cloned().collect();
    let verified_basenames: BTreeSet<String> = declarations
        .iter()
        .filter(|d| verified_set.contains(d.manifest.id.trim()))
        .filter_map(|d| {
            Path::new(d.manifest.entry.trim())
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
        })
        .collect();
    if !verified_basenames.is_empty() {
        report.stray_dlls.retain(|name| {
            !verified_basenames.contains(&name.to_ascii_lowercase())
        });
    }
    let mismatch_lines = eval.mismatch_lines();
    report.verified_mod_ids = eval.verified_ids;
    report.mod_manifest_mismatches = mismatch_lines;
    report.undeclared_dlls = eval.undeclared_dlls;

    let has_violation = report.truekeys_detected
        || report.vicerpf_detected
        || report.leftover_virage_dll
        || !report.stray_dlls.is_empty()
        || !report.mod_manifest_mismatches.is_empty();
    report.blocking_violation = has_violation && !allow_diagnostic_mods;
    report
}
