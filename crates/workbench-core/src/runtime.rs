// SPDX-License-Identifier: GPL-3.0-or-later
//! Download only the pinned archives, keeping third-party runtimes outside the repo and game.
use scene_runner::sha256_file;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) fn archive(url: &str, pin: &str) -> Result<zip::ZipArchive<Cursor<Vec<u8>>>, String> {
    let response = ureq::get(url)
        .timeout(Duration::from_secs(150))
        .call()
        .map_err(|e| format!("Download failed for {url}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if !hex::encode(Sha256::digest(&bytes)).eq_ignore_ascii_case(pin) {
        return Err(format!("Download verification failed for {url}"));
    }
    zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())
}

const D3D:&str="https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg";
const SDL: &str =
    "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22-win32-x64.zip";

/// Mothercore's launcher normally installs these, but Workbench builds the bare CLI.
pub fn prepare_build_runtime(
    home: &Path,
    exe: &Path,
    allow_download: bool,
    log: &mut impl FnMut(String),
) -> Result<PathBuf, String> {
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    if !stem.eq_ignore_ascii_case("mothercore") {
        return Ok(exe.to_owned());
    }
    let dir = exe.parent().ok_or("Build has no parent folder")?;
    let needs = ["D3D12/D3D12Core.dll", "SDL3.dll"];
    if needs.iter().all(|f| dir.join(f).is_file()) {
        return Ok(exe.to_owned());
    }
    let hash = sha256_file(exe).map_err(|e| e.to_string())?;
    let dest = home.join("runtimes").join("mothercore").join(&hash);
    let target = dest.join("mothercore.exe");
    if dest.exists() {
        let expected = [
            "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0",
            "6cffcf8abea2d0368ac7685e1e9bdf02a4f8d02bc33f623801f5898de70c9aa1",
        ];
        for (file, pin) in needs.iter().zip(expected) {
            let original = dir.join(file);
            let expected = if original.is_file() {
                sha256_file(&original).map_err(|e| e.to_string())?
            } else {
                pin.to_string()
            };
            if sha256_file(&dest.join(file)).ok().as_ref() != Some(&expected) {
                return Err(format!(
                    "Missing or modified runtime {}. Verify the staged build in {}.",
                    file,
                    dest.display()
                ));
            }
        }
        if sha256_file(&target).ok().as_ref() != Some(&hash) {
            return Err("Staged executable does not match the selected build".into());
        }
        return Ok(target);
    }
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let scratch = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let stage = scratch.path();
    fs::copy(exe, stage.join("mothercore.exe")).map_err(|e| e.to_string())?;
    for (url, checksum, member, relative) in [
        (
            D3D,
            "70489669c2bbeaf318b62d72b0ac3e753d521387bfc848c9763791c4e920bfcc",
            "build/native/bin/x64/D3D12Core.dll",
            needs[0],
        ),
        (
            SDL,
            "274a51d063f1e66dc4a529af80e52e5f9de382be3f045b84f0560d76b277f417",
            "SDL3.dll",
            needs[1],
        ),
    ] {
        let path = stage.join(relative);
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        if dir.join(relative).is_file() {
            fs::copy(dir.join(relative), path).map_err(|e| e.to_string())?;
        } else {
            if !allow_download {
                return Err(format!("Missing {relative}. Enable Connect and verified tool downloads, or provide it beside the build."));
            }
            log(format!("Fetching and verifying {relative} for Mothercore"));
            let mut pkg = archive(url, checksum)?;
            let mut member = pkg.by_name(member).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(path).map_err(|e| e.to_string())?;
            std::io::copy(&mut member, &mut out).map_err(|e| e.to_string())?;
        }
    }
    for ancestor in dir.ancestors().take(4) {
        if let Ok(data) = fs::read(ancestor.join("build_ready.json")) {
            if let Ok(marker) = serde_json::from_slice::<serde_json::Value>(&data) {
                if let Some(commit) = marker["commit"].as_str().filter(|c| {
                    (7..=40).contains(&c.len()) && c.bytes().all(|c| c.is_ascii_hexdigit())
                }) {
                    fs::create_dir(stage.join("build-info")).map_err(|e| e.to_string())?;
                    let info = serde_json::json!({"name":"mothercore","commit":commit,"family":"larp","envPrefix":"MOTHERCORE","runExe":"mothercore.exe"});
                    fs::write(stage.join("build-info/mothercore.json"), info.to_string())
                        .map_err(|e| e.to_string())?;
                    break;
                }
            }
        }
    }
    fs::rename(stage, &dest)
        .map_err(|e| format!("Could not stage Mothercore in {}: {e}", dest.display()))?;
    Ok(target)
}

/// Check the actual game and build folders before starting a scored run.
/// A local diagnostic may still run with a warning. No files are modified.
pub fn check_run_folders(
    game: &Path,
    build: &Path,
    claimed: bool,
    log: &mut impl FnMut(String),
) -> Result<(), String> {
    let game_dir = game.parent().ok_or("Choose a game executable.")?;
    let build_dir = build.parent().ok_or("Choose a build executable.")?;
    let mods = game_dir.join("mods");
    let report = scene_runner::scan_mods_read_only(game_dir, build_dir, Some(&mods), !claimed);
    if report.or_loader_detected {
        log("Found or_loader. Check for conflicting mods before benchmarking.".into());
    }
    let mut reasons = Vec::new();
    if report.truekeys_detected {
        reasons.push("TrueKeys files or logs");
    }
    if report.vicerpf_detected {
        reasons.push("ViceRPF loader files");
    }
    if report.leftover_virage_dll {
        reasons.push("leftover VIrage or BenchFlight plug-in");
    }
    if !report.stray_dlls.is_empty() && !report.leftover_virage_dll {
        reasons.push("extra mod DLL or ASI files");
    }
    if !reasons.is_empty() {
        let message = format!(
            "Found {}. Choose a clean game and build folder for a claim.",
            reasons.join(", ")
        );
        if report.blocking_violation {
            return Err(format!(
                "{message} You can still run a local diagnostic without a code."
            ));
        }
        log(format!("Local diagnostic only. {message}"));
    }
    Ok(())
}

#[cfg(test)]
mod preflight_tests {
    use super::*;

    #[test]
    fn clean_claims_block_mods_without_changing_files_or_local_diagnostics() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let exe = dir.join("build.exe");
        let game = dir.join("game.exe");
        let mut messages = Vec::new();
        let mut log = |line| messages.push(line);
        check_run_folders(&game, &exe, true, &mut log).unwrap();
        let ini = dir.join("truekeys.ini");
        fs::write(&ini, b"local").unwrap();
        let err = check_run_folders(&game, &exe, true, &mut log).unwrap_err();
        assert!(err.contains("TrueKeys"));
        check_run_folders(&game, &exe, false, &mut log).unwrap();
        assert!(messages[0].contains("Local diagnostic"));
        assert_eq!(fs::read(ini).unwrap(), b"local");
    }
}
