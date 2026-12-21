// SPDX-License-Identifier: GPL-3.0-or-later
//! scene-runner (Module 1): cross-family scene and camera runner wrapping
//! external GPL-3.0 `VIrage` (`dev-v1`) across the process boundary.

pub mod adapter;
pub mod families;
pub mod launch_verify;
pub mod mod_scan;
pub mod presentmon;
pub mod process_tree;
pub mod virage072;
pub mod virage_native;
pub mod virage_proc;

pub use adapter::{
    clean_inherited_env, detect_family, detect_family_with_probe, is_gui_launcher_exe,
    probe_port_binary, probe_port_binary_bytes, AttachStrategy, BenchFlightSliceSummary,
    BootVerdict, ConsoleProfile, FamilyAdapter, FocusSample, IssueSeverity, LaunchPlan,
    ModScanReport, PortBinaryProbe, PortFamily, PreFlightIssue, RunContext, RunOutcome, RunPhase,
    RunnerError, ShutdownReport,
};
pub use families::adapter_for_family;
pub use launch_verify::{
    declared_from_supplied, discover_mod_manifests, evaluate_build_pin,
    evaluate_declared_mod_manifests, sha256_file, verify_build_pin,
    verify_declared_mod_manifests, BuildPinVerification, BuildPinVerificationStatus,
    DeclaredModManifest, ModManifestMismatch, ModManifestVerification,
};
pub use mod_scan::{scan_mods_read_only, scan_mods_with_manifests};
pub use presentmon::{build_presentmon_args, parse_presentmon_csv, MetricSummary, PresentMonCapture};
pub use process_tree::{
    check_stray_processes, child_pids_of, compute_effective_fg_ratio, filter_stray_names,
    sample_foreground, write_xel_stop_file,
};
pub use virage072::{
    build_virage072_command, build_virage_command, convert_virage072_run, convert_virage_run,
    parse_virage072_frames_csv, parse_virage072_run_dir, parse_virage072_run_json,
    virage_0_7_2_pin, virage_0_7_3_pin, ScoredEnvelope, Virage072BuildError, Virage072Command,
    Virage072CommandSpec, Virage072ConvertError, Virage072Failure, Virage072FramesSummary,
    Virage072ParseError, Virage072Pass, Virage072Run, Virage072Status, VIRAGE072_ENGINE,
    VIRAGE072_PINNED_VERSION, VIRAGE072_SOURCE, VIRAGE073_PINNED_VERSION, VIRAGE073_SOURCE,
    VIRAGE_0_7_2_DLL_REL_PATH, VIRAGE_0_7_2_DLL_SHA256, VIRAGE_0_7_2_PIN,
    VIRAGE_0_7_2_RELEASE_COMMIT, VIRAGE_0_7_2_RUNNER_EXE_NAME, VIRAGE_0_7_2_RUNNER_SHA256,
    VIRAGE_0_7_2_TRACK_FILE_SHA256, VIRAGE_0_7_2_TRACK_SHA256, VIRAGE_0_7_2_ZIP_NAME,
    VIRAGE_0_7_2_ZIP_SHA256, VIRAGE_0_7_3_DLL_REL_PATH, VIRAGE_0_7_3_DLL_SHA256,
    VIRAGE_0_7_3_MANIFEST_SHA256, VIRAGE_0_7_3_PIN, VIRAGE_0_7_3_RELEASE_COMMIT,
    VIRAGE_0_7_3_RUNNER_EXE_NAME, VIRAGE_0_7_3_RUNNER_SHA256, VIRAGE_0_7_3_TRACK_FILE_SHA256,
    VIRAGE_0_7_3_TRACK_SHA256, VIRAGE_0_7_3_ZIP_NAME, VIRAGE_0_7_3_ZIP_SHA256,
};
pub use virage_native::{
    build_universal_port_command, build_universal_port_command_with_caps, parse_virage_track,
    probe_port_cli_caps, reference_track_matches_pin, resolve_track_path,
    run_native_virage_flight, NativeVirageConfig, NativeVirageOutcome, PortCliCaps, TrackPass,
};
pub use virage_proc::{
    build_virage_env, clear_stale_marker, invoke_verify, log_byte_offset,
    parse_benchflight_slice, parse_virage_run_json, prepare_xel_profile, slice_benchflight_log,
    VerifyOutput, ViragePin, ViragePinError, VirageRunSummary,
};
