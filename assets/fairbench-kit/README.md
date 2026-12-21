# FairBench-Kit (v0.11.0 - Freecam-Only)

Universal 2-pass VIrage `v0.7.3` Freecam benchmark kit powered by the bundled
native Rust `activity-workbench-cli.exe` (`virage.dll` runner).

- **Freecam-only:** Standard PresentMon mode is retired. Every port family
  (including `xel.exe` / `xcl.exe`, `tequila`, `vodka`, `jaxe`, `vesper`,
  `sixmoon`, `mandy`/`leonida`, `mothercore`, `cnf`, `shadder`, `vibox`,
  `legend`, `darner`, `victory`/forks, etc.) runs through the native Rust
  VIrage `virage.dll` runner.
- **Zero Idle CPU:** No idle CPU/GPU wait, no `LoadMonitor`, and no
  `sample-load.ps1` counters.
- **No admin / PresentMon required:** Frames are captured inside VIrage DXGI.
- **FairBench Kit 4 parity configs preserved:** `config\series_s.json`,
  `config\series_x.json`, `fair\cuts.json`, `audit_gates.ps1`, and
  `tests\test_g3.ps1` remain the single source of truth embedded into
  `workbench-core`.

## Quick Start

```powershell
# Dry-run plan (no game launched)
powershell -NoProfile -ExecutionPolicy Bypass -File ".\run_fairbench.ps1" `
  -ExePath "D:\builds\tequila-run\tequila.exe" `
  -GameExe "D:\Games\WalkingSimGame\game_scarlett_master.exe" `
  -Console S -DryRun

# Full 2-pass Freecam run (Pass 1 Warmup -> Pass 2 Measured)
powershell -NoProfile -ExecutionPolicy Bypass -File ".\run_fairbench.ps1" `
  -ExePath "D:\builds\tequila-run\tequila.exe" `
  -GameExe "D:\Games\WalkingSimGame\game_scarlett_master.exe" `
  -Console BOTH -DownloadTools
```

Pass `-Track jason-house -SkipWarmup` for a fast single-zone smoke flight, or
`-RunCode AV-...` to stamp a Discord claim code into `run-info.json`. Completed
bundles are copied into `out\` and `zips\` with `.ready` SHA-256 markers and
`FAIRBENCH_ZIP=<path>` emitted on stdout.

## Tests

```powershell
powershell.exe -NoProfile -File tests\test_families.ps1
powershell.exe -NoProfile -File tests\test_g3.ps1
```
