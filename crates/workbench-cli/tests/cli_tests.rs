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
