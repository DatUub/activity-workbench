// SPDX-License-Identifier: GPL-3.0-or-later
//! Clean-room parser and fingerprinter for `VIrage` `port.json`
//! (`schema_version = 1`) and `port_cfg#<12 hex>` settings fingerprints.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub const MAX_PORT_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_SETTINGS_ENTRIES: usize = 256;
pub const MAX_KEY_CHARS: usize = 64;
pub const MAX_VALUE_CHARS: usize = 64;
pub const FINGERPRINT_DOMAIN: &str = "virage.port_settings.v1\n";
pub const PORT_MISMATCH_LABEL: &str = "PORT SETTINGS MISMATCH";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortSettingsSource {
    Manifest,
    Environment,
    Unknown,
}

impl PortSettingsSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            PortSettingsSource::Manifest => "manifest",
            PortSettingsSource::Environment => "environment",
            PortSettingsSource::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortSettings {
    pub source: PortSettingsSource,
    pub port: Option<String>,
    pub version: Option<String>,
    pub commit: Option<String>,
    pub settings: BTreeMap<String, String>,
    pub info: BTreeMap<String, String>,
    pub fingerprint: Option<String>,
}

impl Default for PortSettings {
    fn default() -> Self {
        Self::unknown()
    }
}

impl PortSettings {
    pub fn unknown() -> Self {
        Self {
            source: PortSettingsSource::Unknown,
            port: None,
            version: None,
            commit: None,
            settings: BTreeMap::new(),
            info: BTreeMap::new(),
            fingerprint: None,
        }
    }

    pub fn recompute_fingerprint(&mut self) {
        self.fingerprint = if self.source == PortSettingsSource::Unknown {
            None
        } else {
            Some(compute_port_fingerprint(
                self.port.as_deref().unwrap_or(""),
                &self.settings,
            ))
        };
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortManifestError {
    TooLarge { size: usize, max: usize },
    SymlinkOrNonRegularFile,
    Io(String),
    InvalidJson(String),
    UnsupportedSchemaVersion(Option<u64>),
    MissingPort,
    InvalidSettingsObject,
}

impl std::fmt::Display for PortManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { size, max } => {
                write!(f, "port.json exceeds {max} bytes (got {size})")
            }
            Self::SymlinkOrNonRegularFile => {
                write!(f, "port.json must be a regular file (symlinks are rejected)")
            }
            Self::Io(e) => write!(f, "port.json I/O error: {e}"),
            Self::InvalidJson(e) => write!(f, "port.json invalid JSON: {e}"),
            Self::UnsupportedSchemaVersion(v) => {
                write!(f, "port.json unsupported schema_version: {v:?} (expected 1)")
            }
            Self::MissingPort => write!(f, "port.json missing non-empty 'port' string"),
            Self::InvalidSettingsObject => {
                write!(f, "port.json 'settings' must be a JSON object")
            }
        }
    }
}

impl std::error::Error for PortManifestError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PortCompareOutcome {
    ComparableSamePort,
    DifferentPorts {
        port_a: String,
        port_b: String,
    },
    SettingsMismatch {
        port: String,
        differing_keys: Vec<String>,
    },
    UnknownSource,
}

/// Compute `port_cfg#<12 lowercase hex>` matching `VIrage` wire format.
pub fn compute_port_fingerprint(port: &str, settings: &BTreeMap<String, String>) -> String {
    let mut text = format!("{FINGERPRINT_DOMAIN}port={port}\n");
    for (k, v) in settings {
        text.push_str(k);
        text.push('=');
        text.push_str(v);
        text.push('\n');
    }
    let digest = Sha256::digest(text.as_bytes());
    let hex_str = hex::encode(digest);
    format!("port_cfg#{}", &hex_str[..12])
}

/// Validate a manifest key: `[A-Za-z0-9_.-]{1,64}`.
pub fn is_valid_setting_key(key: &str) -> bool {
    let len = key.chars().count();
    len >= 1
        && len <= MAX_KEY_CHARS
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// Reject env/manifest keys that name paths, DLLs, mods, secrets, or identity fields.
pub fn is_blocked_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    for part in upper.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        if matches!(
            part,
            "DIR"
                | "DIRS"
                | "PATH"
                | "PATHS"
                | "FILE"
                | "FILES"
                | "ROOT"
                | "ROOTS"
                | "FOLDER"
                | "FOLDERS"
                | "LOG"
                | "LOGS"
                | "DLL"
                | "DLLS"
                | "MOD"
                | "MODS"
                | "KEY"
                | "KEYS"
                | "TOKEN"
                | "TOKENS"
                | "SECRET"
                | "SECRETS"
                | "PASSWORD"
                | "PASSWORDS"
                | "COOKIE"
                | "COOKIES"
                | "SESSION"
                | "SESSIONS"
                | "ACCOUNT"
                | "ACCOUNTS"
                | "EMAIL"
                | "EMAILS"
                | "LICENSE"
                | "LICENSES"
                | "PROFILE"
                | "PROFILES"
                | "HOME"
                | "HOST"
                | "HOSTS"
                | "HOSTNAME"
                | "PROXY"
                | "PROXIES"
                | "SAVE"
                | "SAVES"
                | "TARGET"
                | "TARGETS"
                | "PROCESS"
                | "PROCESSES"
                | "PID"
                | "PIDS"
                | "URL"
                | "URLS"
        ) {
            return true;
        }
        if part.starts_with("AUTH")
            || part.starts_with("USER")
            || part.starts_with("PASS")
            || part.starts_with("SECRET")
            || part.starts_with("TOKEN")
            || part.starts_with("CRED")
        {
            return true;
        }
    }
    false
}

/// Reject control chars, >64 chars, path-shaped values, emails, URLs, and `%VAR%`.
/// Preserves ratios such as `"21:9"`.
pub fn is_blocked_setting_value(value: &str) -> bool {
    if value.chars().count() > MAX_VALUE_CHARS {
        return true;
    }
    if value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return true;
    }
    if value.contains('\\')
        || value.contains('/')
        || value.contains('@')
        || value.contains("://")
        || value.starts_with('~')
    {
        return true;
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    if let Some(first) = value.find('%') {
        if value[first + 1..].contains('%') {
            return true;
        }
    }
    false
}

/// Map an executable filename or path to a `VIrage` known port stem.
/// Rejects `xeleration.exe` (only matches `xel`, `xel-*`, `xel_*`).
pub fn virage_known_port_stem(exe_name_or_path: &str) -> Option<&'static str> {
    let base = exe_name_or_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(exe_name_or_path);
    let stem = base
        .strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".EXE"))
        .unwrap_or(base)
        .to_ascii_lowercase();
    let matches_stem = |name: &str| {
        stem == name
            || stem.starts_with(&format!("{name}-"))
            || stem.starts_with(&format!("{name}_"))
    };
    if matches_stem("xel") {
        return Some("xel");
    }
    if matches_stem("xcl") {
        return Some("xcl");
    }
    if matches_stem("victory")
        || matches_stem("oceandrive")
        || matches_stem("ocean-drive")
        || matches_stem("vertex")
        || matches_stem("darner")
        || matches_stem("vividia")
        || matches_stem("revictory")
        || matches_stem("revive")
        || matches_stem("hyphen")
        || matches_stem("qfv")
        || matches_stem("victyx")
        || matches_stem("bogdy")
    {
        return Some("victory");
    }
    if matches_stem("kelvaroq") {
        return Some("kelvaroq");
    }
    if matches_stem("tequila") {
        return Some("tequila");
    }
    if matches_stem("mothercore") {
        return Some("mothercore");
    }
    if matches_stem("vodka") {
        return Some("vodka");
    }
    if matches_stem("jaxe") {
        return Some("jaxe");
    }
    if matches_stem("vesper") {
        return Some("vesper");
    }
    if matches_stem("mandy") || matches_stem("leonida") {
        return Some("mandy");
    }
    if matches_stem("sixmoon") {
        return Some("sixmoon");
    }
    if matches_stem("clancy") {
        return Some("clancy");
    }
    if matches_stem("dagorhir") {
        return Some("dagorhir");
    }
    if matches_stem("funk") {
        return Some("funk");
    }
    if matches_stem("shadder") {
        return Some("shadder");
    }
    if matches_stem("kaixabank") {
        return Some("kaixabank");
    }
    if matches_stem("cnf") {
        return Some("cnf");
    }
    if matches_stem("vibox") {
        return Some("vibox");
    }
    if matches_stem("legend") {
        return Some("legend");
    }
    if matches_stem("minixs") {
        return Some("minixs");
    }
    if matches_stem("larp")
        || matches_stem("larpcity")
        || matches_stem("larpception")
        || matches_stem("larpneo")
        || matches_stem("oreo")
        || matches_stem("aura")
        || matches_stem("luna")
        || matches_stem("mythical")
        || matches_stem("gimzzy")
        || matches_stem("dilih")
        || matches_stem("whiplash")
        || matches_stem("bandaid")
        || matches_stem("valkyrie")
        || matches_stem("vicious")
        || matches_stem("leila")
        || matches_stem("miranda")
        || matches_stem("echidna")
        || matches_stem("foxhound")
    {
        return Some("larp");
    }
    None
}

/// Accepted environment prefixes for a known port stem.
pub fn env_prefixes_for_port(port: &str) -> &'static [&'static str] {
    match port.to_ascii_lowercase().as_str() {
        "victory" => &["VICTORY_"],
        "kelvaroq" => &["KELVAROQ_"],
        "vodka" => &["VODKA_", "LARP_"],
        "tequila" => &["LARP_", "TEQUILA_"],
        "mothercore" => &["MOTHERCORE_", "LARP_"],
        "jaxe" => &["JAXE_", "LARP_"],
        "vesper" => &["VESPER_", "LARP_"],
        "mandy" | "leonida" => &["LEONIDA_", "MANDY_", "LARP_"],
        "sixmoon" => &["SIXMOON_", "LARP_"],
        "xcl" => &["XCL_", "XEL_"],
        "clancy" => &["CLANCY_", "LARP_"],
        "dagorhir" => &["DAGORHIR_", "LARP_"],
        "funk" => &["FUNK_LARP_", "FUNK_", "LARP_"],
        "shadder" => &["SHADDER_", "LARP_"],
        "kaixabank" => &["KAIXABANK_", "LARP_"],
        "cnf" => &["CNF_", "LARP_"],
        "vibox" => &["VIBOX_", "LARP_"],
        "legend" => &["LEGEND_", "LARP_"],
        "larp" | "minixs" => &["LARP_"],
        "xel" => &["XEL_"],
        _ => &[],
    }
}

fn scalar_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "true" } else { "false" }.to_string()),
        _ => None,
    }
}

/// Parse a `port.json` (`schema_version = 1`) byte slice.
pub fn parse_port_manifest_bytes(bytes: &[u8]) -> Result<PortSettings, PortManifestError> {
    if bytes.len() > MAX_PORT_MANIFEST_BYTES {
        return Err(PortManifestError::TooLarge {
            size: bytes.len(),
            max: MAX_PORT_MANIFEST_BYTES,
        });
    }
    let root: Value = serde_json::from_slice(bytes)
        .map_err(|e| PortManifestError::InvalidJson(e.to_string()))?;
    let obj = root
        .as_object()
        .ok_or_else(|| PortManifestError::InvalidJson("root must be an object".to_string()))?;
    let version = obj.get("schema_version").and_then(Value::as_u64);
    if version != Some(1) {
        return Err(PortManifestError::UnsupportedSchemaVersion(version));
    }
    let port = obj
        .get("port")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_blocked_setting_value(s))
        .ok_or(PortManifestError::MissingPort)?
        .to_string();

    let settings_obj = obj
        .get("settings")
        .and_then(Value::as_object)
        .ok_or(PortManifestError::InvalidSettingsObject)?;

    let mut settings = BTreeMap::new();
    for (k, v) in settings_obj {
        if settings.len() >= MAX_SETTINGS_ENTRIES {
            break;
        }
        if !is_valid_setting_key(k) || is_blocked_env_key(k) {
            continue;
        }
        if let Some(s) = scalar_to_string(v) {
            if !is_blocked_setting_value(&s) {
                settings.insert(k.clone(), s);
            }
        }
    }

    let mut info = BTreeMap::new();
    if let Some(info_obj) = obj.get("info").and_then(Value::as_object) {
        for (k, v) in info_obj {
            if info.len() >= MAX_SETTINGS_ENTRIES {
                break;
            }
            if !is_valid_setting_key(k) || is_blocked_env_key(k) {
                continue;
            }
            if let Some(s) = scalar_to_string(v) {
                if !is_blocked_setting_value(&s) {
                    info.insert(k.clone(), s);
                }
            }
        }
    }

    let opt_clean_str = |key: &str| -> Option<String> {
        obj.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_blocked_setting_value(s))
            .map(ToOwned::to_owned)
    };

    let mut ps = PortSettings {
        source: PortSettingsSource::Manifest,
        port: Some(port),
        version: opt_clean_str("version"),
        commit: opt_clean_str("commit"),
        settings,
        info,
        fingerprint: None,
    };
    ps.recompute_fingerprint();
    Ok(ps)
}

/// Load `port.json` from disk, rejecting symlinks and files over 64 KiB.
pub fn load_port_manifest_file(path: &Path) -> Result<PortSettings, PortManifestError> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| PortManifestError::Io(e.to_string()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(PortManifestError::SymlinkOrNonRegularFile);
    }
    if meta.len() as usize > MAX_PORT_MANIFEST_BYTES {
        return Err(PortManifestError::TooLarge {
            size: meta.len() as usize,
            max: MAX_PORT_MANIFEST_BYTES,
        });
    }
    let bytes = std::fs::read(path).map_err(|e| PortManifestError::Io(e.to_string()))?;
    parse_port_manifest_bytes(&bytes)
}

/// Build `PortSettings` from filtered environment variables for a port stem.
pub fn from_environment<'a, I>(port: Option<&str>, env_vars: I) -> PortSettings
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    let Some(port_name) = port.map(str::trim).filter(|s| !s.is_empty()) else {
        return PortSettings::unknown();
    };
    let prefixes = env_prefixes_for_port(port_name);
    let mut settings = BTreeMap::new();
    if !prefixes.is_empty() {
        for (k, v) in env_vars {
            if settings.len() >= MAX_SETTINGS_ENTRIES {
                break;
            }
            if !prefixes.iter().any(|p| k.starts_with(p)) {
                continue;
            }
            if !is_valid_setting_key(k) || is_blocked_env_key(k) {
                continue;
            }
            if is_blocked_setting_value(v) {
                continue;
            }
            settings.insert(k.to_string(), v.to_string());
        }
    }
    let mut ps = PortSettings {
        source: PortSettingsSource::Environment,
        port: Some(port_name.to_ascii_lowercase()),
        version: None,
        commit: None,
        settings,
        info: BTreeMap::new(),
        fingerprint: None,
    };
    ps.recompute_fingerprint();
    ps
}

/// Compare two runs' `PortSettings` per `VIrage/docs/port-settings.md`.
pub fn compare_port_settings(a: &PortSettings, b: &PortSettings) -> PortCompareOutcome {
    if a.source == PortSettingsSource::Unknown || b.source == PortSettingsSource::Unknown {
        return PortCompareOutcome::UnknownSource;
    }
    let port_a = a.port.as_deref().unwrap_or("");
    let port_b = b.port.as_deref().unwrap_or("");
    if !port_a.eq_ignore_ascii_case(port_b) {
        return PortCompareOutcome::DifferentPorts {
            port_a: port_a.to_string(),
            port_b: port_b.to_string(),
        };
    }
    if a.fingerprint == b.fingerprint {
        return PortCompareOutcome::ComparableSamePort;
    }
    let mut differing_keys = Vec::new();
    for (k, va) in &a.settings {
        if b.settings.get(k) != Some(va) {
            differing_keys.push(k.clone());
        }
    }
    for k in b.settings.keys() {
        if !a.settings.contains_key(k) {
            differing_keys.push(k.clone());
        }
    }
    differing_keys.sort();
    PortCompareOutcome::SettingsMismatch {
        port: port_a.to_string(),
        differing_keys,
    }
}
