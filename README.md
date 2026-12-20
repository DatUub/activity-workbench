# actiVIty Workbench

Iced GUI Workbench plus shared Rust crates and the FairBench kit runner for
the actiVIty program: claim a build in Discord, run it under FairBench,
scrub the evidence on-device, and send a clean draft — or keep everything
local. The telemetry/privacy contract is in `docs/TELEMETRY-SCHEMA.md`;
gate receipts use schema v1 (`schemas/gate_receipt.schema.json`, fixtures in
`schemas/fixtures/`).

## Download

Releases: <https://github.com/DatUub/activity-workbench/releases>

Latest release **v0.6.0** (Windows x64):

- `activity-workbench-v0.6.0-windows-x64.zip` — portable GUI
  (`activity-workbench.exe`) with the bundled FairBench kit in a
  `fairbench-kit/` folder. Extract anywhere and run; no installer, no
  `%APPDATA%` state.
- `fairbench-kit-v0.6.0.zip` — the FairBench kit on its own (scripts,
  saves, `tools/PresentMon.exe`, bundled CLI scrubber) for running benches
  without the GUI.

The Windows GUI binary is cross-compiled (`x86_64-pc-windows-gnu`). The kit
scripts need Windows PowerShell (run elevated for PresentMon ETW capture).

## Quick start

1. Extract the portable zip anywhere; run `activity-workbench.exe`.
2. Open **Settings & Pairing**, tick the opt-in switches you want, accept
   the Transparency Screen, and link your Discord ID.
3. Claim a build in Discord (`#tester-claims`) — claiming never happens in
   this app. Claimed assignments appear under **Assignments & Run**; **Use**
   loads the run code, console, and expiry into the draft builder and
   clones & builds the claim's repo automatically (see
   [Getting a build](#getting-a-build)).
4. Run the bench, build a scrubbed draft, preview it, then send.

Nothing is sent until pairing is accepted *and* `connect_activity` is on
(see [Privacy defaults](#privacy-defaults)).

## Getting a build

The Workbench can clone and compile a build for you — no manual exe
hunting. You need the build toolchain on the tester PC: **Git** (required)
plus **Cargo** (Rust builds — a repo `rust-toolchain.toml` pins/fetches its
own toolchain on first build) or **CMake** / **MSBuild** (Visual Studio
Build Tools), depending on the repo.

- **From a claim:** click **Use** on an assignment (or paste its run code)
  and the build starts automatically — the claim's repo is cloned under
  `<portable>/builds/<slug>/` (slug = build/owner-repo + short commit/tag),
  checked out at the claim's snapshot, and compiled; the resulting exe is
  loaded into the FairBench runner when ready.
- **Manually:** in the FairBench runner card, **Refresh site builds** loads
  the verified builds from activity.wtf; pick one and hit **Clone & build**.
  Line-by-line clone/build output streams into the Activity Log, and the
  status label shows `idle / cloning… / building… / ready: <exe> / error`.
- **Reuse:** a finished build leaves `build_ready.json` in its folder;
  later runs reuse that exe instead of rebuilding. Delete the
  `builds/<slug>/` folder to force a fresh clone.
- **Hosts:** any `http(s)` git repo works (GitHub, Gitea such as
  `git.gtahub.st`, …). Builds published only as download links
  (gofile/fluxer ZIPs) cannot be cloned — download those manually and use
  **Browse…** instead.
- **Manual exe path still works:** the Executable field + Browse… are
  unchanged when no claim/site build is loaded.

Nothing is fetched until Connect + the Transparency Screen are accepted
(same gate as assignments); site-build list failures are non-fatal.

## Features

| Tab | What it does |
| --- | --- |
| Assignments & Run | Lists claims already made for your paired Discord ID; launches FairBench runs with live telemetry parsing (FPS/VRAM/draws lines and terminal markers stream into the UI) and idle-preflight settings (background CPU/GPU limits and timeout, mirroring the kit defaults). |
| Scrubbed Drafts | Local draft queue. Preview the full scrubbed text of every file before sending; only `pending` drafts may be sent. |
| Dirty / Failed Runs | Parity-abort `.7z` bundles from `dirty/` and local `failed_runs/` folders; a dirty bundle can be turned into a draft (`.7z` extraction uses the OS temp directory). |
| Gates & Results | Gate-receipt schema v1 (`activity/gate-receipt`) with legacy fallback for unversioned receipts, loaded from kit run folders. |
| Settings & Pairing | Opt-in switches, Transparency Screen acceptance, pairing token, API base URL, kit path override, idle-preflight limits. |

Cross-cutting behavior:

- **Scrub-before-send:** drafts are scrubbed on-device (UTF-8/UTF-16, ZIPs
  including nested depth 2, `.7z`), then pre-send scanned; anything still
  containing raw PII is quarantined instead of sent.
- **Crash paths:** crashed runs summarize error codes and module names into
  `crash_summary` on the payload so they surface in the Discord build
  ticket; memory dumps/traces are always stripped (below).
- **Fail-closed kit delivery:** the kit runner scrubs after packing and
  never mirrors an unscrubbed ZIP or writes a `.ready` marker when scrubbing
  fails (unless you pass `-NoScrub` explicitly).

## Portable layout and logs

All runtime files live next to the executable (falling back to the current
working directory when the executable path is unavailable); parent
directories are created automatically:

- `settings.json` — opt-in switches, pairing token, UI settings
- `logs/workbench.log` — persistent Activity Log, full history
- `logs/workbench.latest.log` — same lines, current session only
- `drafts/` — scrubbed draft queue
- `builds/<slug>/` — cloned build repos with compiled exes (`build_ready.json` marks a ready build)
- `dirty/` — dirty-parity bundles written by parity-auditor
- `failed_runs/` — local failed-run folders listed in the Dirty tab

Environment overrides: `ACTIVITY_WORKBENCH_HOME` relocates the whole
layout, `ACTIVITY_WORKBENCH_SETTINGS` overrides the settings file path, and
`ACTIVITY_WORKBENCH_LOG_DIR` redirects only the log directory.

Every Activity Log line is auto-appended to both log files (latest is
truncated fresh on each launch and flushed line-by-line). The history file
rotates at 2 MiB to `workbench.log.1`, replacing the previous rotated file.
Startup and panic lines (`PANIC <payload>` plus location) are recorded in
both files; log write failures never crash the UI. The **Open log folder**
button next to the Activity Log toggle opens `logs/` in the OS file
manager, and the expanded log panel shows the full log path. Toast lines
carry a timestamp and level tag (`[info]`/`[warn]`/`[error]`/`[success]`).

## Privacy defaults

Opt-in, never opt-out. All four switches in `settings.json` default OFF:

- `connect_activity` — master switch; OFF means no socket is ever opened.
- `send_screenshots` — OFF strips screenshots from drafts.
- `auto_send_runs` — OFF means manual send only, one attempt per click.
- `check_github_updates` — ON makes one background GitHub
  `releases/latest` GET (`api.github.com/repos/DatUub/activity-workbench`)
  shortly after launch, only when `connect_activity` is on and the
  Transparency Screen has been accepted (**Check now** in Settings &
  Pairing re-runs the same check on demand). The returned release tag
  is compared with the compiled-in app version; if newer, a banner
  offers an **Open release page** button (and the Activity Log line
  carries the release URL). Nothing is ever downloaded or
  auto-installed. OFF — or Connect off at launch —
  means no GitHub request is made.

Pairing additionally requires accepting the Transparency Screen.
Scrubbing replaces only private substrings (`[folder]`, `[user]`,
`[redacted]`) while preserving FPS/frametime metrics and crash diagnostics
(`VK_ERROR_*`, `0x887A0005`, module names). `.dmp`/`.mdmp`/`.etl`/`.evtx`
are always stripped. Claims happen in Discord (`#tester-claims`), never
automatically in this app.

## Build from source

Requires Rust 1.98.1 (edition 2021 crates; no `rust-toolchain` file — pin
yourself with `rustup install 1.98.1`). Windows is required to run the kit
scripts and PresentMon; the Rust workspace builds and tests on Linux too.

```sh
cargo test --workspace
cargo build --release --workspace
cargo run --release -p workbench-ui
cargo run --release -p workbench-cli -- status
cargo run --release -p workbench-cli -- scrub run.zip -o run-scrubbed.zip
cargo run --release -p workbench-cli -- draft build --input <run-dir-or-zip> --code AV-... --console S [--crashed]
```

`assets/fairbench-kit/director` is excluded from the workspace: it is a
standalone injected-DLL build (`rustc --crate-type cdylib` via
`director/build.ps1`), not a workspace member.

## Crates

| Crate | Binary | Role |
| --- | --- | --- |
| `crates/activity-core` | (library) | Shared pure domain crate for Workbench and Tester Bot: scrubber, telemetry/gate-receipt types, hardware, scoring/coverage, `.7z` archiving, build/mod/port manifests. No HTTP, GUI, or platform deps. |
| `crates/hw-probe` | (library) | Cross-platform hardware verifier: Windows DXGI 64-bit VRAM, Linux DRM sysfs (+ best-effort `nvidia-smi`), macOS `system_profiler`, `sysinfo` CPU/RAM/OS everywhere. |
| `crates/scene-runner` | (library) | Cross-family scene/camera runner wrapping the external GPL-3.0 VIrage across the process boundary; PresentMon ETW sidecar, pre-flight mod scan, build-pin and mod-manifest verification. |
| `crates/parity-auditor` | (library) | Module 2: 1:1 Series S/X console-parity enforcer, 7 named gate-counter parsers (G2 HOLD), dirty-parity solid `.7z` abort packer. |
| `crates/workbench-core` | (library) | Desktop client layer over `activity-core`: PII scrubber, opt-in `ureq` client, claims helpers, draft queue, settings, telemetry types. |
| `crates/workbench-cli` | `activity-workbench-cli` | `scrub`, `scan`, `draft build/list/send/batch-send/send-zip`, `status`, `hw-probe`, `pack-7z`, `run`. |
| `crates/workbench-ui` | `activity-workbench` | Dark-mode `iced` 0.14 GUI with the five tabs above. |

## FairBench kit

The kit in `assets/fairbench-kit/` is the benchmark runner (official
actiVIty schedule by default, legacy 4-pass schedule selectable). Full
usage: [`assets/fairbench-kit/README.md`](assets/fairbench-kit/README.md).
Short version, from an elevated PowerShell in the kit folder:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File ".\run_fairbench.ps1" `
  -ExePath "D:\builds\mothercore-run\mothercore.exe" `
  -GameExe "F:\GTA VI\game_scarlett_master.exe" `
  -Profile series-s -BuildName mothercore -CommitId 64f700e
```

Scrubbing is ON by default. The runner locates `activity-workbench-cli` in
this order: `$env:ACTIVITY_WORKBENCH_CLI`, repo `target/release`, repo
`target/debug`, the kit folder, then `PATH`. Without `-NoScrub` it fails
closed: a missing CLI or a failed scrub means no unscrubbed ZIP is mirrored
and no `.ready` marker is written.

All kit runtime output stays inside the kit folder: `logs/`, `out/`,
`zips/`, `latest/` (latest result ZIP mirror), `cache/` (staging, safe to
delete), and `failed_runs/`.

## License

This program is free software: you can redistribute it and/or modify it
under the terms of the GNU General Public License as published by the Free
Software Foundation, either version 3 of the License, or (at your option)
any later version. See [`LICENSE`](LICENSE) for the full text and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for the bundled
third-party inventory (Rust crates and the MIT-licensed Intel
`PresentMon.exe` shipped in the kit).

## Credits

- **Luna Bench Studio** — <https://github.com/ScikuVRC/luna-benchmark-studio>:
  this repository's history started there; telemetry and kit work were
  ported from it.
- **actiVIty program** — official FairBench kit 4 (`activity-bench-kit-4`,
  <https://activity.wtf>): the official schedule, kit4 dropped/skipped-draw
  cuts, 19 Dec protections, and related protocol were ported from it. The
  actiVIty bots it pairs with are
  <https://github.com/tlafinas/activitybot2> (Rust tester bot / Workbench
  API) and <https://github.com/tlafinas/activity-bot> (Python bot); both
  are private repositories, source available on request.
- **VIrage** — <https://github.com/VIrage-bench/VIrage>: GPL-3.0 external
  scene/camera runner, pinned at v0.7.2 and invoked across a process
  boundary; no VIrage code or binary is redistributed in this repo. Its
  public `PortSettings` format documentation is the reference for
  `activity-core`'s clean-room `port_manifest` parser.
- **Intel PresentMon** — <https://github.com/GameTechDev/PresentMon>:
  MIT; the v2.6.1 binary bundled in the kit
  (`assets/fairbench-kit/tools/PresentMon.exe`) ships its license text at
  `assets/fairbench-kit/tools/PresentMon.LICENSE.txt`, also reproduced in
  `THIRD_PARTY_NOTICES.md`.
- **Rust crates** — the 499 third-party crates in `Cargo.lock` are
  credited in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
