// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use iced::widget::{button as btn, column, Column, Row};
use iced::{Alignment, Border};
use run_queue::same_run;
use QueueAction as Q;

const SURFACE: Color = Color::from_rgb8(26, 32, 43);
const MUTED: Color = Color::from_rgb8(167, 181, 201);
const MINT: Color = Color::from_rgb8(87, 222, 184);
const AMBER: Color = Color::from_rgb8(255, 198, 109);
const EDGE: Color = Color::from_rgb8(52, 64, 81);
pub(super) fn theme(_: &AppState) -> Theme {
    Theme::custom(
        "Workbench",
        iced::theme::Palette {
            background: Color::from_rgb8(16, 21, 30),
            text: Color::from_rgb8(237, 242, 250),
            primary: MINT,
            success: MINT,
            danger: Color::from_rgb8(255, 119, 128),
            warning: AMBER,
        },
    )
}
fn strong<'a>(v: impl Into<String>, size: u16) -> iced::widget::Text<'a> {
    text(v.into()).size(f32::from(size)).font(Font {
        weight: iced::font::Weight::Semibold,
        ..Font::DEFAULT
    })
}
fn note<'a>(v: impl Into<String>) -> iced::widget::Text<'a> {
    text(v.into()).size(13).color(MUTED)
}
fn panel<'a>(c: impl Into<Element<'a, Message>>) -> iced::widget::Container<'a, Message> {
    container(c)
        .padding(16)
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(SURFACE.into()),
            border: Border::default().rounded(12).color(EDGE).width(1),
            ..Default::default()
        })
}
fn secondary(_: &Theme, status: btn::Status) -> btn::Style {
    let (bg, fg) = match status {
        btn::Status::Disabled => (
            Color::from_rgb8(31, 38, 49),
            Color::from_rgb8(116, 130, 149),
        ),
        btn::Status::Hovered => (Color::from_rgb8(55, 72, 94), Color::WHITE),
        btn::Status::Pressed => (Color::from_rgb8(42, 58, 75), MINT),
        _ => (
            Color::from_rgb8(38, 48, 64),
            Color::from_rgb8(224, 231, 243),
        ),
    };
    btn::Style {
        background: Some(bg.into()),
        text_color: fg,
        border: Border::default().rounded(6).width(1).color(EDGE),
        ..Default::default()
    }
}
fn tool<'a>(
    label: impl Into<String>,
    action: Option<Message>,
) -> iced::widget::Button<'a, Message> {
    button(strong(label, 13))
        .padding([7, 12])
        .on_press_maybe(action)
        .style(secondary)
}
fn chip<'a>(label: impl Into<String>, color: Color) -> Element<'a, Message> {
    container(strong(label, 12).color(color))
        .padding([4, 8])
        .style(move |_| container::Style {
            background: Some(color.scale_alpha(0.1).into()),
            border: Border::default().rounded(6),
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
    pub(super) fn view(&self) -> Element<'_, Message> {
        if self.transparency_modal.open {
            return self.transparency_view();
        }
        let pending = self
            .drafts
            .iter()
            .filter(|d| d.status == DraftStatus::Pending)
            .count();
        let mut nav = line()
            .push(strong("actiVIty", 22).color(MINT))
            .push(strong("Workbench", 22))
            .push(space().width(16));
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
            let el = button(strong(label, 14))
                .padding([9, 12])
                .on_press(Message::TabSelected(tab));
            nav = nav.push(if self.active_tab == tab {
                el.style(btn::primary)
            } else {
                el.style(btn::text)
            });
        }
        nav = nav.push(spacer()).push(chip(
            if self.linked() {
                "Linked"
            } else if self.settings.token.is_some() {
                "Offline"
            } else {
                "Not linked"
            },
            if self.linked() { MINT } else { MUTED },
        ));
        let mut page = column![nav, hrule()]
            .spacing(12)
            .padding([14, 22])
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(info) = &self.update_info {
            page = page.push(
                line()
                    .push(note(update_banner_text(&info.tag_name)))
                    .push(tool("View release", Some(Message::OpenReleasePage))),
            );
        }
        let body = match self.active_tab {
            Tab::AssignmentsRun => self.dashboard(),
            Tab::Single => self.single_view(),
            Tab::Drafts => self.drafts_view(),
            Tab::Dirty => self.dirty_view(),
            Tab::Gates => self.gates_view(),
            Tab::Settings => self.settings_view(),
        };
        page = page.push(container(body).width(Length::Fill).height(Length::Fill));
        let mut footer = line();
        if let Some((kind, msg)) = &self.toast {
            let color = match kind {
                ToastKind::Error => Color::from_rgb8(255, 140, 146),
                ToastKind::Warning => AMBER,
                ToastKind::Success => MINT,
                _ => MUTED,
            };
            footer = footer.push(
                text(truncate_status_line(&msg.replace(['\r', '\n'], " "), 108))
                    .color(color)
                    .size(13)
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
            page = page.push(scrollable(lines).height(145));
        }
        page.into()
    }
    fn dashboard(&self) -> Element<'_, Message> {
        let jobs = &self.settings.run_queue;
        let n = jobs.len();
        let busy = self.runner.busy();
        let paused = matches!(&self.runner.phase, Phase::Paused(_));
        let issue = self.start_issue();
        let mut head = line()
            .push(strong("Run queue", 28))
            .push(chip(
                if n == 1 {
                    "1 run".to_string()
                } else {
                    format!("{n} runs")
                },
                MUTED,
            ))
            .push(spacer());
        if busy {
            head = head.push(chip(self.runner.status(), MINT)).push(tool(
                if self.runner.pause_after {
                    "Keep running"
                } else {
                    "Pause after run"
                },
                Some(q(Q::Pause)),
            ));
            if self.active_run.is_some() {
                head = head.push(
                    button("Stop run")
                        .style(btn::danger)
                        .on_press(Message::AbortFairBench),
                );
            }
        } else {
            if self.can_skip() {
                head = head.push(tool("Skip & resume", Some(q(Q::Skip))))
            }
            head = head
                .push(tool("Clear queue", (n > 0).then_some(q(Q::Clear))))
                .push(
                    button(strong(
                        format!(
                            "{} ({n})",
                            if paused {
                                "Resume queue"
                            } else {
                                "Start queue"
                            }
                        ),
                        16,
                    ))
                    .padding([10, 20])
                    .on_press_maybe(issue.is_none().then_some(q(Q::Start))),
                );
        }
        let mut order = stack();
        if n == 0 {
            order = order.push(
                container(
                    column![
                        strong("Choose runs from your assignments", 18),
                        note("Add Series S, Series X or both. Each run saves a separate draft."),
                    ]
                    .spacing(6),
                )
                .padding([10, 0]),
            );
        } else {
            for (i, job) in jobs.iter().enumerate() {
                let active = i == 0 && busy;
                let mut controls = line()
                    .push(strong(format!("{:02}", i + 1), 15).color(if active {
                        MINT
                    } else {
                        MUTED
                    }))
                    .push(
                        column![
                            strong(title(job), 15),
                            note(truncate_status_line(&rev(job), 37))
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                    )
                    .push(chip(
                        format!("Series {}", job.console),
                        if job.console == "S" {
                            MINT
                        } else {
                            Color::from_rgb8(168, 170, 255)
                        },
                    ));
                if active {
                    controls = controls.push(chip(self.runner.status(), MINT))
                } else {
                    controls = controls
                        .push(tool(
                            "Up",
                            (i > usize::from(busy)).then(|| q(Q::Move(i, i - 1))),
                        ))
                        .push(tool("Down", (i + 1 < n).then_some(q(Q::Move(i, i + 1)))))
                        .push(tool("Remove", Some(q(Q::Remove(i)))));
                }
                order = order.push(controls);
                if i + 1 < n {
                    order = order.push(hrule())
                }
            }
        }
        let mut top = stack().push(head);
        if let Phase::Paused(reason) = &self.runner.phase {
            top = top.push(
                text(truncate_status_line(reason, 185))
                    .size(14)
                    .color(AMBER),
            );
        } else if let Some(reason) = issue.filter(|_| n > 0 && !busy) {
            top = top.push(text(reason).size(14).color(AMBER));
        }
        top = top.push(
            panel(scrollable(order.padding([0, 5])).height(Length::Shrink))
                .max_height(if self.activity_log_open { 134 } else { 231 }),
        );
        let refreshing = self.active_ops.contains("assignments");
        let mut available = stack().push(
            line()
                .push(strong("Assignments", 20))
                .push(spacer())
                .push(tool(
                    "Add all",
                    (self.linked()
                        && self.assignments.iter().any(|s| {
                            s.expires_at > self.now_unix && !jobs.iter().any(|j| same_run(j, s))
                        }))
                    .then_some(q(Q::AddAll)),
                ))
                .push(tool(
                    if refreshing {
                        "Refreshing…"
                    } else {
                        "Refresh"
                    },
                    (self.linked() && !refreshing && !busy).then_some(Message::RefreshAssignments),
                )),
        );
        if !self.linked() {
            available=available.push(strong("Connect your tester account",17))
                .push(note("In Discord, use /workbench link. Open Settings to connect and enter the pairing code."))
                .push(line().push(button("Open settings").on_press(Message::TabSelected(Tab::Settings))).push(tool("Run locally",Some(Message::TabSelected(Tab::Single)))));
        } else if self.assignments.is_empty() {
            available = available.push(note(if refreshing {
                "Looking up active claims…"
            } else {
                "Claim a build in Discord, then refresh here."
            }));
        } else {
            let mut items = stack();
            for spec in &self.assignments {
                let pos = jobs.iter().position(|job| same_run(job, spec));
                let expired = spec.expires_at <= self.now_unix;
                let label = if pos == Some(0) && busy {
                    "In progress"
                } else if pos.is_some() {
                    "Unselect"
                } else if expired {
                    "Expired"
                } else {
                    "+ Add"
                };
                let can_click = !(busy && pos == Some(0)) && (!expired || pos.is_some());
                let action = button(strong(label, 13))
                    .on_press_maybe(can_click.then(|| q(Q::Toggle(spec.clone()))))
                    .padding([8, 13]);
                items = items.push(hrule()).push(
                    line()
                        .push(
                            column![
                                strong(title(spec), 15),
                                note(format!(
                                    "{}   ·   {}",
                                    truncate_status_line(&rev(spec), 31),
                                    fmt_countdown(spec.expires_at - self.now_unix)
                                ))
                            ]
                            .spacing(3)
                            .width(Length::Fill),
                        )
                        .push(chip(format!("Series {}", spec.console), MUTED))
                        .push(tool(
                            "Single",
                            (!self.runner_busy() && !expired)
                                .then(|| Message::UseAssignment(spec.clone())),
                        ))
                        .push(if pos.is_some() {
                            action.style(secondary)
                        } else {
                            action
                        }),
                );
            }
            available = available.push(scrollable(items.padding([0, 6])).height(Length::Fill));
        }
        top = top.push(panel(available).height(Length::Fill));
        let mut setup = stack()
            .push(strong("Run setup", 19))
            .push(hrule())
            .push(strong("Game executable", 14))
            .push(
                line()
                    .push(
                        text_input("Choose the game .exe", &self.settings.game_exe)
                            .size(13)
                            .padding(9)
                            .on_input(|v| q(Q::Game(v)))
                            .width(Length::Fill),
                    )
                    .push(tool(
                        "Browse",
                        (!self.runner_busy()).then_some(q(Q::BrowseGame)),
                    )),
            );
        if let Some(name) = Path::new(&self.settings.game_exe).file_name() {
            setup = setup.push(note(truncate_status_line(&name.to_string_lossy(), 40)));
        }
        let kit = self
            .effective_kit_path()
            .is_some_and(|k| k.join("run_fairbench.ps1").is_file());
        setup = setup.push(
            line()
                .push(strong("FairBench kit", 14))
                .push(spacer())
                .push(chip(
                    if kit { "Detected" } else { "Missing" },
                    if kit { MINT } else { AMBER },
                ))
                .push(tool(
                    "Choose",
                    (!self.runner_busy()).then_some(Message::BrowseKitPath),
                )),
        );
        setup = setup
            .push(hrule())
            .push(
                checkbox(self.settings.auto_send_runs)
                    .label("Send results automatically")
                    .on_toggle(|v| Message::ToggleSetting(SettingToggle::AutoSend, v)),
            )
            .push(note(if self.settings.auto_send_runs {
                "Each scrubbed draft is saved locally before upload."
            } else {
                "Review and send saved results from Drafts."
            }))
            .push(
                checkbox(self.settings.idle_preflight)
                    .label("Wait for idle CPU and GPU")
                    .on_toggle(|v| Message::ToggleSetting(SettingToggle::IdlePreflight, v)),
            );
        let mut detail = stack().push(
            line()
                .push(strong(if busy { "Current run" } else { "Up next" }, 18))
                .push(spacer())
                .push(note(format!("{} saved", self.runner.completed))),
        );
        if let Some(spec) = jobs.first() {
            detail = detail
                .push(strong(
                    format!("{}   ·   Series {}", title(spec), spec.console),
                    15,
                ))
                .push(note(rev(spec)))
                .push(
                    text(&spec.run_code)
                        .font(Font::MONOSPACE)
                        .size(13)
                        .color(MINT),
                )
                .push(note(format!(
                    "Claim expires in {}",
                    fmt_countdown(spec.expires_at - self.now_unix)
                )));
            if busy {
                let status = if self.active_ops.contains("fetch-build") {
                    self.build_last_line
                        .as_deref()
                        .unwrap_or(&self.build_status)
                } else {
                    self.runner.status()
                };
                detail = detail.push(note(truncate_status_line(status, 90)));
                if let Some(sample) = &self.fairbench_live_telemetry {
                    detail = detail.push(note(live_telemetry_line(sample)))
                }
            } else {
                detail = detail.push(note(
                    "Start checks the claim, prepares its exact build and launches FairBench.",
                ))
            }
        } else {
            detail = detail.push(note("Your next build and its revision will appear here."))
        }
        if let Some(result) = &self.runner.last_result {
            detail = detail
                .push(hrule())
                .push(note(truncate_status_line(result, 135)))
                .push(tool("View drafts", Some(Message::TabSelected(Tab::Drafts))))
        }
        let right = scrollable(
            stack()
                .push(panel(setup))
                .push(panel(detail))
                .padding([0, 4]),
        )
        .height(Length::Fill)
        .width(Length::FillPortion(36));
        row![
            top.width(Length::FillPortion(64)).height(Length::Fill),
            right
        ]
        .spacing(18)
        .height(Length::Fill)
        .into()
    }
}
