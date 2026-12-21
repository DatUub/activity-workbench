// SPDX-License-Identifier: GPL-3.0-or-later
//! 2-pass Freecam runner (Pass 1 Warmup → Pass 2 Measured), Series S/X bundle
//! delivery into Drafts/Queue, live victory.log FPS tailing, and visual FPS bar
//! Results views.
use super::*;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Border, Element, Length};
use std::sync::atomic::{AtomicBool, Ordering};
use workbench_core::flight::{
    detect_build_meta, export_flight_result_bundle, finalize_flight_audit, find_active_victory_log,
    flights, parse_live_fps_from_log_tail, Flight, FlightPassKind, FlightResult, WarmupSummary,
};
use workbench_core::telemetry::PcInfo;

#[derive(Default)]
pub(super) struct CameraState {
    pub active: bool,
    pub cancel: Arc<AtomicBool>,
    pub history: Vec<FlightResult>,
    pub last_line: String,
    pub pass_index: u8,
    pub total_passes: u8,
    pub live_fps: Option<f64>,
    pub live_fps_slot: Arc<Mutex<Option<f64>>>,
    pub results_filter: fps_bars::ResultsConsoleFilter,
    pub pending_consoles: VecDeque<String>,
    started: Option<std::time::Instant>,
    recorded: u8,
    phase: Option<&'static str>,
    phase_frac: f32,
}

impl CameraState {
    // The track list is a preview. Only a finish event advances the
    // counter. The final report still decides validity.
    pub(super) fn observe(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with("Pass 1/2 (Warmup):") {
            self.pass_index = 1;
            self.total_passes = 2;
            self.recorded = 0;
            self.phase = None;
            self.phase_frac = 0.0;
        } else if line.starts_with("Pass 2/2 (Measured):") {
            self.pass_index = 2;
            self.total_passes = 2;
            self.recorded = 0;
            self.phase = None;
            self.phase_frac = 0.0;
        }
        if line.starts_with("Run: ") {
            self.started.get_or_insert_with(std::time::Instant::now);
        }
        if let Some((index, event)) = line
            .strip_prefix("Flyover: pass ")
            .and_then(|s| s.split_once("/6 "))
            .and_then(|(n, event)| Some((n.parse::<u8>().ok()?, event)))
            .filter(|(n, _)| *n == self.recorded + 1 && *n <= 6)
        {
            match event {
                "setup teleport" => {
                    self.phase = Some("Setting up");
                    self.phase_frac = 0.05;
                }
                "phase warmup" => {
                    self.phase = Some("Warming up");
                    self.phase_frac = 0.12;
                }
                "phase flight" => {
                    self.phase = Some("Flying");
                    self.phase_frac = 0.25;
                }
                "checkpoint quarter" => {
                    self.phase = Some("Flying 25%");
                    self.phase_frac = 0.50;
                }
                "checkpoint half" => {
                    self.phase = Some("Flying 50%");
                    self.phase_frac = 0.70;
                }
                "checkpoint three_quarters" => {
                    self.phase = Some("Flying 75%");
                    self.phase_frac = 0.88;
                }
                "finish flyover" => {
                    self.recorded = index;
                    self.phase = None;
                    self.phase_frac = 0.0;
                }
                _ => {}
            }
        }
        if let Some(index) = line
            .strip_prefix("Pass ")
            .and_then(|s| s.strip_suffix("/6 recorded"))
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|n| *n == self.recorded + 1 && *n <= 6)
        {
            self.recorded = index;
            self.phase = None;
            self.phase_frac = 0.0;
        }
        self.last_line = truncate_status_line(line, 135);
    }

    pub(super) fn overall_fraction(&self) -> f32 {
        let pass_frac = ((self.recorded as f32) + self.phase_frac).clamp(0.0, 6.0) / 6.0;
        let total = self.total_passes.max(1) as f32;
        let idx = self.pass_index.saturating_sub(1).min(self.total_passes.saturating_sub(1)) as f32;
        ((idx + pass_frac) / total).clamp(0.0, 1.0)
    }

    pub(super) fn progress(&self) -> String {
        let Some(started) = self.started.filter(|_| self.active) else {
            return self.last_line.clone();
        };
        let elapsed = started.elapsed().as_secs();
        let time = format!("{}:{:02} elapsed", elapsed / 60, elapsed % 60);
        let pass_tag = if self.total_passes > 0 && self.pass_index > 0 {
            let role = if self.pass_index == 1 {
                "Warmup"
            } else {
                "Measured"
            };
            format!("Pass {}/{} ({role})  |  ", self.pass_index, self.total_passes)
        } else {
            String::new()
        };
        if let Some(phase) = self.phase {
            return format!("{time}  |  {pass_tag}Zone {}/6  |  {phase}", self.recorded + 1);
        }
        match self.recorded {
            0 => format!(
                "{time}  |  {pass_tag}Waiting for zone 1/6. First launch can take longer while shaders compile."
            ),
            6 => format!("{time}  |  {pass_tag}6/6 zones finished. Checking results."),
            n => format!(
                "{time}  |  {pass_tag}{n}/6 zones finished. Waiting for zone {}/6.",
                n + 1
            ),
        }
    }

    pub(super) fn progress_title(&self) -> String {
        let pass_label = if self.pass_index == 1 {
            "Pass 1/2 · Warmup"
        } else if self.pass_index == 2 {
            "Pass 2/2 · Measured"
        } else {
            "Freecam (2-pass)"
        };
        let zone = (self.recorded + 1).min(6);
        match self.phase {
            Some(p) => format!("{pass_label}  ·  Zone {zone}/6  ·  {p}"),
            None if self.recorded == 6 => format!("{pass_label}  ·  6/6 zones complete"),
            None => format!("{pass_label}  ·  Zone {zone}/6"),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Action {
    Launch,
    Downloads(bool),
    Finished(Result<FlightResult, String>),
    History(Vec<FlightResult>),
    Open(usize),
    LoadImport(usize),
    Share(usize),
    Shared(Result<PathBuf, String>),
    SetResultsFilter(fps_bars::ResultsConsoleFilter),
}

fn msg(action: Action) -> Message {
    Message::Camera(action)
}

fn spawn_live_fps_tailer(
    run_dir: PathBuf,
    stop: Arc<AtomicBool>,
    slot: Arc<Mutex<Option<f64>>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            if let Some(log_path) = find_active_victory_log(&run_dir) {
                if let Some(fps) = parse_live_fps_from_log_tail(&log_path) {
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some(fps);
                    }
                }
            }
            for _ in 0..5 {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn run_virage_pass_process(
    mut flight: Flight,
    slot: &Arc<Mutex<Option<u32>>>,
    log: &Arc<Mutex<VecDeque<String>>>,
    live_fps_slot: &Arc<Mutex<Option<f64>>>,
    cancel: &Arc<AtomicBool>,
) -> Result<(Flight, bool), String> {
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
    let tail_stop = Arc::new(AtomicBool::new(false));
    let tailer = spawn_live_fps_tailer(flight.dir.clone(), tail_stop.clone(), live_fps_slot.clone());
    let err_log = log.clone();
    let stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || read_lines(stderr, &err_log));
    read_lines(child.stdout.take().unwrap(), log);
    let status = child.wait().map_err(|e| e.to_string())?;
    tail_stop.store(true, Ordering::SeqCst);
    let _ = tailer.join();
    if let Ok(mut pid) = slot.lock() {
        *pid = None
    }
    let _ = errors.join();
    if let Err(reason) = flight.cleanup_after_exit() {
        push_shared_line(log, reason);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("Cancelled".into());
    }
    Ok((flight, status.success()))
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
            SetResultsFilter(f) => self.camera.results_filter = f,
            Open(i) => {
                if let Some(r) = self.camera.history.get(i) {
                    let path = r.dir.clone();
                    return Task::perform(
                        blocking(move || open_log_folder(&path)),
                        Message::ExternalLinkResult,
                    );
                }
            }
            LoadImport(i) => {
                if let Some(r) = self.camera.history.get(i) {
                    if let Some(zip) = &r.bundle_zip {
                        self.input_path = zip.display().to_string();
                        self.console_choice = r.console.clone();
                        self.active_tab = Tab::Import;
                        self.log(
                            ToastKind::Info,
                            format!(
                                "Loaded Series {} Freecam bundle into Import result. Enter a run code to save a draft.",
                                r.console
                            ),
                        );
                    } else {
                        self.log(
                            ToastKind::Warning,
                            "No exported bundle ZIP found for this older flight. Re-run Freecam (2-pass) to create a Series S/X bundle.",
                        );
                    }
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
                let run_state = self.active_run.take();
                self.camera.active = false;
                self.camera.live_fps = None;
                self.active_ops.remove("fairbench");
                self.drain_fairbench_log();
                if let Ok(mut pid) = self.fairbench_pid.lock() {
                    *pid = None
                }
                let cancelled = self.runner.aborting || self.camera.cancel.load(Ordering::SeqCst);
                self.runner.aborting = false;
                let (ok, label, bundle_zip, console) = match result {
                    Ok(f) => {
                        let ok = f.complete();
                        let detail = f.label();
                        let zip = f.bundle_zip.clone();
                        let console = f.console.clone();
                        self.camera.history.insert(0, f);
                        (ok, detail, zip, Some(console))
                    }
                    Err(e) => (false, e, None, None),
                };
                let label = if cancelled {
                    self.camera.pending_consoles.clear();
                    "Freecam stopped. Nothing sent.".into()
                } else {
                    label
                };
                self.camera.last_line = label.clone();
                if queued && (!ok || cancelled) {
                    return self.pause_run(format!("Freecam stopped. {label}"));
                }
                if let Some(zip) = &bundle_zip {
                    self.input_path = zip.display().to_string();
                    if let Some(c) = &console {
                        self.console_choice = c.clone();
                    }
                }
                self.log(
                    if ok && !cancelled {
                        ToastKind::Success
                    } else {
                        ToastKind::Warning
                    },
                    label.clone(),
                );
                if queued {
                    let Some(zip) = bundle_zip else {
                        return self.pause_run(
                            "Freecam completed without an exported Series S/X bundle ZIP.",
                        );
                    };
                    let Some(run) = run_state else {
                        return self.pause_run("Missing run state after Freecam finished.");
                    };
                    self.runner.phase = Phase::Saving;
                    return self.save_result(run, zip.display().to_string());
                }
                if ok && !cancelled {
                    let save_task = if let (Some(run), Some(zip)) = (run_state, bundle_zip) {
                        if !run.code.is_empty() {
                            Some(self.save_result(run, zip.display().to_string()))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(next_profile) = self.camera.pending_consoles.pop_front() {
                        let next_task = self.start_camera_for_console(next_profile);
                        return match save_task {
                            Some(save) => Task::batch([save, next_task]),
                            None => next_task,
                        };
                    }
                    if let Some(save) = save_task {
                        return save;
                    }
                    self.active_tab = Tab::Gates;
                    return self.refresh_gate_runs_task();
                } else {
                    self.camera.pending_consoles.clear();
                }
            }
            _ => {}
        }
        Task::none()
    }

    pub(super) fn start_camera(&mut self) -> Task<Message> {
        self.camera.pending_consoles.clear();
        if self.forced_runner_console().is_none()
            && self.fairbench_console.trim().eq_ignore_ascii_case("BOTH")
        {
            self.camera.pending_consoles.push_back("series-x".to_string());
            return self.start_camera_for_console("series-s".to_string());
        }
        let profile = resolve_fairbench_launch_profile(
            &self.assignments,
            &self.run_code,
            &normalized_console_or_s(&self.fairbench_console),
        )
        .to_owned();
        self.start_camera_for_console(profile)
    }

    pub(super) fn start_camera_for_console(&mut self, profile: String) -> Task<Message> {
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
        self.camera.started = Some(std::time::Instant::now());
        self.camera.recorded = 0;
        self.camera.phase = None;
        self.camera.phase_frac = 0.0;
        self.camera.pass_index = 1;
        self.camera.total_passes = 2;
        self.camera.live_fps = None;
        self.camera.live_fps_slot = Arc::new(Mutex::new(None));
        self.camera.last_line = "Preparing 2-pass Freecam (Warmup + Measured)…".into();
        self.camera.cancel = Arc::new(AtomicBool::new(false));
        self.runner.aborting = false;
        self.active_ops.insert("fairbench".into());
        self.active_run = Some(ActiveRunState {
            code: code.clone(),
            expires_at: self.build_expires_at,
            auto_send: self.settings.auto_send_runs,
            screenshots: false,
            exe: exe.display().to_string(),
            profile: profile.clone(),
            started_at: now_hms(),
            pid: None,
        });
        let log = self.fairbench_log_buffer.clone();
        let slot = self.fairbench_pid.clone();
        let live_fps_slot = self.camera.live_fps_slot.clone();
        let cancel = self.camera.cancel.clone();
        let settings = self.settings.clone();
        let pc_info: PcInfo = self
            .hw_probe
            .as_ref()
            .map(|h| h.to_pc_info())
            .unwrap_or_default();
        Task::perform(
            blocking(move || {
                let flight_dir = Flight::allocate_flight_dir(&home)?;
                let build_meta = detect_build_meta(&exe);

                // Pass 1/2: Warmup (6 zones)
                if cancel.load(Ordering::SeqCst) {
                    return Err("Cancelled".into());
                }
                let warm_start = std::time::Instant::now();
                let warm_flight = Flight::prepare_pass_in_dir(
                    &home,
                    &exe,
                    &settings,
                    &profile,
                    claim.is_some(),
                    &flight_dir,
                    FlightPassKind::Warmup,
                    &mut |line| push_shared_line(&log, line),
                )?;
                if cancel.load(Ordering::SeqCst) {
                    return Err("Cancelled".into());
                }
                let cache_clean = warm_flight.cache_clean.clone();
                let (warm_flight, warm_ok) =
                    run_virage_pass_process(warm_flight, &slot, &log, &live_fps_slot, &cancel)?;
                let warm_res = warm_flight.finish_pass(warm_ok, false)?;
                let warm_zones = warm_res
                    .envelope
                    .passes
                    .iter()
                    .filter(|p| p.status == Some(workbench_core::flight::Virage072Status::Complete))
                    .count();
                if warm_res.envelope.status == workbench_core::flight::Virage072Status::Failed
                    && warm_zones == 0
                {
                    return Err(format!("Warmup pass failed: {}", warm_res.label()));
                }
                let warmup_summary = WarmupSummary {
                    status: warm_res.envelope.status.as_str().to_string(),
                    zones_completed: warm_zones,
                    avg_fps: warm_res.avg_fps(),
                    elapsed_secs: warm_start.elapsed().as_secs(),
                    skipped: false,
                };
                push_shared_line(
                    &log,
                    "Pass 1/2 (Warmup) complete — starting Pass 2/2 (Measured)…".into(),
                );
                if let Ok(mut guard) = live_fps_slot.lock() {
                    *guard = None;
                }
                for _ in 0..20 {
                    if cancel.load(Ordering::SeqCst) {
                        return Err("Cancelled".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }

                // Pass 2/2: Measured (6 zones)
                if cancel.load(Ordering::SeqCst) {
                    return Err("Cancelled".into());
                }
                let measured_flight = Flight::prepare_pass_in_dir(
                    &home,
                    &exe,
                    &settings,
                    &profile,
                    claim.is_some(),
                    &flight_dir,
                    FlightPassKind::Measured,
                    &mut |line| push_shared_line(&log, line),
                )?;
                if cancel.load(Ordering::SeqCst) {
                    return Err("Cancelled".into());
                }
                let (measured_flight, measured_ok) =
                    run_virage_pass_process(measured_flight, &slot, &log, &live_fps_slot, &cancel)?;
                let mut result = measured_flight.finish_pass(measured_ok, false)?;
                result.dir = flight_dir;
                result.warmup = Some(warmup_summary);
                result.build_meta = Some(build_meta.clone());
                result.claim = claim;
                match finalize_flight_audit(&mut result, cache_clean.as_ref()) {
                    Ok(()) => {
                        if let Some(a) = &result.audit {
                            push_shared_line(
                                &log,
                                format!(
                                    "FairBench kit 4 audit: G1={} G2={} G3={} G4={} Item5={} Parity={} (cuts={})",
                                    a.g1, a.g2, a.g3, a.g4, a.item5, a.parity_status, a.cuts_count
                                ),
                            );
                        }
                    }
                    Err(e) => {
                        push_shared_line(&log, format!("Warning: FairBench kit 4 audit failed: {e}"));
                    }
                }
                let code_opt = (!code.is_empty()).then_some(code.as_str());
                match export_flight_result_bundle(&result, &pc_info, code_opt, Some(&build_meta)) {
                    Ok(zip_path) => {
                        push_shared_line(
                            &log,
                            format!("Exported Series {} Freecam bundle: {}", result.console, zip_path.display()),
                        );
                        result.bundle_zip = Some(zip_path);
                    }
                    Err(e) => {
                        push_shared_line(&log, format!("Warning: bundle export failed: {e}"));
                    }
                }
                result.save()?;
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

    fn filter_pill<'a>(
        label: &'static str,
        target: fps_bars::ResultsConsoleFilter,
        active: fps_bars::ResultsConsoleFilter,
    ) -> Element<'a, Message> {
        let selected = target == active;
        button(text(label).size(12))
            .padding([5, 11])
            .style(move |theme: &Theme, status| {
                if selected {
                    appearance::primary(theme, status)
                } else {
                    appearance::secondary(theme, status)
                }
            })
            .on_press(msg(Action::SetResultsFilter(target)))
            .into()
    }

    pub(super) fn camera_view(&self) -> Element<'_, Message> {
        let accent = appearance::Accent::for_settings(&self.settings).1;
        let mut root = column![].spacing(12).width(Length::Fill);

        // 1) Build Comparison FPS Bars Card
        let rows = fps_bars::build_comparison_rows(&self.camera.history, self.camera.results_filter);
        let scale_max = rows
            .iter()
            .map(|r| r.avg_fps)
            .fold(60.0_f64, f64::max)
            * 1.1;
        let mut cmp = column![
            row![
                text("Build comparison (FPS bars)")
                    .font(appearance::DISPLAY)
                    .size(20),
                space().width(Length::Fill),
                Self::filter_pill("All", fps_bars::ResultsConsoleFilter::All, self.camera.results_filter),
                Self::filter_pill("Series S", fps_bars::ResultsConsoleFilter::SeriesS, self.camera.results_filter),
                Self::filter_pill("Series X", fps_bars::ResultsConsoleFilter::SeriesX, self.camera.results_filter),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            text("Latest complete VIrage 6-zone measurement per build and console.")
                .size(12)
                .color(appearance::MUTED),
        ]
        .spacing(8)
        .width(Length::Fill);
        if rows.is_empty() {
            cmp = cmp.push(
                text("No complete Freecam measurements yet for this filter. Run a 2-pass Freecam test in Single run or Run queue.")
                    .size(13)
                    .color(appearance::MUTED),
            );
        } else {
            for r in &rows {
                let mut parts = Vec::new();
                if let Some(low) = r.low_1pct_fps {
                    parts.push(format!("1% low {low:.1}"));
                }
                if let Some(p50) = r.p50_ms {
                    parts.push(format!("p50 {p50:.1} ms"));
                }
                if let Some(p99) = r.p99_ms {
                    parts.push(format!("p99 {p99:.1} ms"));
                }
                parts.push(format!("{} frames", r.frames));
                if r.two_pass {
                    parts.push("2-pass".to_string());
                }
                let c_color = if r.console == "X" {
                    iced::color!(0x4d9fff)
                } else {
                    accent
                };
                cmp = cmp.push(fps_bars::fps_bar_row(
                    r.build.clone(),
                    Some((format!("Series {}", r.console), c_color)),
                    r.avg_fps,
                    scale_max,
                    parts.join("  ·  "),
                    accent,
                ));
            }
        }
        root = root.push(card(cmp));

        // 2) Detailed Per-Flight Cards (with 6 Per-Zone FPS Bars)
        let mut header = column![
            text("Freecam flights (2-pass)")
                .font(appearance::DISPLAY)
                .size(20),
            text("Each completed Series S/X run exports a scrubbed build bundle ZIP usable in Drafts and Import result.")
                .size(13)
                .color(appearance::MUTED),
        ]
        .spacing(4);
        if self.camera.history.is_empty() {
            header = header.push(
                text("No Freecam flights recorded yet.")
                    .size(13)
                    .color(appearance::MUTED),
            );
            root = root.push(card(header));
            return root.into();
        }
        root = root.push(header);

        for (i, r) in self.camera.history.iter().enumerate() {
            let status_str = r.envelope.status.as_str();
            let status_color = match status_str {
                "complete" => appearance::SUCCESS,
                "contaminated" => appearance::AMBER,
                _ => appearance::DANGER,
            };
            let mut badges = row![
                text(&r.build).font(appearance::DISPLAY).size(18),
                fps_bars::pill_badge(
                    format!("Series {}", r.console),
                    if r.console == "X" {
                        iced::color!(0x4d9fff)
                    } else {
                        accent
                    },
                ),
                fps_bars::pill_badge(status_str.to_string(), status_color),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if r.warmup.is_some() {
                badges = badges.push(fps_bars::pill_badge("2-Pass".to_string(), accent));
            }
            if r.parity.is_some() {
                badges = badges.push(fps_bars::pill_badge("Kit 4 1:1".to_string(), accent));
            }

            let mut actions = row![badges, space().width(Length::Fill)]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill);
            if r.sent {
                actions = actions.push(text("Shared").size(13).color(appearance::SUCCESS));
            } else if r.receipt().is_some() {
                actions = actions.push(
                    button("Share with bot").on_press_maybe(
                        (!self.runner_busy()
                            && self.linked()
                            && !self.active_ops.contains("share-flight"))
                        .then_some(msg(Action::Share(i))),
                    ),
                );
            } else if r.complete() && r.bundle_zip.is_some() {
                actions = actions.push(button("Load in Import").on_press(msg(Action::LoadImport(i))));
            }
            actions = actions.push(button("Files").on_press(msg(Action::Open(i))));

            let name = r.dir.file_name().unwrap_or_default().to_string_lossy();
            let when = chrono::NaiveDateTime::parse_from_str(&name, "%Y%m%dT%H%M%S%.fZ")
                .map(|d| d.format("%d %b %Y   %H:%M UTC").to_string())
                .unwrap_or_default();

            let mut body = column![actions].spacing(8).width(Length::Fill);
            if !when.is_empty() {
                body = body.push(text(when).size(12).color(appearance::MUTED));
            }
            if let Some(meta) = &r.build_meta {
                let mut mparts = Vec::new();
                if let Some(tag) = &meta.tag {
                    mparts.push(tag.clone());
                }
                if let Some(commit) = &meta.commit {
                    mparts.push(commit.chars().take(9).collect::<String>());
                }
                if !mparts.is_empty() {
                    body = body.push(text(format!("Build: {}", mparts.join(" · "))).size(12).color(appearance::MUTED));
                }
            }
            if let Some(p) = &r.parity {
                body = body.push(
                    text(format!(
                        "Settings: FairBench Kit 4 1:1 \u{00b7} {} \u{00b7} BVH {} \u{00b7} upscaler {} \u{00b7} FG off \u{00b7} {} cap ({} INI keys)",
                        p.resolution, p.bvh_quality, p.upscaler, p.fps_cap, p.settings_ini_keys
                    ))
                    .size(11)
                    .color(appearance::MUTED),
                );
            }
            if let Some(a) = &r.audit {
                let gcolor = |s: &str| match s {
                    "PASS" => appearance::SUCCESS,
                    "HOLD" => appearance::AMBER,
                    "FAIL" | "REJECT" => appearance::DANGER,
                    _ => appearance::MUTED,
                };
                let mut gate_row = row![
                    fps_bars::pill_badge(format!("G1 {}", a.g1), gcolor(&a.g1)),
                    fps_bars::pill_badge(format!("G2 {}", a.g2), gcolor(&a.g2)),
                    fps_bars::pill_badge(format!("G3 {}", a.g3), gcolor(&a.g3)),
                    fps_bars::pill_badge(format!("G4 {}", a.g4), gcolor(&a.g4)),
                    fps_bars::pill_badge(format!("Item5 {}", a.item5), gcolor(&a.item5)),
                    fps_bars::pill_badge(
                        format!("Parity {}", a.parity_status),
                        gcolor(&a.parity_status),
                    ),
                ]
                .spacing(5)
                .align_y(Alignment::Center);
                if a.cuts_count > 0 {
                    gate_row = gate_row.push(fps_bars::pill_badge(
                        format!("Cuts: {}", a.cuts_count),
                        appearance::AMBER,
                    ));
                }
                body = body.push(gate_row);
            }
            if let Some(w) = &r.warmup {
                let wtxt = if w.skipped {
                    "Pass 1 Warmup: skipped".to_string()
                } else {
                    let fps_s = w
                        .avg_fps
                        .map(|f| format!(" · {f:.1} FPS"))
                        .unwrap_or_default();
                    format!(
                        "Pass 1 Warmup: {} ({}/6 zones{fps_s} · {}:{:02})",
                        w.status,
                        w.zones_completed,
                        w.elapsed_secs / 60,
                        w.elapsed_secs % 60
                    )
                };
                body = body.push(text(wtxt).size(12).color(appearance::MUTED));
            }

            if r.complete() {
                if let Some(fs) = &r.envelope.frames_summary {
                    let avg = 1000.0 / fs.mean_ms;
                    let low = r
                        .low_1pct_fps()
                        .map(|v| format!("1% low {v:.1} FPS"))
                        .unwrap_or_else(|| "1% low -".to_string());
                    body = body.push(
                        container(
                            row![
                                text(format!("Avg {avg:.2} FPS")).size(14).color(fps_bars::fps_color(avg, accent)),
                                text(low).size(13).color(appearance::TEXT),
                                text(format!("p95 {:.1} ms", fs.p95_ms)).size(12).color(appearance::MUTED),
                                text(format!("p99 {:.1} ms", fs.p99_ms)).size(12).color(appearance::MUTED),
                                text(format!("{} frames", fs.count)).size(12).color(appearance::MUTED),
                            ]
                            .spacing(12)
                            .align_y(Alignment::Center),
                        )
                        .padding([6, 10])
                        .style(|_| container::Style {
                            background: Some(appearance::INSET.into()),
                            border: Border::default().rounded(8),
                            ..Default::default()
                        }),
                    );
                }
                let zone_max = r
                    .envelope
                    .passes
                    .iter()
                    .filter_map(|p| p.avg_fps)
                    .fold(60.0_f64, f64::max)
                    * 1.08;
                let mut zones_col = column![].spacing(5).width(Length::Fill);
                for (zi, p) in r.envelope.passes.iter().enumerate() {
                    let title = p
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Zone {}", zi + 1));
                    if let Some(fps) = p.avg_fps {
                        let mut d = Vec::new();
                        if let Some(l1) = p.low_1pct_avg_fps {
                            d.push(format!("1% {l1:.1}"));
                        }
                        if let Some(p99) = p.p99_ms {
                            d.push(format!("p99 {p99:.1} ms"));
                        }
                        if let Some(n) = p.samples {
                            d.push(format!("{n}f"));
                        }
                        zones_col = zones_col.push(fps_bars::fps_bar_row(
                            title,
                            None,
                            fps,
                            zone_max,
                            d.join(" · "),
                            accent,
                        ));
                    }
                }
                body = body.push(zones_col);
            } else {
                body = body.push(text(r.label()).size(13).color(status_color));
            }
            if let Some(zip) = &r.bundle_zip {
                body = body.push(
                    text(format!("Bundle: {}", zip.file_name().unwrap_or_default().to_string_lossy()))
                        .size(11)
                        .color(appearance::MUTED),
                );
            }
            root = root.push(card(body));
        }
        root.into()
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
        state.observe("Pass 1/2 (Warmup): starting VIrage");
        state.observe("Track virage-reference: pass 6/6 fast-drive/day-night");
        assert_eq!(state.recorded, 0);
        assert_eq!(state.pass_index, 1);
        assert_eq!(state.total_passes, 2);
        state.observe("Run: C:/local/private");
        state.started = Some(std::time::Instant::now() - std::time::Duration::from_secs(743));
        let line = state.progress();
        assert!(line.contains("12:") && line.contains("zone 1/6") && !line.contains("private"));
        assert!(line.contains("Pass 1/2 (Warmup)"));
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
        assert!((state.overall_fraction() - 0.5).abs() < 0.01);
        state.observe("Pass 2/2 (Measured): starting VIrage");
        assert_eq!(state.pass_index, 2);
        assert_eq!(state.recorded, 0);
        assert!((state.overall_fraction() - 0.5).abs() < 0.01);
        state.active = false;
        state.last_line = "Run stopped".into();
        assert_eq!(state.progress(), "Run stopped");
    }
}
