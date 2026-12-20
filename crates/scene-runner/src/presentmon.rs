// SPDX-License-Identifier: GPL-3.0-or-later
//! Concurrent unelevated ETW `PresentMon.exe` (2.6.1) sidecar helpers and CSV parser.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MetricSummary {
    pub count: u64,
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

impl MetricSummary {
    pub fn from_samples(mut vals: Vec<f64>) -> Self {
        vals.retain(|v| v.is_finite() && *v >= 0.0);
        if vals.is_empty() {
            return Self::default();
        }
        vals.sort_by(f64::total_cmp);
        let n = vals.len();
        let mean = vals.iter().sum::<f64>() / n as f64;
        let pct = |p: f64| -> f64 {
            let idx = ((p * n as f64).ceil() as usize).saturating_sub(1).min(n - 1);
            vals[idx]
        };
        Self {
            count: n as u64,
            mean,
            p50: pct(0.50),
            p95: pct(0.95),
            p99: pct(0.99),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresentMonCapture {
    pub csv_path: PathBuf,
    pub capture_start_qpc_ns: u128,
    pub capture_end_qpc_ns: u128,
    pub row_count: u64,
    pub present_modes: BTreeMap<String, u64>,
    pub ms_between_presents: MetricSummary,
    pub ms_between_display_change: MetricSummary,
    pub effective_fg_ratio: f32,
    pub display_change_stratified: bool,
    pub background_verdict: String,
    pub present_stall_detected: bool,
    pub longest_present_gap_ms: f64,
}

/// Build CLI args for unelevated `PresentMon.exe` 2.6.1 ETW capture.
pub fn build_presentmon_args(process_name: &str, csv_path: &Path, timed_secs: u64) -> Vec<String> {
    vec![
        "-process_name".to_string(),
        process_name.to_string(),
        "-output_file".to_string(),
        csv_path.to_string_lossy().into_owned(),
        "-timed".to_string(),
        timed_secs.to_string(),
        "-terminate_after_timed".to_string(),
        "-no_console_stats".to_string(),
    ]
}

fn parse_metric(cell: Option<&str>) -> Option<f64> {
    let s = cell?.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("NA") {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Parse a `PresentMon 2.6.1` CSV string, skipping `NA` cells and flagging
/// sliding-window present wedges (`JAXE` frame-4277 class).
pub fn parse_presentmon_csv(
    csv_path: PathBuf,
    csv_text: &str,
    window_ms: Option<(f64, f64)>,
    stall_threshold_ms: f64,
    effective_fg_ratio: f32,
    background_verdict: &str,
) -> PresentMonCapture {
    let mut lines = csv_text.lines();
    let Some(header_line) = lines.next() else {
        return PresentMonCapture {
            csv_path,
            effective_fg_ratio,
            background_verdict: background_verdict.to_string(),
            ..Default::default()
        };
    };
    let headers: Vec<&str> = header_line.split(',').map(str::trim).collect();
    let col_idx = |name: &str| headers.iter().position(|h| h.eq_ignore_ascii_case(name));

    let mode_i = col_idx("PresentMode");
    let time_i = col_idx("TimeInMs");
    let mbp_i = col_idx("MsBetweenPresents");
    let mbdc_i = col_idx("MsBetweenDisplayChange");

    let mut row_count = 0u64;
    let mut present_modes: BTreeMap<String, u64> = BTreeMap::new();
    let mut mbp_vals = Vec::new();
    let mut mbdc_vals = Vec::new();
    let mut prev_time: Option<f64> = None;
    let mut longest_gap = 0.0f64;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').collect();
        let time_ms = time_i.and_then(|i| parse_metric(cols.get(i).copied()));
        if let (Some((lo, hi)), Some(t)) = (window_ms, time_ms) {
            if t < lo || t > hi {
                continue;
            }
        }
        row_count += 1;
        if let Some(t) = time_ms {
            if let Some(prev) = prev_time {
                let gap = (t - prev).max(0.0);
                if gap > longest_gap {
                    longest_gap = gap;
                }
            }
            prev_time = Some(t);
        }
        if let Some(mi) = mode_i {
            if let Some(mode) = cols.get(mi).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                *present_modes.entry(mode.to_string()).or_insert(0) += 1;
            }
        }
        if let Some(v) = mbp_i.and_then(|i| parse_metric(cols.get(i).copied())) {
            mbp_vals.push(v);
        }
        if let Some(v) = mbdc_i.and_then(|i| parse_metric(cols.get(i).copied())) {
            mbdc_vals.push(v);
        }
    }

    let present_stall_detected = stall_threshold_ms > 0.0 && longest_gap >= stall_threshold_ms;
    PresentMonCapture {
        csv_path,
        capture_start_qpc_ns: 0,
        capture_end_qpc_ns: 0,
        row_count,
        present_modes,
        ms_between_presents: MetricSummary::from_samples(mbp_vals),
        ms_between_display_change: MetricSummary::from_samples(mbdc_vals),
        effective_fg_ratio,
        // Unfocused captures degrade MsBetweenDisplayChange via desktop composition churn.
        display_change_stratified: effective_fg_ratio < 0.9,
        background_verdict: background_verdict.to_string(),
        present_stall_detected,
        longest_present_gap_ms: longest_gap,
    }
}
