// SPDX-License-Identifier: GPL-3.0-or-later
//! Typed contamination findings from a scene-runner mod scan and from
//! declared `mod.json` manifests.
//!
//! `parity-auditor` does not depend on `scene-runner`, so callers map
//! the `ModScanReport` fields across into `ModScanEvidence` and pass
//! declared manifests plus actual entry-file hashes in. This module
//! turns that evidence into findings the enforcer path can surface as
//! evidence, and as lossy shortcuts for Lead review.
//!
//! Severity rules mirror the scanner. `truekeys`, `vicerpf`, leftover
//! `virage.dll`, stray mods, and declared hash mismatches are blocking
//! contamination. A lone `or_loader.dll` stays a collision-risk
//! warning and never blocks by itself.

use activity_core::mod_manifest::ModManifest;
use activity_core::telemetry::LossyShortcut;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModContaminationSeverity {
    Warning,
    Blocking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModContaminationKind {
    Truekeys,
    VicerpfModloader,
    OrLoaderCollisionRisk,
    StrayDll,
    LeftoverVirageDll,
    DeclaredHashMismatch,
    DeclaredFileMissing,
}

/// One contamination finding with stable machine code for receipts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModContaminationFinding {
    pub kind: ModContaminationKind,
    pub code: String,
    pub severity: ModContaminationSeverity,
    pub evidence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_id: Option<String>,
}

/// Scan evidence mirrored from `scene-runner` `ModScanReport` without
/// taking a dependency on that crate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModScanEvidence {
    #[serde(default)]
    pub truekeys_detected: bool,
    #[serde(default)]
    pub truekeys_markers: Vec<String>,
    #[serde(default)]
    pub vicerpf_detected: bool,
    #[serde(default)]
    pub vicerpf_markers: Vec<String>,
    #[serde(default)]
    pub or_loader_detected: bool,
    #[serde(default)]
    pub or_loader_markers: Vec<String>,
    #[serde(default)]
    pub stray_dlls: Vec<String>,
    #[serde(default)]
    pub leftover_virage_dll: bool,
}

fn finding(
    kind: ModContaminationKind,
    code: &str,
    severity: ModContaminationSeverity,
    evidence: String,
    mod_id: Option<String>,
) -> ModContaminationFinding {
    ModContaminationFinding {
        kind,
        code: code.to_string(),
        severity,
        evidence,
        mod_id,
    }
}

fn marker_evidence(markers: &[String], fallback: &str) -> String {
    if markers.is_empty() {
        fallback.to_string()
    } else {
        markers.join(", ")
    }
}

/// Turn scan evidence into contamination findings. Order is stable:
/// truekeys, vicerpf, or_loader warning, leftover virage, then one
/// blocking finding per stray DLL in the order given.
pub fn findings_from_scan_evidence(evidence: &ModScanEvidence) -> Vec<ModContaminationFinding> {
    let mut findings = Vec::new();
    if evidence.truekeys_detected {
        findings.push(finding(
            ModContaminationKind::Truekeys,
            "truekeys_detected",
            ModContaminationSeverity::Blocking,
            marker_evidence(&evidence.truekeys_markers, "truekeys markers present"),
            None,
        ));
    }
    if evidence.vicerpf_detected {
        findings.push(finding(
            ModContaminationKind::VicerpfModloader,
            "vicerpf_modloader_detected",
            ModContaminationSeverity::Blocking,
            marker_evidence(
                &evidence.vicerpf_markers,
                "vicerpf_modloader markers present",
            ),
            None,
        ));
    }
    if evidence.or_loader_detected {
        findings.push(finding(
            ModContaminationKind::OrLoaderCollisionRisk,
            "or_loader_collision_risk",
            ModContaminationSeverity::Warning,
            marker_evidence(&evidence.or_loader_markers, "or_loader.dll present"),
            None,
        ));
    }
    if evidence.leftover_virage_dll {
        findings.push(finding(
            ModContaminationKind::LeftoverVirageDll,
            "leftover_virage_dll",
            ModContaminationSeverity::Blocking,
            "virage.dll".to_string(),
            None,
        ));
    }
    for stray in &evidence.stray_dlls {
        findings.push(finding(
            ModContaminationKind::StrayDll,
            "stray_dll",
            ModContaminationSeverity::Blocking,
            stray.clone(),
            None,
        ));
    }
    findings
}

/// Compare declared manifest pins against actual entry-file hashes,
/// keyed by the manifest `entry` string. A missing hash entry is a
/// missing-file finding. A present but different hash is a mismatch
/// finding. Both are blocking contamination evidence.
pub fn check_declared_hashes(
    declared: &[ModManifest],
    actual_sha256_by_entry: &BTreeMap<String, String>,
) -> Vec<ModContaminationFinding> {
    let mut findings = Vec::new();
    for manifest in declared {
        match actual_sha256_by_entry.get(&manifest.entry) {
            None => findings.push(finding(
                ModContaminationKind::DeclaredFileMissing,
                "declared_mod_missing",
                ModContaminationSeverity::Blocking,
                manifest.entry.clone(),
                Some(manifest.id.clone()),
            )),
            Some(actual) => {
                if !actual.eq_ignore_ascii_case(&manifest.sha256) {
                    findings.push(finding(
                        ModContaminationKind::DeclaredHashMismatch,
                        "declared_mod_hash_mismatch",
                        ModContaminationSeverity::Blocking,
                        format!(
                            "{}: declared {} actual {}",
                            manifest.entry,
                            manifest.sha256.trim().to_ascii_lowercase(),
                            actual.trim().to_ascii_lowercase()
                        ),
                        Some(manifest.id.clone()),
                    ));
                }
            }
        }
    }
    findings
}

/// SHA-256 of a byte slice as 64 lowercase hex chars.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Read each declared entry file under `base_dir`, hash it, and run
/// the declared-hash check. Unreadable or absent files surface as
/// missing-file findings. Evidence holds the entry name only, never
/// an absolute path.
pub fn check_declared_mod_files(
    declared: &[ModManifest],
    base_dir: &Path,
) -> Vec<ModContaminationFinding> {
    let mut actual = BTreeMap::new();
    for manifest in declared {
        let path = base_dir.join(&manifest.entry);
        if let Ok(bytes) = std::fs::read(&path) {
            actual.insert(manifest.entry.clone(), sha256_hex(&bytes));
        }
    }
    check_declared_hashes(declared, &actual)
}

/// Map findings onto the lossy-shortcut evidence shape the receipt
/// already carries, so the enforcer path can surface contamination
/// without a new receipt field.
pub fn mod_contamination_to_lossy_shortcuts(
    findings: &[ModContaminationFinding],
) -> Vec<LossyShortcut> {
    findings
        .iter()
        .map(|finding| LossyShortcut {
            code: finding.code.clone(),
            evidence_line: finding.evidence.clone(),
            suggested_note: suggested_note(finding.kind).to_string(),
        })
        .collect()
}

fn suggested_note(kind: ModContaminationKind) -> &'static str {
    match kind {
        ModContaminationKind::Truekeys => "Lead review: truekeys loader present during parity run",
        ModContaminationKind::VicerpfModloader => {
            "Lead review: vicerpf-modloader fingerprint present during parity run"
        }
        ModContaminationKind::OrLoaderCollisionRisk => {
            "Lead review: or_loader.dll present, collision risk with loose-file mods"
        }
        ModContaminationKind::StrayDll => "Lead review: undeclared stray DLL or ASI present",
        ModContaminationKind::LeftoverVirageDll => {
            "Lead review: leftover virage.dll present during parity run"
        }
        ModContaminationKind::DeclaredHashMismatch => {
            "Lead review: declared mod sha256 does not match the entry file"
        }
        ModContaminationKind::DeclaredFileMissing => {
            "Lead review: declared mod entry file missing or unreadable"
        }
    }
}
