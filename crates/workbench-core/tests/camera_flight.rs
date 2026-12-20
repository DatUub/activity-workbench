// SPDX-License-Identifier: GPL-3.0-or-later
//! An explicit opt-in only. This test downloads pinned dependencies and runs a real game.
#[cfg(windows)]
#[test]
#[ignore = "requires WORKBENCH_FLIGHT_HOME, WORKBENCH_FULL_EXE, WORKBENCH_GAME_EXE and a Windows game installation"]
fn native_camera_flight() {
    use std::path::PathBuf;
    use workbench_core::{
        flight::{flights, Flight},
        Settings,
    };
    let home = PathBuf::from(std::env::var_os("WORKBENCH_FLIGHT_HOME").unwrap());
    let exe = PathBuf::from(std::env::var_os("WORKBENCH_FULL_EXE").unwrap());
    let settings = Settings {
        download_tools: true,
        connect_activity: true,
        transparency_accepted: true,
        game_exe: std::env::var("WORKBENCH_GAME_EXE").unwrap(),
        ..Settings::default()
    };
    let mut flight = Flight::prepare(&home, &exe, &settings, "series-s", &mut |s| println!("{s}"))
        .expect("flight preparation");
    let status = flight.command.status().expect("start camera flight");
    flight.cleanup_after_exit().expect("remove temporary plugin");
    let result = flight.finish(status.success()).expect("read flight");
    println!("{} {}", result.dir.display(), result.label());
    assert!(!result.envelope.ranking_eligible);
    assert!(flights(&home).iter().any(|r| r.dir == result.dir));
    assert!(result.complete());
}

#[test]
fn flight_frame_rate_uses_the_dominant_swap_chain() {
    let csv =
        "elapsed_seconds,swap_chain,frametime_ms,pass\n0,A,18,1\n0,B,200,1\n1,A,22,1\n2,B,,1\n";
    let frames = scene_runner::parse_virage072_frames_csv(csv).unwrap();
    assert_eq!(frames.count, 2);
    assert_eq!(frames.mean_ms, 20.0);
    assert_eq!(frames.p95_ms, 22.0);
}

#[test]
fn failed_preflight_reports_why_and_cannot_be_submitted() {
    let run=scene_runner::parse_virage072_run_json(r#"{"status":"failed","reason":"Windows load counters unavailable","failure":{"code":"tooling"}}"#,None).unwrap();
    let err = run.failure.unwrap();
    assert_eq!(
        err.reason.as_deref(),
        Some("Windows load counters unavailable")
    );
}

#[test]
fn flight_rejects_missing_or_incomplete_evidence() {
    use std::{fs, process::Command};
    use workbench_core::flight::Flight;
    let dir = tempfile::tempdir().unwrap();
    let f = Flight {
        command: Command::new("unused"),
        dir: dir.path().to_owned(),
        console: "S".into(),
        build: "mothercore".into(),
    };
    assert!(f.finish(true).is_err());
    let run = dir.path().join("reference");
    fs::create_dir(&run).unwrap();
    fs::write(run.join("run.json"), r#"{"status":"complete"}"#).unwrap();
    assert!(f.finish(true).unwrap_err().contains("hash"));
    fs::write(run.join("run.json"),serde_json::json!({"status":"complete","track_sha256":scene_runner::VIRAGE_0_7_2_TRACK_SHA256,"passes":[]}).to_string()).unwrap();
    assert!(f.finish(true).unwrap_err().contains("Incomplete"));
    assert!(!dir.path().join("summary.json").exists());
}

#[test]
fn local_preparation_never_downloads_without_opt_in() {
    use std::fs;
    use workbench_core::{flight::Flight, runtime::prepare_build_runtime, Settings};
    let root = tempfile::tempdir().unwrap();
    let exe = root.path().join("mothercore.exe");
    let game = root.path().join("game.exe");
    fs::write(&exe, b"build").unwrap();
    fs::write(&game, b"game").unwrap();
    let settings = Settings {
        game_exe: game.display().to_string(),
        ..Settings::default()
    };
    let mut no_network = |_: String| panic!("Unexpected download");
    assert!(
        prepare_build_runtime(root.path(), &exe, false, &mut no_network)
            .unwrap_err()
            .contains("verified tool downloads")
    );
    fs::create_dir(root.path().join("D3D12")).unwrap();
    fs::write(root.path().join("D3D12/D3D12Core.dll"), b"a").unwrap();
    fs::write(root.path().join("SDL3.dll"), b"b").unwrap();
    assert_eq!(
        prepare_build_runtime(root.path(), &exe, false, &mut no_network).unwrap(),
        exe
    );
    assert!(
        Flight::prepare(root.path(), &exe, &settings, "series-s", &mut no_network)
            .err()
            .unwrap()
            .contains("verified tool downloads")
    );
    let tools = root.path().join("tools/virage-v0.7.2-win-x64");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("manifest.json"), b"{}").unwrap();
    assert!(
        Flight::prepare(root.path(), &exe, &settings, "series-s", &mut |_| {})
            .err()
            .unwrap()
            .contains("Unverified VIrage")
    );
}
