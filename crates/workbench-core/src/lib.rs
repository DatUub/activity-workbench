//! workbench-core: pure-Rust core for the actiVIty Workbench fork of
//! LUNA Benchmark Studio.

pub mod archive7z;
pub mod claims;
pub mod client;
pub mod drafts;
pub mod scrub;
pub mod settings;
pub mod telemetry;

pub use claims::{
    expand_assignment, expand_assignments, normalize_draft_console, scan_file_malware, verify_sha256, RunSpec,
};
pub use client::{ActivityClient, Assignment, ClientError};
pub use drafts::{build_draft, Draft, DraftQueue, DraftStatus};
pub use scrub::{
    pack_solid_7z_from_entries, scan_7z_bytes, scan_payload_for_pii, scrub_7z_bytes, scrub_pc_info,
    scrub_payload, scrub_text, scrub_zip_bytes, validate_archive_entry_path,
};
pub use settings::Settings;
pub use telemetry::{DraftRequest, PcInfo, Payload};
