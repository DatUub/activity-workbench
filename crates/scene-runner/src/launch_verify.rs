// SPDX-License-Identifier: GPL-3.0-or-later
//! Launch-time verification of a `BuildPin` against the executable on
//! disk and of `ModManifest` declarations against entry files in a
//! mods directory.
//!
//! Pin rule: when a pin is supplied, the expected SHA-256 is compared
//! against the SHA-256 computed from the exe file itself. A pin whose
//! `actual_sha256` field was pre-populated (for example at download
//! time) must also agree with the bytes on disk. A missing or
//! unreadable exe yields no actual hash and refuses the launch.
//!
//! Manifest rule: each declaration names a relative entry file and a
//! pinned SHA-256. The entry is hashed from disk and compared. DLLs
//! sitting in the mods directory top level that no declaration names
//! are reported as undeclared. Verification here only evaluates and
//! reports; `scan_mods_with_manifests` folds the outcome into the
//! existing `ModScanReport` blocking evidence, and the CLI folds it
//! into its plan JSON.

use activity_core::build_pin::BuildPin;
use activity_core::mod_manifest::{
    load_mod_manifest_file, normalize_sha256_hex, ModManifest,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::adapter::RunnerError;

/// Streamed SHA-256 of one file, lowercase hex. Errors propagate so
/// callers can tell a missing exe from a mismatched one.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildPinVerificationStatus {
    Verified,
    Mismatch,
    MissingActual,
    InvalidPin,
}

impl BuildPinVerificationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Mismatch => "mismatch",
            Self::MissingActual => "missing_actual",
            Self::InvalidPin => "invalid_pin",
        }
    }
}

/// Outcome of comparing one pin against the exe on disk. Returned on
/// success by [`verify_build_pin`]; [`evaluate_build_pin`] returns it
/// for every outcome so plan JSON can record a refusal faithfully.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildPinVerification {
    pub runtime: String,
    pub exe_path: PathBuf,
    pub expected_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    pub status: BuildPinVerificationStatus,
    pub detail: String,
}

/// Evaluate one pin against `exe_path` without refusing. The actual
/// hash always comes from the file on disk, never from the pin claim.
pub fn evaluate_build_pin(exe_path: &Path, pin: &BuildPin) -> BuildPinVerification {
    let base = BuildPinVerification {
        runtime: pin.runtime.clone(),
        exe_path: exe_path.to_path_buf(),
        expected_sha256: pin.expected_sha256.trim().to_ascii_lowercase(),
        actual_sha256: None,
        status: BuildPinVerificationStatus::InvalidPin,
        detail: String::new(),
    };
    if let Err(e) = pin.validate() {
        return BuildPinVerification {
            detail: format!("invalid build pin: {e}"),
            ..base
        };
    }
    let expected =
        normalize_sha256_hex(&pin.expected_sha256).expect("validate guarantees the shape");
    let claimed_actual = pin
        .actual_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(normalize_sha256_hex);
    match sha256_file(exe_path) {
        Err(e) => BuildPinVerification {
            status: BuildPinVerificationStatus::MissingActual,
            detail: format!(
                "cannot compute actual sha256 of {}: {e}",
                exe_path.display()
            ),
            ..base
        },
        Ok(computed) => {
            if computed != expected {
                BuildPinVerification {
                    status: BuildPinVerificationStatus::Mismatch,
                    actual_sha256: Some(computed.clone()),
                    detail: format!(
                        "exe sha256 mismatch: expected {expected}, actual {computed}"
                    ),
                    ..base
                }
            } else if let Some(claimed) = claimed_actual.filter(|c| *c != computed) {
                BuildPinVerification {
                    status: BuildPinVerificationStatus::Mismatch,
                    actual_sha256: Some(computed.clone()),
                    detail: format!(
                        "pin actual_sha256 {claimed} disagrees with exe on disk {computed}"
                    ),
                    ..base
                }
            } else {
                BuildPinVerification {
                    status: BuildPinVerificationStatus::Verified,
                    actual_sha256: Some(computed),
                    detail: "expected sha256 matches exe on disk".to_string(),
                    ..base
                }
            }
        }
    }
}

/// Refusing form of [`evaluate_build_pin`]: any non-verified outcome
/// becomes a typed [`RunnerError::BuildPinMismatch`].
pub fn verify_build_pin(
    exe_path: &Path,
    pin: &BuildPin,
) -> Result<BuildPinVerification, RunnerError> {
    let eval = evaluate_build_pin(exe_path, pin);
    if eval.status == BuildPinVerificationStatus::Verified {
        Ok(eval)
    } else {
        Err(RunnerError::BuildPinMismatch(format!(
            "build pin verification failed for runtime {:?} exe {}: {} ({})",
            eval.runtime,
            exe_path.display(),
            eval.status.as_str(),
            eval.detail
        )))
    }
}

/// One manifest plus the directory its relative entry resolves
/// against. Discovery sets the base to the `mod.json` parent;
/// caller-supplied manifests get the mods directory as base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredModManifest {
    pub base_dir: PathBuf,
    pub manifest: ModManifest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifestMismatch {
    pub mod_id: String,
    pub entry: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifestVerification {
    #[serde(default)]
    pub verified_ids: Vec<String>,
    #[serde(default)]
    pub mismatches: Vec<ModManifestMismatch>,
    #[serde(default)]
    pub undeclared_dlls: Vec<String>,
    #[serde(default)]
    pub declared_entries: Vec<String>,
}

impl ModManifestVerification {
    pub fn is_clean(&self) -> bool {
        self.mismatches.is_empty() && self.undeclared_dlls.is_empty()
    }

    /// One-line-per-hit rendering for `ModScanReport` string evidence.
    pub fn mismatch_lines(&self) -> Vec<String> {
        self.mismatches
            .iter()
            .map(|m| {
                format!(
                    "{} {}: {}",
                    m.mod_id, m.entry, m.detail
                )
            })
            .collect()
    }
}

/// Loader DLL names the mods scanner already reports through its own
/// dedicated markers. They are never also listed as undeclared.
const SPECIALLY_HANDLED_DLLS: [&str; 3] = [
    "vicerpf_mods.dll",
    "or_loader.dll",
    "virage.dll",
];

/// Discover `mod.json` declarations for one mods directory:
/// `mods_dir/mod.json` plus `mods_dir/<subdir>/mod.json` one level
/// down, in path order. Files that fail to load become mismatch
/// records instead of declarations, so a broken declaration is
/// visible evidence rather than silently skipped.
pub fn discover_mod_manifests(
    mods_dir: &Path,
) -> (Vec<DeclaredModManifest>, Vec<ModManifestMismatch>) {
    let mut declarations = Vec::new();
    let mut mismatches = Vec::new();
    if !mods_dir.is_dir() {
        return (declarations, mismatches);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    let top = mods_dir.join("mod.json");
    if top.is_file() {
        candidates.push(top);
    }
    if let Ok(entries) = std::fs::read_dir(mods_dir) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort();
        for dir in subdirs {
            let candidate = dir.join("mod.json");
            if candidate.is_file() {
                candidates.push(candidate);
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    for path in candidates {
        let base_dir = path
            .parent()
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| mods_dir.to_path_buf());
        match load_mod_manifest_file(&path) {
            Ok(manifest) => declarations.push(DeclaredModManifest { base_dir, manifest }),
            Err(e) => mismatches.push(ModManifestMismatch {
                mod_id: path.display().to_string(),
                entry: "mod.json".to_string(),
                expected_sha256: None,
                actual_sha256: None,
                detail: format!("mod.json failed to load: {e}"),
            }),
        }
    }
    (declarations, mismatches)
}

/// Bases for caller-supplied manifests: the mods directory when one
/// is set, otherwise `<exe_dir>/mods`.
pub fn declared_from_supplied(
    mods_dir: Option<&Path>,
    exe_dir: &Path,
    supplied: &[ModManifest],
) -> Vec<DeclaredModManifest> {
    let base = match mods_dir {
        Some(md) => md.to_path_buf(),
        None => exe_dir.join("mods"),
    };
    supplied
        .iter()
        .map(|manifest| DeclaredModManifest {
            base_dir: base.clone(),
            manifest: manifest.clone(),
        })
        .collect()
}

/// Verify declared entry hashes and list undeclared top-level DLLs.
/// `discovery_mismatches` carries records for `mod.json` files that
/// failed to load during discovery; they pass through into the
/// result. Declared-base subdirectories are hashed from their own
/// base, while the undeclared scan mirrors the existing scanner and
/// only looks at the top level of `undeclared_scan_dir`.
pub fn evaluate_declared_mod_manifests(
    declarations: &[DeclaredModManifest],
    mut discovery_mismatches: Vec<ModManifestMismatch>,
    undeclared_scan_dir: Option<&Path>,
) -> ModManifestVerification {
    let mut out = ModManifestVerification {
        mismatches: std::mem::take(&mut discovery_mismatches),
        ..Default::default()
    };
    let mut declared_basenames: BTreeSet<String> = BTreeSet::new();
    let mut declared_entries: BTreeSet<String> = BTreeSet::new();
    let mut verified: BTreeSet<String> = BTreeSet::new();

    for decl in declarations {
        let manifest = &decl.manifest;
        let mod_id = {
            let id = manifest.id.trim();
            if id.is_empty() {
                "<unknown>".to_string()
            } else {
                id.to_string()
            }
        };
        declared_entries.insert(manifest.entry.trim().to_string());
        if let Some(name) = Path::new(manifest.entry.trim())
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
        {
            declared_basenames.insert(name);
        }
        if let Err(e) = manifest.validate() {
            out.mismatches.push(ModManifestMismatch {
                mod_id,
                entry: manifest.entry.clone(),
                expected_sha256: Some(manifest.sha256.clone()),
                actual_sha256: None,
                detail: format!("declared manifest is invalid: {e}"),
            });
            continue;
        }
        let expected = normalize_sha256_hex(&manifest.sha256)
            .expect("validate guarantees the declared shape");
        let entry_path = decl.base_dir.join(manifest.entry.trim());
        match sha256_file(&entry_path) {
            Err(e) => out.mismatches.push(ModManifestMismatch {
                mod_id,
                entry: manifest.entry.clone(),
                expected_sha256: Some(expected),
                actual_sha256: None,
                detail: format!(
                    "declared entry {} missing or unreadable ({}): {e}",
                    entry_path.display(),
                    manifest.entry
                ),
            }),
            Ok(actual) if actual == expected => {
                verified.insert(mod_id);
            }
            Ok(actual) => out.mismatches.push(ModManifestMismatch {
                mod_id,
                entry: manifest.entry.clone(),
                expected_sha256: Some(expected.clone()),
                actual_sha256: Some(actual.clone()),
                detail: format!("entry sha256 mismatch: expected {expected}, actual {actual}"),
            }),
        }
    }

    if let Some(dir) = undeclared_scan_dir {
        if dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    let low = name.to_ascii_lowercase();
                    if !low.ends_with(".dll") {
                        continue;
                    }
                    if SPECIALLY_HANDLED_DLLS.contains(&low.as_str()) {
                        continue;
                    }
                    if declared_basenames.contains(&low) {
                        continue;
                    }
                    out.undeclared_dlls.push(name);
                }
            }
        }
    }

    out.verified_ids = verified.into_iter().collect();
    out.declared_entries = declared_entries.into_iter().collect();
    out.undeclared_dlls.sort();
    out.undeclared_dlls.dedup();
    out.mismatches.sort_by(|a, b| {
        a.mod_id
            .cmp(&b.mod_id)
            .then_with(|| a.entry.cmp(&b.entry))
            .then_with(|| a.detail.cmp(&b.detail))
    });
    out
}

/// Refusing form for callers that treat a declared-hash mismatch as
/// a hard launch failure. Undeclared DLLs alone do not refuse here;
/// they are contamination evidence for the scan report to block on.
pub fn verify_declared_mod_manifests(
    declarations: &[DeclaredModManifest],
    discovery_mismatches: Vec<ModManifestMismatch>,
    undeclared_scan_dir: Option<&Path>,
) -> Result<ModManifestVerification, RunnerError> {
    let eval =
        evaluate_declared_mod_manifests(declarations, discovery_mismatches, undeclared_scan_dir);
    if eval.mismatches.is_empty() {
        Ok(eval)
    } else {
        Err(RunnerError::ModManifestMismatch(format!(
            "mod manifest verification failed: {}",
            eval.mismatch_lines().join("; ")
        )))
    }
}
