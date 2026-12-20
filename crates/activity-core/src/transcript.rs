// SPDX-License-Identifier: GPL-3.0-or-later
//! Deterministic (zero-AI) parser for Bot 1 accepted Tester application transcripts.
//!
//! Handles both full `requests_desk.py::transcript()` `.txt` files and plain
//! pasted `Field: Value` blocks. Output ALWAYS sets `requires_human_confirm = true`.

use crate::hardware::{infer_gpu_vendor, normalize_gpu, normalize_os, normalize_tier};
use crate::scoring::rig_tier;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedTesterTranscript {
    pub case_id: Option<String>,
    pub discord_id: Option<String>,
    pub discord_handle: Option<String>,
    pub age: Option<u16>,
    pub gpu_vendor: Option<String>,
    pub os_name: Option<String>,
    pub raw_specs: Option<String>,
    pub parsed_gpu_model: Option<String>,
    pub parsed_cpu_model: Option<String>,
    pub parsed_ram: Option<String>,
    pub inferred_tier: String,
    pub twofa_confirmed: bool,
    pub tests_per_week: Option<String>,
    pub own_builds: Option<String>,
    pub accepted_in_log: bool,
    pub warnings: Vec<String>,
    /// Always `true` — a human Lead must click to lock the imported profile.
    pub requires_human_confirm: bool,
}

impl Default for ParsedTesterTranscript {
    fn default() -> Self {
        Self {
            case_id: None,
            discord_id: None,
            discord_handle: None,
            age: None,
            gpu_vendor: None,
            os_name: None,
            raw_specs: None,
            parsed_gpu_model: None,
            parsed_cpu_model: None,
            parsed_ram: None,
            inferred_tier: "unknown".to_string(),
            twofa_confirmed: false,
            tests_per_week: None,
            own_builds: None,
            accepted_in_log: false,
            warnings: Vec::new(),
            requires_human_confirm: true,
        }
    }
}

fn norm_field_key(raw: &str) -> String {
    let base = raw.trim().strip_suffix("(cont.)").unwrap_or(raw).trim();
    base.to_ascii_lowercase()
}

fn split_specs(raw: &str) -> (Option<String>, Option<String>, Option<String>) {
    static RAM_RE: OnceLock<Regex> = OnceLock::new();
    let ram_re = RAM_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(\d{1,3}\s*(?:gb|gib)(?:\s*ddr\d)?(?:\s*ram)?)\b").expect("regex")
    });

    let normalized = raw.replace('\n', ", ");
    let parts: Vec<&str> = normalized
        .split([',', ';', '|'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();

    let mut gpu = None;
    let mut cpu = None;
    let mut ram = None;

    for part in &parts {
        let low = part.to_ascii_lowercase();
        let cleaned = part
            .split_once(':')
            .map(|(k, v)| {
                let kl = k.trim().to_ascii_lowercase();
                if matches!(kl.as_str(), "gpu" | "cpu" | "ram" | "memory") {
                    v.trim()
                } else {
                    *part
                }
            })
            .unwrap_or(*part);
        let cl = cleaned.to_ascii_lowercase();

        if gpu.is_none()
            && (low.starts_with("gpu:")
                || !infer_gpu_vendor(cleaned).is_empty()
                || cl.contains("rtx")
                || cl.contains("gtx")
                || cl.contains("radeon")
                || cl.contains("rx ")
                || cl.contains("arc "))
        {
            gpu = Some(cleaned.to_string());
            continue;
        }
        if cpu.is_none()
            && (low.starts_with("cpu:")
                || cl.contains("ryzen")
                || cl.contains("threadripper")
                || cl.contains("core i")
                || cl.contains("core ultra")
                || cl.contains("i3-")
                || cl.contains("i5-")
                || cl.contains("i7-")
                || cl.contains("i9-")
                || cl.contains("xeon")
                || cl.contains("epyc")
                || cl.contains("5800x3d")
                || cl.contains("7800x3d")
                || cl.contains("9800x3d")
                || cl.contains("apple m"))
        {
            cpu = Some(cleaned.to_string());
            continue;
        }
        if ram.is_none()
            && (low.starts_with("ram:") || low.starts_with("memory:") || cl.contains("ddr"))
        {
            ram = Some(cleaned.to_string());
            continue;
        }
        if ram.is_none() {
            if let Some(cap) = ram_re.captures(cleaned) {
                ram = Some(cap[1].trim().to_string());
            }
        }
    }

    (gpu, cpu, ram)
}

fn parse_age(raw: &str) -> Option<u16> {
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    let re = NUM_RE.get_or_init(|| Regex::new(r"\b(\d{1,3})\b").expect("regex"));
    re.captures(raw)
        .and_then(|c| c[1].parse::<u16>().ok())
        .filter(|&a| a > 0 && a <= 120)
}

fn parse_label_gpu_vendor(raw: &str) -> Option<String> {
    let low = raw.trim().to_ascii_lowercase();
    if low.contains("radeon") || low.contains("amd") {
        return Some("radeon".to_string());
    }
    if low.contains("geforce") || low.contains("nvidia") {
        return Some("geforce".to_string());
    }
    if low.contains("arc") || low.contains("intel") {
        return Some("arc".to_string());
    }
    let norm = normalize_gpu(&low);
    if matches!(norm.as_str(), "radeon" | "geforce" | "arc") {
        Some(norm)
    } else {
        None
    }
}

/// Deterministically parse a Bot 1 Tester application transcript.
pub fn parse_tester_transcript(text: &str) -> ParsedTesterTranscript {
    static HEADER_RE: OnceLock<Regex> = OnceLock::new();
    static MSG_LINE_RE: OnceLock<Regex> = OnceLock::new();
    let header_re = HEADER_RE.get_or_init(|| {
        Regex::new(r"(?i)case\s+(\d+)\s*·\s*opened by\s+([^\s(]+)\s+\((\d+)\)")
            .expect("regex")
    });
    let msg_line_re =
        MSG_LINE_RE.get_or_init(|| Regex::new(r"^\[\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}\]\s+").expect("regex"));

    let mut out = ParsedTesterTranscript::default();
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut current_key: Option<String> = None;
    let mut in_case_log = false;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.eq_ignore_ascii_case("Case log:") {
            in_case_log = true;
            current_key = None;
            continue;
        }
        if in_case_log {
            if trimmed.to_ascii_lowercase().contains(" accepted by ") {
                out.accepted_in_log = true;
            }
            continue;
        }
        if out.case_id.is_none() {
            if let Some(cap) = header_re.captures(trimmed) {
                out.case_id = Some(cap[1].to_string());
                out.discord_handle = Some(cap[2].to_string());
                out.discord_id = Some(cap[3].to_string());
                current_key = None;
                continue;
            }
        }
        if trimmed.is_empty() || msg_line_re.is_match(trimmed) || trimmed.starts_with("attachment:") {
            current_key = None;
            continue;
        }

        // Indented embed field (`    Field: Value`) or plain `Field: Value` line.
        let is_indented = raw_line.starts_with("    ");
        if let Some((k, v)) = trimmed.split_once(':') {
            let key_clean = norm_field_key(k);
            let is_known_field = matches!(
                key_clean.as_str(),
                "gpu"
                    | "os"
                    | "operating system"
                    | "2fa"
                    | "discord handle"
                    | "age"
                    | "age (13+ required)"
                    | "hardware specifications"
                    | "specs"
                    | "time as a member of activity"
                    | "do you currently work/own any builds?"
                    | "why would you like to be a tester?"
                    | "average tests you can run per week?"
                    | "tests per week"
                    | "accept results upload to activity site?"
                    | "will install & use our benchmarking tool?"
                    | "accept removal if no data dumps submitted?"
                    | "previous applications of this type"
            ) || k.trim().ends_with("(cont.)");
            if is_indented || is_known_field {
                let val = v.trim();
                if val != "*(not answered)*" {
                    let entry = fields.entry(key_clean.clone()).or_default();
                    if !entry.is_empty() && !val.is_empty() {
                        entry.push('\n');
                    }
                    entry.push_str(val);
                }
                current_key = Some(key_clean);
                continue;
            }
        }

        // Multi-line continuation of the active field (e.g., wrapped specs).
        if let Some(ref k) = current_key {
            let entry = fields.entry(k.clone()).or_default();
            if !entry.is_empty() {
                entry.push('\n');
            }
            entry.push_str(trimmed);
        }
    }

    if out.discord_handle.is_none() {
        out.discord_handle = fields
            .get("discord handle")
            .cloned()
            .filter(|s| !s.is_empty());
    }
    if let Some(age_raw) = fields
        .get("age (13+ required)")
        .or_else(|| fields.get("age"))
    {
        out.age = parse_age(age_raw);
        if let Some(a) = out.age {
            if a < 13 {
                out.warnings
                    .push(format!("Applicant age {a} is below the 13+ minimum."));
            }
        }
    }

    if let Some(gpu_raw) = fields.get("gpu") {
        out.gpu_vendor = parse_label_gpu_vendor(gpu_raw);
    }
    if let Some(os_raw) = fields
        .get("operating system")
        .or_else(|| fields.get("os"))
    {
        let os = normalize_os(os_raw);
        if !os.is_empty() {
            out.os_name = Some(os);
        }
    }
    if let Some(twofa) = fields.get("2fa") {
        let low = twofa.to_ascii_lowercase();
        out.twofa_confirmed = low.contains("confirmed on") || low.starts_with("yes");
    }
    out.tests_per_week = fields
        .get("average tests you can run per week?")
        .or_else(|| fields.get("tests per week"))
        .cloned()
        .filter(|s| !s.is_empty());
    out.own_builds = fields
        .get("do you currently work/own any builds?")
        .cloned()
        .filter(|s| !s.is_empty());

    if let Some(specs_raw) = fields
        .get("hardware specifications")
        .or_else(|| fields.get("specs"))
    {
        if !specs_raw.trim().is_empty() {
            out.raw_specs = Some(specs_raw.clone());
            let (gpu, cpu, ram) = split_specs(specs_raw);
            out.parsed_gpu_model = gpu;
            out.parsed_cpu_model = cpu;
            out.parsed_ram = ram;
        }
    }

    if let Some(ref gpu_model) = out.parsed_gpu_model {
        let spec_vendor = infer_gpu_vendor(gpu_model);
        if !spec_vendor.is_empty() {
            if let Some(ref selected_vendor) = out.gpu_vendor {
                if selected_vendor != &spec_vendor {
                    out.warnings.push(format!(
                        "Selected GPU vendor '{selected_vendor}' conflicts with specs model '{gpu_model}' (inferred '{spec_vendor}')."
                    ));
                }
            } else {
                out.gpu_vendor = Some(spec_vendor);
            }
        }
        out.inferred_tier = normalize_tier(rig_tier(gpu_model));
    }

    if !out.accepted_in_log {
        out.warnings
            .push("Transcript case log does not contain an explicit acceptance line.".to_string());
    }
    out.requires_human_confirm = true;
    out
}
