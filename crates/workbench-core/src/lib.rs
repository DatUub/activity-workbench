// SPDX-License-Identifier: GPL-3.0-or-later
//! workbench-core: desktop client/drafts/claims/settings layer over shared
//! `activity-core` domain modules.

pub use activity_core::{
    archive7z, coverage, gate_receipt, hardware, port_manifest, scoring, scrub, telemetry,
    transcript,
};

pub mod build_fetch;
pub mod claims;
pub mod client;
pub mod drafts;
pub mod fairbench_audit;
mod kit_result;
pub mod flight;
pub mod parity_preset;
pub mod runtime;
pub mod runs;
pub mod settings;
pub mod updates;
pub mod win_paths;

pub use build_fetch::{
    build_dir_for, build_slug, build_target_for_spec, detect_build_system, fetch_site_builds,
    parse_site_builds, parse_version_info, pick_best_exe, prepare_build, ready_exe_for_target,
    sanitize_slug, site_build_for_repo_url, site_build_label, BuildFetchError, BuildReadyMarker,
    BuildSystem, BuildTarget, CommandResult, CommandRunner, SiteBuild, SystemCommandRunner,
    SITE_BUILDS_URL,
};
pub use claims::{
    expand_assignment, expand_assignments, normalize_draft_console, scan_file_malware,
    verify_sha256, RunSpec,
};
pub use client::{build_draft_zip_multipart_body, ActivityClient, Assignment, ClientError, DraftZipResponse};
pub use drafts::{build_draft, Draft, DraftQueue, DraftStatus};
pub use scrub::{
    pack_solid_7z_from_entries, scan_7z_bytes, scan_payload_for_pii, scrub_7z_bytes, scrub_pc_info,
    scrub_payload, scrub_text, scrub_zip_bytes, validate_archive_entry_path,
};
pub use runs::{list_gate_runs, load_gate_run, GateRunListing, LoadedGateRun};
pub use settings::Settings;
pub use telemetry::{DraftRequest, Payload, PcInfo};
pub use updates::{
    fetch_latest_release, fetch_latest_release_from, is_newer_version, launch_staged_update,
    parse_latest_release_json, parse_sha256sums_for_file, stage_in_place_update,
    validate_official_release_asset_url, ReleaseInfo, StagedUpdate,
    GITHUB_LATEST_RELEASE_URL, GITHUB_RELEASE_DOWNLOAD_PREFIX, GITHUB_RELEASE_TAG_URL_BASE,
};
pub use win_paths::{windows_root_binary, windows_system32_binary};
