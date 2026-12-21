# activity-workbench-cli

Scrubber, draft queue, and opt-in client (see the `//!` doc comment in
`src/main.rs` for the full subcommand list).

## Freecam flight (`flight`)

```sh
activity-workbench-cli flight --exe <port.exe> --game-exe <game.exe> --console S|X|BOTH [--track <name|path>] [--fps-cap <1..1000>] [--skip-warmup] [--warm-cache] [--run-code <AV-...>] [--home <dir>] [--download-tools] [--dry-run]
```

Runs a 2-pass VIrage `v0.7.3` Freecam benchmark (Pass 1 Warmup -> Pass 2 Measured) via the native Rust `virage.dll` runner (no `virage.exe`, no Idle CPU / background load wait, no PresentMon/admin requirement). Exports a scrubbed `freecam_<build>_series-<s|x>.zip` (`protocol: "virage-freecam-2pass"`).

## Draft ZIP upload (`draft send-zip`)

```sh
activity-workbench-cli draft send-zip <zip> --code AV-... [--console S|X] [--crashed]
```

Uploads a scrubbed Freecam (or legacy FairBench) result ZIP as `multipart/form-data` to `POST /api/v1/drafts/zip` (Bearer token from settings). Requires `connect_activity` (and a pairing token) in settings; with the opt-in off no socket is opened.
