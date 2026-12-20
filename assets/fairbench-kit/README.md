# FairBench-Kit

Unified parity benchmark suite with fail-fast cancellation, crash-safe unbuffered logging,
input-injection cleanup, TDR forensics, automated 4-Gate + Item 5 auditing, a memory watchdog,
and atomic ZIP delivery for Luna Benchmark Studio. The default run protocol is the upstream
official schedule. The legacy 4-pass schedule stays selectable for comparison runs.

## Directory Structure

- `run_fairbench.ps1` - Main orchestrator (`try`/`finally` cleanup, deterministic pass3 city traversal
  in fairbench mode, fail-fast crash cancellation, unbuffered `ProcessStartInfo` `AutoFlush` logging,
  save restore, env/cache hygiene). See Run protocols below.
- `audit_gates.ps1` - Automated 4-Gate (`G1`-`G4`) + `Item 5` parser generating `gate_receipt.json`.
- `collect_telemetry.ps1` - 1 Hz hardware/process telemetry sampler (`hw_telemetry_pass<N>.csv`) and
  PresentMon ETW metrics parser (`metrics_pass<N>.json`). On AMD systems `amd-smi` runs at most once per Sample session and only from an elevated token: amd-smi spawns diskpart internally, which hangs on a UAC consent prompt (leaking consent.exe/cmd pairs) from un-elevated parents. Un-elevated sampling skips amd-smi, records `amdSmiSkippedNotElevated` in the telemetry CSV and metrics JSON, and uses Windows GPU counters instead. Elevated runs reuse the one cached amd-smi sample for the whole session instead of a fresh 1 Hz spawn.
- `config\series_s.json`, `config\series_x.json` - Console parity `settings.ini` (90 keys), readback
  expectations, 46 fair env switches, and shortcut/downscale/shader-replacement rules.
- `scripts\memguard.ps1` - Memory watchdog. Started by `run_fairbench.ps1`, it samples memory every
  0.5 s and stops only the benched build tree when the thresholds in `fair\memory.json` trip.
- `fair\memory.json` - Memory watchdog thresholds in MB and seconds.
- `fair\cuts.json` - The 19 Dec shortcut patterns scanned in each pass log. The runner merges this
  list with the per-profile `cuts` in `config\`, without duplicates.
- `saves\pass0_prologue\` - Cold-boot + opening cutscene (`(Autosave) Prologue`), read-only snapshot.
- `saves\pass1_save1\` - Save 1 (`Gone Fishing`), read-only snapshot.
- `saves\pass2_save2\` - Save 2 (`(Autosave) Lab Fees`), read-only snapshot.
- Official openworld save - assembled at runtime in the run directory staging area from
  `saves\pass1_save1\` plus the `SARC0015` entity tree from `saves\pass2_save2\`. The overlapping
  files are byte-identical between the two sources. The assembled tree has 13 files and every file
  is hash-checked against its source before use. No merged snapshot is committed to the repo.
  Provenance is recorded in `manifest.json` under `openworldAssembly` and in `fair.json`.
- `saves\pass3_city\` - Personal in-city save (`(Autosave) Welcome to Vice City`), read-only snapshot
  with clean baseline `settings.xml`. Driven automatically by the deterministic input loop below; no
  human driving/input is required.
- `tools\PresentMon.exe` - Intel PresentMon 2.6.1 (MIT; license text at
  `tools\PresentMon.LICENSE.txt`).
- `out\` (created at runtime) - Atomic final ZIPs (`fairbench_<build>_<commit>_<profile>.zip`) and
  `<run_id>.ready` markers. Written when all scheduled passes complete cleanly with
  `consoleValuesHeld=true`, when a run crashes (`failureKind: "CRASHED"`), and when the memory
  watchdog stops a build (`failureKind: "out_of_memory"`): a crash and an out-of-memory stop are
  both results and are delivered as normal ZIPs, with `publishable=false` in the marker. A
  completed run with dropped or skipped-draw shortcut evidence also delivers here, with
  `publishable=false`; the marker carries `publishable=true` only when the run is clean on
  console parity and shortcut draws alike. The ZIP carries `crash_report.json`, per-pass
  statuses, `run_summary.json`, `build-info.json` when a manifest exists, and for an out-of-memory
  stop also `OUT-OF-MEMORY.json`.
- `zips\` (created at runtime) - Mirrored result ZIP copy for Luna Benchmark Studio
  (`recent_result_zips` / `export_activity_zips` watch folder). Receives clean runs and crash-result
  ZIPs (same scrub, mirror and `.ready` treatment).
- `failed_runs\<run_id>\` (created at runtime) - Manual audit archive for non-crash `CANCELLED` runs
  (flushed `logs\runtime_full.log`, `logs\runtime_pass<N>.log`, `pass<N>_status.json`,
  `crash_report.json`, `run_summary.json`, `fair.json`, `gate_receipt.json`, `CANCELLED.json`, etc.).

Runtime layout (portable): everything runtime stays inside the kit folder - `logs\`, `out\`,
`zips\`, `latest\` (latest result zip mirror), `cache\` (staging, safe to delete),
`failed_runs\`, and `saves\`. Production scripts write nothing to `%TEMP%` or `%APPDATA%`.

## Quick Start

Run from an **Administrator** PowerShell (required for Intel PresentMon ETW frame capture; pass
`-AllowNoEtw` only for unprivileged dry-runs):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File ".\run_fairbench.ps1" `
  -ExePath "D:\builds\tequila-run\tequila.exe" `
  -GameExe "F:\GTA VI\game_scarlett_master.exe" `
  -Profile series-s `
  -BuildName tequila `
  -CommitId b24b3df
```

Use the actual build commit for `-CommitId`. Keep Tequila's SDL3 and
D3D12 runtime files with the selected build. The kit recognizes its LARP
environment prefix. No external input mod or virtual controller is needed.
The official movement loop sends keyboard input to the game window.

That command runs the official protocol, which is the default. Official durations are fixed by
the schedule, so `-PassDurationSec` is rejected in official mode. For the legacy schedule add
`-Protocol fairbench`, optionally with `-PassDurationSec 90`.

## Run protocols (`-Protocol`)

Default is `-Protocol official`, the upstream actiVIty fair-test schedule. It runs five passes in
this order. `prologue-warm` runs 180 seconds in world from the `pass0_prologue` save.
`openworld-warm` runs 180 seconds from the assembled openworld save. Then `prologue` runs 300
seconds from `pass0_prologue`, `openworld` runs 300 seconds from the assembled openworld save, and
`openworld-rtoff` runs 300 seconds from the same save at the lowest ray tracing. The two warm-up
passes are recorded but not ranked. Only the three measured passes enter headline FPS, the gates
ranking scopes, and the measured completion list. A warm-up crash still cancels the run like any
other crash, because non-ranking affects only aggregates and never pass or failure handling.

The schedule also fixes a screenshot interval per pass. Warm-ups shoot every 60 seconds. Measured
passes shoot every 10 seconds, except `openworld-rtoff` at 30 seconds. Screenshot capture itself
arrives with Gap 3. This runner records the interval and logs it per pass until then.

`-Protocol fairbench` runs the legacy schedule. `pass0_prologue`, `pass1_save1`, `pass2_save2`, and
`pass3_city` each run `-PassDurationSec` seconds in world. The default is 90 seconds. Pass indices
for `-Passes` are protocol-relative. Index 3 is `pass3_city` under fairbench and `openworld` under
official. Index 4 exists only under official.

The shader cache is wiped once, before the first executed pass of the run. It is never wiped
between the warm-up passes and the measured passes. Compile retries and crash-search probes keep
the warmed cache, as before. When a subset run starts at a later pass, the wipe happens before
that first executed pass and `fair.json` records `cacheClean.firstPass`, so the gates can tell a
true cold start from a warm shortcut.

Comparability warning. Official results are not comparable to the old 4x90 FairBench runs. The
durations differ, the measured passes start from a warmed cache, and the ranking set is prologue
plus openworld plus openworld-rtoff instead of the four legacy saves. Do not compare overall
average FPS across protocols. The old clancy 4x90 run is reproducible only with
`-Protocol fairbench -PassDurationSec 90`. Every result records its protocol in `manifest.json`,
`run_summary.json`, `fair.json`, `crash_report.json`, `gate_receipt.json`, `results_screen.json`,
the ready marker, and each pass status, so the difference stays machine-visible.

Known limitation. The rtoff pass lowers ray tracing through `settings.ini` only. The five lowered
keys are `bvh_quality`, `rt_directional_shadows`, `rt_local_shadows`, `rt_lod_light_shadows`, and
`rt_dynamic_shadows`. Builds that take ray tracing from environment variables are not lowered yet.
Each pass records `rtLowIniApplied` and `rtEnvApplied` for this reason. When the settings override
is disabled for a run, the rtoff pass records `rtMode` as requested rather than applied and warns
in the log. One more recorded difference stays as it was. Menu entry presses begin at 12 seconds
here and at 30 seconds upstream. Gap 2 does not align that timing.

Director timelines and input follow the protocol. Fairbench passes keep their spline timelines and
their index-era input branches under the names `prologue_legacy`, `cycle`, and `city`. Official
passes run no timeline because none is proven for the merged openworld spawn. Official prologue
passes hold the backward key for 3 seconds every 15 seconds during the first 150 seconds in world
and then take the shared 30 second cycle. Official openworld passes take the shared cycle for the
whole pass. The per-pass `inputMode` is recorded in the manifest schedule, each pass status, and
`fair.json` under `inputModes`.

A `-Passes` subset ends `CANCELLED` with failure kind `INCOMPLETE` under both protocols and
delivers no result ZIP. An out-of-range index is rejected with the valid schedule listed. Passing
`-PassDurationSec` under official is also rejected, because a shortened official run would look
comparable while measuring something shorter.

## Idle Preflight

Before the first pass runs, after `manifest.json` is written and before the memory watchdog and
the pass loop start, the runner checks background load on the machine. Each sample records the
total CPU percent from other processes and the busiest GPU Engine percent outside the benched
exe. Two consecutive samples taken a few seconds apart must sit at or under both limits before
the first pass starts. A sample over either limit resets the consecutive idle count, and the
runner waits and samples again.

The wait is bounded by `-IdleTimeoutSec` with a default of 120 seconds. When the timeout elapses
with the machine still busy, the runner warns and proceeds with the passes anyway. A timeout
never fails the run and never cancels a pass. Mid-run background load creates no verdict. This
check covers the moment before pass one only.

Parameters:

- `-IdlePreflight` is on by default.
- `-NoIdlePreflight` opts out. The opt-out is recorded with result `skipped`.
- `-MaxBackgroundCpuPct` sets the CPU limit in percent. The default is 15.
- `-MaxBackgroundGpuPct` sets the GPU limit in percent. The default is 20.
- `-IdleTimeoutSec` sets the longest wait in seconds. The default is 120.

Recordings land in `idle_preflight.json` in the run directory. The file carries a `samples` list
where each entry holds `t`, `cpuPct` and `gpuPct`, plus `thresholds`, `waitedSec`, `result` with
value `idle`, `timeout` or `skipped`, `timedOut`, `gpuUnknown` and `enabled`. Sample entries hold
numbers only. No process names and no window titles are recorded. The same object is stored under
`idlePreflight` in `manifest.json` and in `run_summary.json`, so a timeout reads
`idlePreflight.timedOut` as true in both files.

GPU counters can be absent on simulation and dry-run hosts. An unknown GPU reading records
`gpuPct` as 0 with `gpuUnknown` as true, and the CPU limit still applies. A run with no working
GPU counter therefore keeps moving instead of waiting on a reading that will never arrive.

## Ranking FPS Window (in-world only)

Ranking FPS, 1% / 0.1% lows and stutter are measured **only while in world**. PresentMon
records from just before the game starts, but menu, loading and save-check frames are excluded:
the window begins at world entry (`draws >= 200`, the same moment the measurement timer starts).
The raw row counters (`totalRows`, application frame percentage, display/present ratio) stay
full-pass for the G1-G4 gates and Item 5, and `metrics_pass<N>.json` records the window under
`presentmon.measurementWindow` (`mode: "in_world"`, `startMs`, `endMs`, `windowRows`,
`excludedRows`, `windowSeconds`). Per-pass and overall `Average FPS`, `Min` / `Max`, `1%` / `0.1%`
lows, `Time` and `Number of Frames` on the results screen come from this window. In official mode
those headline numbers cover the measured passes only. Warm-up metrics stay in their own
`metrics_pass<N>.json` files and in the ZIP, but they never enter the headline average, the
per-pass results breakdown, or the G3 scope. A run that never reaches the world has no ranking FPS
(`windowRows: 0`, `avgFps: null`), though crash results are still delivered as normal ZIPs.

## 19 Dec 2026 Protections (activity-bench-kit-4 Port)

These rules were ported from kit 4 dated 19 Dec 2026 and reimplemented in this kit's style and
file layout. The fairbench schedule (`-Protocol fairbench`, 4 passes at `-PassDurationSec 90` by
default) and the official default schedule are both defined above. In-world FPS only, the cold
wipe scoped to the bench working cache directory, per-family build-info parity overrides, and the
warn-only gate schema v1 shape are preserved under both protocols.

### Fair-test switches

Both profile configs now carry the eight switches kit 4 added on 19 Dec, on top of the 38 that
were already here: `COMPILE_ASYNC=0` and `LAZY_PIPELINES=0` so draws wait for their shaders
instead of being skipped, plus `DEPTH_OF_FIELD`, `AIM_VIGNETTE`, `DARK_EDGES`, `HEAT_HAZE`,
`FILM_GRAIN` and `LENS_FLARES` all forced on. Together with the existing `VIGNETTE` and `DOF`
switches, every screen effect is forced on. The runner applies each switch under every detected
prefix, and the applied non-empty values are recorded in `manifest.json` under `appliedEnvVars`
and in `fair.json` under the same key. Empty values remove the variable so the build keeps its
own default, exactly as before.

### Log shortcut cuts

Each pass log is scanned for the cut patterns in `config\series_*.json` merged with
`fair\cuts.json`. The scan is the same one that already fed `Test-ConsoleParity`, now covering
the kit 4 additions: draws skipped while their pipeline is made, the wider post-effects pattern
covering a vignette left out and screen effects left out set to false, and draws dropped while
their pipeline is missing. The last pattern is averaged over every reading in the log and is
recorded only when the mean reaches 0.05 dropped per frame, with the average and reading counts
stored on the finding.

A cut match is recorded in `fair.json` as a `shortcut_or_override` finding and in the pass
result as `logCutFindings`, and it appears in the parity detail text when parity already
fails. A generic cut alone does not flip `consoleValuesHeld`. Only the pre-existing downscale
and shader-replacement cuts flip it, and the G1-G4 plus Item 5 gates keep their own counter
rules in `audit_gates.ps1`.

G3 checks every measured pass independently. Each pass needs zero
`waits_passed_unmet` (also logged as `unmet_waits`), `forced_submissions` and
`presents_waited_unmet`, at least two valid PresentMon frames, 100% application
frames and a median Display/Present ratio between 0.97 and 1.03 inclusive.
Missing measurements produce `HOLD` with the pass and field in
`gates.G3.missingEvidence`. A measured violation still produces `FAIL` if
another field is missing. Warmups cannot fill gaps in measured passes.
Tequila reports unmet fence and memory waits as rounded rates. A nonzero
rate or a warning from that report fails G3. A zero rate proves none of
the required counts, so these reports alone cannot earn a pass.
Run `powershell.exe -NoProfile -File tests/test_g3.ps1` from the kit
directory to check these cases without launching a game.

Dropped and skipped draws follow kit 4. Skipped or dropped draws are log cuts, so dropped
evidence is shortcut evidence, not tolerated evidence: a dropped-per-frame reading (the mean
reaching the 0.05 averaging threshold, or any single reading at or above it), a dropped count
above zero, draws skipped while their pipeline is made, or a matching cut finding sets
`shortcutDrawsFound=true` in `fair.json`, `run_summary.json` and `manifest.json`, with a
finding recorded when one is not already present. G1 PASS/FAIL is unchanged: the strict
not-ready, draws-not-run counters and skip warnings still fail G1, and drops alone do not
flip it. What changes is clean publishability. A completed run with shortcut-draw evidence
still delivers its normal result ZIP through the delivery branch, but its `.ready` marker
carries `publishable=false`. `publishable=true` requires a completed run with every scheduled
pass done, `consoleValuesHeld=true`, and no shortcut-draw evidence. Crash and out-of-memory
results are delivered the same way as before and are never clean publishable. Trade-off: one
dropped draw is enough to block clean publishable, so the recorded clancy pass0 reading
(`dropped per frame: 1 without a host pipeline`, bounded run
`fairbench_clancy-larp_c20f5e1a_series-s_20261219_023511`) now blocks clean publishable even
though G1 still passes. Three FairBench-only cuts remain in the profile configs: resolution
downscale below the console target, shader replacement active, and frame generation active.

### Memory watchdog

`scripts\memguard.ps1` runs for the whole bench with thresholds from `fair\memory.json`:
free RAM under 500 MB stops the build at once, free RAM under 1000 MB for 2 s stops it, and
below 4000 MB free it also stops when commit headroom falls under 2048 MB or when the recent
fall rate projects blowout within 2 s. Sampling is every 0.5 s and the heartbeat file
`memguard.alive` in the run directory is refreshed about every second. The runner fails closed
with a clear message if no fresh heartbeat appears within 20 s of starting it, and it restarts
the watchdog once if the heartbeat is lost mid-pass before failing closed.

The watchdog stops only the benched build tree. It resolves the root pid from the `-TargetPid`
argument and from `memguard.pid`, which the runner publishes after each launch and removes when
the pass ends. A pid whose process name does not match the benched exe is refused, descendants
come from that root only, and nothing is killed by process name alone. Before killing, it
writes `memguard_oom.txt` in the run directory. The runner reads that marker before its crash
path, records the pass as `OUT_OF_MEMORY` with `failureKind: "out_of_memory"`, writes
`OUT-OF-MEMORY.json`, skips every retry and switch search for that pass, and delivers the normal
result ZIP through the same path as a crash result. The watchdog log stays in the run directory
as `memguard.log`. Its heartbeat, quit and pid files are removed at the end of the run.
Replay mode for tests: `memguard.ps1 -Replay "free:left,free:left,..."` prints the reading at
which the rule would stop, or `no stop`.

### Shader-compile retry for a slow black pass

A completed pass that reached the world with an in-world average under 5 fps is treated as
still making its first shaders and runs again with the cache kept. This kit takes no game
screenshots, so it has no black-picture pixel check: the completed in-world window under 5 fps
is the trigger, where kit 4 also required its black screenshot verdict. The budget matches
kit 4: one shared counter for the whole run, at most 3 retries in total, and no switch is
blamed for a retry. The per-pass `compileRetries`, `compileRetryReason` and `attempts` fields
and the run-level `compileRetries` in `fair.json`, `run_summary.json`, `crash_report.json` and
`manifest.json` record what happened. Crashed, hung, aborted and out-of-memory passes never
retry through this path, and a retried first pass does not re-run the cold cache wipe.

### Crash-switch search and fair restore

When a pass fails after the shader-compile retries above, and the failure is a crash, a hang or a pass that never reached the world, the runner looks for the fair switch the build cannot take before it gives up on the pass. Setup failures do not trigger the search. This kit takes no screenshots yet, so there is no black picture trigger. That check arrives with the screenshot work in Gap 3, and a completed slow pass is handled by the compile retry instead.

The candidate list is every switch in the profile config with a non-empty value, minus switches already restored earlier in the run. Restoring a switch means its env variable is absent from the launched process, so the build keeps its own default. A restored bare name is removed under every detected prefix. Empty config values are never candidates because they already mean the build default.

Each probe is a fresh save copy of the same pass run for 120 s by default through the same launch path as a normal pass. The `-ProbeDurationSec` parameter changes that length. A probe env restores the already restored switches plus the candidate subset for that probe. Probe stage folders, logs, metrics and status files use their own probe names, so a probe never overwrites the real pass result. A probe passes when it completes its measurement without a crash, a hang or a watchdog stop. Console parity stays report only during probes, as it does everywhere in this kit.

The bisect rules match kit 4. The first probe restores the whole remaining candidate list. If that probe fails there is no culprit switch. If it passes, the search restores the first half rounded down, and a pass narrows the list to that half while a fail narrows it to the other half. The search repeats until one switch remains, and that switch is the culprit. Probes per search are bounded by the base two logarithm of the candidate count rounded up, plus one probe. The 35 forced switches in the profile configs therefore need at most 7 probes.

When a culprit is found it joins the restored list for the rest of the run. The runner records switch name, pass name and reason, removes that switch from the applied env record, and reruns the failed pass. Rounds are bounded at 4 per pass, counting only crash search rounds. Compile retries run first and never consume a crash round, and the shared budget of 3 still applies. A culprit found on round 4 is recorded for later passes, but that pass has no rerun round left, so its crash stands. This matches the kit 4 loop.

If the first probe still fails with every candidate restored, the search has no culprit. The runner then switches to own settings mode once. It records an entry for the console settings file, stops injecting the console settings.ini for the rest of the run, and reruns the pass. Later passes keep that mode. If a pass fails while own settings mode is already on, that crash is the result and the search does not run again. When settings injection was already off for the run there is nothing to switch, so no identical rerun happens and the crash stands.

An out of memory stop ends probing at once. A main attempt stopped by the watchdog keeps the existing behaviour and never starts a search. A probe stopped by the watchdog makes the pass status OUT_OF_MEMORY and the run failure kind out_of_memory, with no further probes or retries. That result is delivered through the normal out of memory ZIP path.

Records land in `fair.json`, `run_summary.json`, `crash_report.json` and `manifest.json`. The `restored` list holds one object per restore with `switch`, `pass` and `why` fields, and `ranOnOwnSettings` is a boolean. Each pass status also carries `probeCount` and `culprit` next to the existing `attempts` field. The attempts field counts normal attempts only, so probe counts stay visible on their own.

### Stale frame-time recordings

An interrupted run can leave its PresentMon ETW session behind, and later captures then lose
events. Before starting PresentMon for a pass, after each pass, and again in the final cleanup,
the runner stops only sessions named `FairBench_Pass<N>` through `logman`, which is the
`--session_name` this kit passes to PresentMon along with `--stop_existing_session`. Kit 4 does
the equivalent for its own `Bench_<tag>` sessions right before it starts PresentMon. Sessions
belonging to other tools are never stopped, and the pass CSV and error log in the run directory
are removed before each attempt so a stale output file cannot be picked up. Stopped session
names are recorded in `fair.json` under `staleEtwCleanup`.

### Re-run ZIPs carry build-info.json

Every result ZIP now carries the source `build-info.json` manifest when one exists. A re-run
name such as `vodka-ss-2` or `vodka-sx-055` resolves back to the base build manifest, so the
re-run ZIP includes it just like a first-run ZIP. The same file is copied into the manual audit
bundle for non-delivered cancelled runs.

### Official result zip and run codes

Pass `-RunCode` with the team issued claim code to also produce the official result zip. The
code accepts `AV-` followed by 16 hex digits or the older two groups of four letters or digits. A malformed or placeholder code fails the run
before any pass starts. An empty code warns and continues with FairBench delivery only. The
FairBench zip is unchanged either way and still carries `build-info.json`. Bot Lane K counts it
manifest-first when `run-info.json` is absent. The runner never generates a code.

When a valid code is supplied the runner writes `run-info.json` and `pc-info.json` into the run
directory at start, before any pass runs, so crashed and cancelled audit runs carry them too.
`scripts\pc_info.ps1` collects the pc fields with CIM: cpu, cores, threads, gpus with driver,
nvidiaSmi, ramGb, ramSpeedMhz, windows, laptop, presentMon and kitDate. Unknown values stay
null and no username, hostname, serial, IP or MAC keys are emitted.

In the delivery leg, after the FairBench zip is scrubbed and mirrored, `scripts\pack_official.ps1`
builds `<build>-ss.zip` or `<build>-sx.zip` in `zips\` and `out\`. The suffix comes from
`-Profile`, never from the build name. Rerun suffixes and `-series-s` or `-series-x` suffixes
are stripped from the build name first, then the name is lowercased and sanitized. The official
zip is produced only when run-info, pc-info and build-info are all available. Otherwise it is
skipped with a warning and no partial zip is written. The `.ready` marker records
`officialZipName`, `officialZipPath`, `officialOutZipPath`, `officialSha256`, `officialSizeBytes`
and `officialError`, and stdout gains `FAIRBENCH_OFFICIAL_ZIP` on success. With no run code the
marker records `officialError` as `no_run_code`.

Official zip contents: `build-info.json` where the sibling manifest wins per field and missing
fields such as `source` are filled from git when `-RepoPath` is a repo, `run-info.json`,
`pc-info.json`, `site.json`, `fair.json`, pass summaries `prologue.json`, `openworld.json` and
`run.json` plus `openworld-rtoff.json` and warm summaries when those passes exist,
`OUT-OF-MEMORY.json` when present, runner logs including `queue-run.log`, and screenshots or
sheets found in the run directory converted from PNG to JPEG. Raw PresentMon CSVs and `data_`
staging dirs are excluded. Probe status and metrics files ship only under `probes\` so a failed
probe cannot poison top level crash derivation. `site.json` frame time and memory come from the
openworld pass when one exists and otherwise from `pass3_city` metrics. `site.json` also carries
`protocol` as `official` or `fairbench-legacy`, average RAM computed from the hw telemetry CSV,
and a memory timeline downsampled to every fifth sample. In the legacy protocol the rayTracing
off fields are null. Numbers from the legacy protocol and the official protocol are not directly
comparable. `fair.json` gains the `console` and `fps` aliases and a tolerant `imageDetail`
reader for `*.shots.json` files.

Scrub and size: each official candidate zip is scrubbed in place with `--include-screenshots`
before its size is measured, and no unscrubbed official zip is mirrored anywhere. Images are
re-encoded at shrinking steps with sheet images at twice the step width until the zip fits
20 MB. Past 20 MB but at or under the 32 MB bot limit it ships with `officialError` set to
`over_20mb`. Past the bot limit nothing ships. Scrub failure ships nothing and never rolls back
the FairBench delivery. Synthetic coverage lives in `tests\test_official_pack.ps1` and needs no
game launch.

## Deterministic Pass 3 (`pass3_city`) Input (fairbench only)

`pass3_city` uses a fixed, repeatable keyboard and mouse injection schedule instead of any manual
driving assumption. Official passes never take this branch. Their input modes are described under
Run protocols above:

- `-CityTraversal sprint_pan` (default): holds `W` (forward) + `Shift` (forward sidewalk sprint) for the
  whole measurement window, and every 10 s cycle sends a fixed camera pan: `+180` mouse counts right at
  t+3 s and `-180` back at t+5 s.
- `-CityTraversal sprint`: holds `W` + `Shift` only (forward sidewalk sprint).
- `-CityTraversal throttle_pan`: holds `W` only (constant throttle) + the fixed camera pan pulses.
- `-CityTraversal throttle`: holds `W` only.
- `-NoInput` disables all injected input (dry diagnostics only).

All injected keys/buttons are tracked by the input injector and released in the `finally` block
(and immediately when a pass monitor loop ends), so no key can remain held after a crash, hang,
exception, or cancellation. The mode/schedule and final cleanup state are recorded in
`fair.json` and `input_injector.json`.

## Fail-Fast, Cancellation & Result Delivery

The runner stops the current pass and marks remaining passes `SKIPPED` when a pass:

- crashes (`ExitCode != 0` or a `0x887A0005` / DXGI device-removed log line) -> failureKind
  `CRASHED`,
- hangs or stalls for more than `-StallThresholdSec` (default 15 s) with no new frames/presents or
  log heartbeats (or misses the world-load timeout) -> failureKind `HUNG_TIMEOUT`,
- is stopped by the memory watchdog because the machine is about to run out of RAM ->
  failureKind `out_of_memory`, or
- fails setup -> failureKind `SETUP_FAILED`.

On any failure the runner immediately kills the game + PresentMon, releases all injected
keys/buttons, flushes the unbuffered `runtime_full.log` / per-pass logs / status files / Event Log
`4101` + crash forensics `crash_report.json` + `run_summary.json` (`overallStatus: "CANCELLED"`,
with `failureKind` and `stoppedAtPass`).

**Crash is a result (owner ruling 2026-12-19).** When the run stops because of a crash
(`failureKind: "CRASHED"`), `finally` builds the normal result archive through the same atomic
path as a clean run: `out\<run_id>.zip.tmp` -> `out\fairbench_<build>_<commit>_<profile>.zip`,
scrub, mirror to `zips\`, `latest\` and `-StudioZipDir` when set, write
`out\<run_id>.ready` (with `failureKind` and `crashedResult: true`), and print
`FAIRBENCH_ZIP=<full_path>`. The ZIP contains the crash report, pass statuses and summary so the
result is inspectable without a separate folder.

**Out of memory is a result too.** When the memory watchdog stops a build
(`failureKind: "out_of_memory"`), the run takes the same normal result ZIP path as a crash:
the ZIP carries `OUT-OF-MEMORY.json`, the watchdog log and marker, `crash_report.json` with
`outOfMemory: true`, and a `.ready` file with `outOfMemoryResult: true`. No retry and no switch
search runs after a watchdog stop. A clean run, a crash result and an out-of-memory result all
use this one delivery path.

Any other cancellation (hang/timeout, setup failure, incomplete pass set) is fail-closed: the full
audit set is copied to `failed_runs\<run_id>\`, no `.zip` or `.ready` is written into `out\`,
`zips\`, `latest\` or `-StudioZipDir` (prior clean ZIPs are left untouched), and
the run prints `FAIRBENCH_CANCELLED=<failed_runs path>`.

A clean run completes with **every scheduled pass at `COMPLETED` and `consoleValuesHeld=true`**.
That is all five official passes including warm-ups, or all four fairbench passes. Clean runs,
crash results and out-of-memory results use the same atomic delivery path. The `.ready`
marker carries `publishable=true` only for a clean run with no dropped or skipped-draw shortcut
evidence (`shortcutDrawsFound=false`). A completed run with such evidence still delivers its
normal ZIP, with `publishable=false` in the marker and `shortcutDrawsFound=true` in
`fair.json`, `run_summary.json` and `manifest.json`.

## Timeouts, Warm Cache & Dry-Run Options

- `-WorldTimeoutSec` defaults to `2400` (40 min): a cold first pass has to compile tens of thousands of
  title pipelines before the world is reported in the window title (`draws >= 200`).
- `-StallThresholdSec` defaults to `15` per fail-fast contract. On a cold pipeline rebuild some
  engines freeze frames briefly while compiling a single heavy pipeline; pass a larger value such as
  `-StallThresholdSec 120` for a cold-start validation run if needed.
- `-CacheDir <path>` overrides `cache\<build>_<profile>` (useful to reuse a warmed title cache).
- `-SkipColdCacheWipe` skips `Clear-ColdCaches` before the first executed pass and records
  `"skipped": true` in `fair.json`'s `cacheClean`. The wipe otherwise fires once per run, never
  between warm-up and measured passes. **Dry-run validation only.** Do not use it for a production
  G1 cold-boot receipt. Under official mode G1 reads HOLD from a warm cache. Fairbench audit
  behaviour is unchanged for legacy runs, including the recorded clancy run.
- `Clear-ColdCaches` is scoped to the bench's own working cache directory (`cache\<build>_<profile>`
  or `-CacheDir`). It **never** clears `%LOCALAPPDATA%\D3DSCache`, `NVIDIA\DXCache`, `AMD\DxCache`
  or other games' and other forks' cache folders (owner ruling 2026-12-19). `fair.json`'s
  `cacheClean` records `scope: "build working cache only"`.
- Unprivileged dry-runs must pass `-AllowNoEtw` (G3 will read `HOLD` because PresentMon ETW needs
  Admin or Performance Log Users). Gates whose counters are not emitted by a given title log also
  read `HOLD` rather than a false `PASS`.
- A dry-run restricted with `-Passes` (fewer than all scheduled passes) is treated as incomplete
  and `CANCELLED` (`failureKind: "INCOMPLETE"`); it will not publish a ZIP. Under official mode
  that means fewer than all five indices.

## Audit Only (Standalone)

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File ".\audit_gates.ps1" `
  -RunDir ".\logs\<run_id>"
```

`audit_gates.ps1` auto-detects the protocol from `manifest.json`, then `run_summary.json`, then
`fair.json`. A run directory with none of those stamps is read as a legacy fairbench run. Pass
`-Protocol official` or `-Protocol fairbench` to override detection.

After `audit_gates.ps1` writes `gate_receipt.json`, `run_fairbench.ps1` runs a
warn-only schema v1 shape check against `schemas\gate_receipt.schema.json` at the
repo root (when present) and prints `SCHEMA_OK` or yellow `SCHEMA_WARN` lines.
Warnings never change the receipt, gate statuses, overall result, or exit code;
legacy unversioned receipts (no `schema`/`schemaVersion` fields) warn once and
continue. When the schema file is absent the check is skipped silently.

## Screenshots, Picture Detail, Black Check, Contact Sheets and Overlay

Each pass now captures window screenshots while in the world. Capture is focus gated.
A shot is taken only when the game window is already the foreground window under the
existing focus lease, so capture never steals focus and never taps keys while movement
keys are held. The first shot of a pass is due at 5 seconds in the world. Later shots
follow the pass interval. A descriptor field named shotEverySec wins when present.
Otherwise warm-up passes use 60 seconds, ray-tracing-off passes use 30 seconds, probe
passes use 120 seconds, and every other pass uses -ShotEverySec with a default of 10.
Pass 0 also takes a turn shot after each camera swing tap while under 45 seconds in
the world. Shot numbers are attempt indices, so a missing file such as s04.png shows
that the attempt was skipped. A pass takes at most 60 timed shots.

The picture comes from a screen copy of the window rectangle. When that copy averages
under 20 in brightness, capture falls back to PrintWindow and keeps the window copy
only when it is not black. This covers presentation paths where a screen copy returns
black while the game looks correct on screen. Files land in shots_<tag> folders in the
run directory. Probe attempts use shots_<pass>-probe<N> folders. Capture turns itself
off for a pass when free space on the run drive is under 2 GB.

Two switches control the feature. -NoScreenshots disables capture entirely. No shot
folders are made, no statistics files are written, imageDetail stays an empty object
in fair.json, and the black verdict stays false. -IncludeScreenshotsInZip is separate.
It controls only whether screenshot pixels survive scrubbing into the delivered zip.
The run-code overlay needs -RunCode or the BENCH_RUN_CODE environment variable. When a
code is present, a small topmost box shows the code with the local wall-clock time in
the lower-left corner of the game window, and screen-copy shots carry it. PrintWindow
fallback shots do not carry the overlay.

After the run, fair\shot_stats.ps1 writes one <tag>.shots.json file per shot folder.
Detail is the mean Laplacian edge strength of the grey 1280-wide picture, reported for
the whole frame and for a 4 by 4 region grid. fair.json then carries an imageDetail map
from tag to median detail. The median is the upper median used by kit 4. Measured
passes also get a contact sheet named sheet_<tag>.png at the run root. Warm-up,
ray-tracing-off and probe tags are excluded from sheets by tag fallback until pass
descriptors carry a measured flag.

The black-picture verdict is report-only in this lane. A pass counts as black when a
strict majority of its readable shots average under 20 in the central sampled box.
The verdict is recorded in the pass result as blackPicture with darkShots,
shotsCaptured and blackDetail stats, and fair.json gains a finding with kind
"black picture". A black verdict does not fail a completed pass, does not abort the
run, and does not enter the crash-switch search. The existing low-fps compile retry
keeps its own logic and still runs before any future black gate. Set
BENCH_BLACK_CHECK_OFF to 1 for a build whose window screenshots cannot see. Shots
are still kept in that case and checked by eye.

Delivery keeps the scrub posture by default. The zip builder stages screenshots and
sheets as JPEG under a 20 MB shrink loop, with results_screen.png left as PNG. The
workbench scrub then strips image entries unless -IncludeScreenshotsInZip was passed.
Only then does the runner add --include-screenshots to the scrub CLI call, and the
choice is recorded as screenshotsIncludedInZip in fair.json, in the manifest, and in
the .ready file. Local run folders keep the original PNGs either way. Cancelled runs
copy shot folders into failed_runs at full fidelity for local audit. Known limit:
capture geometry depends on DPI awareness in the runner process, so a scaled display
can offset shots. Fullscreen native resolution avoids most of that risk.
