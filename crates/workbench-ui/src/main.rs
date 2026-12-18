//! activity-workbench GUI (pure-Rust dark mode, eframe/egui).
//!
//! Tabs: Workspace, Assignments, Scrubbed Drafts, Settings.
//! All network calls run on worker threads via mpsc channels.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use workbench_core::claims::{expand_assignments, scan_file_malware, sha256_file, verify_sha256, RunSpec};
use workbench_core::client::{ActivityClient, AssignmentsResponse, HealthResponse, PairResponse};
use workbench_core::drafts::{batch_send_pending, build_draft, send_draft, BuildOptions, Draft, DraftQueue, DraftStatus};
use workbench_core::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Workspace,
    Assignments,
    Drafts,
    Settings,
}

enum Msg {
    Health(Result<HealthResponse, String>),
    Assignments(Result<AssignmentsResponse, String>),
    Pair(Result<PairResponse, String>),
    Unlink(Result<bool, String>),
    BuiltDraft(Result<Draft, String>),
    DraftSent(String, String),
    BatchSent(String),
    ShaResult(String),
    Defender(String),
}

struct App {
    settings: Settings,
    settings_path: PathBuf,
    tab: Tab,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    busy: bool,
    // settings tab
    pair_code: String,
    transparency_open: bool,
    transparency_check: bool,
    health_text: String,
    // workspace tab
    kit_path: String,
    input_path: String,
    run_code: String,
    console_choice: String,
    crashed: bool,
    sha_path: String,
    sha_expected: String,
    sha_result: String,
    defender_result: String,
    // assignments tab
    assignments: Vec<RunSpec>,
    assignments_discord: String,
    // drafts tab
    queue: DraftQueue,
    drafts: Vec<Draft>,
    selected_draft: Option<String>,
    selected_file: Option<String>,
    messages: Vec<String>,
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

impl App {
    fn new() -> Self {
        let settings_path = Settings::default_path();
        let settings = Settings::load_from(&settings_path);
        let (tx, rx) = channel::<Msg>();
        let queue = DraftQueue::new(DraftQueue::default_dir());
        let kit_path = detect_kit().map(|p| p.display().to_string()).unwrap_or_default();
        let drafts = queue.list();
        Self {
            settings,
            settings_path,
            tab: Tab::Workspace,
            tx,
            rx,
            busy: false,
            pair_code: String::new(),
            transparency_open: false,
            transparency_check: false,
            health_text: "not checked".to_string(),
            kit_path,
            input_path: String::new(),
            run_code: String::new(),
            console_choice: "S".to_string(),
            crashed: false,
            sha_path: String::new(),
            sha_expected: String::new(),
            sha_result: String::new(),
            defender_result: String::new(),
            assignments: Vec::new(),
            assignments_discord: String::new(),
            queue,
            drafts,
            selected_draft: None,
            selected_file: None,
            messages: Vec::new(),
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save_to(&self.settings_path) {
            self.messages.push(format!("settings save failed: {e}"));
        }
    }

    fn log(&mut self, m: impl Into<String>) {
        self.messages.push(m.into());
        if self.messages.len() > 40 {
            self.messages.remove(0);
        }
    }

    fn client(&self) -> ActivityClient {
        ActivityClient::new(self.settings.clone())
    }

    fn spawn_pair(&mut self) {
        if self.pair_code.trim().is_empty() {
            self.log("enter a pairing code first");
            return;
        }
        if !self.settings.transparency_accepted {
            self.transparency_open = true;
            return;
        }
        let client = self.client();
        let tx = self.tx.clone();
        let code = self.pair_code.clone();
        let label = self.settings.device_label.clone();
        self.busy = true;
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Pair(client.pair(&code, &label).map_err(|e| e.to_string())));
        });
    }

    fn poll_messages(&mut self) {
        let mut pending: Vec<Msg> = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            pending.push(m);
        }
        for m in pending {
            self.busy = false;
            match m {
                Msg::Health(Ok(h)) => {
                    self.health_text = format!("ok={} athena_configured={}", h.ok, h.athena_configured);
                }
                Msg::Health(Err(e)) => {
                    self.health_text = format!("health failed: {e}");
                }
                Msg::Assignments(Ok(resp)) => {
                    self.assignments_discord = resp.discord_id.clone();
                    self.assignments = expand_assignments(&resp.assignments);
                    self.log(format!("loaded {} run spec(s)", self.assignments.len()));
                }
                Msg::Assignments(Err(e)) => self.log(format!("assignments failed: {e}")),
                Msg::Pair(Ok(resp)) => {
                    self.settings.token = Some(resp.token);
                    self.settings.discord_id = Some(resp.discord_id);
                    self.pair_code.clear();
                    self.save_settings();
                    self.log("paired; token saved locally");
                }
                Msg::Pair(Err(e)) => self.log(format!("pairing failed: {e}")),
                Msg::Unlink(Ok(unlinked)) => {
                    if unlinked {
                        self.settings.token = None;
                        self.settings.discord_id = None;
                        self.save_settings();
                    }
                    self.log(format!("unlink complete (unlinked={unlinked})"));
                }
                Msg::Unlink(Err(e)) => self.log(format!("unlink failed: {e}")),
                Msg::BuiltDraft(Ok(d)) => {
                    self.log(format!("built draft {} [{}]", d.id, d.status.as_str()));
                    self.selected_draft = Some(d.id.clone());
                    self.drafts = self.queue.list();
                }
                Msg::BuiltDraft(Err(e)) => self.log(format!("draft build failed: {e}")),
                Msg::DraftSent(id, outcome) => {
                    self.log(format!("draft {id}: {outcome}"));
                    self.drafts = self.queue.list();
                }
                Msg::BatchSent(summary) => {
                    self.log(summary);
                    self.drafts = self.queue.list();
                }
                Msg::ShaResult(s) => self.sha_result = s,
                Msg::Defender(s) => self.defender_result = s,
            }
        }
    }

    fn ui_workspace(&mut self, ui: &mut egui::Ui) {
        ui.heading("Workspace");
        ui.separator();
        let kit_found = !self.kit_path.is_empty() && Path::new(&self.kit_path).join("run_fairbench.ps1").exists();
        ui.horizontal(|ui| {
            ui.label("FairBench kit:");
            ui.text_edit_singleline(&mut self.kit_path);
            if ui.button("Detect").clicked() {
                self.kit_path = detect_kit().map(|p| p.display().to_string()).unwrap_or_default();
            }
        });
        ui.label(if kit_found {
            egui::RichText::new("kit detected").color(egui::Color32::GREEN)
        } else {
            egui::RichText::new("kit NOT detected (set the path above or LUNA_FAIRBENCH_KIT)")
                .color(egui::Color32::from_rgb(220, 160, 70))
        });
        ui.separator();
        ui.label(egui::RichText::new("SHA-256 verification").strong());
        ui.horizontal(|ui| {
            ui.label("file:");
            ui.text_edit_singleline(&mut self.sha_path);
            ui.label("expected hex:");
            ui.text_edit_singleline(&mut self.sha_expected);
        });
        if ui.button("Verify SHA-256").clicked() {
            let tx = self.tx.clone();
            let path = PathBuf::from(self.sha_path.clone());
            let expected = self.sha_expected.clone();
            self.busy = true;
            std::thread::spawn(move || {
                let msg = match verify_sha256(&path, &expected) {
                    Ok(true) => format!("SHA-256 verified: {}", sha256_file(&path).unwrap_or_default()),
                    Ok(false) => format!("SHA-256 MISMATCH (actual {})", sha256_file(&path).unwrap_or_default()),
                    Err(e) => format!("SHA-256 error: {e}"),
                };
                let _ = tx.send(Msg::ShaResult(msg));
            });
        }
        if !self.sha_result.is_empty() {
            ui.label(&self.sha_result);
        }
        ui.separator();
        ui.label(egui::RichText::new("Windows Defender scan (MpCmdRun)").strong());
        if ui.button("Run Defender scan on file above").clicked() {
            let tx = self.tx.clone();
            let path = PathBuf::from(self.sha_path.clone());
            self.busy = true;
            std::thread::spawn(move || {
                let r = scan_file_malware(&path);
                let s = match &r.scan {
                    workbench_core::claims::MalwareScanStatus::Clean => "Defender: clean".to_string(),
                    workbench_core::claims::MalwareScanStatus::ThreatFoundOrError { detail } => {
                        format!("Defender: threat/error: {detail}")
                    }
                    workbench_core::claims::MalwareScanStatus::Unavailable { reason } => {
                        format!("Defender unavailable (fallback): {reason}")
                    }
                    workbench_core::claims::MalwareScanStatus::SkippedUnsupportedPlatform => {
                        "Defender scan skipped on this platform".to_string()
                    }
                };
                let _ = tx.send(Msg::Defender(s));
            });
        }
        if !self.defender_result.is_empty() {
            ui.label(&self.defender_result);
        }
        ui.separator();
        ui.label(egui::RichText::new("Build scrubbed draft").strong());
        ui.horizontal(|ui| {
            ui.label("input (folder/ZIP):");
            ui.text_edit_singleline(&mut self.input_path);
        });
        ui.horizontal(|ui| {
            ui.label("run code AV-...:");
            ui.text_edit_singleline(&mut self.run_code);
            ui.label("console:");
            egui::ComboBox::from_id_salt("console_choice")
                .selected_text(self.console_choice.clone())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.console_choice, "S".to_string(), "S (Series S)");
                    ui.selectable_value(&mut self.console_choice, "X".to_string(), "X (Series X)");
                });
            ui.checkbox(&mut self.crashed, "crashed run (failed_runs)");
        });
        if ui.button("Build scrubbed draft").clicked() {
            let tx = self.tx.clone();
            let queue_dir = self.queue.dir.clone();
            let input = PathBuf::from(self.input_path.clone());
            let code = self.run_code.clone();
            let console = self.console_choice.clone();
            let crashed = self.crashed;
            let include = self.settings.send_screenshots;
            self.busy = true;
            std::thread::spawn(move || {
                let queue = DraftQueue::new(queue_dir);
                let r = build_draft(&queue, &input, &code, &console, &BuildOptions { include_screenshots: include, crashed, expires_at: None })
                    .map_err(|e| e.to_string());
                let _ = tx.send(Msg::BuiltDraft(r));
            });
        }
        ui.label("Dumps (.dmp/.mdmp/.etl/.evtx) are always stripped; screenshots are stripped unless Send screenshots is on in Settings.");
    }

    fn ui_assignments(&mut self, ui: &mut egui::Ui) {
        ui.heading("Assignments");
        ui.separator();
        ui.label(
            egui::RichText::new("Claiming happens in Discord (#tester-claims), never auto-claimed from this app. This tab only shows claims already made for your paired Discord ID.")
                .color(egui::Color32::from_rgb(230, 200, 90)),
        );
        ui.horizontal(|ui| {
            if ui.button("Fetch assignments").clicked() {
                let client = self.client();
                let tx = self.tx.clone();
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Assignments(client.assignments().map_err(|e| e.to_string())));
                });
            }
            if !self.assignments_discord.is_empty() {
                ui.label(format!("discord_id: {}", self.assignments_discord));
            }
        });
        let now = chrono::Utc::now().timestamp();
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("assignments_grid").striped(true).show(ui, |ui| {
                ui.label(egui::RichText::new("Run code").strong());
                ui.label(egui::RichText::new("Console").strong());
                ui.label(egui::RichText::new("Build").strong());
                ui.label(egui::RichText::new("Snapshot").strong());
                ui.label(egui::RichText::new("Countdown").strong());
                ui.end_row();
                for spec in &self.assignments {
                    ui.label(&spec.run_code);
                    ui.label(&spec.console);
                    ui.label(format!("{}/{}", spec.owner, spec.repo));
                    ui.label(format!("{} @ {}", spec.snapshot_tag, spec.snapshot_commit));
                    ui.label(fmt_countdown(spec.expires_at - now));
                    ui.end_row();
                }
            });
            if self.assignments.is_empty() {
                ui.label("No assignments loaded. Pair first (Settings), enable Connect, then Fetch. BOTH claims appear as separate S and X rows.");
            }
        });
    }

    fn ui_drafts(&mut self, ui: &mut egui::Ui) {
        ui.heading("Scrubbed Drafts");
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                self.drafts = self.queue.list();
            }
            let send_enabled = self.selected_draft.is_some();
            if ui.add_enabled(send_enabled, egui::Button::new("Send selected")).clicked() {
                let id = self.selected_draft.clone().unwrap();
                let client = self.client();
                let tx = self.tx.clone();
                let queue_dir = self.queue.dir.clone();
                self.busy = true;
                std::thread::spawn(move || {
                    let queue = DraftQueue::new(queue_dir);
                    let outcome = match queue.load(&id) {
                        Ok(mut d) => match send_draft(&queue, &client, &mut d) {
                            Ok(st) => format!("status={}", st.as_str()),
                            Err(e) => format!("error: {e} (status={})", d.status.as_str()),
                        },
                        Err(e) => format!("load error: {e}"),
                    };
                    let _ = tx.send(Msg::DraftSent(id, outcome));
                });
            }
            if ui.button("Batch Send Pending").clicked() {
                let client = self.client();
                let tx = self.tx.clone();
                let queue_dir = self.queue.dir.clone();
                self.busy = true;
                std::thread::spawn(move || {
                    let queue = DraftQueue::new(queue_dir);
                    let results = batch_send_pending(&queue, &client);
                    let sent = results.iter().filter(|r| r.error.is_none()).count();
                    let summary = format!("batch send: {} attempted, {} ok, {} errors", results.len(), sent, results.len() - sent);
                    let _ = tx.send(Msg::BatchSent(summary));
                });
            }
        });
        let now = chrono::Utc::now().timestamp();
        let drafts_snapshot = self.drafts.clone();
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for d in &drafts_snapshot {
                ui.horizontal(|ui| {
                    let selected = self.selected_draft.as_deref() == Some(d.id.as_str());
                    if ui.selectable_label(selected, format!("{}  {} [{}]", d.run_code, d.console, d.id)).clicked() {
                        self.selected_draft = Some(d.id.clone());
                        self.selected_file = d.files.first().map(|f| f.name.clone());
                    }
                    ui.label(
                        egui::RichText::new(d.status.as_str())
                            .background_color(status_color(&d.status))
                            .color(egui::Color32::WHITE),
                    );
                    if let Some(cd) = d.countdown_secs(now) {
                        ui.label(format!("countdown {}s ({})", cd, fmt_countdown(cd)));
                    }
                    ui.label(format!("replacements: {}", d.total_replacements()));
                });
            }
            if drafts_snapshot.is_empty() {
                ui.label("No drafts yet. Build one in Workspace.");
            }
        });
        ui.separator();
        if let Some(id) = self.selected_draft.clone() {
            if let Some(draft) = self.drafts.iter().find(|d| d.id == id).cloned() {
                ui.label(egui::RichText::new(format!("Draft {} — {} console {}", draft.id, draft.run_code, draft.console)).strong());
                ui.label(format!("status: {} | crashed: {} | total replacements: {}", draft.status.as_str(), draft.crashed, draft.total_replacements()));
                if let Some(exp) = draft.expires_at {
                    ui.label(format!("expires_at {exp} — countdown {}", fmt_countdown(exp - now)));
                }
                if draft.status == DraftStatus::QuarantinedPii {
                    let counts_txt = draft.pii_counts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
                    ui.label(egui::RichText::new(format!("QUARANTINED (PII counts: {counts_txt}). Remediation: inspect the scrubbed preview below, fix the source log, rebuild the draft from Workspace, then resend. Nothing was published.")).color(egui::Color32::from_rgb(230, 110, 90)));
                }
                if draft.status == DraftStatus::HardwareMismatch {
                    ui.label(egui::RichText::new(format!("HARDWARE MISMATCH on field '{}'. Rebuild the draft on the claimed hardware class or ask a Lead in Discord. Nothing was published.", draft.mismatch_field.clone().unwrap_or_default())).color(egui::Color32::from_rgb(230, 160, 80)));
                }
                if draft.status == DraftStatus::DeadExpired {
                    ui.label(egui::RichText::new("EXPIRED: Send is blocked. A Lead late-draft override in Discord is required.").color(egui::Color32::from_rgb(180, 180, 190)));
                }
                if let Some(err) = &draft.last_error {
                    ui.label(format!("last error: {err}"));
                }
                ui.label("Per-file replacement counts:");
                for f in &draft.files {
                    let counts_txt = f.counts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
                    let label = if counts_txt.is_empty() { f.name.clone() } else { format!("{} ({})", f.name, counts_txt) };
                    let selected = self.selected_file.as_deref() == Some(f.name.as_str());
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_file = Some(f.name.clone());
                    }
                }
                if let Some(fname) = self.selected_file.clone() {
                    ui.separator();
                    ui.label(egui::RichText::new(format!("Scrubbed preview: {fname}")).strong());
                    let text = draft.file_text(&fname).unwrap_or("").to_string();
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(&mut text.clone()).desired_rows(12).font(egui::FontId::monospace(12.0)));
                        ui.label(egui::RichText::new(text).font(egui::FontId::monospace(12.0)));
                    });
                }
            }
        }
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.separator();
        ui.label(egui::RichText::new("Opt-in switches (all default OFF)").strong());
        ui.checkbox(&mut self.settings.connect_activity, "Connect to actiVIty (master switch; OFF = no socket ever opened)");
        ui.checkbox(&mut self.settings.send_screenshots, "Send screenshots in scrubbed drafts");
        ui.checkbox(&mut self.settings.auto_send_runs, "Auto-send runs (and retry network/5xx failures)");
        ui.checkbox(&mut self.settings.check_github_updates, "Check GitHub for updates");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("API base URL:");
            ui.text_edit_singleline(&mut self.settings.api_base_url);
        });
        ui.horizontal(|ui| {
            ui.label("Device label:");
            ui.text_edit_singleline(&mut self.settings.device_label);
        });
        ui.label(format!("paired discord_id: {}", self.settings.discord_id.clone().unwrap_or_else(|| "-".to_string())));
        ui.label(format!("transparency accepted: {}", self.settings.transparency_accepted));
        ui.separator();
        ui.label(egui::RichText::new("Pairing").strong());
        ui.horizontal(|ui| {
            ui.label("pairing code:");
            ui.add(egui::TextEdit::singleline(&mut self.pair_code).password(true));
            if ui.button("Pair").clicked() {
                self.spawn_pair();
            }
            if ui.button("View Transparency Screen").clicked() {
                self.transparency_open = true;
            }
            if ui.button("Unlink").clicked() {
                let client = self.client();
                let tx = self.tx.clone();
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Unlink(client.unlink().map_err(|e| e.to_string())));
                });
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Check connection / health").clicked() {
                let client = self.client();
                let tx = self.tx.clone();
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Health(client.health().map_err(|e| e.to_string())));
                });
            }
            ui.label(format!("health: {}", self.health_text));
        });
        if ui.button("Save settings").clicked() {
            self.save_settings();
            self.log("settings saved");
        }
        ui.label(format!("settings file: {}", self.settings_path.display()));
    }

    fn ui_transparency_modal(&mut self, ctx: &egui::Context) {
        if !self.transparency_open {
            return;
        }
        let mut open = self.transparency_open;
        egui::Window::new("Transparency Screen")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    ui.label(egui::RichText::new("What a scrubbed draft sends").strong());
                    for line in [
                        "Hardware class info: GPU model/vendor, CPU model, system RAM, VRAM, OS name/build (pc_info, private fields removed).",
                        "FPS, frametime and pacing metrics per pass (avg/min/max FPS, 1% and 0.1% lows, frame counts, durations).",
                        "Gate receipts G1-G4 and Item 5 with the overall verdict, and consoleValuesHeld fair-check status.",
                        "Crash flags (crashed/cancelled, failure kind) and scrubbed crash log lines, including module names and error codes such as DXGI_ERROR_DEVICE_REMOVED / 0x887A0005.",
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
                        self.settings.transparency_accepted = true;
                        self.save_settings();
                        self.transparency_open = false;
                        self.log("transparency accepted");
                        if !self.pair_code.trim().is_empty() {
                            self.spawn_pair();
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        self.transparency_open = false;
                    }
                });
            });
        self.transparency_open = open;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_messages();
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        egui::SidePanel::left("tabs").default_width(170.0).show(ctx, |ui| {
            ui.heading("actiVIty\nWorkbench");
            ui.label(egui::RichText::new("pure-Rust fork of\nLUNA Benchmark Studio").small());
            ui.separator();
            for (tab, label) in [
                (Tab::Workspace, "Workspace"),
                (Tab::Assignments, "Assignments"),
                (Tab::Drafts, "Scrubbed Drafts"),
                (Tab::Settings, "Settings"),
            ] {
                let selected = self.tab == tab;
                if ui.selectable_label(selected, label).clicked() {
                    self.tab = tab;
                }
            }
            ui.separator();
            if self.busy {
                ui.label("working...");
                ui.spinner();
            }
            ui.label(format!("connect_activity: {}", self.settings.connect_activity));
            ui.label(format!("paired: {}", self.settings.token.is_some()));
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                Tab::Workspace => self.ui_workspace(ui),
                Tab::Assignments => self.ui_assignments(ui),
                Tab::Drafts => self.ui_drafts(ui),
                Tab::Settings => self.ui_settings(ui),
            }
            if !self.messages.is_empty() {
                ui.separator();
                ui.label(egui::RichText::new("Messages").strong());
                for m in self.messages.iter().rev().take(5) {
                    ui.label(m);
                }
            }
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
