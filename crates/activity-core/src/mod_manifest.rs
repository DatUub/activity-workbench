// SPDX-License-Identifier: GPL-3.0-or-later
//! Clean-room parser, validator, and fingerprinter for a Keystone-style
//! `mod.json` declaration.
//!
//! The schema is spec-inspired only. No Keystone code is used or copied.
//! A manifest declares one mod: its `id`, `version`, the `framework` it
//! needs, the game `builds` it targets, its `entry` point, a pinned
//! `sha256` of the entry file, and a `needs` feature list. Unknown fields
//! are ignored so newer manifests stay readable by older builds.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;

pub const MAX_MOD_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_MOD_BUILDS: usize = 64;
pub const MAX_MOD_NEEDS: usize = 64;
pub const MAX_MOD_ID_CHARS: usize = 64;
pub const MAX_MOD_VERSION_CHARS: usize = 64;
pub const MAX_MOD_ENTRY_CHARS: usize = 256;
pub const MOD_MANIFEST_FINGERPRINT_DOMAIN: &str = "activity.mod_manifest.v1\n";
pub const MOD_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Framework a mod declares it depends on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModFrameworkRequirement {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModManifestError {
    TooLarge { size: usize, max: usize },
    SymlinkOrNonRegularFile,
    Io(String),
    InvalidJson(String),
    UnsupportedSchemaVersion(Option<u64>),
    MissingId,
    InvalidId(String),
    MissingVersion,
    InvalidVersion(String),
    MissingFramework,
    InvalidFramework(String),
    InvalidBuilds(String),
    MissingEntry,
    InvalidEntry(String),
    MissingSha256,
    InvalidSha256(String),
    InvalidNeeds(String),
}

impl std::fmt::Display for ModManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { size, max } => {
                write!(f, "mod.json exceeds {max} bytes (got {size})")
            }
            Self::SymlinkOrNonRegularFile => {
                write!(f, "mod.json must be a regular file (symlinks are rejected)")
            }
            Self::Io(e) => write!(f, "mod.json I/O error: {e}"),
            Self::InvalidJson(e) => write!(f, "mod.json invalid JSON: {e}"),
            Self::UnsupportedSchemaVersion(v) => {
                write!(f, "mod.json unsupported schema_version: {v:?} (expected 1)")
            }
            Self::MissingId => write!(f, "mod.json missing non-empty 'id' string"),
            Self::InvalidId(v) => write!(f, "mod.json invalid 'id': {v:?}"),
            Self::MissingVersion => write!(f, "mod.json missing non-empty 'version' string"),
            Self::InvalidVersion(v) => write!(f, "mod.json invalid 'version': {v:?}"),
            Self::MissingFramework => {
                write!(f, "mod.json missing 'framework' with a non-empty name")
            }
            Self::InvalidFramework(v) => write!(f, "mod.json invalid 'framework': {v}"),
            Self::InvalidBuilds(v) => write!(f, "mod.json invalid 'builds': {v}"),
            Self::MissingEntry => write!(f, "mod.json missing non-empty 'entry' string"),
            Self::InvalidEntry(v) => write!(f, "mod.json invalid 'entry': {v:?}"),
            Self::MissingSha256 => write!(f, "mod.json missing 'sha256' pin"),
            Self::InvalidSha256(v) => {
                write!(f, "mod.json 'sha256' must be 64 hex chars (got {v:?})")
            }
            Self::InvalidNeeds(v) => write!(f, "mod.json invalid 'needs': {v}"),
        }
    }
}

impl std::error::Error for ModManifestError {}

/// One declared mod from a `mod.json` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub framework: ModFrameworkRequirement,
    #[serde(default)]
    pub builds: Vec<String>,
    pub entry: String,
    pub sha256: String,
    #[serde(default)]
    pub needs: Vec<String>,
}

fn default_schema_version() -> u32 {
    MOD_MANIFEST_SCHEMA_VERSION
}

impl ModManifest {
    /// Feature list alias. `needs` and `features` are the same list.
    pub fn features(&self) -> &[String] {
        &self.needs
    }

    /// Validate every field, including the sha256 hex shape.
    pub fn validate(&self) -> Result<(), ModManifestError> {
        if self.schema_version != MOD_MANIFEST_SCHEMA_VERSION {
            return Err(ModManifestError::UnsupportedSchemaVersion(Some(u64::from(
                self.schema_version,
            ))));
        }
        let id = self.id.trim();
        if id.is_empty() {
            return Err(ModManifestError::MissingId);
        }
        if !is_valid_mod_id(id) {
            return Err(ModManifestError::InvalidId(self.id.clone()));
        }
        let version = self.version.trim();
        if version.is_empty() {
            return Err(ModManifestError::MissingVersion);
        }
        if !is_tolerated_version_string(version) {
            return Err(ModManifestError::InvalidVersion(self.version.clone()));
        }
        let framework_name = self.framework.name.trim();
        if framework_name.is_empty() {
            return Err(ModManifestError::MissingFramework);
        }
        if framework_name.chars().count() > MAX_MOD_VERSION_CHARS
            || has_forbidden_chars(framework_name)
        {
            return Err(ModManifestError::InvalidFramework(format!(
                "bad framework name {framework_name:?}"
            )));
        }
        if let Some(req) = self.framework.version.as_deref() {
            let req = req.trim();
            if req.is_empty() || !is_tolerated_version_string(req) {
                return Err(ModManifestError::InvalidFramework(format!(
                    "bad framework version requirement {req:?}"
                )));
            }
        }
        if self.builds.len() > MAX_MOD_BUILDS {
            return Err(ModManifestError::InvalidBuilds(
                "too many entries".to_string(),
            ));
        }
        for build in &self.builds {
            let build = build.trim();
            if build.is_empty() || !is_tolerated_version_string(build) {
                return Err(ModManifestError::InvalidBuilds(format!(
                    "bad build entry {build:?}"
                )));
            }
        }
        let entry = self.entry.trim();
        if entry.is_empty() {
            return Err(ModManifestError::MissingEntry);
        }
        if !is_valid_entry(entry) {
            return Err(ModManifestError::InvalidEntry(self.entry.clone()));
        }
        let sha = self.sha256.trim();
        if sha.is_empty() {
            return Err(ModManifestError::MissingSha256);
        }
        if !is_valid_sha256_hex(sha) {
            return Err(ModManifestError::InvalidSha256(self.sha256.clone()));
        }
        if self.needs.len() > MAX_MOD_NEEDS {
            return Err(ModManifestError::InvalidNeeds(
                "too many entries".to_string(),
            ));
        }
        for need in &self.needs {
            let need = need.trim();
            if need.is_empty()
                || need.chars().count() > MAX_MOD_VERSION_CHARS
                || has_forbidden_chars(need)
            {
                return Err(ModManifestError::InvalidNeeds(format!(
                    "bad needs entry {need:?}"
                )));
            }
        }
        Ok(())
    }

    /// Deterministic canonical JSON. Builds and needs are sorted and
    /// deduplicated, the sha256 pin is lowercased, and the framework
    /// version is omitted when absent. Two manifests with the same
    /// meaning produce byte-identical canonical text.
    pub fn canonical_json(&self) -> String {
        let mut builds: Vec<&str> = self.builds.iter().map(|b| b.trim()).collect();
        builds.sort_unstable();
        builds.dedup();
        let mut needs: Vec<&str> = self.needs.iter().map(|n| n.trim()).collect();
        needs.sort_unstable();
        needs.dedup();
        let mut framework = serde_json::Map::new();
        framework.insert("name".to_string(), json!(self.framework.name.trim()));
        if let Some(req) = self.framework.version.as_deref() {
            let req = req.trim();
            if !req.is_empty() {
                framework.insert("version".to_string(), json!(req));
            }
        }
        let value = json!({
            "builds": builds,
            "entry": self.entry.trim(),
            "framework": Value::Object(framework),
            "id": self.id.trim(),
            "needs": needs,
            "schema_version": self.schema_version,
            "sha256": self.sha256.trim().to_ascii_lowercase(),
            "version": self.version.trim(),
        });
        value.to_string()
    }

    /// SHA-256 fingerprint over the canonical JSON, as 64 lowercase hex.
    pub fn fingerprint(&self) -> String {
        compute_mod_manifest_fingerprint(self)
    }
}

/// Compute the SHA-256 fingerprint of a manifest canonical form.
pub fn compute_mod_manifest_fingerprint(manifest: &ModManifest) -> String {
    let mut text = String::from(MOD_MANIFEST_FINGERPRINT_DOMAIN);
    text.push_str(&manifest.canonical_json());
    text.push('\n');
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// True when `value` is exactly 64 ASCII hex chars. Uppercase is accepted.
pub fn is_valid_sha256_hex(value: &str) -> bool {
    let value = value.trim();
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Normalize a sha256 pin to lowercase, when it has the valid hex shape.
pub fn normalize_sha256_hex(value: &str) -> Option<String> {
    if is_valid_sha256_hex(value) {
        Some(value.trim().to_ascii_lowercase())
    } else {
        None
    }
}

fn has_forbidden_chars(value: &str) -> bool {
    value.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Mod id shape: `[A-Za-z0-9_.-]{1,64}` with no path separators.
pub fn is_valid_mod_id(id: &str) -> bool {
    let len = id.chars().count();
    (1..=MAX_MOD_ID_CHARS).contains(&len)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// Version strings are tolerated, not strictly parsed. Any non-empty
/// value up to 64 chars without whitespace or control chars is accepted,
/// so `0.4.4`, `1.0.2.1`, `v2`, and requirement strings such as
/// `>=0.4.0` all pass.
pub fn is_tolerated_version_string(value: &str) -> bool {
    let len = value.chars().count();
    (1..=MAX_MOD_VERSION_CHARS).contains(&len) && !has_forbidden_chars(value)
}

/// Entry shape: a relative path with no `..` segment, no drive prefix,
/// no leading separator, and no URL scheme.
pub fn is_valid_entry(entry: &str) -> bool {
    if entry.is_empty() || entry.chars().count() > MAX_MOD_ENTRY_CHARS {
        return false;
    }
    if has_forbidden_chars(entry) || entry.contains("://") {
        return false;
    }
    let bytes = entry.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    if entry.starts_with('/') || entry.starts_with('\\') {
        return false;
    }
    !entry
        .split(['/', '\\'])
        .any(|segment| segment == ".." || segment.is_empty())
}

fn clean_string_list(
    value: Option<&Value>,
    field: &str,
    max_entries: usize,
) -> Result<Vec<String>, ModManifestError> {
    let mut out = BTreeSet::new();
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let arr = value.as_array().ok_or_else(|| match field {
        "builds" => ModManifestError::InvalidBuilds("must be an array of strings".to_string()),
        _ => ModManifestError::InvalidNeeds("must be an array of strings".to_string()),
    })?;
    if arr.len() > max_entries {
        return Err(match field {
            "builds" => ModManifestError::InvalidBuilds("too many entries".to_string()),
            _ => ModManifestError::InvalidNeeds("too many entries".to_string()),
        });
    }
    for item in arr {
        let Some(text) = item.as_str() else {
            return Err(match field {
                "builds" => ModManifestError::InvalidBuilds("entries must be strings".to_string()),
                _ => ModManifestError::InvalidNeeds("entries must be strings".to_string()),
            });
        };
        let text = text.trim();
        if text.is_empty() {
            return Err(match field {
                "builds" => ModManifestError::InvalidBuilds("empty entry".to_string()),
                _ => ModManifestError::InvalidNeeds("empty entry".to_string()),
            });
        }
        out.insert(text.to_string());
    }
    Ok(out.into_iter().collect())
}

fn parse_framework(value: Option<&Value>) -> Result<ModFrameworkRequirement, ModManifestError> {
    let Some(value) = value else {
        return Err(ModManifestError::MissingFramework);
    };
    match value {
        Value::String(name) => {
            let name = name.trim();
            if name.is_empty() {
                return Err(ModManifestError::MissingFramework);
            }
            Ok(ModFrameworkRequirement {
                name: name.to_string(),
                version: None,
            })
        }
        Value::Object(obj) => {
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or(ModManifestError::MissingFramework)?;
            let version = obj
                .get("version")
                .or_else(|| obj.get("version_requirement"))
                .or_else(|| obj.get("requirement"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            Ok(ModFrameworkRequirement {
                name: name.to_string(),
                version,
            })
        }
        _ => Err(ModManifestError::InvalidFramework(
            "must be a string or an object".to_string(),
        )),
    }
}

fn opt_string<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Parse a `mod.json` byte slice. `schema_version` may be absent, and is
/// treated as 1. When present it must be 1.
pub fn parse_mod_manifest_bytes(bytes: &[u8]) -> Result<ModManifest, ModManifestError> {
    if bytes.len() > MAX_MOD_MANIFEST_BYTES {
        return Err(ModManifestError::TooLarge {
            size: bytes.len(),
            max: MAX_MOD_MANIFEST_BYTES,
        });
    }
    let root: Value =
        serde_json::from_slice(bytes).map_err(|e| ModManifestError::InvalidJson(e.to_string()))?;
    let obj = root
        .as_object()
        .ok_or_else(|| ModManifestError::InvalidJson("root must be an object".to_string()))?;

    let schema_version = match obj.get("schema_version") {
        None => MOD_MANIFEST_SCHEMA_VERSION,
        Some(Value::Number(n)) => match n.as_u64() {
            Some(1) => MOD_MANIFEST_SCHEMA_VERSION,
            other => return Err(ModManifestError::UnsupportedSchemaVersion(other)),
        },
        Some(_) => {
            return Err(ModManifestError::UnsupportedSchemaVersion(None));
        }
    };

    let id = opt_string(obj, &["id"]).ok_or(ModManifestError::MissingId)?;
    if !is_valid_mod_id(id) {
        return Err(ModManifestError::InvalidId(id.to_string()));
    }

    let version = opt_string(obj, &["version"]).ok_or(ModManifestError::MissingVersion)?;
    if !is_tolerated_version_string(version) {
        return Err(ModManifestError::InvalidVersion(version.to_string()));
    }

    let framework = parse_framework(obj.get("framework"))?;

    let builds = clean_string_list(obj.get("builds"), "builds", MAX_MOD_BUILDS)?;
    for build in &builds {
        if !is_tolerated_version_string(build) {
            return Err(ModManifestError::InvalidBuilds(format!(
                "bad build entry {build:?}"
            )));
        }
    }

    let entry = opt_string(obj, &["entry", "entry_point"]).ok_or(ModManifestError::MissingEntry)?;
    if !is_valid_entry(entry) {
        return Err(ModManifestError::InvalidEntry(entry.to_string()));
    }

    let sha_raw = opt_string(obj, &["sha256", "sha-256"]).ok_or(ModManifestError::MissingSha256)?;
    let sha256 = normalize_sha256_hex(sha_raw)
        .ok_or_else(|| ModManifestError::InvalidSha256(sha_raw.to_string()))?;

    let mut needs = clean_string_list(obj.get("needs"), "needs", MAX_MOD_NEEDS)?;
    let features = clean_string_list(obj.get("features"), "needs", MAX_MOD_NEEDS)?;
    if !features.is_empty() {
        let merged: BTreeSet<String> = needs.into_iter().chain(features).collect();
        needs = merged.into_iter().collect();
    }

    let manifest = ModManifest {
        schema_version,
        id: id.to_string(),
        version: version.to_string(),
        framework,
        builds,
        entry: entry.to_string(),
        sha256,
        needs,
    };
    manifest.validate()?;
    Ok(manifest)
}

/// Load `mod.json` from disk, rejecting symlinks and files over 64 KiB.
pub fn load_mod_manifest_file(path: &Path) -> Result<ModManifest, ModManifestError> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| ModManifestError::Io(e.to_string()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(ModManifestError::SymlinkOrNonRegularFile);
    }
    if meta.len() as usize > MAX_MOD_MANIFEST_BYTES {
        return Err(ModManifestError::TooLarge {
            size: meta.len() as usize,
            max: MAX_MOD_MANIFEST_BYTES,
        });
    }
    let bytes = std::fs::read(path).map_err(|e| ModManifestError::Io(e.to_string()))?;
    parse_mod_manifest_bytes(&bytes)
}
