// SPDX-License-Identifier: GPL-3.0-or-later
//! Download only the pinned archives, keeping third-party runtimes outside the repo and game.
use scene_runner::sha256_file;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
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

// Tequila's run command opens shader-replace before entering the game.
// Its build script places the replacements next to the compiled executable,
// with optional raw shadows and a driver-specific variant in subdirectories.
type ShaderFiles = BTreeMap<PathBuf, String>;

fn tequila_shaders(root: &Path) -> Result<ShaderFiles, String> {
    let mut shaders = ShaderFiles::new();
    for variant in ["", "raw", "nvidia-od"] {
        let folder = root.join(variant);
        if !variant.is_empty() && !folder.exists() {
            continue;
        }
        let entries = fs::read_dir(&folder)
            .map_err(|e| format!("Tequila needs its shader-replace folder. {}: {e}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("dxil" | "views" | "interface" | "cbvs" | "srvs" | "tsrvs" | "tuavs")
            ) {
                continue;
            }
            if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
                return Err(format!("Expected a shader file at {}", path.display()));
            }
            let relative = Path::new(variant).join(entry.file_name());
            shaders.insert(relative, sha256_file(&path).map_err(|e| e.to_string())?);
        }
    }
    if !shaders.keys().any(|p| p.components().count() == 1 && p.extension().is_some_and(|e| e == "dxil")) {
        return Err("Tequila needs compiled .dxil files in shader-replace beside tequila.exe.".into());
    }
    Ok(shaders)
}

fn stage_shaders(source: &Path, target: &Path, shaders: &ShaderFiles) -> Result<(), String> {
    for relative in shaders.keys() {
        let out = target.join(relative);
        fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::copy(source.join(relative), out).map_err(|e| e.to_string())?;
    }
    if tequila_shaders(target)? != *shaders {
        return Err("The staged Tequila shaders changed during preparation.".into());
    }
    Ok(())
}

/// The bare Tequila and Mothercore CLIs require Agility SDK 1.620.2 and SDL3.
/// Keep each executable and its metadata in its own runtime directory.
pub fn prepare_build_runtime(
    home: &Path,
    exe: &Path,
    allow_download: bool,
    log: &mut impl FnMut(String),
) -> Result<PathBuf, String> {
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let (name, prefix) = match stem.to_ascii_lowercase().as_str() {
        "mothercore" => ("mothercore", "MOTHERCORE"),
        "tequila" => ("tequila", "LARP"),
        _ => return Ok(exe.to_owned()),
    };
    let executable = format!("{name}.exe");
    let dir = exe.parent().ok_or("Build has no parent folder")?;
    let shaders_dir = dir.join("shader-replace");
    let shaders = if name == "tequila" {
        Some(tequila_shaders(&shaders_dir)?)
    } else {
        None
    };
    let needs = ["D3D12/D3D12Core.dll", "SDL3.dll"];
    if needs.iter().all(|f| dir.join(f).is_file()) {
        return Ok(exe.to_owned());
    }
    let hash = sha256_file(exe).map_err(|e| e.to_string())?;
    let cache_key = if let Some(files) = &shaders {
        let mut digest = Sha256::new();
        digest.update(hash.as_bytes());
        for (path, sha) in files {
            digest.update(path.as_os_str().as_encoded_bytes());
            digest.update([0]);
            digest.update(sha.as_bytes());
        }
        hex::encode(digest.finalize())
    } else {
        hash.clone()
    };
    let dest = home.join("runtimes").join(name).join(cache_key);
    let target = dest.join(&executable);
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
        if let Some(files) = &shaders {
            if tequila_shaders(&dest.join("shader-replace"))? != *files {
                return Err("Staged Tequila shaders do not match the selected build.".into());
            }
        }
        return Ok(target);
    }
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let scratch = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let stage = scratch.path();
    fs::copy(exe, stage.join(&executable)).map_err(|e| e.to_string())?;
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
            let filename = url.rsplit('/').next().unwrap();
            let local = home.join("tools").join("runtime-packages").join(filename);
            let mut pkg = if local.is_file() {
                log(format!("Verifying cached {relative} for {name}"));
                let mut bytes = Vec::new();
                fs::File::open(&local)
                    .and_then(|f| f.take(128 * 1024 * 1024 + 1).read_to_end(&mut bytes))
                    .map_err(|e| e.to_string())?;
                if !hex::encode(Sha256::digest(&bytes)).eq_ignore_ascii_case(checksum) {
                    return Err(format!("Cached package verification failed for {filename}"));
                }
                zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?
            } else {
                if !allow_download {
                    return Err(format!("Missing {relative}. Enable Connect and verified tool downloads, or provide it beside the build."));
                }
                log(format!("Fetching and verifying {relative} for {name}"));
                archive(url, checksum)?
            };
            let mut member = pkg.by_name(member).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(path).map_err(|e| e.to_string())?;
            std::io::copy(&mut member, &mut out).map_err(|e| e.to_string())?;
        }
    }
    if let Some(files) = &shaders {
        stage_shaders(&shaders_dir, &stage.join("shader-replace"), files)?;
        log(format!("Verified {} Tequila shader files", files.len()));
    }
    for ancestor in dir.ancestors().take(4) {
        if let Ok(data) = fs::read(ancestor.join("build_ready.json")) {
            if let Ok(marker) = serde_json::from_slice::<serde_json::Value>(&data) {
                if let Some(commit) = marker["commit"].as_str().filter(|c| {
                    (7..=40).contains(&c.len()) && c.bytes().all(|c| c.is_ascii_hexdigit())
                }) {
                    fs::create_dir(stage.join("build-info")).map_err(|e| e.to_string())?;
                    let info = serde_json::json!({"name":name,"commit":commit,"family":"larp","envPrefix":prefix,"runExe":executable});
                    fs::write(stage.join("build-info").join(format!("{name}.json")), info.to_string())
                        .map_err(|e| e.to_string())?;
                    break;
                }
            }
        }
    }
    fs::rename(stage, &dest)
        .map_err(|e| format!("Could not stage {name} in {}: {e}", dest.display()))?;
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
    check_folders(game, build, claimed, false, log)
}

pub(crate) fn check_folders(
    game: &Path,
    build: &Path,
    claimed: bool,
    freecam: bool,
    log: &mut impl FnMut(String),
) -> Result<(), String> {
    let game_dir = game.parent().ok_or("Choose a game executable.")?;
    let build_dir = build.parent().ok_or("Choose a build executable.")?;
    let mods = game_dir.join("mods");
    let report = scene_runner::scan_mods_read_only(game_dir, build_dir, Some(&mods), !claimed);
    if freecam && report.suspected_truekeys_loader {
        return Err("Freecam stopped. The game's amd_fidelityfx_loader_xbox.dll looks replaced and may load TrueKeys. Choose a clean game folder. No files were changed.".into());
    }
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
            if freecam {
                return Err(message);
            }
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
    fn tequila_stages_compiled_shaders_and_detects_changes() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let staged = temp.path().join("staged");
        for part in ["", "raw", "nvidia-od"] {
            let dir = source.join(part);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("fixed.compute.dxil"), b"shader").unwrap();
        }
        fs::write(source.join("fixed.compute.views"), b"views").unwrap();
        fs::write(source.join("unrelated.dll"), b"excluded").unwrap();
        let shaders = tequila_shaders(&source).unwrap();
        assert_eq!(shaders.len(), 4);
        stage_shaders(&source, &staged, &shaders).unwrap();
        assert!(!staged.join("unrelated.dll").exists());
        fs::write(staged.join("raw/fixed.compute.dxil"), b"changed").unwrap();
        assert_ne!(tequila_shaders(&staged).unwrap(), shaders);
    }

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
