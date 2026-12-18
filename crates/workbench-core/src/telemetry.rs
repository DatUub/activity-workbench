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
