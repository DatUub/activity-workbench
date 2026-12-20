// SPDX-License-Identifier: GPL-3.0-or-later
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
        "amd" | "radeon" | "amd radeon" | "ati" => "radeon".to_string(),
        "nvidia" | "geforce" | "nvidia geforce" => "geforce".to_string(),
        "intel" | "arc" | "intel arc" | "intel(r) arc" | "arc graphics" => "arc".to_string(),
        _ => {
            // Token fallback for decorated spellings such as
            // `intel(r) arc(tm)`, `amd radeon(tm) graphics`, or
            // `nvidia geforce rtx ...`: punctuation is a separator, so
            // a whole word naming the vendor maps to its canonical bucket.
            // Unknown values keep the previous behaviour (lowercased,
            // trimmed, otherwise unchanged).
            let tokens: Vec<&str> = s
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|t| !t.is_empty())
                .collect();
            if tokens.contains(&"geforce") || tokens.contains(&"nvidia") {
                "geforce".to_string()
            } else if tokens.contains(&"radeon")
                || tokens.contains(&"amd")
                || tokens.contains(&"ati")
            {
                "radeon".to_string()
            } else if tokens.contains(&"arc") || tokens.contains(&"intel") {
                "arc".to_string()
            } else {
                s
            }
        }
    }
}

/// Map PCI Vendor ID to canonical actiVIty GPU vendor.
/// `0x1414` (Microsoft Basic Render Driver) maps to `None`.
/// `0x106B` (Apple) intentionally maps to `None`: Apple is not a
/// registered vendor in the 3-vendor (`GPU_VENDORS`) model, so it stays
/// unmapped rather than gaining an `apple` entry.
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
    if ["radeon", "rx ", "rx-", "amd", "rdna", "vega", "instinct"]
        .iter()
        .any(|tok| s.contains(tok))
    {
        return "radeon".to_string();
    }
    let intel_re = INTEL_WORD_RE.get_or_init(|| Regex::new(r"\b(intel|arc)\b").expect("regex"));
    if intel_re.is_match(&s) {
        // `intel` covers Intel Arc as well as Intel Iris / UHD integrated
        // graphics, which share the `arc` bucket in the 3-vendor model.
        // A bare `UHD Graphics ...` / `Iris ...` string with no Intel/Arc
        // word deliberately does not match here (no false positives).
        return "arc".to_string();
    }
    let arc_re = ARC_MODEL_RE.get_or_init(|| Regex::new(r"\b[ab]\d{3}\b").expect("regex"));
    if arc_re.is_match(&s) {
        // Standalone Arc model codes such as `A770` / `B580`.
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
    // WSL is reported as `linux`: the Linux guest environment is what is
    // being tested, even though the host OS is Windows. This check runs
    // before the Windows check so `Windows Subsystem for Linux` and
    // `WSL2` (which contains no `linux` substring) both land on `linux`.
    if s.contains("wsl") || s.contains("windows subsystem") {
        return "linux".to_string();
    }
    if matches!(s.as_str(), "windows" | "win" | "win32" | "win64" | "win10" | "win11")
        || s.contains("windows")
        || s.contains("win32nt")
    {
        return "windows".to_string();
    }
    // Known Linux distributions that may not contain the word `linux`
    // (e.g. `Ubuntu 24.04`, `Pop!_OS 22.04`). `arch` is matched as a whole
    // word so unrelated words containing it (`search`, ...) do not hit.
    let is_distro = s.contains("ubuntu")
        || s.contains("debian")
        || s.contains("fedora")
        || s.contains("pop!_os")
        || s.contains("pop_os")
        || s.contains("manjaro")
        || s.contains("opensuse")
        || s.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == "arch");
    if s.contains("linux") || s.contains("proton") || s.contains("steamos") || is_distro {
        return "linux".to_string();
    }
    // The `os\s*x` alternative covers the spaced `OS X 10.15` spelling,
    // which the bare `osx` alternative misses. The trailing `\b` is the
    // regex-crate equivalent of a `(?!\w)` guard (the crate has no
    // look-around): it keeps `os x` from matching inside a longer word.
    let mac_re = MAC_RE.get_or_init(|| {
        Regex::new(r"\b(?:macos|mac\s*os|mac|darwin|osx|os\s*x)\b").expect("regex")
    });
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::BTreeMap;

    fn spec_map(pairs: &[(&str, &str)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), Value::String(v.to_string())))
            .collect()
    }

    fn specs(gpu: &str, cpu: &str, ram: &str) -> BTreeMap<String, Value> {
        spec_map(&[("gpu", gpu), ("cpu", cpu), ("ram", ram)])
    }

    #[test]
    fn vendor_from_pci_id_three_vendors_and_unmapped() {
        assert_eq!(vendor_from_pci_id(0x1002), Some("radeon"));
        assert_eq!(vendor_from_pci_id(0x10DE), Some("geforce"));
        assert_eq!(vendor_from_pci_id(0x8086), Some("arc"));
        // Microsoft Basic Render Driver is not a real vendor.
        assert_eq!(vendor_from_pci_id(0x1414), None);
        // Apple (0x106B) is intentionally unmapped: not in the 3-vendor model.
        assert_eq!(vendor_from_pci_id(0x106B), None);
        assert_eq!(vendor_from_pci_id(0x0000), None);
    }

    #[test]
    fn normalize_gpu_exact_aliases_preserved() {
        for (raw, want) in [
            ("amd", "radeon"),
            ("radeon", "radeon"),
            ("nvidia", "geforce"),
            ("geforce", "geforce"),
            ("intel", "arc"),
            ("arc", "arc"),
        ] {
            assert_eq!(normalize_gpu(raw), want, "raw={raw:?}");
        }
    }

    #[test]
    fn normalize_gpu_decorated_spellings_and_whitespace() {
        for (raw, want) in [
            ("intel arc", "arc"),
            ("intel(r) arc", "arc"),
            ("arc graphics", "arc"),
            ("Intel Arc Graphics", "arc"),
            ("nvidia geforce", "geforce"),
            ("NVIDIA GeForce", "geforce"),
            ("amd radeon", "radeon"),
            ("ati", "radeon"),
            ("ATI Radeon", "radeon"),
            ("  NVIDIA  ", "geforce"),
            ("\tArc\n", "arc"),
        ] {
            assert_eq!(normalize_gpu(raw), want, "raw={raw:?}");
        }
    }

    #[test]
    fn normalize_gpu_unknown_returned_lowercased_trimmed() {
        assert_eq!(normalize_gpu("  Matrox  "), "matrox");
        assert_eq!(normalize_gpu("Some Unknown GPU"), "some unknown gpu");
        assert_eq!(normalize_gpu(""), "");
        assert_eq!(normalize_gpu("   "), "");
    }

    #[test]
    fn infer_gpu_vendor_nvidia_strings() {
        for model in [
            "NVIDIA GeForce RTX 4080",
            "NVIDIA RTX A5000",
            "GeForce RTX 4090 Laptop GPU",
            "NVIDIA Quadro P2000",
            "NVIDIA Titan V",
            "nvidia",
            "geforce",
        ] {
            assert_eq!(infer_gpu_vendor(model), "geforce", "model={model:?}");
        }
    }

    #[test]
    fn infer_gpu_vendor_amd_strings() {
        for model in [
            "AMD Radeon RX 7900 XTX",
            "AMD Radeon(TM) Graphics",
            "Radeon Pro W6800",
            "AMD Instinct MI300",
            "RDNA 4",
            "amd",
            "radeon",
        ] {
            assert_eq!(infer_gpu_vendor(model), "radeon", "model={model:?}");
        }
    }

    #[test]
    fn infer_gpu_vendor_intel_strings() {
        for model in [
            "Intel(R) Arc(TM) A770 Graphics",
            "Intel Arc B580",
            "Arc(TM) A380",
            "Intel(R) Arc(TM) Graphics",
            // Intel Iris integrated graphics shares the `arc` bucket in
            // the 3-vendor model (the `intel` word is present here).
            "Intel(R) Iris(R) Xe Graphics",
            "Intel UHD Graphics 770",
            "intel",
            "arc",
        ] {
            assert_eq!(infer_gpu_vendor(model), "arc", "model={model:?}");
        }
    }

    #[test]
    fn infer_gpu_vendor_no_false_positives() {
        assert_eq!(infer_gpu_vendor("Microsoft Basic Render Driver"), "");
        assert_eq!(infer_gpu_vendor(""), "");
        // Bare UHD/iris-style strings without an Intel/Arc word stay empty.
        assert_eq!(infer_gpu_vendor("UHD Graphics 770"), "");
        assert_eq!(infer_gpu_vendor("Unknown Integrated Graphics"), "");
    }

    #[test]
    fn normalize_os_windows_strings() {
        for raw in [
            "Microsoft Windows 11 Pro",
            "Windows 10",
            "windows",
            "win11",
            "Win32NT",
        ] {
            assert_eq!(normalize_os(raw), "windows", "raw={raw:?}");
        }
    }

    #[test]
    fn normalize_os_linux_strings() {
        for raw in [
            "Ubuntu 24.04",
            "Debian GNU/Linux 12",
            "Fedora Linux 41",
            "Arch Linux",
            "SteamOS 3.6",
            "Proton 9.0",
            "Pop!_OS 22.04",
            "Linux",
        ] {
            assert_eq!(normalize_os(raw), "linux", "raw={raw:?}");
        }
    }

    #[test]
    fn normalize_os_wsl_is_linux_guest() {
        // Documented decision: WSL reports the Linux guest environment,
        // even though the host is Windows.
        assert_eq!(normalize_os("WSL2"), "linux");
        assert_eq!(normalize_os("WSL2 Linux"), "linux");
        assert_eq!(normalize_os("Windows Subsystem for Linux"), "linux");
    }

    #[test]
    fn normalize_os_macos_strings() {
        for raw in [
            "macOS 15.2",
            "Mac OS X 14.5",
            "OS X 10.15",
            "Darwin 24.1.0",
            "macOS Sequoia",
            "OSX 10.15",
            "macos",
        ] {
            assert_eq!(normalize_os(raw), "macos", "raw={raw:?}");
        }
    }

    #[test]
    fn normalize_os_unknown_and_empty_fallback() {
        assert_eq!(normalize_os("FreeBSD 14"), "freebsd 14");
        assert_eq!(normalize_os(""), "");
        assert_eq!(normalize_os("   "), "");
    }

    #[test]
    fn classify_os_change_windows_to_linux_hard_block() {
        let stored = specs("NVIDIA GeForce RTX 4070", "Ryzen 7 7800X3D", "32 GB");
        let mut uploaded = stored.clone();
        uploaded.insert("os".to_string(), Value::String("Ubuntu 24.04".to_string()));
        let verdict = classify_hw_mismatch("windows", "geforce", &stored, &uploaded);
        assert_eq!(
            verdict,
            HardwareMismatchVerdict::HardBlock {
                field: "os".to_string(),
                expected: "windows".to_string(),
                actual: "linux".to_string(),
            }
        );
    }

    #[test]
    fn classify_linux_to_macos_hard_block() {
        let stored = specs("AMD Radeon RX 7900 XTX", "Ryzen 9 7950X", "64 GB");
        let mut uploaded = stored.clone();
        uploaded.insert("os".to_string(), Value::String("macOS 15.2".to_string()));
        let verdict = classify_hw_mismatch("linux", "radeon", &stored, &uploaded);
        assert_eq!(
            verdict,
            HardwareMismatchVerdict::HardBlock {
                field: "os".to_string(),
                expected: "linux".to_string(),
                actual: "macos".to_string(),
            }
        );
    }

    #[test]
    fn classify_macos_profile_unchanged_match() {
        let stored = specs("AMD Radeon RX 6800", "Apple M2", "16 GB");
        let mut uploaded = stored.clone();
        // Different macOS spelling, same normalized OS bucket.
        uploaded.insert("os".to_string(), Value::String("OS X 10.15".to_string()));
        let verdict = classify_hw_mismatch("macos", "radeon", &stored, &uploaded);
        assert_eq!(verdict, HardwareMismatchVerdict::Match);
    }

    #[test]
    fn classify_vendor_change_geforce_to_radeon_hard_block() {
        let stored = specs("NVIDIA GeForce RTX 4070", "Ryzen 7 7800X3D", "32 GB");
        let uploaded = specs("AMD Radeon RX 7900 XTX", "Ryzen 7 7800X3D", "32 GB");
        let verdict = classify_hw_mismatch("windows", "geforce", &stored, &uploaded);
        assert_eq!(
            verdict,
            HardwareMismatchVerdict::HardBlock {
                field: "gpu".to_string(),
                expected: "geforce".to_string(),
                actual: "radeon".to_string(),
            }
        );
    }

    #[test]
    fn classify_vendor_change_radeon_to_arc_hard_block() {
        let stored = specs("AMD Radeon RX 7900 XTX", "Ryzen 9 7950X", "64 GB");
        let uploaded = specs("Intel Arc B580", "Ryzen 9 7950X", "64 GB");
        let verdict = classify_hw_mismatch("linux", "radeon", &stored, &uploaded);
        assert_eq!(
            verdict,
            HardwareMismatchVerdict::HardBlock {
                field: "gpu".to_string(),
                expected: "radeon".to_string(),
                actual: "arc".to_string(),
            }
        );
    }

    #[test]
    fn classify_identical_everything_match() {
        let stored = specs("NVIDIA GeForce RTX 4070", "Ryzen 7 7800X3D", "32 GB");
        let mut uploaded = stored.clone();
        uploaded.insert("os".to_string(), Value::String("Windows 11".to_string()));
        let verdict = classify_hw_mismatch("windows", "nvidia", &stored, &uploaded);
        assert_eq!(verdict, HardwareMismatchVerdict::Match);
    }

    #[test]
    fn classify_nvidia_model_upgrade_same_vendor_alert() {
        let stored = specs("NVIDIA GeForce RTX 4070", "Ryzen 7 7800X3D", "32 GB");
        let uploaded = specs("NVIDIA GeForce RTX 4080", "Ryzen 7 7800X3D", "32 GB");
        let verdict = classify_hw_mismatch("windows", "geforce", &stored, &uploaded);
        match verdict {
            HardwareMismatchVerdict::UpgradeAlert { diffs } => {
                assert_eq!(
                    diffs.get("gpu"),
                    Some(&(
                        "NVIDIA GeForce RTX 4070".to_string(),
                        "NVIDIA GeForce RTX 4080".to_string()
                    ))
                );
            }
            other => panic!("expected UpgradeAlert, got {other:?}"),
        }
    }

    #[test]
    fn classify_same_vendor_radeon_model_change_alert() {
        let stored = specs("AMD Radeon RX 7900 XT", "Ryzen 9 7950X", "64 GB");
        let uploaded = specs("AMD Radeon RX 7900 XTX", "Ryzen 9 7950X", "64 GB");
        let verdict = classify_hw_mismatch("linux", "radeon", &stored, &uploaded);
        match verdict {
            HardwareMismatchVerdict::UpgradeAlert { diffs } => {
                assert!(diffs.contains_key("gpu"), "diffs={diffs:?}");
            }
            other => panic!("expected UpgradeAlert, got {other:?}"),
        }
    }

    #[test]
    fn classify_cpu_or_ram_change_same_vendor_alert() {
        let stored = specs("NVIDIA GeForce RTX 4070", "Ryzen 7 7800X3D", "32 GB");
        let uploaded = specs("NVIDIA GeForce RTX 4070", "Ryzen 7 7800X3D", "64 GB");
        let verdict = classify_hw_mismatch("windows", "geforce", &stored, &uploaded);
        match verdict {
            HardwareMismatchVerdict::UpgradeAlert { diffs } => {
                assert!(diffs.contains_key("ram"), "diffs={diffs:?}");
            }
            other => panic!("expected UpgradeAlert, got {other:?}"),
        }
    }
}
