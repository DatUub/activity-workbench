// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, parse_larp_fps_lines, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use serde_json::json;

pub struct LarpNeoParser;

impl GateCounterParser for LarpNeoParser {
    fn parser_id(&self) -> &'static str {
        "larp-neo-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        let mut ev = base_evidence(self.parser_id(), input);
        for (k, v) in parse_larp_fps_lines(input.log_text) {
            ev.readback_stats.insert(k, v);
        }
        ev.g2_raw_counters.insert(
            "LARP_NEO_RT_COUNTS_ON_CARD".into(),
            json!(input.log_text.contains("LARP_NEO_RT_COUNTS_ON_CARD")),
        );
        ev.g4_mesh_loop_counters.insert(
            "pipelines_ahead_switch".into(),
            json!(input.log_text.contains("LARP_NEO_PIPELINES_AHEAD")),
        );
        ev.g2_display_status = "hold".to_string();
        ev
    }
}
