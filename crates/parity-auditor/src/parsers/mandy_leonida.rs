// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, parse_larp_fps_lines, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use regex::Regex;
use serde_json::json;
use std::sync::OnceLock;

pub struct MandyLeonidaParser;

impl GateCounterParser for MandyLeonidaParser {
    fn parser_id(&self) -> &'static str {
        "mandy-leonida-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        static SHADERS_RE: OnceLock<Regex> = OnceLock::new();
        static QUEUED_RE: OnceLock<Regex> = OnceLock::new();
        let shaders_re =
            SHADERS_RE.get_or_init(|| Regex::new(r"(\d+)\s+shaders translated").expect("regex"));
        let queued_re =
            QUEUED_RE.get_or_init(|| Regex::new(r"(\d+)\s+pipelines queued").expect("regex"));

        let mut ev = base_evidence(self.parser_id(), input);
        for (k, v) in parse_larp_fps_lines(input.log_text) {
            ev.readback_stats.insert(k, v);
        }
        ev.g2_raw_counters.insert(
            "LEONIDA_OPT_RT_COUNTERS_CARD".into(),
            json!(input.log_text.contains("LEONIDA_OPT_RT_COUNTERS_CARD")),
        );
        ev.g4_mesh_loop_counters.insert(
            "LEONIDA_LOOP_REPORT".into(),
            json!(input.log_text.contains("LEONIDA_LOOP_REPORT")
                || input.log_text.contains("loopreport")),
        );
        if let Some(c) = shaders_re.captures(input.log_text) {
            ev.readback_stats
                .insert("shaders_translated".into(), json!(c[1].parse::<u64>().unwrap_or(0)));
        }
        if let Some(c) = queued_re.captures(input.log_text) {
            ev.readback_stats
                .insert("pipelines_queued".into(), json!(c[1].parse::<u64>().unwrap_or(0)));
        }
        ev.g2_display_status = "hold".to_string();
        ev
    }
}
