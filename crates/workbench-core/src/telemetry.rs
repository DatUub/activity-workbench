//! Typed telemetry structs matching `docs/TELEMETRY-SCHEMA.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PcInfo {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gpu: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cpu: String,
    #[serde(default)]
    pub ram_mb: u64,
    #[serde(default)]
    pub vram_mb: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub os: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl PcInfo {
    pub fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FrameStats {
    #[serde(default)]
    pub avg_fps: f64,
    #[serde(default)]
    pub median_fps: f64,
    #[serde(default)]
    pub median_ms: f64,
    #[serde(default)]
    pub p95_ms: f64,
    #[serde(default)]
    pub p99_ms: f64,
    #[serde(default)]
    pub total_frames: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PassStats {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pass: String,
    #[serde(flatten)]
    pub stats: FrameStats,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Payload {
    #[serde(default)]
    pub avg_fps: f64,
    #[serde(default)]
    pub median_fps: f64,
    #[serde(default)]
    pub median_ms: f64,
    #[serde(default)]
    pub p95_ms: f64,
    #[serde(default)]
    pub p99_ms: f64,
    #[serde(default)]
    pub total_frames: u64,
    #[serde(default)]
    pub samples: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<PassStats>,
    #[serde(default)]
    pub logs: BTreeMap<String, String>,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub replacement_counts: BTreeMap<String, u64>,
    /// One-line crash diagnostics (error codes + module names) extracted
    /// from scrubbed logs when the run crashed. Omitted when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stability: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<Value>,
}

impl Payload {
    pub fn frame_stats(&self) -> FrameStats {
        FrameStats {
            avg_fps: self.avg_fps,
            median_fps: self.median_fps,
            median_ms: self.median_ms,
            p95_ms: self.p95_ms,
            p99_ms: self.p99_ms,
            total_frames: self.total_frames,
        }
    }
}

/// Compute frame stats from frametime samples in milliseconds.
pub fn compute_frame_stats(ms_samples: &[f64]) -> FrameStats {
    if ms_samples.is_empty() {
        return FrameStats::default();
    }
    let mut sorted: Vec<f64> = ms_samples.iter().copied().filter(|v| v.is_finite() && *v > 0.0).collect();
    if sorted.is_empty() {
        return FrameStats::default();
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let percentile = |p: f64| -> f64 {
        let idx = ((p * n as f64).ceil() as usize).saturating_sub(1).min(n - 1);
        sorted[idx]
    };
    let mean_ms: f64 = sorted.iter().sum::<f64>() / n as f64;
    let median_ms = percentile(0.5);
    FrameStats {
        avg_fps: if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 },
        median_fps: if median_ms > 0.0 { 1000.0 / median_ms } else { 0.0 },
        median_ms,
        p95_ms: percentile(0.95),
        p99_ms: percentile(0.99),
        total_frames: n as u64,
    }
}

/// Extract a one-line crash summary (error codes and module names, in
/// first-appearance order, de-duplicated) from scrubbed log texts. Returns
/// `None` when no crash markers are present. The caller gates this on the
/// draft's `crashed` flag.
pub fn extract_crash_summary(texts: &[&str]) -> Option<String> {
    use std::sync::OnceLock;
    static CODE_RES: OnceLock<Vec<regex::Regex>> = OnceLock::new();
    let res = CODE_RES.get_or_init(|| {
        [
            r"0x[0-9A-Fa-f]{8}",
            r"VK_ERROR_[A-Z0-9_]+",
            r"DXGI_ERROR_[A-Z0-9_]+",
            r"(?i)\b[A-Za-z0-9_.-]+\.(?:dll|exe|so)\b",
        ]
        .iter()
        .map(|p| regex::Regex::new(p).expect("valid crash regex"))
        .collect()
    });
    let mut seen: Vec<String> = Vec::new();
    for text in texts {
        // Collect matches with positions so codes/modules interleave in
        // first-appearance order across patterns.
        let mut found: Vec<(usize, String)> = Vec::new();
        for re in res.iter() {
            for m in re.find_iter(text) {
                found.push((m.start(), m.as_str().to_string()));
            }
        }
        found.sort_by_key(|(pos, _)| *pos);
        for (_, token) in found {
            if !seen.iter().any(|t| t.eq_ignore_ascii_case(&token)) {
                seen.push(token);
            }
        }
        if seen.len() >= 12 {
            break;
        }
    }
    if seen.is_empty() {
        None
    } else {
        seen.truncate(12);
        let mut summary = seen.join(", ");
        if summary.chars().count() > 500 {
            summary = summary.chars().take(500).collect();
        }
        Some(summary)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DraftRequest {
    pub run_code: String,
    pub console: String,
    pub crashed: bool,
    pub pc_info: PcInfo,
    pub payload: Payload,
}

impl DraftRequest {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}
