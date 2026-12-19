# activity-workbench-cli

Scrubber, draft queue, and opt-in client (see the `//!` doc comment in
`src/main.rs` for the full subcommand list).

## Draft ZIP upload (`draft send-zip`)

```sh
activity-workbench-cli draft send-zip <zip> --code AV-... [--console S|X] [--crashed]
```

Uploads the raw ZIP as `multipart/form-data` to the configured
`POST /api/v1/drafts/zip` (Bearer token from settings): a `zip` file
part with the original filename, a `run_code` text field, and optional
`console` / `crashed` text fields, which are omitted when unset so the
bot can derive them from the ZIP contents. FairBench result ZIPs (the
`FAIRBENCH_ZIP=<path>` line printed by `run_fairbench.ps1`) carry no run
code inside, so `--code` is required for them; official kit ZIPs carry
`run-info.json`. The status code and response body are printed. Like
`draft send`, this requires `connect_activity` (and a pairing token) in
settings; with the opt-in off no socket is opened.

Known tester-bot dependency (Lane H, 2026-12-19): FairBench ZIPs since
kit commit `360f1d1` carry a top-level `build-info.json`, which the
bot's `drafts_zip` detection currently treats as official-kit layout,
so a raw FairBench ZIP may be rejected (`400 missing_run_code` /
`missing_pc_info`) until the proposed manifest-first bot fix lands.
`send-zip` is correct against the intended contract once that fix
lands. The GUI auto-send path is unaffected: it builds a scrubbed draft
and sends it as JSON to `POST /luna/drafts` (`build_draft` +
`send_draft` in `workbench-core`).

## FairBench finish auto-fill (GUI)

When a FairBench run finishes, the GUI scans the runner output for a
`FAIRBENCH_ZIP=` line and fills the draft builder `input_path` with
that ZIP, `console` from the run profile (`series-s` → `S`,
`series-x` → `X`), and `run_code` from the loaded/active assignment
when one is loaded. With `auto_send_runs` OFF that is all that happens.
With it ON, a run code present, and the network guard satisfied
(`connect_activity` + transparency accepted), the GUI builds the
scrubbed draft from the ZIP and sends it over the JSON draft route. If
the network guard refuses, the draft is still built and left `pending`
in the local queue; on any build/send failure the ZIP path stays filled
in the builder and the error is toasted.
