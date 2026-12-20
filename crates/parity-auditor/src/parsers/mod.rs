// SPDX-License-Identifier: GPL-3.0-or-later
//! All 7 named per-family `GateCounterParser` implementations.
//!
//! Hard invariant: EVERY parser keeps `g2_display_status = "hold"` until a
//! human Lead explicitly approves/fails G2, and records `world_active` inside
//! `g2_raw_counters` so menu-wait all-zero RT captures never pass vacuously.

pub mod larp_host;
pub mod larp_neo;
pub mod mandy_leonida;
pub mod mothercore_rt;
pub mod vesper_telemetry;
pub mod victory_present;
pub mod xel_census;

use activity_core::port_manifest::PortSettings;
use activity_core::telemetry::GateEvidence;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub struct ParserInput<'a> {
    pub log_text: &'a str,
    pub world_active: bool,
    pub port_settings: Option<&'a PortSettings>,
    pub env_used: &'a [(String, String)],
    pub present_modes: &'a [String],
}

pub trait GateCounterParser: Send + Sync {
    fn parser_id(&self) -> &'static str;
    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence;
}

pub(crate) fn base_evidence(parser_id: &str, input: &ParserInput<'_>) -> GateEvidence {
    let mut ev = GateEvidence {
        parser_id: parser_id.to_string(),
        g1_status: "unchecked".to_string(),
        g2_display_status: "hold".to_string(),
        g2_raw_counters: BTreeMap::new(),
        g3_fg_state: derive_fg_state(input),
        g4_mesh_loop_counters: BTreeMap::new(),
        readback_stats: BTreeMap::new(),
        port_cfg_fingerprint: input.port_settings.and_then(|p| p.fingerprint.clone()),
    };
    ev.g2_raw_counters
        .insert("world_active".to_string(), json!(input.world_active));
    ev.g2_raw_counters.insert(
        "port_settings_source".to_string(),
        json!(input
            .port_settings
            .map(|p| p.source.as_str())
            .unwrap_or("unknown")),
    );
    ev
}

pub(crate) fn env_val<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

pub(crate) fn derive_fg_state(input: &ParserInput<'_>) -> String {
    let mut sources = Vec::new();
    for key in [
        "LARP_FG_BACKEND",
        "VICTORY_FSR_FRAMEGEN",
        "LARP_XESS_FG",
        "FG_MODE",
    ] {
        if let Some(v) = env_val(input.env_used, key) {
            sources.push(format!("{key}={v}"));
        }
    }
    if let Some(ps) = input.port_settings {
        for (k, v) in &ps.settings {
            let low = k.to_ascii_lowercase();
            if low.contains("framegen") || low.contains("frame_generation") || low.ends_with("_fg") {
                sources.push(format!("{k}={v}"));
            }
        }
    }
    if !sources.is_empty() {
        return sources.join(", ");
    }
    if !input.present_modes.is_empty() {
        return format!("present_modes: {}", input.present_modes.join("|"));
    }
    "unknown (no port.json or FG env)".to_string()
}

/// Shared LARP-lineage FPS line parser supporting BOTH `"on the GPU"` and
/// JAXE's `"waiting for the GPU"` wording.
pub(crate) fn parse_larp_fps_lines(log_text: &str) -> BTreeMap<String, Value> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?m)([0-9.]+)\s+fps,\s+([0-9.]+)\s+ms/frame\s+",
            r"\(([0-9.]+)\s+ms preparing:\s+copies\s+([0-9.]+)\s+ms\s+([0-9.]+)\s+MB;\s+",
            r"([0-9.]+)\s+ms\s+(on the GPU|waiting for the GPU);\s+",
            r"([0-9.]+)\s+ms copying back\s+([0-9.]+)\s+MB\),\s+",
            r"([0-9.]+)\s+draws/frame;\s+dropped per frame:\s+([0-9.]+)\s+without a host pipeline\s+",
            r"\((\d+)\s+being made\),\s+([0-9.]+)\s+indirect executions"
        ))
        .expect("regex")
    });

    let mut count = 0u64;
    let mut last_fps = 0.0f64;
    let mut last_making = 0u64;
    let mut first_making: Option<u64> = None;
    let mut last_copy_back_ms = 0.0f64;
    let mut last_copy_back_mb = 0.0f64;
    let mut gpu_wording = "";

    for cap in re.captures_iter(log_text) {
        count += 1;
        last_fps = cap[1].parse().unwrap_or(0.0);
        gpu_wording = cap.get(7).map_or("", |m| m.as_str());
        last_copy_back_ms = cap[8].parse().unwrap_or(0.0);
        last_copy_back_mb = cap[9].parse().unwrap_or(0.0);
        let making: u64 = cap[12].parse().unwrap_or(0);
        if first_making.is_none() {
            first_making = Some(making);
        }
        last_making = making;
    }

    let mut out = BTreeMap::new();
    out.insert("fps_line_count".to_string(), json!(count));
    if count > 0 {
        out.insert("last_fps".to_string(), json!(last_fps));
        out.insert("gpu_field_wording".to_string(), json!(gpu_wording));
        out.insert("queue_making_first".to_string(), json!(first_making.unwrap_or(0)));
        out.insert("queue_making_last".to_string(), json!(last_making));
        out.insert("readback_ms_last".to_string(), json!(last_copy_back_ms));
        out.insert("readback_mb_last".to_string(), json!(last_copy_back_mb));
    }
    out
}

pub fn parser_for_family(family_slug: &str) -> Box<dyn GateCounterParser> {
    match family_slug.trim().to_ascii_lowercase().as_str() {
        "mothercore" => Box::new(mothercore_rt::MothercoreRtParser),
        "victory" | "victory-bogdy" | "revive" | "revictory" | "longroad" => {
            Box::new(victory_present::VictoryPresentParser)
        }
        "mandy" | "leonida" => Box::new(mandy_leonida::MandyLeonidaParser),
        "larp_neo" | "larpcity-neo" | "larp-neo" => Box::new(larp_neo::LarpNeoParser),
        "xel" | "xcl" => Box::new(xel_census::XelCensusParser),
        "vesper" => Box::new(vesper_telemetry::VesperTelemetryParser),
        _ => Box::new(larp_host::LarpHostParser),
    }
}
