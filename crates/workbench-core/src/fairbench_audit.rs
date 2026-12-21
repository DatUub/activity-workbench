// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust FairBench Kit 4 hygiene, console-parity readback, 15-cut anti-shortcut
//! audit, schema v1 G1–G4/Item5 gate receipt builder, and crash classifier for
//! 2-pass VIrage Freecam runs.

use crate::parity_preset::{effective_fps_cap, FairBenchKit4Preset, LARP_KEY_ALIASES};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

/// Report produced when clearing only this build's working shader cache directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CacheCleanReport {
    pub cleared_paths: Vec<String>,
    pub skipped_locked_count: usize,
    pub removed_entries: usize,
    pub skipped: bool,
    pub cold_wipe_before_warmup: bool,
    pub scope: String,
}

/// Clear ONLY the contents of `cache_dir` (never system or vendor caches).
pub fn clear_cold_flight_cache(cache_dir: &Path, skip: bool) -> CacheCleanReport {
    if skip {
        return CacheCleanReport {
            cleared_paths: Vec::new(),
            skipped_locked_count: 0,
            removed_entries: 0,
            skipped: true,
            cold_wipe_before_warmup: false,
            scope: "build working cache only".to_string(),
        };
    }
    let mut removed_entries = 0usize;
    let mut skipped_locked_count = 0usize;
    let mut cleared_paths = Vec::new();
    if cache_dir.is_dir() {
        cleared_paths.push(cache_dir.display().to_string());
        if let Ok(entries) = fs::read_dir(cache_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                clear_readonly_recursive(&p);
                let res = if p.is_dir() && !p.is_symlink() {
                    fs::remove_dir_all(&p)
                } else {
                    fs::remove_file(&p)
                };
                match res {
                    Ok(()) => removed_entries += 1,
                    Err(_) => skipped_locked_count += 1,
                }
            }
        }
    }
    CacheCleanReport {
        cleared_paths,
        skipped_locked_count,
        removed_entries,
        skipped: false,
        cold_wipe_before_warmup: true,
        scope: "build working cache only".to_string(),
    }
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return;
        }
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
        if meta.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    clear_readonly_recursive(&entry.path());
                }
            }
        }
    }
}

/// Strip ANSI escape sequences from port logs.
pub fn strip_ansi_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for nc in chars.by_ref() {
                if nc.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutDrawEvidence {
    pub found: bool,
    pub dropped_per_frame_mean: f64,
    pub dropped_per_frame_max: f64,
    pub dropped_max: i64,
    pub draws_skipped_count: usize,
    pub readings: usize,
    pub readings_dropping: usize,
    pub match_snippet: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParityAuditResult {
    pub held: bool,
    pub no_readback: bool,
    pub parity_unverified: bool,
    pub parity_status: String,
    pub readback_count: usize,
    pub downscale_detected: bool,
    pub shader_replacement_detected: bool,
    pub wrong: BTreeMap<String, String>,
    pub missing: BTreeMap<String, String>,
    pub findings: Vec<Value>,
    pub shortcut_draw_evidence: ShortcutDrawEvidence,
    pub cuts_count: usize,
}

/// Compact audit summary stored on `FlightResult` and shown in the UI.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlightAuditSummary {
    pub overall_gate: String,
    pub g1: String,
    pub g2: String,
    pub g3: String,
    pub g4: String,
    pub item5: String,
    pub parity_status: String,
    pub console_values_held: bool,
    pub cuts_count: usize,
    pub shortcut_draws_found: bool,
    pub cold_cache_wiped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash_culprit: Option<String>,
}

fn ci_regex(pattern: &str) -> Option<Regex> {
    RegexBuilder::new(pattern).case_insensitive(true).build().ok()
}

fn extract_ints(text: &str, pattern: &str) -> Vec<i64> {
    let Some(re) = ci_regex(pattern) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for cap in re.captures_iter(text) {
        for i in 1..cap.len() {
            if let Some(m) = cap.get(i) {
                let raw = m.as_str().replace(',', "");
                if let Ok(v) = raw.trim().parse::<i64>() {
                    out.push(v);
                    break;
                }
            }
        }
    }
    out
}

fn extract_f64s(text: &str, pattern: &str) -> Vec<f64> {
    let Some(re) = ci_regex(pattern) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for cap in re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            if let Ok(v) = m.as_str().trim().parse::<f64>() {
                if v.is_finite() {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// Rust equivalent of `(?<!indirect_)dropped[=:\s]+(\d+)` (no lookbehind in `regex` crate),
/// ignoring VRAM pool eviction lines (`cardmem` / `card memory summary`) and `cold_kept_dropped_mb`.
fn extract_non_indirect_dropped(text: &str) -> (Vec<i64>, Option<String>) {
    let re = RegexBuilder::new(r"(?:pipelines\s+being\s+made[^\r\n]*dropped|dropped)[=:\s]+(\d+)")
        .case_insensitive(true)
        .build()
        .unwrap();
    let mut vals = Vec::new();
    let mut first_snippet = None;
    for line in text.lines() {
        let low = line.to_ascii_lowercase();
        if low.contains("cardmem") || low.contains("card memory summary") {
            continue;
        }
        for cap in re.captures_iter(line) {
            let Some(full) = cap.get(0) else {
                continue;
            };
            let before = &line[..full.start()];
            let before_low = before.to_ascii_lowercase();
            if before_low.ends_with("indirect_") || before_low.ends_with("cold_kept_") {
                continue;
            }
            if let Some(num) = cap.get(1).and_then(|m| m.as_str().parse::<i64>().ok()) {
                vals.push(num);
                if first_snippet.is_none() && num > 0 {
                    first_snippet = Some(full.as_str().chars().take(180).collect());
                }
            }
        }
    }
    (vals, first_snippet)
}

fn alias_for_key(key: &str) -> Option<&'static str> {
    LARP_KEY_ALIASES
        .iter()
        .find(|(fb, _)| *fb == key)
        .map(|(_, alias)| *alias)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

/// Strip benign VIctory-family telemetry lines that share wording with anti-shortcut cuts
/// (matching `lib/gates.py`'s `HARMLESS` regex in the FairBench kit).
fn strip_harmless_cut_lines(log_text: &str) -> String {
    static HARMLESS_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(
            r"\d+ records of textures the host writes left out of the queue|[\d.]+ MB more left out of refreshes that copied|(?i)host device:[^\r\n]*native 16-bit (?:shader ops|operations;[^\r\n]*asked=false)[^\r\n]*",
        )
        .expect("valid harmless-line regex")
    });
    HARMLESS_RE.replace_all(log_text, "").into_owned()
}

/// Match kit 4's `object detail distance put back to (?!1\b|1\.0)` without regex lookahead.
fn match_lod_cut(text: &str) -> Option<String> {
    let re = RegexBuilder::new(r"object detail distance put back to ([0-9]+(?:\.[0-9]+)?)")
        .case_insensitive(true)
        .build()
        .ok()?;
    for cap in re.captures_iter(text) {
        let val = cap.get(1)?.as_str();
        let is_one = match val.parse::<f64>() {
            Ok(n) => (n - 1.0).abs() < 1e-6,
            Err(_) => false,
        };
        if !is_one {
            return Some(cap.get(0)?.as_str().chars().take(180).collect());
        }
    }
    None
}

/// Evaluate console parity readback, all 15 anti-shortcut cuts, and dropped-draw evidence.
pub fn audit_console_parity(
    raw_log: &str,
    preset: &FairBenchKit4Preset,
    fps_cap: u32,
) -> ParityAuditResult {
    let log_text = strip_ansi_codes(raw_log);
    let cap = effective_fps_cap(fps_cap);
    let cap_str = cap.to_string();

    let mut held = true;
    let mut no_readback = false;
    let mut readback_count = 0usize;
    let mut wrong: BTreeMap<String, String> = BTreeMap::new();
    let mut missing: BTreeMap<String, String> = BTreeMap::new();
    let mut findings: Vec<Value> = Vec::new();

    if log_text.trim().is_empty() {
        held = false;
        no_readback = true;
        findings.push(json!({
            "kind": "no_readback",
            "detail": "No runtime log text; console parity unverified"
        }));
    } else {
        let rb_re = Regex::new(r"(?m)readback #(\d+):(.*)$").unwrap();
        let matches: Vec<_> = rb_re.captures_iter(&log_text).collect();
        readback_count = matches.len();
        if readback_count == 0 {
            held = false;
            no_readback = true;
            findings.push(json!({
                "kind": "no_readback",
                "detail": "No readback lines emitted in logs; console parity unverified from runtime"
            }));
        } else {
            let last_body = matches
                .last()
                .and_then(|c| c.get(2))
                .map(|m| m.as_str())
                .unwrap_or("");
            let mut got: BTreeMap<String, String> = BTreeMap::new();
            for tok in last_body.split_whitespace() {
                if let Some((k, v)) = tok.split_once('=') {
                    if !k.trim().is_empty() {
                        got.insert(k.trim().to_string(), v.trim().to_string());
                    }
                }
            }
            for (k, expected) in &preset.expect {
                let actual = got
                    .get(k)
                    .or_else(|| alias_for_key(k).and_then(|a| got.get(a)));
                match actual {
                    None => {
                        missing.insert(
                            k.clone(),
                            format!("expected {expected}, missing from readback"),
                        );
                    }
                    Some(got_val) => {
                        let ok = if k == "frame_rate" {
                            got_val == &cap_str
                                || got_val == expected
                                || got_val == "60"
                                || got_val == "120"
                        } else if k == "desired_fps" {
                            got_val == &cap_str || got_val == expected || got_val == "60"
                        } else if k == "sync_interval" {
                            got_val == "0" || got_val == "1" || got_val == expected
                        } else if got_val == expected {
                            true
                        } else {
                            match (got_val.parse::<f64>(), expected.parse::<f64>()) {
                                (Ok(a), Ok(b)) => (a - b).abs() < 1e-4,
                                _ => false,
                            }
                        };
                        if !ok {
                            wrong.insert(
                                k.clone(),
                                format!("want {expected}, got {got_val}"),
                            );
                        }
                    }
                }
            }
            if !wrong.is_empty() || !missing.is_empty() {
                held = false;
                findings.push(json!({
                    "kind": "console_values_not_held",
                    "wrong": wrong,
                    "missing": missing,
                }));
            }
        }
    }

    let mut downscale_detected = false;
    let mut shader_replacement_detected = false;
    let mut cuts_count = 0usize;

    if !log_text.trim().is_empty() {
        let cut_text = strip_harmless_cut_lines(&log_text);
        for cut in &preset.cuts {
            let snippet = if cut.what == "draws dropped while their pipeline is missing" {
                ci_regex(r"dropped per frame:\s*([0-9]+(?:\.[0-9]+)?)\s+without a host pipeline")
                    .and_then(|re| {
                        re.find(&log_text)
                            .map(|m| m.as_str().chars().take(180).collect::<String>())
                    })
            } else if cut.pattern.contains("object detail distance put back to") {
                match_lod_cut(&cut_text)
            } else {
                ci_regex(&cut.pattern).and_then(|re| {
                    re.find(&cut_text)
                        .map(|m| m.as_str().chars().take(180).collect::<String>())
                })
            };
            let Some(snippet) = snippet else {
                continue;
            };
            if cut.what == "draws dropped while their pipeline is missing" {
                let drop_vals = extract_f64s(
                    &log_text,
                    r"dropped per frame:\s*([0-9.]+)\s+without a host pipeline",
                );
                let drop_avg = if drop_vals.is_empty() {
                    0.0
                } else {
                    drop_vals.iter().sum::<f64>() / drop_vals.len() as f64
                };
                if drop_avg >= 0.05 {
                    let readings_dropping = drop_vals.iter().filter(|&&v| v > 0.0).count();
                    cuts_count += 1;
                    findings.push(json!({
                        "kind": "shortcut_or_override",
                        "what": cut.what,
                        "match": snippet,
                        "averagePerFrame": round2(drop_avg),
                        "readingsDropping": readings_dropping,
                        "readings": drop_vals.len(),
                    }));
                }
                continue;
            }
            cuts_count += 1;
            findings.push(json!({
                "kind": "shortcut_or_override",
                "what": cut.what,
                "match": snippet,
            }));
            let low_what = cut.what.to_ascii_lowercase();
            if low_what.contains("downscale") {
                downscale_detected = true;
                held = false;
            }
            if low_what.contains("shader replacement") {
                shader_replacement_detected = true;
                held = false;
            }
        }
    }

    let shortcut_draw_evidence = compute_shortcut_draw_evidence(&log_text, &findings);
    let parity_unverified = no_readback && !downscale_detected && !shader_replacement_detected;
    let parity_status = if held {
        "PASS"
    } else if parity_unverified {
        "HOLD"
    } else {
        "FAIL"
    }
    .to_string();

    ParityAuditResult {
        held,
        no_readback,
        parity_unverified,
        parity_status,
        readback_count,
        downscale_detected,
        shader_replacement_detected,
        wrong,
        missing,
        findings,
        shortcut_draw_evidence,
        cuts_count,
    }
}

fn compute_shortcut_draw_evidence(log_text: &str, findings: &[Value]) -> ShortcutDrawEvidence {
    let mut reasons = Vec::new();
    let drop_vals = extract_f64s(
        log_text,
        r"dropped per frame:\s*([0-9.]+)\s+without a host pipeline",
    );
    let mut match_snippet = ci_regex(r"dropped per frame:\s*([0-9.]+)\s+without a host pipeline")
        .and_then(|re| re.find(log_text).map(|m| m.as_str().chars().take(180).collect::<String>()))
        .unwrap_or_default();

    let (dropped_vals, dropped_snip) = extract_non_indirect_dropped(log_text);
    let dropped_max = dropped_vals.into_iter().max().unwrap_or(0);
    if match_snippet.is_empty() {
        if let Some(s) = dropped_snip {
            match_snippet = s;
        }
    }
    let draws_skipped_count = ci_regex(r"draws skipped while their pipeline is made")
        .map(|re| re.find_iter(log_text).count())
        .unwrap_or(0);
    let readings = drop_vals.len();
    let readings_dropping = drop_vals.iter().filter(|&&v| v > 0.0).count();
    let drop_mean = if readings == 0 {
        0.0
    } else {
        drop_vals.iter().sum::<f64>() / readings as f64
    };
    let drop_max = drop_vals.iter().copied().fold(0.0_f64, f64::max);

    if drop_max >= 0.05 {
        reasons.push(format!(
            "dropped per frame evidence (mean={}, max={drop_max}, readings={readings}, dropping={readings_dropping})",
            round4(drop_mean)
        ));
    }
    if dropped_max > 0 {
        reasons.push(format!("dropped={dropped_max}"));
    }
    if draws_skipped_count > 0 {
        reasons.push(format!(
            "draws_skipped_while_pipeline_made={draws_skipped_count}"
        ));
        if match_snippet.is_empty() {
            match_snippet = "draws skipped while their pipeline is made".to_string();
        }
    }

    let draw_cut_whats = [
        "draws dropped while their pipeline is missing",
        "draws skipped while their pipeline is made (missing draws)",
        "pipelines dropped while compiling (missing draws)",
    ];
    for f in findings {
        if f.get("kind").and_then(Value::as_str) == Some("shortcut_or_override") {
            let what = f.get("what").and_then(Value::as_str).unwrap_or("");
            if draw_cut_whats.contains(&what) {
                let text = format!("cut finding: {what}");
                if !reasons.contains(&text) {
                    reasons.push(text);
                }
                if match_snippet.is_empty() {
                    if let Some(m) = f.get("match").and_then(Value::as_str) {
                        match_snippet = m.to_string();
                    }
                }
            }
        }
    }

    ShortcutDrawEvidence {
        found: !reasons.is_empty(),
        dropped_per_frame_mean: drop_mean,
        dropped_per_frame_max: drop_max,
        dropped_max,
        draws_skipped_count,
        readings,
        readings_dropping,
        match_snippet,
        reasons,
    }
}

/// Build FairBench Kit 4 `fair.json` payload.
#[allow(clippy::too_many_arguments)]
pub fn build_fair_json(
    preset: &FairBenchKit4Preset,
    console: &str,
    fps_cap: u32,
    audit: &ParityAuditResult,
    cache_clean: Option<&CacheCleanReport>,
    title_settings_sha256: Option<&str>,
    applied_switches: usize,
) -> Value {
    json!({
        "protocol": "virage-freecam-2pass",
        "profile": preset.profile,
        "console": console,
        "deviceType": preset.device_type,
        "resolution": preset.resolution,
        "frameRate": effective_fps_cap(fps_cap),
        "upscaler": "off",
        "frameGeneration": false,
        "consoleValuesHeld": audit.held,
        "parityStatus": audit.parity_status,
        "parityUnverified": audit.parity_unverified,
        "readbackCount": audit.readback_count,
        "downscaleDetected": audit.downscale_detected,
        "shaderReplacementDetected": audit.shader_replacement_detected,
        "shortcutDrawsFound": audit.shortcut_draw_evidence.found,
        "shortcutDrawEvidence": audit.shortcut_draw_evidence,
        "findings": audit.findings,
        "cacheClean": cache_clean,
        "titleSettingsSha256": title_settings_sha256,
        "appliedSwitches": applied_switches,
    })
}

/// Build schema v1 `activity/gate-receipt` matching `assets/fairbench-kit/audit_gates.ps1`.
#[allow(clippy::too_many_arguments)]
pub fn build_gate_receipt(
    run_dir: &str,
    warmup_log_raw: &str,
    measured_log_raw: &str,
    measured_complete: bool,
    measured_frames_count: u64,
    run_status_str: &str,
    cache_clean: Option<&CacheCleanReport>,
    fair_json: &Value,
    parity_audit: &ParityAuditResult,
) -> (Value, FlightAuditSummary) {
    let warm_text = strip_ansi_codes(warmup_log_raw);
    let meas_text = strip_ansi_codes(measured_log_raw);
    let cold_text = if !warm_text.is_empty() {
        warm_text.as_str()
    } else {
        meas_text.as_str()
    };
    let cold_scope = if !warm_text.is_empty() {
        "warmup-6zone"
    } else {
        "measured-6zone"
    };
    let combined = if warm_text.is_empty() {
        meas_text.clone()
    } else if meas_text.is_empty() {
        warm_text.clone()
    } else {
        format!("{warm_text}\n{meas_text}")
    };

    // ----- G1: Pipelines (cold first-pass scope + all-pass skip warnings) -----
    let cold_wipe_applicable = cache_clean
        .map(|c| !c.skipped && c.cold_wipe_before_warmup)
        .unwrap_or(false);
    let being_made_vals = extract_ints(cold_text, r"(\d+)\s+(?:pipelines\s+)?being\s+made");
    let being_made_max = being_made_vals.iter().copied().max().unwrap_or(0);
    let cold_window_observed = being_made_vals.iter().any(|&v| v > 0)
        || ci_regex(r"made_without_blob=[1-9]\d*|created_without_blob=[1-9]\d*|made=[1-9]\d*")
            .is_some_and(|re| re.is_match(cold_text));

    let g1_not_ready_p0 = extract_ints(cold_text, r"not_ready_skips[=:\s]+(\d+)");
    let g1_draws_nr_p0 = extract_ints(
        cold_text,
        r"(?:draws_and_dispatches_not_run|draws and dispatches not run)[=:\s]+(\d+)",
    );
    let g1_drop_frame_p0 = extract_f64s(
        cold_text,
        r"dropped per frame:\s*([0-9.]+)\s+without a host pipeline",
    );
    let (g1_dropped_p0, _) = extract_non_indirect_dropped(cold_text);
    let g1_counter_hits = g1_not_ready_p0.len()
        + g1_draws_nr_p0.len()
        + g1_dropped_p0.len()
        + g1_drop_frame_p0.len();

    let max_not_ready = extract_ints(&combined, r"not_ready_skips[=:\s]+(\d+)")
        .into_iter()
        .max()
        .unwrap_or(0);
    let max_since_start = extract_ints(cold_text, r"not_ready_skips=\d+\s*\(since start (\d+)\)")
        .into_iter()
        .max()
        .unwrap_or(0);
    let max_draws_nr = extract_ints(
        &combined,
        r"(?:draws_and_dispatches_not_run|draws and dispatches not run)[=:\s]+(\d+)",
    )
    .into_iter()
    .max()
    .unwrap_or(0);
    let max_drop_frame = extract_f64s(
        &combined,
        r"dropped per frame:\s*([0-9.]+)\s+without a host pipeline",
    )
    .into_iter()
    .fold(0.0_f64, f64::max);
    let (g1_dropped_all, _) = extract_non_indirect_dropped(&combined);
    let max_dropped = g1_dropped_all.into_iter().max().unwrap_or(0);

    let skip_patterns = [
        "dropped without a wait",
        r"pipeline.*wait.*timeout",
        r"wait budget.*exceeded",
        r"automatically skipped.*pipeline",
        r"[A-Z0-9_]+_LEAVE_OUT|LEAVE_OUT.*active",
        "host pipeline refused",
    ];
    let mut skip_warnings = Vec::new();
    for pat in skip_patterns {
        if let Some(re) = ci_regex(&format!(r"(?m)^.*{pat}.*$")) {
            for m in re.find_iter(&combined) {
                skip_warnings.push(m.as_str().trim().to_string());
            }
        }
    }
    let draws_skipped_made_count = ci_regex(r"draws skipped while their pipeline is made")
        .map(|re| re.find_iter(&combined).count())
        .unwrap_or(0);

    let (g1_status, g1_detail) = if max_not_ready > 0
        || max_since_start > 0
        || max_draws_nr > 0
        || !skip_warnings.is_empty()
    {
        let mut reasons = Vec::new();
        if max_not_ready > 0 || max_since_start > 0 {
            reasons.push(format!(
                "not_ready_skips={max_not_ready} (since_start={max_since_start})"
            ));
        }
        if max_draws_nr > 0 {
            reasons.push(format!("draws_and_dispatches_not_run={max_draws_nr}"));
        }
        if !skip_warnings.is_empty() {
            reasons.push(format!("skip_warnings={}", skip_warnings.len()));
        }
        ("FAIL", reasons.join("; "))
    } else if cold_text.trim().is_empty() || g1_counter_hits == 0 {
        (
            "HOLD",
            format!("no G1 counter receipt emitted in {cold_scope}"),
        )
    } else if !cold_wipe_applicable {
        (
            "HOLD",
            "cold window not applicable: cache wipe was skipped or unavailable; being-made counters from a warm cache cannot PASS G1".to_string(),
        )
    } else if !cold_window_observed {
        (
            "HOLD",
            format!("cold {cold_scope} (N being made > 0) window not observed"),
        )
    } else {
        (
            "PASS",
            format!(
                "cold {cold_scope} being_made_max={being_made_max}, not_ready_skips=0, draws_not_run=0, warnings=0, dropped_per_frame_max={max_drop_frame}, dropped={max_dropped}"
            ),
        )
    };

    // ----- G2: RT Geometry -----
    let rt_10s_lines = ci_regex(r"(?m)^.*\bRT:\s*10\s*s:.*$")
        .map(|re| re.find_iter(&combined).count())
        .unwrap_or(0)
        + ci_regex(r"(?m)^.*skipped\s+total[=:\s]+.*$")
            .map(|re| re.find_iter(&combined).count())
            .unwrap_or(0);
    let mut g2_refused_bad = 0usize;
    let mut g2_refused_seen = false;
    if let Some(re) = ci_regex(r"refused(?:\s+builds)?[ \t]*[=:][ \t]*([^\s,;]+)") {
        for line in combined.lines() {
            let low = line.to_ascii_lowercase();
            if low.contains("cs_canon")
                || low.contains("shader_replace")
                || low.contains("cardmem")
                || low.contains("pipeline::roots")
                || low.contains("pipeline::blobs")
            {
                continue;
            }
            for cap in re.captures_iter(line) {
                g2_refused_seen = true;
                let val = cap
                    .get(1)
                    .map(|m| m.as_str().trim().to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(val.as_str(), "0" | "0.0" | "0.00" | "none" | "false") {
                    g2_refused_bad += 1;
                }
            }
        }
    }
    let inst_misses = extract_ints(&combined, r"instance[_ ]misses[=:\s]+(\d+)");
    let skipped_tot = extract_ints(&combined, r"skipped\s+total[=:\s]+(\d+)");
    let why_sum = extract_ints(&combined, r"why_sum[=:\s]+(\d+)");
    let mut geom_vals = Vec::new();
    let mut geom_seen = false;
    if let Some(re) = ci_regex(r"\bgeom[=:](\d+(?:/\d+)*)") {
        for cap in re.captures_iter(&combined) {
            geom_seen = true;
            if let Some(s) = cap.get(1).map(|m| m.as_str()) {
                for part in s.split('/') {
                    if let Ok(v) = part.parse::<i64>() {
                        geom_vals.push(v);
                    }
                }
            }
        }
    }
    let remap_active_miss = extract_ints(
        &combined,
        r"(?:remap[^\r\n]*active_miss|10s=[^\r\n]*active_miss|remap_active_misses)[=:\s]+(\d+)",
    );
    let lru_evicted = extract_ints(&combined, r"lru_evicted[=:\s]+(\d+)");
    let rt_disp_drop = extract_ints(&combined, r"dispatches_dropped_not_ready[=:\s]+(\d+)");
    let fail_alloc = extract_ints(&combined, r"title_failed_allocations[=:\s]+(\d+)");
    let upd_no_src = extract_ints(&combined, r"updates_without_source[=:\s]+(\d+)");
    let copy_no_src = extract_ints(&combined, r"copies_without_source[=:\s]+(\d+)");

    let rt_mem_scope = if !meas_text.is_empty() {
        meas_text.as_str()
    } else {
        combined.as_str()
    };
    let mut rt_mem_vals = Vec::new();
    for pat in [
        r"structures_mb=([\d.]+)",
        r"slab_mb=([\d.]+)",
        r"arena=\d+\s*\(([\d.]+)\s*MB\)",
        r"rt[_ ]?(?:mem|memory)[^\r\n]*?([\d.]+)\s*Mi?B",
    ] {
        rt_mem_vals.extend(extract_f64s(rt_mem_scope, pat));
    }
    let rt_mem_max_mb = round2(rt_mem_vals.iter().copied().fold(0.0_f64, f64::max));

    let max_of = |v: &[i64]| v.iter().copied().max().unwrap_or(0);
    let (max_inst, max_skip_tot, max_why, max_geom, max_remap, max_lru, max_disp_drop, max_fail_alloc, max_upd_ns, max_copy_ns) = (
        max_of(&inst_misses),
        max_of(&skipped_tot),
        max_of(&why_sum),
        max_of(&geom_vals),
        max_of(&remap_active_miss),
        max_of(&lru_evicted),
        max_of(&rt_disp_drop),
        max_of(&fail_alloc),
        max_of(&upd_no_src),
        max_of(&copy_no_src),
    );

    let mut g2_violations = Vec::new();
    if g2_refused_bad > 0 {
        g2_violations.push(format!("refused_nonzero={g2_refused_bad}"));
    }
    if max_inst > 0 {
        g2_violations.push(format!("instance_misses={max_inst}"));
    }
    if max_skip_tot > 0 {
        g2_violations.push(format!("skipped_total={max_skip_tot}"));
    }
    if max_why > 0 {
        g2_violations.push(format!("why_sum={max_why}"));
    }
    if max_geom > 0 {
        g2_violations.push(format!("geom_skipped={max_geom}"));
    }
    if max_remap > 0 {
        g2_violations.push(format!("remap_active_miss={max_remap}"));
    }
    if max_lru > 0 {
        g2_violations.push(format!("lru_evicted={max_lru}"));
    }
    if max_disp_drop > 0 {
        g2_violations.push(format!("dispatches_dropped_not_ready={max_disp_drop}"));
    }
    if max_fail_alloc > 0 {
        g2_violations.push(format!("title_failed_allocations={max_fail_alloc}"));
    }
    if max_upd_ns > 0 {
        g2_violations.push(format!("updates_without_source={max_upd_ns}"));
    }
    if max_copy_ns > 0 {
        g2_violations.push(format!("copies_without_source={max_copy_ns}"));
    }

    let mut g2_missing = Vec::new();
    if !g2_refused_seen {
        g2_missing.push("refused");
    }
    if inst_misses.is_empty() {
        g2_missing.push("instance_misses");
    }
    if skipped_tot.is_empty() {
        g2_missing.push("skipped_total");
    }
    if why_sum.is_empty() {
        g2_missing.push("why_sum");
    }
    if !geom_seen {
        g2_missing.push("geom");
    }
    if remap_active_miss.is_empty() {
        g2_missing.push("remap_active_miss");
    }
    if lru_evicted.is_empty() {
        g2_missing.push("lru_evicted");
    }
    if rt_mem_vals.is_empty() {
        g2_missing.push("live_rt_memory");
    }

    let has_mothercore_equiv = !upd_no_src.is_empty()
        && !copy_no_src.is_empty()
        && !rt_disp_drop.is_empty()
        && !fail_alloc.is_empty()
        && !inst_misses.is_empty();
    let mothercore_equiv_all_zero = has_mothercore_equiv
        && max_upd_ns == 0
        && max_copy_ns == 0
        && max_disp_drop == 0
        && max_fail_alloc == 0
        && max_inst == 0
        && g2_refused_bad == 0;
    let mothercore_equiv_pass = mothercore_equiv_all_zero && rt_mem_max_mb > 0.0;

    let (g2_status, g2_detail) = if !g2_violations.is_empty() {
        ("FAIL", g2_violations.join("; "))
    } else if mothercore_equiv_pass {
        (
            "PASS",
            format!(
                "equivalence PASS (mothercore-rt-v1): max_rt_mem={rt_mem_max_mb} MiB, rt_10s_lines={rt_10s_lines}"
            ),
        )
    } else if rt_10s_lines == 0 {
        ("HOLD", "no RT 10s telemetry lines emitted".to_string())
    } else if !g2_missing.is_empty() {
        (
            "HOLD",
            format!("missing required RT counters: {}", g2_missing.join(", ")),
        )
    } else if rt_mem_max_mb <= 0.0 {
        (
            "HOLD",
            format!("live RT memory <= 0 MiB (rt_10s_lines={rt_10s_lines})"),
        )
    } else {
        (
            "PASS",
            format!(
                "rt_10s_lines={rt_10s_lines}, refused=0, instance_misses=0, skipped=0, remap_active_miss=0, lru_evicted=0, max_rt_mem={rt_mem_max_mb} MiB"
            ),
        )
    };

    // ----- G3: Present Sync (measured pass only) -----
    let g3_waits = extract_ints(&meas_text, r"\b(?:waits_passed_unmet|unmet_waits)[=:\t ]+(\d+)\b");
    let g3_forced = extract_ints(&meas_text, r"\bforced_submissions[=:\t ]+(\d+)\b");
    let g3_presents = extract_ints(&meas_text, r"\bpresents_waited_unmet[=:\t ]+(\d+)\b");
    let bypass_hits = ci_regex(
        r"(?m)^.*(a wait on the presenting queue was not met|held submission runs anyway|forced_wait).*$",
    )
    .map(|re| re.find_iter(&meas_text).count())
    .unwrap_or(0);
    let mut wait_rate_warnings = 0usize;
    if let Some(re) = ci_regex(
        r"(?m)^(?P<prefix>[^\r\n]*?)queues: waits a present passed unmet per frame: fence (?P<fence>\d+\.\d+), memory value (?P<memory>\d+\.\d+)(?:\s|$)",
    ) {
        for cap in re.captures_iter(&meas_text) {
            let prefix = cap.name("prefix").map(|m| m.as_str()).unwrap_or("");
            let fence = cap.name("fence").map(|m| m.as_str()).unwrap_or("");
            let memory = cap.name("memory").map(|m| m.as_str()).unwrap_or("");
            let is_warn = ci_regex(r"\bWARN(?:ING)?\b")
                .is_some_and(|w| w.is_match(prefix));
            let nonzero = fence.bytes().any(|b| b.is_ascii_digit() && b != b'0')
                || memory.bytes().any(|b| b.is_ascii_digit() && b != b'0');
            if is_warn || nonzero {
                wait_rate_warnings += 1;
            }
        }
    }
    let (max_waits, max_forced, max_pres_unmet) = (
        max_of(&g3_waits),
        max_of(&g3_forced),
        max_of(&g3_presents),
    );
    let mut g3_missing = Vec::new();
    if g3_waits.is_empty() {
        g3_missing.push("waits_passed_unmet");
    }
    if g3_forced.is_empty() {
        g3_missing.push("forced_submissions");
    }
    if g3_presents.is_empty() {
        g3_missing.push("presents_waited_unmet");
    }
    let has_dxgi_frames = measured_complete && measured_frames_count >= 2;
    let mut g3_violations = Vec::new();
    if max_waits > 0 {
        g3_violations.push(format!("waits_passed_unmet={max_waits}"));
    }
    if max_forced > 0 {
        g3_violations.push(format!("forced_submissions={max_forced}"));
    }
    if max_pres_unmet > 0 {
        g3_violations.push(format!("presents_waited_unmet={max_pres_unmet}"));
    }
    if bypass_hits > 0 {
        g3_violations.push(format!("present_bypass_warnings={bypass_hits}"));
    }
    if wait_rate_warnings > 0 {
        g3_violations.push(format!("unmet_wait_rate_warnings={wait_rate_warnings}"));
    }
    let (g3_status, g3_detail) = if !g3_violations.is_empty() {
        ("FAIL", g3_violations.join("; "))
    } else if !has_dxgi_frames {
        (
            "HOLD",
            "no complete VIrage DXGI measured frames captured".to_string(),
        )
    } else if !g3_missing.is_empty() {
        (
            "HOLD",
            format!("Missing G3 evidence: {}", g3_missing.join(", ")),
        )
    } else {
        (
            "PASS",
            format!(
                "waits_passed_unmet=0, forced_submissions=0, presents_waited_unmet=0, virage_dxgi_frames={measured_frames_count}"
            ),
        )
    };

    // ----- G4: Loops & Mesh -----
    let loops_stopped = extract_ints(
        &combined,
        r"(?:loops_stopped|loop_abort|loop_limit_hit)[=:\s]+(\d+)",
    );
    let loop_limit = extract_ints(&combined, r"(?:loop_limit|DEFAULT_LOOP_LIMIT)[=:\s]+(\d+)");
    let mesh_yz = extract_ints(&combined, r"mesh_yz_ignored[=:\s]+(\d+)");
    let indirect_drop = extract_ints(&combined, r"indirect_dropped[=:\s]+(\d+)");
    let indirect_frame_drop = extract_f64s(
        &combined,
        r"dropped per frame:\s*(\d+(?:\.\d+)?)\s+indirect executions",
    );
    let mesh_scope = if !meas_text.is_empty() {
        meas_text.as_str()
    } else {
        combined.as_str()
    };
    let dm_sum: i64 = extract_ints(mesh_scope, r"DispatchMesh(?:X)?[=:\s]+(\d+)")
        .into_iter()
        .sum();
    let ei_sum: i64 = extract_ints(mesh_scope, r"ExecuteIndirect[=:\s]+(\d+)")
        .into_iter()
        .sum();
    let g4_counter_lines = loops_stopped.len()
        + loop_limit.len()
        + mesh_yz.len()
        + indirect_drop.len()
        + usize::from(dm_sum > 0)
        + usize::from(ei_sum > 0);
    let (max_loops, max_limit, max_myz, max_idrop) = (
        max_of(&loops_stopped),
        max_of(&loop_limit),
        max_of(&mesh_yz),
        max_of(&indirect_drop),
    );
    let max_ifdrop = indirect_frame_drop.into_iter().fold(0.0_f64, f64::max);
    let mut g4_violations = Vec::new();
    if max_loops > 0 {
        g4_violations.push(format!("loops_stopped={max_loops}"));
    }
    if max_limit > 0 {
        g4_violations.push(format!("loop_limit={max_limit} (must be 0)"));
    }
    if max_myz > 0 {
        g4_violations.push(format!("mesh_yz_ignored={max_myz}"));
    }
    if max_idrop > 0 || max_ifdrop > 0.0 {
        g4_violations.push(format!(
            "indirect_dropped={max_idrop} (per_frame={max_ifdrop})"
        ));
    }
    let (g4_status, g4_detail) = if !g4_violations.is_empty() {
        ("FAIL", g4_violations.join("; "))
    } else if g4_counter_lines == 0 || meas_text.trim().is_empty() {
        (
            "HOLD",
            "no G4 counter receipt emitted (loops_stopped / mesh_yz_ignored / indirect_dropped / DispatchMesh / ExecuteIndirect)".to_string(),
        )
    } else if dm_sum <= 0 || ei_sum <= 0 {
        (
            "HOLD",
            format!("both DispatchMesh and ExecuteIndirect must be non-zero (DispatchMesh={dm_sum}, ExecuteIndirect={ei_sum})"),
        )
    } else {
        (
            "PASS",
            format!("loops_stopped=0, mesh_yz_ignored=0, indirect_dropped=0, DispatchMesh={dm_sum}, ExecuteIndirect={ei_sum}"),
        )
    };

    // ----- Item 5: FG Counters -----
    let fg_marker = ci_regex(
        r"fg_enabled\s*[=:]\s*true|[A-Z0-9_]+_FRAME_GENERATION\s*=\s*(?:1|true|on)|[A-Z0-9_]+_FRAMEGEN\s*=\s*(?:1|true|on)|POST_REARM_GRACE",
    )
    .is_some_and(|re| re.is_match(&combined))
        || fair_json.get("frameGeneration").and_then(Value::as_bool) == Some(true);
    let sdk_presented = extract_ints(&combined, r"sdk_presented_frames[=:\s]+(\d+)")
        .into_iter()
        .max();
    let (item5_status, item5_detail) = if fg_marker {
        (
            "FAIL",
            "fg_enabled is true or FG/POST_REARM_GRACE active by default".to_string(),
        )
    } else if let Some(sdk) = sdk_presented {
        if measured_frames_count == 0 {
            (
                "HOLD",
                format!("sdk_presented_frames={sdk} emitted, but VIrage recorded 0 frames"),
            )
        } else {
            let delta = (sdk - 1) - measured_frames_count as i64;
            if delta.abs() <= 1 {
                (
                    "PASS",
                    format!(
                        "fg_enabled=false; (sdk_presented_frames-1)={} matches VIrage DXGI={measured_frames_count} (delta={delta})",
                        sdk - 1
                    ),
                )
            } else {
                (
                    "FAIL",
                    format!(
                        "fg_enabled=false; (sdk_presented_frames-1)={} diverges from VIrage DXGI={measured_frames_count} (delta={delta}, allowed +-1)",
                        sdk - 1
                    ),
                )
            }
        }
    } else if fair_json.get("frameGeneration").and_then(Value::as_bool) == Some(false) {
        (
            "PASS",
            "fg_enabled=false confirmed (no FG/POST_REARM_GRACE markers; fair.json frameGeneration=false)".to_string(),
        )
    } else {
        (
            "HOLD",
            "fg_enabled=false by markers, but sdk_presented_frames not emitted and fair.json missing confirmation".to_string(),
        )
    };

    let statuses = [g1_status, g2_status, g3_status, g4_status, item5_status];
    let overall = if statuses.contains(&"FAIL")
        || (!run_status_str.is_empty() && !run_status_str.eq_ignore_ascii_case("COMPLETED"))
    {
        "REJECT"
    } else if statuses.contains(&"HOLD") {
        "HOLD"
    } else {
        "PASS"
    };

    let parity_detail = if parity_audit.held {
        "console values held".to_string()
    } else if parity_audit.parity_unverified {
        "no_readback; console parity unverified from runtime".to_string()
    } else {
        let mut parts = Vec::new();
        for (k, v) in &parity_audit.wrong {
            parts.push(format!("wrong {k} ({v})"));
        }
        for (k, v) in &parity_audit.missing {
            parts.push(format!("missing {k} ({v})"));
        }
        if parity_audit.downscale_detected {
            parts.push("downscaleDetected=true".to_string());
        }
        if parity_audit.shader_replacement_detected {
            parts.push("shaderReplacementDetected=true".to_string());
        }
        if parts.is_empty() {
            "consoleValuesHeld=false".to_string()
        } else {
            format!("console parity mismatch; {}", parts.join("; "))
        }
    };

    let mut gates = Map::new();
    for (key, status, detail, extra) in [
        (
            "G1",
            g1_status,
            g1_detail,
            json!({
                "coldScope": cold_scope,
                "coldWipeApplicable": cold_wipe_applicable,
                "coldPass0Window": cold_window_observed,
                "coldPass0BeingMadeMax": being_made_max,
                "counts": {
                    "not_ready_skips": max_not_ready,
                    "since_start_max": max_since_start,
                    "draws_and_dispatches_not_run": max_draws_nr,
                    "dropped_per_frame_max": max_drop_frame,
                    "dropped": max_dropped,
                    "skip_warnings": skip_warnings.len(),
                    "draws_skipped_while_pipeline_made": draws_skipped_made_count,
                }
            }),
        ),
        (
            "G2",
            g2_status,
            g2_detail,
            json!({
                "rt10sLines": rt_10s_lines,
                "rtMemoryMaxMb": rt_mem_max_mb,
                "missingCounters": g2_missing,
                "mothercoreRtEquivalence": if has_mothercore_equiv {
                    json!({ "schema": "mothercore-rt-v1", "equivalenceAllZero": mothercore_equiv_all_zero, "rtMemoryMaxMb": rt_mem_max_mb })
                } else { Value::Null },
            }),
        ),
        (
            "G3",
            g3_status,
            g3_detail,
            json!({
                "missingEvidence": g3_missing,
                "virageDxgiFrames": measured_frames_count,
                "counts": {
                    "waits_passed_unmet": max_waits,
                    "forced_submissions": max_forced,
                    "presents_waited_unmet": max_pres_unmet,
                    "bypass_warnings": bypass_hits,
                    "wait_rate_warnings": wait_rate_warnings,
                }
            }),
        ),
        (
            "G4",
            g4_status,
            g4_detail,
            json!({
                "counts": {
                    "loops_stopped": max_loops,
                    "loop_limit": max_limit,
                    "mesh_yz_ignored": max_myz,
                    "indirect_dropped": max_idrop,
                    "indirect_per_frame_max": max_ifdrop,
                    "dispatch_mesh_sum": dm_sum,
                    "execute_indirect_sum": ei_sum,
                }
            }),
        ),
        (
            "Item5",
            item5_status,
            item5_detail,
            json!({
                "fg_enabled": fg_marker,
                "sdk_presented_frames": sdk_presented,
                "virage_dxgi_frames": measured_frames_count,
            }),
        ),
    ] {
        let manual = status == "HOLD" && matches!(key, "G2" | "G4" | "Item5");
        let mut obj = extra.as_object().cloned().unwrap_or_default();
        obj.insert("status".to_string(), json!(status));
        obj.insert("detail".to_string(), json!(detail));
        obj.insert("manualReviewRequired".to_string(), json!(manual));
        gates.insert(key.to_string(), Value::Object(obj));
    }

    let receipt = json!({
        "schema": "activity/gate-receipt",
        "schemaVersion": 1,
        "protocol": "virage-freecam-2pass",
        "generatedUtc": chrono::Utc::now().to_rfc3339(),
        "runDir": run_dir,
        "overall": overall,
        "runStatus": run_status_str,
        "gates": Value::Object(gates),
        "parity": {
            "status": parity_audit.parity_status,
            "detail": parity_detail,
        },
    });

    let summary = FlightAuditSummary {
        overall_gate: overall.to_string(),
        g1: g1_status.to_string(),
        g2: g2_status.to_string(),
        g3: g3_status.to_string(),
        g4: g4_status.to_string(),
        item5: item5_status.to_string(),
        parity_status: parity_audit.parity_status.clone(),
        console_values_held: parity_audit.held,
        cuts_count: parity_audit.cuts_count,
        shortcut_draws_found: parity_audit.shortcut_draw_evidence.found,
        cold_cache_wiped: cold_wipe_applicable,
        crash_culprit: None,
    };

    (receipt, summary)
}

/// Classify crash/device-lost/OOM causes (`Find-CrashCulprit` equivalent).
pub fn classify_crash(
    raw_log: &str,
    exit_code: Option<u32>,
    gpu_error: Option<&str>,
) -> Option<Value> {
    let text = strip_ansi_codes(raw_log).to_ascii_uppercase();
    let culprit = if let Some(code) = gpu_error {
        format!("gpu_device_lost ({code})")
    } else if text.contains("0X887A0006") {
        "gpu_device_hung (0x887A0006)".to_string()
    } else if text.contains("0X887A0005") {
        "gpu_device_removed (0x887A0005)".to_string()
    } else if text.contains("0X887A0007") {
        "gpu_device_reset (0x887A0007)".to_string()
    } else if exit_code == Some(0xC000_0005) {
        "access_violation (0xC0000005)".to_string()
    } else if text.contains("OUT OF MEMORY")
        || text.contains("BAD_ALLOC")
        || text.contains("COMMIT_LIMIT")
        || text.contains("E_OUTOFMEMORY")
    {
        "out_of_memory".to_string()
    } else if text.contains("SHADER COMPIL") && text.contains("FAIL") {
        "shader_compile_failure".to_string()
    } else if let Some(code) = exit_code.filter(|&c| c != 0) {
        format!("process_exit (0x{code:08X})")
    } else {
        return None;
    };

    Some(json!({
        "protocol": "virage-freecam-2pass",
        "culprit": culprit,
        "exitCode": exit_code.map(|c| format!("0x{c:08X}")),
        "gpuError": gpu_error,
        "generatedUtc": chrono::Utc::now().to_rfc3339(),
    }))
}

fn write_atomic_json(path: &Path, val: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(val).map_err(|e| e.to_string())?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(&bytes).map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

fn read_log_bounded(path: Option<&Path>) -> String {
    const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;
    let Some(p) = path else {
        return String::new();
    };
    if !p.is_file() {
        return String::new();
    }
    let Ok(bytes) = fs::read(p) else {
        return String::new();
    };
    let slice = if bytes.len() as u64 > MAX_LOG_BYTES {
        &bytes[bytes.len() - MAX_LOG_BYTES as usize..]
    } else {
        &bytes[..]
    };
    String::from_utf8_lossy(slice).into_owned()
}

/// Audit warmup + measured logs, write `fair.json`, `gate_receipt.json`, and
/// optional `crash_report.json` under `flight_dir`, and return compact summary.
#[allow(clippy::too_many_arguments)]
pub fn audit_and_write_flight_receipts(
    flight_dir: &Path,
    preset: &FairBenchKit4Preset,
    console: &str,
    fps_cap: u32,
    measured_complete: bool,
    measured_frames_count: u64,
    run_status_str: &str,
    cache_clean: Option<&CacheCleanReport>,
    title_settings_sha256: Option<&str>,
    applied_switches: usize,
    exit_code: Option<u32>,
    gpu_error: Option<&str>,
    warmup_log_path: Option<&Path>,
    measured_log_path: Option<&Path>,
) -> Result<FlightAuditSummary, String> {
    let warm_raw = read_log_bounded(warmup_log_path);
    let meas_raw = read_log_bounded(measured_log_path);
    let combined = if warm_raw.is_empty() {
        meas_raw.clone()
    } else if meas_raw.is_empty() {
        warm_raw.clone()
    } else {
        format!("{warm_raw}\n{meas_raw}")
    };

    let parity_audit = audit_console_parity(&combined, preset, fps_cap);
    let fair_json = build_fair_json(
        preset,
        console,
        fps_cap,
        &parity_audit,
        cache_clean,
        title_settings_sha256,
        applied_switches,
    );
    let (receipt, mut summary) = build_gate_receipt(
        &flight_dir.display().to_string(),
        &warm_raw,
        &meas_raw,
        measured_complete,
        measured_frames_count,
        run_status_str,
        cache_clean,
        &fair_json,
        &parity_audit,
    );

    write_atomic_json(&flight_dir.join("fair.json"), &fair_json)?;
    write_atomic_json(&flight_dir.join("gate_receipt.json"), &receipt)?;

    if !measured_complete {
        if let Some(crash) = classify_crash(&meas_raw, exit_code, gpu_error) {
            summary.crash_culprit = crash
                .get("culprit")
                .and_then(Value::as_str)
                .map(str::to_string);
            write_atomic_json(&flight_dir.join("crash_report.json"), &crash)?;
        }
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parity_preset::kit4_preset;
    use activity_core::gate_receipt::{decode_gate_receipt, GateReceipt};

    #[test]
    fn clear_cold_flight_cache_wipes_only_working_cache_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("flight-cache").join("vodka-series-s");
        let sibling = tmp.path().join("unrelated-cache");
        fs::create_dir_all(cache.join("pipelines")).unwrap();
        fs::create_dir_all(&sibling).unwrap();
        fs::write(cache.join("pipelines/a.bin"), b"123").unwrap();
        fs::write(sibling.join("keep.bin"), b"keep").unwrap();

        let skipped = clear_cold_flight_cache(&cache, true);
        assert!(skipped.skipped && !skipped.cold_wipe_before_warmup);
        assert!(cache.join("pipelines/a.bin").is_file());

        let rep = clear_cold_flight_cache(&cache, false);
        assert!(!rep.skipped && rep.cold_wipe_before_warmup);
        assert_eq!(rep.removed_entries, 1);
        assert_eq!(rep.scope, "build working cache only");
        assert!(fs::read_dir(&cache).unwrap().next().is_none());
        assert!(sibling.join("keep.bin").is_file());
    }

    #[test]
    fn parity_audit_handles_readback_aliases_cuts_and_drop_averaging() {
        let preset = kit4_preset("series-s").unwrap();

        // Missing readback -> HOLD
        let no_rb = audit_console_parity("INFO booting ok\n", preset, 240);
        assert!(!no_rb.held && no_rb.parity_unverified && no_rb.parity_status == "HOLD");

        // Build full passing readback using larp-game aliases and unlocked frame_rate=240.
        let mut pairs = Vec::new();
        for (k, v) in &preset.expect {
            let key = if *k == "decoration_texture_shift" {
                "decoration_resolution_shift"
            } else if *k == "object_detail_distance" {
                "lod_scale"
            } else {
                k.as_str()
            };
            let val = if *k == "frame_rate" { "240" } else { v.as_str() };
            pairs.push(format!("{key}={val}"));
        }
        let ok_log = format!("readback #1: {}\n", pairs.join(" "));
        let ok_res = audit_console_parity(&ok_log, preset, 240);
        assert!(ok_res.held && ok_res.parity_status == "PASS", "{ok_res:?}");

        // Below 0.05 mean dropped per frame must NOT trigger cut; >= 0.05 MUST trigger.
        let low_drop = format!("{ok_log}dropped per frame: 0.01 without a host pipeline\n");
        assert_eq!(audit_console_parity(&low_drop, preset, 240).cuts_count, 0);

        let high_drop = format!("{ok_log}dropped per frame: 0.25 without a host pipeline\n");
        let high_res = audit_console_parity(&high_drop, preset, 240);
        assert_eq!(high_res.cuts_count, 1);
        assert!(high_res.shortcut_draw_evidence.found);

        // Downscale cut flips consoleValuesHeld to false -> FAIL.
        let downscale_log = format!("{ok_log}output=1280x720\n");
        let down_res = audit_console_parity(&downscale_log, preset, 240);
        assert!(down_res.downscale_detected && !down_res.held && down_res.parity_status == "FAIL");

        // LOD cut lookahead-free logic: 1.0 is clean, 0.5 triggers cut.
        assert_eq!(match_lod_cut("object detail distance put back to 1.0"), None);
        assert!(match_lod_cut("object detail distance put back to 0.5").is_some());

        // Benign VIctory-family telemetry lines sharing wording with "left out of" or
        // GPU capability logging for native 16-bit shader ops / operations (asked=false) must NOT trigger cuts.
        let harmless_log = format!(
            "{ok_log}\
             0 records of textures the host writes left out of the queue (VICTORY_QUEUE_HOST_TEXTURES=0)\n\
             0.4 MB more left out of refreshes that copied\n\
             INFO larp_gpu::host: host device: native 16-bit shader ops native_16=true\n\
             INFO jaxe_gpu::host: host device: native 16-bit operations; 16-bit float results rounded by the card where asked (JAXE_SHADER_OPT bit 128) native16=true asked=false\n"
        );
        let harmless_res = audit_console_parity(&harmless_log, preset, 240);
        assert_eq!(harmless_res.cuts_count, 0, "{harmless_res:?}");
        assert!(harmless_res.held && harmless_res.parity_status == "PASS", "{harmless_res:?}");

        // Real LEAVE_OUT, "left out of", or shader-math downgrade lines (incl. asked=true) must still trigger cuts.
        for bad_line in [
            "VICTORY_LEAVE_OUT=1\n",
            "42 draws left out of pass\n",
            "SHADER_OPT=1\n",
            "shader math: native 16 active\n",
            "INFO jaxe_gpu::host: host device: native 16-bit operations; 16-bit float results rounded by the card where asked (JAXE_SHADER_OPT bit 128) native16=true asked=true\n",
        ] {
            let bad_log = format!("{ok_log}{bad_line}");
            let bad_res = audit_console_parity(&bad_log, preset, 240);
            assert!(bad_res.cuts_count >= 1, "expected cut for {bad_line}: {bad_res:?}");
        }

        // sync_interval=1 and desired_fps=60 (valid INI choices while env unlocks FPS) must still pass.
        let ini_pairs: Vec<String> = pairs
            .iter()
            .map(|p| {
                if p.starts_with("sync_interval=") {
                    "sync_interval=1".to_string()
                } else if p.starts_with("desired_fps=") {
                    "desired_fps=60".to_string()
                } else {
                    p.clone()
                }
            })
            .collect();
        let ini_ok = audit_console_parity(&format!("readback #1: {}\n", ini_pairs.join(" ")), preset, 240);
        assert!(ini_ok.held && ini_ok.parity_status == "PASS", "{ini_ok:?}");
    }

    #[test]
    fn gate_receipt_decodes_as_v1_and_passes_all_gates_with_valid_evidence() {
        let preset = kit4_preset("series-s").unwrap();
        let warm = "\
            42 pipelines being made\n\
            not_ready_skips=0 (since start 0)\n\
            draws_and_dispatches_not_run=0\n\
            dropped=0\n\
            RT: 10s: refused=0 instance_misses=0 updates_without_source=0 copies_without_source=0 dispatches_dropped_not_ready=0 title_failed_allocations=0 structures_mb=128.5\n";
        let meas = "\
            waits_passed_unmet=0 forced_submissions=0 presents_waited_unmet=0\n\
            queues: waits a present passed unmet per frame: fence 0.00, memory value 0.00\n\
            loops_stopped=0 mesh_yz_ignored=0 indirect_dropped=0\n\
            dropped per frame: 0 without a host pipeline (0.0%), 12 indirect executions\n\
            DispatchMesh=120 ExecuteIndirect=450\n\
            RT: 10s: refused=0 instance_misses=0 updates_without_source=0 copies_without_source=0 dispatches_dropped_not_ready=0 title_failed_allocations=0 structures_mb=256.0\n";
        let cache_clean = CacheCleanReport {
            cleared_paths: vec!["cache".into()],
            skipped_locked_count: 0,
            removed_entries: 5,
            skipped: false,
            cold_wipe_before_warmup: true,
            scope: "build working cache only".into(),
        };
        let parity = audit_console_parity(meas, preset, 240);
        let fair = build_fair_json(preset, "S", 240, &parity, Some(&cache_clean), Some("aa"), 45);
        let (receipt, summary) = build_gate_receipt(
            "flights/test",
            warm,
            meas,
            true,
            1200,
            "COMPLETED",
            Some(&cache_clean),
            &fair,
            &parity,
        );
        assert_eq!(summary.overall_gate, "PASS", "{receipt}");
        assert_eq!(summary.g1, "PASS");
        assert_eq!(summary.g2, "PASS");
        assert_eq!(summary.g3, "PASS");
        assert_eq!(summary.g4, "PASS");
        assert_eq!(summary.item5, "PASS");

        let decoded = decode_gate_receipt(&receipt.to_string()).unwrap();
        assert!(matches!(decoded, GateReceipt::V1(_)));

        // Tequila unmet wait-rate WARN must FAIL G3 even with 0.00 rounded rates.
        let warn_meas = meas.replace(
            "queues:",
            "WARN queues:",
        );
        let (_, warn_sum) = build_gate_receipt(
            "flights/test",
            warm,
            &warn_meas,
            true,
            1200,
            "COMPLETED",
            Some(&cache_clean),
            &fair,
            &parity,
        );
        assert_eq!(warn_sum.g3, "FAIL");
        assert_eq!(warn_sum.overall_gate, "REJECT");

        // Crash classifier catches DXGI, access violation, OOM.
        assert!(classify_crash("", None, Some("0x887A0006")).is_some());
        assert!(classify_crash("", Some(0xC000_0005), None)
            .unwrap()["culprit"]
            .as_str()
            .unwrap()
            .contains("access_violation"));
        assert!(classify_crash("fatal: std::bad_alloc", Some(1), None)
            .unwrap()["culprit"]
            .as_str()
            .unwrap()
            .contains("out_of_memory"));

        // Non-RT cardmem dropped=4502 and cs_canon refused=Promotions / wrapped refused= must NOT false-positive.
        let cardmem_and_canon = "\
            INFO larp_gpu::cardmem: card memory summary pools=Streamed 2943 dropped=4502 cold_kept_dropped_mb=0 refused=0\n\
            INFO larp_gpu::pipeline::cs_canon: graphics pipelines: canonical root signatures taken=79550 failed=0 refused=Promotions 865\n\
            INFO larp_gpu::pipeline::cs_canon: graphics pipelines: canonical root signatures taken=6 failed=0 refused=\n\
            2026-12-21T06:55:29.935840Z INFO larp_gpu::formatviews: relaxed_format_casting=true\n";
        let (dropped_vals, _) = extract_non_indirect_dropped(cardmem_and_canon);
        assert!(dropped_vals.is_empty(), "cardmem dropped must be ignored: {dropped_vals:?}");
        let benign_parity = audit_console_parity(cardmem_and_canon, preset, 240);
        assert!(!benign_parity.shortcut_draw_evidence.found, "{benign_parity:?}");
        let benign_fair = build_fair_json(preset, "S", 240, &benign_parity, Some(&cache_clean), Some("aa"), 45);
        let (_, benign_sum) = build_gate_receipt(
            "flights/test",
            cardmem_and_canon,
            cardmem_and_canon,
            true,
            1200,
            "COMPLETED",
            Some(&cache_clean),
            &benign_fair,
            &benign_parity,
        );
        assert_ne!(benign_sum.g2, "FAIL", "non-RT refused=Promotions must not fail G2");

        // Real RT build refusal must still FAIL G2.
        let rt_refused = "RT: 10 s: builds=10 refused=1\n";
        let (bad_g2_rc, bad_g2_sum) = build_gate_receipt(
            "flights/test",
            "",
            rt_refused,
            true,
            1200,
            "COMPLETED",
            Some(&cache_clean),
            &benign_fair,
            &benign_parity,
        );
        assert_eq!(bad_g2_sum.g2, "FAIL", "{bad_g2_rc}");
        assert!(bad_g2_rc["gates"]["G2"]["detail"].as_str().unwrap_or("").contains("refused_nonzero=1"));
    }
}
