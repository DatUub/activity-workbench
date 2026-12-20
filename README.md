# actiVIty Workbench

Pure-Rust telemetry and FairBench runner for the actiVIty program. This
repository implements the workbench side of the telemetry and privacy
contract documented in `docs/TELEMETRY-SCHEMA.md` and talks to the same
`activity-bot` HTTP API.

Crates and binaries:

| Crate | Binary | Role |
| --- | --- | --- |
| `crates/workbench-core` | (library) | PII scrubber (UTF-8/UTF-16, ZIPs incl. nested depth 2), opt-in `ureq` client, claims helpers, draft queue, telemetry types |
| `crates/workbench-cli` | `activity-workbench-cli` | `scrub`, `scan`, `draft build/list/send/batch-send`, `status`, `hw-probe`, `pack-7z`, `run` |
| `crates/workbench-ui` | `activity-workbench` | Dark-mode `iced` 0.14 GUI with five tabs: Assignments & Run, Scrubbed Drafts, Dirty / Failed Runs, Gates & Results, Settings & Pairing |

The Gates & Results tab consumes gate-receipt schema v1 (`activity/gate-receipt`) with legacy fallback for unversioned receipts. The v1 definition home is `schemas/gate_receipt.schema.json` (JSON Schema 2020-12), with golden fixtures in `schemas/fixtures/`.

`assets/fairbench-kit/director` is excluded from the workspace: it is a
standalone injected-DLL build (`rustc --crate-type cdylib` via `build.ps1`),
not a workspace member.

Build and run:

```sh
cargo test --workspace
cargo build --release --workspace
cargo run --release -p workbench-ui
cargo run --release -p workbench-cli -- status
cargo run --release -p workbench-cli -- scrub run.zip -o run-scrubbed.zip
cargo run --release -p workbench-cli -- draft build --input <run-dir-or-zip> --code AV-... --console S [--crashed]
```

Privacy defaults are opt-in, never opt-out. All four switches in
`settings.json` in the program folder (see **Logs & portable layout**
below) default OFF:
`connect_activity` (master switch; OFF means no socket is ever opened),
`send_screenshots`, `auto_send_runs`, `check_github_updates`. Pairing
additionally requires explicitly accepting the Transparency Screen.
Scrubbing replaces only private substrings (`[folder]`, `[user]`,
`[redacted]`) while preserving FPS/frametime metrics and crash diagnostics
(`VK_ERROR_*`, `0x887A0005`, module names); `.dmp`/`.mdmp`/`.etl`/`.evtx`
are always stripped and screenshots are stripped unless enabled. A
pre-send scan quarantines anything that still contains raw PII, and only
`pending` drafts may be sent. When a draft crashed, the scrubbed log's
error codes and module names are summarized into `crash_summary` on the
payload so they surface in the Discord build ticket.

Claims happen in Discord (`#tester-claims`), never automatically in this
app. The Assignments & Run tab lists claims already made for the paired
Discord ID; its **Use** button loads the run code, console, and expiry
into the draft builder.

`assets/fairbench-kit/run_fairbench.ps1` scrubs after packing (clean-run
ZIPs before mirroring, and `failed_runs` crash bundles into a sibling
scrubbed ZIP) by locating `activity-workbench-cli` in `target/release`,
`target/debug`, PATH, or the kit folder. Scrubbing is ON by default; pass
`-NoScrub` to opt out explicitly. Without `-NoScrub` the runner fails
closed: if the CLI is missing or scrubbing fails, an unscrubbed ZIP is
never mirrored and no `.ready` marker is written.

## Logs & portable layout

The Workbench is portable: all runtime files live in the program
folder (the directory of the running executable, falling back to the
current working directory when the executable path is unavailable):

- `settings.json` — opt-in switches, pairing token, and UI settings
- `logs/workbench.log` — the GUI's persistent Activity Log (full history)
- `logs/workbench.latest.log` — the same lines for the current session only (truncated on each launch)
- `drafts/` — the scrubbed draft queue
- `dirty/` — dirty-parity bundles written by parity-auditor
- `failed_runs/` — local failed-run folders listed in the Dirty tab

Set `ACTIVITY_WORKBENCH_HOME` to relocate that whole layout,
`ACTIVITY_WORKBENCH_SETTINGS` to override the settings file path
directly, and `ACTIVITY_WORKBENCH_LOG_DIR` to redirect only the log
directory (all three are also handy for tests). Parent directories
are created automatically.

The GUI automatically appends every Activity Log line to both
`logs/workbench.log` and `logs/workbench.latest.log` under the
program folder — no manual action needed. The history file rotates
at 2 MiB; the latest file is truncated fresh on each launch and
appended line-by-line (promptly flushed), so it stays useful even if
the app crashes. The **Open log folder** button next to the
Activity Log toggle opens that folder in the OS file manager, and
the expanded Activity Log panel (and the Settings tab) shows the
full log file path. Toast lines carry a timestamp and a level tag
(`[info]`/`[warn]`/`[error]`/`[success]`); FairBench runner stdout
lines keep their timestamp and raw text. Startup and panic lines
(`PANIC <payload>` plus location) are recorded in both files too.
When the history file exceeds 2 MiB it rotates to
`workbench.log.1` (replacing the previous rotated file) before the
next append. Log write failures never crash
the UI; the first failure is shown once in the Activity Log panel.
