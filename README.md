# actiVIty Workbench

Iced GUI Workbench plus shared Rust crates and the FairBench kit runner for
the actiVIty program: claim a build in Discord, run it under FairBench,
scrub the evidence on-device, and send a clean draft — or keep everything
local. The telemetry/privacy contract is in `docs/TELEMETRY-SCHEMA.md`;
gate receipts use schema v1 (`schemas/gate_receipt.schema.json`, fixtures in
`schemas/fixtures/`).

## Windows build

The v0.8.1 portable bundle includes `activity-workbench.exe` and the
`fairbench-kit/` folder with its scripts, saves, PresentMon and scrubber.
Keep them together in a writable folder. Published builds are listed on
[GitHub Releases](https://github.com/DatUub/activity-workbench/releases).

## Quick start

1. Extract the bundle and launch `activity-workbench.exe`. The kit uses
   Windows PowerShell. PresentMon needs ETW access to capture frame data.
2. In **Run queue**, enter the bot API address supplied by staff.
   `http://127.0.0.1:8765` connects to a bot running on this PC.
   Get a code from `/workbench link` in Discord. Enter it, click **Connect
   and link** and review the privacy notice before accepting.
3. Claim a build in Discord and press **Refresh**. Choose your game
   executable under **Run setup**. Keep the FairBench kit beside the app.
4. **Start all** runs eligible assignments in the order shown. To select a
   subset or change the order, use **+ Add**, **Up**, **Down** and
   **Remove**, then **Start queue**. A claim for both consoles creates
   separate Series S and X runs. Use **Single** for a manual build.
5. Workbench verifies the claim, compiles its build, launches FairBench
   and saves a scrubbed draft for each console before continuing.
   **Pause after run** waits for the current result. **Stop run** interrupts
   the benchmark and leaves the item queued. On restart, check the saved
   order and press **Start queue** to continue.
6. Open **Drafts** to inspect and send results. Automatic sending is off by
   default. If upload fails, review the saved draft before resuming. If
   preparation or the benchmark fails, open **Activity log** for details.
   **Results** shows local gate receipts.

The bundled official schedule uses scripted player movement for two warmups
and three measured passes. It starts in the prison yard and can repeat that
save during crash recovery. The four Director camera paths belong to the
legacy FairBench schedule and require a build with camera support. The
separate VIrage camera flight is available in source as a `scene-runner`
integration. Neither **Launch FairBench** nor **Start queue** starts VIrage.

Check **Results** for the gate verdict. A completed benchmark can still be
on hold when the build omits diagnostic counters.

For a local benchmark, select **Single run**, leave the code blank and
choose both executables. The resulting ZIP stays local. You can also
choose **Import result** or drop a folder or ZIP into the window to
review a previous run without compiling a build.

## Appearance

**Color** in the top bar and **Accent color** in Settings share the same
12 choices as [actiVIty](https://activity.wtf/). The dark theme starts
with pink. The color changes immediately and stays in the portable
`settings.json` file. Fonts and the wave background work offline.

## Getting a build

The Workbench can clone and compile a build for you — no manual exe
hunting. You need the build toolchain on the tester PC: **Git** (required)
plus **Cargo** (Rust builds — a repo `rust-toolchain.toml` pins/fetches its
own toolchain on first build) or **CMake** / **MSBuild** (Visual Studio
Build Tools), depending on the repo.

- **From a claim**
  Start the queue, or choose **Single** beside one assignment. Workbench
  clones the repository under `builds/` in the portable folder. A claim's
  commit or tag takes priority over a newer website version. Checkout
  failure pauses the run. Workbench rebuilds older cached builds once
  when their markers cannot confirm the requested checkout.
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
| Run queue | Select, order and start claimed console runs. See build progress and live telemetry. |
| Single run | Launch a local build, compile a verified build or import a result. |
| Drafts | Preview scrubbed files and send pending results individually or together. |
| Failed runs | Review failed-run folders and send non-scoring diagnostics for identified runs. |
| Results | Inspect gate receipts from the FairBench kit. |
| Settings | Configure the API address, pairing, privacy, kit location and idle thresholds. |

Cross-cutting behavior:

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

- `settings.json` — opt-in switches, pairing token, accent, game path and pending run order
- `logs/workbench.log` — persistent Activity Log, full history
- `logs/workbench.latest.log` — same lines, current session only
- `drafts/` — scrubbed draft queue
- `builds/<slug>/` — cloned build repos with compiled exes (`build_ready.json` marks a ready build)
- `dirty/` — dirty-parity bundles written by parity-auditor
- `failed_runs/` — local failed-run folders listed under Failed runs

Environment overrides: `ACTIVITY_WORKBENCH_HOME` relocates the whole
layout, `ACTIVITY_WORKBENCH_SETTINGS` overrides the settings file path, and
`ACTIVITY_WORKBENCH_LOG_DIR` redirects only the log directory.

Every Activity Log line is auto-appended to both log files (latest is
truncated fresh on each launch and flushed line-by-line). The history file
rotates at 2 MiB to `workbench.log.1`, replacing the previous rotated file.
Startup and panic lines (`PANIC <payload>` plus location) are recorded in
both files. **Log folder** opens the logs in the file manager. The
**Activity log** panel lists the most recent events first.

## Privacy defaults

Opt-in, never opt-out. All four switches in `settings.json` default OFF:

- `connect_activity` — master switch; OFF means no socket is ever opened.
- `send_screenshots` — OFF strips screenshots from drafts.
- `auto_send_runs` — OFF means manual send only, one attempt per click.
- `check_github_updates` — ON makes one background GitHub
  `releases/latest` GET (`api.github.com/repos/DatUub/activity-workbench`)
  shortly after launch, only when `connect_activity` is on and the
  Transparency Screen has been accepted (**Check now** in Settings re-runs the same check on demand). The returned release tag
  is compared with the compiled-in app version; if newer, a banner
  offers an **View release** button (and the Activity Log line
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
