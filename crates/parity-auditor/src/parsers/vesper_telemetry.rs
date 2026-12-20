// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use regex::Regex;
use serde_json::json;
use std::sync::OnceLock;

pub struct VesperTelemetryParser;

impl GateCounterParser for VesperTelemetryParser {
    fn parser_id(&self) -> &'static str {
        "vesper-telemetry-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        static HDR_RE: OnceLock<Regex> = OnceLock::new();
        static DROPPED_PSO_RE: OnceLock<Regex> = OnceLock::new();
        let hdr_re = HDR_RE.get_or_init(|| {
            Regex::new(
                r"CONSOLE:\s*([^\s|]+)\s*\|\s*OUTPUT:\s*([^\s|]+)\s*\|\s*HW_BVH:\s*([^\s|]+)",
            )
            .expect("regex")
        });
        let pso_re =
            DROPPED_PSO_RE.get_or_init(|| Regex::new(r"dropped_pso[=:\s]+(\d+)").expect("regex"));

        let mut ev = base_evidence(self.parser_id(), input);
        if let Some(c) = hdr_re.captures(input.log_text) {
            ev.g2_raw_counters.insert("console".into(), json!(&c[1]));
            ev.g2_raw_counters.insert("output".into(), json!(&c[2]));
            ev.g2_raw_counters
                .insert("hw_bvh".into(), json!(c[3].eq_ignore_ascii_case("true")));
        }
        for flag in ["VESPER_PORT_RT", "VESPER_HW_BVH", "VESPER_BVH_BUILDER"] {
            if input.log_text.contains(flag) {
                ev.g2_raw_counters.insert(flag.into(), json!(true));
            }
        }
        if let Some(c) = pso_re.captures_iter(input.log_text).last() {
            ev.g2_raw_counters
                .insert("dropped_pso".into(), json!(c[1].parse::<u64>().unwrap_or(0)));
        }
        ev.g4_mesh_loop_counters.insert(
            "VESPER_MESH_LAUNCH".into(),
            json!(input.log_text.contains("VESPER_MESH_LAUNCH")),
        );
        ev.readback_stats.insert(
            "VESPER_PARALLEL_READBACK".into(),
            json!(input.log_text.contains("VESPER_PARALLEL_READBACK")),
        );
        ev.g2_display_status = "hold".to_string();
        ev
    }
}
