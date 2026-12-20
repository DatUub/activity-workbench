// SPDX-License-Identifier: GPL-3.0-or-later
//! Exercise the actual update/task chain with disposable portable folders.
//! No Discord or public site requests, real games, or downloaded code.
use super::*;
use iced::futures::StreamExt;
use std::fs;
use workbench_core::client::Assignment;
use QueueAction as Q;

const CODE: &str = "AV-0123456789ABCDEF";

fn claims() -> AssignmentsResponse {
    AssignmentsResponse {
        discord_id: "40001".into(),
        assignments: vec![Assignment {
            claim_id: 1,
            build_id: 1,
            owner: "test".into(),
            repo: "workbench".into(),
            repo_url: "https://github.com/test/workbench".into(),
            run_code: CODE.into(),
            snapshot_tag: "v1".into(),
            snapshot_commit: "abcdef1".into(),
            console: "BOTH".into(),
            expires_at: chrono::Utc::now().timestamp() + 3600,
        }],
    }
}
fn state(root: &Path) -> AppState {
    let (mut app, _) = AppState::boot_with_log_path(root.join("logs/workbench.log"));
    app.active_ops.clear();
    app.queue = DraftQueue::new(root.join("drafts"));
    app.settings_path = root.join("settings.json");
    app.builds_base_dir = root.join("builds root");
    app.settings = Settings::default();
    app.settings.kit_path_override = Some(root.display().to_string());
    let game = root.join("test game.exe");
    fs::write(&game, b"fixture").unwrap();
    let _ = app.update(Message::Queue(Q::Game(game.display().to_string())));
    fs::write(root.join("run_fairbench.ps1"),r#"
[CmdletBinding()]
param([string]$ExePath,[string]$GameExe,[string]$Profile,[string]$RunCode,[switch]$NoScreenshots)
$ErrorActionPreference='Stop'
$null = Get-FileHash -LiteralPath $ExePath -Algorithm SHA256
if (!(Test-Path -LiteralPath $ExePath) -or !(Test-Path -LiteralPath $GameExe) -or $GameExe -eq $ExePath -or !$NoScreenshots) { exit 2 }
Add-Content -LiteralPath "$PSScriptRoot\order.txt" -Encoding ASCII -Value "$RunCode $Profile"
Copy-Item -LiteralPath "$PSScriptRoot\fixture.zip" -Destination "$PSScriptRoot\$Profile.zip"
Write-Output "FAIRBENCH_ZIP=$PSScriptRoot\$Profile.zip"
"#).unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(root.join("fixture.zip")).unwrap());
    for (name, txt) in [
        ("fair.json", r#"{"avgFps":61.75,"frameCount":3600}"#),
        ("frames.csv", "Frame,FrameTimeMs\n1,16.1\n2,16.2\n3,16.3\n"),
        ("crash.dmp", "never upload"),
        ("preview.png", "never upload"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(txt.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let target = build_target_for_spec(&expand_assignments(&claims().assignments)[0], &[]).unwrap();
    tests::write_ready_marker_for(&app.builds_base_dir, &target, "target/release/fixture.exe");
    app
}
fn linked(app: &mut AppState) {
    app.settings.connect_activity = true;
    app.settings.transparency_accepted = true;
    app.settings.token = Some("local-test".into());
    app.settings.discord_id = Some("40001".into());
    let _ = app.update(Message::AssignmentsLoaded(Ok(claims())));
}
fn queue(app: &mut AppState, q: Q) {
    let _ = app.update(Message::Queue(q));
}
#[test]
fn selections_survive_restart_and_running_item_is_locked() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    let s = app.assignments[0].clone();
    queue(&mut app, Q::AddAll);
    queue(&mut app, Q::AddAll);
    assert_eq!(app.settings.run_queue.len(), 2);
    queue(&mut app, Q::Toggle(s.clone()));
    assert_eq!(app.settings.run_queue.len(), 1);
    queue(&mut app, Q::Toggle(s));
    let saved = Settings::load_from(&app.settings_path);
    assert_eq!(saved.run_queue, app.settings.run_queue);
    assert_eq!(saved.game_exe, app.settings.game_exe);
    queue(&mut app, Q::Start);
    assert_eq!(app.runner.phase, Phase::Checking);
    queue(&mut app, Q::Move(0, 1));
    queue(&mut app, Q::Remove(0));
    queue(&mut app, Q::Clear);
    assert_eq!(app.settings.run_queue.len(), 1);
    assert_eq!(app.settings.run_queue[0].console, "X");
    let mut changed = claims();
    changed.assignments[0].snapshot_commit = "different".into();
    let _ = app.update(Message::AssignmentsLoaded(Ok(changed)));
    assert!(matches!(app.runner.phase, Phase::Paused(_)));
    assert!(app.active_run.is_none());
    queue(&mut app, Q::Clear);
    assert!(Settings::load_from(&app.settings_path).run_queue.is_empty());
}
#[test]
fn failed_cancelled_or_missing_delivery_cannot_reuse_a_previous_zip() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    queue(&mut app, Q::AddAll);
    let old_zip = dir.path().join("fixture.zip").display().to_string();
    for (ok, cancelled, zip) in [
        (false, false, Some(old_zip.clone())),
        (true, true, Some(old_zip.clone())),
        (true, false, None),
    ] {
        queue(&mut app, Q::Start);
        let _ = app.update(Message::AssignmentsLoaded(Ok(claims())));
        assert_eq!(app.runner.phase, Phase::Running);
        app.push_log_line(format!("FAIRBENCH_ZIP={old_zip}"));
        app.runner.aborting = cancelled;
        let _ = app.update(Message::FairBenchFinished(
            ok,
            "finished".into(),
            zip,
            Default::default(),
        ));
        assert!(matches!(app.runner.phase, Phase::Paused(_)));
        assert_eq!(app.settings.run_queue.len(), 2);
        assert!(!app.runner_busy());
        assert!(app.queue.list().is_empty());
    }
}
#[test]
fn local_run_never_takes_a_claim_and_screenshots_need_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    let build = dir.path().join("build.exe");
    fs::write(&build, b"fixture").unwrap();
    app.fairbench_exe = build.display().to_string();
    let _ = app.update(Message::LaunchFairBench);
    assert!(app.active_run.as_ref().unwrap().code.is_empty());
    let _ = app.update(Message::FairBenchFinished(
        true,
        "done".into(),
        Some(dir.path().join("fixture.zip").display().to_string()),
        Default::default(),
    ));
    assert!(!app.runner_busy());
    assert!(app.run_code.is_empty());
    assert!(!app.input_path.is_empty());
    app.settings.send_screenshots = true;
    let args = launch_args_for_run(dir.path(), "build.exe", "series-s", &app.settings, "");
    assert!(args.iter().any(|s| s == "-IncludeScreenshotsInZip"));
    assert!(!args.iter().any(|s| s == "-RunCode"));
}

#[cfg(windows)]
async fn drive(app: &mut AppState, event: Message, local: bool) {
    let mut pending = vec![app.update(event)];
    while let Some(task) = pending.pop() {
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    let paired = matches!(&message, Message::PairResult(Ok(_)));
                    let task = app.update(message);
                    if paired {
                        // Do not poll the optional public website refresh.
                        drop(task);
                        app.active_ops.clear();
                        pending.push(app.update(Message::RefreshAssignments));
                    } else if local
                        && app.runner.phase == Phase::Checking
                        && app.active_ops.contains("assignments")
                    {
                        drop(task);
                        pending.push(app.update(Message::AssignmentsLoaded(Ok(claims()))));
                    } else {
                        pending.push(task)
                    }
                }
            }
        }
    }
}
#[cfg(windows)]
fn two_console_run(port: Option<u16>) {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let dir = tempfile::Builder::new()
            .prefix("workbench test ")
            .tempdir()
            .unwrap();
        let mut app = state(dir.path());
        if let Some(port) = port {
            app.settings.api_base_url = format!("http://127.0.0.1:{port}");
            app.settings.connect_activity = true;
            app.settings.auto_send_runs = true;
            let _ = app.update(Message::PairCodeChanged("TESTLINK".into()));
            let _ = app.update(Message::SubmitPair);
            assert!(app.transparency_modal.open);
            let _ = app.update(Message::TransparencyCheckChanged(true));
            drive(&mut app, Message::AcceptTransparency(true), false).await;
        } else {
            linked(&mut app)
        }
        assert!(app.linked(), "{:?}", app.toast);
        assert_eq!(app.assignments.len(), 2, "{:?}", app.toast);
        queue(&mut app, Q::AddAll);
        queue(&mut app, Q::Move(1, 0));
        if port.is_some() {
            drive(&mut app, Message::Queue(Q::Start), false).await;
        } else {
            queue(&mut app, Q::Start);
            drive(&mut app, Message::AssignmentsLoaded(Ok(claims())), true).await;
        }
        assert_eq!(app.runner.phase, Phase::Idle, "{:?}", app.toast);
        assert_eq!(app.runner.completed, 2);
        assert!(Settings::load_from(&app.settings_path).run_queue.is_empty());
        let order = fs::read_to_string(dir.path().join("order.txt")).unwrap();
        assert_eq!(
            order.lines().collect::<Vec<_>>(),
            [format!("{CODE} series-x"), format!("{CODE} series-s")]
        );
        assert_eq!(app.drafts.len(), 2);
        if port.is_some() {
            assert!(app.assignments.is_empty());
        }
        for console in ["X", "S"] {
            let d = app.drafts.iter().find(|d| d.console == console).unwrap();
            assert_eq!(d.run_code, CODE);
            assert_eq!(
                d.status,
                if port.is_some() {
                    DraftStatus::Sent
                } else {
                    DraftStatus::Pending
                }
            );
            assert!(d.files.iter().any(|f| f.name == "frames.csv"));
            assert!(!d
                .files
                .iter()
                .any(|f| f.name.ends_with(".png") || f.name.ends_with(".dmp")));
        }
    });
}
#[cfg(windows)]
#[test]
fn two_console_queue_runs_to_reviewable_drafts() {
    two_console_run(None)
}
#[cfg(windows)]
#[test]
#[ignore = "requires a local Activity API with a disposable TESTLINK pairing and BOTH claim"]
fn paired_queue_to_local_bot() {
    two_console_run(Some(
        std::env::var("WORKBENCH_E2E_PORT")
            .unwrap()
            .parse()
            .unwrap(),
    ))
}

#[test]
fn render_workbench_at_minimum_size() {
    use iced::advanced::renderer::{Headless, Style};
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut render = |app: &AppState, name: &str| {
        let theme = workspace::theme(app);
        let size = iced::Size::new(1040u32, 690u32);
        let mut ui = iced_runtime::UserInterface::build(
            app.view(),
            iced::Size::new(1040., 690.),
            Default::default(),
            &mut renderer,
        );
        let _ = ui.update(
            &[iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))],
            iced::mouse::Cursor::Unavailable,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut vec![],
        );
        ui.draw(
            &mut renderer,
            &theme,
            &Style {
                text_color: theme.palette().text,
            },
            iced::mouse::Cursor::Unavailable,
        );
        if name == "queue" {
            use iced::{
                mouse::{Button, Cursor, Event as Mouse},
                Event,
            };
            let mut messages = vec![];
            let _ = ui.update(
                &[
                    Event::Mouse(Mouse::ButtonPressed(Button::Left)),
                    Event::Mouse(Mouse::ButtonReleased(Button::Left)),
                ],
                Cursor::Available(iced::Point::new(570., 94.)),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            assert!(
                matches!(messages.as_slice(), [Message::Queue(Q::Start)]),
                "{messages:?}"
            );
        }
        let pixels = renderer.screenshot(size, 1., theme.palette().background);
        assert_eq!(pixels.len(), 1040 * 690 * 4);
        if let Some(output) = std::env::var_os("WORKBENCH_PREVIEW_DIR") {
            fs::write(PathBuf::from(output).join(format!("{name}.rgba")), pixels).unwrap();
        }
    };
    render(&app, "first");
    linked(&mut app);
    queue(&mut app, Q::AddAll);
    render(&app, "queue");
    for (tab, name) in [
        (Tab::Single, "single"),
        (Tab::Drafts, "drafts"),
        (Tab::Dirty, "failed"),
        (Tab::Gates, "results"),
        (Tab::Settings, "settings"),
    ] {
        app.active_tab = tab;
        render(&app, name);
    }
    app.open_transparency();
    render(&app, "notice");
}

#[test]
fn failed_folders_take_their_console_from_the_kit_manifest() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::write(
        dir.join("manifest.json"),
        b"\xef\xbb\xbf{\"profile\":\"series-x\"}",
    )
    .unwrap();
    fs::write(
        dir.join("run-info.json"),
        serde_json::json!({"code":CODE}).to_string(),
    )
    .unwrap();
    assert_eq!(
        failed_run_identity(dir, "bench-2026"),
        Some((CODE.into(), Some("X".into())))
    );
    assert_eq!(failed_run_identity(dir, "AV-AAA1-BB23_S_failed"), None);
}
#[test]
fn opt_out_blocks_a_cold_build_and_a_missing_game_blocks_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    let mut claim = expand_assignments(&claims().assignments)[0].clone();
    claim.snapshot_commit = "fff0001".into();
    let _ = app.update(Message::UseAssignment(claim));
    assert!(!app.active_ops.contains("fetch-build"));
    linked(&mut app);
    queue(&mut app, Q::Game(String::new()));
    queue(&mut app, Q::AddAll);
    queue(&mut app, Q::Start);
    assert_eq!(app.runner.phase, Phase::Idle);
    assert!(app.start_issue().unwrap().contains("game"));
}

#[test]
fn pause_or_upload_failure_keeps_next_job_and_saved_draft() {
    for error in [None, Some("Fixture disconnect".to_string())] {
        let temp = tempfile::tempdir().unwrap();
        let mut app = state(temp.path());
        linked(&mut app);
        queue(&mut app, Q::AddAll);
        queue(&mut app, Q::Start);
        if error.is_none() {
            queue(&mut app, Q::Pause);
        }
        let _ = app.update(Message::AssignmentsLoaded(Ok(claims())));
        assert_eq!(app.runner.phase, Phase::Running);
        let _ = app.update(Message::FairBenchFinished(
            true,
            "done".into(),
            Some(temp.path().join("fixture.zip").display().to_string()),
            Default::default(),
        ));
        assert_eq!(app.runner.phase, Phase::Saving);
        let draft = build_draft(
            &app.queue,
            &temp.path().join("fixture.zip"),
            CODE,
            "S",
            &BuildOptions::default(),
        )
        .unwrap();
        queue(&mut app, Q::Delivery(Ok((draft, error))));
        assert!(matches!(app.runner.phase, Phase::Paused(_)));
        assert!(!app.can_skip());
        assert_eq!(app.runner.completed, 1);
        assert_eq!(app.queue.list()[0].status, DraftStatus::Pending);
        let remaining = Settings::load_from(&app.settings_path).run_queue;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].console, "X");
        queue(&mut app, Q::Start);
        assert_eq!(app.runner.phase, Phase::Checking);
    }
}
#[test]
fn skip_applies_only_to_failed_front_job() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = state(temp.path());
    linked(&mut app);
    queue(&mut app, Q::AddAll);
    queue(&mut app, Q::Start);
    let _ = app.update(Message::AssignmentsLoaded(Err("Test disconnect".into())));
    assert!(app.can_skip());
    queue(&mut app, Q::Move(0, 1));
    assert!(!app.can_skip());
    queue(&mut app, Q::Move(1, 0));
    queue(&mut app, Q::Skip);
    assert_eq!(app.settings.run_queue[0].console, "X");
    assert_eq!(app.runner.phase, Phase::Checking);
}

#[test]
fn switching_servers_requires_an_explicit_unlink_and_preserves_local_files() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = state(temp.path());
    linked(&mut app);
    queue(&mut app, Q::AddAll);
    let old = app.settings.api_base_url.clone();
    let _ = app.update(Message::ApiBaseUrlChanged("http://localhost:9000".into()));
    assert_eq!(app.settings.api_base_url, old);
    let _ = app.update(Message::ForgetLocalPairing);
    assert!(app.linked());
    let _ = app.update(Message::ConfirmUnlinkClicked);
    let _ = app.update(Message::ForgetLocalPairing);
    assert!(app.settings.token.is_none() && app.settings.run_queue.is_empty());
    assert!(app.assignments.is_empty());
    assert!(Path::new(&app.settings.game_exe).is_file());
    let _ = app.update(Message::ApiBaseUrlChanged("http://localhost:9000".into()));
    assert_eq!(app.settings.api_base_url, "http://localhost:9000");
}
