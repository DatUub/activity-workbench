// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use regex::Regex;
use serde_json::json;
use std::sync::OnceLock;

pub struct XelCensusParser;

impl GateCounterParser for XelCensusParser {
    fn parser_id(&self) -> &'static str {
        "xel-census-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        static PASSED_RE: OnceLock<Regex> = OnceLock::new();
        static ZERO_BARRIER_RE: OnceLock<Regex> = OnceLock::new();
        static BRANCHES_RE: OnceLock<Regex> = OnceLock::new();
        static IN_LOOP_RE: OnceLock<Regex> = OnceLock::new();
        static CAP_AGREED_RE: OnceLock<Regex> = OnceLock::new();
        static RB_WAIT_RE: OnceLock<Regex> = OnceLock::new();

        let passed_re = PASSED_RE.get_or_init(|| Regex::new(r"passed[=:\s]+(\d+)").expect("regex"));
        let zb_re =
            ZERO_BARRIER_RE.get_or_init(|| Regex::new(r"zero_barrier[=:\s]+(\d+)").expect("regex"));
        let br_re = BRANCHES_RE.get_or_init(|| Regex::new(r"branches[=:\s]+(\d+)").expect("regex"));
        let il_re =
            IN_LOOP_RE.get_or_init(|| Regex::new(r"in_loop_agreed[=:\s]+(\d+)").expect("regex"));
        let ca_re =
            CAP_AGREED_RE.get_or_init(|| Regex::new(r"cap_agreed[=:\s]+(\d+)").expect("regex"));
        let rb_re = RB_WAIT_RE.get_or_init(|| {
            Regex::new(r"(readback wait|hold|released wait|reacquire)[=:\s]+([0-9.]+)\s*ms")
                .expect("regex")
        });

        let mut ev = base_evidence(self.parser_id(), input);
        ev.g2_raw_counters.insert(
            "has_bvh_prebuild".into(),
            json!(input.log_text.to_ascii_lowercase().contains("bvh prebuild")),
        );
        ev.g4_mesh_loop_counters
            .insert("mesh_loop_cap".into(), json!(4096));
        for (key, re) in [
            ("passed", passed_re),
            ("zero_barrier", zb_re),
            ("branches", br_re),
            ("in_loop_agreed", il_re),
            ("cap_agreed", ca_re),
        ] {
            if let Some(c) = re.captures_iter(input.log_text).last() {
                ev.g4_mesh_loop_counters
                    .insert(key.into(), json!(c[1].parse::<u64>().unwrap_or(0)));
            }
        }
        for c in rb_re.captures_iter(input.log_text) {
            let key = c[1].replace(' ', "_") + "_ms";
            ev.readback_stats
                .insert(key, json!(c[2].parse::<f64>().unwrap_or(0.0)));
        }
        ev.g2_display_status = "hold".to_string();
        ev
    }
}
