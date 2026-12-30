// SPDX-License-Identifier: GPL-3.0-or-later
//! Local scrubbed draft builder and queue.
//!
//! Builds drafts from clean runs or `failed_runs` crash bundles, records
//! per-file replacement counts and scrubbed previews, enforces expiry
//! (`dead_expired`), and maps server outcomes to draft statuses
//! (`sent`, `late_accepted`, `quarantined_pii`, `hardware_mismatch`).

use crate::client::{ActivityClient, AssignmentsResponse, ClientError, DraftSendOutcome};
use crate::scrub::{
    decode_text_bytes, extension_of, is_binary_ext, is_stripped_entry, is_text_ext,
    sanitize_zip_member_name, scan_payload_for_pii, scrub_pc_info, scrub_payload, scrub_text,
    ScrubOptions, MAX_FILE_BYTES, MAX_ZIP_BYTES, MAX_ZIP_DEPTH, MAX_ZIP_ENTRIES,
    MAX_ZIP_MEMBER_BYTES, MAX_ZIP_TOTAL_UNCOMPRESSED,
};
use crate::claims::normalize_draft_console;
use crate::settings::Settings;
use crate::telemetry::{compute_frame_stats, extract_crash_summary, DraftRequest, FrameStats, PcInfo, Payload};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftStatus {
    Pending,
    Sent,
    LateAccepted,
    PendingReview,
    NotCounted,
    QuarantinedPii,
    HardwareMismatch,
    DeadExpired,
}

impl DraftStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            DraftStatus::Pending => "pending",
            DraftStatus::Sent => "sent",
            DraftStatus::LateAccepted => "late_accepted",
            DraftStatus::PendingReview => "pending_review",
            DraftStatus::NotCounted => "not_counted",
            DraftStatus::QuarantinedPii => "quarantined_pii",
            DraftStatus::HardwareMismatch => "hardware_mismatch",
            DraftStatus::DeadExpired => "dead_expired",
        }
    }
}
impl std::fmt::Display for DraftStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftFile {
    pub name: String,
    #[serde(default)]
    pub counts: BTreeMap<String, u64>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRef {
    pub draft_id: i64,
    pub discord_id: String,
    pub server_hash: String,
}

impl ReviewRef {
    fn new(settings: &Settings, draft_id: i64) -> Option<Self> {
        let discord_id = settings.discord_id.as_ref()?.trim();
        let server = settings.base_url_trimmed();
        if discord_id.is_empty() || server.is_empty() || draft_id <= 0 {
            return None;
        }
        Some(Self {
            draft_id,
            discord_id: discord_id.to_owned(),
            server_hash: format!("{:x}", Sha256::digest(server.as_bytes())),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewRef>,
    #[serde(default)]
    pub pending_before_expiry: bool,
    pub id: String,
    pub run_code: String,
    pub console: String,
    pub crashed: bool,
    pub status: DraftStatus,
    pub created_at: i64,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub mismatch_field: Option<String>,
    #[serde(default)]
    pub pii_counts: BTreeMap<String, u64>,
    #[serde(default)]
    pub replacement_counts: BTreeMap<String, u64>,
    #[serde(default)]
    pub files: Vec<DraftFile>,
    #[serde(default)]
    pub pc_info: PcInfo,
    #[serde(default)]
    pub stats: FrameStats,
    #[serde(default)]
    pub samples: Vec<f64>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub source_path: String,
    /// Crash diagnostics summary extracted from scrubbed logs at build time
    /// (error codes + module names), when the draft crashed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash_summary: Option<String>,
}

impl Draft {
    // Older clients mixed hardware telemetry, warmups and frame samples.
    // Recompute unsent previews only from the already reviewed files.
    fn refresh_kit_preview(&mut self) {
        if self.status == DraftStatus::Pending {
            if let Ok(Some(kit)) = crate::kit_result::inspect(&self.files, &self.console) {
                self.crashed |= kit.crashed;
                self.stats = if self.crashed { FrameStats::default() } else { kit.stats };
                self.samples.clear();
            }
        }
    }
    pub fn is_expired(&self, now_unix: i64) -> bool {
        matches!(self.expires_at, Some(exp) if now_unix > exp)
    }
    pub fn refresh_expiry(&mut self, now_unix: i64) {
        if self.is_expired(now_unix)
            && matches!(self.status, DraftStatus::Pending | DraftStatus::QuarantinedPii | DraftStatus::HardwareMismatch)
        {
            self.pending_before_expiry = self.status == DraftStatus::Pending;
            self.status = DraftStatus::DeadExpired;
        }
    }
    /// Only explicit decisions and extensions can change a local draft.
    /// An absent claim can also mean expiry, release or a truncated history.
    pub fn reconcile(&mut self, settings: &Settings, resp: &AssignmentsResponse, now: i64) -> bool {
        if !settings.connect_activity
            || !settings.transparency_accepted
            || resp.discord_id.trim().is_empty()
            || settings.discord_id.as_deref() != Some(resp.discord_id.as_str())
        {
            return false;
        }
        if matches!(self.status, DraftStatus::PendingReview | DraftStatus::LateAccepted) {
            let Some(reference) = &self.review else { return false };
            if reference.discord_id != resp.discord_id
                || !ReviewRef::new(settings, reference.draft_id)
                    .is_some_and(|r| r.server_hash == reference.server_hash)
            {
                return false;
            }
            let Some(result) = resp.reviews.iter().find(|result| {
                reference.draft_id == result.draft_id && self.console == result.console
            }) else { return false };
            self.status = match (result.status.as_str(), result.counted) {
                ("clean" | "late_approved", true) => DraftStatus::Sent,
                ("contamination_rejected", false) if self.status == DraftStatus::PendingReview => {
                    DraftStatus::NotCounted
                }
                _ => return false,
            };
            return true;
        }
        if !(self.status == DraftStatus::Pending
            || (self.status == DraftStatus::DeadExpired && self.pending_before_expiry))
            || !crate::claims::valid_code(&self.run_code)
        {
            return false;
        }
        let Some(assignment) = resp.assignments.iter().find(|a| {
            a.run_code.eq_ignore_ascii_case(&self.run_code)
                && (a.console == self.console || a.console == "BOTH")
                && a.expires_at > now
                && self.expires_at.is_some_and(|expiry| expiry < a.expires_at)
        }) else { return false };
        self.expires_at = Some(assignment.expires_at);
        self.pending_before_expiry = false;
        self.status = DraftStatus::Pending;
        true
    }

    pub fn countdown_secs(&self, now_unix: i64) -> Option<i64> {
        self.expires_at.map(|exp| (exp - now_unix).max(0))
    }
    pub fn total_replacements(&self) -> u64 {
        self.replacement_counts.values().sum()
    }
    pub fn file_text(&self, name: &str) -> Option<&str> {
        self.files.iter().find(|f| f.name == name).map(|f| f.text.as_str())
    }
    pub fn to_request(&self) -> DraftRequest {
        let mut files_map: BTreeMap<String, String> = BTreeMap::new();
        let mut logs: BTreeMap<String, String> = BTreeMap::new();
        for f in &self.files {
            if !f.text.is_empty() || f.name.to_lowercase().ends_with(".log") {
                files_map.insert(f.name.clone(), f.text.clone());
                if f.name.to_lowercase().ends_with(".log") {
                    logs.insert(f.name.clone(), f.text.clone());
                }
            }
        }
        DraftRequest {
            run_code: self.run_code.clone(),
            console: self.console.clone(),
            crashed: self.crashed,
            pc_info: self.pc_info.clone(),
            payload: Payload {
                avg_fps: self.stats.avg_fps,
                median_fps: self.stats.median_fps,
                median_ms: self.stats.median_ms,
                p95_ms: self.stats.p95_ms,
                p99_ms: self.stats.p99_ms,
                total_frames: self.stats.total_frames,
                samples: self.samples.clone(),
                passes: Vec::new(),
                logs,
                files: files_map,
                replacement_counts: self.replacement_counts.clone(),
                crash_summary: self.crash_summary.clone().or_else(|| {
                    if self.crashed {
                        let texts: Vec<&str> = self.files.iter().map(|f| f.text.as_str()).collect();
                        extract_crash_summary(&texts)
                    } else {
                        None
                    }
                }),
                pacing: None,
                stability: None,
                graphics: None,
                gates: None,
            },
        }
    }
}

#[derive(Debug)]
pub enum DraftError {
    Message(String),
    Io(std::io::Error),
    Client(ClientError),
    Json(String),
}
impl std::fmt::Display for DraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DraftError::Message(m) => write!(f, "{m}"),
            DraftError::Io(e) => write!(f, "{e}"),
            DraftError::Client(e) => write!(f, "{e}"),
            DraftError::Json(m) => write!(f, "json: {m}"),
        }
    }
}
impl std::error::Error for DraftError {}
impl From<std::io::Error> for DraftError {
    fn from(e: std::io::Error) -> Self {
        DraftError::Io(e)
    }
}
impl From<ClientError> for DraftError {
    fn from(e: ClientError) -> Self {
        DraftError::Client(e)
    }
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub include_screenshots: bool,
    pub crashed: bool,
    pub expires_at: Option<i64>,
}
impl Default for BuildOptions {
    fn default() -> Self {
        Self { include_screenshots: false, crashed: false, expires_at: None }
    }
}

#[derive(Debug, Clone)]
pub struct DraftQueue {
    pub dir: PathBuf,
}

impl DraftQueue {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
    pub fn default_dir() -> PathBuf {
        Settings::app_data_dir().join("drafts")
    }
    pub fn manifest_path(&self, id: &str) -> PathBuf {
        self.dir.join(id).join("manifest.json")
    }
    pub fn save(&self, draft: &Draft) -> Result<(), DraftError> {
        let path = self.manifest_path(&draft.id);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(draft).map_err(|e| DraftError::Json(e.to_string()))?;
        // Preserve the last usable manifest if a save is interrupted.
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        tmp.write_all(text.as_bytes())?;
        tmp.persist(&path).map_err(|e| e.error)?;
        Ok(())
    }
    pub fn load(&self, id: &str) -> Result<Draft, DraftError> {
        let text = std::fs::read_to_string(self.manifest_path(id))?;
        let mut draft: Draft = serde_json::from_str(&text).map_err(|e| DraftError::Json(e.to_string()))?;
        // Refresh expiry the same way list() does and persist the change so
        // both paths agree about the on-disk status. The freshly-read draft
        // is saved back whole, so a quarantined draft keeps its status and
        // PII counts until it actually expires.
        draft.refresh_kit_preview();
        let before = draft.status.clone();
        draft.refresh_expiry(chrono::Utc::now().timestamp());
        if draft.status != before {
            let _ = self.save(&draft);
        }
        Ok(draft)
    }
    pub fn list(&self) -> Vec<Draft> {
        let now = chrono::Utc::now().timestamp();
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for entry in rd.flatten() {
                let manifest = entry.path().join("manifest.json");
                if let Ok(text) = std::fs::read_to_string(&manifest) {
                    if let Ok(mut d) = serde_json::from_str::<Draft>(&text) {
                        d.refresh_kit_preview();
                        let before = d.status.clone();
                        d.refresh_expiry(now);
                        // Persist expiry transitions (best-effort) so load()
                        // and list() stay consistent. Saving the freshly
                        // read draft preserves quarantined status/counts.
                        if d.status != before {
                            let _ = self.save(&d);
                        }
                        out.push(d);
                    }
                }
            }
        }
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
        out
    }
    pub fn get(&self, id: &str) -> Option<Draft> {
        self.list().into_iter().find(|d| d.id == id)
    }
    /// Delete one draft's queue directory. Returns `true` when a draft was
    /// removed, `false` when no such draft exists.
    pub fn delete(&self, id: &str) -> Result<bool, DraftError> {
        if id.is_empty() || id.contains('/') || id.contains('\\') || id == "." || id == ".." {
            return Err(DraftError::Message(format!("invalid draft id: {id:?}")));
        }
        let path = self.dir.join(id);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => return Ok(false),
        };
        if meta.is_dir() && !meta.file_type().is_symlink() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
        Ok(true)
    }
}

#[derive(Debug, Clone)]
struct ExpandedFile {
    name: String,
    counts: BTreeMap<String, u64>,
    text: Option<String>,
}

fn make_preview(text: &str) -> String {
    text.chars().take(4000).collect()
}

fn scrub_bytes_file(name: &str, data: &[u8]) -> ExpandedFile {
    let ext = extension_of(name);
    // JSON escaping can hide local paths (including Windows named pipes)
    // until the receiver parses the manifest or pass receipts.
    if ext == ".json" {
        let decoded = decode_text_bytes(data);
        let (text, counts) = match serde_json::from_str::<Value>(&decoded) {
            Ok(parsed) if parsed.is_object() => {
                let (cleaned, counts) = scrub_pc_info(&parsed, &[]);
                (serde_json::to_string_pretty(&cleaned).unwrap_or_default(), counts)
            }
            Ok(parsed) => {
                let (cleaned, counts) = scrub_payload(&parsed, &[]);
                (serde_json::to_string_pretty(&cleaned).unwrap_or_default(), counts)
            }
            Err(_) => scrub_text(&decoded, &[]),
        };
        return ExpandedFile { name: name.to_string(), counts, text: Some(text) };
    }
    let has_nul = data.iter().take(512).any(|&b| b == 0);
    if is_text_ext(&ext) || data.starts_with(b"\xff\xfe") || data.starts_with(b"\xfe\xff") || (!is_binary_ext(&ext) && !has_nul) {
        let (text, counts) = scrub_text(&decode_text_bytes(data), &[]);
        ExpandedFile { name: name.to_string(), counts, text: Some(text) }
    } else {
        ExpandedFile { name: name.to_string(), counts: BTreeMap::new(), text: None }
    }
}

fn collect_zip(
    raw: &[u8],
    opts: &ScrubOptions,
    depth: usize,
    prefix: &str,
    budget: &mut usize,
    out: &mut Vec<ExpandedFile>,
) -> Result<(), DraftError> {
    if raw.len() > MAX_ZIP_BYTES {
        return Err(DraftError::Message(format!("Archive exceeds maximum compressed size ({MAX_ZIP_BYTES} bytes).")));
    }
    if depth > MAX_ZIP_DEPTH {
        return Err(DraftError::Message("Nested archive depth limit exceeded.".to_string()));
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(raw))
        .map_err(|e| DraftError::Message(format!("zip error: {e}")))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(DraftError::Message(format!("Archive exceeds maximum entry count ({MAX_ZIP_ENTRIES}).")));
    }
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| DraftError::Message(format!("zip error: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry
            .name()
            .map_err(|e| DraftError::Message(format!("invalid zip entry name: {e}")))?
            .into_owned();
        if entry.size() as usize > MAX_ZIP_MEMBER_BYTES {
            return Err(DraftError::Message(format!("Archive member {:?} exceeds size limit.", entry_name)));
        }
        let mut data: Vec<u8> = Vec::new();
        entry.read_to_end(&mut data)?;
        *budget += data.len();
        if *budget > MAX_ZIP_TOTAL_UNCOMPRESSED {
            return Err(DraftError::Message("Archive total uncompressed size limit exceeded.".to_string()));
        }
        let safe_name = sanitize_zip_member_name(&entry_name);
        if is_stripped_entry(&safe_name, opts) {
            continue;
        }
        let full_name = format!("{prefix}{safe_name}");
        if extension_of(&safe_name) == ".zip" {
            collect_zip(&data, opts, depth + 1, &format!("{full_name}/"), budget, out)?;
        } else {
            out.push(scrub_bytes_file(&full_name, &data));
        }
    }
    Ok(())
}

fn collect_dir(dir: &Path, base: &Path, opts: &ScrubOptions, out: &mut Vec<ExpandedFile>) -> Result<(), DraftError> {
    let mut entries: Vec<PathBuf> = Vec::new();
    fn walk(p: &Path, acc: &mut Vec<PathBuf>, visited: &mut BTreeSet<PathBuf>) -> std::io::Result<()> {
        // Guard symlink cycles: never descend into the same canonical
        // directory twice.
        let canonical = std::fs::canonicalize(p)?;
        if !visited.insert(canonical) {
            return Ok(());
        }
        for e in std::fs::read_dir(p)? {
            let e = e?;
            let path = e.path();
            let is_dir = match e.file_type() {
                Ok(ft) if ft.is_dir() => true,
                Ok(ft) if ft.is_symlink() => path.is_dir(),
                _ => false,
            };
            if is_dir {
                walk(&path, acc, visited)?;
            } else {
                acc.push(path);
            }
        }
        Ok(())
    }
    let mut visited: BTreeSet<PathBuf> = BTreeSet::new();
    walk(dir, &mut entries, &mut visited)?;
    entries.sort();
    for path in entries {
        let rel = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if is_stripped_entry(&rel, opts) {
            continue;
        }
        if extension_of(&rel) == ".zip" {
            let data = std::fs::read(&path)?;
            let mut budget = 0usize;
            collect_zip(&data, opts, 0, &format!("{rel}/"), &mut budget, out)?;
            continue;
        }
        let meta = std::fs::metadata(&path)?;
        if meta.len() as usize > MAX_FILE_BYTES {
            return Err(DraftError::Message(format!("File {:?} exceeds size limit.", path)));
        }
        let data = std::fs::read(&path)?;
        out.push(scrub_bytes_file(&rel, &data));
    }
    Ok(())
}

fn non_empty_str(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Hardware info for a draft. `pc-info.json` (official kit layout) wins,
/// but a FairBench result ZIP has no `pc-info.json`: it carries only
/// `manifest.json` with `gpuName` / `gpuDriver` / `osBuild`. Those fields
/// fill any still-empty slot (gpu = gpuName, driver = gpuDriver stored in
/// the flattened `extra.driver` key the tester bot's FairBench converter
/// emits, os = osBuild), plus the `systemSpecification` object some
/// manifests embed. Nothing is invented: a field the source does not
/// carry (cpu, ram, vram) stays empty/zero.
fn extract_pc_info(files: &[ExpandedFile]) -> PcInfo {
    let file_base = |name: &str| name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let mut pc = PcInfo::default();
    for f in files {
        if file_base(&f.name) == "pc-info.json" {
            if let Some(text) = &f.text {
                if let Ok(v) = serde_json::from_str::<Value>(text) {
                    pc = PcInfo::from_value(&v);
                    break;
                }
            }
        }
    }
    // Fallback / fill-missing: manifest.json / results_screen.json fields.
    for f in files {
        let base = file_base(&f.name);
        if base == "manifest.json" || base == "results_screen.json" {
            if let Some(text) = &f.text {
                if let Ok(v) = serde_json::from_str::<Value>(text) {
                    if pc.gpu.is_empty() {
                        if let Some(gpu) = non_empty_str(&v, &["gpuName", "gpu"]) {
                            pc.gpu = gpu;
                        }
                    }
                    if pc.cpu.is_empty() {
                        if let Some(cpu) = non_empty_str(&v, &["cpu"]) {
                            pc.cpu = cpu;
                        }
                    }
                    if pc.os.is_empty() {
                        if let Some(os) = non_empty_str(&v, &["os", "osBuild"]) {
                            pc.os = os;
                        }
                    }
                    if !pc.extra.contains_key("driver") {
                        if let Some(driver) =
                            non_empty_str(&v, &["gpuDriver", "driver", "driverVersion", "driver_version"])
                        {
                            pc.extra.insert("driver".to_string(), Value::String(driver));
                        }
                    }
                    if let Some(spec) = v.get("systemSpecification") {
                        if pc.gpu.is_empty() {
                            if let Some(gpu) = non_empty_str(spec, &["GPU Model"]) {
                                pc.gpu = gpu;
                            }
                        }
                        if pc.cpu.is_empty() {
                            if let Some(cpu) = non_empty_str(spec, &["CPU Model"]) {
                                pc.cpu = cpu;
                            }
                        }
                        if pc.os.is_empty() {
                            if let Some(os) = non_empty_str(spec, &["OS Version", "OS Name"]) {
                                pc.os = os;
                            }
                        }
                        if !pc.extra.contains_key("driver") {
                            if let Some(driver) = non_empty_str(spec, &["GPU Driver Version"]) {
                                pc.extra.insert("driver".to_string(), Value::String(driver));
                            }
                        }
                        if pc.vram_mb == 0 {
                            if let Some(vram) = spec.get("GPU Memory (MB)").and_then(|x| x.as_u64()) {
                                pc.vram_mb = vram;
                            }
                        }
                        if pc.ram_mb == 0 {
                            if let Some(ram) = spec.get("System Memory (MB)").and_then(|x| x.as_u64()) {
                                pc.ram_mb = ram;
                            }
                        }
                    }
                }
            }
        }
    }
    pc
}

fn find_number(v: &Value, keys: &[&str]) -> Option<f64> {
    match v {
        Value::Object(map) => {
            for k in keys {
                if let Some(n) = map.get(*k).and_then(|x| x.as_f64()) {
                    return Some(n);
                }
            }
            for child in map.values() {
                if let Some(n) = find_number(child, keys) {
                    return Some(n);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(|i| find_number(i, keys)),
        _ => None,
    }
}

fn extract_stats(files: &[ExpandedFile]) -> (FrameStats, Vec<f64>) {
    let mut samples: Vec<f64> = Vec::new();
    let mut avg_fps: Option<f64> = None;
    let mut total_frames: u64 = 0;
    for f in files {
        if extension_of(&f.name) == ".csv" {
            if let Some(text) = &f.text {
                let lines: Vec<&str> = text.lines().collect();
                if !lines.is_empty() {
                    let norm = |s: &str| s.trim().to_lowercase().replace(['_', '-', ' '], "");
                    let header: Vec<String> = lines[0].split(',').map(norm).collect();
                    let has_header = lines[0]
                        .split(',')
                        .any(|c| !c.trim().is_empty() && c.trim().parse::<f64>().is_err());
                    let preferred = header.iter().position(|h| {
                        h == "frametime"
                            || h == "frametimems"
                            || h == "msbetweenpresents"
                            || h.contains("frametime")
                            || h.contains("msbetweenpresents")
                    });
                    let parse_sample = |cols: &[&str], idx: usize| -> Option<f64> {
                        cols.get(idx)
                            .and_then(|c| c.trim().parse::<f64>().ok())
                            .filter(|v| *v > 0.0 && *v < 10000.0)
                    };
                    if let Some(idx) = preferred {
                        // Named frametime column wins; never read the frame
                        // index column (1, 2, 3...) as a sample.
                        for line in &lines[1..] {
                            let cols: Vec<&str> = line.split(',').collect();
                            if let Some(v) = parse_sample(&cols, idx) {
                                samples.push(v);
                            }
                        }
                    } else if has_header {
                        // No named frametime column: use the first column
                        // that is not an index/id/timestamp-style column.
                        let index_like = |h: &str| {
                            matches!(
                                h,
                                "frame" | "index" | "idx" | "id" | "row" | "rowindex" | "frameindex"
                                    | "framenumber" | "timestamp" | "time" | "count" | "number"
                            ) || h.contains("index")
                        };
                        let idx = header.iter().position(|h| !h.is_empty() && !index_like(h));
                        if let Some(idx) = idx {
                            for line in &lines[1..] {
                                let cols: Vec<&str> = line.split(',').collect();
                                if let Some(v) = parse_sample(&cols, idx) {
                                    samples.push(v);
                                }
                            }
                        }
                    } else {
                        for line in &lines {
                            let cols: Vec<&str> = line.split(',').collect();
                            for c in &cols {
                                if let Ok(v) = c.trim().parse::<f64>() {
                                    if v > 0.0 && v < 10000.0 {
                                        samples.push(v);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if extension_of(&f.name) == ".json" {
            if let Some(text) = &f.text {
                if let Ok(v) = serde_json::from_str::<Value>(text) {
                    if avg_fps.is_none() {
                        avg_fps = find_number(&v, &["avgFps", "avg_fps", "Average FPS"]);
                    }
                    if total_frames == 0 {
                        if let Some(n) = find_number(&v, &["totalRows", "validFrames", "total_frames", "Number of Frames"]) {
                            total_frames = n as u64;
                        }
                    }
                }
            }
        }
    }
    if !samples.is_empty() {
        let mut stats = compute_frame_stats(&samples);
        if total_frames > 0 {
            stats.total_frames = total_frames;
        }
        (stats, samples)
    } else {
        (
            FrameStats {
                avg_fps: avg_fps.unwrap_or(0.0),
                total_frames,
                ..Default::default()
            },
            Vec::new(),
        )
    }
}

/// Build a scrubbed local draft from a directory, ZIP, or single file.
/// Handles both clean runs and `failed_runs` crash bundles (--crashed).
pub fn build_draft(
    queue: &DraftQueue,
    input: &Path,
    run_code: &str,
    console: &str,
    options: &BuildOptions,
) -> Result<Draft, DraftError> {
    if !input.exists() {
        return Err(DraftError::Message(format!("input not found: {}", input.display())));
    }
    let console = normalize_draft_console(console)
        .ok_or_else(|| DraftError::Message(format!("invalid console {console:?}: expected S or X")))?;
    let opts = ScrubOptions { include_screenshots: options.include_screenshots };
    let mut expanded: Vec<ExpandedFile> = Vec::new();
    if input.is_dir() {
        collect_dir(input, input, &opts, &mut expanded)?;
    } else if extension_of(&input.to_string_lossy()) == ".zip" {
        let data = std::fs::read(input)?;
        let mut budget = 0usize;
        collect_zip(&data, &opts, 0, "", &mut budget, &mut expanded)?;
    } else {
        let meta = std::fs::metadata(input)?;
        if meta.len() as usize > MAX_FILE_BYTES {
            return Err(DraftError::Message(format!("Input file {:?} exceeds size limit.", input)));
        }
        let name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".to_string());
        if !is_stripped_entry(&name, &opts) {
            let data = std::fs::read(input)?;
            expanded.push(scrub_bytes_file(&name, &data));
        }
    }

    let mut replacement_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut draft_files: Vec<DraftFile> = Vec::new();
    for f in &expanded {
        for (k, v) in &f.counts {
            *replacement_counts.entry(k.clone()).or_insert(0) += *v;
        }
        let text = f.text.clone().unwrap_or_default();
        draft_files.push(DraftFile {
            name: f.name.clone(),
            counts: f.counts.clone(),
            preview: make_preview(&text),
            text,
        });
    }

    let pc_info = extract_pc_info(&expanded);
    let kit = crate::kit_result::inspect(&draft_files, &console)?;
    let crashed = options.crashed || kit.as_ref().is_some_and(|k| k.crashed);
    let (stats, samples) = match kit {
        Some(kit) => (if crashed { FrameStats::default() } else { kit.stats }, Vec::new()),
        None => extract_stats(&expanded),
    };
    let crash_summary = if crashed {
        let texts: Vec<&str> = expanded.iter().filter_map(|f| f.text.as_deref()).collect();
        extract_crash_summary(&texts)
    } else {
        None
    };
    let now = chrono::Utc::now().timestamp();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("{}|{}|{}|{}|{}", run_code, console, input.display(), now, nanos);
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    let hash = hex::encode(hasher.finalize());
    let id = format!("draft-{}-{}", now, &hash[..10]);

    let mut draft = Draft {
        id,
        run_code: run_code.to_string(),
        console: console.to_string(),
        crashed,
        status: DraftStatus::Pending,
        review: None,
        pending_before_expiry: false,
        created_at: now,
        expires_at: options.expires_at,
        mismatch_field: None,
        pii_counts: BTreeMap::new(),
        replacement_counts,
        files: draft_files,
        pc_info,
        stats,
        samples,
        last_error: None,
        source_path: input.display().to_string(),
        crash_summary,
    };

    // Pre-send PII gate on the exact payload that would be uploaded.
    let probe = json!({
        "pc_info": draft.pc_info.to_value(),
        "payload": {
            "files": draft.files.iter().filter(|f| !f.text.is_empty()).map(|f| (f.name.clone(), f.text.clone())).collect::<BTreeMap<_, _>>(),
            "replacement_counts": draft.replacement_counts,
        }
    });
    let findings = scan_payload_for_pii(&probe, &[]);
    if !findings.is_empty() {
        draft.status = DraftStatus::QuarantinedPii;
        draft.pii_counts = findings;
    }
    draft.refresh_expiry(now);
    queue.save(&draft)?;
    Ok(draft)
}

fn value_to_counts(map: &serde_json::Map<String, Value>) -> BTreeMap<String, u64> {
    map.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0))).collect()
}

/// Send one draft. Only `pending` drafts may be transmitted: expired drafts
/// are blocked locally (no socket) and return `DeadExpired`; every other
/// non-pending status (quarantined, sent, late-accepted, hardware mismatch)
/// is rejected with an explicit error before any socket is opened. A pending
/// draft whose payload still trips the pre-send PII scan is quarantined
/// locally instead of being sent.
pub fn send_draft(queue: &DraftQueue, client: &ActivityClient, draft: &mut Draft) -> Result<DraftStatus, DraftError> {
    let now = chrono::Utc::now().timestamp();
    draft.refresh_expiry(now);
    if draft.status == DraftStatus::DeadExpired {
        queue.save(draft)?;
        return Ok(DraftStatus::DeadExpired);
    }
    if draft.status != DraftStatus::Pending {
        return Err(DraftError::Message(format!(
            "draft {} cannot be sent: status is {} (only pending drafts may be sent); no network call made",
            draft.id,
            draft.status.as_str()
        )));
    }
    // Older drafts can predate JSON-aware scrubbing. Recheck decoded kit
    // values, raw file text and names before touching the network.
    let kit = crate::kit_result::inspect(&draft.files, &draft.console)?;
    let findings = if kit.is_none() {
        let request = draft.to_request();
        let probe = json!({"pc_info": request.pc_info.to_value(), "payload": request.payload});
        scan_payload_for_pii(&probe, &[])
    } else {
        let mut counts = scan_payload_for_pii(&draft.pc_info.to_value(), &[]);
        for file in &draft.files {
            for (key, n) in crate::scrub::scan_pii(&file.name, &[]) {
                *counts.entry(key).or_default() += n;
            }
            for (key, n) in crate::scrub::scan_entry_text(&file.name, &file.text) {
                *counts.entry(key).or_default() += n;
            }
        }
        counts
    };
    if !findings.is_empty() {
        draft.status = DraftStatus::QuarantinedPii;
        draft.pii_counts = findings;
        queue.save(draft)?;
        return Ok(DraftStatus::QuarantinedPii);
    }
    let delivery = if let Some(kit) = kit {
        // Kit captures can exceed the 4 MiB JSON route many times over.
        // The bot independently rechecks the kit and the claim from these files.
        let bytes = crate::kit_result::reviewed_zip(&draft.files)?;
        client.send_draft_zip(&bytes, "workbench-scrubbed.zip", &draft.run_code,
            Some(&draft.console), draft.crashed || kit.crashed)
            .and_then(|r| ActivityClient::draft_response(r.status, &r.body))
    } else {
        client.send_draft(&draft.to_request().to_value())
    };
    match delivery {
        Ok(resp) => {
            match resp.outcome {
                DraftSendOutcome::Accepted => draft.status = DraftStatus::Sent,
                DraftSendOutcome::PendingReview => draft.status = DraftStatus::PendingReview,
                DraftSendOutcome::NotCounted => draft.status = DraftStatus::NotCounted,
                DraftSendOutcome::LateAccepted => draft.status = DraftStatus::LateAccepted,
                DraftSendOutcome::Quarantined { pii_counts } => {
                    draft.status = DraftStatus::QuarantinedPii;
                    draft.pii_counts = value_to_counts(&pii_counts);
                }
                DraftSendOutcome::HardwareMismatch { field } => {
                    draft.status = DraftStatus::HardwareMismatch;
                    draft.mismatch_field = Some(field);
                }
            }
            if matches!(draft.status, DraftStatus::PendingReview | DraftStatus::LateAccepted) {
                draft.review = resp.raw["draft_id"]
                    .as_i64()
                    .and_then(|id| ReviewRef::new(&client.settings, id));
            }
            draft.last_error = None;
            queue.save(draft)?;
            Ok(draft.status.clone())
        }
        Err(e) => {
            draft.last_error = Some(e.to_string());
            let _ = queue.save(draft);
            Err(DraftError::Client(e))
        }
    }
}

#[derive(Debug, Clone)]
pub struct BatchResult {
    pub draft_id: String,
    pub status: Option<DraftStatus>,
    pub error: Option<String>,
}

/// Send every pending, non-expired draft in the queue.
pub fn batch_send_pending(queue: &DraftQueue, client: &ActivityClient) -> Vec<BatchResult> {
    let mut results = Vec::new();
    for mut draft in queue.list() {
        if draft.status != DraftStatus::Pending {
            continue;
        }
        let id = draft.id.clone();
        match send_draft(queue, client, &mut draft) {
            Ok(status) => results.push(BatchResult { draft_id: id, status: Some(status), error: None }),
            Err(e) => results.push(BatchResult { draft_id: id, status: None, error: Some(e.to_string()) }),
        }
    }
    results
}
