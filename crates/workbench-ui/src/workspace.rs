// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use iced::widget::{button as btn, column, Column, Row};
use iced::{Alignment, Border};
use run_queue::same_run;
use QueueAction as Q;

use appearance::{
    self, primary, secondary, Accent, AMBER, DANGER, DISPLAY, EDGE, LABEL, MUTED, RAISED, SUCCESS,
    SURFACE, TEXT, UI,
};
pub(super) const RUN_PLAN: &str =
    "Freecam (VIrage v0.7.3) \u{00b7} Pass 1 Warmup (6 zones) \u{2192} Pass 2 Measured (6 zones) \u{00b7} FPS unlocked (240 cap \u{00b7} VSync off \u{00b7} native frames)";

fn eyebrow<'a>(label: &'static str, c: Color) -> iced::widget::Text<'a> {
    text(label).font(LABEL).size(11).color(c)
}
fn cta<'a>(label: impl Into<String>, action: Option<Message>) -> iced::widget::Button<'a, Message> {
    button(strong(label, 16))
        .padding([10, 17])
        .on_press_maybe(action)
        .style(primary)
}
fn strong<'a>(v: impl Into<String>, size: u16) -> iced::widget::Text<'a> {
    text(v.into()).size(f32::from(size)).font(Font {
        weight: iced::font::Weight::Semibold,
        ..DISPLAY
    })
}
fn note<'a>(v: impl Into<String>) -> iced::widget::Text<'a> {
    text(v.into()).size(14).color(MUTED)
}
fn panel<'a>(c: impl Into<Element<'a, Message>>) -> iced::widget::Container<'a, Message> {
    container(c)
        .padding(16)
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(SURFACE.scale_alpha(0.97).into()),
            border: Border::default().rounded(16).color(EDGE).width(1),
            ..Default::default()
        })
}
fn tool<'a>(
    label: impl Into<String>,
    action: Option<Message>,
) -> iced::widget::Button<'a, Message> {
    button(strong(label, 14))
        .padding([7, 12])
        .on_press_maybe(action)
        .style(secondary)
}
fn chip<'a>(label: impl Into<String>, color: Color) -> Element<'a, Message> {
    container(strong(label, 12).color(color))
        .padding([4, 8])
        .style(move |_| container::Style {
            background: Some(color.scale_alpha(0.1).into()),
            border: Border::default().rounded(16),
            ..Default::default()
        })
        .into()
}
fn rev(spec: &RunSpec) -> String {
    let pin = spec.snapshot_commit.chars().take(9).collect::<String>();
    let tag = spec.snapshot_tag.trim();
    match (tag.is_empty(), pin.is_empty()) {
        (true, true) => "Default branch".into(),
        (true, false) => pin,
        (false, true) => tag.into(),
        _ => format!("{tag}  /  {pin}"),
    }
}
fn title(spec: &RunSpec) -> String {
    let name = if spec.owner.is_empty() {
        spec.repo.clone()
    } else {
        format!("{}/{}", spec.owner, spec.repo)
    };
    if name.is_empty() {
        format!("Build #{}", spec.build_id)
    } else {
        truncate_status_line(&name, 38)
    }
}
fn q(action: Q) -> Message {
    Message::Queue(action)
}
fn line<'a>() -> Row<'a, Message> {
    Row::new().spacing(8).align_y(Alignment::Center)
}
fn stack<'a>() -> Column<'a, Message> {
    Column::new().spacing(12).width(Length::Fill)
}
fn spacer() -> iced::widget::Space {
    space().width(Length::Fill)
}

impl AppState {
    fn navigation(&self, accent: Accent) -> Element<'_, Message> {
        let mut nav = line()
            .spacing(5)
            .push(row![
                strong("acti", 23),
                strong("VI", 23).color(accent.1),
                strong("ty", 23)
            ])
            .push(space().width(6))
            .push(text("Workbench").font(UI).size(18).color(MUTED))
            .push(space().width(11));
        let pending = self
            .drafts
            .iter()
            .filter(|d| d.status == DraftStatus::Pending)
            .count();
        for (tab, label) in [
            (Tab::AssignmentsRun, "Run queue"),
            (Tab::Single, "Single run"),
            (Tab::Drafts, "Drafts"),
            (Tab::Dirty, "Failed runs"),
            (Tab::Gates, "Results"),
            (Tab::Settings, "Settings"),
        ] {
            let label = if tab == Tab::Drafts && pending > 0 {
                format!("Drafts ({pending})")
            } else {
                label.into()
            };
            let selected =
                self.active_tab == tab || (tab == Tab::Single && self.active_tab == Tab::Import);
            nav = nav.push(
                button(strong(label, 15))
                    .padding([9, 10])
                    .on_press(Message::TabSelected(tab))
                    .style(move |theme: &Theme, status| {
                        let c = theme.palette().primary;
                        btn::Style {
                            background: Some(
                                if selected {
                                    c.scale_alpha(0.14)
                                } else if status == btn::Status::Hovered {
                                    RAISED
                                } else {
                                    Color::TRANSPARENT
                                }
                                .into(),
                            ),
                            text_color: if selected {
                                c
                            } else if status == btn::Status::Hovered {
                                TEXT
                            } else {
                                MUTED
                            },
                            border: Border::default().rounded(22),
                            ..Default::default()
                        }
                    }),
            );
        }
        let dot = container(space().width(13).height(13)).style(move |_| container::Style {
            background: Some(accent.1.into()),
            border: Border::default().rounded(10),
            ..Default::default()
        });
        nav.push(spacer())
            .push(
                button(line().push(dot).push(strong("Color", 14)))
                    .padding([7, 11])
                    .style(secondary)
                    .on_press(Message::TogglePalette),
            )
            .push(space().width(4))
            .push(chip(
                if self.linked() {
                    "Linked"
                } else if self.settings.token.is_some() {
                    "Offline"
                } else {
                    "Not linked"
                },
                if self.linked() { SUCCESS } else { MUTED },
            ))
            .into()
    }

    pub(super) fn view(&self) -> Element<'_, Message> {
        if self.transparency_modal.open {
            return self.transparency_view();
        }
        let accent = Accent::for_settings(&self.settings);
        let mut page = column![self.navigation(accent), hrule()]
            .spacing(12)
            .padding([14, 22])
            .width(Length::Fill)
            .height(Length::Fill);
        if self.palette_open {
            page = page.push(
                line()
                    .push(spacer())
                    .push(appearance::picker(accent))
                    .push(tool("Done", Some(Message::TogglePalette))),
            );
        }
        if let Some(info) = &self.update_info {
            let mut banner = line().push(note(update_banner_text(&info.tag_name)));
            if self.active_ops.contains("install-update") {
                banner = banner.push(tool("Updating…", None));
            } else if info.can_update_in_place() {
                banner = banner.push(cta(
                    "Update in place",
                    (!self.runner_busy()).then_some(Message::InstallUpdate),
                ));
            }
            banner = banner.push(tool("View release", Some(Message::OpenReleasePage)));
            page = page.push(banner);
        }
        let body = match self.active_tab {
            Tab::AssignmentsRun => self.dashboard(accent.1),
            Tab::Single | Tab::Import => self.single_view(),
            Tab::Drafts => self.drafts_view(),
            Tab::Dirty => self.dirty_view(),
            Tab::Gates => self.gates_view(),
            Tab::Settings => self.settings_view(),
        };
        if self.active_tab == Tab::AssignmentsRun {
            page = page.push(container(body).width(Length::Fill).height(Length::Fill));
        } else {
            page = page.push(panel(body).height(Length::Fill).padding(12));
        }
        let mut footer = line();
        if let Some((kind, msg)) = &self.toast {
            let c = match kind {
                ToastKind::Error => DANGER,
                ToastKind::Warning => AMBER,
                ToastKind::Success => SUCCESS,
                _ => MUTED,
            };
            footer = footer.push(
                text(truncate_status_line(&msg.replace(['\r', '\n'], " "), 102))
                    .color(c)
                    .size(14)
                    .width(Length::Fill),
            );
        } else {
            footer = footer.push(note(format!("Workbench v{APP_VERSION}")).width(Length::Fill))
        }
        page = page.push(hrule()).push(
            footer
                .push(tool(
                    if self.activity_log_open {
                        "Hide log"
                    } else {
                        "Activity log"
                    },
                    Some(Message::ToggleActivityLog),
                ))
                .push(tool("Log folder", Some(Message::OpenLogFolder))),
        );
        if self.activity_log_open {
            let mut lines = column![].spacing(3).width(Length::Fill);
            for msg in self.log_lines.iter().rev() {
                lines = lines.push(text(msg).size(12).font(Font::MONOSPACE))
            }
            page = page.push(scrollable(lines).height(118));
        }
        iced::widget::stack![
            iced::widget::canvas(&self.waves)
                .width(Length::Fill)
                .height(Length::Fill),
            page
        ]
        .into()
    }

    fn onboarding(&self, accent: Color) -> Element<'_, Message> {
        let offline = self.settings.token.is_some();
        let mut body = stack()
            .spacing(15)
            .push(eyebrow("DISCORD", accent))
            .push(strong(
                if offline {
                    "Reconnect your account"
                } else {
                    "Link your tester account"
                },
                30,
            ));
        if offline {
            body=body.push(note("Your account is saved on this PC. Connect to refresh assignments and resume your queue."))
                .push(line().push(cta("Reconnect",Some(Message::ToggleSetting(SettingToggle::Connect,true))))
                    .push(tool("Account settings",Some(Message::TabSelected(Tab::Settings)))));
        } else {
            let pairing = self.active_ops.contains("pair");
            let mut address = text_input("Testing server URL", &self.settings.api_base_url)
                .size(16)
                .padding(11);
            let mut code = text_input("Enter your Discord code", &self.pair_code)
                .size(16)
                .padding(11)
                .secure(true);
            if !pairing {
                address = address.on_input(Message::ApiBaseUrlChanged);
                code = code
                    .on_input(Message::PairCodeChanged)
                    .on_submit(Message::ConnectAndLink);
            }
            body = body
                .push(
                    line()
                        .push(text("Run"))
                        .push(chip("/workbench link", accent))
                        .push(text("in Discord to get a pairing code.")),
                )
                .push(
                    column![
                        strong("Server address", 15),
                        address,
                        note(
                            "Use the address from staff. The default connects to a bot on this PC."
                        )
                    ]
                    .spacing(7),
                )
                .push(
                    column![
                        strong("Pairing code", 15),
                        line().push(code.width(Length::Fill)).push(cta(
                            if pairing {
                                "Linking..."
                            } else {
                                "Connect and link"
                            },
                            self.can_quick_link().then_some(Message::ConnectAndLink)
                        ))
                    ]
                    .spacing(7),
                )
                .push(note(if self.active_ops.contains("hw-probe") {
                    "Reading hardware details..."
                } else if self.settings.transparency_accepted {
                    "Linking sends your hardware profile and loads your assignments."
                } else {
                    "Review what gets shared before connecting. Uploads are optional."
                }));
        }
        body = body.push(hrule()).push(
            line()
                .push(note("Testing a build on this PC?"))
                .push(spacer())
                .push(tool(
                    "Start a local Freecam run",
                    (!self.runner_busy()).then_some(Message::LocalRun),
                )),
        );
        scrollable(panel(body).padding(24))
            .height(Length::Fill)
            .into()
    }

    fn setup(&self, accent: Color) -> Element<'_, Message> {
        let busy = self.runner_busy();
        let game = Path::new(self.settings.game_exe.trim());
        let exists = game.is_file();
        let game_ok = exists && self.game_truekeys_warning.is_none();
        let tools_on_disk = workbench_core::flight::virage_tools_ready(&self.builds_base_dir);
        let tools_ready = tools_on_disk || self.settings.tool_downloads_enabled();
        let mut game_input = text_input("Select game_scarlett_master.exe", &self.settings.game_exe)
            .padding(9)
            .size(14);
        if !busy {
            game_input = game_input.on_input(|v| q(Q::Game(v)))
        }
        let mut setup = stack()
            .push(
                line()
                    .push(strong("Readiness checklist", 21))
                    .push(spacer())
                    .push(chip(
                        if game_ok && tools_ready {
                            "Ready"
                        } else {
                            "Setup needed"
                        },
                        if game_ok && tools_ready {
                            SUCCESS
                        } else {
                            AMBER
                        },
                    )),
            )
            .push(hrule())
            .push(
                line()
                    .push(strong("1. GTA VI game executable", 15))
                    .push(spacer())
                    .push(chip(
                        if game_ok {
                            "Clean"
                        } else if exists {
                            "TrueKeys?"
                        } else {
                            "Missing"
                        },
                        if game_ok {
                            SUCCESS
                        } else if exists {
                            DANGER
                        } else {
                            AMBER
                        },
                    )),
            )
            .push(
                line()
                    .push(game_input.width(Length::Fill))
                    .push(tool("Browse", (!busy).then_some(q(Q::BrowseGame)))),
            );
        if let Some(warn) = &self.game_truekeys_warning {
            setup = setup.push(note(truncate_status_line(warn, 110)).color(DANGER));
        } else if exists {
            setup = setup.push(note(truncate_status_line(
                &game.file_name().unwrap_or_default().to_string_lossy(),
                40,
            )));
        } else if !self.settings.game_exe.is_empty() {
            setup = setup.push(note("File missing. Choose a different executable.").color(AMBER));
        }
        setup = setup
            .push(hrule())
            .push(
                line()
                    .push(strong("2. VIrage v0.7.3 tools", 15))
                    .push(spacer())
                    .push(chip(
                        if tools_on_disk {
                            "Ready"
                        } else if self.settings.tool_downloads_enabled() {
                            "Auto-download"
                        } else {
                            "Enable downloads"
                        },
                        if tools_on_disk {
                            SUCCESS
                        } else if self.settings.tool_downloads_enabled() {
                            accent
                        } else {
                            AMBER
                        },
                    )),
            )
            .push(self.downloads_control())
            .push(note(
                "2-pass Freecam flies 6 zones twice: Pass 1 warms shaders, Pass 2 measures FPS & exports a scrubbed Series S/X bundle.",
            ))
            .push(hrule())
            .push(
                checkbox(self.settings.idle_preflight)
                    .label("3. Wait for idle CPU & GPU (\u{2264}15% / \u{2264}20%)")
                    .on_toggle(|v| Message::ToggleSetting(SettingToggle::IdlePreflight, v)),
            )
            .push(
                checkbox(self.settings.auto_send_runs)
                    .label("4. Send results automatically")
                    .on_toggle(|v| Message::ToggleSetting(SettingToggle::AutoSend, v)),
            )
            .push(note(if self.settings.auto_send_runs {
                "Each Series S/X Freecam bundle is scrubbed and saved before upload."
            } else {
                "Review saved Series S/X drafts before sending."
            }));
        let mut side = stack();
        if let Some(job) = self.settings.run_queue.first() {
            let mut status = stack()
                .push(
                    line()
                        .push(eyebrow(
                            if self.runner.busy() {
                                "IN PROGRESS"
                            } else {
                                "UP NEXT"
                            },
                            accent,
                        ))
                        .push(spacer())
                        .push(chip(format!("Series {}", job.console), accent)),
                )
                .push(strong(title(job), 19))
                .push(note(rev(job)))
                .push(text(&job.run_code).font(Font::MONOSPACE).size(14))
                .push(note(format!(
                    "Time left    {}",
                    fmt_countdown(job.expires_at - self.now_unix)
                )));
            if self.runner.busy() {
                if self.camera.active {
                    status = status.push(fps_bars::progress_bar(
                        self.camera.overall_fraction(),
                        self.camera.progress_title(),
                        self.camera.progress(),
                        accent,
                    ));
                    if let Some(fps) = self.camera.live_fps {
                        status = status.push(fps_bars::fps_bar_row(
                            "Live FPS".into(),
                            Some(("Live".into(), accent)),
                            fps,
                            fps.max(60.0) * 1.1,
                            "Read-only victory.log".into(),
                            accent,
                        ));
                    } else {
                        status = status.push(note("Measuring via VIrage DXGI\u{2026}"));
                    }
                } else {
                    let details = if self.active_ops.contains("fetch-build") {
                        self.build_last_line
                            .as_deref()
                            .unwrap_or(&self.build_status)
                    } else {
                        self.runner.status()
                    };
                    status = status.push(note(truncate_status_line(details, 100)).color(accent));
                    if let Some(sample) = &self.fairbench_live_telemetry {
                        status = status.push(note(live_telemetry_line(sample)))
                    }
                }
            }
            if self.runner.busy() {
                side = side.push(panel(status)).push(panel(setup))
            } else {
                side = side.push(panel(setup)).push(panel(status))
            }
        } else {
            side = side.push(panel(setup));
            if self.runner.last_result.is_none() {
                side=side.push(panel(stack().push(eyebrow("HOW IT WORKS",accent))
                    .push(strong("One 2-pass Freecam run per console",19))
                    .push(note("Claim a build in Discord. Choose Series S, Series X, or both here. Workbench prepares the build, runs Pass 1 Warmup + Pass 2 Measured (6 zones each), and saves scrubbed Series S/X bundles with FPS bars."))));
            }
        }
        if let Some(msg) = &self.runner.last_result {
            side = side.push(panel(
                stack()
                    .push(eyebrow("LAST RESULT", accent))
                    .push(note(truncate_status_line(msg, 125)))
                    .push(
                        line()
                            .push(tool("Drafts", Some(Message::TabSelected(Tab::Drafts))))
                            .push(tool("Results", Some(Message::TabSelected(Tab::Gates)))),
                    ),
            ));
        }
        scrollable(side.padding([0, 5])).height(Length::Fill).into()
    }

    fn dashboard(&self, accent: Color) -> Element<'_, Message> {
        let left = if self.linked() {
            self.work_list(accent)
        } else {
            self.onboarding(accent)
        };
        row![
            container(left)
                .width(Length::FillPortion(64))
                .height(Length::Fill),
            container(self.setup(accent))
                .width(Length::FillPortion(36))
                .height(Length::Fill)
        ]
        .spacing(14)
        .height(Length::Fill)
        .into()
    }

    fn work_list(&self, accent: Color) -> Element<'_, Message> {
        let jobs = &self.settings.run_queue;
        let n = jobs.len();
        let busy = self.runner.busy();
        let paused = matches!(self.runner.phase, Phase::Paused(_));
        let refreshing = self.active_ops.contains("assignments");
        let mut header = line().push(strong("Run queue", 29));
        if n > 0 {
            header = header.push(chip(format!("{n} queued"), accent))
        }
        header = header.push(spacer());
        let remaining: Vec<_> = self
            .assignments
            .iter()
            .filter(|s| !jobs.iter().any(|j| same_run(j, s)))
            .collect();
        let count = remaining.iter().filter(|s| self.available_run(s)).count();
        let pending = self
            .drafts
            .iter()
            .filter(|d| d.status == DraftStatus::Pending)
            .count();
        let reason = self.launch_issue();
        if busy {
            header = header.push(tool(
                if self.runner.pause_after {
                    "Keep running"
                } else {
                    "Pause after run"
                },
                Some(q(Q::Pause)),
            ));
            if self.active_run.is_some() {
                header = header.push(
                    button("Stop run")
                        .style(btn::danger)
                        .on_press(Message::AbortFairBench),
                )
            }
        } else if n > 0 {
            if self.can_skip() {
                header = header.push(tool("Skip & resume", Some(q(Q::Skip))))
            }
            header = header.push(tool("Clear", Some(q(Q::Clear)))).push(cta(
                if paused {
                    "Resume queue"
                } else {
                    "Start queue"
                },
                reason.is_none().then_some(q(Q::Start)),
            ));
        } else if count > 0 {
            header = header.push(cta(
                format!("Start all ({count})"),
                (reason.is_none() && !self.draft_busy()).then_some(q(Q::StartAll)),
            ));
        } else if pending > 0 {
            header = header.push(cta(
                format!("Review drafts ({pending})"),
                Some(Message::TabSelected(Tab::Drafts)),
            ));
        }
        let mut list = stack();
        if n > 0 || count > 0 {
            if self.camera.active {
                list = list.push(fps_bars::progress_bar(
                    self.camera.overall_fraction(),
                    self.camera.progress_title(),
                    self.camera.progress(),
                    accent,
                ));
            } else {
                list = list.push(note(RUN_PLAN));
            }
        }
        if let Phase::Paused(msg) = &self.runner.phase {
            list = list.push(note(truncate_status_line(msg, 210)).color(AMBER))
        } else if !busy && (n > 0 || count > 0) {
            if let Some(reason) = reason {
                list = list.push(note(reason).color(AMBER))
            }
        }
        if n > 0 {
            let mut order = stack();
            for (i, job) in jobs.iter().enumerate() {
                let active = i == 0 && busy;
                let mut item = line()
                    .push(strong(format!("{:02}", i + 1), 16).color(if i == 0 {
                        accent
                    } else {
                        MUTED
                    }))
                    .push(
                        column![
                            strong(title(job), 17),
                            note(truncate_status_line(&rev(job), 36))
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                    )
                    .push(chip(
                        format!("Series {}", job.console),
                        if i == 0 { accent } else { MUTED },
                    ));
                if active {
                    item = item.push(chip(
                        if self.camera.active {
                            "Freecam"
                        } else {
                            self.runner.status()
                        },
                        accent,
                    ))
                } else {
                    item = item
                        .push(tool(
                            "Up",
                            (i > usize::from(busy)).then(|| q(Q::Move(i, i - 1))),
                        ))
                        .push(tool("Down", (i + 1 < n).then_some(q(Q::Move(i, i + 1)))))
                        .push(tool("Remove", Some(q(Q::Remove(i)))));
                }
                order = order.push(item);
                if i + 1 < n {
                    order = order.push(hrule())
                }
            }
            list = list.push(panel(order));
        }
        let mut title_row = line().push(strong("Assignments", 21)).push(spacer());
        if count > 0 {
            title_row = title_row.push(tool("Add all", Some(q(Q::AddAll))));
        }
        title_row = title_row.push(tool(
            if refreshing {
                "Refreshing..."
            } else {
                "Refresh"
            },
            (!refreshing && !self.runner_busy()).then_some(Message::RefreshAssignments),
        ));
        let mut available = stack().push(title_row);
        if remaining.is_empty() {
            available = available.push(note(if refreshing {
                "Loading active claims..."
            } else if n > 0 {
                "All available assignments are in the queue."
            } else if self.runner.completed > 0 {
                "Queue complete. Refresh after claiming another build in Discord."
            } else {
                "Claim a build in Discord, then refresh here to load it."
            }));
        } else {
            if n == 0 && count > 0 {
                available=available.push(note(if !remaining.iter().any(|s|s.repo_url.trim().is_empty()){"Start all in the order shown, or add individual runs to arrange your queue."}else{"Use Single run for local or manual builds."}));
            }
            for spec in remaining {
                let saved = self.pending_run(spec);
                let active = self.available_run(spec);
                let mut entry = line()
                    .push(
                        column![
                            strong(title(spec), 17),
                            note(format!(
                                "{}    /    {}",
                                truncate_status_line(&rev(spec), 27),
                                fmt_countdown(spec.expires_at - self.now_unix)
                            ))
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                    )
                    .push(chip(format!("Series {}", spec.console), MUTED));
                if let Some(d) = saved {
                    entry = entry.push(tool(
                        "Review draft",
                        Some(Message::ReviewDraft(d.id.clone())),
                    ));
                } else if !active
                    && (spec.expires_at <= self.now_unix || !run_queue::valid_code(&spec.run_code))
                {
                    entry = entry.push(chip(
                        if spec.expires_at <= self.now_unix {
                            "Expired"
                        } else {
                            "Check claim"
                        },
                        AMBER,
                    ));
                } else {
                    entry = entry.push(tool(
                        "Single",
                        (!self.runner_busy()).then(|| Message::UseAssignment(spec.clone())),
                    ));
                    if !spec.repo_url.trim().is_empty() {
                        entry = entry.push(cta("+ Add", Some(q(Q::Toggle(spec.clone())))));
                    } else {
                        entry = entry.push(chip("Manual", MUTED))
                    }
                }
                available = available.push(hrule()).push(entry);
            }
        }
        list = list.push(panel(available));
        if n == 0 && pending > 0 && count > 0 {
            list = list.push(
                line()
                    .push(note(format!("{pending} drafts ready for review")))
                    .push(spacer())
                    .push(tool("View drafts", Some(Message::TabSelected(Tab::Drafts)))),
            );
        }
        stack()
            .push(header)
            .push(scrollable(list.padding([0, 6])).height(Length::Fill))
            .height(Length::Fill)
            .into()
    }
}
