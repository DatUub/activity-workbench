// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-family settings readback, INI/TOML override writers, 1:1 console
//! parity auditing, and non-auto-deducting lossy-shortcut logging.

use crate::parsers::{parser_for_family, ParserInput};
use crate::profiles::ConsoleParityProfile;
use activity_core::port_manifest::{PortSettings, PortSettingsSource};
use activity_core::telemetry::{LossyShortcut, ParityDiffItem, ParityReceipt};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Parse a `readback #N: k=v k=v ...` line emitted by `mothercore`/LARP forks.
pub fn parse_readback_line(line: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let body = match line.split_once(':') {
        Some((head, rest)) if head.to_ascii_lowercase().contains("readback") => rest,
        _ => line,
    };
    for tok in body.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                out.insert(k.to_string(), v.to_string());
            }
        }
    }
    out
}

/// Extract normalized effective settings and `changed_during_run` from a
/// `VIrage` `run_NN.json` document.
pub fn extract_settings_from_run_json(val: &Value) -> (BTreeMap<String, String>, Vec<String>) {
    let mut actual = BTreeMap::new();
    let mut changed = Vec::new();
    let Some(settings) = val.get("settings") else {
        return (actual, changed);
    };
    if let Some(arr) = settings.get("changed_during_run").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                changed.push(s.to_string());
            } else {
                changed.push(item.to_string());
            }
        }
    }
    if let Some(start) = settings.get("start") {
        if let Some(bp) = start.get("base_profile").and_then(Value::as_str) {
            actual.insert("base_profile".to_string(), bp.to_string());
        }
        if let Some(out) = start
            .get("applied")
            .and_then(|a| a.get("output"))
            .and_then(Value::as_str)
        {
            actual.insert("output".to_string(), out.replace(' ', "x"));
        } else if let Some(out) = start
            .get("video")
            .and_then(|v| v.get("resolutionFullscreen"))
            .and_then(Value::as_str)
        {
            actual.insert("output".to_string(), out.replace(' ', "x"));
        }
    }
    if let Some(fg) = val.get("frame_generation") {
        let fg_on = fg.get("enabled").and_then(Value::as_bool).unwrap_or(false)
            || fg
                .as_str()
                .map(|s| !s.eq_ignore_ascii_case("off") && !s.eq_ignore_ascii_case("none"))
                .unwrap_or(false);
        actual.insert(
            "frame_generation".to_string(),
            if fg_on { "on" } else { "off" }.to_string(),
        );
    }
    if let Some(ups) = val.get("upscalers") {
        let ups_off = ups
            .get("active")
            .and_then(Value::as_str)
            .map(|s| s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("off"))
            .unwrap_or(false);
        if ups_off {
            actual.insert("upscaler".to_string(), "off".to_string());
        } else if let Some(name) = ups.get("active").and_then(Value::as_str) {
            actual.insert("upscaler".to_string(), name.to_string());
        }
    }
    (actual, changed)
}

/// Update or append `key=value` entries under `[section]` in an INI file.
pub fn write_ini_overrides(
    path: &Path,
    section: &str,
    kv: &BTreeMap<String, String>,
) -> std::io::Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let target_hdr = format!("[{section}]");
    let mut lines: Vec<String> = Vec::new();
    let mut remaining = kv.clone();
    let mut in_section = false;
    let mut saw_section = false;

    for raw in existing.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section {
                for (k, v) in std::mem::take(&mut remaining) {
                    lines.push(format!("{k}={v}"));
                }
            }
            in_section = trimmed.eq_ignore_ascii_case(&target_hdr);
            if in_section {
                saw_section = true;
            }
            lines.push(raw.to_string());
            continue;
        }
        if in_section {
            if let Some((k, _)) = trimmed.split_once('=') {
                let key = k.trim();
                if let Some(new_val) = remaining.remove(key) {
                    lines.push(format!("{key}={new_val}"));
                    continue;
                }
            }
        }
        lines.push(raw.to_string());
    }
    if in_section {
        for (k, v) in std::mem::take(&mut remaining) {
            lines.push(format!("{k}={v}"));
        }
    }
    if !saw_section && !remaining.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(target_hdr);
        for (k, v) in remaining {
            lines.push(format!("{k}={v}"));
        }
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, lines.join("\n") + "\n")
}

/// Merge string/numeric/bool overrides into a TOML config file using `toml 1.2`.
pub fn write_toml_overrides(path: &Path, kv: &BTreeMap<String, String>) -> std::io::Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut table: toml::Table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&existing).map_err(|e| std::io::Error::other(format!("toml parse: {e}")))?
    };
    for (k, v) in kv {
        let val = if v.eq_ignore_ascii_case("true") {
            toml::Value::Boolean(true)
        } else if v.eq_ignore_ascii_case("false") {
            toml::Value::Boolean(false)
        } else if let Ok(i) = v.parse::<i64>() {
            toml::Value::Integer(i)
        } else if let Ok(f) = v.parse::<f64>() {
            toml::Value::Float(f)
        } else {
            toml::Value::String(v.clone())
        };
        table.insert(k.clone(), val);
    }
    let out = toml::to_string_pretty(&table)
        .map_err(|e| std::io::Error::other(format!("toml serialize: {e}")))?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, out)
}

pub struct AuditInput<'a> {
    pub family_slug: &'a str,
    pub profile: ConsoleParityProfile,
    pub actual_settings: &'a BTreeMap<String, String>,
    pub unconfigurable_reasons: &'a BTreeMap<String, String>,
    pub changed_during_run: &'a [String],
    pub log_text: &'a str,
    pub world_active: bool,
    pub port_settings: Option<&'a PortSettings>,
    pub env_used: &'a [(String, String)],
    pub present_modes: &'a [String],
    pub effective_fg_ratio: f32,
}

/// Audit effective settings, log counters, and lossy shortcuts against a
/// canonical console parity profile. Never auto-deducts Lead points.
pub fn audit_parity(input: &AuditInput<'_>) -> ParityReceipt {
    let parser = parser_for_family(input.family_slug);
    let mut gate_evidence = parser.parse(&ParserInput {
        log_text: input.log_text,
        world_active: input.world_active,
        port_settings: input.port_settings,
        env_used: input.env_used,
        present_modes: input.present_modes,
    });
    // Guarantee G2 stays HOLD regardless of parser implementation.
    gate_evidence.g2_display_status = "hold".to_string();

    let port_manifest_present = input
        .port_settings
        .map(|p| p.source == PortSettingsSource::Manifest)
        .unwrap_or(false);
    gate_evidence
        .g2_raw_counters
        .insert("port_manifest_present".to_string(), json!(port_manifest_present));
    gate_evidence
        .g2_raw_counters
        .insert("effective_fg_ratio".to_string(), json!(input.effective_fg_ratio));
    if input.effective_fg_ratio < 0.9 {
        gate_evidence.g2_raw_counters.insert(
            "display_change_stratification_note".to_string(),
            json!("unfocused capture: stratify or exclude MsBetweenDisplayChange"),
        );
    }

    let mut mismatches = Vec::new();
    for (key, expected) in input.profile.expected_settings() {
        let actual = input
            .actual_settings
            .get(&key)
            .cloned()
            .unwrap_or_else(|| "missing".to_string());
        if !actual.eq_ignore_ascii_case(&expected) {
            let reason = input.unconfigurable_reasons.get(&key).cloned();
            let configurable = reason.is_none();
            mismatches.push(ParityDiffItem {
                setting_key: key,
                expected,
                actual,
                configurable,
                reason: reason.unwrap_or_else(|| "mismatch vs canonical console profile".to_string()),
            });
        }
    }
    if !input.changed_during_run.is_empty() {
        mismatches.push(ParityDiffItem {
            setting_key: "changed_during_run".to_string(),
            expected: "[]".to_string(),
            actual: input.changed_during_run.join(", "),
            configurable: true,
            reason: "settings mutated mid-flight".to_string(),
        });
    }

    let mut shortcuts = Vec::new();
    if let Some(ups) = input.actual_settings.get("upscaler") {
        if !ups.eq_ignore_ascii_case("off") && !ups.eq_ignore_ascii_case("none") {
            shortcuts.push(LossyShortcut {
                code: "forced_upscaler".to_string(),
                evidence_line: format!("upscaler={ups}"),
                suggested_note: "Lead review: non-native upscaler active during parity run".to_string(),
            });
        }
    }
    if let Some(fg) = input.actual_settings.get("frame_generation") {
        if !fg.eq_ignore_ascii_case("off") && !fg.eq_ignore_ascii_case("none") {
            shortcuts.push(LossyShortcut {
                code: "forced_framegen".to_string(),
                evidence_line: format!("frame_generation={fg}"),
                suggested_note: "Lead review: frame generation active during parity run".to_string(),
            });
        }
    }
    if gate_evidence
        .g2_raw_counters
        .get("sum_dispatches_dropped_not_ready")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        > 0
    {
        shortcuts.push(LossyShortcut {
            code: "rt_dispatches_dropped".to_string(),
            evidence_line: format!(
                "sum_dispatches_dropped_not_ready={}",
                gate_evidence.g2_raw_counters["sum_dispatches_dropped_not_ready"]
            ),
            suggested_note: "Lead review: RT dispatches dropped while not ready".to_string(),
        });
    }
    if input
        .env_used
        .iter()
        .any(|(k, v)| k.to_ascii_uppercase().contains("DROP_UNBUILT_RT") && v != "0" && !v.eq_ignore_ascii_case("off"))
    {
        shortcuts.push(LossyShortcut {
            code: "drop_unbuilt_rt_active".to_string(),
            evidence_line: "DROP_UNBUILT_RT enabled".to_string(),
            suggested_note: "Lead review: unbuilt RT structures dropped rather than waited on".to_string(),
        });
    }
    if gate_evidence
        .g2_raw_counters
        .get("g_mem_bvh_alloc_fail_count_q")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        > 0
    {
        shortcuts.push(LossyShortcut {
            code: "bvh_alloc_fail".to_string(),
            evidence_line: format!(
                "g_mem_bvh_alloc_fail_count_q={}",
                gate_evidence.g2_raw_counters["g_mem_bvh_alloc_fail_count_q"]
            ),
            suggested_note: "Lead review: BVH allocation failures recorded".to_string(),
        });
    }
    if input.log_text.contains("0x887A0005") || input.log_text.contains("0x887A0006") {
        shortcuts.push(LossyShortcut {
            code: "rdna4_empty_tlas_crash".to_string(),
            evidence_line: "device removed 0x887A0005 / 0x887A0006".to_string(),
            suggested_note: "Lead review: GPU device hung/removed (check PR #3699 empty-TLAS fix)".to_string(),
        });
    }
    if input.log_text.contains("loop_cap_128") || input.log_text.contains("loop_cap_256") {
        shortcuts.push(LossyShortcut {
            code: "loop_cap_shortcut".to_string(),
            evidence_line: "shader loop cap shortcut marker present".to_string(),
            suggested_note: "Lead review: shader loop iteration cap active".to_string(),
        });
    }

    ParityReceipt {
        profile: input.profile.as_str().to_string(),
        parity_ok: mismatches.is_empty(),
        mismatches,
        lossy_shortcuts: shortcuts,
        gate_evidence,
    }
}
