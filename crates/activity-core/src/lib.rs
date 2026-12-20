// SPDX-License-Identifier: GPL-3.0-or-later
//! activity-core: pure portable Rust domain crate shared by actiVIty Workbench
//! and actiVIty Tester Bot.
//!
//! Contains zero Discord, SQL, HTTP client, GUI, or Windows-only dependencies.

pub mod archive7z;
pub mod build_pin;
pub mod coverage;
pub mod gate_receipt;
pub mod hardware;
pub mod mod_manifest;
pub mod port_manifest;
pub mod scoring;
pub mod scrub;
pub mod telemetry;
pub mod transcript;

pub use coverage::{
    compute_build_coverage, default_bonus_slots, effective_primary_oses, effective_primary_vendors,
    format_coverage_line, gate_penalty, open_consoles_for_setup, setup_needed_for_console,
    ActiveClaimRecord, BonusSlotProgress, BuildCoverageSpec, BuildCoverageSummary, ConsoleProgress,
    CountingTestRecord, TesterProfileSummary,
};
pub use gate_receipt::{
    decode_gate_receipt, display_status, GateEntryView, GateParityV1, GateReceipt,
    GateReceiptEntryV1, GateReceiptGatesV1, GateReceiptV1, GATE_MANUAL_REVIEW_NOTE,
    GATE_RECEIPT_SCHEMA, GATE_RECEIPT_SCHEMA_VERSION, MANUAL_REVIEW_NOTE,
};
pub use build_pin::{
    is_valid_http_url, BuildPin, BuildPinError, SaveMigrationState,
};
pub use mod_manifest::{
    compute_mod_manifest_fingerprint, is_valid_mod_id, is_valid_sha256_hex, load_mod_manifest_file,
    normalize_sha256_hex, ModFrameworkRequirement, ModManifest, ModManifestError,
};
pub use hardware::{
    classify_hw_mismatch, detect_hardware_mismatch, expand_console_list, infer_gpu_vendor,
    normalize_gpu, normalize_os, normalize_tier, vendor_from_pci_id, HardwareMismatchVerdict,
};
pub use port_manifest::{
    compare_port_settings, compute_port_fingerprint, from_environment, load_port_manifest_file,
    parse_port_manifest_bytes, virage_known_port_stem, PortCompareOutcome, PortManifestError,
    PortSettings, PortSettingsSource,
};
pub use scrub::{
    pack_solid_7z_from_entries, scan_7z_bytes, scan_payload_for_pii, scrub_7z_bytes, scrub_pc_info,
    scrub_payload, scrub_text, scrub_zip_bytes, validate_archive_entry_path,
};
pub use telemetry::{
    DirtyParityManifest, DraftRequest, FrameStats, GateEvidence, GpuAdapterInfo, HwProbeSnapshot,
    LossyShortcut, MothercoreRtEquivalence, ParityDiffItem, ParityReceipt, PassStats, Payload,
    PcInfo, MOTHERCORE_RT_EQUIVALENCE_SCHEMA,
};
pub use transcript::{parse_tester_transcript, ParsedTesterTranscript};
