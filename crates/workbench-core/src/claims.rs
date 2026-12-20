// SPDX-License-Identifier: GPL-3.0-or-later
//! Claim -> per-console run specs, SHA-256 verification, Defender scan.

use crate::client::Assignment;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSpec {
    pub claim_id: i64,
    pub build_id: i64,
    pub owner: String,
    pub repo: String,
    pub repo_url: String,
    /// "S" or "X" (BOTH is always expanded into two specs).
    pub console: String,
    pub run_code: String,
    pub snapshot_tag: String,
    pub snapshot_commit: String,
    pub expires_at: i64,
}

/// Normalize a console value for draft building: only `S`/`X` (trimmed,
/// case-insensitive) are valid on a draft.
pub fn normalize_draft_console(console: &str) -> Option<String> {
    match console.trim().to_ascii_uppercase().as_str() {
        "S" => Some("S".to_string()),
        "X" => Some("X".to_string()),
        _ => None,
    }
}

/// Expand an assignment into per-console run specs.
/// "BOTH" produces separate Series S and Series X specs. Only `S`, `X`, and
/// `BOTH` (trimmed, case-insensitive) are accepted; empty or unknown
/// consoles are rejected by expanding to no specs.
pub fn expand_assignment(a: &Assignment) -> Vec<RunSpec> {
    let upper = a.console.trim().to_ascii_uppercase();
    let consoles: Vec<String> = match upper.as_str() {
        "BOTH" => vec!["S".to_string(), "X".to_string()],
        "S" => vec!["S".to_string()],
        "X" => vec!["X".to_string()],
        _ => Vec::new(),
    };
    consoles
        .into_iter()
        .map(|c| RunSpec {
            claim_id: a.claim_id,
            build_id: a.build_id,
            owner: a.owner.clone(),
            repo: a.repo.clone(),
            repo_url: a.repo_url.clone(),
            console: c.to_string(),
            run_code: a.run_code.clone(),
            snapshot_tag: a.snapshot_tag.clone(),
            snapshot_commit: a.snapshot_commit.clone(),
            expires_at: a.expires_at,
        })
        .collect()
}

pub fn expand_assignments(list: &[Assignment]) -> Vec<RunSpec> {
    list.iter().flat_map(expand_assignment).collect()
}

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

pub fn verify_sha256(path: &Path, expected_hex: &str) -> std::io::Result<bool> {
    let actual = sha256_file(path)?;
    Ok(actual.eq_ignore_ascii_case(expected_hex.trim()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MalwareScanStatus {
    Clean,
    ThreatFoundOrError { detail: String },
    Unavailable { reason: String },
    SkippedUnsupportedPlatform,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MalwareScanResult {
    pub path: String,
    pub scan: MalwareScanStatus,
}

pub fn find_mpcmdrun() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        let candidates = [
            std::env::var_os("ProgramFiles").map(|p| {
                std::path::PathBuf::from(p).join("Windows Defender").join("MpCmdRun.exe")
            }),
            std::env::var_os("ProgramW6432").map(|p| {
                std::path::PathBuf::from(p).join("Windows Defender").join("MpCmdRun.exe")
            }),
        ];
        for c in candidates.into_iter().flatten() {
            if c.exists() {
                return Some(c);
            }
        }
        // PATH lookup (MpCmdRun.exe is occasionally on PATH).
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let cand = dir.join("MpCmdRun.exe");
                if cand.exists() {
                    return Some(cand);
                }
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Pre-launch malware scan helper.
/// Windows: `MpCmdRun.exe -Scan -ScanType 3 -File <path>` with a clean
/// fallback status when the Defender CLI is unavailable.
/// Linux/other: explicit skipped status.
pub fn scan_file_malware(path: &Path) -> MalwareScanResult {
    #[cfg(windows)]
    {
        match find_mpcmdrun() {
            None => MalwareScanResult {
                path: path.display().to_string(),
                scan: MalwareScanStatus::Unavailable {
                    reason: "MpCmdRun.exe not found; Defender CLI unavailable".to_string(),
                },
            },
            Some(exe) => {
                match std::process::Command::new(&exe)
                    .arg("-Scan")
                    .arg("-ScanType")
                    .arg("3")
                    .arg("-File")
                    .arg(path)
                    .output()
                {
                    Ok(out) if out.status.success() => MalwareScanResult {
                        path: path.display().to_string(),
                        scan: MalwareScanStatus::Clean,
                    },
                    Ok(out) => {
                        let stdout = String::from_utf8_lossy(&out.stdout);
                        let stderr = String::from_utf8_lossy(&out.stderr);
                        let detail = format!(
                            "MpCmdRun exit {:?}: stdout: {} stderr: {}",
                            out.status.code(),
                            stdout.trim(),
                            stderr.trim()
                        );
                        MalwareScanResult {
                            path: path.display().to_string(),
                            scan: MalwareScanStatus::ThreatFoundOrError { detail },
                        }
                    }
                    Err(e) => MalwareScanResult {
                        path: path.display().to_string(),
                        scan: MalwareScanStatus::Unavailable { reason: format!("failed to run MpCmdRun.exe: {e}") },
                    },
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        MalwareScanResult {
            path: path.display().to_string(),
            scan: MalwareScanStatus::SkippedUnsupportedPlatform,
        }
    }
}

pub fn valid_code(code: &str) -> bool {
    let code = code.trim().to_ascii_uppercase();
    if matches!(code.as_str(), "AV-XXXX-XXXX" | "AV-7K3Q-9M2P") {
        return false;
    }
    let Some(body) = code.strip_prefix("AV-") else {
        return false;
    };
    (body.len() == 16 && body.bytes().all(|b| b.is_ascii_hexdigit()))
        || (body.len() == 9
            && body.split_once('-').is_some_and(|(a, b)| {
                a.len() == 4
                    && b.len() == 4
                    && a.bytes()
                        .chain(b.bytes())
                        .all(|c| c.is_ascii_alphanumeric())
            }))
}
