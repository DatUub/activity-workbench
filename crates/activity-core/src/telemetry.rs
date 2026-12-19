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

/// One enumerated GPU adapter from DXGI (Windows) or sysfs DRM (Linux).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_vram_mb: u64,
    pub shared_system_mb: u64,
    pub is_software: bool,
}

/// Privacy-clean automatic hardware snapshot collected at Workbench pairing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HwProbeSnapshot {
    pub gpu_name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_version: Option<String>,
    pub vram_mb: u64,
    #[serde(default)]
    pub all_gpus: Vec<GpuAdapterInfo>,
    pub cpu_model: String,
    pub physical_cores: u32,
    pub logical_cores: u32,
    pub ram_mb: u64,
    pub os_name: String,
    pub os_version: String,
    pub probe_source: String,
}

impl HwProbeSnapshot {
    /// Convert to privacy-clean `PcInfo` (no hostname, username, or serial).
    pub fn to_pc_info(&self) -> PcInfo {
        let mut extra = BTreeMap::new();
        extra.insert(
            "vendor_id".to_string(),
            Value::from(format!("0x{:04x}", self.vendor_id)),
        );
        extra.insert(
            "device_id".to_string(),
            Value::from(format!("0x{:04x}", self.device_id)),
        );
        extra.insert("physical_cores".to_string(), Value::from(self.physical_cores));
        extra.insert("logical_cores".to_string(), Value::from(self.logical_cores));
        if let Some(ref drv) = self.driver_version {
            if !drv.is_empty() {
                extra.insert("driver_version".to_string(), Value::from(drv.clone()));
            }
        }
        let os = if self.os_version.is_empty() {
            self.os_name.clone()
        } else if self.os_name.is_empty()
            || self
                .os_version
                .to_ascii_lowercase()
                .starts_with(&self.os_name.to_ascii_lowercase())
        {
            self.os_version.clone()
        } else {
            format!("{} {}", self.os_name, self.os_version)
        };
        PcInfo {
            gpu: self.gpu_name.clone(),
            cpu: self.cpu_model.clone(),
            ram_mb: self.ram_mb,
            vram_mb: self.vram_mb,
            os,
            extra,
        }
    }
}

/// One setting discrepancy detected during 1:1 console-parity auditing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParityDiffItem {
    pub setting_key: String,
    pub expected: String,
    pub actual: String,
    pub configurable: bool,
    pub reason: String,
}

/// One lossy shortcut observed for human Lead-to-Lead deduction review.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LossyShortcut {
    pub code: String,
    pub evidence_line: String,
    pub suggested_note: String,
}

/// Raw parsed gate evidence for Module 2. G2 defaults to `"hold"`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GateEvidence {
    pub parser_id: String,
    pub g1_status: String,
    pub g2_display_status: String,
    #[serde(default)]
    pub g2_raw_counters: BTreeMap<String, Value>,
    pub g3_fg_state: String,
    #[serde(default)]
    pub g4_mesh_loop_counters: BTreeMap<String, Value>,
    #[serde(default)]
    pub readback_stats: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_cfg_fingerprint: Option<String>,
}

impl Default for GateEvidence {
    fn default() -> Self {
        Self {
            parser_id: String::new(),
            g1_status: "unchecked".to_string(),
            g2_display_status: "hold".to_string(),
            g2_raw_counters: BTreeMap::new(),
            g3_fg_state: "unchecked".to_string(),
            g4_mesh_loop_counters: BTreeMap::new(),
            readback_stats: BTreeMap::new(),
            port_cfg_fingerprint: None,
        }
    }
}

/// Receipt emitted by Module 2 (`parity-auditor`) for a run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ParityReceipt {
    pub profile: String,
    pub parity_ok: bool,
    #[serde(default)]
    pub mismatches: Vec<ParityDiffItem>,
    #[serde(default)]
    pub lossy_shortcuts: Vec<LossyShortcut>,
    #[serde(default)]
    pub gate_evidence: GateEvidence,
}

/// Manifest stored inside `dirty/*_DIRTY-PARITY.7z` on parity failure abort.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DirtyParityManifest {
    pub schema_version: u32,
    pub status: String,
    pub publishable: bool,
    pub counts_toward_quota: bool,
    pub counts_toward_coverage: bool,
    pub run_code: String,
    pub console: String,
    pub family: String,
    pub timed_out: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub abort_reason: String,
    pub receipt: ParityReceipt,
    pub pc_info: PcInfo,
    pub created_at: i64,
}

impl DirtyParityManifest {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        run_code: impl Into<String>,
        console: impl Into<String>,
        family: impl Into<String>,
        timed_out: bool,
        exit_code: Option<i32>,
        abort_reason: impl Into<String>,
        receipt: ParityReceipt,
        pc_info: PcInfo,
        created_at: i64,
    ) -> Self {
        Self {
            schema_version: 1,
            status: "incomplete_dirty".to_string(),
            publishable: false,
            counts_toward_quota: true,
            counts_toward_coverage: false,
            run_code: run_code.into(),
            console: console.into(),
            family: family.into(),
            timed_out,
            exit_code,
            abort_reason: abort_reason.into(),
            receipt,
            pc_info,
            created_at,
        }
    }
}
