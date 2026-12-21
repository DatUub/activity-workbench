// SPDX-License-Identifier: GPL-3.0-or-later
//! One in-flight item at most. The front stays on disk until the scrubbed
//! draft has been saved, including when the process is interrupted.
use super::*;

#[derive(Clone, Debug)]
pub(super) enum QueueAction {
    Toggle(RunSpec),
    AddAll,
    StartAll,
    Remove(usize),
    Move(usize, usize),
    Clear,
    Start,
    Pause,
    Skip,
    ClearSelection,
    Game(String),
    BrowseGame,
    Delivery(Result<(Draft, Option<String>), String>),
}
#[derive(Default, Debug, PartialEq)]
pub(super) enum Phase {
    #[default]
    Idle,
    Checking,
    Preparing,
    Running,
    Saving,
    Paused(String),
}

#[derive(Default)]
pub(super) struct RunQueue {
    pub phase: Phase,
    pub pause_after: bool,
    pub completed: usize,
    pub aborting: bool,
    blocked_run: Option<RunSpec>,
    pub last_result: Option<String>,
}
impl RunQueue {
    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Paused(_))
    }
    pub fn status(&self) -> &'static str {
        match self.phase {
            Phase::Idle => "Ready",
            Phase::Checking => "Checking claim",
            Phase::Preparing => "Preparing build",
            Phase::Running => "Benchmarking",
            Phase::Saving => "Saving result",
            Phase::Paused(_) => "Paused",
        }
    }
}
pub(super) fn submitted(drafts: &[Draft], spec: &RunSpec) -> bool {
    drafts.iter().any(|d| {
        !d.crashed
            && d.run_code.eq_ignore_ascii_case(&spec.run_code)
            && d.console == spec.console
            && d.status == DraftStatus::Sent
    })
}
pub(super) fn same_run(a: &RunSpec, b: &RunSpec) -> bool {
    a.claim_id == b.claim_id
        && a.build_id == b.build_id
        && a.console == b.console
        && a.run_code == b.run_code
}
pub(super) fn same_revision(a: &RunSpec, b: &RunSpec) -> bool {
    same_run(a, b)
        && a.repo_url == b.repo_url
        && a.snapshot_commit == b.snapshot_commit
        && a.snapshot_tag == b.snapshot_tag
}
pub(super) use workbench_core::claims::valid_code;
impl AppState {
    pub(super) fn linked(&self) -> bool {
        self.settings.connect_activity
            && self.settings.transparency_accepted
            && self
                .settings
                .token
                .as_ref()
                .is_some_and(|v| !v.trim().is_empty())
    }
    pub(super) fn runner_busy(&self) -> bool {
        self.runner.busy()
            || self.active_run.is_some()
            || self.active_ops.contains("fetch-build")
            || self.active_ops.contains("fairbench-auto-send")
    }
    pub(super) fn common_issue(&self) -> Option<&'static str> {
        if self.settings.game_exe.trim().is_empty() {
            Some("Choose your GTA VI game executable.")
        } else if !Path::new(self.settings.game_exe.trim()).is_file() {
            Some("Game file not found. Choose the game executable again.")
        } else if self.game_truekeys_warning.is_some() {
            Some("Game folder has a replaced amd_fidelityfx_loader_xbox.dll (possible TrueKeys). Choose a clean game folder.")
        } else {
            None
        }
    }
    pub(super) fn pending_run(&self, spec: &RunSpec) -> Option<&Draft> {
        self.drafts.iter().find(|d| {
            !d.crashed
                && d.console == spec.console
                && d.run_code.eq_ignore_ascii_case(&spec.run_code)
                && d.status == DraftStatus::Pending
        })
    }
    pub(super) fn available_run(&self, spec: &RunSpec) -> bool {
        !spec.repo_url.trim().is_empty()
            && spec.expires_at > self.now_unix
            && valid_code(&spec.run_code)
            && self.pending_run(spec).is_none()
            && !submitted(&self.drafts, spec)
            && !self.settings.run_queue.iter().any(|s| same_run(s, spec))
    }
    pub(super) fn start_issue(&self) -> Option<&'static str> {
        if self.settings.run_queue.is_empty() {
            return Some("Add a console assignment to start.");
        }
        self.launch_issue()
    }
    pub(super) fn launch_issue(&self) -> Option<&'static str> {
        if self.active_ops.contains("pair") || self.active_ops.contains("unlink") {
            Some("Wait for pairing to finish.")
        } else if !self.linked() {
            Some("Link your Discord account and turn on Connect.")
        } else if self.active_ops.contains("assignments") {
            Some("Refreshing assignments…")
        } else if self.runner_busy() {
            Some("A run or build is already in progress.")
        } else {
            self.common_issue()
        }
    }
    pub(super) fn manual_issue(&self) -> Option<&'static str> {
        if let Some(issue) = self.common_issue() {
            return Some(issue);
        }
        self.camera_issue()
    }
    pub(super) fn camera_issue(&self) -> Option<&'static str> {
        if self.settings.game_exe.trim().is_empty() {
            return Some("Step 1: Choose your GTA VI game executable.");
        }
        if !Path::new(self.settings.game_exe.trim()).is_file() {
            return Some("Step 1: Game file not found. Browse to game_scarlett_master.exe.");
        }
        if self.game_truekeys_warning.is_some() {
            return Some("Step 1: Game folder has a replaced amd_fidelityfx_loader_xbox.dll (possible TrueKeys). Choose a clean game folder.");
        }
        if !Path::new(self.fairbench_exe.trim()).is_file() {
            return Some("Step 2: Pick a site build, paste a Git URL, or browse to a port .exe.");
        }
        if Path::new(self.fairbench_exe.trim()) == Path::new(self.settings.game_exe.trim()) {
            return Some("Step 2: Build executable must be separate from game_scarlett_master.exe.");
        }
        if let Some(warn) = &self.build_preflight_warning {
            if warn.contains("GUI launcher") {
                return Some("Step 2: That .exe is a GUI launcher. Pick the engine .exe instead (e.g. vodka.exe, tequila.exe, larp.exe, vesper.exe).");
            }
            if warn.contains("XEL/XCL") {
                return Some("Step 2: XEL/XCL is not supported by VIrage v0.7.3 yet.");
            }
        }
        if !workbench_core::flight::virage_tools_ready(&self.builds_base_dir)
            && !self.settings.tool_downloads_enabled()
        {
            return Some("Step 4: Enable verified tool downloads (accepting the privacy notice) so Workbench can fetch VIrage v0.7.3.");
        }
        if !self.run_code.trim().is_empty() {
            if !valid_code(&self.run_code) {
                return Some("Step 3: Enter the claim code from Discord or clear it for a local run.");
            }
            if self
                .build_expires_at
                .is_some_and(|t| t <= chrono::Utc::now().timestamp())
            {
                return Some("Step 3: Claim expired. Refresh your assignments.");
            }
        }
        None
    }
    pub(super) fn can_skip(&self) -> bool {
        matches!(self.runner.phase, Phase::Paused(_))
            && self.settings.run_queue.len() > 1
            && self.runner.blocked_run.as_ref() == self.settings.run_queue.first()
            && self.start_issue().is_none()
    }
    pub(super) fn pause_run(&mut self, msg: impl Into<String>) -> Task<Message> {
        self.runner.blocked_run = if self.runner.busy() {
            self.settings.run_queue.first().cloned()
        } else {
            None
        };
        let reason = msg.into();
        self.runner.phase = Phase::Paused(reason.clone());
        self.runner.pause_after = false;
        self.log(ToastKind::Warning, reason);
        Task::none()
    }
    pub(super) fn reset_selection(&mut self) {
        self.run_code.clear();
        self.build_expires_at = None;
        self.fairbench_exe.clear();
        self.build_preflight_warning = None;
        self.build_detected_family = None;
        self.selected_site_build_label = None;
        self.build_status = "idle".into();
        self.build_last_line = None;
        self.input_path.clear();
        self.crashed = false;
    }
    pub(super) fn reset_account(&mut self) {
        self.settings.run_queue.clear();
        self.assignments.clear();
        self.assignments_discord.clear();
        self.runner = RunQueue::default();
        self.reset_selection();
    }
    fn start_next(&mut self) -> Task<Message> {
        if self.settings.run_queue.is_empty() {
            self.runner.phase = Phase::Idle;
            self.runner.pause_after = false;
            self.log(
                ToastKind::Success,
                format!(
                    "Queue complete. {} results saved in Drafts.",
                    self.runner.completed
                ),
            );
            return Task::none();
        }
        if self.runner.pause_after {
            return self.pause_run("Paused after the last run. Resume when ready.");
        }
        if !self.linked() {
            return self.pause_run("Reconnect to refresh your assignments.");
        }
        if let Some(problem) = self.common_issue() {
            return self.pause_run(problem);
        }
        self.runner.phase = Phase::Checking;
        self.assignments_task()
    }
    pub(super) fn prepare_front(&mut self) -> Task<Message> {
        if self.runner.phase != Phase::Checking {
            return Task::none();
        }
        let Some(front) = self.settings.run_queue.first() else {
            return self.pause_run("The queue is empty.");
        };
        if self.pending_run(front).is_some() {
            return self.pause_run("A draft already exists for this run. Review it in Drafts or remove it before retrying.");
        }
        if submitted(&self.drafts, front) {
            return self.pause_run(
                "This console result has already been submitted. Remove it from the queue.",
            );
        }
        let Some(spec) = self
            .assignments
            .iter()
            .find(|s| same_revision(front, s))
            .cloned()
        else {
            return self.pause_run("This claim expired, changed or was released. Remove it and select an active assignment.");
        };
        if spec.expires_at <= chrono::Utc::now().timestamp() || !valid_code(&spec.run_code) {
            return self.pause_run("Invalid or expired claim. Refresh your assignments.");
        }
        if !self.linked() {
            return self.pause_run("Connection disabled.");
        }
        let Some(target) = build_target_for_spec(&spec, &self.site_builds) else {
            return self
                .pause_run("No repository on this claim. Choose a build manually in Single run.");
        };
        self.settings.run_queue[0] = spec.clone();
        self.reset_selection();
        self.run_code = spec.run_code;
        self.fairbench_console = spec.console.clone();
        self.console_choice = spec.console;
        self.build_expires_at = Some(spec.expires_at);
        self.runner.phase = Phase::Preparing;
        let task =
            self.start_build_fetch(target, format!("Preparing {}/{}", spec.owner, spec.repo));
        if self.active_ops.contains("fetch-build") {
            task
        } else {
            self.launch_front()
        }
    }
    pub(super) fn launch_front(&mut self) -> Task<Message> {
        if !self.linked() {
            return self.pause_run("Connection disabled.");
        }
        if let Some(issue) = self.manual_issue() {
            return self.pause_run(issue);
        }
        self.runner.phase = Phase::Running;
        self.start_camera()
    }
    pub(super) fn handle_queue(&mut self, action: QueueAction) -> Task<Message> {
        use QueueAction::*;
        if let Delivery(outcome) = action {
            self.active_ops.remove("fairbench-auto-send");
            let queued = self.runner.phase == Phase::Saving;
            let (draft, error) = match outcome {
                Ok(v) => v,
                Err(msg) if queued => {
                    return self.pause_run(format!("Could not save draft. {msg}"))
                }
                Err(msg) => {
                    self.log(ToastKind::Error, msg);
                    return Task::none();
                }
            };
            let sent = draft.status == DraftStatus::Sent;
            let needs_review = error.is_some()
                || !matches!(
                    draft.status,
                    DraftStatus::Pending | DraftStatus::Sent
                );
            let status = if let Some(e) = error {
                format!("saved locally. Upload failed. {e}")
            } else if sent {
                "sent".into()
            } else if draft.status == DraftStatus::Pending {
                "saved in Drafts".into()
            } else {
                format!("needs review ({})", draft.status)
            };
            let note = format!("{} · Series {} · {status}", draft.run_code, draft.console);
            self.log(
                if needs_review {
                    ToastKind::Warning
                } else {
                    ToastKind::Success
                },
                note.clone(),
            );
            if sent {
                self.assignments
                    .retain(|s| s.run_code != draft.run_code || s.console != draft.console);
            }
            self.runner.last_result = Some(note.clone());
            self.selected_draft = Some(draft.id.clone());
            self.selected_file = None;
            let refresh = self.refresh_drafts_task();
            if !queued {
                return refresh;
            }
            if !self
                .settings
                .run_queue
                .first()
                .is_some_and(|s| s.run_code == draft.run_code && s.console == draft.console)
            {
                return Task::batch([
                    refresh,
                    self.pause_run("Saved draft does not match the front of the queue."),
                ]);
            }
            self.settings.run_queue.remove(0);
            self.runner.completed += 1;
            self.runner.phase = Phase::Idle;
            if let Err(e) = self.settings.save_to(&self.settings_path) {
                return Task::batch([
                    refresh,
                    self.pause_run(format!("Draft saved. Could not persist queue order. {e}")),
                ]);
            }
            self.reset_selection();
            let next = if needs_review {
                self.pause_run(note)
            } else {
                self.start_next()
            };
            return Task::batch([refresh, next]);
        }
        if matches!(action, Pause) && self.runner.busy() {
            self.runner.pause_after = !self.runner.pause_after;
            return Task::none();
        }
        if matches!(action, StartAll | AddAll) {
            let start = matches!(action, StartAll);
            if start
                && (!self.settings.run_queue.is_empty()
                    || self.launch_issue().is_some()
                    || self.draft_busy())
            {
                return Task::none();
            }
            for index in 0..self.assignments.len() {
                let spec = &self.assignments[index];
                if self.available_run(spec) {
                    self.settings.run_queue.push(spec.clone());
                }
            }
            self.save_settings();
            return if start {
                self.handle_queue(Start)
            } else {
                Task::none()
            };
        }
        let can_skip = matches!(action, Skip) && self.can_skip();
        let locked = usize::from(self.runner.busy());
        let can_add = matches!(&action,Toggle(spec) if self.available_run(spec));
        let jobs = &mut self.settings.run_queue;
        match action {
            Start => {
                if let Some(issue) = self.start_issue() {
                    self.log(ToastKind::Warning, issue);
                    return Task::none();
                }
                if self.runner.phase == Phase::Idle {
                    self.runner.completed = 0
                }
                self.runner.pause_after = false;
                return self.start_next();
            }
            Toggle(spec) => {
                if let Some(i) = jobs.iter().position(|s| same_run(s, &spec)) {
                    if i >= locked {
                        jobs.remove(i);
                    }
                } else if can_add {
                    jobs.push(spec)
                }
            }
            Remove(i) if i >= locked && i < jobs.len() => {
                jobs.remove(i);
            }
            Move(a, b) if a >= locked && b >= locked && a < jobs.len() && b < jobs.len() => {
                jobs.swap(a, b)
            }
            Clear => jobs.truncate(locked),
            Skip if can_skip => {
                self.settings.run_queue.remove(0);
                self.reset_selection();
                self.save_settings();
                return self.start_next();
            }
            ClearSelection if !self.runner_busy() => {
                self.reset_selection();
                return Task::none();
            }
            Game(path) if !self.runner_busy() => {
                self.settings.game_exe = path.trim_matches('"').to_string();
                self.refresh_game_preflight();
            }
            BrowseGame if !self.runner_busy() => {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Choose game executable")
                    .add_filter("Game executable", &["exe"])
                    .pick_file()
                {
                    self.settings.game_exe = p.display().to_string();
                    self.refresh_game_preflight();
                }
            }
            _ => return Task::none(),
        }
        if self.settings.run_queue.is_empty() {
            self.runner.phase = Phase::Idle;
        }
        self.save_settings();
        Task::none()
    }
}
