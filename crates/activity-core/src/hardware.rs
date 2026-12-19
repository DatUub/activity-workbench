//! Hardware normalization, PCI vendor mapping, and split B5 mismatch logic.
//!
//! Mirrors `activity-bot/coverage.py` so desktop Workbench and Rust Tester Bot
//! share identical normalization and mismatch classification rules.

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const GPU_VENDORS: &[&str] = &["radeon", "geforce", "arc"];
pub const PRIMARY_OS_TYPES: &[&str] = &["windows", "linux"];
pub const ALL_OS_TYPES: &[&str] = &["windows", "linux", "macos"];
pub const CONSOLES: &[&str] = &["S", "X"];
pub const TIERS: &[&str] = &["low", "mid", "high"];

pub fn normalize_gpu(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "amd" | "radeon" => "radeon".to_string(),
        "nvidia" | "geforce" => "geforce".to_string(),
        "intel" | "arc" => "arc".to_string(),
        _ => s,
    }
}

/// Map PCI Vendor ID to canonical actiVIty GPU vendor.
/// `0x1414` (Microsoft Basic Render Driver) maps to `None`.
pub fn vendor_from_pci_id(vendor_id: u32) -> Option<&'static str> {
    match vendor_id {
        0x1002 => Some("radeon"),
        0x10DE => Some("geforce"),
        0x8086 => Some("arc"),
        _ => None,
    }
}

pub fn infer_gpu_vendor(model: &str) -> String {
    static INTEL_WORD_RE: OnceLock<Regex> = OnceLock::new();
    static ARC_MODEL_RE: OnceLock<Regex> = OnceLock::new();
    let s = model.trim().to_ascii_lowercase();
    if s.is_empty() {
        return String::new();
    }
    let norm = normalize_gpu(&s);
    if GPU_VENDORS.contains(&norm.as_str()) {
        return norm;
    }
    if ["rtx", "gtx", "geforce", "nvidia", "quadro", "titan"]
        .iter()
        .any(|tok| s.contains(tok))
    {
        return "geforce".to_string();
    }
    if ["radeon", "rx ", "rx-", "amd", "rdna", "vega"]
        .iter()
        .any(|tok| s.contains(tok))
    {
        return "radeon".to_string();
    }
    let intel_re = INTEL_WORD_RE.get_or_init(|| Regex::new(r"\b(intel|arc)\b").expect("regex"));
    let arc_re = ARC_MODEL_RE.get_or_init(|| Regex::new(r"\b[ab]\d{3}\b").expect("regex"));
    if intel_re.is_match(&s) || arc_re.is_match(&s) {
        return "arc".to_string();
    }
    String::new()
}

pub fn normalize_os(raw: &str) -> String {
    static MAC_RE: OnceLock<Regex> = OnceLock::new();
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return String::new();
    }
    if matches!(s.as_str(), "windows" | "win" | "win32" | "win64" | "win10" | "win11")
        || s.contains("windows")
    {
        return "windows".to_string();
    }
    if s.contains("linux") || s.contains("proton") || s.contains("steamos") {
        return "linux".to_string();
    }
    let mac_re = MAC_RE
        .get_or_init(|| Regex::new(r"\b(?:macos|mac\s*os|mac|darwin|osx)\b").expect("regex"));
    if mac_re.is_match(&s) {
        return "macos".to_string();
    }
    s
}

pub fn normalize_tier(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    if TIERS.contains(&s.as_str()) {
        s
    } else {
        "unknown".to_string()
    }
}

pub fn expand_console_list(console: &str) -> Vec<&'static str> {
    match console.trim().to_ascii_uppercase().as_str() {
        "BOTH" => vec!["S", "X"],
        "S" => vec!["S"],
        "X" => vec!["X"],
        _ => Vec::new(),
    }
}

fn norm_spec(val: &str) -> String {
    val.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn value_as_non_empty_string(v: Option<&Value>) -> Option<String> {
    let v = v?;
    match v {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Detect material GPU, CPU, or RAM mismatch vs locked tester profile specs.
pub fn detect_hardware_mismatch(
    stored_specs: &BTreeMap<String, Value>,
    uploaded_pc_info: &BTreeMap<String, Value>,
) -> Option<BTreeMap<String, (String, String)>> {
    if stored_specs.is_empty() || uploaded_pc_info.is_empty() {
        return None;
    }
    let mut diffs = BTreeMap::new();
    for key in ["gpu", "cpu", "ram"] {
        let old = value_as_non_empty_string(stored_specs.get(key));
        let new = value_as_non_empty_string(uploaded_pc_info.get(key)).or_else(|| {
            if key == "ram" {
                value_as_non_empty_string(uploaded_pc_info.get("ram_mb"))
            } else {
                None
            }
        });
        if let (Some(o), Some(n)) = (old, new) {
            if norm_spec(&o) != norm_spec(&n) {
                diffs.insert(key.to_string(), (o, n));
            }
        }
    }
    if diffs.is_empty() {
        None
    } else {
        Some(diffs)
    }
}

/// Split B5 mismatch verdict enforced on `POST /api/v1/drafts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum HardwareMismatchVerdict {
    Match,
    /// Hard 422 block: OS or GPU vendor changed vs locked profile.
    HardBlock {
        field: String,
        expected: String,
        actual: String,
    },
    /// Same-vendor GPU model / CPU / RAM change: alert `#staff-audit`, continue processing.
    UpgradeAlert {
        diffs: BTreeMap<String, (String, String)>,
    },
}

pub fn classify_hw_mismatch(
    locked_os: &str,
    locked_gpu_vendor: &str,
    stored_specs: &BTreeMap<String, Value>,
    uploaded_pc_info: &BTreeMap<String, Value>,
) -> HardwareMismatchVerdict {
    let expected_os = normalize_os(locked_os);
    if !expected_os.is_empty() {
        if let Some(raw_os) = value_as_non_empty_string(uploaded_pc_info.get("os")) {
            let actual_os = normalize_os(&raw_os);
            if !actual_os.is_empty() && actual_os != expected_os {
                return HardwareMismatchVerdict::HardBlock {
                    field: "os".to_string(),
                    expected: expected_os,
                    actual: actual_os,
                };
            }
        }
    }

    let expected_vendor = normalize_gpu(locked_gpu_vendor);
    if GPU_VENDORS.contains(&expected_vendor.as_str()) {
        if let Some(raw_gpu) = value_as_non_empty_string(uploaded_pc_info.get("gpu")) {
            let actual_vendor = infer_gpu_vendor(&raw_gpu);
            if !actual_vendor.is_empty() && actual_vendor != expected_vendor {
                return HardwareMismatchVerdict::HardBlock {
                    field: "gpu".to_string(),
                    expected: expected_vendor,
                    actual: actual_vendor,
                };
            }
        }
    }

    match detect_hardware_mismatch(stored_specs, uploaded_pc_info) {
        Some(diffs) => HardwareMismatchVerdict::UpgradeAlert { diffs },
        None => HardwareMismatchVerdict::Match,
    }
}
