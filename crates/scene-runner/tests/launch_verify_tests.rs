// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::build_pin::{BuildPin, SaveMigrationState};
use activity_core::mod_manifest::{ModFrameworkRequirement, ModManifest};
use scene_runner::{
    adapter_for_family, evaluate_build_pin, scan_mods_read_only, scan_mods_with_manifests,
    sha256_file, verify_declared_mod_manifests, BuildPinVerificationStatus, ConsoleProfile,
    DeclaredModManifest, PortFamily, RunContext, RunPhase, RunnerError,
};
use std::path::{Path, PathBuf};

fn sample_ctx(exe: PathBuf, game_exe: PathBuf, run_dir: PathBuf) -> RunContext {
    RunContext {
        exe_path: exe,
        game_exe,
        metrics_dir: run_dir.join("metrics"),
        series_dir: run_dir.join("series"),
        route_path: run_dir.join("routes/city_30s_smoke.flight"),
        run_dir,
        console: ConsoleProfile::SeriesS,
        phase: RunPhase::MeasuredFlight,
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
        inherited_env: vec![("PATH".into(), r"C:\Windows".into())],
    }
}

fn pin(expected: String, actual: Option<String>) -> BuildPin {
    BuildPin::new(
        "test-runtime",
        "https://example.invalid/runtime.zip",
        expected,
        actual,
        SaveMigrationState::Unknown,
    )
}

fn manifest(id: &str, entry: &str, sha256: &str) -> ModManifest {
    ModManifest {
        schema_version: 1,
        id: id.to_string(),
        version: "1.0.0".to_string(),
        framework: ModFrameworkRequirement {
            name: "TestFramework".to_string(),
            version: None,
        },
        builds: Vec::new(),
        entry: entry.to_string(),
        sha256: sha256.to_string(),
        needs: Vec::new(),
    }
}

fn write_mod_json(dir: &Path, id: &str, entry: &str, sha256: &str) {
    let json = format!(
        "{{\"id\":\"{id}\",\"version\":\"1.0.0\",\"framework\":\"TestFramework\",\
         \"entry\":\"{entry}\",\"sha256\":\"{sha256}\"}}"
    );
    std::fs::write(dir.join("mod.json"), json).unwrap();
}

struct Layout {
    game_dir: PathBuf,
    exe_dir: PathBuf,
    mods_dir: PathBuf,
    exe: PathBuf,
    run_dir: PathBuf,
}

fn layout(root: &Path) -> Layout {
    let game_dir = root.join("game");
    let exe_dir = root.join("exe");
    let mods_dir = root.join("mods");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(&mods_dir).unwrap();
    Layout {
        exe: exe_dir.join("larp.exe"),
        game_dir,
        exe_dir,
        mods_dir,
        run_dir: root.join("run"),
    }
}

fn ctx_for(l: &Layout) -> RunContext {
    let mut ctx = sample_ctx(
        l.exe.clone(),
        l.game_dir.join("game_scarlett_master.exe"),
        l.run_dir.clone(),
    );
    ctx.mods_dir = Some(l.mods_dir.clone());
    ctx
}

#[test]
fn pin_match_allows_plan_and_records_verification() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(&l.exe, b"runtime exe bytes v1").unwrap();
    let actual = sha256_file(&l.exe).unwrap();

    // No pre-populated actual: the hash computed from disk is the actual.
    let mut ctx = ctx_for(&l);
    ctx.build_pin = Some(pin(actual.clone(), None));
    let plan = adapter_for_family(PortFamily::Larp)
        .build_launch_plan(&ctx)
        .unwrap();
    let verification = plan.build_pin_verification.expect("pin recorded on plan");
    assert_eq!(verification.status, BuildPinVerificationStatus::Verified);
    assert_eq!(verification.actual_sha256.as_deref(), Some(actual.as_str()));
    assert_eq!(verification.expected_sha256, actual);
    assert_eq!(verification.exe_path, l.exe);

    // Pre-populated actual that agrees with disk and expected also passes.
    let mut ctx = ctx_for(&l);
    ctx.build_pin = Some(pin(actual.clone(), Some(actual.clone())));
    let plan = adapter_for_family(PortFamily::Xel)
        .build_launch_plan(&ctx)
        .unwrap();
    assert_eq!(
        plan.build_pin_verification.unwrap().status,
        BuildPinVerificationStatus::Verified
    );
}

#[test]
fn pin_mismatch_refuses_plan() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(&l.exe, b"runtime exe bytes v1").unwrap();
    let other = sha256_file(&l.exe).unwrap().replace('a', "b");
    let expected = if other == sha256_file(&l.exe).unwrap() {
        "00".repeat(32)
    } else {
        other
    };

    let eval = evaluate_build_pin(&l.exe, &pin(expected.clone(), None));
    assert_eq!(eval.status, BuildPinVerificationStatus::Mismatch);
    assert_eq!(eval.expected_sha256, expected);
    assert!(eval.actual_sha256.is_some());

    let mut ctx = ctx_for(&l);
    ctx.build_pin = Some(pin(expected, None));
    let err = adapter_for_family(PortFamily::Larp)
        .build_launch_plan(&ctx)
        .unwrap_err();
    assert!(
        matches!(err, RunnerError::BuildPinMismatch(_)),
        "err={err:?}"
    );
}

#[test]
fn pin_missing_actual_exe_refuses_plan() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    // exe file deliberately never written.
    let expected = "ab".repeat(32);
    let eval = evaluate_build_pin(&l.exe, &pin(expected.clone(), None));
    assert_eq!(eval.status, BuildPinVerificationStatus::MissingActual);
    assert_eq!(eval.actual_sha256, None);

    let mut ctx = ctx_for(&l);
    ctx.build_pin = Some(pin(expected, None));
    let err = adapter_for_family(PortFamily::Mandy)
        .build_launch_plan(&ctx)
        .unwrap_err();
    assert!(
        matches!(err, RunnerError::BuildPinMismatch(_)),
        "err={err:?}"
    );
}

#[test]
fn pin_claimed_actual_disagreeing_with_disk_refuses_plan() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(&l.exe, b"runtime exe bytes v1").unwrap();
    let disk = sha256_file(&l.exe).unwrap();
    // Expected matches disk, but the pin claim about what was fetched
    // does not: the bytes on disk are not the pinned download.
    let mut ctx = ctx_for(&l);
    ctx.build_pin = Some(pin(disk.clone(), Some("cd".repeat(32))));
    let err = adapter_for_family(PortFamily::Larp)
        .build_launch_plan(&ctx)
        .unwrap_err();
    assert!(
        matches!(err, RunnerError::BuildPinMismatch(_)),
        "err={err:?}"
    );

    let eval = evaluate_build_pin(&l.exe, &pin(disk, Some("cd".repeat(32))));
    assert_eq!(eval.status, BuildPinVerificationStatus::Mismatch);
}

#[test]
fn pin_invalid_expected_refuses_plan() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(&l.exe, b"bytes").unwrap();
    let eval = evaluate_build_pin(&l.exe, &pin("not-hex".to_string(), None));
    assert_eq!(eval.status, BuildPinVerificationStatus::InvalidPin);

    let mut ctx = ctx_for(&l);
    ctx.build_pin = Some(pin("not-hex".to_string(), None));
    let err = adapter_for_family(PortFamily::Larp)
        .build_launch_plan(&ctx)
        .unwrap_err();
    assert!(
        matches!(err, RunnerError::BuildPinMismatch(_)),
        "err={err:?}"
    );
}

#[test]
fn no_pin_plan_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    // No exe file and no pin: exactly the pre-pin behavior.
    let ctx = ctx_for(&l);
    let plan = adapter_for_family(PortFamily::Larp)
        .build_launch_plan(&ctx)
        .unwrap();
    assert_eq!(plan.build_pin_verification, None);
    let json = serde_json::to_string(&plan).unwrap();
    assert!(
        !json.contains("build_pin_verification"),
        "default plan shape must not grow a pin field: {json}"
    );
}

#[test]
fn manifest_discovered_match_clears_stray_and_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(l.mods_dir.join("goodmod.dll"), b"declared mod bytes").unwrap();
    let sha = sha256_file(&l.mods_dir.join("goodmod.dll")).unwrap();
    write_mod_json(&l.mods_dir, "good-mod", "goodmod.dll", &sha);

    let ctx = ctx_for(&l);
    let report = adapter_for_family(PortFamily::Larp).scan_mods(&ctx);
    assert_eq!(report.verified_mod_ids, vec!["good-mod".to_string()]);
    assert!(report.mod_manifest_mismatches.is_empty(), "{report:?}");
    assert!(report.undeclared_dlls.is_empty(), "{report:?}");
    assert!(
        !report.stray_dlls.iter().any(|s| s == "goodmod.dll"),
        "verified declared entry must not read as stray: {report:?}"
    );
    assert!(!report.blocking_violation, "{report:?}");
}

#[test]
fn manifest_supplied_without_mod_json_file_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(l.mods_dir.join("supplied.dll"), b"supplied bytes").unwrap();
    let sha = sha256_file(&l.mods_dir.join("supplied.dll")).unwrap();

    let mut ctx = ctx_for(&l);
    ctx.mod_manifests = vec![manifest("supplied-mod", "supplied.dll", &sha)];
    let report = adapter_for_family(PortFamily::Larp).scan_mods(&ctx);
    assert_eq!(report.verified_mod_ids, vec!["supplied-mod".to_string()]);
    assert!(!report.blocking_violation, "{report:?}");
}

#[test]
fn manifest_subdir_discovery_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    let sub = l.mods_dir.join("pack-a");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("packa.dll"), b"pack a bytes").unwrap();
    let sha = sha256_file(&sub.join("packa.dll")).unwrap();
    write_mod_json(&sub, "pack-a", "packa.dll", &sha);

    let ctx = ctx_for(&l);
    let report = adapter_for_family(PortFamily::Larp).scan_mods(&ctx);
    assert_eq!(report.verified_mod_ids, vec!["pack-a".to_string()]);
    assert!(!report.blocking_violation, "{report:?}");
}

#[test]
fn manifest_mismatch_flagged_and_blocks_official_only() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(l.mods_dir.join("tampered.dll"), b"tampered bytes").unwrap();
    write_mod_json(&l.mods_dir, "bad-mod", "tampered.dll", &"ef".repeat(32));

    let ctx = ctx_for(&l);
    let report = adapter_for_family(PortFamily::Larp).scan_mods(&ctx);
    assert!(report.verified_mod_ids.is_empty(), "{report:?}");
    assert_eq!(report.mod_manifest_mismatches.len(), 1, "{report:?}");
    assert!(
        report.mod_manifest_mismatches[0].contains("bad-mod"),
        "{report:?}"
    );
    assert!(report.blocking_violation, "official run must block: {report:?}");
    // A mismatched declared entry is still stray evidence, not cleared.
    assert!(report.stray_dlls.iter().any(|s| s == "tampered.dll"), "{report:?}");
    // It is declared, so it is not undeclared.
    assert!(!report.undeclared_dlls.iter().any(|s| s == "tampered.dll"), "{report:?}");

    let mut diag_ctx = ctx_for(&l);
    diag_ctx.allow_diagnostic_mods = true;
    let diag = adapter_for_family(PortFamily::Larp).scan_mods(&diag_ctx);
    assert_eq!(diag.mod_manifest_mismatches.len(), 1, "{diag:?}");
    assert!(!diag.blocking_violation, "diagnostic run must not block: {diag:?}");
}

#[test]
fn manifest_missing_entry_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    write_mod_json(&l.mods_dir, "ghost-mod", "ghost.dll", &"12".repeat(32));

    let report = scan_mods_with_manifests(
        &l.game_dir,
        &l.exe_dir,
        Some(&l.mods_dir),
        false,
        &[],
    );
    assert_eq!(report.mod_manifest_mismatches.len(), 1, "{report:?}");
    assert!(
        report.mod_manifest_mismatches[0].contains("missing"),
        "{report:?}"
    );
    assert!(report.blocking_violation, "{report:?}");

    // The refusing helper surfaces the same hit as a typed error.
    let decl = DeclaredModManifest {
        base_dir: l.mods_dir.clone(),
        manifest: manifest("ghost-mod", "ghost.dll", &"12".repeat(32)),
    };
    let err = verify_declared_mod_manifests(&[decl], Vec::new(), Some(&l.mods_dir))
        .unwrap_err();
    assert!(
        matches!(err, RunnerError::ModManifestMismatch(_)),
        "err={err:?}"
    );
}

#[test]
fn undeclared_dll_flagged_declared_not() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(l.mods_dir.join("declared.dll"), b"declared bytes").unwrap();
    std::fs::write(l.mods_dir.join("mystery.dll"), b"mystery bytes").unwrap();
    let sha = sha256_file(&l.mods_dir.join("declared.dll")).unwrap();
    write_mod_json(&l.mods_dir, "declared-mod", "declared.dll", &sha);

    let ctx = ctx_for(&l);
    let report = adapter_for_family(PortFamily::Larp).scan_mods(&ctx);
    assert_eq!(report.verified_mod_ids, vec!["declared-mod".to_string()]);
    assert_eq!(report.undeclared_dlls, vec!["mystery.dll".to_string()], "{report:?}");
    assert!(report.stray_dlls.iter().any(|s| s == "mystery.dll"), "{report:?}");
    assert!(!report.stray_dlls.iter().any(|s| s == "declared.dll"), "{report:?}");
    assert!(report.blocking_violation, "{report:?}");
}

#[test]
fn no_manifest_scan_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let l = layout(dir.path());
    std::fs::write(l.mods_dir.join("foo.dll"), b"foo bytes").unwrap();
    std::fs::write(l.mods_dir.join("bar.asi"), b"bar bytes").unwrap();

    let ctx = ctx_for(&l);
    let via_adapter = adapter_for_family(PortFamily::Larp).scan_mods(&ctx);
    let baseline = scan_mods_read_only(
        &l.game_dir,
        &l.exe_dir,
        Some(&l.mods_dir),
        false,
    );
    assert_eq!(via_adapter, baseline);
    assert!(via_adapter.verified_mod_ids.is_empty());
    assert!(via_adapter.mod_manifest_mismatches.is_empty());
    assert!(via_adapter.undeclared_dlls.is_empty());
    assert!(via_adapter.blocking_violation);
}
