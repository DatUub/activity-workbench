//! parity-auditor (Module 2, MIT): 1:1 Series S/X settings enforcement,
//! all 7 named `GateCounterParser`s (G2 always `HOLD`), receipt classification,
//! and dirty-parity immediate-abort solid `.7z` packaging.

pub mod dirty_pack;
pub mod enforcer;
pub mod parsers;
pub mod profiles;
pub mod receipt;

pub use dirty_pack::{pack_dirty_parity_7z, DirtyPackResult, ParityError};
pub use enforcer::{
    audit_parity, extract_settings_from_run_json, parse_readback_line, write_ini_overrides,
    write_toml_overrides, AuditInput,
};
pub use parsers::{parser_for_family, GateCounterParser, ParserInput};
pub use profiles::ConsoleParityProfile;
pub use receipt::{classify_missing_artifacts, format_receipt_markdown, ArtifactAbsenceCause};
