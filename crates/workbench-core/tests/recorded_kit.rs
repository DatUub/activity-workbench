// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::Path;
use workbench_core::{
    client::ActivityClient,
    drafts::{build_draft, send_draft, BuildOptions, DraftQueue, DraftStatus},
    Settings,
};

#[test]
#[ignore = "needs a local recorded kit and the disposable recorded_kit_loopback bot fixture"]
fn upload_recorded_kit() {
    let port: u16 = std::env::var("KIT_FIXTURE_PORT").unwrap().parse().unwrap();
    let expected: f64 = std::env::var("KIT_FIXTURE_FPS").unwrap().parse().unwrap();
    let console = std::env::var("KIT_FIXTURE_CONSOLE").unwrap();
    let path = std::env::var("KIT_FIXTURE_ZIP").unwrap();
    let client = ActivityClient::new(Settings {
        connect_activity: true,
        transparency_accepted: true,
        api_base_url: format!("http://127.0.0.1:{port}"),
        discord_id: Some("111222333444555666".into()),
        token: Some("local-zip-fixture".into()),
        ..Default::default()
    });
    let tmp = tempfile::tempdir().unwrap();
    let queue = DraftQueue::new(tmp.path());
    let draft = build_draft(
        &queue,
        Path::new(&path),
        "AV-0123456789ABCDEF",
        &console,
        &BuildOptions::default(),
    )
    .unwrap();
    assert_eq!(draft.status, DraftStatus::Pending, "{:?}", draft.pii_counts);
    assert!(!draft.crashed);
    println!(
        "Reviewed {} files, {} FPS, {} measured frames",
        draft.files.len(),
        draft.stats.avg_fps,
        draft.stats.total_frames
    );
    assert_eq!(draft.stats.avg_fps, expected);
    let review = std::env::var("KIT_FIXTURE_REVIEW").as_deref() == Ok("truekeys");
    let frames: u64 = std::env::var("KIT_FIXTURE_FRAMES")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(draft.stats.total_frames, frames);
    let status = if review {
        DraftStatus::PendingReview
    } else {
        DraftStatus::Sent
    };
    let mut loaded = queue.load(&draft.id).unwrap();
    let result = send_draft(&queue, &client, &mut loaded).unwrap();
    assert_eq!(result, status, "{:?}", loaded.pii_counts);
    if review {
        assert!(loaded.review.is_some());
        for _ in 0..120 {
            let response = client.assignments().unwrap();
            if loaded.reconcile(&client.settings, &response, chrono::Utc::now().timestamp()) {
                assert_eq!(loaded.status, DraftStatus::NotCounted);
                assert_eq!(response.assignments.len(), 1);
                queue.save(&loaded).unwrap();
                assert_eq!(queue.load(&draft.id).unwrap().status, DraftStatus::NotCounted);
                println!("Review decision saved without awarding credit");
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        panic!("Missing review decision");
    }
    assert_eq!(queue.load(&draft.id).unwrap().status, status);
}

#[test]
fn series_selection_skips_machine_samples_warmups_probes_and_nonselected_console_pass() {
    for (console, fps, frames) in [("S", 35.46, 10644), ("X", 35.38, 10612)] {
        let tmp = tempfile::tempdir().unwrap();
        let queue = DraftQueue::new(tmp.path().join("drafts"));
        let root = tmp.path().join("bench");
        std::fs::create_dir(&root).unwrap();
        for (name, text) in [
            (
                "manifest.json",
                r#"{"passSchedule":[{"index":3,"name":"openworld","measured":true},{"index":4,"name":"openworld-rtoff","measured":true}]}"#,
            ),
            (
                "fair.json",
                r#"{"frameRate":60,"director":{"pipe":"\\\\.\\pipe\\local-bench"},"log":"C:\u005cUsers\u005cTester\u005crun.log"}"#,
            ),
            ("run_summary.json", r#"{"overallStatus":"COMPLETED"}"#),
            ("openworld-warm.json", r#"{"avg_fps":80}"#),
            ("openworld.json", r#"{"avg_fps":35.38}"#),
            ("openworld-rtoff.json", r#"{"avg_fps":35.46}"#),
            (
                "metrics_pass3.json",
                r#"{"presentmon":{"validFrames":10612}}"#,
            ),
            (
                "metrics_pass4.json",
                r#"{"presentmon":{"validFrames":10644}}"#,
            ),
            ("pass0_probe4_status.json", r#"{"status":"CRASHED"}"#),
            ("hw_telemetry_pass0.csv", "timestamp,clock\n1,2345\n2,6789"),
        ] {
            std::fs::write(root.join(name), format!("\u{feff}{text}")).unwrap();
        }
        let draft = build_draft(&queue, &root, "RUN", console, &BuildOptions::default()).unwrap();
        assert_eq!(draft.status, DraftStatus::Pending);
        let mut legacy = draft.clone();
        legacy.stats.avg_fps = 999.;
        legacy.samples.push(123.);
        queue.save(&legacy).unwrap();
        assert_eq!(queue.load(&legacy.id).unwrap().stats.avg_fps, fps);
        assert_eq!(queue.list()[0].stats.total_frames, frames);
        legacy
            .files
            .iter_mut()
            .find(|f| f.name == "fair.json")
            .unwrap()
            .text = r#"{"pipe":"\\\\.\\pipe\\local-bench"}"#.to_string();
        let disabled = ActivityClient::new(Settings::default());
        assert_eq!(
            send_draft(&queue, &disabled, &mut legacy).unwrap(),
            DraftStatus::QuarantinedPii
        );
        assert_eq!(legacy.pii_counts.get("folder_paths"), Some(&1));
        let config = draft.files.iter().find(|f| f.name == "fair.json").unwrap();
        let value: serde_json::Value = serde_json::from_str(&config.text).unwrap();
        assert_eq!(value["frameRate"], 60);
        assert_eq!(value["director"]["pipe"], "[folder]");
        assert_eq!(value["log"], "[folder]");
        assert_eq!(draft.stats.avg_fps, fps);
        assert_eq!(draft.stats.total_frames, frames);
        assert!(draft.samples.is_empty() && !draft.crashed);
        std::fs::write(root.join("pass3_status.json"), br#"{"status":"CRASHED"}"#).unwrap();
        let failed = build_draft(&queue, &root, "RUN", console, &BuildOptions::default()).unwrap();
        assert!(failed.crashed);
        assert_eq!(failed.stats.avg_fps, 0.);
    }
}
