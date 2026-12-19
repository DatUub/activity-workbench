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

#[test]
fn cli_run_dry_run_prints_plan_and_launches_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let kit = tmp.path().join("kit");
    std::fs::create_dir_all(&kit).unwrap();
    std::fs::write(kit.join("run_fairbench.ps1"), "# dummy kit script (must not run in dry-run)\n").unwrap();
    let exe = tmp.path().join("game.exe");
    std::fs::write(&exe, b"dummy exe bytes").unwrap();
    let stdout = run_ok(
        cli()
            .arg("run")
            .arg("--exe")
            .arg(&exe)
            .arg("--kit")
            .arg(&kit)
            .arg("--console")
            .arg("X")
            .arg("--dry-run"),
    );
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(v["exe"].as_str().unwrap_or("").contains("game.exe"), "exe field: {v}");
    assert!(v["kit"].as_str().unwrap_or("").contains("kit"), "kit field: {v}");
    assert_eq!(v["profile"], "series-x");
    assert_eq!(v["console"], "X");
    assert_eq!(v["dry_run"], true);
    let cmd: Vec<String> = v["command"]
        .as_array()
        .expect("command array")
        .iter()
        .map(|c| c.as_str().unwrap_or("").to_string())
        .collect();
    assert!(cmd.iter().any(|c| c.contains("run_fairbench.ps1")), "command={cmd:?}");
    assert!(cmd.iter().any(|c| c.contains("game.exe")), "command={cmd:?}");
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
