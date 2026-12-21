// SPDX-License-Identifier: GPL-3.0-or-later
use scene_runner::{
    adapter_for_family, build_presentmon_args, build_virage_env, clear_stale_marker,
    compute_effective_fg_ratio, detect_family, filter_stray_names, is_gui_launcher_exe,
    log_byte_offset, parse_benchflight_slice, parse_presentmon_csv, parse_virage_run_json,
    prepare_xel_profile, scan_mods_read_only, slice_benchflight_log, write_xel_stop_file,
    AttachStrategy, BootVerdict, ConsoleProfile, FocusSample, IssueSeverity, PortFamily,
    RunContext, RunPhase, RunnerError, ViragePin, ViragePinError,
};
use std::path::PathBuf;

fn sample_ctx(exe: PathBuf, run_dir: PathBuf, phase: RunPhase) -> RunContext {
    RunContext {
        exe_path: exe,
        game_exe: run_dir.join("game/game_scarlett_master.exe"),
        metrics_dir: run_dir.join("metrics"),
        series_dir: run_dir.join("series"),
        route_path: run_dir.join("routes/city_30s_smoke.flight"),
        run_dir,
        console: ConsoleProfile::SeriesS,
        phase,
        title_args: vec!["-benchmark".into()],
        cache_profile_dir: None,
        mods_dir: None,
        warmup_runs: None,
        measured_runs: 1,
        allow_diagnostic_mods: false,
        rdna4_host: false,
        has_pr3699_fix: false,
        build_pin: None,
        mod_manifests: Vec::new(),
        inherited_env: vec![
            ("BENCHMARK_STALE".into(), "1".into()),
            ("BENCHFLIGHT_OLD".into(), "foo".into()),
            ("PATH".into(), r"C:\Windows".into()),
        ],
    }
}

#[test]
fn gui_launchers_rejected_and_family_detection_covers_all_lineages() {
    for launcher in [
        "GimzzyLarp.exe",
        "mandy-launcher.exe",
        "LarpNeo.exe",
        "revive.exe",
        "Shadder.exe",
        "VesperLauncher.exe",
        "tequila-launcher.exe",
        "custom-launcher.exe",
    ] {
        assert!(is_gui_launcher_exe(&PathBuf::from(launcher)), "{launcher}");
    }
    assert!(!is_gui_launcher_exe(&PathBuf::from("leonida.exe")));
    assert_eq!(detect_family(&PathBuf::from("xel.exe")), PortFamily::Xel);
    assert_eq!(detect_family(&PathBuf::from("xcl.exe")), PortFamily::Xcl);
    assert_eq!(detect_family(&PathBuf::from("xeleration.exe")), PortFamily::Unknown);
    assert_eq!(detect_family(&PathBuf::from("vodka.exe")), PortFamily::Vodka);
    assert_eq!(detect_family(&PathBuf::from("tequila.exe")), PortFamily::Tequila);
    assert_eq!(detect_family(&PathBuf::from("revive-runtime.exe")), PortFamily::Victory);
    assert_eq!(detect_family(&PathBuf::from("oceandrive.exe")), PortFamily::Victory);
    assert_eq!(detect_family(&PathBuf::from("vertex.exe")), PortFamily::Victory);
    assert_eq!(detect_family(&PathBuf::from("darner.exe")), PortFamily::Victory);
    assert_eq!(detect_family(&PathBuf::from("vividia.exe")), PortFamily::Victory);
    assert_eq!(detect_family(&PathBuf::from("kelvaroq-engine.exe")), PortFamily::Victory);
    assert_eq!(detect_family(&PathBuf::from("mothercore.exe")), PortFamily::Larp);
    assert_eq!(detect_family(&PathBuf::from("funk-larp.exe")), PortFamily::Larp);
    assert_eq!(detect_family(&PathBuf::from("kaixabank.exe")), PortFamily::Larp);
    assert_eq!(detect_family(&PathBuf::from("cnf.exe")), PortFamily::Cnf);
    assert_eq!(detect_family(&PathBuf::from("leonida.exe")), PortFamily::Mandy);
    assert_eq!(detect_family(&PathBuf::from("sixmoon-amd.exe")), PortFamily::Sixmoon);
    assert_eq!(detect_family(&PathBuf::from("vesper.exe")), PortFamily::Vesper);
    assert_eq!(detect_family(&PathBuf::from("jaxe.exe")), PortFamily::Jaxe);

    // Concatenated Rust string literals without NUL separators still resolve cleanly.
    let probe = scene_runner::probe_port_binary_bytes(
        b"MZ\x00\x00LOCALAPPDATAJAXE_CACHE_DIR\x00FER_AHEAD_LEAD_MSLARP_DATA_DIR\x00SDL3.dll\x00D3D12Core.dll",
    );
    assert!(probe.is_pe);
    assert!(probe.env_prefixes.contains(&"JAXE_".to_string()));
    assert!(probe.env_prefixes.contains(&"LARP_".to_string()));
    assert!(
        !probe.env_prefixes.iter().any(|p| p.contains("LOCALAPPDATA")),
        "unexpected concatenated prefix in {:?}",
        probe.env_prefixes
    );
    assert!(probe.imports_sdl3);
    assert!(probe.imports_d3d12);
    assert!(!probe.supports_mods_dir);
    assert!(!probe.supports_load_dlls);

    // Delimited custom fork prefix + LOAD_DLLS / MODS_DIR detection.
    let custom = scene_runner::probe_port_binary_bytes(
        b"MZ\x00MYFORK_DATA_DIR\x00MYFORK_LOAD_DLLS\x00apps\\larp\\src\\mods.rs\x00LOCALAPPDATA_DATA_DIR",
    );
    assert!(custom.env_prefixes.contains(&"MYFORK_".to_string()));
    assert!(!custom.env_prefixes.contains(&"LOCALAPPDATA_".to_string()));
    assert!(custom.supports_load_dlls);
    assert!(custom.supports_mods_dir);

    let dir = tempfile::tempdir().unwrap();
    let ctx = sample_ctx(dir.path().join("mandy-launcher.exe"), dir.path().into(), RunPhase::MeasuredFlight);
    let err = adapter_for_family(PortFamily::Mandy).build_launch_plan(&ctx).unwrap_err();
    assert!(matches!(err, RunnerError::GuiLauncherRejected(_)));
}

#[test]
fn xel_contract_no_execute_stop_file_and_profile_skips_saves() {
    let dir = tempfile::tempdir().unwrap();
    let src_prof = dir.path().join("xel_src_profile");
    std::fs::create_dir_all(src_prof.join("pipeline-libraries")).unwrap();
    std::fs::create_dir_all(src_prof.join("cache")).unwrap();
    std::fs::create_dir_all(src_prof.join("saves")).unwrap();
    std::fs::write(src_prof.join("pipeline-libraries/a.bin"), b"pso-data").unwrap();
    std::fs::write(src_prof.join("cache/dxil.bin"), b"dxil-data").unwrap();
    std::fs::write(src_prof.join("saves/slot0.sav"), b"private-save").unwrap();

    let run_dir = dir.path().join("run");
    let sha1 = prepare_xel_profile(&src_prof, &run_dir).unwrap();
    let sha2 = prepare_xel_profile(&src_prof, &run_dir).unwrap();
    assert_eq!(sha1, sha2);
    assert_eq!(sha1.len(), 64);
    assert!(run_dir.join("pipeline-libraries/a.bin").exists());
    assert!(run_dir.join("cache/dxil.bin").exists());
    assert!(!run_dir.join("saves").exists(), "saves must never be copied");

    let mut ctx = sample_ctx(dir.path().join("xel.exe"), run_dir.clone(), RunPhase::MeasuredFlight);
    ctx.cache_profile_dir = Some(src_prof.clone());
    let plan = adapter_for_family(PortFamily::Xel).build_launch_plan(&ctx).unwrap();
    assert!(!plan.args.iter().any(|a| a == "--execute"));
    assert!(plan.args.iter().any(|a| a == "--"));
    assert!(matches!(plan.attach, AttachStrategy::XelChildHostPid { stop_grace_secs: 60, .. }));
    assert!(plan.env.iter().any(|(k, _)| k == "XEL_DATA_ROOT"));
    assert!(plan.env.iter().any(|(k, _)| k == "XEL_STOP_FILE"));
    assert!(plan.env.iter().any(|(k, _)| k == "XEL_DXIL_CACHE"));
    assert!(!plan.env.iter().any(|(k, _)| k.starts_with("BENCHMARK_")));

    let stop_path = run_dir.join("xel-stop");
    write_xel_stop_file(&stop_path).unwrap();
    assert_eq!(std::fs::read_to_string(&stop_path).unwrap(), "stop\n");

    let bad_ctx = sample_ctx(dir.path().join("xeleration.exe"), run_dir, RunPhase::MeasuredFlight);
    assert!(matches!(
        adapter_for_family(PortFamily::Xel).build_launch_plan(&bad_ctx),
        Err(RunnerError::InvalidExecutable(_))
    ));
}

#[test]
fn family_specific_rules_for_vodka_cnf_mandy_sixmoon_jaxe_and_mothercore() {
    let dir = tempfile::tempdir().unwrap();

    // Vodka missing bootstrap folders -> Blocking issues + HooksOnly attach.
    let v_ctx = sample_ctx(dir.path().join("vodka/vodka.exe"), dir.path().join("vrun"), RunPhase::MeasuredFlight);
    let v_plan = adapter_for_family(PortFamily::Vodka).build_launch_plan(&v_ctx).unwrap();
    assert!(matches!(v_plan.attach, AttachStrategy::HooksOnly { .. }));
    assert!(v_plan.preflight_issues.iter().any(|i| i.severity == IssueSeverity::Blocking));

    // CNF auto-resolves shader-replace one level above target/release.
    let cnf_exe_dir = dir.path().join("cnf/target/release");
    std::fs::create_dir_all(&cnf_exe_dir).unwrap();
    std::fs::create_dir_all(dir.path().join("cnf/target/shader-replace")).unwrap();
    let c_ctx = sample_ctx(cnf_exe_dir.join("larp.exe"), dir.path().join("crun"), RunPhase::MeasuredFlight);
    let c_plan = adapter_for_family(PortFamily::Cnf).build_launch_plan(&c_ctx).unwrap();
    assert!(c_plan.env.iter().any(|(k, _)| k == "LARP_SHADER_REPLACE"));
    assert!(c_plan.preflight_issues.is_empty());

    // Mandy has extended PreMap budget.
    let m_ctx = sample_ctx(dir.path().join("mandy/leonida.exe"), dir.path().join("mrun"), RunPhase::PreMap);
    let m_plan = adapter_for_family(PortFamily::Mandy).build_launch_plan(&m_ctx).unwrap();
    assert!(m_plan.pre_map_timeout_secs >= 1800);

    // Sixmoon separates `play` (warmup) from `run --execute` (measured).
    let s_warm = sample_ctx(dir.path().join("sixmoon/sixmoon-amd.exe"), dir.path().join("srun"), RunPhase::CacheWarmup);
    let s_meas = sample_ctx(dir.path().join("sixmoon/sixmoon-amd.exe"), dir.path().join("srun"), RunPhase::MeasuredFlight);
    assert_eq!(adapter_for_family(PortFamily::Sixmoon).build_launch_plan(&s_warm).unwrap().args[0], "play");
    let s_meas_args = adapter_for_family(PortFamily::Sixmoon).build_launch_plan(&s_meas).unwrap().args;
    assert_eq!(s_meas_args[0], "run");
    assert!(s_meas_args.iter().any(|a| a == "--execute"));

    // JAXE enables present stall watch.
    let j_ctx = sample_ctx(dir.path().join("jaxe/jaxe.exe"), dir.path().join("jrun"), RunPhase::MeasuredFlight);
    assert!(adapter_for_family(PortFamily::Jaxe).build_launch_plan(&j_ctx).unwrap().enable_present_stall_watch);

    // Stock mothercore on RDNA 4 warns about PR #3699.
    let mut mc_ctx = sample_ctx(dir.path().join("mc/mothercore.exe"), dir.path().join("mcrun"), RunPhase::MeasuredFlight);
    mc_ctx.rdna4_host = true;
    mc_ctx.has_pr3699_fix = false;
    let mc_plan = adapter_for_family(PortFamily::Larp).build_launch_plan(&mc_ctx).unwrap();
    assert!(mc_plan.preflight_issues.iter().any(|i| i.code == "rdna4_missing_pr3699"));

    // Default MeasuredFlight enforces warmup_runs >= 1.
    let venv = build_virage_env(&mc_plan, &mc_ctx);
    assert!(venv.iter().any(|(k, v)| k == "BENCHFLIGHT_WARMUP_RUNS" && v == "1"));
}

#[test]
fn mod_scan_detects_truekeys_stray_dlls_and_leftover_virage() {
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("game");
    let exe_dir = dir.path().join("exe");
    let mods_dir = dir.path().join("mods");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(&mods_dir).unwrap();

    // Small loader DLL with truekeys marker + truekeys.ini + stray mod + leftover virage.dll.
    std::fs::write(game_dir.join("amd_fidelityfx_loader_xbox.dll"), b"xxtruekeys-runtime 0.4.4xx").unwrap();
    std::fs::write(game_dir.join("truekeys.ini"), b"[keys]\n").unwrap();
    std::fs::write(mods_dir.join("trainer.asi"), b"stub").unwrap();
    std::fs::write(exe_dir.join("virage.dll"), b"stub").unwrap();

    let blocked = scan_mods_read_only(&game_dir, &exe_dir, Some(&mods_dir), false);
    assert!(blocked.truekeys_detected);
    assert!(blocked.leftover_virage_dll);
    assert!(blocked.stray_dlls.iter().any(|s| s == "trainer.asi"));
    assert!(blocked.blocking_violation);

    let diag = scan_mods_read_only(&game_dir, &exe_dir, Some(&mods_dir), true);
    assert!(diag.truekeys_detected);
    assert!(!diag.blocking_violation);
}

#[test]
fn mod_scan_detects_vicerpf_fingerprints_and_blocks_official_runs() {
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("game");
    let exe_dir = dir.path().join("exe");
    let mods_dir = exe_dir.join("mods");
    std::fs::create_dir_all(game_dir.join("mods").join("loose")).unwrap();
    std::fs::create_dir_all(mods_dir.join("rpf")).unwrap();
    std::fs::write(exe_dir.join("vicerpf_mods.dll"), b"stub").unwrap();
    std::fs::write(game_dir.join("vicerpf_mods.log"), b"log").unwrap();

    let blocked = scan_mods_read_only(&game_dir, &exe_dir, Some(&mods_dir), false);
    assert!(blocked.vicerpf_detected);
    assert!(blocked.vicerpf_markers.iter().any(|m| m == "vicerpf_mods.dll"));
    assert!(blocked.vicerpf_markers.iter().any(|m| m == "vicerpf_mods.log"));
    assert!(blocked.vicerpf_markers.iter().any(|m| m == "mods/rpf"));
    assert!(blocked.vicerpf_markers.iter().any(|m| m == "mods/loose"));
    assert!(blocked.blocking_violation);

    let diag = scan_mods_read_only(&game_dir, &exe_dir, Some(&mods_dir), true);
    assert!(diag.vicerpf_detected);
    assert!(!diag.blocking_violation);
}

#[test]
fn mod_scan_or_loader_is_warning_only_unless_combined() {
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("game");
    let exe_dir = dir.path().join("exe");
    let mods_dir = dir.path().join("mods");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(&mods_dir).unwrap();
    std::fs::write(mods_dir.join("or_loader.dll"), b"stub").unwrap();

    let lone = scan_mods_read_only(&game_dir, &exe_dir, Some(&mods_dir), false);
    assert!(lone.or_loader_detected);
    assert!(lone.or_loader_markers.iter().any(|m| m == "or_loader.dll"));
    assert!(!lone.blocking_violation, "lone or_loader must not block");
    assert!(!lone.stray_dlls.iter().any(|s| s == "or_loader.dll"));

    std::fs::write(mods_dir.join("trainer.asi"), b"stub").unwrap();
    let combined = scan_mods_read_only(&game_dir, &exe_dir, Some(&mods_dir), false);
    assert!(combined.or_loader_detected);
    assert!(combined.blocking_violation, "stray mod blocks the combined run");

    let clean = tempfile::tempdir().unwrap();
    let empty_game = clean.path().join("game");
    let empty_exe = clean.path().join("exe");
    std::fs::create_dir_all(&empty_game).unwrap();
    std::fs::create_dir_all(&empty_exe).unwrap();
    let report = scan_mods_read_only(&empty_game, &empty_exe, None, false);
    assert!(!report.vicerpf_detected);
    assert!(!report.or_loader_detected);
    assert!(!report.blocking_violation);
}

#[test]
fn virage_pin_validates_and_refuses_cross_version_or_track() {
    let pin = ViragePin {
        version: "0.7.2".to_string(),
        zip_sha256: "aa".repeat(32),
        dll_sha256: "bb".repeat(32),
        runner_sha256: "cc".repeat(32),
        track_sha256: "dd".repeat(32),
    };
    pin.validate().unwrap();
    pin.check_compatible_with(&pin.clone()).unwrap();

    let upper = ViragePin {
        zip_sha256: "AA".repeat(32),
        ..pin.clone()
    };
    upper.check_compatible_with(&pin).unwrap();

    let other_version = ViragePin {
        version: "dev-v1".to_string(),
        ..pin.clone()
    };
    assert!(matches!(
        pin.check_compatible_with(&other_version),
        Err(ViragePinError::VersionMismatch { .. })
    ));

    let other_track = ViragePin {
        track_sha256: "ee".repeat(32),
        ..pin.clone()
    };
    assert!(matches!(
        pin.check_compatible_with(&other_track),
        Err(ViragePinError::HashMismatch { field: "track_sha256", .. })
    ));

    let bad = ViragePin {
        dll_sha256: "nope".to_string(),
        ..pin.clone()
    };
    assert!(matches!(
        bad.validate(),
        Err(ViragePinError::InvalidSha256 { field: "dll_sha256", .. })
    ));
}

#[test]
fn virage_slice_marker_hygiene_and_run_json_parser() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("virage-loaded.txt");
    std::fs::write(&marker, b"stale").unwrap();
    assert!(clear_stale_marker(dir.path()).unwrap());
    assert!(!clear_stale_marker(dir.path()).unwrap());

    let log_path = dir.path().join("BenchFlight.log");
    let old_prefix = "[0.000] INFO old session\n";
    let new_slice = concat!(
        "[     0.560] INFO  boot (entry_gate): gate set on the title's entry point\n",
        "[     1.792] INFO  boot (entry_gate): VIrage direct boot applied 11 patch(es): front-end skipped\n",
        "[    25.175] INFO  start-up: the world is visible; ending the title's start-up scripts\n",
        "[    39.430] WARN  background before run_01: ELEVATED_BACKGROUND_LOAD (background_cpu_avg=5.9%)\n",
        "[    39.430] INFO  settings before run_01: 1080p | Render 1280x720 | Base:S | RT:Low | Hair:Medium | MB:On | FG:? | cfg#6e7c7f2f126d\n",
        "[    39.430] WARN  run_01: first flight of this game process: caches start cold\n",
        "[    39.430] INFO  run_01 started (hook calls so far: 222 camera commits, 222 script ticks)\n",
    );
    std::fs::write(&log_path, format!("{old_prefix}{new_slice}")).unwrap();
    let offset = old_prefix.len() as u64;
    assert_eq!(log_byte_offset(&log_path), (old_prefix.len() + new_slice.len()) as u64);
    let sliced = slice_benchflight_log(&log_path, offset).unwrap();
    let summary = parse_benchflight_slice(&sliced);
    assert_eq!(summary.boot_verdict, Some(BootVerdict::DirectBootPatched { patch_count: 11 }));
    assert!(summary.world_active);
    assert_eq!(summary.world_visible_slice_s, Some(25.175));
    assert_eq!(summary.background_verdict.as_deref(), Some("ELEVATED_BACKGROUND_LOAD"));
    assert_eq!(summary.background_cpu_avg_pct, Some(5.9));
    assert!(summary.first_flight_cold_warning);
    assert!(summary.run_started);

    let run_json = r#"{
        "avg_fps": 26.966,
        "low_1pct_avg_fps": 3.459,
        "p50_ms": 33.451,
        "p95_ms": 40.626,
        "p99_ms": 155.369,
        "frames": 809,
        "valid": true,
        "suspected_cold_cache": false,
        "is_warmup_run": false,
        "settings": { "label": "1080p | Base:S", "fingerprint_short": "cfg#6e7c7f2f126d" },
        "port_settings": { "source": "unknown", "port": null, "version": null, "commit": null, "settings": {}, "info": {}, "fingerprint": null }
    }"#;
    let parsed = parse_virage_run_json(run_json).unwrap();
    assert_eq!(parsed.frames, Some(809));
    assert!(parsed.valid);
    assert_eq!(parsed.settings_fingerprint_short.as_deref(), Some("cfg#6e7c7f2f126d"));
}

#[test]
fn presentmon_csv_parsing_wedge_detection_stray_filter_and_fg_privacy() {
    let args = build_presentmon_args("mothercore.exe", &PathBuf::from("out.csv"), 420);
    assert!(args.contains(&"-process_name".to_string()));
    assert!(args.contains(&"420".to_string()));

    let csv = "\
Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,TimeInMs,MsBetweenSimulationStart,MsBetweenPresents,MsBetweenDisplayChange
mothercore.exe,23296,0x1,DXGI,0,512,0,Composed: Flip,100.0,NA,33.3,33.4
mothercore.exe,23296,0x1,DXGI,0,512,0,Composed: Flip,133.4,NA,33.4,58.6
mothercore.exe,23296,0x1,DXGI,0,512,0,Composed: Flip,15200.0,NA,15066.6,NA
";
    let cap = parse_presentmon_csv(
        PathBuf::from("presentmon.csv"),
        csv,
        None,
        10_000.0,
        0.0,
        "ELEVATED_BACKGROUND_LOAD",
    );
    assert_eq!(cap.row_count, 3);
    assert_eq!(cap.present_modes.get("Composed: Flip").copied(), Some(3));
    assert_eq!(cap.ms_between_display_change.count, 2);
    assert!(cap.display_change_stratified);
    assert!(cap.present_stall_detected);

    // Stray filter uses exact match, never touching PresentMonService.exe.
    let running = vec![
        (5256, "PresentMonService.exe".to_string()),
        (9001, "PresentMon.exe".to_string()),
        (9002, "mothercore.exe".to_string()),
    ];
    let strays = filter_stray_names(&running, &["presentmon.exe", "mothercore.exe"]);
    assert_eq!(strays.len(), 2);
    assert!(strays.iter().all(|(_, n)| n != "PresentMonService.exe"));

    let samples = [
        FocusSample { t_secs: 0.0, hwnd: 1, pid: 100, is_game_fg: false },
        FocusSample { t_secs: 2.0, hwnd: 2, pid: 200, is_game_fg: true },
    ];
    assert!((compute_effective_fg_ratio(&samples) - 0.5).abs() < 1e-6);
}
