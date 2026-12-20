// SPDX-License-Identifier: GPL-3.0-or-later
//! Immediate-abort solid LZMA2 `.7z` packer for dirty-parity runs.
//!
//! Writes `<dirty_dir>/<RUN_CODE>_<CONSOLE>_DIRTY-PARITY.7z` with NO `.ready`
//! marker file, hard-enforcing `"status": "incomplete_dirty"`,
//! `"publishable": false`, `"counts_toward_quota": true`, and
//! `"counts_toward_coverage": false`.

use activity_core::scrub::{
    pack_solid_7z_from_entries, scan_7z_bytes, scrub_text, validate_archive_entry_path,
};
use activity_core::telemetry::DirtyParityManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParityError {
    InvalidDirtyManifest(String),
    ScrubOrArchive(String),
    PiiLeakDetected(Vec<String>),
    Io(String),
}

impl std::fmt::Display for ParityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDirtyManifest(m) => write!(f, "invalid dirty manifest: {m}"),
            Self::ScrubOrArchive(m) => write!(f, "scrub/archive error: {m}"),
            Self::PiiLeakDetected(c) => write!(f, "post-pack PII scan failed: {c:?}"),
            Self::Io(m) => write!(f, "I/O error: {m}"),
        }
    }
}

impl std::error::Error for ParityError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirtyPackResult {
    pub archive_path: PathBuf,
    pub sha256: String,
    pub byte_len: usize,
    pub replacement_counts: BTreeMap<String, u64>,
}

fn sanitize_token(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "UNKNOWN".to_string()
    } else {
        cleaned
    }
}

/// Scrub, solid-pack, verify clean, and atomically write a dirty-parity `.7z`.
/// Never creates a `.ready` marker file.
pub fn pack_dirty_parity_7z(
    dirty_dir: &Path,
    manifest: &DirtyParityManifest,
    extra_files: &[(&str, &[u8])],
    extra_names: &[String],
) -> Result<DirtyPackResult, ParityError> {
    if manifest.status != "incomplete_dirty"
        || manifest.publishable
        || !manifest.counts_toward_quota
        || manifest.counts_toward_coverage
    {
        return Err(ParityError::InvalidDirtyManifest(
            "dirty manifest must have status='incomplete_dirty', publishable=false, counts_toward_quota=true, counts_toward_coverage=false".to_string(),
        ));
    }

    let mut replacement_counts = BTreeMap::new();
    let add_counts = |dst: &mut BTreeMap<String, u64>, src: &BTreeMap<String, u64>| {
        for (k, v) in src {
            *dst.entry(k.clone()).or_insert(0) += *v;
        }
    };

    let raw_manifest = serde_json::to_string_pretty(manifest)
        .map_err(|e| ParityError::ScrubOrArchive(e.to_string()))?;
    let (scrubbed_manifest, m_counts) = scrub_text(&raw_manifest, extra_names);
    add_counts(&mut replacement_counts, &m_counts);

    let mut entries: Vec<(String, Vec<u8>)> =
        vec![("manifest.json".to_string(), scrubbed_manifest.into_bytes())];

    for (name, bytes) in extra_files {
        let safe_name = validate_archive_entry_path(name)
            .map_err(|e| ParityError::ScrubOrArchive(e.to_string()))?;
        let text = String::from_utf8_lossy(bytes);
        let (scrubbed, counts) = scrub_text(&text, extra_names);
        add_counts(&mut replacement_counts, &counts);
        entries.push((safe_name, scrubbed.into_bytes()));
    }

    let archive_bytes = pack_solid_7z_from_entries(&entries)
        .map_err(|e| ParityError::ScrubOrArchive(e.to_string()))?;

    // Fail-closed post-pack verification.
    let leaks = scan_7z_bytes(&archive_bytes, extra_names)
        .map_err(|e| ParityError::ScrubOrArchive(e.to_string()))?;
    if !leaks.is_empty() {
        return Err(ParityError::PiiLeakDetected(leaks));
    }

    let run_code = sanitize_token(&manifest.run_code);
    let console = sanitize_token(&manifest.console);
    let file_name = format!("{run_code}_{console}_DIRTY-PARITY.7z");
    std::fs::create_dir_all(dirty_dir).map_err(|e| ParityError::Io(e.to_string()))?;
    let dest = dirty_dir.join(&file_name);
    let tmp = dirty_dir.join(format!("{file_name}.tmp-{}", std::process::id()));

    std::fs::write(&tmp, &archive_bytes).map_err(|e| ParityError::Io(e.to_string()))?;
    if let Err(first) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&dest);
        std::fs::rename(&tmp, &dest).map_err(|_| ParityError::Io(first.to_string()))?;
    }

    // Explicitly never write any `.ready` marker for dirty archives.
    let sha256 = hex::encode(Sha256::digest(&archive_bytes));
    Ok(DirtyPackResult {
        archive_path: dest,
        sha256,
        byte_len: archive_bytes.len(),
        replacement_counts,
    })
}
