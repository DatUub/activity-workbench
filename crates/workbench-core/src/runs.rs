// SPDX-License-Identifier: GPL-3.0-or-later
//! Filesystem discovery/loading for FairBench gate-receipt run folders.
//!
//! Pure `std::fs` helpers (safe to call from a blocking worker): a run is
//! any direct subdirectory of the kit `logs/` directory containing a
//! `gate_receipt.json`. Sidecars `fair.json` (`consoleValuesHeld`,
//! `parityStatus`) and `run_summary.json` (`overallStatus`) are read
//! best-effort when present.

use activity_core::gate_receipt::{decode_gate_receipt, GateReceipt};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// One discovered gate run folder, as shown in the runs list.
#[derive(Debug, Clone, PartialEq)]
pub struct GateRunListing {
    pub dir: PathBuf,
    pub name: String,
    pub overall: Option<String>,
    pub run_status: Option<String>,
    pub modified_unix: i64,
}

/// A fully loaded gate run: decoded receipt plus sidecar fields.
#[derive(Debug, Clone)]
pub struct LoadedGateRun {
    pub receipt: GateReceipt,
    pub console_values_held: Option<bool>,
    pub parity_status: Option<String>,
    pub run_summary_overall: Option<String>,
}

fn modified_unix(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// List gate runs under `logs_dir`, newest first.
///
/// Newest is decided by the `gate_receipt.json` mtime, then by the
/// receipt `generatedUtc` timestamp string, then by folder name (all
/// descending) so ordering is deterministic even on coarse timestamps.
/// Directories without a `gate_receipt.json` are skipped; a missing or
/// unreadable `logs_dir` and unreadable receipts yield empty/`None`
/// fields rather than errors, so listing never panics.
pub fn list_gate_runs(logs_dir: &Path) -> Vec<GateRunListing> {
    let read_dir = match std::fs::read_dir(logs_dir) {
        Ok(rd) => rd,
        Err(_) => return Vec::new(),
    };
    // (listing, generatedUtc sort key)
    let mut rows: Vec<(GateRunListing, String)> = Vec::new();
    for entry in read_dir.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let receipt_path = dir.join("gate_receipt.json");
        if !receipt_path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let (overall, run_status, generated) = match std::fs::read_to_string(&receipt_path) {
            Ok(text) => match decode_gate_receipt(&text) {
                Ok(receipt) => (
                    receipt.overall(),
                    receipt.run_status(),
                    receipt.generated_utc().unwrap_or_default(),
                ),
                Err(_) => (None, None, String::new()),
            },
            Err(_) => (None, None, String::new()),
        };
        let mut modified = modified_unix(&receipt_path);
        if modified == 0 {
            modified = modified_unix(&dir);
        }
        rows.push((
            GateRunListing {
                dir,
                name,
                overall,
                run_status,
                modified_unix: modified,
            },
            generated,
        ));
    }
    rows.sort_by(|a, b| {
        b.0.modified_unix
            .cmp(&a.0.modified_unix)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.0.name.cmp(&a.0.name))
    });
    rows.into_iter().map(|(listing, _)| listing).collect()
}

fn read_json_value(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    // The same Windows PowerShell writer produces both sidecars and the receipt.
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()
}

fn json_bool(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn json_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        _ => None,
    }
}

/// Load one run folder: `gate_receipt.json` (required) plus optional
/// `fair.json` and `run_summary.json` sidecars. A missing/unreadable or
/// malformed receipt is an `Err`; missing sidecars yield `None` fields.
pub fn load_gate_run(run_dir: &Path) -> Result<LoadedGateRun, String> {
    let receipt_path = run_dir.join("gate_receipt.json");
    let text = std::fs::read_to_string(&receipt_path).map_err(|e| {
        format!(
            "could not read gate receipt {}: {e}",
            receipt_path.display()
        )
    })?;
    let receipt = decode_gate_receipt(&text)?;

    let fair = read_json_value(&run_dir.join("fair.json"));
    let console_values_held = fair
        .as_ref()
        .and_then(|f| json_bool(f.get("consoleValuesHeld")));
    let parity_status = fair
        .as_ref()
        .and_then(|f| json_string(f.get("parityStatus")));

    let summary = read_json_value(&run_dir.join("run_summary.json"));
    let run_summary_overall = summary
        .as_ref()
        .and_then(|s| json_string(s.get("overallStatus")));

    Ok(LoadedGateRun {
        receipt,
        console_values_held,
        parity_status,
        run_summary_overall,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const V1_JSON: &str = r#"{
        "schema": "activity/gate-receipt",
        "schemaVersion": 1,
        "generatedUtc": "2026-12-19T02:00:00Z",
        "runDir": "ignored",
        "overall": "PASS",
        "runStatus": "COMPLETED",
        "parity": {"status": "PASS", "detail": "all counters held"},
        "gates": {"G1": {"status": "PASS", "detail": "ok"}}
    }"#;

    const LEGACY_JSON: &str = r#"{
        "generatedUtc": "2026-12-19T01:00:00Z",
        "overall": "HOLD",
        "runStatus": "COMPLETED",
        "gates": {"G2": {"status": "HOLD", "detail": "rt counters missing"}}
    }"#;

    fn write_run(logs: &Path, name: &str, receipt: &str) -> PathBuf {
        let dir = logs.join(name);
        fs::create_dir_all(&dir).expect("create run dir");
        fs::write(dir.join("gate_receipt.json"), receipt).expect("write receipt");
        dir
    }

    #[test]
    fn listing_finds_v1_and_legacy_runs_newest_first_and_skips_non_runs() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let logs = tmp.path().join("logs");
        fs::create_dir_all(&logs).expect("logs dir");

        // Older legacy run written first, newer v1 run second.
        let legacy_dir = write_run(&logs, "fairbench_legacy", LEGACY_JSON);
        let v1_dir = write_run(&logs, "fairbench_v1", V1_JSON);
        // Non-run directory (no gate_receipt.json) and a stray file.
        fs::create_dir_all(logs.join("fairbench_incomplete")).expect("incomplete dir");
        fs::write(logs.join("notes.txt"), "not a run").expect("stray file");

        let listings = list_gate_runs(&logs);
        let names: Vec<&str> = listings.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["fairbench_v1", "fairbench_legacy"]);

        let v1 = &listings[0];
        assert_eq!(v1.dir, v1_dir);
        assert_eq!(v1.overall.as_deref(), Some("PASS"));
        assert_eq!(v1.run_status.as_deref(), Some("COMPLETED"));
        assert!(v1.modified_unix > 0);

        let legacy = &listings[1];
        assert_eq!(legacy.dir, legacy_dir);
        assert_eq!(legacy.overall.as_deref(), Some("HOLD"));
        assert_eq!(legacy.run_status.as_deref(), Some("COMPLETED"));
    }

    #[test]
    fn listing_missing_logs_dir_is_empty_not_panic() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert!(list_gate_runs(&tmp.path().join("nope")).is_empty());
    }

    #[test]
    fn load_reads_console_values_held_and_sidecars() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let run = write_run(tmp.path(), "fairbench_1", V1_JSON);
        fs::write(
            run.join("fair.json"),
            r#"{"consoleValuesHeld": true, "parityStatus": "PASS"}"#,
        )
        .expect("fair.json");
        fs::write(
            run.join("run_summary.json"),
            r#"{"overallStatus": "COMPLETED"}"#,
        )
        .expect("run_summary.json");

        let loaded = load_gate_run(&run).expect("load succeeds");
        assert!(loaded.receipt.is_v1());
        assert_eq!(loaded.receipt.overall().as_deref(), Some("PASS"));
        assert_eq!(loaded.console_values_held, Some(true));
        assert_eq!(loaded.parity_status.as_deref(), Some("PASS"));
        assert_eq!(loaded.run_summary_overall.as_deref(), Some("COMPLETED"));
    }

    #[test]
    fn powershell_utf8_bom_preserves_hold_and_independent_parity_status() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let receipt = V1_JSON.replace(r#""overall": "PASS""#, r#""overall": "HOLD""#);
        let run = write_run(tmp.path(), "fairbench_ps", &format!("\u{feff}{receipt}"));
        fs::write(
            run.join("fair.json"),
            "\u{feff}{\"consoleValuesHeld\":true,\"parityStatus\":\"PASS\"}",
        )
        .unwrap();
        fs::write(
            run.join("run_summary.json"),
            "\u{feff}{\"overallStatus\":\"COMPLETED\"}",
        )
        .unwrap();

        let rows = list_gate_runs(tmp.path());
        assert_eq!(rows[0].overall.as_deref(), Some("HOLD"));
        assert_eq!(rows[0].run_status.as_deref(), Some("COMPLETED"));
        let loaded = load_gate_run(&run).expect("PowerShell receipt should load");
        assert!(loaded.receipt.is_v1());
        assert_eq!(loaded.receipt.overall().as_deref(), Some("HOLD"));
        assert_eq!(loaded.console_values_held, Some(true));
        assert_eq!(loaded.parity_status.as_deref(), Some("PASS"));
        assert_eq!(loaded.run_summary_overall.as_deref(), Some("COMPLETED"));
    }

    #[test]
    fn load_legacy_run_without_sidecars_gives_none_fields() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let run = write_run(tmp.path(), "fairbench_old", LEGACY_JSON);
        let loaded = load_gate_run(&run).expect("load succeeds");
        assert!(loaded.receipt.is_legacy());
        assert_eq!(loaded.receipt.overall().as_deref(), Some("HOLD"));
        assert_eq!(loaded.console_values_held, None);
        assert_eq!(loaded.parity_status, None);
        assert_eq!(loaded.run_summary_overall, None);
    }

    #[test]
    fn load_missing_gate_receipt_is_err_not_panic() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let empty = tmp.path().join("fairbench_empty");
        fs::create_dir_all(&empty).expect("empty dir");
        assert!(load_gate_run(&empty).is_err());
        assert!(load_gate_run(&tmp.path().join("does_not_exist")).is_err());
    }
}
