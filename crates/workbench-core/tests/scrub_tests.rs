// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::json;
use std::io::{Cursor, Read, Write};
use workbench_core::claims::{expand_assignment, verify_sha256};
use workbench_core::client::Assignment;
use workbench_core::scrub::{
    decode_text_bytes, scan_payload_for_pii, scrub_pc_info, scrub_text, scrub_zip_bytes, ScrubOptions,
};
use workbench_core::settings::Settings;
use workbench_core::telemetry::compute_frame_stats;

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut cursor);
        let opts: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }
    cursor.into_inner()
}

fn read_zip(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut arch = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut out = Vec::new();
    for i in 0..arch.len() {
        let mut e = arch.by_index(i).unwrap();
        let mut buf = Vec::new();
        e.read_to_end(&mut buf).unwrap();
        out.push((e.name().to_string(), buf));
    }
    out
}

#[test]
fn scrubs_windows_path_but_preserves_metrics_and_crash_codes() {
    let input = r#"[2026-01-01] C:\Users\Ari\Documents\bench\run.log fps=119.9 draws=54321 VK_ERROR_OUT_OF_DEVICE_MEMORY 0x887A0005 faulting module game.dll exit=3"#;
    let (out, counts) = scrub_text(input, &[]);
    assert!(out.contains("[folder]"), "out={out}");
    assert!(!out.contains("Ari"), "out={out}");
    assert!(out.contains("119.9") && out.contains("54321"));
    assert!(out.contains("VK_ERROR_OUT_OF_DEVICE_MEMORY"));
    assert!(out.contains("0x887A0005"));
    assert!(out.contains("game.dll"));
    assert!(counts.get("folder_paths").copied().unwrap_or(0) >= 1);
}

#[test]
fn scrubs_posix_path_and_user_env_fields() {
    let input = "/home/ari/games/run.log username=ari computername=PC1 hostname=myhost fps=60";
    let (out, counts) = scrub_text(input, &[]);
    assert!(out.contains("[folder]"), "out={out}");
    assert!(out.contains("username=[user]"), "out={out}");
    assert!(out.contains("computername=[user]"));
    assert!(out.contains("hostname=[user]"));
    assert!(!out.contains("/home/ari"));
    assert!(counts.get("user_fields").copied().unwrap_or(0) >= 3);
}

#[test]
fn scrubs_email_mac_ip_but_keeps_loopback_and_metrics() {
    let input = "contact ari@example.com mac=AA:BB:CC:DD:EE:FF ip=192.168.1.42 loop=127.0.0.1 fps=60 16ms";
    let (out, counts) = scrub_text(input, &[]);
    assert!(!out.contains("ari@example.com"));
    assert!(!out.contains("AA:BB:CC:DD:EE:FF"));
    assert!(!out.contains("192.168.1.42"));
    assert!(out.contains("127.0.0.1"), "loopback preserved: {out}");
    assert!(out.contains("fps=60"));
    assert!(counts.get("emails").copied().unwrap_or(0) >= 1);
    assert!(counts.get("network_ids").copied().unwrap_or(0) >= 2);
}

#[test]
fn scrubs_tokens_webhook_jwt_and_secret_kv() {
    let jwt = "eyJaaaaaaaa.eyJaaaaaaaa.aaaaaaaaaaaa";
    let input = format!(
        "Bearer abcdef123456 password=hunter2 token={jwt} hook=https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrst AKIA1234567890ABCDEF"
    );
    let (out, counts) = scrub_text(&input, &[]);
    assert!(!out.contains("hunter2"), "out={out}");
    assert!(!out.contains(jwt));
    assert!(!out.contains("webhooks/1234"));
    assert!(!out.contains("AKIA1234567890ABCDEF"));
    assert!(!out.contains("abcdef123456"));
    assert!(counts.get("tokens").copied().unwrap_or(0) >= 4, "counts={counts:?}");
}

#[test]
fn scrubs_extra_names() {
    let (out, counts) = scrub_text("hello Ari and ari again, fps=60", &["Ari".to_string()]);
    assert!(!out.to_lowercase().contains("ari"), "out={out}");
    assert!(counts.get("user_fields").copied().unwrap_or(0) >= 2);
}

#[test]
fn already_scrubbed_placeholders_are_clean() {
    let (out, counts) = scrub_text("username=[user] password=[redacted] path=[folder] fps=60", &[]);
    assert!(out.contains("username=[user]"));
    assert!(counts.is_empty(), "placeholders are not raw PII: {counts:?}");
    let clean = json!({"files": {"a.log": "username=[user] fps=60"}});
    assert!(scan_payload_for_pii(&clean, &[]).is_empty());
}

#[test]
fn utf16le_with_bom_decodes_and_scrubs() {
    let text = r"C:\Users\Ari\run.log fps=60";
    let mut bytes: Vec<u8> = vec![0xff, 0xfe];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let decoded = decode_text_bytes(&bytes);
    assert_eq!(decoded, text);
    let (out, _) = scrub_text(&decoded, &[]);
    assert!(out.contains("[folder]") && !out.contains("Ari"));
}

#[test]
fn utf16le_no_bom_heuristic_and_utf16be() {
    let text = "hello /home/ari/run.log world this is a longer log line with numbers 12345";
    let le: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(decode_text_bytes(&le), text);
    let be: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    assert_eq!(decode_text_bytes(&be), text);
}

#[test]
fn pc_info_private_keys_dropped_hardware_preserved() {
    let info = json!({
        "gpu": "NVIDIA GeForce RTX 4070",
        "cpu": "AMD Ryzen 7 7800X3D",
        "ram_mb": 32768,
        "vram_mb": 12282,
        "os": "Windows 11 Pro 26100",
        "username": "Ari",
        "hostname": "MYPC",
        "serialNumber": "SN123456",
        "mac_address": "AA:BB:CC:DD:EE:FF",
        "ip": "192.168.1.42",
        "userDomain": "HOME",
        "nested": {"username": "Ari", "gpu": "kept"}
    });
    let (cleaned, counts) = scrub_pc_info(&info, &[]);
    assert_eq!(cleaned["gpu"], "NVIDIA GeForce RTX 4070");
    assert_eq!(cleaned["ram_mb"], 32768);
    assert_eq!(cleaned["nested"]["gpu"], "kept");
    for k in ["username", "hostname", "serialNumber", "mac_address", "ip", "userDomain"] {
        assert!(cleaned.get(k).is_none(), "{k} should be dropped: {cleaned}");
    }
    assert!(cleaned["nested"].get("username").is_none());
    assert!(counts.get("user_fields").copied().unwrap_or(0) >= 5);
}

#[test]
fn scan_payload_gate_clean_vs_dirty() {
    let clean = json!({"pc_info": {"gpu": "RTX 4070", "os": "Windows 11"}, "payload": {"files": {"a.log": "fps=60 [folder] [user]"}}});
    assert!(scan_payload_for_pii(&clean, &[]).is_empty(), "clean should scan empty: {:?}", scan_payload_for_pii(&clean, &[]));

    let dirty = json!({"payload": {"files": {"a.log": "mail ari@example.com from C:\\Users\\Ari\\x"}}});
    let findings = scan_payload_for_pii(&dirty, &[]);
    assert!(!findings.is_empty());
    assert!(findings.get("emails").copied().unwrap_or(0) >= 1);

    let private_key = json!({"pc_info": {"gpu": "X", "username": "Ari"}});
    let f2 = scan_payload_for_pii(&private_key, &[]);
    assert!(f2.get("user_fields").copied().unwrap_or(0) >= 1);
}

#[test]
fn zip_scrub_strips_dumps_and_screenshots_by_default() {
    let inner = make_zip(&[("logs/run.log", br"C:\Users\Ari\run.log VK_ERROR_OUT_OF_DEVICE_MEMORY fps=90".as_ref())]);
    let _ = inner;
    let zip_bytes = make_zip(&[
        ("logs/run.log", br"C:\Users\Ari\run.log VK_ERROR_OUT_OF_DEVICE_MEMORY fps=90 username=ari".as_ref()),
        ("pc-info.json", br#"{"gpu":"RTX 4070","username":"Ari","serial":"SN1","os":"Windows 11"}"#.as_ref()),
        ("crash.dmp", b"dump-bytes".as_ref()),
        ("trace.etl", b"trace".as_ref()),
        ("screen.png", b"png-bytes".as_ref()),
    ]);
    let (out_bytes, report) = scrub_zip_bytes(&zip_bytes, &ScrubOptions::default(), &[]).unwrap();
    let entries = read_zip(&out_bytes);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"logs/run.log"), "names={names:?}");
    assert!(!names.contains(&"crash.dmp"));
    assert!(!names.contains(&"trace.etl"));
    assert!(!names.contains(&"screen.png"), "screenshot stripped by default");
    let log_text = String::from_utf8_lossy(&entries.iter().find(|(n, _)| n == "logs/run.log").unwrap().1);
    assert!(log_text.contains("[folder]") && !log_text.contains("Ari"));
    assert!(log_text.contains("VK_ERROR_OUT_OF_DEVICE_MEMORY"));
    let pc: serde_json::Value =
        serde_json::from_slice(&entries.iter().find(|(n, _)| n == "pc-info.json").unwrap().1).unwrap();
    assert_eq!(pc["gpu"], "RTX 4070");
    assert!(pc.get("username").is_none() && pc.get("serial").is_none());
    assert!(report.contains_key("logs/run.log"));
}

#[test]
fn zip_scrub_include_screenshots_keeps_png_but_still_strips_dmp() {
    let zip_bytes = make_zip(&[
        ("screen.png", b"png-bytes".as_ref()),
        ("crash.mdmp", b"dump".as_ref()),
        ("a.log", b"fps=60".as_ref()),
    ]);
    let opts = ScrubOptions { include_screenshots: true };
    let (out_bytes, _) = scrub_zip_bytes(&zip_bytes, &opts, &[]).unwrap();
    let entries = read_zip(&out_bytes);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"screen.png"));
    assert!(!names.contains(&"crash.mdmp"));
}

#[test]
fn nested_zip_depth_2_is_scrubbed() {
    let inner = make_zip(&[("deep.log", br"C:\Users\Ari\deep.log 0x887A0005 game.dll fps=42".as_ref())]);
    let outer = make_zip(&[
        ("inner.zip", inner.as_slice()),
        ("top.log", b"top fps=60".as_ref()),
    ]);
    let (out_bytes, report) = scrub_zip_bytes(&outer, &ScrubOptions::default(), &[]).unwrap();
    let entries = read_zip(&out_bytes);
    let (inner_name, inner_bytes) = entries.iter().find(|(n, _)| n == "inner.zip").expect("inner.zip kept");
    assert_eq!(inner_name, "inner.zip");
    let inner_entries = read_zip(inner_bytes);
    let deep = String::from_utf8_lossy(&inner_entries[0].1);
    assert!(deep.contains("[folder]") && !deep.contains("Ari"), "deep={deep}");
    assert!(deep.contains("0x887A0005") && deep.contains("game.dll"));
    assert!(
        report.keys().any(|k| k.contains("inner.zip")),
        "report should mention nested file: {report:?}"
    );
}

#[test]
fn settings_defaults_all_opt_ins_off_and_roundtrip() {
    let s = Settings::default();
    assert!(!s.connect_activity && !s.send_screenshots && !s.auto_send_runs && !s.check_github_updates);
    assert!(!s.transparency_accepted);
    assert_eq!(s.api_base_url, "http://127.0.0.1:8765");
    assert!(s.token.is_none() && s.discord_id.is_none());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/settings.json");
    let mut s2 = Settings::default();
    s2.connect_activity = true;
    s2.token = Some("tok".to_string());
    s2.save_to(&path).unwrap();
    let loaded = Settings::load_from(&path);
    assert!(loaded.connect_activity);
    assert_eq!(loaded.token.as_deref(), Some("tok"));
    assert!(!loaded.send_screenshots);

    // Partial JSON: missing keys fall back to OFF defaults.
    let partial_path = dir.path().join("partial.json");
    std::fs::write(&partial_path, r#"{"api_base_url":"http://localhost:9"}"#).unwrap();
    let partial = Settings::load_from(&partial_path);
    assert!(!partial.connect_activity && !partial.auto_send_runs);
    assert_eq!(partial.api_base_url, "http://localhost:9");
}

#[test]
fn both_claim_expands_to_separate_s_and_x_specs() {
    let a = Assignment {
        claim_id: 7,
        build_id: 9,
        owner: "someone".into(),
        repo: "build".into(),
        repo_url: "https://example.invalid/someone/build".into(),
        console: "BOTH".into(),
        run_code: "AV-1234".into(),
        snapshot_tag: "v1".into(),
        snapshot_commit: "abc123".into(),
        expires_at: 4102444800,
    };
    let specs = expand_assignment(&a);
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].console, "S");
    assert_eq!(specs[1].console, "X");
    assert!(specs.iter().all(|s| s.run_code == "AV-1234" && s.claim_id == 7));

    let s_only = Assignment { console: "S".into(), ..a.clone() };
    assert_eq!(expand_assignment(&s_only).len(), 1);
}

#[test]
fn sha256_verification_ok_and_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.bin");
    std::fs::write(&path, b"abc").unwrap();
    // SHA-256("abc") known vector.
    assert!(verify_sha256(&path, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap());
    assert!(verify_sha256(&path, "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD").unwrap());
    assert!(!verify_sha256(&path, "0000000000000000000000000000000000000000000000000000000000000000").unwrap());
}

#[test]
fn frame_stats_computation() {
    let stats = compute_frame_stats(&[10.0, 10.0, 20.0]);
    assert_eq!(stats.total_frames, 3);
    assert!((stats.median_ms - 10.0).abs() < 1e-9);
    assert!((stats.p95_ms - 20.0).abs() < 1e-9);
    assert!(stats.avg_fps > 70.0 && stats.avg_fps < 80.0);
}
