// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::telemetry::{DirtyParityManifest, PcInfo};
use parity_auditor::{
    audit_parity, check_declared_hashes, check_declared_mod_files, classify_missing_artifacts,
    extract_settings_from_run_json, findings_from_scan_evidence, format_receipt_markdown,
    mod_contamination_to_lossy_shortcuts, pack_dirty_parity_7z, parse_readback_line,
    parser_for_family, sha256_hex, write_ini_overrides, write_toml_overrides,
    ArtifactAbsenceCause, AuditInput, ConsoleParityProfile, ModContaminationKind,
    ModContaminationSeverity, ModScanEvidence, ParserInput,
};
use serde_json::json;
use sevenz_rust2::{ArchiveReader, Password};
use std::collections::BTreeMap;
use std::io::Cursor;

#[test]
fn all_seven_named_parsers_extract_real_stage_b_counters_and_keep_g2_hold() {
    let mc_log = concat!(
        "readback #1: resolution=1920x1080 frame_rate=30 rt_directional_shadows=low\n",
        "2026-12-19T04:06:23Z INFO mothercore_gpu::host: 24.8 fps, 40.4 ms/frame (0.4 ms preparing: copies 0.0 ms 0.0 MB; 0.0 ms on the GPU; 0.0 ms copying back 0.0 MB), 1 draws/frame; dropped per frame: 0 without a host pipeline (17759 being made), 0 indirect executions\n",
        "2026-12-19T04:06:23Z INFO mothercore_gpu::host: 10 s: 10.6 s, 247 frames, 23.3 fps, 1 draws/frame; not_ready_skips=0 (since start 0), 0 pipelines being made\n",
        "2026-12-19T04:06:33Z INFO mothercore_gpu::rt: RT: 10 s: builds=1543, updates=10, tlas=895, rehydrates=0, copies=0, updates_without_source=0, copies_without_source=0, freed=0, no_buffer=0, not_our_list=0, refused=0, instance_misses=4, dispatches_dropped_not_ready=0\n",
    );
    let mc_ev = parser_for_family("mothercore").parse(&ParserInput {
        log_text: mc_log,
        world_active: true,
        port_settings: None,
        env_used: &[],
        present_modes: &["Composed: Flip".into()],
    });
    assert_eq!(mc_ev.parser_id, "mothercore-rt-v1");
    assert_eq!(mc_ev.g2_display_status, "hold");
    assert_eq!(mc_ev.g2_raw_counters["peak_builds"], json!(1543));
    assert_eq!(mc_ev.g2_raw_counters["peak_tlas"], json!(895));
    assert_eq!(mc_ev.g2_raw_counters["sum_instance_misses"], json!(4));
    assert_eq!(mc_ev.g2_raw_counters["sum_dispatches_dropped_not_ready"], json!(0));
    assert_eq!(mc_ev.readback_stats["readback_cfg_lines"], json!(1));

    // JAXE `"waiting for the GPU"` wording in larp-host-v1.
    let jaxe_log = "30.0 fps, 33.3 ms/frame (0.1 ms preparing: copies 0.0 ms 0.0 MB; 0.0 ms waiting for the GPU; 0.0 ms copying back 0.0 MB), 1 draws/frame; dropped per frame: 0 without a host pipeline (45938 being made), 0 indirect executions";
    let jaxe_ev = parser_for_family("jaxe").parse(&ParserInput {
        log_text: jaxe_log,
        world_active: false,
        port_settings: None,
        env_used: &[("LARP_SHADER_LOOP_LIMIT".into(), "256".into())],
        present_modes: &[],
    });
    assert_eq!(jaxe_ev.parser_id, "larp-host-v1");
    assert_eq!(jaxe_ev.g2_display_status, "hold");
    assert_eq!(jaxe_ev.readback_stats["gpu_field_wording"], json!("waiting for the GPU"));
    assert_eq!(jaxe_ev.readback_stats["queue_making_last"], json!(45938));
    assert_eq!(jaxe_ev.g2_raw_counters["world_active"], json!(false));

    // Classic Victory pipe line + BVH fail count.
    let vic_log = "30.1 fps | 33.2ms (prep 4.1ms, gpu 12.0ms, present 0.5ms, idle 16.0ms, thin 0.2ms, readback 0.4ms) | focused=true | draws=420\nreadback 0.4ms 8.2MB\nVICTORY_BVH_PROBE g_mem_bvh_alloc_fail_count_q=2 fg4_offered";
    let vic_ev = parser_for_family("revive").parse(&ParserInput {
        log_text: vic_log,
        world_active: true,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
    });
    assert_eq!(vic_ev.parser_id, "victory-present-v1");
    assert_eq!(vic_ev.g2_display_status, "hold");
    assert_eq!(vic_ev.g2_raw_counters["g_mem_bvh_alloc_fail_count_q"], json!(2));
    assert_eq!(vic_ev.readback_stats["readback_mb_last"], json!(8.2));
    assert!(vic_ev.g3_fg_state.contains("fg4_offered"));

    // Mandy.
    let mandy_ev = parser_for_family("mandy").parse(&ParserInput {
        log_text: "25694 shaders translated\n94947 pipelines queued\nLEONIDA_OPT_RT_COUNTERS_CARD LEONIDA_LOOP_REPORT",
        world_active: false,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
    });
    assert_eq!(mandy_ev.parser_id, "mandy-leonida-v1");
    assert_eq!(mandy_ev.g2_display_status, "hold");
    assert_eq!(mandy_ev.readback_stats["pipelines_queued"], json!(94947));

    // LARP Neo.
    let neo_ev = parser_for_family("larpcity-neo").parse(&ParserInput {
        log_text: "LARP_NEO_RT_COUNTS_ON_CARD\nLARP_NEO_PIPELINES_AHEAD unset",
        world_active: false,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
    });
    assert_eq!(neo_ev.parser_id, "larp-neo-v1");
    assert_eq!(neo_ev.g2_display_status, "hold");
    assert_eq!(neo_ev.g2_raw_counters["LARP_NEO_RT_COUNTS_ON_CARD"], json!(true));

    // XEL mesh census 4096 + readback waits.
    let xel_ev = parser_for_family("xel").parse(&ParserInput {
        log_text: "BVH prebuild done\npassed=12 zero_barrier=3 branches=4 in_loop_agreed=10 cap_agreed=10\nreadback wait 1.5 ms hold 0.4 ms released wait 0.3 ms reacquire 0.2 ms",
        world_active: true,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
    });
    assert_eq!(xel_ev.parser_id, "xel-census-v1");
    assert_eq!(xel_ev.g2_display_status, "hold");
    assert_eq!(xel_ev.g4_mesh_loop_counters["mesh_loop_cap"], json!(4096));
    assert_eq!(xel_ev.g4_mesh_loop_counters["passed"], json!(12));
    assert_eq!(xel_ev.readback_stats["readback_wait_ms"], json!(1.5));

    // Vesper telemetry summary.
    let vesper_log = "MODE: Play | CONSOLE: series-x | OUTPUT: 2560x1440 | HW_BVH: true | EXIT_CODE: 0\nVESPER_PORT_RT=1 VESPER_MESH_LAUNCH=1 VESPER_PARALLEL_READBACK=1 dropped_pso=5";
    let vesper_ev = parser_for_family("vesper").parse(&ParserInput {
        log_text: vesper_log,
        world_active: true,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
    });
    assert_eq!(vesper_ev.parser_id, "vesper-telemetry-v1");
    assert_eq!(vesper_ev.g2_display_status, "hold");
    assert_eq!(vesper_ev.g2_raw_counters["output"], json!("2560x1440"));
    assert_eq!(vesper_ev.g2_raw_counters["dropped_pso"], json!(5));
}

#[test]
fn enforcer_readback_ini_toml_lossy_shortcuts_and_absence_classification() {
    let rb = parse_readback_line("readback #1: resolution=1920x1080 frame_rate=30 rt_local_shadows=low");
    assert_eq!(rb.get("resolution").map(String::as_str), Some("1920x1080"));
    assert_eq!(rb.get("rt_local_shadows").map(String::as_str), Some("low"));

    let run_val = json!({
        "settings": {
            "changed_during_run": ["taa"],
            "start": { "base_profile": "Series S", "applied": { "output": "1920 1080" } }
        },
        "frame_generation": { "enabled": true },
        "upscalers": { "active": "fsr3" }
    });
    let (actual, changed) = extract_settings_from_run_json(&run_val);
    assert_eq!(actual.get("output").map(String::as_str), Some("1920x1080"));
    assert_eq!(actual.get("upscaler").map(String::as_str), Some("fsr3"));
    assert_eq!(changed, vec!["taa"]);

    let mut unconf = BTreeMap::new();
    unconf.insert("rt_enabled".to_string(), "port lacks RT toggle".to_string());
    let receipt = audit_parity(&AuditInput {
        family_slug: "mothercore",
        profile: ConsoleParityProfile::SeriesS1080p,
        actual_settings: &actual,
        unconfigurable_reasons: &unconf,
        changed_during_run: &changed,
        log_text: "device removed 0x887A0006",
        world_active: true,
        port_settings: None,
        env_used: &[("LARP_DROP_UNBUILT_RT".into(), "1".into())],
        present_modes: &["Composed: Flip".into()],
        effective_fg_ratio: 0.0,
    });
    assert!(!receipt.parity_ok);
    assert_eq!(receipt.gate_evidence.g2_display_status, "hold");
    assert!(receipt.mismatches.iter().any(|m| m.setting_key == "rt_enabled" && !m.configurable));
    assert!(receipt.lossy_shortcuts.iter().any(|s| s.code == "forced_upscaler"));
    assert!(receipt.lossy_shortcuts.iter().any(|s| s.code == "forced_framegen"));
    assert!(receipt.lossy_shortcuts.iter().any(|s| s.code == "drop_unbuilt_rt_active"));
    assert!(receipt.lossy_shortcuts.iter().any(|s| s.code == "rdna4_empty_tlas_crash"));

    let md = format_receipt_markdown(&receipt, Some(ArtifactAbsenceCause::Rdna4DeviceRemoved));
    assert!(md.contains("DIRTY / MISMATCH"));
    assert!(md.contains("rdna4_device_removed"));

    assert_eq!(
        classify_missing_artifacts("0x887A0006 device removed", "", None, false, None, true),
        ArtifactAbsenceCause::Rdna4DeviceRemoved
    );
    assert_eq!(
        classify_missing_artifacts("", "", None, true, Some(1), true),
        ArtifactAbsenceCause::PresentWedge
    );
    assert_eq!(
        classify_missing_artifacts("57069 being made", "waiting for a live world", Some("STATE menu"), false, Some(1), true),
        ArtifactAbsenceCause::MenuStall
    );
    assert_eq!(
        classify_missing_artifacts("missing LARP_SHADER_REPLACE", "", None, false, Some(1), false),
        ArtifactAbsenceCause::VendorPackaging
    );

    let dir = tempfile::tempdir().unwrap();
    let ini = dir.path().join("options.ini");
    std::fs::write(&ini, "[Graphics]\nWidth=1280\n").unwrap();
    let mut kv = BTreeMap::new();
    kv.insert("Width".into(), "1920".into());
    kv.insert("Height".into(), "1080".into());
    write_ini_overrides(&ini, "Graphics", &kv).unwrap();
    let ini_out = std::fs::read_to_string(&ini).unwrap();
    assert!(ini_out.contains("Width=1920") && ini_out.contains("Height=1080"));

    let toml_path = dir.path().join("config.toml");
    let mut tkv = BTreeMap::new();
    tkv.insert("hw_rt".into(), "true".into());
    tkv.insert("width".into(), "3840".into());
    write_toml_overrides(&toml_path, &tkv).unwrap();
    let toml_out = std::fs::read_to_string(&toml_path).unwrap();
    assert!(toml_out.contains("hw_rt = true") && toml_out.contains("width = 3840"));
}

#[test]
fn scan_evidence_becomes_blocking_findings_and_or_loader_warning() {
    let evidence = ModScanEvidence {
        vicerpf_detected: true,
        vicerpf_markers: vec!["vicerpf_mods.dll".to_string(), "mods/rpf".to_string()],
        or_loader_detected: true,
        or_loader_markers: vec!["or_loader.dll".to_string()],
        stray_dlls: vec!["trainer.asi".to_string()],
        ..Default::default()
    };
    let findings = findings_from_scan_evidence(&evidence);
    let vicerpf = findings
        .iter()
        .find(|f| f.kind == ModContaminationKind::VicerpfModloader)
        .expect("vicerpf finding");
    assert_eq!(vicerpf.code, "vicerpf_modloader_detected");
    assert_eq!(vicerpf.severity, ModContaminationSeverity::Blocking);
    assert!(vicerpf.evidence.contains("vicerpf_mods.dll"));

    let or_loader = findings
        .iter()
        .find(|f| f.kind == ModContaminationKind::OrLoaderCollisionRisk)
        .expect("or_loader finding");
    assert_eq!(or_loader.code, "or_loader_collision_risk");
    assert_eq!(or_loader.severity, ModContaminationSeverity::Warning);

    assert!(findings
        .iter()
        .any(|f| f.kind == ModContaminationKind::StrayDll && f.evidence == "trainer.asi"));

    let shortcuts = mod_contamination_to_lossy_shortcuts(&findings);
    assert!(shortcuts.iter().any(|s| s.code == "vicerpf_modloader_detected"));
    assert!(shortcuts.iter().any(|s| s.code == "or_loader_collision_risk"));

    let clean = findings_from_scan_evidence(&ModScanEvidence::default());
    assert!(clean.is_empty());
}

#[test]
fn declared_mod_hash_mismatch_and_missing_file_are_findings() {
    use activity_core::mod_manifest::parse_mod_manifest_bytes;

    let entry_bytes = b"tweaks-entry-bytes";
    let good_sha = sha256_hex(entry_bytes);
    let manifest_json = format!(
        r##"{{
        "id": "tweaks",
        "version": "1.0",
        "framework": {{"name": "scripthook-vi"}},
        "entry": "tweaks.asi",
        "sha256": "{good_sha}"
    }}"##
    );
    let manifest = parse_mod_manifest_bytes(manifest_json.as_bytes()).unwrap();

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tweaks.asi"), entry_bytes).unwrap();
    assert!(check_declared_mod_files(std::slice::from_ref(&manifest), dir.path()).is_empty());

    std::fs::write(dir.path().join("tweaks.asi"), b"tampered-bytes").unwrap();
    let findings = check_declared_mod_files(std::slice::from_ref(&manifest), dir.path());
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, ModContaminationKind::DeclaredHashMismatch);
    assert_eq!(findings[0].code, "declared_mod_hash_mismatch");
    assert_eq!(findings[0].severity, ModContaminationSeverity::Blocking);
    assert_eq!(findings[0].mod_id.as_deref(), Some("tweaks"));
    assert!(findings[0].evidence.contains(&good_sha));

    let missing = check_declared_hashes(&[manifest], &BTreeMap::new());
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].kind, ModContaminationKind::DeclaredFileMissing);
    assert_eq!(missing[0].code, "declared_mod_missing");
}

#[test]
fn dirty_parity_pack_scrubs_writes_solid_7z_and_never_creates_ready_marker() {
    let dir = tempfile::tempdir().unwrap();
    let dirty_dir = dir.path().join("dirty");
    let receipt = audit_parity(&AuditInput {
        family_slug: "mothercore",
        profile: ConsoleParityProfile::SeriesS1080p,
        actual_settings: &BTreeMap::new(),
        unconfigurable_reasons: &BTreeMap::new(),
        changed_during_run: &[],
        log_text: "",
        world_active: false,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
        effective_fg_ratio: 0.0,
    });
    let manifest = DirtyParityManifest::new(
        "AV-1234",
        "S",
        "mothercore",
        false,
        Some(1),
        "output mismatch",
        receipt,
        PcInfo {
            gpu: "AMD Radeon RX 9070 XT".into(),
            vram_mb: 16191,
            ..Default::default()
        },
        1700000000,
    );
    let dirty_log = br"path C:\Users\PrivateUser\bench\run.log mail secret@example.com fps=24.5";
    let res = pack_dirty_parity_7z(
        &dirty_dir,
        &manifest,
        &[("logs/port.log", dirty_log.as_ref())],
        &["PrivateUser".to_string()],
    )
    .unwrap();

    assert_eq!(
        res.archive_path.file_name().and_then(|n| n.to_str()),
        Some("AV-1234_S_DIRTY-PARITY.7z")
    );
    assert!(res.archive_path.exists());
    // Ensure NO `.ready` marker exists anywhere in dirty_dir.
    for entry in std::fs::read_dir(&dirty_dir).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        assert!(!name.ends_with(".ready"), "unexpected .ready file: {name}");
    }

    // Verify inner manifest.json and scrubbed port.log.
    let raw = std::fs::read(&res.archive_path).unwrap();
    let mut reader = ArchiveReader::new(Cursor::new(raw), Password::empty()).unwrap();
    let mut got_manifest = None;
    let mut got_log = None;
    reader
        .for_each_entries(|entry, data| {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(data, &mut buf)?;
            let text = String::from_utf8_lossy(&buf).into_owned();
            if entry.name() == "manifest.json" {
                got_manifest = Some(text);
            } else if entry.name() == "logs/port.log" {
                got_log = Some(text);
            }
            Ok(true)
        })
        .unwrap();

    let m_json: serde_json::Value = serde_json::from_str(&got_manifest.unwrap()).unwrap();
    assert_eq!(m_json["status"], "incomplete_dirty");
    assert_eq!(m_json["publishable"], false);
    assert_eq!(m_json["counts_toward_quota"], true);
    assert_eq!(m_json["counts_toward_coverage"], false);

    let log_text = got_log.unwrap();
    assert!(!log_text.contains("PrivateUser"));
    assert!(!log_text.contains("secret@example.com"));
    assert!(log_text.contains("fps=24.5"));
}

#[test]
fn mothercore_parser_emits_canonical_counter_names_and_keeps_legacy_keys() {
    use activity_core::telemetry::MothercoreRtEquivalence;

    // Two RT windows chosen so sums and maxima differ, proving the
    // canonical *_max keys carry maxima rather than the legacy sums.
    let log = concat!(
        "INFO mothercore_gpu::rt: RT: 10 s: builds=100, updates=10, tlas=50, refused=0, instance_misses=4, dispatches_dropped_not_ready=2, updates_without_source=3, copies_without_source=1, title_failed_allocations=5\n",
        "INFO mothercore_gpu::rt: RT: 10 s: builds=200, updates=20, tlas=60, refused=1, instance_misses=1, dispatches_dropped_not_ready=0, updates_without_source=0, copies_without_source=0, title_failed_allocations=0\n",
    );
    let ev = parser_for_family("mothercore").parse(&ParserInput {
        log_text: log,
        world_active: true,
        port_settings: None,
        env_used: &[],
        present_modes: &[],
    });
    assert_eq!(ev.parser_id, "mothercore-rt-v1");
    assert_eq!(ev.g2_display_status, "hold");

    // Legacy keys preserved with their original sum/peak semantics.
    assert_eq!(ev.g2_raw_counters["peak_refused"], json!(1));
    assert_eq!(ev.g2_raw_counters["sum_instance_misses"], json!(5));
    assert_eq!(ev.g2_raw_counters["sum_dispatches_dropped_not_ready"], json!(2));

    // Canonical mothercore-rt-v1 names (audit_gates.ps1 equivalence block).
    assert_eq!(ev.g2_raw_counters["updates_without_source_max"], json!(3));
    assert_eq!(ev.g2_raw_counters["copies_without_source_max"], json!(1));
    assert_eq!(
        ev.g2_raw_counters["dispatches_dropped_not_ready_max"],
        json!(2)
    );
    assert_eq!(ev.g2_raw_counters["title_failed_allocations_max"], json!(5));
    assert_eq!(ev.g2_raw_counters["instance_misses_max"], json!(4));
    assert_eq!(ev.g2_raw_counters["refused_bad"], json!(1));

    // The counter map decodes into the typed equivalence view: canonical
    // *_max fields win, legacy sum/peak keys land in extras untouched.
    let counters = serde_json::to_value(&ev.g2_raw_counters).unwrap();
    let equiv = MothercoreRtEquivalence::from_value(&counters).expect("counters decode");
    assert_eq!(equiv.instance_misses_max, 4);
    assert_eq!(equiv.dispatches_dropped_not_ready_max, 2);
    assert_eq!(equiv.updates_without_source_max, 3);
    assert_eq!(equiv.refused_bad, 1);
    assert!(!equiv.is_all_zero());
}
