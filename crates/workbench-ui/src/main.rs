//! activity-workbench GUI (pure-Rust dark mode, eframe/egui).
//!
//! Three tabs: Assignments & Run, Scrubbed Drafts, Settings.
//! All network/disk-heavy work runs on worker threads via mpsc channels
//! and is tracked per operation in `active_ops`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use workbench_core::claims::{expand_assignments, RunSpec};
use workbench_core::client::{ActivityClient, AssignmentsResponse, HealthResponse, PairResponse};
use workbench_core::drafts::{batch_send_pending, build_draft, send_draft, BuildOptions, Draft, DraftQueue, DraftStatus};
use workbench_core::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    AssignmentsRun,
    Drafts,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

fn toast_colors(kind: ToastKind) -> (egui::Color32, egui::Color32) {
    match kind {
        ToastKind::Info => (egui::Color32::from_rgb(45, 65, 95), egui::Color32::WHITE),
        ToastKind::Success => (egui::Color32::from_rgb(35, 95, 55), egui::Color32::WHITE),
        ToastKind::Warning => (egui::Color32::from_rgb(120, 95, 25), egui::Color32::WHITE),
        ToastKind::Error => (egui::Color32::from_rgb(120, 40, 35), egui::Color32::WHITE),
    }
}

enum Msg {
    Health(Result<HealthResponse, String>),
    Assignments(Result<AssignmentsResponse, String>),
    Pair(Result<PairResponse, String>),
    Unlink(Result<bool, String>),
    BuiltDraft(Result<Draft, String>),
    DraftSent(String, String),
    BatchSent(String),
    DraftList(Vec<Draft>),
    Deleted(String, Result<bool, String>),
    FairBenchDone(bool, String),
    /// One streamed output line from a long-running worker (FairBench).
    /// Carries an empty op name so it never clears the active-op tracking.
    LogLine(String),
}

struct Envelope {
    op: &'static str,
    msg: Msg,
}

struct App {
    settings: Settings,
    settings_path: PathBuf,
    tab: Tab,
    tx: Sender<Envelope>,
    rx: Receiver<Envelope>,
    /// Names of background operations currently in flight. Concurrent ops
    /// are tracked individually so one completion never clears another.
    active_ops: BTreeSet<String>,
    saved_at: Option<String>,
    settings_warning: Option<String>,
    // settings tab
    pair_code: String,
    transparency_open: bool,
    transparency_check: bool,
    health_text: String,
    health_ok: Option<bool>,
    confirm_unlink: bool,
    // assignments & run tab
    assignments: Vec<RunSpec>,
    assignments_discord: String,
    fairbench_exe: String,
    fairbench_console: String,
    input_path: String,
    run_code: String,
    console_choice: String,
    crashed: bool,
    build_expires_at: Option<i64>,
    // drafts tab
    queue: DraftQueue,
    drafts: Vec<Draft>,
    selected_draft: Option<String>,
    selected_file: Option<String>,
    // toast + activity log drawer
    toast: Option<(ToastKind, String)>,
    activity_log: Vec<String>,
}

fn detect_kit() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("LUNA_FAIRBENCH_KIT") {
        if !p.trim().is_empty() {
            candidates.push(PathBuf::from(p));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets").join("fairbench-kit"));
        candidates.push(cwd.join("fairbench-kit"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join("fairbench-kit"));
            candidates.push(dir.join("fairbench-kit"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("assets").join("fairbench-kit"));
            }
        }
    }
    candidates.into_iter().find(|p| p.join("run_fairbench.ps1").exists())
}

fn fmt_countdown(secs: i64) -> String {
    if secs <= 0 {
        return "expired".to_string();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h}h {m:02}m {s:02}s")
}

fn status_color(s: &DraftStatus) -> egui::Color32 {
    match s {
        DraftStatus::Pending => egui::Color32::from_rgb(90, 140, 220),
        DraftStatus::Sent => egui::Color32::from_rgb(60, 170, 90),
        DraftStatus::LateAccepted => egui::Color32::from_rgb(190, 160, 60),
        DraftStatus::QuarantinedPii => egui::Color32::from_rgb(210, 70, 60),
        DraftStatus::HardwareMismatch => egui::Color32::from_rgb(210, 110, 40),
        DraftStatus::DeadExpired => egui::Color32::from_rgb(120, 120, 130),
    }
}

fn now_hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

impl App {
    fn new() -> Self {
        let settings_path = Settings::default_path();
        let (settings, settings_warning) = Settings::load_from_with_warning(&settings_path);
        let (tx, rx) = channel::<Envelope>();
        let queue = DraftQueue::new(DraftQueue::default_dir());
        let mut app = Self {
            settings,
            settings_path,
            tab: Tab::AssignmentsRun,
            tx,
            rx,
            active_ops: BTreeSet::new(),
            saved_at: None,
            settings_warning,
            pair_code: String::new(),
            transparency_open: false,
            transparency_check: false,
            health_text: "not checked".to_string(),
            health_ok: None,
            confirm_unlink: false,
            assignments: Vec::new(),
            assignments_discord: String::new(),
            fairbench_exe: String::new(),
            fairbench_console: "S".to_string(),
            input_path: String::new(),
            run_code: String::new(),
            console_choice: "S".to_string(),
            crashed: false,
            build_expires_at: None,
            queue,
            drafts: Vec::new(),
            selected_draft: None,
            selected_file: None,
            toast: None,
            activity_log: Vec::new(),
        };
        if let Some(w) = app.settings_warning.clone() {
            app.log(ToastKind::Warning, w);
        }
        // Initial draft list loads on a worker thread, never the UI thread.
        app.spawn_refresh_drafts();
        app
    }

    fn log(&mut self, kind: ToastKind, msg: impl Into<String>) {
        let m = msg.into();
        self.toast = Some((kind, m.clone()));
        self.activity_log.push(format!("{} {m}", now_hms()));
        if self.activity_log.len() > 100 {
            self.activity_log.remove(0);
        }
    }

    fn save_settings(&mut self) {
        match self.settings.save_to(&self.settings_path) {
            Ok(()) => self.saved_at = Some(now_hms()),
            Err(e) => self.log(ToastKind::Error, format!("settings save failed: {e}")),
        }
    }

    fn client(&self) -> ActivityClient {
        ActivityClient::new(self.settings.clone())
    }

    fn is_busy(&self) -> bool {
        !self.active_ops.is_empty()
    }

    /// Run `work` on a worker thread, tracking it under `op` until its
    /// result message comes back through the channel.
    fn spawn_op<F>(&mut self, op: &'static str, work: F)
    where
        F: FnOnce() -> Msg + Send + 'static,
    {
        self.active_ops.insert(op.to_string());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = work();
            let _ = tx.send(Envelope { op, msg });
        });
    }

    fn poll_messages(&mut self) {
        let mut pending: Vec<Envelope> = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            pending.push(e);
        }
        for env in pending {
            self.active_ops.remove(env.op);
            match env.msg {
                Msg::Health(Ok(h)) => {
                    self.health_ok = Some(h.ok);
                    self.health_text = format!("ok={} athena_configured={}", h.ok, h.athena_configured);
                }
                Msg::Health(Err(e)) => {
                    self.health_ok = Some(false);
                    self.health_text = format!("health failed: {e}");
                    self.log(ToastKind::Warning, format!("health check failed: {e}"));
                }
                Msg::Assignments(Ok(resp)) => {
                    self.assignments_discord = resp.discord_id.clone();
                    self.assignments = expand_assignments(&resp.assignments);
                    self.log(ToastKind::Success, format!("loaded {} run spec(s)", self.assignments.len()));
                }
                Msg::Assignments(Err(e)) => {
                    self.log(ToastKind::Error, format!("assignments failed: {e}"))
                }
                Msg::Pair(Ok(resp)) => {
                    self.settings.token = Some(resp.token);
                    self.settings.discord_id = Some(resp.discord_id);
                    self.pair_code.clear();
                    self.save_settings();
                    self.log(ToastKind::Success, "paired; token saved locally");
                }
                Msg::Pair(Err(e)) => self.log(ToastKind::Error, format!("pairing failed: {e}")),
                Msg::Unlink(Ok(unlinked)) => {
                    self.confirm_unlink = false;
                    if unlinked {
                        self.settings.token = None;
                        self.settings.discord_id = None;
                        // Claims belong to the old pairing: drop them.
                        self.assignments.clear();
                        self.assignments_discord.clear();
                        self.save_settings();
                        self.log(ToastKind::Success, "unlinked; local token removed");
                    } else {
                        self.log(ToastKind::Warning, "unlink complete (unlinked=false)");
                    }
                }
                Msg::Unlink(Err(e)) => {
                    self.confirm_unlink = false;
                    self.log(ToastKind::Error, format!("unlink failed: {e}"));
                }
                Msg::BuiltDraft(Ok(d)) => {
                    self.log(ToastKind::Success, format!("built draft {} [{}]", d.id, d.status.as_str()));
                    self.selected_draft = Some(d.id.clone());
                    self.selected_file = d.files.first().map(|f| f.name.clone());
                    self.tab = Tab::Drafts;
                    self.spawn_refresh_drafts();
                }
                Msg::BuiltDraft(Err(e)) => {
                    self.log(ToastKind::Error, format!("draft build failed: {e}"))
                }
                Msg::DraftSent(id, outcome) => {
                    self.log(ToastKind::Info, format!("draft {id}: {outcome}"));
                    self.spawn_refresh_drafts();
                }
                Msg::BatchSent(summary) => {
                    self.log(ToastKind::Info, summary);
                    self.spawn_refresh_drafts();
                }
                Msg::DraftList(list) => {
                    if let Some(id) = &self.selected_draft {
                        if !list.iter().any(|d| &d.id == id) {
                            self.selected_draft = None;
                            self.selected_file = None;
                        }
                    }
                    self.drafts = list;
                }
                Msg::Deleted(id, Ok(true)) => {
                    if self.selected_draft.as_deref() == Some(id.as_str()) {
                        self.selected_draft = None;
                        self.selected_file = None;
                    }
                    self.log(ToastKind::Success, format!("deleted draft {id}"));
                    self.spawn_refresh_drafts();
                }
                Msg::Deleted(_id, Ok(false)) => {
                    self.log(ToastKind::Warning, "draft not found (already deleted?)");
                    self.spawn_refresh_drafts();
                }
                Msg::Deleted(_id, Err(e)) => {
                    self.log(ToastKind::Error, format!("delete failed: {e}"))
                }
                Msg::FairBenchDone(ok, text) => {
                    let kind = if ok { ToastKind::Success } else { ToastKind::Error };
                    self.log(kind, text);
                }
                Msg::LogLine(line) => {
                    self.activity_log.push(format!("{} {line}", now_hms()));
                    if self.activity_log.len() > 100 {
                        self.activity_log.remove(0);
                    }
                }
            }
        }
    }

    fn open_transparency(&mut self) {
        // Every opening starts unchecked; Accept/Cancel close immediately.
        self.transparency_check = false;
        self.transparency_open = true;
    }

    fn spawn_pair(&mut self) {
        if self.pair_code.trim().is_empty() {
            self.log(ToastKind::Warning, "enter a pairing code first");
            return;
        }
        if !self.settings.transparency_accepted {
            self.open_transparency();
            return;
        }
        // A new pairing invalidates claims made under any previous pairing.
        self.assignments.clear();
        self.assignments_discord.clear();
        let client = self.client();
        let code = self.pair_code.clone();
        let label = self.settings.device_label.clone();
        self.spawn_op("pair", move || Msg::Pair(client.pair(&code, &label).map_err(|e| e.to_string())));
    }

    fn spawn_health(&mut self) {
        let client = self.client();
        self.spawn_op("health", move || Msg::Health(client.health().map_err(|e| e.to_string())));
    }

    fn spawn_assignments(&mut self) {
        let client = self.client();
        self.spawn_op("assignments", move || {
            Msg::Assignments(client.assignments().map_err(|e| e.to_string()))
        });
    }

    fn spawn_unlink(&mut self) {
        let client = self.client();
        self.spawn_op("unlink", move || Msg::Unlink(client.unlink().map_err(|e| e.to_string())));
    }

    fn spawn_refresh_drafts(&mut self) {
        let dir = self.queue.dir.clone();
        self.spawn_op("list-drafts", move || {
            let queue = DraftQueue::new(dir);
            Msg::DraftList(queue.list())
        });
    }

    fn spawn_build(&mut self) {
        let queue_dir = self.queue.dir.clone();
        let input = PathBuf::from(self.input_path.clone());
        let code = self.run_code.clone();
        let console = self.console_choice.clone();
        let crashed = self.crashed;
        let expires_at = self.build_expires_at;
        let include = self.settings.send_screenshots;
        self.spawn_op("build-draft", move || {
            let queue = DraftQueue::new(queue_dir);
            let r = build_draft(
                &queue,
                &input,
                &code,
                &console,
                &BuildOptions { include_screenshots: include, crashed, expires_at },
            )
            .map_err(|e| e.to_string());
            Msg::BuiltDraft(r)
        });
    }

    fn spawn_send(&mut self, id: String) {
        let client = self.client();
        let queue_dir = self.queue.dir.clone();
        self.spawn_op("send-draft", move || {
            let queue = DraftQueue::new(queue_dir);
            let outcome = match queue.load(&id) {
                Ok(mut d) => match send_draft(&queue, &client, &mut d) {
                    Ok(st) => format!("status={}", st.as_str()),
                    Err(e) => format!("error: {e} (status={})", d.status.as_str()),
                },
                Err(e) => format!("load error: {e}"),
            };
            Msg::DraftSent(id, outcome)
        });
    }

    fn spawn_batch_send(&mut self) {
        let client = self.client();
        let queue_dir = self.queue.dir.clone();
        self.spawn_op("batch-send", move || {
            let queue = DraftQueue::new(queue_dir);
            let results = batch_send_pending(&queue, &client);
            let sent = results.iter().filter(|r| r.error.is_none()).count();
            let summary =
                format!("batch send: {} attempted, {} ok, {} errors", results.len(), sent, results.len() - sent);
            Msg::BatchSent(summary)
        });
    }

    fn spawn_delete(&mut self, id: String) {
        let queue_dir = self.queue.dir.clone();
        self.spawn_op("delete-draft", move || {
            let queue = DraftQueue::new(queue_dir);
            Msg::Deleted(id.clone(), queue.delete(&id).map_err(|e| e.to_string()))
        });
    }

    fn effective_kit_path(&self) -> Option<PathBuf> {
        if let Some(o) = &self.settings.kit_path_override {
            let t = o.trim();
            if !t.is_empty() {
                return Some(PathBuf::from(t));
            }
        }
        detect_kit()
    }

    fn spawn_fairbench(&mut self, script: PathBuf, exe: String, profile: &'static str) {
        // Long-running: stdout/stderr lines stream into the Activity Log
        // as they arrive (empty-op LogLine messages), and the final
        // FairBenchDone message clears the "fairbench" active op.
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;
        self.active_ops.insert("fairbench".to_string());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let spawned = Command::new("powershell")
                .arg("-ExecutionPolicy")
                .arg("Bypass")
                .arg("-File")
                .arg(&script)
                .arg("-ExePath")
                .arg(&exe)
                .arg("-Profile")
                .arg(profile)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match spawned {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Envelope {
                        op: "fairbench",
                        msg: Msg::FairBenchDone(false, format!("FairBench launch failed: {e}")),
                    });
                    return;
                }
            };
            if let Some(stderr) = child.stderr.take() {
                let tx_err = tx.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(stderr).lines().flatten() {
                        let _ = tx_err.send(Envelope { op: "", msg: Msg::LogLine(line) });
                    }
                });
            }
            let mut tail: Vec<String> = Vec::new();
            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines() {
                    match line {
                        Ok(l) => {
                            if !l.trim().is_empty() {
                                tail.push(l.clone());
                                if tail.len() > 40 {
                                    tail.remove(0);
                                }
                            }
                            let _ = tx.send(Envelope { op: "", msg: Msg::LogLine(l) });
                        }
                        Err(_) => break,
                    }
                }
            }
            match child.wait() {
                Ok(status) => {
                    let ok = status.success();
                    let _ = tx.send(Envelope {
                        op: "fairbench",
                        msg: Msg::FairBenchDone(
                            ok,
                            format!("FairBench finished (exit {:?}): {}", status.code(), tail.join(" | ")),
                        ),
                    });
                }
                Err(e) => {
                    let _ = tx.send(Envelope {
                        op: "fairbench",
                        msg: Msg::FairBenchDone(false, format!("FairBench wait failed: {e}")),
                    });
                }
            }
        });
    }

    fn ui_assignments_run(&mut self, ui: &mut egui::Ui) {
        ui.heading("Assignments & Run");
        ui.separator();
        ui.label(
            egui::RichText::new(
                "Claiming happens in Discord #tester-claims - never auto-claimed in this app. Fetch shows claims already made for your paired Discord ID.",
            )
            .background_color(egui::Color32::from_rgb(120, 95, 20))
            .color(egui::Color32::from_rgb(255, 235, 160)),
        );
        ui.horizontal(|ui| {
            if ui.button("Fetch assignments").clicked() {
                self.spawn_assignments();
            }
            if !self.assignments_discord.is_empty() {
                ui.label(format!("discord_id: {}", self.assignments_discord));
            }
        });
        ui.separator();
        ui.label(egui::RichText::new("Assignments").strong());
        let now = chrono::Utc::now().timestamp();
        let mut use_clicked: Option<RunSpec> = None;
        egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
            egui::Grid::new("assignments_grid").striped(true).show(ui, |ui| {
                ui.label(egui::RichText::new("Run code").strong());
                ui.label(egui::RichText::new("Console").strong());
                ui.label(egui::RichText::new("Build").strong());
                ui.label(egui::RichText::new("Snapshot").strong());
                ui.label(egui::RichText::new("Countdown").strong());
                ui.label(egui::RichText::new("").strong());
                ui.end_row();
                for spec in &self.assignments {
                    ui.label(&spec.run_code);
                    ui.label(&spec.console);
                    ui.label(format!("{}/{}", spec.owner, spec.repo));
                    ui.label(format!("{} @ {}", spec.snapshot_tag, spec.snapshot_commit));
                    ui.label(fmt_countdown(spec.expires_at - now));
                    if ui.button("Use").clicked() {
                        use_clicked = Some(spec.clone());
                    }
                    ui.end_row();
                }
            });
            if self.assignments.is_empty() {
                ui.label("No assignments loaded. Pair first (Settings), enable Connect, then Fetch. BOTH claims appear as separate S and X rows.");
            }
        });
        if let Some(spec) = use_clicked {
            self.run_code = spec.run_code.clone();
            self.console_choice = spec.console.clone();
            self.build_expires_at = Some(spec.expires_at);
            self.log(
                ToastKind::Info,
                format!("loaded run code {} ({}) into the draft builder", spec.run_code, spec.console),
            );
        }
        ui.separator();
        // FairBench runner card.
        ui.label(egui::RichText::new("FairBench runner").strong());
        let kit_path = self.effective_kit_path();
        let kit_found = kit_path
            .as_ref()
            .map(|p| p.join("run_fairbench.ps1").exists())
            .unwrap_or(false);
        ui.horizontal(|ui| {
            if kit_found {
                ui.label(
                    egui::RichText::new("Kit detected")
                        .background_color(egui::Color32::from_rgb(35, 95, 55))
                        .color(egui::Color32::WHITE),
                );
            } else {
                ui.label(
                    egui::RichText::new("Kit missing")
                        .background_color(egui::Color32::from_rgb(140, 60, 30))
                        .color(egui::Color32::WHITE),
                );
            }
            if let Some(p) = &kit_path {
                ui.label(egui::RichText::new(p.display().to_string()).small());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Executable:");
            ui.text_edit_singleline(&mut self.fairbench_exe);
            if ui.button("Browse…").clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file() {
                    self.fairbench_exe = path.display().to_string();
                }
            }
            ui.label("console:");
            egui::ComboBox::from_id_salt("fairbench_console")
                .selected_text(self.fairbench_console.clone())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.fairbench_console, "S".to_string(), "S (Series S)");
                    ui.selectable_value(&mut self.fairbench_console, "X".to_string(), "X (Series X)");
                });
        });
        let launch_enabled = kit_found && !self.fairbench_exe.trim().is_empty();
        if ui.add_enabled(launch_enabled, egui::Button::new("Launch FairBench")).clicked() {
            let exe = self.fairbench_exe.trim().to_string();
            if !Path::new(&exe).exists() {
                self.log(ToastKind::Error, format!("executable not found: {exe}"));
            } else if let Some(kit) = kit_path.clone() {
                let profile: &'static str = if self.fairbench_console == "X" { "series-x" } else { "series-s" };
                self.spawn_fairbench(kit.join("run_fairbench.ps1"), exe, profile);
            }
        }
        ui.separator();
        // Build scrubbed draft card.
        ui.label(egui::RichText::new("Build scrubbed draft").strong());
        ui.horizontal(|ui| {
            ui.label("input (folder/ZIP):");
            ui.text_edit_singleline(&mut self.input_path);
        });
        ui.horizontal(|ui| {
            if ui.button("Browse Folder…").clicked() {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.input_path = path.display().to_string();
                }
            }
            if ui
                .button("Browse ZIP…")
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new().add_filter("ZIP archive", &["zip"]).pick_file() {
                    self.input_path = path.display().to_string();
                }
            }
            ui.label(egui::RichText::new("(or drag and drop a folder/ZIP)").small());
        });
        ui.horizontal(|ui| {
            ui.label("run code AV-...:");
            ui.text_edit_singleline(&mut self.run_code);
            ui.label("console:");
            egui::ComboBox::from_id_salt("build_console")
                .selected_text(self.console_choice.clone())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.console_choice, "S".to_string(), "S (Series S)");
                    ui.selectable_value(&mut self.console_choice, "X".to_string(), "X (Series X)");
                });
            ui.checkbox(&mut self.crashed, "crashed run (failed_runs)");
        });
        if let Some(exp) = self.build_expires_at {
            ui.horizontal(|ui| {
                ui.label(format!("expires_at {exp} - countdown {}", fmt_countdown(exp - now)));
                if ui.button("Clear expiry").clicked() {
                    self.build_expires_at = None;
                }
            });
        }
        let build_valid = !self.input_path.trim().is_empty() && !self.run_code.trim().is_empty();
        if !build_valid {
            ui.label(egui::RichText::new("Enter an input folder/ZIP and a run code to build.").small().italics());
        }
        if ui.add_enabled(build_valid, egui::Button::new("Build scrubbed draft")).clicked() {
            self.spawn_build();
        }
        ui.label("Dumps (.dmp/.mdmp/.etl/.evtx) are always stripped; screenshots are stripped unless Send screenshots is on in Settings.");
    }

    fn ui_drafts(&mut self, ui: &mut egui::Ui) {
        ui.heading("Scrubbed Drafts");
        ui.separator();
        let pending_count = self.drafts.iter().filter(|d| d.status == DraftStatus::Pending).count();
        let selected_status = self
            .selected_draft
            .as_ref()
            .and_then(|id| self.drafts.iter().find(|d| &d.id == id))
            .map(|d| d.status.clone());
        let can_send = matches!(selected_status, Some(DraftStatus::Pending));
        let has_selection = self.selected_draft.is_some();
        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                self.spawn_refresh_drafts();
            }
            if ui.add_enabled(can_send, egui::Button::new("Send Selected")).clicked() {
                if let Some(id) = self.selected_draft.clone() {
                    self.spawn_send(id);
                }
            }
            if ui.button(format!("Batch Send Pending ({pending_count})")).clicked() {
                self.spawn_batch_send();
            }
            if ui.add_enabled(has_selection, egui::Button::new("Delete")).clicked() {
                if let Some(id) = self.selected_draft.clone() {
                    self.spawn_delete(id);
                }
            }
        });
        let now = chrono::Utc::now().timestamp();
        let mut clicked_draft: Option<String> = None;
        let mut clicked_file: Option<String> = None;
        // Single scroll for the queue list, inspector, and preview. Drafts
        // are borrowed by reference: no per-frame clones of drafts or texts.
        egui::ScrollArea::vertical().show(ui, |ui| {
            for d in &self.drafts {
                ui.horizontal(|ui| {
                    let selected = self.selected_draft.as_deref() == Some(d.id.as_str());
                    if ui
                        .selectable_label(selected, format!("{}  {} [{}]", d.run_code, d.console, d.id))
                        .clicked()
                    {
                        clicked_draft = Some(d.id.clone());
                    }
                    ui.label(
                        egui::RichText::new(d.status.as_str())
                            .background_color(status_color(&d.status))
                            .color(egui::Color32::WHITE),
                    );
                    if let Some(cd) = d.countdown_secs(now) {
                        ui.label(fmt_countdown(cd));
                    }
                    ui.label(format!("replacements: {}", d.total_replacements()));
                });
            }
            if self.drafts.is_empty() {
                ui.label("No drafts yet. Build one in Assignments & Run.");
            }
            if let Some(id) = self.selected_draft.clone() {
                if let Some(draft) = self.drafts.iter().find(|d| d.id == id) {
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("Draft {} - {} console {}", draft.id, draft.run_code, draft.console))
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new(draft.status.as_str())
                            .background_color(status_color(&draft.status))
                            .color(egui::Color32::WHITE),
                    );
                    ui.label(format!(
                        "crashed: {} | total replacements: {}",
                        draft.crashed,
                        draft.total_replacements()
                    ));
                    if let Some(summary) = &draft.crash_summary {
                        ui.label(format!("crash_summary: {summary}"));
                    }
                    if draft.status == DraftStatus::QuarantinedPii {
                        let counts_txt =
                            draft.pii_counts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
                        ui.label(
                            egui::RichText::new(format!(
                                "QUARANTINED (PII counts: {counts_txt}). Remediation: inspect the scrubbed preview below, fix the source log, rebuild the draft, then send the new pending draft. Nothing was published."
                            ))
                            .color(egui::Color32::from_rgb(230, 110, 90)),
                        );
                    }
                    if draft.status == DraftStatus::HardwareMismatch {
                        ui.label(
                            egui::RichText::new(format!(
                                "HARDWARE MISMATCH on field '{}'. Rebuild the draft on the claimed hardware class or ask a Lead in Discord. Nothing was published.",
                                draft.mismatch_field.clone().unwrap_or_default()
                            ))
                            .color(egui::Color32::from_rgb(230, 160, 80)),
                        );
                    }
                    if draft.status == DraftStatus::DeadExpired {
                        ui.label(
                            egui::RichText::new(
                                "EXPIRED: Send is blocked. A Lead late-draft override in Discord is required.",
                            )
                            .color(egui::Color32::from_rgb(180, 180, 190)),
                        );
                    }
                    if let Some(err) = &draft.last_error {
                        ui.label(format!("last error: {err}"));
                    }
                    ui.label("Per-file replacement counts:");
                    for f in &draft.files {
                        let counts_txt =
                            f.counts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
                        let label = if counts_txt.is_empty() {
                            f.name.clone()
                        } else {
                            format!("{} ({})", f.name, counts_txt)
                        };
                        let selected = self.selected_file.as_deref() == Some(f.name.as_str());
                        if ui.selectable_label(selected, label).clicked() {
                            clicked_file = Some(f.name.clone());
                        }
                    }
                    if let Some(fname) = self.selected_file.clone() {
                        if let Some(file) = draft.files.iter().find(|f| f.name == fname) {
                            ui.separator();
                            ui.label(egui::RichText::new(format!("Scrubbed preview: {fname}")).strong());
                            // One read-only selectable monospace preview,
                            // rendered from the stored (truncated) preview
                            // text by reference: no editable clone, no
                            // second render of the same text.
                            if !file.preview.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(file.preview.as_str()).font(egui::FontId::monospace(12.0)),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Wrap)
                                    .selectable(true),
                                );
                            } else {
                                let truncated: String = file.text.chars().take(4000).collect();
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(truncated.as_str()).font(egui::FontId::monospace(12.0)),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Wrap)
                                    .selectable(true),
                                );
                            }
                        }
                    }
                }
            }
        });
        if let Some(id) = clicked_draft {
            self.selected_draft = Some(id.clone());
            self.selected_file = self
                .drafts
                .iter()
                .find(|d| d.id == id)
                .and_then(|d| d.files.first().map(|f| f.name.clone()));
        }
        if let Some(fname) = clicked_file {
            self.selected_file = Some(fname);
        }
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Settings");
            if let Some(saved) = &self.saved_at {
                ui.label(egui::RichText::new(format!("Saved {saved}")).color(egui::Color32::from_rgb(90, 200, 120)).small());
            }
        });
        ui.separator();
        if let Some(w) = self.settings_warning.clone() {
            ui.label(egui::RichText::new(w).color(egui::Color32::from_rgb(230, 180, 80)));
        }
        ui.label(egui::RichText::new("Opt-in switches (all default OFF, saved instantly)").strong());
        let c1 = ui
            .checkbox(&mut self.settings.connect_activity, "Connect to actiVIty (master switch; OFF = no socket ever opened)")
            .changed();
        let c2 = ui.checkbox(&mut self.settings.send_screenshots, "Send screenshots in scrubbed drafts").changed();
        let c3 = ui
            .checkbox(&mut self.settings.auto_send_runs, "Auto-send runs (and retry network/5xx failures)")
            .changed();
        let c4 = ui.checkbox(&mut self.settings.check_github_updates, "Check GitHub for updates").changed();
        if c1 || c2 || c3 || c4 {
            self.save_settings();
        }
        ui.separator();
        ui.label(egui::RichText::new("Pairing").strong());
        ui.horizontal(|ui| {
            ui.label("pairing code:");
            ui.add(egui::TextEdit::singleline(&mut self.pair_code).password(true));
            if ui.button("Pair").clicked() {
                self.spawn_pair();
            }
            if ui.button("View Transparency").clicked() {
                self.open_transparency();
            }
        });
        ui.horizontal(|ui| {
            if self.confirm_unlink {
                ui.label(
                    egui::RichText::new("Unlink this device? The locally stored token will be removed.")
                        .color(egui::Color32::from_rgb(230, 110, 90)),
                );
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Confirm Unlink").color(egui::Color32::WHITE))
                            .fill(egui::Color32::from_rgb(150, 40, 35)),
                    )
                    .clicked()
                {
                    self.spawn_unlink();
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_unlink = false;
                }
            } else if ui
                .add(
                    egui::Button::new(egui::RichText::new("Unlink").color(egui::Color32::from_rgb(230, 140, 120)))
                        .fill(egui::Color32::from_rgb(70, 30, 28)),
                )
                .clicked()
            {
                self.confirm_unlink = true;
            }
            ui.label(format!("paired discord_id: {}", self.settings.discord_id.clone().unwrap_or_else(|| "-".to_string())));
        });
        // Advanced: collapsed by default.
        let mut advanced_changed = false;
        egui::CollapsingHeader::new("Advanced").default_open(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("API base URL:");
                let resp = ui.text_edit_singleline(&mut self.settings.api_base_url);
                if resp.changed() {
                    self.health_text = "not checked".to_string();
                    self.health_ok = None;
                    advanced_changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Device label:");
                let resp = ui.text_edit_singleline(&mut self.settings.device_label);
                if resp.changed() {
                    advanced_changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Custom kit path override:");
                let resp = ui.text_edit_singleline(self.settings.kit_path_override.get_or_insert_with(String::new));
                if resp.changed() {
                    advanced_changed = true;
                }
                if ui.button("Browse…").clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_folder() {
                        self.settings.kit_path_override = Some(path.display().to_string());
                        advanced_changed = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Test Connection (/health)").clicked() {
                    self.spawn_health();
                }
                ui.label(format!("health: {}", self.health_text));
            });
        });
        if advanced_changed {
            self.save_settings();
        }
        ui.label(egui::RichText::new(format!("settings file: {}", self.settings_path.display())).small());
    }

    fn ui_transparency_modal(&mut self, ctx: &egui::Context) {
        if !self.transparency_open {
            return;
        }
        let mut accept_clicked = false;
        let mut cancel_clicked = false;
        egui::Window::new("Transparency Screen")
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    ui.label(egui::RichText::new("What a scrubbed draft sends").strong());
                    for line in [
                        "Hardware class info: GPU model/vendor, CPU model, system RAM, VRAM, OS name/build (pc_info, private fields removed).",
                        "FPS, frametime and pacing metrics per pass (avg/min/max FPS, 1% and 0.1% lows, frame counts, durations).",
                        "Gate receipts G1-G4 and Item 5 with the overall verdict, and consoleValuesHeld fair-check status.",
                        "Crash flags (crashed/cancelled, failure kind), a crash_summary of error codes and module names, and scrubbed crash log lines such as DXGI_ERROR_DEVICE_REMOVED / 0x887A0005.",
                        "On-device scrubbing replaces only private substrings: [folder] for home/user paths, [user] for usernames/host values, [redacted] for emails, tokens, serials, MAC and IP addresses.",
                    ] {
                        ui.label(format!("• {line}"));
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("What never leaves this machine").strong());
                    for line in [
                        "Windows usernames and user-domain values.",
                        "PC/host names and home folder paths.",
                        "Serial numbers, MAC addresses, and IP addresses.",
                        "Unscrubbed logs (anything that has not passed through the scrubber).",
                        "Memory dumps (.dmp/.mdmp) and trace captures (.etl/.evtx) - always stripped.",
                    ] {
                        ui.label(format!("• {line}"));
                    }
                    ui.separator();
                    ui.label("The server re-scans every upload. PII hits quarantine the upload (422, nothing publishes). Late drafts (202) count only with a Lead override in Discord. Expired unsent drafts become dead_expired.");
                });
                ui.checkbox(&mut self.transparency_check, "I have read this screen and accept it");
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.transparency_check, egui::Button::new("Accept")).clicked() {
                        accept_clicked = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel_clicked = true;
                    }
                });
            });
        // No Window::open() flag to resurrect the modal: Accept and Cancel
        // close it immediately here.
        if accept_clicked {
            self.settings.transparency_accepted = true;
            self.save_settings();
            self.transparency_open = false;
            self.log(ToastKind::Success, "transparency accepted");
            if !self.pair_code.trim().is_empty() {
                self.spawn_pair();
            }
        }
        if cancel_clicked {
            self.transparency_open = false;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_messages();
        // Drag-and-drop: load the first dropped path into the draft builder.
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            if let Some(p) = f.path {
                self.input_path = p.display().to_string();
                self.tab = Tab::AssignmentsRun;
                self.log(ToastKind::Info, format!("dropped path loaded: {}", self.input_path));
            }
        }
        if self.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        egui::SidePanel::left("tabs").default_width(185.0).show(ctx, |ui| {
            ui.heading("actiVIty Workbench");
            ui.label(egui::RichText::new("Pure-Rust telemetry & FairBench runner").small());
            ui.separator();
            for (tab, label) in [
                (Tab::AssignmentsRun, "Assignments & Run"),
                (Tab::Drafts, "Scrubbed Drafts"),
                (Tab::Settings, "Settings"),
            ] {
                let selected = self.tab == tab;
                if ui.selectable_label(selected, label).clicked() {
                    self.tab = tab;
                }
            }
            ui.separator();
            let dot = |ui: &mut egui::Ui, on: bool, label: &str, on_text: Option<&str>| {
                let color = if on {
                    egui::Color32::from_rgb(80, 200, 110)
                } else {
                    egui::Color32::from_rgb(130, 130, 140)
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("●").color(color));
                    ui.label(on_text.unwrap_or(label).to_string());
                });
            };
            dot(ui, self.settings.connect_activity, "Connect", None);
            dot(ui, self.settings.token.is_some(), "Paired", None);
            let (health_on, health_label) = match self.health_ok {
                Some(true) => (true, "Health"),
                Some(false) => (false, "Health"),
                None => (false, "Health"),
            };
            let health_color = match self.health_ok {
                Some(true) => egui::Color32::from_rgb(80, 200, 110),
                Some(false) => egui::Color32::from_rgb(220, 80, 70),
                None => egui::Color32::from_rgb(130, 130, 140),
            };
            let _ = health_on;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("●").color(health_color));
                ui.label(health_label);
            });
            if self.is_busy() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Working: {}", self.active_ops.iter().cloned().collect::<Vec<_>>().join(", ")));
                });
            }
            if let Some(saved) = &self.saved_at {
                ui.label(egui::RichText::new(format!("Saved {saved}")).color(egui::Color32::from_rgb(90, 200, 120)).small());
            }
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some((kind, text)) = &self.toast {
                let (bg, fg) = toast_colors(*kind);
                ui.label(egui::RichText::new(text.as_str()).background_color(bg).color(fg));
            }
            match self.tab {
                Tab::AssignmentsRun => self.ui_assignments_run(ui),
                Tab::Drafts => self.ui_drafts(ui),
                Tab::Settings => self.ui_settings(ui),
            }
            ui.separator();
            egui::CollapsingHeader::new("Activity Log").default_open(false).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    if self.activity_log.is_empty() {
                        ui.label("No activity yet.");
                    }
                    for m in &self.activity_log {
                        ui.label(egui::RichText::new(m.as_str()).font(egui::FontId::monospace(11.0)));
                    }
                });
            });
        });
        self.ui_transparency_modal(ctx);
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1150.0, 780.0]),
        ..Default::default()
    };
    eframe::run_native(
        "actiVIty Workbench",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(App::new()))
        }),
    )
}
