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
    let flight = Flight::prepare(&home, &exe, &settings, "series-s", &mut |s| println!("{s}"))
        .expect("flight preparation");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ok = flight.execute(&cancel, &mut |s| println!("{s}")).expect("run camera flight");
    flight.cleanup_after_exit().expect("remove temporary plugin");
    let result = flight.finish(ok).expect("read flight");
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
    use std::fs;
    use workbench_core::flight::{Flight, NativeVirageConfig};
    let dir = tempfile::tempdir().unwrap();
    let f = Flight {
        native: NativeVirageConfig {
            tools_root: dir.path().to_owned(),
            track: "virage-reference".into(),
            executable: dir.path().join("mothercore.exe"),
            game_exe: dir.path().join("game.exe"),
            profile: "series-s".into(),
            cache_dir: dir.path().join("cache"),
            runs_dir: dir.path().to_owned(),
            title_settings_dir: None,
            env_prefixes: vec!["MOTHERCORE_".into()],
            extra_env: Vec::new(),
            remove_env: Vec::new(),
            title_args: Vec::new(),
            startup_timeout_secs: 60,
            mods_dir_fallback: None,
            use_mods_dir: false,
            no_inject: false,
            run_id: None,
        },
        dir: dir.path().to_owned(),
        console: "S".into(),
        build: "mothercore".into(),
        parity: workbench_core::flight::FlightParityMeta::default(),
        cache_clean: None,
        mods_dir: None,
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
    let tools = root.path().join("tools/virage-v0.7.3-win-x64");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("manifest.json"), b"{}").unwrap();
    assert!(
        Flight::prepare(root.path(), &exe, &settings, "series-s", &mut |_| {})
            .err()
            .unwrap()
            .contains("Unverified VIrage")
    );
}


#[test]
fn tequila_is_recognized_offline_and_does_not_reuse_a_different_ports_runtime() {
    use std::fs;
    use workbench_core::{flight::Flight, runtime::prepare_build_runtime, Settings};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let exe = home.join("tequila.exe");
    let game = home.join("game.exe");
    fs::write(&exe, b"local tequila test").unwrap();
    fs::write(&game, b"test game").unwrap();
    let settings = Settings {
        game_exe: game.display().to_string(),
        ..Settings::default()
    };
    let mut no_network = |_: String| panic!("No downloads for local work");
    let missing = Flight::prepare(home, &exe, &settings, "series-s", &mut no_network)
        .err().unwrap();
    assert!(missing.contains("shader-replace"), "{missing}");
    fs::create_dir(home.join("shader-replace")).unwrap();
    fs::write(home.join("shader-replace/stock.compute.dxil"), b"shader").unwrap();
    let err = Flight::prepare(home, &exe, &settings, "series-s", &mut no_network)
        .err().unwrap();
    assert!(err.contains("D3D12Core.dll"), "{err}");
    let cache = home.join("tools/runtime-packages");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("microsoft.direct3d.d3d12.1.620.2.nupkg"), b"broken").unwrap();
    let err = prepare_build_runtime(home, &exe, false, &mut |_| {}).unwrap_err();
    assert!(err.contains("Cached package verification failed"), "{err}");
    assert_eq!(fs::read_dir(home.join("runtimes/tequila")).unwrap().count(), 0);
    fs::create_dir(home.join("D3D12")).unwrap();
    fs::write(home.join("D3D12/D3D12Core.dll"), b"fixture").unwrap();
    fs::write(home.join("SDL3.dll"), b"fixture").unwrap();
    let err = Flight::prepare(home, &exe, &settings, "series-x", &mut no_network)
        .err().unwrap();
    assert!(err.contains("VIrage 0.7.3"), "{err}");
    assert!(!home.join("mods").exists());
    assert!(!home.join("flights").exists());
}

#[test]
fn vodka_is_recognized_as_a_supported_larp_port() {
    use std::fs;
    use workbench_core::{flight::Flight, Settings};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let exe = home.join("vodka.exe");
    let game = home.join("game.exe");
    fs::write(&exe, b"vodka fixture").unwrap();
    fs::write(&game, b"game fixture").unwrap();
    let settings = Settings {
        game_exe: game.display().to_string(),
        ..Settings::default()
    };
    let err = Flight::prepare(home, &exe, &settings, "series-s", &mut |_| {})
        .err()
        .unwrap();
    assert!(err.contains("VIrage 0.7.3"), "{err}");
    assert!(!err.contains("No VIrage adapter"), "{err}");
}

#[test]
fn freecam_checks_the_actual_loader_before_downloading_or_launching() {
    use std::fs;
    use workbench_core::{flight::Flight, Settings};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let exe = home.join("tequila.exe");
    let game = home.join("game.exe");
    let loader = home.join("amd_fidelityfx_loader_xbox.dll");
    fs::write(&exe, b"engine").unwrap();
    fs::write(&game, b"game").unwrap();
    let settings = Settings {
        game_exe: game.display().to_string(),
        ..Settings::default()
    };
    let prepare = |claimed| {
        Flight::prepare_for_run(home, &exe, &settings, "series-s", claimed, &mut |_| {})
            .err()
            .unwrap()
    };
    for bytes in [b"truekeys-runtime".to_vec(), vec![0; 65537]] {
        fs::write(&loader, &bytes).unwrap();
        for claimed in [true, false] {
            let reason = prepare(claimed);
            assert!(reason.contains("TrueKeys") && reason.contains("loader_xbox.dll"), "{reason}");
            assert!(!home.join("runtimes").exists() && !home.join("flights").exists());
            assert_eq!(fs::read(&loader).unwrap(), bytes);
        }
    }
    fs::write(&loader, b"stock fixture").unwrap();
    fs::write(home.join("truekeys-run2.log"), b"old").unwrap();
    assert!(prepare(true).contains("TrueKeys files or logs"));
    assert!(prepare(false).contains("shader-replace"));
}

#[test]
fn freecam_supports_all_port_families_and_rejects_launchers_and_xel() {
    use std::fs;
    use workbench_core::{flight::Flight, Settings};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let game = home.join("game.exe");
    fs::write(&game, b"game").unwrap();
    let settings = Settings {
        game_exe: game.display().to_string(),
        ..Settings::default()
    };

    // GUI launchers are rejected cleanly with guidance.
    for launcher in ["VesperLauncher.exe", "xeleration.exe", "mandy-launcher.exe", "shadder.exe"] {
        let exe = home.join(launcher);
        fs::write(&exe, b"gui").unwrap();
        let err = Flight::prepare(home, &exe, &settings, "series-s", &mut |_| {})
            .err()
            .unwrap();
        assert!(err.contains("GUI launcher"), "{launcher}: {err}");
    }

    // XEL/XCL are now supported natively via `xel run <game>` (no --execute) and
    // proceed past adapter selection without being blocked.
    for xel_name in ["xel.exe", "xcl.exe"] {
        let exe = home.join(xel_name);
        fs::write(&exe, b"xel").unwrap();
        let err = Flight::prepare(home, &exe, &settings, "series-s", &mut |_| {})
            .err()
            .unwrap();
        assert!(!err.contains("--execute"), "{xel_name}: {err}");
        assert!(err.contains("tools/virage-v0.7.3-win-x64") || err.contains("verified tool downloads"), "{xel_name}: {err}");
    }

    // Every other GTA 6 port family + unknown custom fork resolves cleanly past adapter selection.
    for name in [
        "jaxe.exe",
        "vesper.exe",
        "mandy.exe",
        "leonida.exe",
        "sixmoon-amd.exe",
        "oceandrive.exe",
        "vertex.exe",
        "darner.exe",
        "clancy-larp.exe",
        "dagorhir.exe",
        "funk-larp.exe",
        "shadder-runtime.exe",
        "kaixabank.exe",
        "cnf.exe",
        "customport.exe",
    ] {
        let exe = home.join(name);
        fs::write(&exe, b"fixture").unwrap();
        let err = Flight::prepare(home, &exe, &settings, "series-s", &mut |_| {})
            .err()
            .unwrap();
        assert!(
            err.contains("VIrage 0.7.3"),
            "{name} should reach VIrage check, got: {err}"
        );
        assert!(!err.contains("No VIrage adapter"), "{name}: {err}");
    }
}
