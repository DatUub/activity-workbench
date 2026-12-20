// SPDX-License-Identifier: GPL-3.0-or-later
//! workbench-core: desktop client/drafts/claims/settings layer over shared
//! `activity-core` domain modules.

pub use activity_core::{
    archive7z, coverage, gate_receipt, hardware, port_manifest, scoring, scrub, telemetry,
    transcript,
};

pub mod claims;
pub mod client;
pub mod drafts;
pub mod runs;
pub mod settings;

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
