// SPDX-License-Identifier: GPL-3.0-or-later
//! Kelvaroq-style PII scrubber.
//!
//! Self-contained scrubber implementing the contract in
//! `docs/TELEMETRY-SCHEMA.md`.
//! Replaces only private substrings (`[folder]`, `[user]`, `[redacted]`)
//! while preserving benchmark metrics, module names and crash error codes.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::net::IpAddr;
use std::sync::OnceLock;

pub use crate::archive7z::{
    pack_solid_7z_from_entries, scan_7z_bytes, scrub_7z_bytes, validate_archive_entry_path,
};

pub const MAX_ZIP_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ZIP_ENTRIES: usize = 512;
// A production FairBench pass0 PresentMon CSV legitimately reaches ~10 MB
// (17 MB at the 2400 s world-load timeout), so a single member must fit the
// same 32 MiB bound as a standalone file.
pub const MAX_ZIP_MEMBER_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ZIP_TOTAL_UNCOMPRESSED: usize = 64 * 1024 * 1024;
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
            | "sid"
            | "usersid"
            | "windowssid"
            | "host"
            | "machinename"
            | "devicename"
    )
}

pub const TEXT_EXTS: &[&str] = &[
    ".txt", ".log", ".json", ".csv", ".ini", ".cfg", ".conf", ".md", ".yaml", ".yml", ".xml",
    ".toml", ".properties", ".env", ".out", ".err", ".trace", ".stackdump", ".tsv",
];
pub const BINARY_EXTS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".ico", ".pdb", ".exe", ".dll", ".so",
    ".dylib", ".bin", ".dmp", ".zst", ".gz", ".7z", ".rar", ".tar", ".xz", ".pdf",
];
const ALWAYS_STRIP_EXTS: &[&str] = &[".dmp", ".mdmp", ".etl", ".evtx"];
const SCREENSHOT_EXTS: &[&str] = &[".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif"];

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
    // Windows PowerShell writes UTF-8 JSON and CSV with this marker.
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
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

static_re!(win_quoted_dq, r#"(?i)"(?:[A-Za-z]:|\\\\|//)[^"\r\n]*?(?:Users|Documents and Settings|home)[^"\r\n]*?""#);
static_re!(win_quoted_sq, r"(?i)'(?:[A-Za-z]:|\\\\|//)[^'\r\n]*?(?:Users|Documents and Settings|home)[^'\r\n]*?'");
static_re!(win_user_path, r#"(?i)(?:[A-Za-z]:|\\\\|//)[^\s"'<>|;,:]*?(?:Users|Documents and Settings|home)(?:\\|/)[^\s"'<>|;,:]+"#);
static_re!(posix_quoted_dq, "\"/(?:home|Users)/[^\"\\r\\n]+?\"");
static_re!(posix_quoted_sq, r"'/(?:home|Users)/[^'\r\n]+?'");
static_re!(posix_user_path, r##"/(?:home|Users)/[^\s\"'<>|;,:]+(?:/[^\s\"'<>|]*)?"##);
static_re!(urlenc_user_path, r##"(?i)(?:[A-Za-z]%3A%5C|%5C%5C[^%\s]+%5C|%2F)(?:Users|Documents%20and%20Settings|home)(?:%5C|%2F)[^\s\"'<>|&;,:]+"##);
// Encoded UNC paths: doubled encoded separator prefix (%5C%5C, %255C%255C,
// %2F%2F, %252F%252F), then host/share segments (lazy, so a share segment or
// an encoded IP host like 192%2E168%2E1%2E42 stays inside the match) before
// the Users/home segment. Mixed literal/encoded separators are accepted
// between segments. Without this, the bare-%5CUsers patterns below scrubbed
// only the tail and left `%5C%5CDESKTOP-XYZ%5Cshare[folder]` behind.
static_re!(urlenc_unc_path, r##"(?i)(?:%255C%255C|%5C%5C|%252F%252F|%2F%2F)[^\s\"'<>|&;,:]+?(?:%255C|%252F|%5C|%2F|\\|/)(?:Users|Documents(?:%20|%2520)and(?:%20|%2520)Settings|home)(?:%255C|%252F|%5C|%2F|\\|/)[^\s\"'<>|&;,:]+"##);
// Encoded UNC share paths without a Users segment (host + at least two more
// segments), mirroring unc_backslash_path for the plain form.
static_re!(urlenc_unc_share_path, r##"(?i)(?:%255C%255C|%5C%5C|%252F%252F|%2F%2F)[^\s\"'<>|&;,:]+?(?:%255C|%252F|%5C|%2F|\\|/)[^\s\"'<>|&;,:]+?(?:%255C|%252F|%5C|%2F|\\|/)[^\s\"'<>|&;,:]+"##);
static_re!(urlenc_bare_path, r##"(?i)(?:%5C|%255C|%2F|%252F)(?:Users|home|Documents(?:%20|%2520)and(?:%20|%2520)Settings)(?:%5C|%255C|%2F|%252F|\\|/)[^\s\"'<>|&;,:]+"##);
static_re!(urlenc_drive_path, r##"(?i)[A-Za-z](?:%3A|%253A|:)(?:%5C|%255C|%2F|%252F|\\|/)[^\s\"'<>|&;,:]*?(?:Users|home|Documents(?:%20|%2520)and(?:%20|%2520)Settings)(?:%5C|%255C|%2F|%252F|\\|/)[^\s\"'<>|&;,:]*"##);
static_re!(urlenc_file_path, r##"(?i)file(?:%3A|%253A)(?:%2F|%252F){2}[^\s\"'<>|&;,:]+"##);
static_re!(mixed_posix_path, r##"(?i)/(?:home|Users)(?:%2F|%252F|%5C|/)[^\s\"'<>|&;,:]+"##);
static_re!(steam_userdata_path, r##"(?i)Steam(?:\\|/|%5C|%2F)userdata(?:\\|/|%5C|%2F)\d+(?:(?:\\|/|%5C|%2F)[^\s\"'<>|&;,:]+)?"##);
static_re!(generic_drive_path, r##"(^|[^\w:/])([A-Za-z]:(?:\\|/)[^\s\"'<>|;,:]+)"##);
static_re!(unc_backslash_path, r##"\\\\[A-Za-z0-9._-]+(?:\\[^\s\"'<>|\\]+){2,}"##);
static_re!(unc_forward_path, r##"(^|[^\w:/])(//[A-Za-z][A-Za-z0-9._-]*/[A-Za-z0-9._-]+(?:/[^\s\"'<>|;,:]+)+)"##);
static_re!(win_user_env, r#"(?i)(["']?(?:username|user_name|computername|pcname|pc_name|hostname|host_name|machine_name|device_name|computer_name|windows_sid|user_sid|sid|host|userdomain|serial_number|serialnumber|serial|ip_address|ipaddress|mac_address|macaddress)["']?\s*[:=]\s*)("([^"\r\n]+)"|'([^'\r\n]+)'|([^\s,;\r\n"']+))"#);
static_re!(pem_begin, r"(?i)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----");
static_re!(pem_end, r"(?i)-----END [A-Z0-9 ]*PRIVATE KEY-----");
static_re!(webhook, r"(?i)https?://(?:(?:ptb|canary)\.)?discord(?:app)?\.com/api/(?:v\d+/)?webhooks/\d+/[A-Za-z0-9_-]{20,}");
static_re!(discord_token, r"\b[A-Za-z0-9_-]{23,28}\.[A-Za-z0-9_-]{6,7}\.[A-Za-z0-9_-]{27,}\b");
static_re!(discord_mfa_token, r"(?i)\bmfa\.[A-Za-z0-9_-]{20,}");
static_re!(win_sid, r"\bS-1-5-21-\d+-\d+-\d+(?:-\d+)?\b");
static_re!(email_enc, r"[A-Za-z0-9._%+\-]{1,64}(?:%40|%2540)(?:[A-Za-z0-9-]{1,63}\.){1,8}[A-Za-z]{2,24}\b");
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

/// Replace unquoted path matches with `[folder]`, re-emitting any trailing
/// `,;:` punctuation that was part of the match so sentence punctuation and
/// separators after a path survive.
fn replace_with_folder(text: &str, re: &regex::Regex, counts: &mut BTreeMap<String, u64>, key: &str) -> String {
    let mut hits: u64 = 0;
    let out = re
        .replace_all(text, |caps: &regex::Captures| {
            let raw = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            let core = raw.trim_end_matches([',', ';', ':']);
            let trailing = &raw[core.len()..];
            if core.is_empty() {
                return raw.to_string();
            }
            hits += 1;
            format!("[folder]{trailing}")
        })
        .into_owned();
    add(counts, key, hits);
    out
}

/// Forward-slash UNC (`//HOST/share/...`). The leading capture is a boundary
/// char that is not a word char, `/`, or `:` (the colon in `http://` excludes
/// URLs), and the host must contain a letter so metric numbers never match.
/// The same boundary guard covers drive-letter paths (`C:\Games\...`).
fn replace_prefixed_folder(
    text: &str,
    re: &regex::Regex,
    counts: &mut BTreeMap<String, u64>,
) -> String {
    let mut hits: u64 = 0;
    let out = re
        .replace_all(text, |caps: &regex::Captures| {
            let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let raw = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let core = raw.trim_end_matches([',', ';', ':']);
            let trailing = &raw[core.len()..];
            if core.is_empty() {
                return caps.get(0).map(|m| m.as_str().to_string()).unwrap_or_default();
            }
            hits += 1;
            format!("{prefix}[folder]{trailing}")
        })
        .into_owned();
    add(counts, "folder_paths", hits);
    out
}

fn ci_starts_with(s: &str, prefix: &str) -> bool {
    let sb = s.as_bytes();
    let pb = prefix.as_bytes();
    sb.len() >= pb.len() && sb[..pb.len()].eq_ignore_ascii_case(pb)
}

/// Whether a `generic_drive_path` match is the already-scrubbed tail of a
/// well-known system prefix, i.e. steam scrubbing left
/// `C:\Program Files (x86)\[folder]` behind. The generic regex stops at the
/// space in `Program Files`, so the match is only `C:\Program` and the rest
/// (` Files (x86)\[folder]`) lies in `following`. These matches must be
/// left untouched (idempotency, clean `scan_pii`), while every other drive
/// path, including `C:\Windows\Temp\secret`, `D:\MySecret\foo`,
/// `C:\Games\Private\foo`, and a `Program Files` prefix not followed by
/// `[folder]` (e.g. `\Users\Ari\...`), is still scrubbed.
fn system_folder_exempt(path: &str, following: &str) -> bool {
    let p = path.replace('/', "\\").to_ascii_lowercase();
    let is_drive_root = |rest: &str| -> bool {
        let b = p.as_bytes();
        b.len() == 3 + rest.len()
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && b[2] == b'\\'
            && &p[3..] == rest
    };
    let starts_drive = |rest: &str| -> bool {
        let b = p.as_bytes();
        b.len() >= 3 + rest.len()
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && b[2] == b'\\'
            && p[3..].starts_with(rest)
    };
    if is_drive_root("program") {
        return [
            " files\\[folder]",
            " files/[folder]",
            " files (x86)\\[folder]",
            " files (x86)/[folder]",
        ]
        .iter()
        .any(|pre| ci_starts_with(following, pre));
    }
    if is_drive_root("program files")
        || is_drive_root("program files (x86)")
        || is_drive_root("windows")
    {
        return ci_starts_with(following, "\\[folder]")
            || ci_starts_with(following, "/[folder]");
    }
    starts_drive("windows\\[folder]")
        || starts_drive("program files\\[folder]")
        || starts_drive("program files (x86)\\[folder]")
}

fn normalized_drive_starts(p: &str, rest: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 + rest.len()
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && b[2] == b'\\'
        && p[3..].starts_with(rest)
}

/// For a match truncated at `C:\Program`, measure the ` Files[ (x86)]...`
/// remainder in `following`: returns the byte length of `following` that
/// belongs to the same path token (the spaced `Program Files` segment plus
/// everything up to the next whitespace or `"'<>|;,:` delimiter). Returns
/// `None` unless `path` is exactly a drive-rooted `Program` and the
/// remainder really is the `Files` segment (so `Program Filesomething`
/// keeps the plain truncated-match behavior).
fn program_files_extended_len(path: &str, following: &str) -> Option<usize> {
    let p = path.replace('/', "\\").to_ascii_lowercase();
    let b = p.as_bytes();
    if !(b.len() == 10
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && b[2] == b'\\'
        && &p[3..] == "program")
    {
        return None;
    }
    if !ci_starts_with(following, " files") {
        return None;
    }
    let mut idx = " files".len();
    if ci_starts_with(&following[idx..], " (x86)") {
        idx += " (x86)".len();
    }
    match following.as_bytes().get(idx) {
        None => {}
        Some(&c) if c == b'\\' || c == b'/' || c.is_ascii_whitespace() => {}
        Some(_) => return None,
    }
    let bytes = following.as_bytes();
    let mut end = idx;
    while end < bytes.len() {
        let c = bytes[end];
        if c.is_ascii_whitespace()
            || matches!(c, b'"' | b'\'' | b'<' | b'>' | b'|' | b';' | b',' | b':')
        {
            break;
        }
        end += 1;
    }
    Some(end)
}

/// Like `replace_prefixed_folder` for `generic_drive_path`, but spares
/// matches that are a system prefix already followed by `[folder]` (see
/// `system_folder_exempt`). Manual iteration is required because the
/// exemption depends on the text after the match, which the regex match
/// itself (stopped at the space in `Program Files`) does not contain.
/// A truncated `Program Files` match is first extended over its spaced
/// segment, so a non-exempt remainder such as
/// ` Files (x86)\Users\Ari\secret.log` is scrubbed whole to `[folder]`
/// instead of leaving `Files (x86)\Users\...` behind.
fn replace_generic_drive_path(text: &str, counts: &mut BTreeMap<String, u64>) -> String {
    let re = generic_drive_path();
    if !re.is_match(text) {
        return text.to_string();
    }
    let mut hits: u64 = 0;
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for caps in re.captures_iter(text) {
        let m = caps.get(0).unwrap();
        out.push_str(&text[last..m.start()]);
        let prefix = caps.get(1).map(|x| x.as_str()).unwrap_or("");
        let raw = caps.get(2).map(|x| x.as_str()).unwrap_or("");
        let core = raw.trim_end_matches([',', ';', ':']);
        let trailing = &raw[core.len()..];
        let following = &text[m.end()..];
        if let Some(ext_len) = program_files_extended_len(core, following) {
            let combined = format!("{core}{}", &following[..ext_len]);
            let normalized = combined.replace('/', "\\").to_ascii_lowercase();
            let exempt = normalized_drive_starts(&normalized, "program files\\[folder]")
                || normalized_drive_starts(&normalized, "program files (x86)\\[folder]");
            if exempt {
                out.push_str(prefix);
                out.push_str(&combined);
            } else {
                hits += 1;
                out.push_str(prefix);
                out.push_str("[folder]");
            }
            last = m.end() + ext_len;
            continue;
        }
        if core.is_empty() || system_folder_exempt(core, following) {
            out.push_str(m.as_str());
        } else {
            hits += 1;
            out.push_str(prefix);
            out.push_str("[folder]");
            out.push_str(trailing);
        }
        last = m.end();
    }
    out.push_str(&text[last..]);
    add(counts, "folder_paths", hits);
    out
}

fn is_base64_line(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty()
        && t.len() >= 4
        && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

/// Redact PEM private-key blocks. Terminated blocks lose header, body, and
/// footer; unterminated blocks lose the header plus following base64 lines
/// even though the END marker is missing.
fn scrub_pem_blocks(text: &str, counts: &mut BTreeMap<String, u64>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut consumed = 0usize;
    let mut hits: u64 = 0;
    let mut search_from = 0usize;
    while let Some(begin) = pem_begin().find(&text[search_from..]) {
        let begin_start = search_from + begin.start();
        let header_end = search_from + begin.end();
        if begin_start > text.len() || header_end > text.len() {
            break;
        }
        out.push_str(&text[consumed..begin_start]);
        out.push_str("[redacted]");
        hits += 1;
        let block_end = match pem_end().find(&text[header_end..]) {
            Some(end) if end.start() <= 8192 => header_end + end.end(),
            _ => {
                // Unterminated: consume the rest of the header line (when it
                // is base64) plus following base64 body lines.
                let mut idx = header_end;
                let mut first_line = true;
                while idx < text.len() {
                    let rest = &text[idx..];
                    let line_len = rest.find('\n').map(|p| p + 1).unwrap_or(rest.len());
                    let line = &rest[..line_len];
                    let check = if first_line { line.trim_end_matches(['\r', '\n']) } else { line };
                    first_line = false;
                    if check.trim().is_empty() || is_base64_line(check) {
                        idx += line_len;
                        if line_len == 0 {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                idx
            }
        };
        consumed = block_end;
        search_from = block_end;
        if search_from >= text.len() {
            break;
        }
    }
    out.push_str(&text[consumed.min(text.len())..]);
    add(counts, "tokens", hits);
    out
}

/// Replace an extra name case-insensitively when it is not flanked by word
/// characters. Unlike a `\bname\b` regex this also matches names that start
/// or end with non-word characters (for example `a+b` or `a+b[.]`).
fn scrub_extra_name(text: &str, name: &str, counts: &mut BTreeMap<String, u64>) -> String {
    if name.chars().count() < 3 {
        return text.to_string();
    }
    let lower_text = text.to_ascii_lowercase();
    let lower_name = name.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut start = 0usize;
    let mut i = 0usize;
    let mut hits: u64 = 0;
    while i < lower_text.len() {
        let Some(rel) = lower_text[i..].find(&lower_name) else { break };
        let s = i + rel;
        let e = s + lower_name.len();
        let before_ok = s == 0
            || !text[..s].chars().last().map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false);
        let after_ok = e == text.len()
            || !text[e..].chars().next().map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false);
        if before_ok && after_ok {
            out.push_str(&text[start..s]);
            out.push_str("[user]");
            start = e;
            hits += 1;
            i = e;
        } else {
            i = s + 1;
        }
    }
    if hits == 0 {
        return text.to_string();
    }
    out.push_str(&text[start..]);
    add(counts, "user_fields", hits);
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
    counted!(posix_quoted_dq(), "\"[folder]\"", "folder_paths");
    counted!(posix_quoted_sq(), "'[folder]'", "folder_paths");
    // Encoded / mixed-separator paths first (full file:// and encoded-UNC
    // paths before drive/bare %5CUsers fragments, then /home%2F forms), then
    // plain paths, Steam userdata trees, and finally UNC shares.
    out = replace_with_folder(&out, urlenc_file_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, urlenc_unc_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, urlenc_unc_share_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, urlenc_user_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, urlenc_drive_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, urlenc_bare_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, mixed_posix_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, win_user_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, posix_user_path(), &mut counts, "folder_paths");
    out = replace_with_folder(&out, steam_userdata_path(), &mut counts, "folder_paths");
    out = replace_generic_drive_path(&out, &mut counts);
    out = replace_with_folder(&out, unc_backslash_path(), &mut counts, "folder_paths");
    out = replace_prefixed_folder(&out, unc_forward_path(), &mut counts);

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
        if name.chars().count() >= 3 {
            out = scrub_extra_name(&out, name, &mut counts);
        }
    }

    out = scrub_pem_blocks(&out, &mut counts);
    counted!(webhook(), "[redacted]", "tokens");
    counted!(discord_mfa_token(), "[redacted]", "tokens");
    counted!(discord_token(), "[redacted]", "tokens");
    // Windows SIDs are user/machine identifiers; count under both buckets so
    // quarantine reporting surfaces them on either surface (Python parity:
    // a bare SID counts 1 tokens + 1 user_fields).
    {
        let r = win_sid();
        let n = r.find_iter(&out).count() as u64;
        if n > 0 {
            out = r.replace_all(&out, "[redacted]").into_owned();
            add(&mut counts, "tokens", n);
            add(&mut counts, "user_fields", n);
        }
    }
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
    counted!(email_enc(), "[redacted]", "emails");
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
                    let valid_ipv4 = raw.split('.').count() == 4
                        && raw.split('.').all(|part| {
                            !part.is_empty()
                                && part.len() <= 3
                                && part.bytes().all(|b| b.is_ascii_digit())
                                && part.parse::<u32>().map(|v| v <= 255).unwrap_or(false)
                        });
                    if !valid_ipv4 || raw == "127.0.0.1" || raw == "0.0.0.0" || raw.starts_with("255.255.255.") {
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
                if matches!(
                    norm_key(k).as_str(),
                    "username" | "user" | "pcname" | "computername" | "hostname" | "host" | "machinename" | "devicename"
                ) {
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
                if is_private_key(k) && !(norm_key(k) == "host" && v.is_object()) {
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
                    if is_private_key(k) && !(norm_key(k) == "host" && v.is_object()) && !is_empty_val(v) {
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

pub fn entries_to_zip_bytes(entries: &[ScrubbedEntry]) -> Result<Vec<u8>, ScrubError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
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

pub(crate) fn scrub_zip_entries_inner(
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
        let entry_name = entry
            .name()
            .map_err(|e| ScrubError::Message(format!("invalid zip entry name: {e}")))?
            .into_owned();
        if entry.size() as usize > MAX_ZIP_MEMBER_BYTES {
            return Err(ScrubError::Message(format!("Archive member {:?} exceeds size limit.", entry_name)));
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
        let safe_name = sanitize_zip_member_name(&entry_name);
        let ext = extension_of(&safe_name);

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
                for (rk, rv) in &ne.report {
                    report.insert(format!("{safe_name}/{rk}"), rv.clone());
                }
            }
            // Per-file report keys only for leaf entries. An entry that
            // already carries a descendant report must not also gain a
            // parent-total key: counts_total would sum the same hits twice.
            for ne in &nested {
                if !ne.counts.is_empty()
                    && ne.report.is_empty()
                    && !report.contains_key(&format!("{safe_name}/{}", ne.name))
                {
                    report.insert(format!("{safe_name}/{}", ne.name), ne.counts.clone());
                }
            }
            out_entries.push(ScrubbedEntry { name: safe_name, counts: merged, report, text: None, data: nested_bytes });
        } else if ext == ".json" {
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
    // Sum leaf entries only: a key that is a path prefix of another key is a
    // parent total for that subtree and would double-count at depth 2.
    let mut totals = BTreeMap::new();
    for (key, counts) in report {
        let prefix = format!("{key}/");
        if report.keys().any(|other| other != key && other.starts_with(&prefix)) {
            continue;
        }
        for (k, v) in counts {
            add(&mut totals, k, *v);
        }
    }
    totals
}

/// Check literal text (including keys) and unescaped JSON values. Count a
/// finding once when both representations contain the same sensitive data.
pub fn scan_entry_text(name: &str, text: &str) -> BTreeMap<String, u64> {
    let mut counts = scan_pii(text, &[]);
    if extension_of(name) == ".json" {
        if let Ok(parsed) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            for (key, n) in scan_payload_for_pii(&parsed, &[]) {
                let count = counts.entry(key).or_default();
                *count = (*count).max(n);
            }
        }
    }
    counts
}

/// Scan a ZIP archive's original entries with `scan_pii` semantics (including
/// one percent-decode pass) and return true per-file findings. Unlike the
/// scrub report, this never depends on what scrubbing happened to replace.
pub fn scan_zip_bytes(
    raw: &[u8],
    opts: &ScrubOptions,
) -> Result<BTreeMap<String, BTreeMap<String, u64>>, ScrubError> {
    fn scan_inner(
        raw: &[u8],
        opts: &ScrubOptions,
        depth: usize,
        budget: &mut usize,
        prefix: &str,
        out: &mut BTreeMap<String, BTreeMap<String, u64>>,
    ) -> Result<(), ScrubError> {
        if raw.len() > MAX_ZIP_BYTES {
            return Err(ScrubError::Message(format!(
                "Archive exceeds maximum compressed size ({MAX_ZIP_BYTES} bytes)."
            )));
        }
        if depth > MAX_ZIP_DEPTH {
            return Err(ScrubError::Message("Nested archive depth limit exceeded.".to_string()));
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(raw))?;
        if archive.len() > MAX_ZIP_ENTRIES {
            return Err(ScrubError::Message(format!(
                "Archive exceeds maximum entry count ({MAX_ZIP_ENTRIES})."
            )));
        }
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            if entry.size() as usize > MAX_ZIP_MEMBER_BYTES {
                return Err(ScrubError::Message(format!(
                    "Archive member {:?} exceeds size limit.",
                    entry.name().unwrap_or_default()
                )));
            }
            let entry_name = entry
                .name()
                .map_err(|e| ScrubError::Message(format!("invalid zip entry name: {e}")))?
                .into_owned();
            let mut data: Vec<u8> = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut data)?;
            if data.len() > MAX_ZIP_MEMBER_BYTES {
                return Err(ScrubError::Message("Archive member exceeds size limit.".to_string()));
            }
            *budget += data.len();
            if *budget > MAX_ZIP_TOTAL_UNCOMPRESSED {
                return Err(ScrubError::Message(
                    "Archive total uncompressed size limit exceeded.".to_string(),
                ));
            }
            let safe_name = sanitize_zip_member_name(&entry_name);
            if is_stripped_entry(&safe_name, opts) {
                continue;
            }
            let full_name = format!("{prefix}{safe_name}");
            let ext = extension_of(&safe_name);
            if ext == ".zip" {
                scan_inner(&data, opts, depth + 1, budget, &format!("{full_name}/"), out)?;
                continue;
            }
            let is_text = TEXT_EXTS.contains(&ext.as_str())
                || data.starts_with(b"\xff\xfe")
                || data.starts_with(b"\xfe\xff")
                || (!BINARY_EXTS.contains(&ext.as_str()) && !data.iter().take(512).any(|&b| b == 0));
            if !is_text {
                continue;
            }
            let decoded = decode_text_bytes(&data);
            let counts = scan_entry_text(&safe_name, &decoded);
            if !counts.is_empty() {
                out.insert(full_name, counts);
            }
        }
        Ok(())
    }
    let mut budget = 0usize;
    let mut out: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    scan_inner(raw, opts, 0, &mut budget, "", &mut out)?;
    Ok(out)
}
