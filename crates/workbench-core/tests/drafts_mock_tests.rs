// SPDX-License-Identifier: GPL-3.0-or-later
#[path = "mock_server.rs"]
mod mock_server;

use mock_server::MockServer;
use std::io::{Cursor, Write};
use std::path::Path;
use workbench_core::client::ActivityClient;
use workbench_core::drafts::{batch_send_pending, build_draft, send_draft, BuildOptions, DraftQueue, DraftStatus};
use workbench_core::settings::Settings;

fn settings_for(base: &str) -> Settings {
    let mut s = Settings::default();
    s.connect_activity = true;
    s.transparency_accepted = true;
    s.token = Some("tok-123".to_string());
    s.api_base_url = base.to_string();
    s
}

fn write_run_dir(dir: &Path, log: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("logs").exists().then(|| dir.join("logs/run.log")).unwrap_or_else(|| dir.join("run.log")),
        log,
    )
    .unwrap_or_else(|_| std::fs::write(dir.join("run.log"), log).unwrap());
    std::fs::write(
        dir.join("pc-info.json"),
        br#"{"gpu":"NVIDIA GeForce RTX 4070","cpu":"Ryzen 7","ram_mb":32768,"vram_mb":12282,"os":"Windows 11","username":"Ari","hostname":"MYPC","serial":"SN1"}"#,
    )
    .unwrap();
}

fn build_in(queue: &DraftQueue, input: &Path, code: &str, console: &str, crashed: bool, expires_at: Option<i64>) -> workbench_core::drafts::Draft {
    build_draft(queue, input, code, console, &BuildOptions { crashed, expires_at, ..Default::default() }).unwrap()
}

#[test]
fn build_clean_draft_scrubs_and_records_counts() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(run.join("logs")).unwrap();
    std::fs::write(run.join("logs/run.log"), r"C:\Users\Ari\run.log fps=119 draws=100 VK_ERROR_OK username=ari").unwrap();
    std::fs::write(run.join("pc-info.json"), br#"{"gpu":"RTX 4070","os":"Windows 11","username":"Ari","serial":"SN1"}"#).unwrap();
    std::fs::write(run.join("crash.dmp"), b"dump").unwrap();
    std::fs::write(run.join("screen.png"), b"png").unwrap();

    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-CLEAN1", "S", false, None);
    assert_eq!(draft.status, DraftStatus::Pending, "pii_counts={:?} files={:?}", draft.pii_counts, draft.files.iter().map(|f| (f.name.clone(), f.text.clone())).collect::<Vec<_>>());
    assert!(draft.total_replacements() >= 2, "counts={:?}", draft.replacement_counts);
    let log = draft.file_text("logs/run.log").expect("log file in draft");
    assert!(log.contains("[folder]") && !log.contains("Ari") && log.contains("fps=119"));
    assert!(draft.file_text("crash.dmp").is_none_or(|t| t.is_empty()));
    assert!(!draft.files.iter().any(|f| f.name == "crash.dmp"), "dmp stripped: {:?}", draft.files.iter().map(|f| &f.name).collect::<Vec<_>>());
    assert!(!draft.files.iter().any(|f| f.name == "screen.png"), "screenshot stripped by default");
    assert_eq!(draft.pc_info.gpu, "RTX 4070");
    assert!(draft.pc_info.extra.get("username").is_none());
    // Persisted manifest round-trips.
    let loaded = queue.get(&draft.id).expect("draft persisted");
    assert_eq!(loaded.id, draft.id);
}

#[test]
fn build_crashed_draft_preserves_diagnostics() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("failed");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(
        run.join("crash.log"),
        "DXGI_ERROR_DEVICE_REMOVED 0x887A0005 module=game.dll fps=0 exit_code=3 VK_ERROR_DEVICE_LOST path=C:\\Users\\Ari\\logs\\crash.log",
    )
    .unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-CRASH1", "X", true, None);
    assert!(draft.crashed);
    let text = draft.file_text("crash.log").unwrap();
    assert!(text.contains("VK_ERROR_DEVICE_LOST") || text.contains("DXGI_ERROR_DEVICE_REMOVED"), "text={text}");
    assert!(text.contains("0x887A0005"));
    assert!(text.contains("game.dll"));
    assert!(!text.contains("Ari"));
    let req = draft.to_request();
    assert!(req.crashed);
    assert_eq!(req.payload.files.get("crash.log").unwrap().contains("0x887A0005"), true);
}

#[test]
fn build_draft_from_zip_input() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("run.zip");
    {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file("logs/run.log", opts).unwrap();
            w.write_all(br"C:\Users\Ari\x.log fps=60 username=ari").unwrap();
            w.start_file("pc-info.json", opts).unwrap();
            w.write_all(br#"{"gpu":"RX 7900 XTX","username":"Ari"}"#).unwrap();
            w.finish().unwrap();
        }
        std::fs::write(&zip_path, cursor.into_inner()).unwrap();
    }
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &zip_path, "AV-ZIP1", "X", false, None);
    let log = draft.file_text("logs/run.log").expect("zip log expanded");
    assert!(log.contains("[folder]") && !log.contains("Ari"));
    assert_eq!(draft.pc_info.gpu, "RX 7900 XTX");
}

const FAIRBENCH_MANIFEST: &str = r#"{"gpuName":"NVIDIA GeForce RTX 4070","gpuDriver":"32.0.15.6094","osBuild":"Windows 11 build 22631","profile":"series-s","buildName":"strike-force","commitId":"abc123"}"#;

#[test]
fn build_fairbench_manifest_dir_populates_pc_info_without_inventing() {
    // FairBench result layout: manifest.json only, no pc-info.json.
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("fairbench-run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("manifest.json"), FAIRBENCH_MANIFEST).unwrap();
    std::fs::write(run.join("fair.json"), br#"{"profile":"series-s"}"#).unwrap();
    std::fs::write(run.join("run.log"), "fps=60 draws=10").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-FBDIR1", "S", false, None);
    assert_eq!(draft.status, DraftStatus::Pending, "pii_counts={:?}", draft.pii_counts);
    assert_eq!(draft.pc_info.gpu, "NVIDIA GeForce RTX 4070");
    assert_eq!(draft.pc_info.os, "Windows 11 build 22631");
    assert_eq!(
        draft.pc_info.extra.get("driver").and_then(|v| v.as_str()),
        Some("32.0.15.6094")
    );
    // Nothing invented: the manifest carries no cpu/ram/vram facts.
    assert!(draft.pc_info.cpu.is_empty(), "cpu={:?}", draft.pc_info.cpu);
    assert_eq!(draft.pc_info.ram_mb, 0);
    assert_eq!(draft.pc_info.vram_mb, 0);
    // DraftRequest JSON matches the bot process_draft contract.
    let req = draft.to_request().to_value();
    assert_eq!(req["run_code"], "AV-FBDIR1");
    assert_eq!(req["console"], "S");
    assert_eq!(req["crashed"], false);
    assert!(req["pc_info"].is_object(), "pc_info={}", req["pc_info"]);
    assert_eq!(req["pc_info"]["gpu"], "NVIDIA GeForce RTX 4070");
    assert_eq!(req["pc_info"]["driver"], "32.0.15.6094");
    assert_eq!(req["pc_info"]["os"], "Windows 11 build 22631");
    assert!(req["payload"].is_object() && !req["payload"].as_object().unwrap().is_empty());
    let files = req["payload"]["files"].as_object().expect("payload.files object");
    assert!(!files.is_empty(), "payload.files must be non-empty: {req}");
    assert!(files.contains_key("run.log"), "files={files:?}");
}

#[test]
fn build_fairbench_manifest_zip_populates_pc_info() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("fairbench_strike-force_abc_series-s.zip");
    {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file("manifest.json", opts).unwrap();
            w.write_all(FAIRBENCH_MANIFEST.as_bytes()).unwrap();
            w.start_file("fair.json", opts).unwrap();
            w.write_all(br#"{"profile":"series-s"}"#).unwrap();
            w.start_file("logs/run.log", opts).unwrap();
            w.write_all(b"fps=119 draws=100").unwrap();
            w.finish().unwrap();
        }
        std::fs::write(&zip_path, cursor.into_inner()).unwrap();
    }
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &zip_path, "AV-FBZIP1", "S", false, None);
    assert_eq!(draft.pc_info.gpu, "NVIDIA GeForce RTX 4070");
    assert_eq!(draft.pc_info.os, "Windows 11 build 22631");
    assert_eq!(
        draft.pc_info.extra.get("driver").and_then(|v| v.as_str()),
        Some("32.0.15.6094")
    );
    let req = draft.to_request().to_value();
    assert_eq!(req["pc_info"]["driver"], "32.0.15.6094");
    assert!(!req["payload"]["files"].as_object().unwrap().is_empty());
}

#[test]
fn pc_info_file_wins_but_manifest_driver_fills_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("pc-info.json"), br#"{"gpu":"RTX 4070","os":"Windows 11"}"#).unwrap();
    std::fs::write(run.join("manifest.json"), FAIRBENCH_MANIFEST).unwrap();
    std::fs::write(run.join("run.log"), "fps=60").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-FILL1", "X", false, None);
    assert_eq!(draft.pc_info.gpu, "RTX 4070", "pc-info.json gpu wins");
    assert_eq!(draft.pc_info.os, "Windows 11", "pc-info.json os wins");
    assert_eq!(
        draft.pc_info.extra.get("driver").and_then(|v| v.as_str()),
        Some("32.0.15.6094"),
        "manifest gpuDriver fills the missing driver slot"
    );
}

#[test]
fn expired_draft_becomes_dead_expired_and_send_is_blocked_locally() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_run_dir(&run, "fps=60");
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let now = chrono::Utc::now().timestamp();
    let mut draft = build_in(&queue, &run, "AV-OLD1", "S", false, Some(now - 10));
    assert_eq!(draft.status, DraftStatus::DeadExpired);
    // Client has opt-in OFF: send must short-circuit as dead before any socket/opt-in error.
    let client = ActivityClient::new(Settings::default());
    let status = send_draft(&queue, &client, &mut draft).unwrap();
    assert_eq!(status, DraftStatus::DeadExpired);
    let loaded = queue.get(&draft.id).unwrap();
    assert_eq!(loaded.status, DraftStatus::DeadExpired);
}

#[test]
fn encoded_pii_in_log_is_scrubbed_at_build() {
    // Fixed behaviour: scrub_text redacts URL-encoded emails, so the draft
    // builds clean (pending) with the address replaced, instead of the
    // encoded PII surviving into a quarantined draft.
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("run.log"), "contact ari%40example.com fps=60").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-ENC1", "S", false, None);
    assert_eq!(draft.status, DraftStatus::Pending, "counts={:?}", draft.pii_counts);
    assert!(draft.pii_counts.is_empty());
    let text = draft.file_text("run.log").unwrap();
    assert!(!text.contains("ari%40example.com") && text.contains("[redacted]"), "text={text}");
    assert!(draft.replacement_counts.get("emails").copied().unwrap_or(0) >= 1, "counts={:?}", draft.replacement_counts);
}

#[test]
fn send_draft_outcomes_map_to_statuses() {
    // 200 -> sent
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_run_dir(&run, r"C:\Users\Ari\run.log fps=60");
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let mut draft = build_in(&queue, &run, "AV-SEND1", "S", false, None);
    let server = MockServer::start(vec![(200, r#"{"accepted":true}"#.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    assert_eq!(send_draft(&queue, &client, &mut draft).unwrap(), DraftStatus::Sent);
    assert_eq!(queue.get(&draft.id).unwrap().status, DraftStatus::Sent);
    let req = server.captured()[0].clone();
    assert!(req.contains("AV-SEND1") && req.contains("RTX 4070"), "request payload shape: {req}");
    assert!(!req.contains("Ari"), "scrubbed payload must not contain username: {req}");
    server.finish();

    // 202 -> late_accepted
    let mut draft2 = build_in(&queue, &run, "AV-SEND2", "S", false, None);
    let server2 = MockServer::start(vec![(202, r#"{"late":true}"#.to_string())]);
    let client2 = ActivityClient::new(settings_for(&server2.base_url));
    assert_eq!(send_draft(&queue, &client2, &mut draft2).unwrap(), DraftStatus::LateAccepted);
    server2.finish();

    // 422 quarantine -> quarantined_pii with server counts
    let mut draft3 = build_in(&queue, &run, "AV-SEND3", "S", false, None);
    let server3 = MockServer::start(vec![(422, r#"{"quarantined":true,"pii_counts":{"emails":3}}"#.to_string())]);
    let client3 = ActivityClient::new(settings_for(&server3.base_url));
    assert_eq!(send_draft(&queue, &client3, &mut draft3).unwrap(), DraftStatus::QuarantinedPii);
    let loaded3 = queue.get(&draft3.id).unwrap();
    assert_eq!(loaded3.pii_counts.get("emails"), Some(&3));
    server3.finish();

    // 422 hardware mismatch (gpu) -> hardware_mismatch
    let mut draft4 = build_in(&queue, &run, "AV-SEND4", "S", false, None);
    let server4 = MockServer::start(vec![(422, r#"{"error":"hardware_profile_mismatch","field":"gpu"}"#.to_string())]);
    let client4 = ActivityClient::new(settings_for(&server4.base_url));
    assert_eq!(send_draft(&queue, &client4, &mut draft4).unwrap(), DraftStatus::HardwareMismatch);
    assert_eq!(queue.get(&draft4.id).unwrap().mismatch_field.as_deref(), Some("gpu"));
    server4.finish();

    // 409 -> error, stays pending
    let mut draft5 = build_in(&queue, &run, "AV-SEND5", "S", false, None);
    let server5 = MockServer::start(vec![(409, r#"{"error":"claim_not_accepting_drafts"}"#.to_string())]);
    let client5 = ActivityClient::new(settings_for(&server5.base_url));
    let err = send_draft(&queue, &client5, &mut draft5).unwrap_err();
    assert!(err.to_string().contains("409"), "err={err}");
    assert_eq!(queue.get(&draft5.id).unwrap().status, DraftStatus::Pending);
    server5.finish();
}

#[test]
fn batch_send_pending_sends_all_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_run_dir(&run, "fps=60");
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let _d1 = build_in(&queue, &run, "AV-B1", "S", false, None);
    let _d2 = build_in(&queue, &run, "AV-B2", "X", false, None);
    let server = MockServer::start(vec![
        (200, r#"{"accepted":true}"#.to_string()),
        (200, r#"{"accepted":true}"#.to_string()),
    ]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let results = batch_send_pending(&queue, &client);
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r.error.is_none() && r.status == Some(DraftStatus::Sent)));
    assert!(queue.list().iter().all(|d| d.status == DraftStatus::Sent));
    server.finish();
}

#[test]
fn only_an_explicit_matching_decision_can_settle_a_review() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_run_dir(&run, "fps=60");
    let queue = DraftQueue::new(tmp.path().join("queue"));
    for (held, decision, counted, expected) in [
        ("contamination_pending", "contamination_rejected", false, DraftStatus::NotCounted),
        ("contamination_pending", "clean", true, DraftStatus::Sent),
        ("late", "late_approved", true, DraftStatus::Sent),
    ] {
        let server = MockServer::start(vec![
            (202, serde_json::json!({"draft_id":12, (held):true}).to_string()),
            (200, serde_json::json!({"discord_id":"42","reviews":[
                {"draft_id":12,"console":"S","status":decision,"counted":counted}
            ]}).to_string()),
        ]);
        let mut s = settings_for(&server.base_url);
        s.discord_id = Some("42".into());
        let client = ActivityClient::new(s.clone());
        let mut draft = build_in(&queue, &run, "AV-0123456789ABCDEF", "S", false, None);
        let original = send_draft(&queue, &client, &mut draft).unwrap();
        let manifest = std::fs::read_to_string(queue.manifest_path(&draft.id)).unwrap();
        assert!(!manifest.contains("tok-123") && !manifest.contains(&server.base_url));
        let mut draft = queue.load(&draft.id).unwrap();
        assert_eq!(draft.review.as_ref().unwrap().draft_id, 12);
        let resp = client.assignments().unwrap();
        server.finish();
        for i in 0..10 {
            let mut wrong = resp.clone();
            let mut cfg = s.clone();
            match i {
                0 => wrong.discord_id = "99".into(),
                1 => wrong.reviews[0].draft_id += 1,
                2 => wrong.reviews[0].console = "X".into(),
                3 => wrong.reviews.clear(),
                4 => wrong.reviews[0].counted = !counted,
                5 => cfg.api_base_url.push_str("/other"),
                6 => cfg.discord_id = None,
                7 => cfg.connect_activity = false,
                8 => cfg.transparency_accepted = false,
                _ => { cfg.discord_id = Some("99".into()); wrong.discord_id = "99".into(); }
            }
            assert!(!draft.reconcile(&cfg, &wrong, 1));
            assert_eq!(draft.status, original);
        }
        assert!(draft.reconcile(&s, &resp, 1));
        assert_eq!(draft.status, expected);
        assert!(!draft.reconcile(&s, &resp, 1));
        queue.save(&draft).unwrap();
        assert_eq!(queue.load(&draft.id).unwrap().status, expected);
    }
}

#[test]
fn an_extension_restores_only_pending_drafts_for_the_correct_console() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_run_dir(&run, "fps=60");
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let mut s = settings_for("http://127.0.0.1");
    s.discord_id = Some("42".into());
    let code = "AV-0123456789ABCDEF";
    let now = chrono::Utc::now().timestamp();
    let mut resp: workbench_core::client::AssignmentsResponse = serde_json::from_value(
        serde_json::json!({"discord_id":"42","assignments":[{"console":"X","run_code":code,
            "claim_id":1,"build_id":2,"owner":"test","repo":"app","expires_at":now+3600}]})
    ).unwrap();
    let mut draft = build_in(&queue, &run, code, "S", false, None);
    draft.expires_at = Some(now - 5);
    queue.save(&draft).unwrap();
    let mut expired = queue.load(&draft.id).unwrap();
    assert_eq!(expired.status, DraftStatus::DeadExpired);
    assert!(!expired.reconcile(&s, &resp, now));
    resp.assignments[0].console = "BOTH".into();
    for status in [DraftStatus::HardwareMismatch, DraftStatus::QuarantinedPii, DraftStatus::DeadExpired] {
        let mut blocked = draft.clone();
        blocked.status = status;
        blocked.refresh_expiry(now);
        assert!(!blocked.reconcile(&s, &resp, now));
    }
    assert!(expired.reconcile(&s, &resp, now));
    assert_eq!(expired.status, DraftStatus::Pending);
    assert_eq!(expired.expires_at, Some(now + 3600));
    assert!(!expired.reconcile(&s, &resp, now));
}
