# actiVIty Workbench

Iced GUI Workbench plus shared Rust crates and the FairBench kit runner for
the actiVIty program: claim a build in Discord, run it under FairBench,
scrub the evidence on-device, and send a clean draft — or keep everything
local. The telemetry/privacy contract is in `docs/TELEMETRY-SCHEMA.md`;
gate receipts use schema v1 (`schemas/gate_receipt.schema.json`, fixtures in
`schemas/fixtures/`).

## Windows build

The v0.11.1 portable bundle includes `activity-workbench.exe` and the
`fairbench-kit/` folder with `activity-workbench-cli.exe` and the Freecam-only
runner scripts. Keep them together in a writable folder. Published builds are listed on
[GitHub Releases](https://github.com/DatUub/activity-workbench/releases).

## Quick start

1. Extract the bundle and launch `activity-workbench.exe`. Freecam uses the
   native Rust VIrage `virage.dll` runner (no `virage.exe`, no Idle CPU wait,
   no PresentMon/ETW requirement, and no admin prompt).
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

### Check a review or extension

For a new held upload, **Drafts** shows the bot draft number. Select **Check
decision** to refresh it. A matching approval changes the draft to `sent`.
A rejected diagnostic becomes `not_counted` and you can submit a clean run.
The bot returns up to 256 recent decisions for the paired account. An older
upload without a receipt, or a decision outside that history, needs a Tester
Lead to confirm the outcome. A missing claim alone never marks a draft sent.

Use `/claims list` in Discord to find the claim ID and `/claims request-extension`
to ask for another 24 hours. After approval, refresh the Run queue. Workbench
updates the matching deadline and restores an expired pending draft if it was
eligible to send before expiry. Check the saved draft before starting a new run.
Quarantined and mismatched results still require correction.

## Standalone / No-Discord-Bot Usage

Workbench works end-to-end without running or pairing a Discord bot:

- **GUI (`Single run`):** Leave **Run code** blank, complete the 4-step checklist (GTA VI game folder with clean/TrueKeys detection, port build via **Site build**, **Git URL** release/clone, or **Browse**, console target **Series S**, **Series X**, or **Both (S + X)**, and verified VIrage `v0.7.3` downloads), and click **Start freecam**. Workbench runs **2-pass Freecam** (`Pass 1 Warmup` 6 zones → `Pass 2 Measured` 6 zones), shows live progress and live read-only FPS bars, exports scrubbed `freecam_<build>_series-<s|x>.zip` bundles (`protocol: "virage-freecam-2pass"`), and opens **Results** with build-comparison and per-zone FPS bars.
- **Optional downloads without Discord:** Checking **Download missing verified tools from GitHub and NuGet** prompts for the privacy notice and enables verified VIrage / Agility SDK / SDL3 downloads, the public `activity.wtf` build list, **Clone URL**, GitHub update checks, and verified **Update in place** without turning on **Connect to actiVIty** (which remains reserved for Discord-bot API calls).
- **CLI (`activity-workbench-cli`):**
  - `activity-workbench-cli flight --exe <port.exe> --game-exe <game.exe> --console S|X|BOTH [--track <name|path>] [--fps-cap <1..1000>] [--skip-warmup] [--warm-cache] [--run-code <AV-...>] [--home <dir>] [--download-tools] [--dry-run]`
  - `activity-workbench-cli build --repo <git-url> [--tag <tag>] [--commit <sha>] [--home <dir>] [--force]`
  - `activity-workbench-cli scrub` / `scan` / `pack-7z` / `hw-probe` / `status`

## Benchmark workflow (2-pass Freecam)

Workbench uses **2-pass Freecam** (VIrage `v0.7.3`) across **Run queue**, **Single run**, and the CLI:

- **Pass 1 Warmup (6 zones):** Clears only this build's working shader cache (unless `--warm-cache` is passed in the CLI) and warms shaders into the shared per-build/console cache (`abismo-key-road`, `vice-city-downtown-1`, `atlantic-coast`, `port-gellhorn-road`, `jason-house`, `fast-drive`).
- **Pass 2 Measured (6 zones):** Cleans up, waits 2 s, and re-flies the 6 zones to record measured FPS, 1% lows, and frametimes.
- **FairBench Kit 4 1:1 console parity + gates:** Embeds `assets/fairbench-kit/config/series_s.json` (`1920x1080`, BVH low) and `series_x.json` (`3840x2160`, BVH high), stages `7952987A/settings.ini` (with all 21 `larp-game` key aliases and `[picture]` locks) via VIrage `--title-settings`, applies all 45 anti-shortcut env switches (never setting `*_NO_MODS=1`), audits `readback #N:` + 15 anti-shortcut cuts + dropped-draw evidence into `fair.json`, and emits schema v1 `gate_receipt.json` (G1–G4 + Item 5 + parity) plus optional `crash_report.json`.
- **Automatic FPS unlock (cross-family):** GTA VI Xbox `1.0.2.1` defaults to 30 FPS inside VIrage's clean data folder. Workbench automatically unlocks the 30 FPS console cap across port families (`240` cap, VSync off, and Frame Gen off so measurements stay real native FPS; override with `--fps-cap <1..1000>` in the CLI).
- **Series S, Series X, or Both (S + X):** Every completed run exports a scrubbed `freecam_<build>_series-<s|x>.zip` (`protocol: "virage-freecam-2pass"`) containing `manifest.json`, `freecam.json`, `openworld.json`, `site.json`, `run_summary.json` (`"overallStatus": "COMPLETED"`), `build-info.json`, `fair.json`, `gate_receipt.json`, `title_settings.ini`, `pc-info.json`, and optional `run-info.json` / `crash_report.json`, natively supported by **Drafts**, **Run queue**, and **Import result** with strict Series S vs Series X console mismatch rejection.
- **Visual FPS bars & live readout:** **Results** displays a Build comparison FPS bar card (`All` / `Series S` / `Series X`) plus 6 per-zone FPS bars inside every flight card. Active runs show a 2-pass progress bar and live FPS bar read-only from `victory.log` (zero game hooks).
- **4-step foolproof preflight:** Catches replaced `amd_fidelityfx_loader_xbox.dll` (suspected TrueKeys loader) and GUI launcher `.exe` picks (`VesperLauncher.exe`, `xeleration.exe`, `mandy-launcher.exe`, `shadder.exe`, etc.) before launch, with explicit next-step hints next to disabled buttons.
- **Legacy FairBench ZIP compatibility:** Legacy FairBench result ZIPs remain importable under **Import result** and visible under **Legacy standard runs** when present on disk.

- **Universal port family coverage:** Workbench recognizes all GTA 6 port families (`tequila`, `mothercore`, `vodka`, `jaxe`, `vesper`, `mandy`/`leonida`, `sixmoon`, `xel`, `xcl`, `clancy`, `dagorhir`, `funk`, `shadder`, `kaixabank`, `cnf`, `vibox`, `legend`, `darner`, `minixs`, `allan`, `slaktarnvi`, `vigilante`, `vivid`, `longroad`, `kelvaroq`, `victory`/forks), probes binaries for exact env prefixes, CLI flags (`run --help` omits `--execute`/`--console` for XEL/XCL), and `MODS_DIR`/`LOAD_DLLS`/D3D12/SDL3 requirements, and rejects GUI launchers (`VesperLauncher.exe`, `shadder.exe`, `revive.exe`, `xeleration.exe`, etc.) with actionable guidance. Freecam executes `virage.dll` directly via the native Rust runner (no `virage.exe`, no Idle CPU / `LoadMonitor` wait, zero `*_NO_MODS=1`, supports custom `--track`).
- To fetch missing packages, check **Download missing verified tools from GitHub and NuGet**
  and accept the privacy notice (no Discord **Connect** required).
  Workbench checks the release and file hashes. For offline use, extract
  the verified VIrage release to `tools/virage-v0.7.3-win-x64/` beside
  Workbench and supply the port's normal runtime files beside its executable.
  For Tequila and Mothercore (and any PE importing D3D12/SDL3), missing `D3D12Core.dll` and `SDL3.dll` files can also
  come from `tools/runtime-packages/microsoft.direct3d.d3d12.1.620.2.nupkg`
  and `tools/runtime-packages/SDL3-3.4.22-win32-x64.zip`. Workbench verifies
  the cached archives before extraction. Each engine gets its own folder
  under `runtimes/`. Tequila's cache key includes both the executable and
  the compiled shaders.
- **Results** lists local flights and their output folders. For a completed
  flight on a linked assignment's matching build, **Share with bot** sends
  a separate unranked summary. View it privately with `/workbench status`.
  Workbench never auto-sends camera results. A local flight needs no claim.

When compiling [Tequila](https://github.com/recompdev/tequila), Workbench
builds `larp` with `--locked --bin tequila`. Select `tequila.exe` for a
local run. Keep its `shader-replace/` folder beside the executable. Workbench
copies and verifies the shader files when it stages a runtime. A leaderboard position can change and does not identify the
tested commit. For G3, a missed wait in a Tequila queue report fails the
measured run even when the warning rounds down to zero. Rounded rates
cannot replace missing integer counters.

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
plus the matching toolchain (**Cargo** for Rust, **CMake** / **MSBuild** for
`.sln`/`.vcxproj`/`.csproj`, **Meson**, **Zig**, **Go**, or **Make**),
depending on the repo (including 1-level subdirectory roots).

- **From a claim**
  Start the queue, or choose **Single** beside one assignment. Workbench
  clones the repository under `builds/` in the portable folder. A claim's
  commit or tag takes priority over a newer website version. Checkout
  failure pauses the run. Workbench rebuilds older cached builds once
  when their markers cannot confirm the requested checkout.
- **Manually (standalone or paired):** in the runner card, **Refresh** loads
  cloneable builds from activity.wtf; pick one and hit **Clone & build** to
  grab the latest published Windows release (falling back to git clone & compile;
  Discord claim runs remain pinned to their claim snapshot) — or paste any
  public git URL or release URL into **Git URL** and click **Clone URL** (or run
  `activity-workbench-cli build --repo <url>`).
  Line-by-line download/clone/build output streams into the Activity Log, and the
  status label shows `idle / fetching latest release… / cloning… / building… / ready: <exe> / error`.
- **Reuse:** a finished build leaves `build_ready.json` in its folder;
  later runs reuse that exe instead of rebuilding. Delete the
  `builds/<slug>/` folder to force a fresh clone.
- **Hosts:** any `http(s)` git repo works (GitHub, Gitea such as
  `git.gtahub.st`, `oceanport.site`, `git.leonida.now`, `gitgud.io`, …).
  Builds published only as download links (gofile/fluxer ZIPs) cannot be
  cloned — download those manually and use **Browse…** instead.
- **Manual exe path still works:** the Executable field + Browse… are
  unchanged when no claim/site build is loaded.

Nothing is fetched until either verified tool downloads or Connect plus the
Transparency Screen are accepted; site-build list failures are non-fatal.

## Features

| Tab | What it does |
| --- | --- |
| Run queue | Select, order and start claimed console runs. See build progress and live telemetry. |
| Single run | Launch a local build, compile a verified build or import a result. |
| Drafts | Preview scrubbed files and send pending results individually or together. |
| Failed runs | Review failed-run folders and send non-scoring diagnostics for identified runs. |
| Results | Review freecam flights and FairBench gate receipts. |
| Settings | Configure the API address, pairing, privacy, kit location and idle thresholds. |

### What gets sent

Workbench checks the game and build folders for mod files before launching a
claim. If it finds TrueKeys files or logs, ViceRPF, a leftover camera plug-in
or extra mod DLLs, it stops and leaves the folders alone. Use a clean install
for a claim. Local diagnostics can proceed with a warning for old logs.
Freecam also stops locally when the game folder's
`amd_fidelityfx_loader_xbox.dll` has a TrueKeys signature or exceeds the
stock size threshold. Size alone cannot identify a mod. Workbench leaves
the DLL in place so you can choose a clean installation.

For kit results, Workbench compresses the scrubbed text files shown in Drafts
and sends that snapshot to `POST /api/v1/drafts/zip`. It never reopens the
original ZIP for this upload. Screenshots and binary attachments stay local.
The standalone CLI command `draft send-zip` takes the supplied archive as-is.
Use a previously scrubbed ZIP with that command. Rebuild a quarantined draft
from the original result to apply the current scrubber.

Series S prefers the measured RT-off open-world pass. Series X prefers the
RT-on pass. If the preferred result is absent, Workbench checks the other
open-world pass and then the prologue. Warmups and recovery probes are excluded.

| Draft status | What to do |
|---|---|
| `sent` | The bot accepted the upload. Check Results for any outstanding gates. |
| `pending_review` | A lead must review the run before it can count. |
| `late_accepted` | A lead must approve the late result. |
| `not_counted` | The bot received diagnostic evidence. The claim still needs a clean run. |
| `quarantined_pii` | Review the privacy findings and rebuild the draft. |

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
- `flights/` holds local camera captures and unranked summaries.
- `flight-cache/` stores camera caches separately by build and console.
- `tools/` and `runtimes/` hold verified dependencies.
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

Opt-in, never opt-out. All network and sharing switches in `settings.json` default OFF:

- `connect_activity` — master switch for Discord-bot API calls; OFF means no bot socket is ever opened.
- `download_tools` — requires accepted transparency (does NOT require `connect_activity`, so standalone users need no Discord bot). It permits fetching pinned VIrage, Microsoft Agility SDK, SDL3 packages, public `activity.wtf` build listings, public git clones/releases, GitHub update checks, and verified in-place updates on demand.
- `send_screenshots` — OFF strips screenshots from drafts.
- `auto_send_runs` — OFF means manual send only, one attempt per click.
- `check_github_updates` — ON makes one background GitHub
  `releases/latest` GET (`api.github.com/repos/DatUub/activity-workbench`)
  shortly after launch, whenever `download_tools` or `connect_activity` is on
  and the Transparency Screen has been accepted (**Check now** in Settings
  re-runs the same check on demand). The returned release tag is compared with
  the compiled-in app version; if newer, a banner offers **Update in place**
  (which downloads the official portable ZIP, verifies SHA-256 fail-closed,
  stages replacement while preserving user data, and restarts) and **View
  release**. Nothing is auto-installed without clicking **Update in place**.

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
| `crates/workbench-cli` | `activity-workbench-cli` | `scrub`, `scan`, `draft build/list/send/batch-send/send-zip`, `status`, `hw-probe`, `pack-7z`, `run`, `flight`, `build`. |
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

Original code written by DatUub in this repository is licensed under
`GPL-3.0-or-later`. Upstream FairBench kit scripts, configs, timelines, and
the director companion originating from ERROR890 in
[ScikuVRC/luna-benchmark-studio](https://github.com/ScikuVRC/luna-benchmark-studio)
are licensed under `GPL-3.0-only` (Copyright (C) 2026 ERROR890). Because the
repository and the `workbench-core`, `workbench-cli`, and `workbench-ui`
binaries include or embed that `GPL-3.0-only` material, the combined
distribution is licensed under **`GPL-3.0-only`** (no warranty). See
[`COPYRIGHT.md`](COPYRIGHT.md) for the exact per-file scope,
[`LICENSE`](LICENSE) for the full GPLv3 text, and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for the third-party
inventory (Rust crates, embedded fonts, `PresentMon.exe`, and save fixtures).

## Credits

- **LUNA Benchmark Studio** — <https://github.com/ScikuVRC/luna-benchmark-studio>
  (created by **ScikuVRC**, with contributions by **ERROR890**,
  **Armando / SadSaltySnake**, **BZRK**, and **DatUub**): this repository's
  git history descends from it. The FairBench kit scripts, `config/series_*.json`,
  timelines, and `director/` companion originated from **ERROR890**'s commits
  there (`GPL-3.0-only`).
  - **Changes in this fork:** replaced the Python/Tkinter app and artwork with
    a pure-Rust `iced` client and 7-crate workspace (`activity-core`,
    `hw-probe`, `parity-auditor`, `scene-runner`, `workbench-core`,
    `workbench-cli`, `workbench-ui`); added PII scrubbing, draft/claim
    integration, mod-manifest/pre-flight scanning, FairBench Kit 4 parity
    presets and audit rules, and the native `virage.dll` Freecam runner.
- **actiVIty program** — official FairBench kit 4 (`activity-bench-kit-4`,
  <https://activity.wtf>): the official schedule, kit4 dropped/skipped-draw
  cuts, 19 Dec protections, and related protocol were ported from it. The
  actiVIty bots it pairs with are
  <https://github.com/tlafinas/activitybot2> (Rust tester bot / Workbench
  API) and <https://github.com/tlafinas/activity-bot> (Python bot); both
  are private repositories, source available on request.
- **VIrage** — <https://github.com/VIrage-bench/VIrage>: GPL-3.0-or-later
  (NativeDB native addresses under CC BY 4.0) external scene/camera runner,
  pinned at v0.7.3 and invoked across a process boundary; no VIrage binary is
  redistributed in this repo. `crates/scene-runner/src/virage_native.rs` ports
  track-CSV, flight-recording, and DLL-injection runner logic from VIrage
  v0.7.3 under `GPL-3.0-or-later`. Its public `PortSettings` format
  documentation is the reference for `activity-core`'s clean-room
  `port_manifest` parser.
- **Opt-in external runtimes** — **Microsoft Direct3D 12 Agility SDK
  1.620.2** (Microsoft Software License Terms) and **SDL3 3.4.22** (Zlib
  License) are fetched directly by the user on opt-in and never bundled or
  linked; upstream `LICENSE*.txt` files from those archives are preserved
  beside the staged DLLs in local `runtimes/`.
- **Embedded fonts** — **Urbanist**, **Questrial**, and **Numans** (SIL Open
  Font License 1.1; verbatim `OFL.txt` files shipped in `assets/fonts/`).
- **Intel PresentMon** — <https://github.com/GameTechDev/PresentMon>:
  MIT; the v2.6.1 binary bundled in the kit
  (`assets/fairbench-kit/tools/PresentMon.exe`) ships its license text at
  `assets/fairbench-kit/tools/PresentMon.LICENSE.txt`, also reproduced in
  `THIRD_PARTY_NOTICES.md`.
- **Rust crates** — the 513 third-party crates in `Cargo.lock` are
  credited in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
