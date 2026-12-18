//! Kelvaroq-style PII scrubber.
//!
//! Rust port of `activity-bench-kit/scripts/scrub.py` (open reference spec).
//! Replaces only private substrings (`[folder]`, `[user]`, `[redacted]`)
//! while preserving benchmark metrics, module names and crash error codes.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::net::IpAddr;
use std::sync::OnceLock;

pub const MAX_ZIP_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ZIP_ENTRIES: usize = 256;
pub const MAX_ZIP_MEMBER_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ZIP_TOTAL_UNCOMPRESSED: usize = 24 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ZIP_DEPTH: usize = 2;

pub type Counts = BTreeMap<String, u64>;

#[derive(Debug)]
pub enum ScrubError {
    Message(String),
    Io(std::io::Error),
}

impl std::fmt::Display for ScrubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScrubError::Message(m) => write!(f, "{m}"),
            ScrubError::Io(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for ScrubError {}
impl From<std::io::Error> for ScrubError {
    fn from(e: std::io::Error) -> Self {
        ScrubError::Io(e)
    }
}
impl From<zip::result::ZipError> for ScrubError {
    fn from(e: zip::result::ZipError) -> Self {
        ScrubError::Message(format!("zip error: {e}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrubOptions {
    pub include_screenshots: bool,
}
impl Default for ScrubOptions {
    fn default() -> Self {
        Self { include_screenshots: false }
    }
}

fn add(counts: &mut BTreeMap<String, u64>, key: &str, n: u64) {
    if n > 0 {
        *counts.entry(key.to_string()).or_insert(0) += n;
    }
}

pub fn total_counts(counts: &BTreeMap<String, u64>) -> u64 {
    counts.values().sum()
}

fn norm_key(key: &str) -> String {
    key.to_lowercase().replace('_', "").replace('-', "")
}

fn is_private_key(key: &str) -> bool {
    matches!(
        norm_key(key).as_str(),
        "pcname"
            | "computername"
            | "hostname"
            | "username"
            | "user"
            | "serial"
            | "serialnumber"
            | "mac"
            | "macaddress"
            | "ip"
            | "ipaddress"
            | "userdomain"
            | "home"
            | "userprofile"
    )
}

const TEXT_EXTS: &[&str] = &[
    ".txt", ".log", ".json", ".csv", ".ini", ".cfg", ".conf", ".md", ".yaml", ".yml", ".xml",
    ".toml", ".properties", ".env", ".out", ".err", ".trace", ".stackdump", ".tsv",
];
const BINARY_EXTS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".ico", ".pdb", ".exe", ".dll", ".so",
    ".dylib", ".bin", ".dmp", ".zst", ".gz", ".7z", ".rar", ".tar", ".xz", ".pdf",
];
const ALWAYS_STRIP_EXTS: &[&str] = &[".dmp", ".mdmp", ".etl", ".evtx"];
const SCREENSHOT_EXTS: &[&str] = &[".png", ".jpg", ".jpeg", ".webp", ".bmp"];

pub fn extension_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => base[i..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn is_text_ext(ext: &str) -> bool {
    TEXT_EXTS.contains(&ext)
}

pub fn is_binary_ext(ext: &str) -> bool {
    BINARY_EXTS.contains(&ext)
}

pub fn is_stripped_entry(name: &str, opts: &ScrubOptions) -> bool {
    let ext = extension_of(name);
    if ALWAYS_STRIP_EXTS.contains(&ext.as_str()) {
        return true;
    }
    if !opts.include_screenshots && SCREENSHOT_EXTS.contains(&ext.as_str()) {
        return true;
    }
    false
}

/// Decode UTF-8 or UTF-16LE/BE text bytes (with or without BOM), matching scrub.py.
pub fn decode_text_bytes(raw: &[u8]) -> String {
    if raw.starts_with(b"\xff\xfe") || raw.starts_with(b"\xfe\xff") {
        return decode_utf16(raw, true);
    }
    if raw.len() >= 4 {
        let sample = &raw[..raw.len().min(256)];
        let even_nuls = (0..sample.len()).step_by(2).filter(|&i| sample[i] == 0).count();
        let odd_nuls = (1..sample.len()).step_by(2).filter(|&i| sample[i] == 0).count();
        if odd_nuls > sample.len() / 6 && even_nuls == 0 {
            return decode_utf16_fallback(raw, true);
        }
        if even_nuls > sample.len() / 6 && odd_nuls == 0 {
            return decode_utf16_fallback(raw, false);
        }
    }
    String::from_utf8_lossy(raw).into_owned()
}

fn decode_utf16(raw: &[u8], le_bom_swap: bool) -> String {
    // BOM present: \xff\xfe = LE, \xfe\xff = BE. String::from_utf16_lossy on units.
    let be = raw.starts_with(b"\xfe\xff");
    let _ = le_bom_swap;
    let body = if raw.len() >= 2 { &raw[2..] } else { raw };
    let units: Vec<u16> = body
        .chunks_exact(2)
        .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_utf16_fallback(raw: &[u8], le: bool) -> String {
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
        .collect();
    String::from_utf16_lossy(&units)
}

macro_rules! static_re {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static regex::Regex {
            static R: OnceLock<regex::Regex> = OnceLock::new();
            R.get_or_init(|| regex::Regex::new($pat).expect("valid scrub regex"))
        }
    };
}

static_re!(win_quoted_dq, r#"(?i)"(?:[A-Za-z]:|\\\\|//)[^"\r\n]*?(?:Users|Documents and Settings)[^"\r\n]*?""#);
static_re!(win_quoted_sq, r"(?i)'(?:[A-Za-z]:|\\\\|//)[^'\r\n]*?(?:Users|Documents and Settings)[^'\r\n]*?'");
static_re!(win_user_path, r#"(?i)(?:[A-Za-z]:|\\\\|//)[^\s"'<>|]*?(?:Users|Documents and Settings)(?:\\|/)[^\s"'<>|]+"#);
static_re!(posix_quoted_dq, "\"/(?:home|Users)/[^\"\\r\\n]+?\"");
static_re!(posix_quoted_sq, r"'/(?:home|Users)/[^'\r\n]+?'");
static_re!(posix_user_path, r##"/(?:home|Users)/[^\s\"'<>|]+(?:/[^\s\"'<>|]*)?"##);
static_re!(urlenc_user_path, r##"(?i)(?:[A-Za-z]%3A%5C|%5C%5C[^%\s]+%5C|%2F)(?:Users|Documents%20and%20Settings|home)(?:%5C|%2F)[^\s\"'<>|&;]+"##);
static_re!(win_user_env, r#"(?i)(["']?(?:username|user_name|computername|pcname|pc_name|hostname|host_name|userdomain|serial_number|serialnumber|serial|ip_address|ipaddress|mac_address|macaddress)["']?\s*[:=]\s*)("([^"\r\n]+)"|'([^'\r\n]+)'|([^\s,;\r\n"']+))"#);
static_re!(pem_key, r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?:.{0,8192}?-----END [A-Z0-9 ]*PRIVATE KEY-----)?");
static_re!(webhook, r"(?i)https?://(?:(?:ptb|canary)\.)?discord(?:app)?\.com/api/(?:v\d+/)?webhooks/\d+/[A-Za-z0-9_-]{20,}");
static_re!(discord_token, r"\b[A-Za-z0-9_-]{23,28}\.[A-Za-z0-9_-]{6,7}\.[A-Za-z0-9_-]{27,}\b");
static_re!(jwt, r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b");
static_re!(secret_kv, r#"(?i)(["']?(?:x-api-key|api[_-]?key|access[_-]?token|auth[_-]?token|secret[_-]?key|client[_-]?secret|password|passwd)["']?\s*[:=]\s*)("([^"\r\n]+)"|'([^'\r\n]+)'|([^\s,;\r\n"']+))"#);
static_re!(bearer_key, r"(?i)\b(?:(?:Bearer|Basic|Bot|Token)(?:\s+|%20)[A-Za-z0-9._~+/=-]{6,}|sk[-_](?:live|test|proj|ant|[A-Za-z0-9_-]{2,})[A-Za-z0-9_-]{8,}|gh[opusr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|ASIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{30,}|ACTV-[A-F0-9]{4,8}-[A-F0-9]{4,8})\b");
static_re!(email, r"[A-Za-z0-9._%+-]{1,64}@(?:[A-Za-z0-9-]{1,63}\.){1,8}[A-Za-z]{2,24}\b");
static_re!(mac, r"\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b");
static_re!(ipv4, r"\b(?:\d{1,3}\.){3}\d{1,3}\b");
static_re!(ipv6_cand, r"[0-9A-Fa-f]{0,4}(?::[0-9A-Fa-f]{0,4}){2,7}(?:%[A-Za-z0-9._-]+)?");

fn scrub_ipv6(text: &str, counts: &mut BTreeMap<String, u64>) -> String {
    let mut hits: u64 = 0;
    let out = ipv6_cand()
        .replace_all(text, |caps: &regex::Captures| {
            let raw = caps.get(0).unwrap().as_str();
            let addr = raw.split('%').next().unwrap_or(raw);
            if addr == "::" || addr == "::1" {
                return raw.to_string();
            }
            match addr.parse::<IpAddr>() {
                Ok(IpAddr::V6(ip)) if !ip.is_loopback() && !ip.is_unspecified() => {
                    hits += 1;
                    "[redacted]".to_string()
                }
                _ => raw.to_string(),
            }
        })
        .into_owned();
    add(counts, "network_ids", hits);
    out
}

/// Scrub one text blob. Returns (scrubbed, non-zero counts by category).
pub fn scrub_text(text: &str, extra_names: &[String]) -> (String, BTreeMap<String, u64>) {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut out: String = if text.contains('\0') { text.replace('\0', "") } else { text.to_string() };

    macro_rules! counted {
        ($pat:expr, $repl:expr, $key:expr) => {{
            let r = $pat;
            let n = r.find_iter(&out).count() as u64;
            if n > 0 {
                out = r.replace_all(&out, $repl).into_owned();
                add(&mut counts, $key, n);
            }
        }};
    }

    counted!(win_quoted_dq(), "\"[folder]\"", "folder_paths");
    counted!(win_quoted_sq(), "'[folder]'", "folder_paths");
    counted!(win_user_path(), "[folder]", "folder_paths");
    counted!(posix_quoted_dq(), "\"[folder]\"", "folder_paths");
    counted!(posix_quoted_sq(), "'[folder]'", "folder_paths");
    counted!(posix_user_path(), "[folder]", "folder_paths");
    counted!(urlenc_user_path(), "[folder]", "folder_paths");

    // username=/hostname= style env pairs (value only).
    // Already-scrubbed placeholders ([user]) are not raw PII and do not count.
    {
        let r = win_user_env();
        if r.is_match(&out) {
            let mut hits: u64 = 0;
            out = r
                .replace_all(&out, |caps: &regex::Captures| {
                    let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    let value = caps.get(3).or_else(|| caps.get(4)).or_else(|| caps.get(5)).map(|m| m.as_str()).unwrap_or("");
                    if value != "[user]" {
                        hits += 1;
                    }
                    if caps.get(3).is_some() {
                        format!("{prefix}\"[user]\"")
                    } else if caps.get(4).is_some() {
                        format!("{prefix}'[user]'")
                    } else {
                        format!("{prefix}[user]")
                    }
                })
                .into_owned();
            add(&mut counts, "user_fields", hits);
        }
    }

    for raw_name in extra_names {
        let name = raw_name.trim();
        if name.len() >= 3 {
            if let Ok(pat) = regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(name))) {
                counted!(pat, "[user]", "user_fields");
            }
        }
    }

    counted!(pem_key(), "[redacted]", "tokens");
    counted!(webhook(), "[redacted]", "tokens");
    counted!(discord_token(), "[redacted]", "tokens");
    counted!(jwt(), "[redacted]", "tokens");

    {
        let r = secret_kv();
        if r.is_match(&out) {
            let mut hits: u64 = 0;
            out = r
                .replace_all(&out, |caps: &regex::Captures| {
                    let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    let value = caps.get(3).or_else(|| caps.get(4)).or_else(|| caps.get(5)).map(|m| m.as_str()).unwrap_or("");
                    if value != "[redacted]" {
                        hits += 1;
                    }
                    if caps.get(3).is_some() {
                        format!("{prefix}\"[redacted]\"")
                    } else if caps.get(4).is_some() {
                        format!("{prefix}'[redacted]'")
                    } else {
                        format!("{prefix}[redacted]")
                    }
                })
                .into_owned();
            add(&mut counts, "tokens", hits);
        }
    }

    counted!(bearer_key(), "[redacted]", "tokens");
    counted!(email(), "[redacted]", "emails");
    counted!(mac(), "[redacted]", "network_ids");

    // IPv4 with Python's exclusions applied in the replacer.
    {
        let r = ipv4();
        let n_all = r.find_iter(&out).count() as u64;
        if n_all > 0 {
            let mut hits: u64 = 0;
            out = r
                .replace_all(&out, |caps: &regex::Captures| {
                    let raw = caps.get(0).unwrap().as_str();
                    if raw == "127.0.0.1" || raw == "0.0.0.0" || raw.starts_with("255.255.255.") {
                        raw.to_string()
                    } else {
                        hits += 1;
                        "[redacted]".to_string()
                    }
                })
                .into_owned();
            add(&mut counts, "network_ids", hits);
        }
    }

    out = scrub_ipv6(&out, &mut counts);
    (out, counts)
}

pub fn scrub_text_simple(text: &str) -> (String, BTreeMap<String, u64>) {
    scrub_text(text, &[])
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Server double-check scan: hit counts without returning PII values.
pub fn scan_pii(text: &str, extra_names: &[String]) -> BTreeMap<String, u64> {
    let (_, counts) = scrub_text(text, extra_names);
    let mut counts = counts;
    if text.contains('%') {
        let unquoted = percent_decode(text);
        if unquoted != text {
            let (_, extra) = scrub_text(&unquoted, extra_names);
            for (k, v) in extra {
                let cur = counts.get(&k).copied().unwrap_or(0);
                if v > cur {
                    counts.insert(k, v);
                }
            }
        }
    }
    counts
}

fn collect_private_names(val: &Value, out: &mut BTreeSet<String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if matches!(norm_key(k).as_str(), "username" | "user" | "pcname" | "computername" | "hostname") {
                    if let Value::String(s) = v {
                        let name = s.trim();
                        if name.len() >= 3 {
                            out.insert(name.to_string());
                        }
                    }
                } else {
                    collect_private_names(v, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_private_names(item, out);
            }
        }
        _ => {}
    }
}

fn is_empty_val(v: &Value) -> bool {
    matches!(v, Value::Null) || v == &Value::String(String::new()) || v == &Value::Array(vec![]) || v == &Value::Object(Default::default())
}

fn scrub_value(val: &Value, extra_names: &[String], counts: &mut BTreeMap<String, u64>) -> Value {
    match val {
        Value::String(s) => {
            let (sv, c) = scrub_text(s, extra_names);
            for (k, v) in c {
                add(counts, &k, v);
            }
            Value::String(sv)
        }
        Value::Object(map) => {
            let mut cleaned = serde_json::Map::new();
            for (k, v) in map {
                if is_private_key(k) {
                    if !is_empty_val(v) {
                        add(counts, "user_fields", 1);
                    }
                    continue;
                }
                cleaned.insert(k.clone(), scrub_value(v, extra_names, counts));
            }
            Value::Object(cleaned)
        }
        Value::Array(items) => Value::Array(items.iter().map(|i| scrub_value(i, extra_names, counts)).collect()),
        other => other.clone(),
    }
}

/// Preserve hardware specs while removing private machine/user fields.
pub fn scrub_pc_info(info: &Value, extra_names: &[String]) -> (Value, BTreeMap<String, u64>) {
    let mut names: BTreeSet<String> = extra_names.iter().cloned().collect();
    collect_private_names(info, &mut names);
    let name_vec: Vec<String> = names.into_iter().collect();
    let mut counts = BTreeMap::new();
    let cleaned = scrub_value(info, &name_vec, &mut counts);
    (cleaned, counts)
}

/// Scrub a nested JSON/dict draft payload; returns (scrubbed_copy, counts).
pub fn scrub_payload(payload: &Value, extra_names: &[String]) -> (Value, BTreeMap<String, u64>) {
    scrub_pc_info(payload, extra_names)
}

/// Pre-send verification gate: aggregated hit counts only (empty = clean).
pub fn scan_payload_for_pii(payload: &Value, extra_names: &[String]) -> BTreeMap<String, u64> {
    let mut names: BTreeSet<String> = extra_names.iter().cloned().collect();
    collect_private_names(payload, &mut names);
    let name_vec: Vec<String> = names.into_iter().collect();
    let mut totals: BTreeMap<String, u64> = BTreeMap::new();
    fn walk(val: &Value, names: &[String], totals: &mut BTreeMap<String, u64>) {
        match val {
            Value::String(s) => {
                for (k, v) in scan_pii(s, names) {
                    add(totals, &k, v);
                }
            }
            Value::Object(map) => {
                for (k, v) in map {
                    if is_private_key(k) && !is_empty_val(v) {
                        add(totals, "user_fields", 1);
                    }
                    walk(v, names, totals);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, names, totals);
                }
            }
            _ => {}
        }
    }
    walk(payload, &name_vec, &mut totals);
    totals
}

/// Findings list form of the pre-send gate (empty vec = clean).
pub fn scan_payload_findings(payload: &Value, extra_names: &[String]) -> Vec<String> {
    scan_payload_for_pii(payload, extra_names)
        .into_iter()
        .map(|(k, v)| format!("{k}:{v}"))
        .collect()
}

pub fn sanitize_zip_member_name(name: &str) -> String {
    let norm = name.replace('\\', "/");
    let trimmed = norm.trim_start_matches('/');
    let mut parts: Vec<&str> = trimmed.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    if !parts.is_empty() && parts[0].len() == 2 && parts[0].ends_with(':') {
        parts.remove(0);
    }
    if parts.is_empty() { "entry".to_string() } else { parts.join("/") }
}

#[derive(Debug, Clone)]
pub struct ScrubbedEntry {
    pub name: String,
    pub counts: BTreeMap<String, u64>,
    /// Full nested report for .zip entries (keys already prefixed with this entry's name).
    pub report: BTreeMap<String, BTreeMap<String, u64>>,
    pub text: Option<String>,
    pub data: Vec<u8>,
}

fn entries_to_zip_bytes(entries: &[ScrubbedEntry]) -> Result<Vec<u8>, ScrubError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        for e in entries {
            writer.start_file(&e.name, options)?;
            std::io::Write::write_all(&mut writer, &e.data)?;
        }
        writer.finish()?;
    }
    Ok(cursor.into_inner())
}

fn scrub_zip_entries_inner(
    raw: &[u8],
    opts: &ScrubOptions,
    depth: usize,
    budget: &mut usize,
    extra_names: &[String],
) -> Result<Vec<ScrubbedEntry>, ScrubError> {
    if raw.len() > MAX_ZIP_BYTES {
        return Err(ScrubError::Message(format!("Archive exceeds maximum compressed size ({MAX_ZIP_BYTES} bytes).")));
    }
    if depth > MAX_ZIP_DEPTH {
        return Err(ScrubError::Message("Nested archive depth limit exceeded.".to_string()));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(raw))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(ScrubError::Message(format!("Archive exceeds maximum entry count ({MAX_ZIP_ENTRIES}).")));
    }
    let mut out_entries: Vec<ScrubbedEntry> = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        if entry.size() as usize > MAX_ZIP_MEMBER_BYTES {
            return Err(ScrubError::Message(format!("Archive member {:?} exceeds size limit.", entry.name())));
        }
        let mut data: Vec<u8> = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut data)?;
        if data.len() > MAX_ZIP_MEMBER_BYTES {
            return Err(ScrubError::Message(format!("Archive member exceeds size limit.")));
        }
        *budget += data.len();
        if *budget > MAX_ZIP_TOTAL_UNCOMPRESSED {
            return Err(ScrubError::Message("Archive total uncompressed size limit exceeded.".to_string()));
        }
        let safe_name = sanitize_zip_member_name(entry.name());
        let ext = extension_of(&safe_name);
        let base = safe_name.rsplit('/').next().unwrap_or(&safe_name).to_lowercase();

        if is_stripped_entry(&safe_name, opts) {
            continue;
        }

        if ext == ".zip" {
            let nested = scrub_zip_entries_inner(&data, opts, depth + 1, budget, extra_names)?;
            let nested_bytes = entries_to_zip_bytes(&nested)?;
            let mut merged: BTreeMap<String, u64> = BTreeMap::new();
            let mut report: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
            for ne in &nested {
                for (k, v) in &ne.counts {
                    add(&mut merged, k, *v);
                }
                if !ne.counts.is_empty() {
                    // Nested-file detail counted again under analysis is same
                    // replacement set; merge without double counting merged total.
                    let _ = &ne.counts;
                }
                for (rk, rv) in &ne.report {
                    report.insert(format!("{safe_name}/{rk}"), rv.clone());
                }
            }
            // Per-file report keys for direct nested entries (python parity).
            for ne in &nested {
                if !ne.counts.is_empty() && !report.contains_key(&format!("{safe_name}/{}", ne.name)) {
                    report.insert(format!("{safe_name}/{}", ne.name), ne.counts.clone());
                }
            }
            out_entries.push(ScrubbedEntry { name: safe_name, counts: merged, report, text: None, data: nested_bytes });
        } else if base == "pc-info.json" {
            let decoded = decode_text_bytes(&data);
            let (new_data, counts, text) = match serde_json::from_str::<Value>(&decoded) {
                Ok(parsed) if parsed.is_object() => {
                    let (cleaned, counts) = scrub_pc_info(&parsed, extra_names);
                    let s = serde_json::to_string_pretty(&cleaned).unwrap_or_default();
                    (s.clone().into_bytes(), counts, Some(s))
                }
                Ok(parsed) => {
                    let (cleaned, counts) = scrub_payload(&parsed, extra_names);
                    let s = serde_json::to_string_pretty(&cleaned).unwrap_or_default();
                    (s.clone().into_bytes(), counts, Some(s))
                }
                Err(_) => {
                    let (t, counts) = scrub_text(&decoded, extra_names);
                    let b = t.clone().into_bytes();
                    (b, counts, Some(t))
                }
            };
            out_entries.push(ScrubbedEntry { name: safe_name, counts, report: BTreeMap::new(), text, data: new_data });
        } else if TEXT_EXTS.contains(&ext.as_str())
            || data.starts_with(b"\xff\xfe")
            || data.starts_with(b"\xfe\xff")
            || (!BINARY_EXTS.contains(&ext.as_str()) && !data.iter().take(512).any(|&b| b == 0))
        {
            let (text, counts) = scrub_text(&decode_text_bytes(&data), extra_names);
            let new_data = if TEXT_EXTS.contains(&ext.as_str()) || !counts.is_empty() {
                text.clone().into_bytes()
            } else {
                data.clone()
            };
            out_entries.push(ScrubbedEntry { name: safe_name, counts, report: BTreeMap::new(), text: Some(text), data: new_data });
        } else {
            out_entries.push(ScrubbedEntry { name: safe_name, counts: BTreeMap::new(), report: BTreeMap::new(), text: None, data });
        }
    }
    Ok(out_entries)
}

/// Scrub top-level entries of a ZIP archive (nested ZIPs scrubbed recursively).
pub fn scrub_zip_entries(raw: &[u8], opts: &ScrubOptions, extra_names: &[String]) -> Result<Vec<ScrubbedEntry>, ScrubError> {
    let mut budget = 0usize;
    scrub_zip_entries_inner(raw, opts, 0, &mut budget, extra_names)
}

/// Scrub a ZIP archive's bytes; returns (new_zip_bytes, per-file report).
pub fn scrub_zip_bytes(
    raw: &[u8],
    opts: &ScrubOptions,
    extra_names: &[String],
) -> Result<(Vec<u8>, BTreeMap<String, BTreeMap<String, u64>>), ScrubError> {
    let entries = scrub_zip_entries(raw, opts, extra_names)?;
    let mut report: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for e in &entries {
        if !e.counts.is_empty() && e.report.is_empty() {
            report.insert(e.name.clone(), e.counts.clone());
        }
        for (k, v) in &e.report {
            report.insert(k.clone(), v.clone());
        }
    }
    let bytes = entries_to_zip_bytes(&entries)?;
    Ok((bytes, report))
}

pub fn counts_total(report: &BTreeMap<String, BTreeMap<String, u64>>) -> BTreeMap<String, u64> {
    // Report for a nested zip contains both the parent entry total and its
    // children; callers needing a strict total should sum leaf reports only.
    // Here we sum every entry's counts (top-level scrub results are keyed by
    // file), which matches scrub.py report totals for flat archives.
    let mut totals = BTreeMap::new();
    for counts in report.values() {
        for (k, v) in counts {
            add(&mut totals, k, *v);
        }
    }
    totals
}
