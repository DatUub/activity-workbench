// SPDX-License-Identifier: GPL-3.0-or-later
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_activity-workbench-cli"))
}

fn run_ok(cmd: &mut Command) -> String {
    let out = cmd.output().expect("run cli");
    assert!(
        out.status.success(),
        "cli failed status={:?} stdout={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn cli_scrub_text_file() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("run.log");
    std::fs::write(&input, r"C:\Users\Ari\run.log fps=119 username=ari").unwrap();
    let output = tmp.path().join("run-scrubbed.log");
    let stdout = run_ok(cli().arg("scrub").arg(&input).arg("-o").arg(&output));
    assert!(stdout.contains("replacements"), "stdout={stdout}");
    let scrubbed = std::fs::read_to_string(&output).unwrap();
    assert!(scrubbed.contains("[folder]") && scrubbed.contains("[user]"), "scrubbed={scrubbed}");
    assert!(!scrubbed.contains("Ari"));
    assert!(scrubbed.contains("119"));
}

#[test]
fn cli_scan_reports_counts() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("run.log");
    std::fs::write(&input, r"C:\Users\Ari\run.log mail ari@example.com").unwrap();
    let stdout = run_ok(cli().arg("scan").arg(&input));
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(v.get("folder_paths").and_then(|x| x.as_u64()).unwrap_or(0) >= 1, "scan={v}");
    assert!(v.get("emails").and_then(|x| x.as_u64()).unwrap_or(0) >= 1);
}

#[test]
fn cli_scrub_zip_strips_dmp() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("run.zip");
    {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file("run.log", opts).unwrap();
            w.write_all(br"C:\Users\Ari\run.log fps=60").unwrap();
            w.start_file("crash.dmp", opts).unwrap();
            w.write_all(b"dump").unwrap();
            w.finish().unwrap();
        }
        std::fs::write(&zip_path, cursor.into_inner()).unwrap();
    }
    let output = tmp.path().join("run-scrubbed.zip");
    run_ok(cli().arg("scrub").arg(&zip_path).arg("-o").arg(&output));
    let data = std::fs::read(&output).unwrap();
    let mut arch = zip::ZipArchive::new(Cursor::new(&data)).unwrap();
    let mut names = Vec::new();
    let mut log_text = String::new();
    for i in 0..arch.len() {
        let mut e = arch.by_index(i).unwrap();
        names.push(e.name().to_string());
        if e.name() == "run.log" {
            e.read_to_string(&mut log_text).unwrap();
        }
    }
    assert_eq!(names, vec!["run.log".to_string()]);
    assert!(log_text.contains("[folder]") && !log_text.contains("Ari"));
}

#[test]
fn cli_draft_build_and_list() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    std::fs::write(run_dir.join("run.log"), r"C:\Users\Ari\run.log fps=60").unwrap();
    std::fs::write(run_dir.join("pc-info.json"), br#"{"gpu":"RTX 4070","username":"Ari"}"#).unwrap();
    let queue = tmp.path().join("queue");
    let stdout = run_ok(
        cli()
            .arg("draft")
            .arg("build")
            .arg("--input")
            .arg(&run_dir)
            .arg("--code")
            .arg("AV-CLI99")
            .arg("--console")
            .arg("X")
            .arg("--out")
            .arg(&queue),
    );
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["status"], "pending");
    assert_eq!(v["run_code"], "AV-CLI99");

    let list_out = run_ok(cli().arg("draft").arg("list").arg("--out").arg(&queue));
    assert!(list_out.contains("AV-CLI99"), "list={list_out}");
    let listed: serde_json::Value = serde_json::from_str(&list_out).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
}

#[test]
fn cli_draft_build_crashed() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("failed");
    std::fs::create_dir_all(&run_dir).unwrap();
    std::fs::write(run_dir.join("crash.log"), "0x887A0005 game.dll VK_ERROR_OUT_OF_MEMORY").unwrap();
    let queue = tmp.path().join("queue");
    let stdout = run_ok(
        cli()
            .arg("draft")
            .arg("build")
            .arg("--input")
            .arg(&run_dir)
            .arg("--code")
            .arg("AV-CRASH9")
            .arg("--console")
            .arg("S")
            .arg("--crashed")
            .arg("--out")
            .arg(&queue),
    );
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["crashed"], true);
    let preview = v["files"].as_array().unwrap()[0]["preview"].as_str().unwrap_or("");
    assert!(preview.contains("0x887A0005"), "preview={preview}");
}

#[test]
fn cli_hw_probe_shape() {
    let stdout = run_ok(cli().arg("hw-probe"));
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    for key in ["gpu_name", "vendor_id", "device_id", "vram_mb", "cpu_model", "ram_mb", "os_name", "probe_source"] {
        assert!(v.get(key).is_some(), "missing {key} in hw-probe output: {v}");
    }
    assert!(!v["gpu_name"].as_str().unwrap_or("").is_empty(), "gpu_name empty: {v}");
    assert!(v["vram_mb"].as_u64().unwrap_or(0) > 0, "vram_mb should be > 0: {v}");
    assert!(v["ram_mb"].as_u64().unwrap_or(0) > 0, "ram_mb should be > 0: {v}");
    assert!(
        ["windows_dxgi", "linux_sysfs", "macos_system_profiler", "unsupported_platform"]
            .contains(&v["probe_source"].as_str().unwrap_or("")),
        "unexpected probe_source: {v}"
    );
}

#[test]
fn cli_pack_7z_roundtrip_scan_clean() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("run");
    std::fs::create_dir_all(input.join("logs")).unwrap();
    std::fs::write(input.join("logs").join("run.log"), r"C:\Users\Ari\run.log fps=60 mail ari@example.com").unwrap();
    std::fs::write(input.join("pc-info.json"), br#"{"gpu":"RTX 4070","username":"Ari","hostname":"PCSECRET"}"#).unwrap();
    std::fs::write(input.join("crash.dmp"), b"dump-bytes").unwrap();
    std::fs::write(input.join("shot.png"), b"not a real png").unwrap();
    let output = tmp.path().join("out").join("run.7z");
    let stdout = run_ok(cli().arg("pack-7z").arg(&input).arg("-o").arg(&output));
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(output.exists(), "pack-7z output missing");
    let bytes = std::fs::read(&output).unwrap();
    let sha = v["sha256"].as_str().expect("sha256 field");
    assert_eq!(sha.len(), 64, "sha256 hex length: {sha}");
    assert!(sha.chars().all(|c| c.is_ascii_hexdigit()), "sha256 not hex: {sha}");
    assert_eq!(v["size"].as_u64().unwrap_or(0) as usize, bytes.len());
    assert!(v["total_replacements"].as_u64().unwrap_or(0) >= 1, "expected replacements: {v}");
    assert!(v["replacements"].is_object(), "replacements should be an object: {v}");
    // The printed sha256 must match the bytes on disk.
    let on_disk = workbench_core::claims::sha256_file(&output).unwrap();
    assert_eq!(sha, on_disk);
    // Fail-closed: the packed archive itself must scan clean via core scan.
    let findings = workbench_core::scan_7z_bytes(&bytes, &[]).unwrap();
    assert!(findings.is_empty(), "packed 7z must scan clean, findings={findings:?}");
}

/// One-shot loopback mock for `draft send-zip` CLI tests: accepts a
/// single HTTP request, captures it as lossy text, replies 200 JSON.
/// This simulates the intended `/api/v1/drafts/zip` contract for
/// client-shape assertions only; the real tester bot currently diverts
/// build-info-carrying FairBench ZIPs to its official-kit path (400,
/// Lane H known bug). The current-bot 400 contract is covered as a
/// known-bug test in workbench-core `client_mock_tests.rs`.
fn mock_one_shot() -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut content_length: usize = 0;
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_lowercase();
                    if content_length == 0 {
                        for line in text.lines() {
                            if let Some(v) = line.strip_prefix("content-length:") {
                                content_length = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let body_start = pos + 4;
                        if buf.len() >= body_start + content_length {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        let captured = String::from_utf8_lossy(&buf).into_owned();
        let body = r#"{"accepted":true,"draft_id":11}"#;
        let resp = format!(
            "HTTP/1.1 200 Mock\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        captured
    });
    (base, handle)
}

#[test]
fn cli_draft_send_zip_uploads_multipart_to_mock() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("fairbench_strike-force_abc_series-x.zip");
    {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file("manifest.json", opts).unwrap();
            w.write_all(br#"{"gpuName":"RTX 4070","gpuDriver":"32.0.15.6094","osBuild":"Windows 11 build 22631"}"#).unwrap();
            w.finish().unwrap();
        }
        std::fs::write(&zip_path, cursor.into_inner()).unwrap();
    }
    let (base, handle) = mock_one_shot();
    let settings_path = tmp.path().join("settings.json");
    std::fs::write(
        &settings_path,
        format!(
            r#"{{"connect_activity":true,"transparency_accepted":true,"token":"tok-cli","api_base_url":"{base}","device_label":"cli-test"}}"#
        ),
    )
    .unwrap();
    let stdout = run_ok(
        cli()
            .arg("draft")
            .arg("send-zip")
            .arg(&zip_path)
            .arg("--code")
            .arg("AV-CLIZIP9")
            .arg("--console")
            .arg("X")
            .env("ACTIVITY_WORKBENCH_SETTINGS", &settings_path),
    );
    assert!(stdout.contains("HTTP 200"), "stdout={stdout}");
    assert!(stdout.contains("\"accepted\":true"), "stdout={stdout}");
    let req = handle.join().expect("mock thread");
    assert!(req.contains("POST /api/v1/drafts/zip"), "req={req}");
    assert!(req.contains("Bearer tok-cli"), "req={req}");
    assert!(req.contains("multipart/form-data; boundary="), "req={req}");
    assert!(
        req.contains("name=\"zip\"; filename=\"fairbench_strike-force_abc_series-x.zip\""),
        "req={req}"
    );
    assert!(req.contains("name=\"run_code\""), "req={req}");
    assert!(req.contains("AV-CLIZIP9"), "req={req}");
    assert!(req.contains("name=\"console\""), "req={req}");
    assert!(!req.contains("name=\"crashed\""), "crashed omitted when unset: req={req}");
}

#[test]
fn cli_draft_send_zip_optin_off_makes_no_call() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("run.zip");
    std::fs::write(&zip_path, b"PK\x03\x04dummy").unwrap();
    let settings_path = tmp.path().join("settings.json");
    std::fs::write(&settings_path, "{}").unwrap();
    let out = cli()
        .arg("draft")
        .arg("send-zip")
        .arg(&zip_path)
        .arg("--code")
        .arg("AV-CLIZIP9")
        .env("ACTIVITY_WORKBENCH_SETTINGS", &settings_path)
        .output()
        .expect("run cli");
    assert!(!out.status.success(), "opt-in off must fail");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(combined.contains("connect_activity is off"), "out={combined}");
}

#[test]
fn cli_status_defaults_off_without_network() {
    let tmp = tempfile::tempdir().unwrap();
    let settings_path = tmp.path().join("settings.json");
    std::fs::write(&settings_path, "{}").unwrap();
    let stdout = run_ok(
        cli()
            .arg("status")
            .env("ACTIVITY_WORKBENCH_SETTINGS", &settings_path),
    );
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["connect_activity"], false);
    assert_eq!(v["send_screenshots"], false);
    assert_eq!(v["auto_send_runs"], false);
    assert_eq!(v["check_github_updates"], false);
    assert!(v["health"].is_null(), "no health call when opt-in off: {v}");
    let _ = Path::new("unused");
}

#[test]
fn cli_flight_dry_run_supports_families_and_rejects_launchers() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game.exe");
    std::fs::write(&game, b"game").unwrap();

    for (name, expected_family, expect_mods_dir) in [
        ("tequila.exe", "tequila", true),
        ("vodka.exe", "vodka", false),
        ("jaxe.exe", "jaxe", false),
        ("xel.exe", "xel", false),
    ] {
        let exe = tmp.path().join(name);
        let bytes: &[u8] = if expect_mods_dir {
            b"MZ\x00\x00TEQUILA_MODS_DIR\x00"
        } else {
            b"MZ\x00\x00"
        };
        std::fs::write(&exe, bytes).unwrap();
        let stdout = run_ok(
            cli()
                .arg("flight")
                .arg("--exe")
                .arg(&exe)
                .arg("--game-exe")
                .arg(&game)
                .arg("--profile")
                .arg("series-s")
                .arg("--dry-run"),
        );
        let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(v["dry_run"], true);
        assert_eq!(v["profile"], "series-s");
        assert_eq!(v["console"], "S");
        assert_eq!(v["family"], expected_family, "{name}: {v}");
        assert_eq!(v["supports_mods_dir"], expect_mods_dir, "{name}: {v}");
        assert_eq!(v["parity_preset"], "fairbench-kit4-1to1", "{name}: {v}");
        assert_eq!(v["resolution"], "1920x1080", "{name}: {v}");
        assert_eq!(v["device_type"], "series_s", "{name}: {v}");
        assert_eq!(v["bvh_quality"], "low", "{name}: {v}");
        assert_eq!(v["cold_cache_wipe"], true, "{name}: {v}");
        assert_eq!(v["runner"], "native-virage-dll", "{name}: {v}");
        assert!(v["title_settings_keys"].as_u64().is_some_and(|n| n >= 110), "{name}: {v}");
        assert!(v["title_settings_sha256"].as_str().is_some_and(|s| s.len() == 64), "{name}: {v}");
        let pe = v["parity_env"].as_object().expect("parity_env map");
        assert!(!pe.keys().any(|k| k.ends_with("_NO_MODS")), "{name}: must not set *_NO_MODS: {pe:?}");
        if name == "vodka.exe" {
            assert_eq!(pe.get("LARP_RESOLUTION").and_then(|x| x.as_str()), Some("1920x1080"));
            assert_eq!(pe.get("LARP_DEVICE_TYPE").and_then(|x| x.as_str()), Some("series_s"));
            assert_eq!(pe.get("LARP_UPSCALER").and_then(|x| x.as_str()), Some("off"));
            assert_eq!(pe.get("LARP_NV_FAST_FLOAT").and_then(|x| x.as_str()), Some("0"));
            assert_eq!(pe.get("LARP_FRAME_RATE").and_then(|x| x.as_str()), Some("240"));
            assert_eq!(pe.get("LARP_VSYNC").and_then(|x| x.as_str()), Some("0"));
        }
        if name == "jaxe.exe" {
            assert_eq!(pe.get("JAXE_DISPLAY_MODE").and_then(|x| x.as_str()), Some("1920x1080"));
            assert_eq!(pe.get("JAXE_FSR_4K").and_then(|x| x.as_str()), Some("0"));
            assert_eq!(pe.get("JAXE_FRAME_RATE").and_then(|x| x.as_str()), Some("240"));
        }
        if name == "xel.exe" {
            let args: Vec<&str> = v["cli_args"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|x| x.as_str())
                .collect();
            assert!(!args.contains(&"--execute"), "{name}: {args:?}");
            assert!(!args.contains(&"--console"), "{name}: {args:?}");
        }
        assert!(v["env_prefixes"].as_array().is_some_and(|a| !a.is_empty()), "{name}: {v}");
    }

    for launcher_name in ["VesperLauncher.exe", "shadder.exe", "revive.exe"] {
        let launcher = tmp.path().join(launcher_name);
        std::fs::write(&launcher, b"gui").unwrap();
        let out = cli()
            .arg("flight")
            .arg("--exe")
            .arg(&launcher)
            .arg("--game-exe")
            .arg(&game)
            .arg("--dry-run")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{launcher_name} should be rejected");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("GUI launcher"),
            "{launcher_name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
