// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, parse_larp_fps_lines, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use regex::Regex;
use serde_json::json;
use std::sync::OnceLock;

pub struct VictoryPresentParser;

impl GateCounterParser for VictoryPresentParser {
    fn parser_id(&self) -> &'static str {
        "victory-present-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        static PIPE_RE: OnceLock<Regex> = OnceLock::new();
        static RB_MB_RE: OnceLock<Regex> = OnceLock::new();
        static BVH_FAIL_RE: OnceLock<Regex> = OnceLock::new();

        let pipe_re = PIPE_RE.get_or_init(|| {
            Regex::new(concat!(
                r"([0-9.]+)\s+fps\s*\|\s*([0-9.]+)ms\s*\(prep\s+([0-9.]+)ms,\s*",
                r"gpu\s+([0-9.]+)ms,\s*present\s+([0-9.]+)ms,\s*idle\s+([0-9.]+)ms,\s*",
                r"thin\s+([0-9.]+)ms,\s*readback\s+([0-9.]+)ms\)\s*\|\s*focused=([^\s|]+)\s*\|\s*draws=(\d+)"
            ))
            .expect("regex")
        });
        let rb_mb_re =
            RB_MB_RE.get_or_init(|| Regex::new(r"readback\s+([0-9.]+)ms\s+([0-9.]+)MB").expect("regex"));
        let bvh_fail_re = BVH_FAIL_RE
            .get_or_init(|| Regex::new(r"g_mem_bvh_alloc_fail_count_q[=:\s]+(\d+)").expect("regex"));

        let mut ev = base_evidence(self.parser_id(), input);
        let mut pipe_count = 0u64;
        let mut last_fps = 0.0f64;
        let mut last_rb_ms = 0.0f64;
        for cap in pipe_re.captures_iter(input.log_text) {
            pipe_count += 1;
            last_fps = cap[1].parse().unwrap_or(0.0);
            last_rb_ms = cap[8].parse().unwrap_or(0.0);
        }
        if pipe_count > 0 {
            ev.readback_stats.insert("fps_line_count".into(), json!(pipe_count));
            ev.readback_stats.insert("last_fps".into(), json!(last_fps));
            ev.readback_stats.insert("readback_ms_last".into(), json!(last_rb_ms));
        } else {
            // ReVIve VictoryX (`vx_gpu::host`) emits the LARP-shaped FPS line.
            for (k, v) in parse_larp_fps_lines(input.log_text) {
                ev.readback_stats.insert(k, v);
            }
        }
        if let Some(cap) = rb_mb_re.captures_iter(input.log_text).last() {
            ev.readback_stats
                .insert("readback_mb_last".into(), json!(cap[2].parse::<f64>().unwrap_or(0.0)));
        }
        if input.log_text.contains("LONGROAD_READBACK_POOL") {
            ev.readback_stats
                .insert("longroad_readback_pool".into(), json!(true));
        }

        ev.g2_raw_counters.insert(
            "victory_bvh_probe".into(),
            json!(input.log_text.contains("VICTORY_BVH_PROBE")),
        );
        let bvh_fail_max = bvh_fail_re
            .captures_iter(input.log_text)
            .filter_map(|c| c[1].parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        ev.g2_raw_counters
            .insert("g_mem_bvh_alloc_fail_count_q".into(), json!(bvh_fail_max));

        if input.log_text.contains("fg4_offered") {
            ev.g3_fg_state = format!("{}, fg4_offered", ev.g3_fg_state);
        }
        ev.g4_mesh_loop_counters.insert("pixel_loop_cap".into(), json!(128));
        ev.g4_mesh_loop_counters
            .insert("vertex_mesh_loop_cap".into(), json!(256));
        ev.g2_display_status = "hold".to_string();
        ev
    }
}
