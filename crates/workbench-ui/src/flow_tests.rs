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
        reviews: vec![],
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
    let virage_dir = app.builds_base_dir.join("tools").join("virage-v0.7.3-win-x64");
    fs::create_dir_all(&virage_dir).unwrap();
    fs::write(virage_dir.join("manifest.json"), b"{}").unwrap();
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
    for case in ["err", "cancelled", "no_zip"] {
        queue(&mut app, Q::Start);
        let _ = app.update(Message::AssignmentsLoaded(Ok(claims())));
        assert_eq!(app.runner.phase, Phase::Running);
        assert!(app.camera.active);
        let outcome = match case {
            "err" => Err("VIrage failed".into()),
            "cancelled" => {
                app.runner.aborting = true;
                Ok(recorded_flight_with_bundle(&app.builds_base_dir, "S", Some(CODE)))
            }
            _ => {
                let mut f = recorded_flight(&app.builds_base_dir);
                f.bundle_zip = None;
                Ok(f)
            }
        };
        let _ = app.update(Message::Camera(camera::Action::Finished(outcome)));
        assert!(matches!(app.runner.phase, Phase::Paused(_)));
        assert_eq!(app.settings.run_queue.len(), 2);
        assert!(!app.runner_busy());
        assert!(app.queue.list().is_empty());
    }
}
#[test]
fn local_freecam_run_never_takes_a_claim() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    let build = dir.path().join("build.exe");
    fs::write(&build, b"fixture").unwrap();
    app.fairbench_exe = build.display().to_string();
    let flight = recorded_flight_with_bundle(&app.builds_base_dir, "S", None);
    app.camera.active = true;
    app.active_run = Some(ActiveRunState {
        code: String::new(),
        expires_at: None,
        auto_send: false,
        screenshots: false,
        exe: build.display().to_string(),
        profile: "series-s".into(),
        started_at: "00:00:00".into(),
        pid: None,
    });
    let _ = app.update(Message::Camera(camera::Action::Finished(Ok(flight))));
    assert!(!app.runner_busy());
    assert!(app.run_code.is_empty());
    assert!(!app.input_path.is_empty());
    assert!(app.queue.list().is_empty());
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
fn two_console_run(port: Option<u16>, start_all: bool) {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let dir = tempfile::Builder::new()
            .prefix("workbench test ")
            .tempdir()
            .unwrap();
        let mut app = state(dir.path());
        if let Some(port) = port {
            app.settings.api_base_url = format!("http://127.0.0.1:{port}");
            if std::env::var_os("WORKBENCH_E2E_REVIEW").is_none() {
                let _ = app.update(Message::ToggleSetting(SettingToggle::AutoSend, true));
            }
            let _ = app.update(Message::PairCodeChanged("TESTLINK".into()));
            let _ = app.update(Message::ConnectAndLink);
            assert!(!app.settings.connect_activity);
            assert!(app.transparency_modal.open);
            let _ = app.update(Message::TransparencyCheckChanged(true));
            drive(&mut app, Message::AcceptTransparency(true), false).await;
        } else {
            linked(&mut app)
        }
        assert!(app.linked(), "{:?}", app.toast);
        assert_eq!(app.assignments.len(), 2, "{:?}", app.toast);
        if port.is_some() && std::env::var_os("WORKBENCH_E2E_CAMERA").is_some() {
            let flight = recorded_flight(&app.builds_base_dir);
            app.camera.history.push(flight);
            drive(&mut app, Message::Camera(camera::Action::Share(0)), false).await;
            assert!(app.camera.history[0].sent, "{:?}", app.toast);
            assert!(app.queue.list().is_empty());
        }
        let start = if start_all {
            Q::StartAll
        } else {
            queue(&mut app, Q::AddAll);
            queue(&mut app, Q::Move(1, 0));
            Q::Start
        };
        let expected_order = if start_all { ["S", "X"] } else { ["X", "S"] };
        if port.is_some() {
            drive(&mut app, Message::Queue(start), false).await;
        } else {
            queue(&mut app, start);
            let mut task = app.update(Message::AssignmentsLoaded(Ok(claims())));
            drop(task);
            for console in expected_order {
                assert_eq!(app.runner.phase, Phase::Running, "{:?}", app.toast);
                assert!(app.camera.active);
                let flight =
                    recorded_flight_with_bundle(&app.builds_base_dir, console, Some(CODE));
                task = app.update(Message::Camera(camera::Action::Finished(Ok(flight))));
                assert_eq!(app.runner.phase, Phase::Saving, "{:?}", app.toast);
                if let Some(mut stream) = iced_runtime::task::into_stream(task) {
                    while let Some(action) = stream.next().await {
                        if let iced_runtime::Action::Output(msg) = action {
                            let next = app.update(msg);
                            if app.runner.phase == Phase::Checking
                                && app.active_ops.contains("assignments")
                            {
                                drop(next);
                                let _ = app.update(Message::AssignmentsLoaded(Ok(claims())));
                            }
                        }
                    }
                }
            }
            app.drafts = app.queue.list();
        }
        assert_eq!(app.runner.phase, Phase::Idle, "{:?}", app.toast);
        assert_eq!(app.runner.completed, 2);
        assert!(Settings::load_from(&app.settings_path).run_queue.is_empty());
        assert_eq!(app.drafts.len(), 2);
        if port.is_some() && !app.settings.auto_send_runs {
            assert!(app.drafts.iter().all(|d| d.status == DraftStatus::Pending));
            assert!(app.assignments.iter().all(|s| !app.available_run(s)));
            let id = app.drafts[0].id.clone();
            let _ = app.update(Message::ReviewDraft(id.clone()));
            assert_eq!(app.active_tab, Tab::Drafts);
            assert_eq!(app.selected_draft.as_ref(), Some(&id));
            drive(&mut app, Message::SendDraft(id), false).await;
            assert_eq!(
                app.drafts
                    .iter()
                    .filter(|d| d.status == DraftStatus::Sent)
                    .count(),
                1
            );
            drive(&mut app, Message::BatchSendPending, false).await;
        }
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
            assert!(d.files.iter().any(|f| f.name == "freecam.json" || f.name == "frames.csv"));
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
    two_console_run(None, false)
}
#[cfg(windows)]
#[test]
#[ignore = "requires a local Activity API with a disposable TESTLINK pairing and BOTH claim"]
fn paired_queue_to_local_bot() {
    two_console_run(
        Some(
            std::env::var("WORKBENCH_E2E_PORT")
                .unwrap()
                .parse()
                .unwrap(),
        ),
        std::env::var_os("WORKBENCH_E2E_START_ALL").is_some(),
    )
}

#[test]
fn render_workbench_at_minimum_size() {
    use iced::advanced::renderer::{Headless, Style};
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    for font in appearance::FONTS {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(std::borrow::Cow::Borrowed(font));
    }
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        appearance::UI,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut render = |app: &AppState, name: &str| {
        let theme = appearance::theme(app);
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
        if matches!(
            name,
            "queue" | "ready" | "colors" | "pairing" | "single" | "results"
        ) {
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
                Cursor::Available(match name {
                    "single" => iced::Point::new(150., 602.),
                    "results" => iced::Point::new(820., 380.),
                    "colors" => iced::Point::new(700., 92.),
                    "pairing" => iced::Point::new(531., 380.),
                    _ => iced::Point::new(570., 94.),
                }),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            match name {
                "single" => assert!(
                    matches!(
                        messages.as_slice(),
                        [Message::Camera(camera::Action::Launch)]
                    ),
                    "{messages:?}"
                ),
                "results" => assert!(
                    matches!(
                        messages.as_slice(),
                        [Message::Camera(camera::Action::Share(0))]
                    ),
                    "{messages:?}"
                ),
                "ready" => assert!(
                    matches!(messages.as_slice(), [Message::Queue(Q::StartAll)]),
                    "{messages:?}"
                ),
                "colors" => assert!(
                    matches!(
                        messages.as_slice(),
                        [Message::SelectAccent(appearance::Accent("cyan", _))]
                    ),
                    "{messages:?}"
                ),
                "pairing" => assert!(
                    matches!(messages.as_slice(), [Message::ConnectAndLink]),
                    "{messages:?}"
                ),
                _ => assert!(
                    matches!(messages.as_slice(), [Message::Queue(Q::Start)]),
                    "{messages:?}"
                ),
            }
        }
        let pixels = renderer.screenshot(size, 1., theme.palette().background);
        assert_eq!(pixels.len(), 1040 * 690 * 4);
        if let Some(output) = std::env::var_os("WORKBENCH_PREVIEW_DIR") {
            let dir = PathBuf::from(output);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("{name}.rgba")), pixels).unwrap();
        }
    };
    let game = std::mem::take(&mut app.settings.game_exe);
    render(&app, "first");
    app.settings.game_exe = game;
    let _ = app.update(Message::TogglePalette);
    render(&app, "colors");
    let _ = app.update(Message::TogglePalette);
    app.pair_code = "EXAMPLE".into();
    render(&app, "pairing");
    app.pair_code.clear();
    linked(&mut app);
    render(&app, "ready");
    queue(&mut app, Q::AddAll);
    render(&app, "queue");
    let _ = app.update(Message::SelectAccent(appearance::ACCENTS[5]));
    render(&app, "cyan");
    app.camera
        .history
        .push(recorded_flight(&app.builds_base_dir));
    let preview_exe = dir.path().join("mothercore.exe");
    fs::write(&preview_exe, b"render fixture").unwrap();
    app.fairbench_exe = preview_exe.display().to_string();
    for (tab, name) in [
        (Tab::Single, "single"),
        (Tab::Import, "import"),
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
        let flight = recorded_flight_with_bundle(&app.builds_base_dir, "S", Some(CODE));
        let zip_path = flight.bundle_zip.clone().unwrap();
        let _ = app.update(Message::Camera(camera::Action::Finished(Ok(flight))));
        assert_eq!(app.runner.phase, Phase::Saving);
        let draft = build_draft(
            &app.queue,
            &zip_path,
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

#[test]
fn site_accents_persist_without_touching_game_or_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    queue(&mut app, Q::AddAll);
    assert_eq!(
        appearance::theme(&app).palette().primary,
        iced::color!(0xff4fa3)
    );
    for accent in appearance::ACCENTS {
        let _ = app.update(Message::SelectAccent(accent));
        let restored = Settings::load_from(&app.settings_path);
        assert_eq!(appearance::Accent::for_settings(&restored), accent);
        assert_eq!(appearance::theme(&app).palette().primary, accent.1);
        assert_eq!(restored.run_queue.len(), 2);
        assert_eq!(restored.game_exe, app.settings.game_exe);
    }
    let legacy: Settings = serde_json::from_str(r#"{"game_exe":"game.exe"}"#).unwrap();
    assert_eq!(legacy.accent, "pink");
    app.settings.accent = "unsupported".into();
    assert_eq!(
        appearance::theme(&app).palette().primary,
        iced::color!(0xff4fa3)
    );
}
#[test]
fn cancelling_first_link_keeps_network_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    let _ = app.update(Message::PairCodeChanged("SAMPLE".into()));
    let _ = app.update(Message::ConnectAndLink);
    assert!(app.transparency_modal.open);
    let _ = app.update(Message::CloseTransparencyModal);
    let _ = app.update(Message::AcceptTransparency(true));
    assert!(!app.settings.transparency_accepted && !app.settings.connect_activity);
    assert!(!app.active_ops.contains("pair"));
}
#[test]
fn start_all_skips_completed_pending_manual_and_expired_work() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = state(temp.path());
    linked(&mut app);
    let mut expired = app.assignments[1].clone();
    expired.claim_id = 12;
    expired.expires_at = app.now_unix - 5;
    app.assignments.push(expired);
    let mut manual = app.assignments[1].clone();
    manual.claim_id = 15;
    manual.repo_url.clear();
    app.assignments.push(manual);
    let pending = build_draft(
        &app.queue,
        &temp.path().join("fixture.zip"),
        CODE,
        "S",
        &BuildOptions::default(),
    )
    .unwrap();
    app.drafts.push(pending);
    let mut done = app.drafts[0].clone();
    done.status = DraftStatus::Sent;
    done.run_code = "AV-1111222233334444".into();
    let mut sent = app.assignments[0].clone();
    sent.run_code = done.run_code.clone();
    app.assignments.push(sent);
    app.drafts.push(done);
    queue(&mut app, Q::StartAll);
    assert_eq!(app.settings.run_queue, vec![app.assignments[1].clone()]);
    assert_eq!(app.runner.phase, Phase::Checking);
}
#[test]
fn import_never_triggers_a_clone() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = state(temp.path());
    linked(&mut app);
    let _ = app.update(Message::FileDropped(temp.path().join("fixture.zip")));
    let _ = app.update(Message::RunCodeChanged(CODE.into()));
    assert_eq!(app.active_tab, Tab::Import);
    assert!(!app.runner_busy());
    assert_eq!(app.build_expires_at, Some(app.assignments[0].expires_at));
    let _ = app.update(Message::LocalRun);
    assert!(app.run_code.is_empty() && app.input_path.is_empty());
}

fn recorded_flight_with_bundle(
    root: &Path,
    console: &str,
    run_code: Option<&str>,
) -> workbench_core::flight::FlightResult {
    use workbench_core::flight::{export_flight_result_bundle, Flight};
    let dir = root.join(format!("flights/20261220T123000_{console}"));
    let run = dir.join("reference-run");
    fs::create_dir_all(&run).unwrap();
    let data = serde_json::json!({
        "status":"complete",
        "track":{"name":"virage-reference","sha256":"2bac4a4037b3751c0e63d00b4e2539532c882459bea67dd40f024c6a37cb428c"},
        "passes":(1..=6).map(|index|serde_json::json!({"index":index,"name":"day-night","part":format!("zone-{index}"),"status":"complete"})).collect::<Vec<_>>()
    });
    fs::write(run.join("run.json"), data.to_string()).unwrap();
    fs::write(
        run.join("frames.csv"),
        "pass,frametime_ms\n1,20\n2,21\n3,18\n4,17\n5,23\n6,20\n",
    )
    .unwrap();
    let mut result = Flight {
        native: workbench_core::flight::NativeVirageConfig {
            tools_root: dir.clone(),
            track: "virage-reference".into(),
            executable: dir.join("workbench.exe"),
            game_exe: dir.join("game.exe"),
            profile: if console == "X" { "series-x" } else { "series-s" }.into(),
            cache_dir: dir.join("cache"),
            runs_dir: dir.clone(),
            title_settings_dir: None,
            env_prefixes: vec!["LARP_".into()],
            extra_env: Vec::new(),
            remove_env: Vec::new(),
            title_args: Vec::new(),
            startup_timeout_secs: 60,
            mods_dir_fallback: None,
            use_mods_dir: false,
            no_inject: false,
            run_id: None,
        },
        dir,
        build: "workbench".into(),
        console: console.into(),
        parity: workbench_core::flight::FlightParityMeta::default(),
        cache_clean: None,
        mods_dir: None,
    }
    .finish_pass(true, false)
    .unwrap();
    assert!(result.complete());
    result.claim = run_code.map(|_| (1, 1));
    let zip = export_flight_result_bundle(&result, &Default::default(), run_code, None).unwrap();
    result.bundle_zip = Some(zip);
    result.save().unwrap();
    result
}

fn recorded_flight(root: &Path) -> workbench_core::flight::FlightResult {
    recorded_flight_with_bundle(root, "S", Some(CODE))
}

#[test]
fn contaminated_camera_names_the_zone_and_keeps_the_share_button_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let mut flight = recorded_flight(dir.path());
    flight.envelope.status = serde_json::from_str(r#""contaminated""#).unwrap();
    flight.envelope.passes[4].status = Some(flight.envelope.status.clone());
    assert!(flight.receipt().is_none());
    assert!(flight.label().contains("contaminated"), "{}", flight.label());
    assert!(flight.label().contains("5 of 6 zones"), "{}", flight.label());
}

#[test]
fn camera_delivery_never_submits_a_draft_or_loses_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    let flight = recorded_flight(&app.builds_base_dir);
    let report = flight.receipt().unwrap();
    assert_eq!(report["frames"], 6);
    assert_eq!(report["zones"], 6);
    assert!(!report.to_string().contains("reference-run"));
    assert_eq!(flight.envelope.passes[0].name.as_deref(), Some("zone-1"));
    app.camera.active = true;
    let _ = app.update(Message::Camera(camera::Action::Finished(Ok(flight))));
    assert_eq!(app.active_tab, Tab::Gates);
    assert!(app.queue.list().is_empty());
    let _ = app.view();
    app.settings.run_queue = app.assignments.clone();
    app.runner.phase = Phase::Running;
    app.camera.active = true;
    let _ = app.update(Message::Camera(camera::Action::Finished(Err(
        "Missing counters".into(),
    ))));
    assert!(matches!(app.runner.phase, Phase::Paused(_)));
    assert_eq!(app.settings.run_queue.len(), 2);
    assert!(app.queue.list().is_empty());
}

#[test]
fn freecam_queue_saves_scrubbed_series_bundle_draft_directly() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    linked(&mut app);
    let exe = dir.path().join("build.exe");
    fs::write(&exe, b"fixture").unwrap();
    app.fairbench_exe = exe.display().to_string();
    app.settings.run_queue = app.assignments.clone();
    app.run_code = CODE.into();
    app.runner.phase = Phase::Running;
    app.camera.active = true;
    app.active_run = Some(ActiveRunState {
        code: CODE.into(),
        expires_at: None,
        auto_send: false,
        screenshots: false,
        exe: exe.display().to_string(),
        profile: "series-s".into(),
        started_at: "12:00:00".into(),
        pid: None,
    });
    let _ = app.update(Message::Camera(camera::Action::Finished(Ok(
        recorded_flight_with_bundle(&app.builds_base_dir, "S", Some(CODE)),
    ))));
    assert!(!app.camera.active);
    assert_eq!(app.runner.phase, Phase::Saving);
    assert!(app.active_ops.contains("fairbench-auto-send"));
    assert!(app.active_run.is_none());
    assert_eq!(app.settings.run_queue.len(), 2);
}

#[cfg(windows)]
#[test]
#[ignore = "requires an isolated portable home, a real Windows game and a supported port"]
fn full_camera_to_results() {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let home = PathBuf::from(std::env::var_os("WORKBENCH_FLIGHT_HOME").unwrap());
        assert!(home.is_absolute());
        assert_eq!(Settings::app_data_dir(), home);
        assert!(!home.join("settings.json").exists());
        let (mut app, boot) = AppState::boot_with_log_path(home.join("logs/camera.log"));
        drop(boot);
        app.active_ops.clear();
        app.settings = Settings {
            game_exe: std::env::var("WORKBENCH_GAME_EXE").unwrap(),
            ..Settings::default()
        };
        assert!(!app.linked());
        let _ = app.update(Message::LocalRun);
        let _ = app.update(Message::FairbenchExeChanged(
            std::env::var("WORKBENCH_FULL_EXE").unwrap(),
        ));
        assert_eq!(app.camera_issue(), None);
        let mut tasks = vec![app.update(Message::Camera(camera::Action::Launch))];
        assert!(app.camera.active);
        let mut delivered = false;
        while let Some(task) = tasks.pop() {
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            loop {
                match tokio::time::timeout(std::time::Duration::from_secs(1), stream.next()).await {
                    Ok(Some(iced_runtime::Action::Output(message))) => {
                        if let Message::Camera(camera::Action::Finished(outcome)) = &message {
                            let r = outcome
                                .as_ref()
                                .expect("camera run failed to produce a report");
                            println!("VIrage {} {}", r.dir.display(), r.label());
                            delivered = r.complete();
                        }
                        tasks.push(app.update(message));
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => app.drain_fairbench_log(),
                }
            }
        }
        assert!(app.active_run.is_none() && !app.runner_busy());
        assert!(app.queue.list().is_empty() && app.input_path.is_empty());
        assert_eq!(app.active_tab, Tab::Gates);
        let _ = app.view();
        assert!(delivered && app.camera.history[0].complete());
    });
}

#[cfg(windows)]
#[test]
fn refresh_saves_an_extension_and_does_not_repeat_a_saved_run() {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut app = state(dir.path());
        linked(&mut app);
        queue(&mut app, Q::AddAll);
        let code = app.settings.run_queue[0].run_code.clone();
        let console = app.settings.run_queue[0].console.clone();
        let mut draft = build_draft(
            &app.queue, &dir.path().join("fixture.zip"), &code, &console,
            &BuildOptions::default(),
        ).unwrap();
        draft.expires_at = Some(1);
        app.queue.save(&draft).unwrap();
        app.drafts = app.queue.list();
        assert_eq!(app.drafts[0].status, DraftStatus::DeadExpired);
        app.settings.run_queue[1].snapshot_commit = "abcdef2".into();
        let second = app.settings.run_queue[1].clone();
        let mut resp = claims();
        resp.assignments[0].expires_at += 86400;
        let deadline = resp.assignments[0].expires_at;
        app.runner.phase = Phase::Checking;
        drive(&mut app, Message::AssignmentsLoaded(Ok(resp)), true).await;
        assert!(matches!(app.runner.phase, Phase::Paused(_)));
        assert!(!app.draft_busy());
        let fresh = app.queue.load(&draft.id).unwrap();
        assert_eq!(fresh.status, DraftStatus::Pending);
        assert_eq!(fresh.expires_at, Some(deadline));
        assert_eq!(app.settings.run_queue[0].expires_at, deadline);
        assert_eq!(app.settings.run_queue[1], second);
        assert_eq!(Settings::load_from(&app.settings_path).run_queue, app.settings.run_queue);
        assert!(!dir.path().join("order.txt").exists());
    });
}

#[test]
fn standalone_mode_without_discord_bot_enables_downloads_clones_and_shows_local_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    assert!(!app.settings.connect_activity);
    assert!(app.settings.token.is_none());
    assert!(!app.linked());
    assert!(!app.settings.tool_downloads_enabled());

    // Without downloads opt-in or Connect, cloning a custom URL is refused pre-socket.
    let _ = app.update(Message::CustomRepoUrlChanged(
        "https://github.com/test/port".into(),
    ));
    let _ = app.update(Message::CloneCustomRepoClicked);
    assert!(!app.active_ops.contains("fetch-build"));

    // Enabling verified tool downloads opens the transparency modal without forcing Settings or Discord Connect.
    app.active_tab = Tab::Single;
    let _ = app.update(Message::Camera(camera::Action::Downloads(true)));
    assert_eq!(app.active_tab, Tab::Single);
    assert!(app.transparency_modal.open);
    assert!(app.transparency_modal.download_tools_after_accept);
    assert!(!app.settings.connect_activity);

    let _ = app.update(Message::TransparencyCheckChanged(true));
    let _ = app.update(Message::AcceptTransparency(true));
    assert!(!app.transparency_modal.open);
    assert!(app.settings.transparency_accepted);
    assert!(app.settings.download_tools);
    assert!(app.settings.tool_downloads_enabled());
    assert!(!app.settings.connect_activity);
    assert!(!app.linked());

    // Now standalone Clone URL starts a build fetch without Discord Connect.
    let _ = app.update(Message::CloneCustomRepoClicked);
    assert!(app.active_ops.contains("fetch-build"));
    assert_eq!(app.build_status, "cloning custom repo…");
    app.active_ops.remove("fetch-build");

    // Local 2-pass Freecam completion switches straight to Results while keeping the exported bundle ZIP in input_path.
    let build = dir.path().join("build.exe");
    fs::write(&build, b"fixture").unwrap();
    app.fairbench_exe = build.display().to_string();
    let flight = recorded_flight_with_bundle(&app.builds_base_dir, "S", None);
    let zip = flight.bundle_zip.clone().unwrap().display().to_string();
    app.camera.active = true;
    let _ = app.update(Message::Camera(camera::Action::Finished(Ok(flight))));
    assert_eq!(app.active_tab, Tab::Gates);
    assert_eq!(app.input_path, zip);
    assert!(app.queue.list().is_empty());
}

#[test]
fn release_url_fetches_standalone_and_cancel_sets_flag() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    app.settings.download_tools = true;
    app.settings.transparency_accepted = true;
    assert!(!app.settings.connect_activity);

    let _ = app.update(Message::CustomRepoUrlChanged(
        "https://github.com/cixxwastaken/larp-rtx/releases/tag/v0.4.1".into(),
    ));
    let _ = app.update(Message::CloneCustomRepoClicked);
    assert!(app.active_ops.contains("fetch-build"));
    assert_eq!(app.build_status, "fetching release…");
    assert!(!app.build_cancel.load(std::sync::atomic::Ordering::SeqCst));

    let _ = app.update(Message::CancelBuildFetch);
    assert!(app.build_cancel.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(app.build_status, "cancelling build…");
    app.active_ops.remove("fetch-build");
}

#[test]
fn abort_fairbench_without_pid_cancels_active_freecam_and_clears_pending() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = state(dir.path());
    app.camera.active = true;
    app.camera.cancel = Arc::new(AtomicBool::new(false));
    app.camera
        .pending_consoles
        .push_back("series-x".to_string());
    app.active_run = Some(ActiveRunState {
        code: String::new(),
        expires_at: None,
        auto_send: false,
        screenshots: false,
        exe: "build.exe".into(),
        profile: "series-s".into(),
        started_at: "00:00:00".into(),
        pid: None,
    });
    if let Ok(mut pid) = app.fairbench_pid.lock() {
        *pid = None;
    }

    let _ = app.update(Message::AbortFairBench);
    assert!(app.camera.cancel.load(Ordering::SeqCst));
    assert!(app.runner.aborting);
    assert!(app.camera.pending_consoles.is_empty());
}

#[cfg(windows)]
#[test]
fn single_run_both_with_run_code_saves_series_s_draft_and_starts_series_x() {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut app = state(dir.path());
        linked(&mut app);
        let spec = app.assignments[0].clone();
        let target = build_target_for_spec(&spec, &[]).unwrap();
        let exe = ready_exe_for_target(&app.builds_base_dir, &target).unwrap();
        app.fairbench_exe = exe.display().to_string();
        app.run_code = CODE.to_string();
        app.fairbench_console = "BOTH".to_string();
        app.camera.active = true;
        app.camera
            .pending_consoles
            .push_back("series-x".to_string());
        app.active_run = Some(ActiveRunState {
            code: CODE.to_string(),
            expires_at: Some(spec.expires_at),
            auto_send: false,
            screenshots: false,
            exe: exe.display().to_string(),
            profile: "series-s".into(),
            started_at: "00:00:00".into(),
            pid: None,
        });

        let flight = recorded_flight_with_bundle(&app.builds_base_dir, "S", Some(CODE));
        let task = app.update(Message::Camera(camera::Action::Finished(Ok(flight))));
        // Should immediately start series-x AND batch save_result for series-s.
        assert!(app.camera.pending_consoles.is_empty());
        assert!(app.camera.active);
        assert_eq!(
            app.active_run.as_ref().map(|r| r.profile.as_str()),
            Some("series-x")
        );
        assert!(app.active_ops.contains("fairbench-auto-send"));

        // Drive only the QueueAction::Delivery output so save_result finishes without spawning virage.exe.
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(Message::Queue(Q::Delivery(res))) = action {
                    let _ = app.update(Message::Queue(Q::Delivery(res)));
                    break;
                }
            }
        }
        let drafts = app.queue.list();
        assert_eq!(drafts.len(), 1, "expected Series S draft to be saved");
        assert_eq!(drafts[0].console, "S");
        assert_eq!(drafts[0].run_code, CODE);
    });
}
