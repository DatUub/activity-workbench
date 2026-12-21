// SPDX-License-Identifier: GPL-3.0-or-later
//! Freecam runs use their own receipts and never satisfy a FairBench claim.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use workbench_core::flight::{flights, Flight, FlightResult};

#[derive(Default)]
pub(super) struct CameraState {
    pub active: bool,
    pub cancel: Arc<AtomicBool>,
    pub history: Vec<FlightResult>,
    pub last_line: String,
    started: Option<std::time::Instant>,
    recorded: u8,
    phase: Option<&'static str>,
}

impl CameraState {
    // The track list is a preview. Only a finish event advances the
    // counter. The final report still decides validity.
    pub(super) fn observe(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with("Run: ") {
            self.started.get_or_insert_with(std::time::Instant::now);
        }
        if let Some((index, event)) = line
            .strip_prefix("Flyover: pass ")
            .and_then(|s| s.split_once("/6 "))
            .and_then(|(n, event)| Some((n.parse::<u8>().ok()?, event)))
            .filter(|(n, _)| *n == self.recorded + 1 && *n <= 6)
        {
            self.phase = match event {
                "setup teleport" => Some("Setting up"),
                "phase warmup" => Some("Warming up"),
                "phase flight" => Some("Flying"),
                "checkpoint quarter" => Some("Flying 25%"),
                "checkpoint half" => Some("Flying 50%"),
                "checkpoint three_quarters" => Some("Flying 75%"),
                "finish flyover" => {
                    self.recorded = index;
                    None
                }
                _ => self.phase,
            };
        }
        if let Some(index) = line
            .strip_prefix("Pass ")
            .and_then(|s| s.strip_suffix("/6 recorded"))
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|n| *n == self.recorded + 1 && *n <= 6)
        {
            self.recorded = index;
            self.phase = None;
        }
        self.last_line = truncate_status_line(line, 135);
    }

    pub(super) fn progress(&self) -> String {
        let Some(started) = self.started.filter(|_| self.active) else {
            return self.last_line.clone();
        };
        let elapsed = started.elapsed().as_secs();
        let time = format!("{}:{:02} elapsed", elapsed / 60, elapsed % 60);
        if let Some(phase) = self.phase {
            return format!("{time}  |  Zone {}/6  |  {phase}", self.recorded + 1);
        }
        match self.recorded {
            0 => format!("{time}  |  Waiting for zone 1/6. First launch can take longer while shaders compile."),
            6 => format!("{time}  |  6/6 zones finished. Checking results."),
            n => format!("{time}  |  {n}/6 zones finished. Waiting for zone {}/6.", n + 1),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Action {
    Launch,
    QueueFirst(bool),
    Downloads(bool),
    Finished(Result<FlightResult, String>),
    History(Vec<FlightResult>),
    Open(usize),
    Share(usize),
    Shared(Result<PathBuf, String>),
}
fn msg(action: Action) -> Message {
    Message::Camera(action)
}

impl AppState {
    pub(super) fn refresh_flights(&self) -> Task<Message> {
        let home = self.builds_base_dir.clone();
        Task::perform(blocking(move || Ok(flights(&home))), |v| {
            msg(Action::History(v.unwrap_or_default()))
        })
    }

    pub(super) fn camera_action(&mut self, action: Action) -> Task<Message> {
        use Action::*;
        match action {
            Launch
                if !self.runner_busy()
                    && !self.active_ops.contains("pair")
                    && !self.active_ops.contains("unlink") =>
            {
                return self.start_camera()
            }
            QueueFirst(value) if !self.runner_busy() => {
                self.settings.camera_first = value;
                self.save_settings();
            }
            Downloads(value) if !self.runner_busy() => {
                if value && !self.settings.transparency_accepted {
                    self.open_transparency();
                    self.transparency_modal.download_tools_after_accept = true;
                    return Task::none();
                }
                self.settings.download_tools = value;
                self.save_settings();
                if value && self.site_builds.is_empty() && !self.runner_busy() {
                    return self.site_builds_task(false);
                }
            }
            History(list) => self.camera.history = list,
            Open(i) => {
                if let Some(r) = self.camera.history.get(i) {
                    let path = r.dir.clone();
                    return Task::perform(
                        blocking(move || open_log_folder(&path)),
                        Message::ExternalLinkResult,
                    );
                }
            }
            Share(i)
                if self.linked()
                    && !self.active_ops.contains("share-flight")
                    && !self.runner_busy() =>
            {
                if let Some(mut flight) = self
                    .camera
                    .history
                    .get(i)
                    .cloned()
                    .filter(|r| r.receipt().is_some())
                {
                    self.active_ops.insert("share-flight".into());
                    let client = self.client();
                    return Task::perform(
                        blocking(move || {
                            client
                                .send_camera_summary(&flight)
                                .map_err(|e| e.to_string())?;
                            flight.sent = true;
                            flight.save()?;
                            Ok(flight.dir)
                        }),
                        |r| msg(Shared(r)),
                    );
                }
            }
            Shared(outcome) => {
                self.active_ops.remove("share-flight");
                match outcome {
                    Ok(dir) => {
                        if let Some(r) = self.camera.history.iter_mut().find(|f| f.dir == dir) {
                            r.sent = true;
                        }
                        self.log(
                            ToastKind::Success,
                            "Flight summary shared. Check /workbench status in Discord.",
                        );
                    }
                    Err(e) => self.log(
                        ToastKind::Error,
                        format!("Summary saved locally. Share failed. {e}"),
                    ),
                }
            }
            Finished(result) if self.camera.active => {
                let queued = self.runner.phase == Phase::Running;
                self.camera.active = false;
                self.active_run = None;
                self.active_ops.remove("fairbench");
                self.drain_fairbench_log();
                if let Ok(mut pid) = self.fairbench_pid.lock() {
                    *pid = None
                }
                let cancelled = self.runner.aborting || self.camera.cancel.load(Ordering::SeqCst);
                self.runner.aborting = false;
                let has_report = result.is_ok();
                let (ok, label) = match result {
                    Ok(f) => {
                        let ok = f.complete();
                        let detail = f.label();
                        self.camera.history.insert(0, f);
                        (ok, detail)
                    }
                    Err(e) => (false, e),
                };
                let label = if cancelled {
                    "Freecam stopped. Nothing sent.".into()
                } else {
                    label
                };
                self.camera.last_line = label.clone();
                if queued && (!ok || cancelled) {
                    return self.pause_run(format!("Freecam stopped. {label} Disable freecam to resume with the standard test only."));
                }
                self.log(
                    if ok && !cancelled {
                        ToastKind::Success
                    } else {
                        ToastKind::Warning
                    },
                    label,
                );
                if queued {
                    // The standard test alone owns the draft, upload and queue advancement.
                    return self.launch_fairbench_task();
                }
                if has_report && !cancelled {
                    self.active_tab = Tab::Gates;
                    return self.refresh_gate_runs_task();
                }
            }
            _ => {}
        }
        Task::none()
    }

    pub(super) fn start_camera(&mut self) -> Task<Message> {
        if self.active_run.is_some() {
            return Task::none();
        }
        if let Some(reason) = self.camera_issue() {
            if self.runner.busy() {
                return self.pause_run(reason);
            }
            self.log(ToastKind::Warning, reason);
            return Task::none();
        }
        let exe = PathBuf::from(self.fairbench_exe.trim());
        let home = self.builds_base_dir.clone();
        let profile = resolve_fairbench_launch_profile(
            &self.assignments,
            &self.run_code,
            &normalized_console_or_s(&self.fairbench_console),
        )
        .to_owned();
        let code = self.run_code.trim().to_ascii_uppercase();
        let selected = self.assignments.iter().find(|s| {
            s.run_code == code
                && console_from_fairbench_profile(&profile).as_deref() == Some(s.console.as_str())
        });
        let claim = selected.and_then(|s| {
            let target = build_target_for_spec(s, &self.site_builds)?;
            (ready_exe_for_target(&home, &target).as_ref() == Some(&exe))
                .then_some((s.claim_id, s.build_id))
        });
        if !code.is_empty() && claim.is_none() {
            let reason = "Select the claim's compiled build or clear the code to fly locally.";
            if self.runner.busy() {
                return self.pause_run(reason);
            }
            self.log(ToastKind::Warning, reason);
            return Task::none();
        }
        if let Ok(mut buf) = self.fairbench_log_buffer.lock() {
            buf.clear()
        }
        if let Ok(mut slot) = self.fairbench_pid.lock() {
            *slot = None
        }
        self.fairbench_live_telemetry = None;
        self.camera.active = true;
        self.camera.started = None;
        self.camera.recorded = 0;
        self.camera.phase = None;
        self.camera.last_line = "Preparing freecam and verifying its tools".into();
        self.camera.cancel = Arc::new(AtomicBool::new(false));
        self.runner.aborting = false;
        self.active_ops.insert("fairbench".into());
        self.active_run = Some(ActiveRunState {
            code,
            expires_at: self.build_expires_at,
            auto_send: false,
            screenshots: false,
            exe: exe.display().to_string(),
            profile: profile.clone(),
            started_at: now_hms(),
            pid: None,
        });
        let log = self.fairbench_log_buffer.clone();
        let slot = self.fairbench_pid.clone();
        let cancel = self.camera.cancel.clone();
        let settings = self.settings.clone();
        Task::perform(
            blocking(move || {
                let mut flight = Flight::prepare_for_run(
                    &home,
                    &exe,
                    &settings,
                    &profile,
                    claim.is_some(),
                    &mut |line| push_shared_line(&log, line),
                )?;
                if cancel.load(Ordering::SeqCst) {
                    return Err("Cancelled".into());
                }
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    flight.command.creation_flags(0x08000000);
                }
                let mut child = {
                    let mut pid = slot.lock().map_err(|_| "Runner lock unavailable")?;
                    if cancel.load(Ordering::SeqCst) {
                        return Err("Cancelled".into());
                    }
                    let child = flight
                        .command
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .spawn()
                        .map_err(|e| format!("VIrage launch failed. {e}"))?;
                    *pid = Some(child.id());
                    child
                };
                let err_log = log.clone();
                let stderr = child.stderr.take().unwrap();
                let errors = std::thread::spawn(move || read_lines(stderr, &err_log));
                read_lines(child.stdout.take().unwrap(), &log);
                let status = child.wait().map_err(|e| e.to_string())?;
                if let Ok(mut pid) = slot.lock() {
                    *pid = None
                }
                let _ = errors.join();
                if let Err(reason) = flight.cleanup_after_exit() {
                    push_shared_line(&log, reason);
                }
                if cancel.load(Ordering::SeqCst) {
                    return Err("Cancelled".into());
                }
                let mut result = flight.finish(status.success())?;
                if claim.is_some() {
                    result.claim = claim;
                    result.save()?;
                }
                Ok(result)
            }),
            |out| msg(Action::Finished(out)),
        )
    }
    pub(super) fn downloads_control(&self) -> Element<'_, Message> {
        checkbox(self.settings.tool_downloads_enabled())
            .label("Download missing verified tools from GitHub and NuGet")
            .on_toggle_maybe((!self.runner_busy()).then_some(|v| msg(Action::Downloads(v))))
            .size(16)
            .text_size(14)
            .into()
    }
    pub(super) fn camera_view(&self) -> Element<'_, Message> {
        let mut list=iced::widget::column![text("Freecam flights").font(appearance::DISPLAY).size(21),
            text("Unranked. Sharing sends the claim, build, console, track and frame statistics only.").size(14).color(appearance::MUTED)].spacing(8);
        for (i, r) in self.camera.history.iter().enumerate() {
            let mut actions = row![
                text(r.label()).size(15).width(Length::Fill),
                button("Files").on_press(msg(Action::Open(i)))
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            if r.sent {
                actions = actions.push(text("Shared").size(14))
            } else if r.receipt().is_some() {
                actions = actions.push(
                    button("Share with bot").on_press_maybe(
                        (!self.runner_busy()
                            && self.linked()
                            && !self.active_ops.contains("share-flight"))
                        .then_some(msg(Action::Share(i))),
                    ),
                )
            } else if r.complete() && r.claim.is_none() {
                actions = actions.push(text("Local flight").size(13).color(appearance::MUTED))
            }
            let name = r.dir.file_name().unwrap_or_default().to_string_lossy();
            let when = chrono::NaiveDateTime::parse_from_str(&name, "%Y%m%dT%H%M%S%.fZ")
                .map(|d| d.format("%d %b %Y   %H:%M UTC").to_string())
                .unwrap_or_default();
            list = list
                .push(text(when).size(12).color(appearance::MUTED))
                .push(actions);
            if r.complete() {
                let zones = r
                    .envelope
                    .passes
                    .iter()
                    .map(|p| {
                        let title = p.name.as_deref().unwrap_or("Zone");
                        if let Some(fps) = p.avg_fps {
                            format!("{title} {fps:.1}")
                        } else {
                            title.to_owned()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" / ");
                list = list.push(text(zones).size(13));
            }
        }
        card(list)
    }
}

fn read_lines(reader: impl Read, buffer: &Arc<Mutex<VecDeque<String>>>) {
    for bytes in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
        push_shared_line(
            buffer,
            String::from_utf8_lossy(&bytes).trim_end().to_owned(),
        );
    }
}

#[cfg(test)]
mod progress_tests {
    use super::CameraState;

    #[test]
    fn freecam_elapsed_time_counts_only_acknowledged_zones() {
        let mut state = CameraState::default();
        state.active = true;
        state.observe("Track virage-reference: pass 6/6 fast-drive/day-night");
        assert_eq!(state.recorded, 0);
        state.observe("Run: C:/local/private");
        state.started = Some(std::time::Instant::now() - std::time::Duration::from_secs(743));
        let line = state.progress();
        assert!(line.contains("12:") && line.contains("zone 1/6") && !line.contains("private"));
        state.observe("Pass 6/6 recorded");
        assert_eq!(state.recorded, 0);
        for i in 1..=6 {
            state.observe(&format!("Flyover: pass {i}/6 phase warmup"));
            assert!(state.progress().contains("Warming up"));
            state.observe(&format!("Flyover: pass {i}/6 phase flight"));
            assert!(state.progress().contains(&format!("Zone {i}/6")));
            state.observe(&format!("Flyover: pass {i}/6 checkpoint half"));
            assert!(state.progress().contains("Flying 50%"));
            state.observe(&format!("Flyover: pass {i}/6 finish flyover"));
            assert_eq!(state.recorded, i);
            state.observe(&format!("Pass {i}/6 recorded"));
            assert!(state.progress().contains(&format!("{i}/6 zones finished")));
        }
        assert!(state.progress().contains("Checking results"));
        state.active = false;
        state.last_line = "Run stopped".into();
        assert_eq!(state.progress(), "Run stopped");
    }
}
