// SPDX-License-Identifier: GPL-3.0-or-later
//! Read only final kit receipts. Recovery probes, machine samples and
//! warm-ups must never contribute to the displayed console measurement.
use crate::drafts::{DraftError, DraftFile};
use crate::scrub::{entries_to_zip_bytes, sanitize_zip_member_name, ScrubbedEntry};
use crate::telemetry::FrameStats;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct ResultSummary {
    pub stats: FrameStats,
    pub crashed: bool,
}

fn number(value: &Value) -> f64 {
    value
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or_default()
}

pub(crate) fn inspect(
    files: &[DraftFile],
    console: &str,
) -> Result<Option<ResultSummary>, DraftError> {
    let mut root = BTreeMap::new();
    for file in files {
        let key = file.name.to_ascii_lowercase();
        if key.ends_with(".json") && !key.contains(['/', '\\']) {
            if root.insert(key, file.text.as_str()).is_some() {
                return Err(DraftError::Message(
                    "Duplicate result metadata in draft".into(),
                ));
            }
        }
    }
    let official = root.contains_key("run-info.json")
        && root.contains_key("pc-info.json")
        && root.contains_key("build-info.json");
    let fairbench = root.contains_key("manifest.json")
        && (root.contains_key("fair.json") || root.contains_key("run_summary.json"));
    if !official && !fairbench {
        return Ok(None);
    }

    let read = |name: &str| -> Result<Value, DraftError> {
        let Some(text) = root.get(name) else {
            return Ok(Value::Null);
        };
        serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| DraftError::Message(format!("Cannot read kit metadata in {name}")))
    };
    let manifest = read("manifest.json")?;
    let fair = read("fair.json")?;
    let summary = read("run_summary.json")?;
    let site = read("site.json")?;
    for tag in [
        &manifest["profile"],
        &fair["profile"],
        &fair["console"],
        &site["console"],
    ] {
        let value = tag.as_str().unwrap_or("").trim().to_ascii_lowercase();
        let detected = match value.as_str() {
            "s" | "series-s" | "series_s" | "series s" => "S",
            "x" | "series-x" | "series_x" | "series x" => "X",
            _ => continue,
        };
        if detected != console {
            return Err(DraftError::Message(format!(
                "This result is for Series {detected}, not Series {console}."
            )));
        }
    }
    let mut crashed = summary["outOfMemory"] == true
        || summary["failureKind"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("out_of_memory"))
        || ["overallStatus", "failureKind"].iter().any(|key| {
            summary[*key].as_str().is_some_and(|s| {
                s.eq_ignore_ascii_case("crashed") || s.eq_ignore_ascii_case("out_of_memory")
            })
        });
    // Only passN_status.json is a final receipt. passN_probeM_status.json
    // records attempts during crash recovery.
    for name in root.keys() {
        if name
            .strip_prefix("pass")
            .and_then(|s| s.strip_suffix("_status.json"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            let value = read(name)?;
            crashed |= value["crashed"] == true
                || value["status"].as_str().is_some_and(|s| {
                    s.eq_ignore_ascii_case("crashed") || s.eq_ignore_ascii_case("out_of_memory")
                });
        }
    }
    let mut stats = FrameStats::default();
    let order = if console == "S" {
        ["openworld-rtoff", "openworld", "prologue"]
    } else {
        ["openworld", "openworld-rtoff", "prologue"]
    };
    for name in order {
        let pass = read(&format!("{name}.json"))?;
        if pass["crashed"] == true
            || pass["reached_world"] == false
            || pass["reachedWorld"] == false
        {
            continue;
        }
        let Some(fps) = ["avg_fps", "fps", "mean_fps", "average_fps", "avgFps"]
            .iter()
            .map(|k| number(&pass[*k]))
            .find(|v| *v > 0.)
        else {
            continue;
        };
        stats.avg_fps = fps;
        stats.p99_ms = number(&pass["p99_ms"]);
        // The four-pass protocol exports pass3_city as openworld.json.
        // Resolve the exact measured row first, then the legacy kit alias.
        let alias = match name {
            "openworld" => "pass3_city",
            "prologue" => "pass0_prologue",
            _ => name,
        };
        let row = manifest["passSchedule"].as_array().and_then(|schedule| {
            [name, alias].into_iter().find_map(|key| {
                schedule
                    .iter()
                    .find(|r| r["name"] == key && r["measured"] == true)
            })
        });
        if let Some(row) = row {
            let Some(index) = row["index"].as_u64() else {
                break;
            };
            let metrics = read(&format!("metrics_pass{index}.json"))?;
            let pm = &metrics["presentmon"];
            if metrics["pass"].is_null() || metrics["pass"] == row["name"] {
                stats.total_frames = pm["validFrames"].as_u64().unwrap_or_default();
                stats.median_ms = number(&pm["medianMs"]);
                stats.median_fps = number(&pm["medianFps"]);
                stats.p95_ms = number(&pm["p95Ms"]);
                if stats.p99_ms == 0. {
                    stats.p99_ms = number(&pm["p99Ms"]);
                }
            }
        }
        break;
    }
    if crashed {
        stats = FrameStats::default();
    }
    Ok(Some(ResultSummary { stats, crashed }))
}

/// Transmit the reviewed text snapshot. Never reopen a source archive that
/// might have changed since review, or attach stripped binaries or screenshots.
pub(crate) fn reviewed_zip(files: &[DraftFile]) -> Result<Vec<u8>, DraftError> {
    let mut names = BTreeSet::new();
    let mut entries = Vec::new();
    for file in files {
        if file.text.is_empty() {
            continue;
        }
        if sanitize_zip_member_name(&file.name) != file.name
            || !names.insert(file.name.to_ascii_lowercase())
        {
            return Err(DraftError::Message(
                "Ambiguous kit file names. Rebuild the draft.".into(),
            ));
        }
        entries.push(ScrubbedEntry {
            name: file.name.clone(),
            counts: Default::default(),
            report: Default::default(),
            text: None,
            data: file.text.as_bytes().to_vec(),
        });
    }
    entries_to_zip_bytes(&entries)
        .map_err(|e| DraftError::Message(format!("Could not compress reviewed draft. {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, text: &str) -> DraftFile {
        DraftFile {
            name: name.into(),
            counts: Default::default(),
            text: text.into(),
            preview: String::new(),
        }
    }

    #[test]
    fn out_of_memory_pass_or_summary_marks_crashed_and_zeros_stats() {
        let files = vec![
            file("manifest.json", r#"{"profile":"series-s"}"#),
            file("run_summary.json", r#"{"overallStatus":""}"#),
            file("pass1_status.json", r#"{"status":"OUT_OF_MEMORY"}"#),
            file("openworld-rtoff.json", r#"{"avg_fps":42.5,"reached_world":true}"#),
        ];
        let result = inspect(&files, "S").unwrap().unwrap();
        assert!(result.crashed);
        assert_eq!(result.stats.avg_fps, 0.0);
        assert_eq!(result.stats.total_frames, 0);

        let summary_oom = vec![
            file("manifest.json", r#"{"profile":"series-s"}"#),
            file("run_summary.json", r#"{"overallStatus":"OUT_OF_MEMORY"}"#),
            file("openworld-rtoff.json", r#"{"avg_fps":42.5,"reached_world":true}"#),
        ];
        let result = inspect(&summary_oom, "S").unwrap().unwrap();
        assert!(result.crashed);
        assert_eq!(result.stats.avg_fps, 0.0);
    }
}
