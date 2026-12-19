//! Read-only pre-flight scanner for `truekeys`, stray DLL/ASI mods, and
//! leftover `virage.dll` / `BenchFlight.asi` files.
//!
//! Strictly read-only: never creates, edits, or deletes anything inside
//! `game_dir`.

use crate::adapter::ModScanReport;
use std::io::Read;
use std::path::Path;

const TRUEKEYS_LOADER_DLL: &str = "amd_fidelityfx_loader_xbox.dll";
const TRUEKEYS_SIZE_THRESHOLD: u64 = 64 * 1024;
const MAX_SIGNATURE_READ_BYTES: u64 = 4 * 1024 * 1024;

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

/// Scan `game_dir`, `exe_dir`, and optional `mods_dir` without modifying files.
///
/// Official runs (`allow_diagnostic_mods = false`) set `blocking_violation = true`
/// when `truekeys`, stray mods, or leftover `virage.dll` are found.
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
            if low == "virage.dll" || low == "benchflight.asi" {
                report.leftover_virage_dll = true;
                report.stray_dlls.push(name);
                continue;
            }
            if is_mods_dir && (low.ends_with(".dll") || low.ends_with(".asi")) {
                report.stray_dlls.push(name);
            } else if !is_mods_dir && low.ends_with(".asi") {
                report.stray_dlls.push(name);
            }
        }
    }
    report.stray_dlls.sort();
    report.stray_dlls.dedup();

    let has_violation =
        report.truekeys_detected || report.leftover_virage_dll || !report.stray_dlls.is_empty();
    report.blocking_violation = has_violation && !allow_diagnostic_mods;
    report
}
