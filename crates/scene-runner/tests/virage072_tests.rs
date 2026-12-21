// SPDX-License-Identifier: GPL-3.0-or-later
use scene_runner::{
    build_virage072_command, convert_virage072_run, parse_virage072_frames_csv,
    parse_virage072_run_dir, parse_virage072_run_json, Virage072BuildError, Virage072CommandSpec,
    Virage072ConvertError, Virage072ParseError, Virage072Status, VIRAGE072_SOURCE,
};
use scene_runner::{ViragePin, ViragePinError};
use std::path::PathBuf;

fn pin() -> ViragePin {
    ViragePin {
        version: "0.7.2".to_string(),
        zip_sha256: "aa".repeat(32),
        dll_sha256: "bb".repeat(32),
        runner_sha256: "cc".repeat(32),
        track_sha256: "dd".repeat(32),
    }
}

fn minimal_spec() -> Virage072CommandSpec {
    Virage072CommandSpec {
        pin: pin(),
        virage_exe: PathBuf::from("virage.exe"),
        track: "virage-reference".to_string(),
        executable: PathBuf::from("victory.exe"),
        game_exe: PathBuf::from("game.exe"),
        cache_dir: None,
        runs_dir: None,
        env_prefixes: Vec::new(),
        target_args: Vec::new(),
        title_args: Vec::new(),
        load_dlls_envs: Vec::new(),
        mods_dir: None,
        title_settings: None,
        no_inject: false,
    }
}

fn full_spec() -> Virage072CommandSpec {
    Virage072CommandSpec {
        cache_dir: Some(PathBuf::from("cache")),
        runs_dir: Some(PathBuf::from("runs")),
        env_prefixes: vec!["VICTORY_".to_string(), "OTHER_".to_string()],
        target_args: vec!["-windowed".to_string(), "play".to_string()],
        title_args: vec!["-benchmark".to_string(), "x=1".to_string()],
        load_dlls_envs: vec!["OTHER_LOAD_DLLS".to_string()],
        mods_dir: Some(PathBuf::from("mods")),
        no_inject: true,
        ..minimal_spec()
    }
}

#[test]
fn builder_full_argv_matches_v072_usage_exactly() {
    let cmd = build_virage072_command(&full_spec()).unwrap();
    assert_eq!(
        cmd.argv(),
        vec![
            "virage.exe",
            "--track",
            "virage-reference",
            "--executable",
            "victory.exe",
            "--game",
            "game.exe",
            "--cache",
            "cache",
            "--runs",
            "runs",
            "--env-prefix",
            "VICTORY_",
            "--env-prefix",
            "OTHER_",
            "--arg=-windowed",
            "--arg=play",
            "--title-arg=-benchmark",
            "--title-arg=x=1",
            "--load-dlls-env",
            "OTHER_LOAD_DLLS",
            "--mods-dir",
            "mods",
            "--no-inject",
        ]
    );
}

#[test]
fn builder_minimal_argv_omits_every_optional() {
    let cmd = build_virage072_command(&minimal_spec()).unwrap();
    assert_eq!(
        cmd.argv(),
        vec![
            "virage.exe",
            "--track",
            "virage-reference",
            "--executable",
            "victory.exe",
            "--game",
            "game.exe"
        ]
    );
}

#[test]
fn builder_refuses_bad_pin_version_and_empty_values() {
    let mut bad_hash = minimal_spec();
    bad_hash.pin.dll_sha256 = "nope".to_string();
    assert!(matches!(
        build_virage072_command(&bad_hash),
        Err(Virage072BuildError::Pin(ViragePinError::InvalidSha256 {
            field: "dll_sha256",
            ..
        }))
    ));

    let mut dev = minimal_spec();
    dev.pin.version = "dev-v1".to_string();
    assert!(matches!(
        build_virage072_command(&dev),
        Err(Virage072BuildError::UnsupportedVersion { .. })
    ));

    let mut empty_track = minimal_spec();
    empty_track.track = "  ".to_string();
    assert!(matches!(
        build_virage072_command(&empty_track),
        Err(Virage072BuildError::EmptyValue { field: "track" })
    ));

    let mut empty_exe = minimal_spec();
    empty_exe.virage_exe = PathBuf::new();
    assert!(matches!(
        build_virage072_command(&empty_exe),
        Err(Virage072BuildError::EmptyValue {
            field: "virage_exe"
        })
    ));

    let mut bad_prefix = minimal_spec();
    bad_prefix.env_prefixes = vec!["A B".to_string()];
    assert!(matches!(
        build_virage072_command(&bad_prefix),
        Err(Virage072BuildError::InvalidValue {
            field: "env_prefixes",
            ..
        })
    ));

    let mut bad_env = minimal_spec();
    bad_env.load_dlls_envs = vec!["BAD-NAME".to_string()];
    assert!(matches!(
        build_virage072_command(&bad_env),
        Err(Virage072BuildError::InvalidValue {
            field: "load_dlls_envs",
            ..
        })
    ));

    let mut empty_env = minimal_spec();
    empty_env.load_dlls_envs = vec![String::new()];
    assert!(matches!(
        build_virage072_command(&empty_env),
        Err(Virage072BuildError::EmptyValue {
            field: "load_dlls_envs"
        })
    ));
}

const TRACK_SHA: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

fn complete_run_json() -> String {
    format!(
        r#"{{
            "schema": 2,
            "status": "complete",
            "track": {{ "name": "virage-reference", "sha256": "{TRACK_SHA}" }},
            "summary": {{ "swap_chain": "0x1", "samples": 7200, "fps_mean": 60.0, "fps_mean_of_passes": 57.75 }},
            "passes": [
                {{
                    "index": 1, "name": "openworld", "status": "complete",
                    "summary": {{
                        "swap_chain": "0x1", "samples": 3600, "fps_mean": 60.0,
                        "frametime_p50_ms": 16.0, "frametime_p95_ms": 20.0, "frametime_p99_ms": 25.0,
                        "phases": {{ "flight_1": null }}
                    }}
                }},
                {{
                    "index": 2, "name": "night", "status": "complete",
                    "avg_fps": 55.5, "samples": 3600,
                    "summary": {{ "avg_fps": 55.5, "low_1pct_avg_fps": 40.0, "p95_ms": 22.0 }}
                }}
            ]
        }}"#
    )
}

const FRAMES_CSV: &str = "\
elapsed_seconds,qpc_ticks,qpc_hz,swap_chain,frametime_ms,pass,phase\n\
0.0,1000,1000000,A,,1,flight_1\n\
0.01,1010,1000000,A,10.0,1,flight_1\n\
0.03,1030,1000000,A,20.0,1,flight_1\n\
garbage,row,here\n\
0.06,1060,1000000,A,30.0,1,flight_1\n\
0.10,1100,1000000,A,40.0,1,flight_1\n\
";

#[test]
fn parser_complete_run_with_real_frames_header() {
    let run = parse_virage072_run_json(&complete_run_json(), Some(FRAMES_CSV)).unwrap();
    assert_eq!(run.status, Virage072Status::Complete);
    assert_eq!(run.track_name.as_deref(), Some("virage-reference"));
    assert_eq!(run.track_sha256.as_deref(), Some(TRACK_SHA));
    assert!(run.failure.is_none());
    assert_eq!(run.passes.len(), 2);

    let p1 = &run.passes[0];
    assert_eq!(p1.index, Some(1));
    assert_eq!(p1.name.as_deref(), Some("openworld"));
    assert_eq!(p1.status, Some(Virage072Status::Complete));
    assert_eq!(p1.avg_fps, Some(60.0));
    assert_eq!(p1.p95_ms, Some(20.0));
    assert_eq!(p1.p99_ms, Some(25.0));
    assert_eq!(p1.samples, Some(3600));

    let p2 = &run.passes[1];
    assert_eq!(p2.avg_fps, Some(55.5));
    assert_eq!(p2.low_1pct_avg_fps, Some(40.0));
    assert_eq!(p2.p95_ms, Some(22.0));
    assert_eq!(p2.p99_ms, None);

    let frames = run.frames_summary.expect("frames summary");
    assert_eq!(frames.count, 4);
    assert_eq!(frames.mean_ms, 25.0);
    assert_eq!(frames.p95_ms, 40.0);
    assert_eq!(frames.p99_ms, 40.0);
}

#[test]
fn parser_contaminated_run_keeps_status_and_pass_stats() {
    let json = r#"{
        "status": "contaminated",
        "track": { "name": "virage-reference", "sha256": "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd" },
        "passes": [
            { "index": 1, "name": "openworld", "status": "contaminated",
              "summary": { "fps_mean": 58.0, "frametime_p95_ms": 21.0 } }
        ]
    }"#;
    let run = parse_virage072_run_json(json, None).unwrap();
    assert_eq!(run.status, Virage072Status::Contaminated);
    assert_eq!(run.passes[0].status, Some(Virage072Status::Contaminated));
    assert_eq!(run.passes[0].avg_fps, Some(58.0));
    assert!(run.frames_summary.is_none());

    let env = convert_virage072_run(&run, &pin(), Some(&pin())).unwrap();
    assert_eq!(env.status, Virage072Status::Contaminated);
    assert!(!env.ranking_eligible);
}

#[test]
fn parser_failed_run_keeps_failure_code_and_finished_pass() {
    let json = r#"{
        "status": "failed",
        "track": { "name": "virage-reference", "sha256": "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd" },
        "failure": { "code": "game_exited", "reason": "game process ended during pass 2", "pass": 2 },
        "passes": [
            { "index": 1, "name": "openworld", "status": "complete",
              "summary": { "fps_mean": 61.0, "frametime_p99_ms": 24.0, "samples": 3000 } },
            { "index": 2, "name": "night", "status": "failed" }
        ]
    }"#;
    let run = parse_virage072_run_json(json, None).unwrap();
    assert_eq!(run.status, Virage072Status::Failed);
    let failure = run.failure.as_ref().expect("failure");
    assert_eq!(failure.code.as_deref(), Some("game_exited"));
    assert_eq!(
        failure.reason.as_deref(),
        Some("game process ended during pass 2")
    );
    assert_eq!(run.passes[0].avg_fps, Some(61.0));
    assert_eq!(run.passes[1].status, Some(Virage072Status::Failed));
    assert_eq!(run.passes[1].avg_fps, None);

    let env = convert_virage072_run(&run, &pin(), None).unwrap();
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["status"], "failed");
    assert_eq!(value["failure"]["code"], "game_exited");
    assert_eq!(value["ranking_eligible"], false);
}

#[test]
fn parser_cancelled_and_unknown_status_words_do_not_fail() {
    let cancelled = parse_virage072_run_json(r#"{ "status": "cancelled" }"#, None).unwrap();
    assert_eq!(cancelled.status, Virage072Status::Cancelled);
    assert!(cancelled.passes.is_empty());
    assert!(cancelled.track_sha256.is_none());

    let recording = parse_virage072_run_json(
        r#"{ "status": "recording", "passes": [42, { "name": "only-name" }] }"#,
        None,
    )
    .unwrap();
    assert_eq!(
        recording.status,
        Virage072Status::Unknown("recording".to_string())
    );
    assert_eq!(recording.passes.len(), 1);
    assert_eq!(recording.passes[0].name.as_deref(), Some("only-name"));
    assert_eq!(recording.passes[0].avg_fps, None);
    assert_eq!(recording.passes[0].samples, None);

    let empty = parse_virage072_run_json("{}", None).unwrap();
    assert_eq!(empty.status, Virage072Status::Unknown(String::new()));
    assert!(empty.failure.is_none());
}

#[test]
fn parser_malformed_json_and_non_object_are_the_only_fatal_cases() {
    assert!(matches!(
        parse_virage072_run_json("{not json", None),
        Err(Virage072ParseError::Json(_))
    ));
    assert!(matches!(
        parse_virage072_run_json("[1, 2]", None),
        Err(Virage072ParseError::Json(_))
    ));
}

#[test]
fn frames_csv_accepts_tolerant_interval_headers_and_skips_junk() {
    for header in ["interval_ms", "delta_ms", "frame_ms", "FrameTime_Ms"] {
        let csv = format!(
            "pass,{header},phase\n1,10.0,flight_1\n1,,flight_1\n1,30.0,flight_1\n1,NA,flight_1\n"
        );
        let summary = parse_virage072_frames_csv(&csv).expect(header);
        assert_eq!(summary.count, 2, "{header}");
        assert_eq!(summary.mean_ms, 20.0, "{header}");
        assert_eq!(summary.p99_ms, 30.0, "{header}");
    }
    assert!(parse_virage072_frames_csv("a,b\n1,2\n").is_none());
    assert!(parse_virage072_frames_csv("").is_none());
    assert!(parse_virage072_frames_csv("interval_ms\n").is_none());
}

#[test]
fn parser_run_dir_reads_frames_when_present_and_tolerates_absence() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("run.json"), complete_run_json()).unwrap();
    let without = parse_virage072_run_dir(dir.path()).unwrap();
    assert!(without.frames_summary.is_none());

    std::fs::write(dir.path().join("frames.csv"), FRAMES_CSV).unwrap();
    let with = parse_virage072_run_dir(dir.path()).unwrap();
    assert_eq!(with.frames_summary.expect("frames").count, 4);

    let empty = tempfile::tempdir().unwrap();
    assert!(matches!(
        parse_virage072_run_dir(empty.path()),
        Err(Virage072ParseError::Io { .. })
    ));
}

#[test]
fn converter_complete_run_envelope_shape_and_json() {
    let run = parse_virage072_run_json(&complete_run_json(), Some(FRAMES_CSV)).unwrap();
    let env = convert_virage072_run(&run, &pin(), Some(&pin())).unwrap();
    assert_eq!(env.engine, "virage");
    assert_eq!(env.source, VIRAGE072_SOURCE);
    assert_eq!(env.source, "virage-v0.7.2-dxgi");
    assert_eq!(env.virage_version, "0.7.2");
    assert_eq!(env.track_sha256, TRACK_SHA);
    assert_eq!(env.status, Virage072Status::Complete);
    assert!(!env.ranking_eligible);
    assert_eq!(env.passes.len(), 2);
    assert_eq!(env.frames_summary.as_ref().expect("frames").count, 4);

    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["engine"], "virage");
    assert_eq!(value["source"], "virage-v0.7.2-dxgi");
    assert_eq!(value["virage_version"], "0.7.2");
    assert_eq!(value["track_sha256"], TRACK_SHA);
    assert_eq!(value["status"], "complete");
    assert_eq!(value["ranking_eligible"], false);
    assert_eq!(value["passes"][0]["avg_fps"], 60.0);
    assert_eq!(value["frames_summary"]["count"], 4);
    assert!(value.get("failure").is_none());
}

#[test]
fn converter_refuses_pin_mismatch_and_track_mismatch() {
    let run = parse_virage072_run_json(&complete_run_json(), None).unwrap();

    let mut other_version = pin();
    other_version.version = "dev-v1".to_string();
    assert!(matches!(
        convert_virage072_run(&run, &pin(), Some(&other_version)),
        Err(Virage072ConvertError::IncompatiblePin(
            ViragePinError::VersionMismatch { .. }
        ))
    ));

    let mut other_track_pin = pin();
    other_track_pin.track_sha256 = "ee".repeat(32);
    assert!(matches!(
        convert_virage072_run(&run, &other_track_pin, Some(&pin())),
        Err(Virage072ConvertError::IncompatiblePin(
            ViragePinError::HashMismatch {
                field: "track_sha256",
                ..
            }
        ))
    ));

    let mismatched = format!(
        r#"{{ "status": "complete", "track": {{ "name": "virage-reference", "sha256": "{}" }}, "passes": [] }}"#,
        "ee".repeat(32)
    );
    let run = parse_virage072_run_json(&mismatched, None).unwrap();
    assert!(matches!(
        convert_virage072_run(&run, &pin(), None),
        Err(Virage072ConvertError::TrackShaMismatch { .. })
    ));

    let mut bad_pin = pin();
    bad_pin.zip_sha256 = "short".to_string();
    assert!(matches!(
        convert_virage072_run(&run, &bad_pin, None),
        Err(Virage072ConvertError::Pin(ViragePinError::InvalidSha256 {
            field: "zip_sha256",
            ..
        }))
    ));
}

#[test]
fn converter_track_sha_case_insensitive_and_pin_fallback_when_run_omits_it() {
    let upper = format!(
        r#"{{ "status": "complete", "track": {{ "sha256": "{}" }}, "passes": [] }}"#,
        "DD".repeat(32)
    );
    let run = parse_virage072_run_json(&upper, None).unwrap();
    let env = convert_virage072_run(&run, &pin(), None).unwrap();
    assert_eq!(env.track_sha256, TRACK_SHA);

    let no_track =
        parse_virage072_run_json(r#"{ "status": "complete", "passes": [] }"#, None).unwrap();
    let env = convert_virage072_run(&no_track, &pin(), None).unwrap();
    assert_eq!(env.track_sha256, TRACK_SHA);
    assert!(!env.ranking_eligible);
}

#[test]
fn builder_emits_title_settings_and_rejects_empty_path() {
    let mut spec = minimal_spec();
    spec.title_settings = Some(PathBuf::from("title-settings/7952987A"));
    let cmd = build_virage072_command(&spec).unwrap();
    let args = cmd.argv();
    let idx = args
        .iter()
        .position(|a| a == "--title-settings")
        .expect("--title-settings flag must be present");
    assert_eq!(args[idx + 1], "title-settings/7952987A");

    let mut empty = minimal_spec();
    empty.title_settings = Some(PathBuf::new());
    assert!(matches!(
        build_virage072_command(&empty),
        Err(Virage072BuildError::EmptyValue {
            field: "title_settings"
        })
    ));
}
