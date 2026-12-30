# Copyright and Licensing Scope

This repository combines original work by **DatUub** (`Uub`) with upstream
FairBench kit material originating from **ERROR890** (`rick`) in
[ScikuVRC/luna-benchmark-studio](https://github.com/ScikuVRC/luna-benchmark-studio).

## Combined distribution: `GPL-3.0-only`

The full text of the GNU General Public License, version 3, is in
[`LICENSE`](LICENSE). Because this repository and the `workbench-core`,
`workbench-cli`, and `workbench-ui` binaries incorporate `GPL-3.0-only`
material from ERROR890 (see below), the combined repository and those
combined binaries are distributed under **`GPL-3.0-only`**.

Code originally written by DatUub remains licensed under **`GPL-3.0-or-later`**,
which is compatible when combined into a `GPL-3.0-only` work.

## Scope by origin

### 1. Original work by DatUub (`GPL-3.0-or-later`)

Copyright (C) 2026 DatUub

- Rust crates (excluding the embedded JSON files below):
  - `crates/activity-core/`
  - `crates/hw-probe/`
  - `crates/parity-auditor/`
  - `crates/scene-runner/` (`src/virage_native.rs` incorporates track-CSV, flight-recording, and DLL-injection runner logic ported from `VIrage-bench/VIrage` v0.7.3 under `GPL-3.0-or-later`)
  - Rust source files in `crates/workbench-core/`, `crates/workbench-cli/`, and `crates/workbench-ui/`
- `docs/`, `schemas/`
- Kit scripts and tests added by DatUub under `assets/fairbench-kit/`:
  - `scripts/pack_official.ps1`, `scripts/pc_info.ps1`
  - `tests/test_families.ps1`, `tests/test_g3.ps1`

### 2. Upstream FairBench kit material by ERROR890 (`GPL-3.0-only`)

Copyright (C) 2026 ERROR890

Origin: commits authored by `ERROR890` (`rick`) in
[ScikuVRC/luna-benchmark-studio](https://github.com/ScikuVRC/luna-benchmark-studio),
covered by `GPL-3.0-only` per that repository's
[`COPYRIGHT.md`](https://github.com/ScikuVRC/luna-benchmark-studio/blob/main/COPYRIGHT.md)
(commit `7a8b35a`). Modifications made in this repository are Copyright (C) 2026
DatUub and recorded in git history.

- `assets/fairbench-kit/audit_gates.ps1` (modified)
- `assets/fairbench-kit/collect_telemetry.ps1` (modified)
- `assets/fairbench-kit/run_fairbench.ps1` (modified)
- `assets/fairbench-kit/config/series_s.json` (modified; embedded into `workbench-core` via `include_str!`)
- `assets/fairbench-kit/config/series_x.json` (modified; embedded into `workbench-core` via `include_str!`)
- `assets/fairbench-kit/director/build.ps1` (modified)
- `assets/fairbench-kit/director/src/lib.rs` (modified)
- `assets/fairbench-kit/director/schema/ipc_schema.json` (modified)
- `assets/fairbench-kit/director/README.md`
- `assets/fairbench-kit/timelines/pass0_prologue_spline.json`
- `assets/fairbench-kit/timelines/pass1_save1_spline.json`
- `assets/fairbench-kit/timelines/pass2_save2_spline.json`
- `assets/fairbench-kit/timelines/pass3_city_spline.json`
- `assets/fairbench-kit/tools/fairbench_director.dll` (prebuilt from `director/src/lib.rs`)
- `assets/fairbench-kit/README.md` (modified)
- `assets/fairbench-kit/.gitignore` (modified)

Because `crates/workbench-core/src/parity_preset.rs` embeds `config/series_s.json`
and `config/series_x.json` via `include_str!`, the `workbench-core`,
`workbench-cli`, and `workbench-ui` crate manifests declare `GPL-3.0-only` for
their combined outputs. The four standalone library crates (`activity-core`,
`hw-probe`, `parity-auditor`, `scene-runner`) remain `GPL-3.0-or-later`.

### 3. Historical `ScikuVRC/luna-benchmark-studio` origin

This repository's git history descends from
[ScikuVRC/luna-benchmark-studio](https://github.com/ScikuVRC/luna-benchmark-studio)
(created by **ScikuVRC**, with historical contributions by **ERROR890**,
**Armando / SadSaltySnake**, **BZRK**, and **DatUub**). The original Python
application and artwork were removed in commit `2f74ce5` when replacing the
client with pure Rust; per `ScikuVRC/luna-benchmark-studio`'s `COPYRIGHT.md`,
non-ERROR890 material in historical commits stays under its respective authors'
copyright and terms.

### 4. Third-party assets and external tools

- **Intel PresentMon 2.6.1** (`assets/fairbench-kit/tools/PresentMon.exe`) — MIT License, Copyright (C) 2017-2024 Intel Corporation (`assets/fairbench-kit/tools/PresentMon.LICENSE.txt`).
- **Embedded fonts** (`assets/fonts/{urbanist,questrial,numans}/`) — SIL Open Font License 1.1 (`OFL.txt` kept with each font).
- **Game-save fixtures** (`assets/fairbench-kit/saves/`) — carried over from `ScikuVRC/luna-benchmark-studio`; game data terms apply regardless of this repository's software license.
- **Rust crate dependencies** — inventoried in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
- **VIrage** (`https://github.com/VIrage-bench/VIrage`, `GPL-3.0-or-later`) — `crates/scene-runner/src/virage_native.rs` ports track-CSV, flight-recording, and DLL-injection runner logic from VIrage v0.7.3 (`GPL-3.0-or-later`). The `virage.dll` / `virage.exe` binaries and NativeDB address data (`CC BY 4.0`) remain external opt-in downloads and are not bundled or redistributed.
- **Other external opt-in tools** (not bundled or redistributed): **Microsoft D3D12 Agility SDK 1.620.2** and **SDL3 3.4.22** (Zlib License).
