// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_evidence, parse_larp_fps_lines, GateCounterParser, ParserInput};
use activity_core::telemetry::GateEvidence;
use regex::Regex;
use serde_json::json;
use std::sync::OnceLock;

pub struct MothercoreRtParser;

impl GateCounterParser for MothercoreRtParser {
    fn parser_id(&self) -> &'static str {
        "mothercore-rt-v1"
    }

    fn parse(&self, input: &ParserInput<'_>) -> GateEvidence {
        static RT_RE: OnceLock<Regex> = OnceLock::new();
        static SKIP_RE: OnceLock<Regex> = OnceLock::new();
        static READBACK_CFG_RE: OnceLock<Regex> = OnceLock::new();

        let rt_re = RT_RE.get_or_init(|| {
            Regex::new(concat!(
                r"RT:\s*10\s*s:\s*builds=(\d+),\s*updates=(\d+),\s*tlas=(\d+),",
                r".*?refused=(\d+),\s*instance_misses=(\d+),\s*dispatches_dropped_not_ready=(\d+)"
            ))
            .expect("regex")
        });
        let skip_re = SKIP_RE.get_or_init(|| Regex::new(r"not_ready_skips=(\d+)").expect("regex"));
        let rb_re = READBACK_CFG_RE.get_or_init(|| Regex::new(r"readback\s+#(\d+):").expect("regex"));

        let mut ev = base_evidence(self.parser_id(), input);
        for (k, v) in parse_larp_fps_lines(input.log_text) {
            ev.readback_stats.insert(k, v);
        }

        let mut windows = 0u64;
        let mut nonzero_windows = 0u64;
        let mut peak_builds = 0u64;
        let mut peak_tlas = 0u64;
        let mut peak_refused = 0u64;
        let mut sum_instance_misses = 0u64;
        let mut sum_dropped_not_ready = 0u64;
        // Canonical mothercore-rt-v1 fields (see audit_gates.ps1 G2 block):
        // per-window maxima plus a bad-refused window count. The legacy
        // sum_*/peak_* keys below are retained unchanged for existing
        // consumers; the canonical *_max keys are emitted alongside them.
        let mut peak_instance_misses = 0u64;
        let mut peak_dropped_not_ready = 0u64;
        let mut refused_bad_windows = 0u64;

        for cap in rt_re.captures_iter(input.log_text) {
            windows += 1;
            let builds: u64 = cap[1].parse().unwrap_or(0);
            let updates: u64 = cap[2].parse().unwrap_or(0);
            let tlas: u64 = cap[3].parse().unwrap_or(0);
            let refused: u64 = cap[4].parse().unwrap_or(0);
            let misses: u64 = cap[5].parse().unwrap_or(0);
            let dropped: u64 = cap[6].parse().unwrap_or(0);
            if builds > 0 || updates > 0 || tlas > 0 {
                nonzero_windows += 1;
            }
            peak_builds = peak_builds.max(builds);
            peak_tlas = peak_tlas.max(tlas);
            peak_refused = peak_refused.max(refused);
            sum_instance_misses += misses;
            sum_dropped_not_ready += dropped;
            peak_instance_misses = peak_instance_misses.max(misses);
            peak_dropped_not_ready = peak_dropped_not_ready.max(dropped);
            if refused > 0 {
                refused_bad_windows += 1;
            }
        }

        ev.g2_raw_counters.insert("rt_windows".into(), json!(windows));
        ev.g2_raw_counters
            .insert("rt_nonzero_windows".into(), json!(nonzero_windows));
        ev.g2_raw_counters
            .insert("peak_builds".into(), json!(peak_builds));
        ev.g2_raw_counters
            .insert("peak_tlas".into(), json!(peak_tlas));
        ev.g2_raw_counters
            .insert("peak_refused".into(), json!(peak_refused));
        ev.g2_raw_counters
            .insert("sum_instance_misses".into(), json!(sum_instance_misses));
        ev.g2_raw_counters.insert(
            "sum_dispatches_dropped_not_ready".into(),
            json!(sum_dropped_not_ready),
        );

        // Canonical mothercore-rt-v1 counter names, mirroring the
        // mothercoreRtEquivalence block in audit_gates.ps1. The producer
        // counts bad refused matches; this parser counts windows with
        // refused > 0 (zero exactly when no window refused). RT-memory MB
        // (`rtMemoryMaxMb`) is not emitted here: this parser does not parse
        // RT-memory lines, and inventing a zero would be misleading. The
        // typed MothercoreRtEquivalence field covers receipt decoding.
        fn max_counter(log_text: &str, pattern: &str) -> u64 {
            Regex::new(pattern)
                .expect("regex")
                .captures_iter(log_text)
                .filter_map(|c| c[1].parse::<u64>().ok())
                .max()
                .unwrap_or(0)
        }
        ev.g2_raw_counters.insert(
            "updates_without_source_max".into(),
            json!(max_counter(input.log_text, r"updates_without_source=(\d+)")),
        );
        ev.g2_raw_counters.insert(
            "copies_without_source_max".into(),
            json!(max_counter(input.log_text, r"copies_without_source=(\d+)")),
        );
        ev.g2_raw_counters.insert(
            "title_failed_allocations_max".into(),
            json!(max_counter(
                input.log_text,
                r"title_failed_allocations=(\d+)"
            )),
        );
        ev.g2_raw_counters
            .insert("instance_misses_max".into(), json!(peak_instance_misses));
        ev.g2_raw_counters.insert(
            "dispatches_dropped_not_ready_max".into(),
            json!(peak_dropped_not_ready),
        );
        ev.g2_raw_counters
            .insert("refused_bad".into(), json!(refused_bad_windows));

        let max_skips = skip_re
            .captures_iter(input.log_text)
            .filter_map(|c| c[1].parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        ev.g4_mesh_loop_counters
            .insert("not_ready_skips_max".into(), json!(max_skips));

        let readback_cfg_count = rb_re.captures_iter(input.log_text).count() as u64;
        ev.readback_stats
            .insert("readback_cfg_lines".into(), json!(readback_cfg_count));

        ev.g2_display_status = "hold".to_string();
        ev
    }
}
