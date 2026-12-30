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

fn default_env_prefix(name: &str, family: scene_runner::PortFamily, probe: &scene_runner::PortBinaryProbe) -> String {
    match name {
        "mothercore" => "MOTHERCORE".to_string(),
        "tequila" => "LARP".to_string(),
        "kelvaroq" => "KELVAROQ".to_string(),
        _ => probe
            .env_prefixes
            .first()
            .map(|p| p.trim_end_matches('_').to_string())
            .or_else(|| {
                if family != scene_runner::PortFamily::Unknown {
                    scene_runner::adapter_for_family(family)
                        .default_env_prefixes()
                        .first()
                        .map(|p| p.trim_end_matches('_').to_string())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "LARP".to_string()),
    }
}

fn find_build_ready_marker(dir: &Path) -> Option<(PathBuf, String)> {
    for ancestor in dir.ancestors().take(4) {
        if let Ok(data) = fs::read(ancestor.join("build_ready.json")) {
            if let Ok(marker) = serde_json::from_slice::<serde_json::Value>(&data) {
                if let Some(commit) = marker["commit"].as_str().filter(|c| {
                    (7..=40).contains(&c.len()) && c.bytes().all(|c| c.is_ascii_hexdigit())
                }) {
                    return Some((ancestor.to_path_buf(), commit.to_string()));
                }
            }
        }
    }
    None
}

fn copy_dir_non_clobbering(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_non_clobbering(&from, &to)?;
        } else if file_type.is_file() && !to.exists() {
            fs::copy(&from, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Preserve sibling runtime DLLs and known GPU/upscaler subdirectories from
/// `src_dir` into `stage_dir`, skipping injected mods/loaders and never
/// overwriting already-staged verified runtime files (such as `D3D12Core.dll`).
fn stage_sibling_runtime_files(src_dir: &Path, stage_dir: &Path) -> Result<(), String> {
    const SKIP_FILES: &[&str] = &[
        "sdl3.dll",
        "virage.dll",
        "vicerpf_mods.dll",
        "or_loader.dll",
        "benchflight.asi",
    ];
    const RUNTIME_DIRS: &[&str] = &["dlss", "fsr", "streamline", "dittosr", "d3d12"];
    let entries = match fs::read_dir(src_dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let path = entry.path();
        let file_name = entry.file_name();
        let name_lower = file_name.to_string_lossy().to_ascii_lowercase();
        if file_type.is_file() {
            if !name_lower.ends_with(".dll") {
                continue;
            }
            if SKIP_FILES.contains(&name_lower.as_str()) || name_lower.starts_with("truekeys") {
                continue;
            }
            let dest = stage_dir.join(&file_name);
            if !dest.exists() {
                fs::copy(&path, &dest).map_err(|e| e.to_string())?;
            }
        } else if file_type.is_dir() && RUNTIME_DIRS.contains(&name_lower.as_str()) {
            copy_dir_non_clobbering(&path, &stage_dir.join(&file_name))?;
        }
    }
    Ok(())
}

fn extract_archive_license_files(
    pkg: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    relative: &str,
    stage: &Path,
) {
    let names: Vec<String> = pkg
        .file_names()
        .filter_map(|n| n.ok().map(|s| s.into_owned()))
        .collect();
    if relative.starts_with("D3D12/") {
        let dest_dir = stage.join("D3D12");
        for name in names {
            let norm = name.replace('\\', "/");
            if norm.ends_with('/') {
                continue;
            }
            let base = norm.rsplit('/').next().unwrap_or(&norm);
            let base_lower = base.to_ascii_lowercase();
            let is_top_level = !norm.contains('/');
            let is_license = matches!(
                base_lower.as_str(),
                "license.txt" | "license-code.txt" | "license"
            ) || (is_top_level
                && base_lower.starts_with("license")
                && base_lower.ends_with(".txt"));
            if !is_license {
                continue;
            }
            if let Ok(mut entry) = pkg.by_name(&name) {
                let _ = fs::create_dir_all(&dest_dir);
                if let Ok(mut out) = fs::File::create(dest_dir.join(base)) {
                    let _ = std::io::copy(&mut entry, &mut out);
                }
            }
        }
    } else if relative == "SDL3.dll" {
        for name in names {
            let norm = name.replace('\\', "/");
            if norm.ends_with('/') || norm.contains('/') {
                continue;
            }
            let lower = norm.to_ascii_lowercase();
            if matches!(lower.as_str(), "license.txt" | "license" | "copying") {
                if let Ok(mut entry) = pkg.by_name(&name) {
                    if let Ok(mut out) = fs::File::create(stage.join("SDL3.LICENSE.txt")) {
                        let _ = std::io::copy(&mut entry, &mut out);
                    }
                }
                break;
            }
        }
    }
}

/// Bare port CLIs (Tequila, Mothercore, and other SDL3/D3D12 ports built from source)
/// require Agility SDK 1.620.2 and SDL3 beside the executable.
/// Keep each staged executable and its metadata in its own runtime directory.
pub fn prepare_build_runtime(
    home: &Path,
    exe: &Path,
    allow_download: bool,
    log: &mut impl FnMut(String),
) -> Result<PathBuf, String> {
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let name = stem.to_ascii_lowercase();
    let family = scene_runner::detect_family(exe);
    let dir = exe.parent().ok_or("Build has no parent folder")?;
    let ready_marker = find_build_ready_marker(dir);
    let is_known_bare_cli = matches!(name.as_str(), "mothercore" | "tequila");
    let probe = if is_known_bare_cli {
        scene_runner::PortBinaryProbe::default()
    } else {
        scene_runner::probe_port_binary(exe)
    };
    let is_xel_xcl = matches!(
        family,
        scene_runner::PortFamily::Xel | scene_runner::PortFamily::Xcl
    );
    let needs_d3d12 = is_known_bare_cli || (probe.is_pe && probe.imports_d3d12 && !is_xel_xcl);
    let needs_sdl3 = is_known_bare_cli || (probe.is_pe && probe.imports_sdl3 && !is_xel_xcl);
    if !needs_d3d12 && !needs_sdl3 {
        return Ok(exe.to_owned());
    }
    let prefix = default_env_prefix(&name, family, &probe);
    let executable = exe
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{name}.exe"));
    let shaders_dir = if dir.join("shader-replace").is_dir() {
        dir.join("shader-replace")
    } else if dir.parent().is_some_and(|p| p.join("shader-replace").is_dir()) {
        dir.parent().unwrap().join("shader-replace")
    } else if dir
        .parent()
        .and_then(|p| p.parent())
        .is_some_and(|p| p.join("shader-replace").is_dir())
    {
        dir.parent().unwrap().parent().unwrap().join("shader-replace")
    } else if let Some((repo_root, _)) = &ready_marker {
        if repo_root.join("shader-replace").is_dir() {
            repo_root.join("shader-replace")
        } else {
            dir.join("shader-replace")
        }
    } else {
        dir.join("shader-replace")
    };
    let shaders = if name == "tequila" {
        Some(tequila_shaders(&shaders_dir)?)
    } else if shaders_dir.is_dir() {
        tequila_shaders(&shaders_dir).ok()
    } else {
        None
    };
    let mut required: Vec<(&str, &str, &str, &str, &str)> = Vec::new();
    if needs_d3d12 {
        required.push((
            "D3D12/D3D12Core.dll",
            "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0",
            D3D,
            "70489669c2bbeaf318b62d72b0ac3e753d521387bfc848c9763791c4e920bfcc",
            "build/native/bin/x64/D3D12Core.dll",
        ));
    }
    if needs_sdl3 {
        required.push((
            "SDL3.dll",
            "6cffcf8abea2d0368ac7685e1e9bdf02a4f8d02bc33f623801f5898de70c9aa1",
            SDL,
            "274a51d063f1e66dc4a529af80e52e5f9de382be3f045b84f0560d76b277f417",
            "SDL3.dll",
        ));
    }
    let needs_shader_stage = shaders.is_some() && !dir.join("shader-replace").is_dir();
    if !needs_shader_stage && required.iter().all(|(rel, ..)| dir.join(rel).is_file()) {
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
    let dest = home.join("runtimes").join(&name).join(cache_key);
    let target = dest.join(&executable);
    if dest.exists() {
        for (file, pin, _, _, _) in &required {
            let original = dir.join(file);
            let expected = if original.is_file() {
                sha256_file(&original).map_err(|e| e.to_string())?
            } else {
                (*pin).to_string()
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
                return Err("Staged shader-replace files do not match the selected build.".into());
            }
        }
        return Ok(target);
    }
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let scratch = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let stage = scratch.path();
    fs::copy(exe, stage.join(&executable)).map_err(|e| e.to_string())?;
    for (relative, _, url, checksum, member) in &required {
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
                    return Err(format!("Missing {relative}. Enable verified tool downloads (accepting the privacy notice), or provide it beside the build."));
                }
                log(format!("Fetching and verifying {relative} for {name}"));
                archive(url, checksum)?
            };
            let mut member = pkg.by_name(member).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(path).map_err(|e| e.to_string())?;
            std::io::copy(&mut member, &mut out).map_err(|e| e.to_string())?;
            drop(member);
            extract_archive_license_files(&mut pkg, relative, stage);
        }
    }
    stage_sibling_runtime_files(dir, stage)?;
    if let Some(files) = &shaders {
        stage_shaders(&shaders_dir, &stage.join("shader-replace"), files)?;
        log(format!("Verified {} shader-replace files for {name}", files.len()));
    }
    if let Some((_, commit)) = ready_marker {
        fs::create_dir(stage.join("build-info")).map_err(|e| e.to_string())?;
        let family_str = if family == scene_runner::PortFamily::Unknown {
            "larp"
        } else {
            family.as_str()
        };
        let info = serde_json::json!({"name":name,"commit":commit,"family":family_str,"envPrefix":prefix,"runExe":executable});
        fs::write(stage.join("build-info").join(format!("{name}.json")), info.to_string())
            .map_err(|e| e.to_string())?;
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

    #[test]
    fn d3d12_only_pe_does_not_require_sdl3_when_d3d12_is_present() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let exe = home.join("jaxe.exe");
        fs::write(&exe, b"MZ\x00D3D12SDKVersion\x00JAXE_CACHE_DIR\x00").unwrap();
        let mut no_net = |_: String| panic!("unexpected download");

        let err = prepare_build_runtime(home, &exe, false, &mut no_net).unwrap_err();
        assert!(err.contains("D3D12/D3D12Core.dll"), "{err}");
        assert!(!err.contains("SDL3.dll"), "{err}");

        fs::create_dir_all(home.join("D3D12")).unwrap();
        fs::write(home.join("D3D12/D3D12Core.dll"), b"d3d12").unwrap();
        assert_eq!(
            prepare_build_runtime(home, &exe, false, &mut no_net).unwrap(),
            exe
        );
        assert_eq!(fs::read_dir(home.join("runtimes/jaxe")).unwrap().count(), 0);
    }

    #[test]
    fn sibling_runtime_files_preserve_dlls_and_subdirs_without_clobbering() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let stage = tmp.path().join("stage");
        fs::create_dir_all(src.join("fsr")).unwrap();
        fs::create_dir_all(src.join("D3D12")).unwrap();
        fs::create_dir_all(stage.join("D3D12")).unwrap();

        fs::write(src.join("vcruntime140.dll"), b"vc").unwrap();
        fs::write(src.join("SDL3.dll"), b"src-sdl").unwrap();
        fs::write(src.join("virage.dll"), b"mod").unwrap();
        fs::write(src.join("vicerpf_mods.dll"), b"mod").unwrap();
        fs::write(src.join("or_loader.dll"), b"mod").unwrap();
        fs::write(src.join("truekeys_loader.dll"), b"mod").unwrap();
        fs::write(src.join("fsr/amd_fidelityfx_loader_dx12.dll"), b"fsr").unwrap();
        fs::write(src.join("D3D12/D3D12Core.dll"), b"src-core").unwrap();
        fs::write(src.join("D3D12/D3D12SDKLayers.dll"), b"layers").unwrap();
        fs::write(stage.join("D3D12/D3D12Core.dll"), b"verified-core").unwrap();

        stage_sibling_runtime_files(&src, &stage).unwrap();

        assert_eq!(fs::read(stage.join("vcruntime140.dll")).unwrap(), b"vc");
        assert_eq!(
            fs::read(stage.join("fsr/amd_fidelityfx_loader_dx12.dll")).unwrap(),
            b"fsr"
        );
        assert_eq!(
            fs::read(stage.join("D3D12/D3D12Core.dll")).unwrap(),
            b"verified-core"
        );
        assert_eq!(
            fs::read(stage.join("D3D12/D3D12SDKLayers.dll")).unwrap(),
            b"layers"
        );
        for skipped in [
            "SDL3.dll",
            "virage.dll",
            "vicerpf_mods.dll",
            "or_loader.dll",
            "truekeys_loader.dll",
        ] {
            assert!(!stage.join(skipped).exists(), "should skip {skipped}");
        }
    }

    #[test]
    fn extract_archive_license_files_preserves_upstream_licenses_when_present() {
        use std::io::Write;
        fn make_zip(entries: &[(&str, &[u8])]) -> zip::ZipArchive<Cursor<Vec<u8>>> {
            let mut buf = Vec::new();
            {
                let mut writer = zip::ZipWriter::new(Cursor::new(&mut buf));
                let opts = zip::write::SimpleFileOptions::default();
                for (name, data) in entries {
                    writer.start_file(*name, opts).unwrap();
                    writer.write_all(data).unwrap();
                }
                writer.finish().unwrap();
            }
            zip::ZipArchive::new(Cursor::new(buf)).unwrap()
        }

        let tmp = tempfile::tempdir().unwrap();
        let stage = tmp.path();

        let mut d3d_zip = make_zip(&[
            ("build/native/bin/x64/D3D12Core.dll", b"dll"),
            ("LICENSE.txt", b"ms-runtime-license"),
            ("LICENSE-CODE.txt", b"ms-code-license"),
        ]);
        extract_archive_license_files(&mut d3d_zip, "D3D12/D3D12Core.dll", stage);
        assert_eq!(
            fs::read_to_string(stage.join("D3D12/LICENSE.txt")).unwrap(),
            "ms-runtime-license"
        );
        assert_eq!(
            fs::read_to_string(stage.join("D3D12/LICENSE-CODE.txt")).unwrap(),
            "ms-code-license"
        );

        let mut sdl_zip = make_zip(&[
            ("SDL3.dll", b"sdl"),
            ("LICENSE.txt", b"zlib-license"),
        ]);
        extract_archive_license_files(&mut sdl_zip, "SDL3.dll", stage);
        assert_eq!(
            fs::read_to_string(stage.join("SDL3.LICENSE.txt")).unwrap(),
            "zlib-license"
        );

        let empty_tmp = tempfile::tempdir().unwrap();
        let mut bare_d3d = make_zip(&[("build/native/bin/x64/D3D12Core.dll", b"dll")]);
        extract_archive_license_files(&mut bare_d3d, "D3D12/D3D12Core.dll", empty_tmp.path());
        assert!(!empty_tmp.path().join("D3D12").exists());

        let mut bare_sdl = make_zip(&[("SDL3.dll", b"sdl")]);
        extract_archive_license_files(&mut bare_sdl, "SDL3.dll", empty_tmp.path());
        assert!(!empty_tmp.path().join("SDL3.LICENSE.txt").exists());
    }
}
