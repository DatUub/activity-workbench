// SPDX-License-Identifier: GPL-3.0-or-later
//! parity-auditor (Module 2): 1:1 Series S/X settings enforcement,
//! all 7 named `GateCounterParser`s (G2 always `HOLD`), receipt classification,
//! and dirty-parity immediate-abort solid `.7z` packaging.

pub mod dirty_pack;
pub mod enforcer;
pub mod mod_contamination;
pub mod parsers;
pub mod profiles;
pub mod receipt;

pub use dirty_pack::{pack_dirty_parity_7z, DirtyPackResult, ParityError};
pub use enforcer::{
    audit_parity, extract_settings_from_run_json, parse_readback_line, write_ini_overrides,
    write_toml_overrides, AuditInput,
};
pub use mod_contamination::{
    check_declared_hashes, check_declared_mod_files, findings_from_scan_evidence,
    mod_contamination_to_lossy_shortcuts, sha256_hex, ModContaminationFinding,
    ModContaminationKind, ModContaminationSeverity, ModScanEvidence,
};
pub use parsers::{parser_for_family, GateCounterParser, ParserInput};
pub use profiles::ConsoleParityProfile;
pub use receipt::{classify_missing_artifacts, format_receipt_markdown, ArtifactAbsenceCause};
