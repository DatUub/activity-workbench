// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, env_val, parse_larp_fps_lines, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use serde_json::json;

pub struct LarpHostParser;

impl GateCounterParser for LarpHostParser {
    fn parser_id(&self) -> &'static str {
        "larp-host-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        let mut ev = base_evidence(self.parser_id(), input);
        let fps_stats = parse_larp_fps_lines(input.log_text);
        if let Some(v) = fps_stats.get("readback_ms_last") {
            ev.readback_stats.insert("copying_back_ms".into(), v.clone());
        }
        if let Some(v) = fps_stats.get("readback_mb_last") {
            ev.readback_stats.insert("copying_back_mb".into(), v.clone());
        }
        for (k, v) in fps_stats {
            ev.readback_stats.entry(k).or_insert(v);
        }

        let rt_markers: Vec<&str> = ["SLOT_RT_COUNTS", "RT_COUNTS", "LARP_RT_COUNTS", "DARNER_RT_COUNTS"]
            .into_iter()
            .filter(|m| input.log_text.contains(m))
            .collect();
        ev.g2_raw_counters
            .insert("rt_counter_markers".into(), json!(rt_markers));

        if let Some(v) = env_val(input.env_used, "LARP_SHADER_LOOP_LIMIT") {
            ev.g4_mesh_loop_counters
                .insert("LARP_SHADER_LOOP_LIMIT".into(), json!(v));
        }
        if input.log_text.contains("mesh_fold_v2") {
            ev.g4_mesh_loop_counters
                .insert("mesh_fold_v2".into(), json!(true));
        }
        ev.g2_display_status = "hold".to_string();
        ev
    }
}
