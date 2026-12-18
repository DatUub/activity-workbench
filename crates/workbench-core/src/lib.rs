//! workbench-core: pure-Rust core for the actiVIty Workbench fork of
//! LUNA Benchmark Studio.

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
    scan_payload_for_pii, scrub_pc_info, scrub_payload, scrub_text, scrub_zip_bytes,
};
pub use settings::Settings;
pub use telemetry::{DraftRequest, PcInfo, Payload};
