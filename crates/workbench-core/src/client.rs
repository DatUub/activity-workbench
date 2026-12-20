// SPDX-License-Identifier: GPL-3.0-or-later
//! Sync HTTP client for the `activity-bot/api_server.py` contract.
//!
//! Hard pre-socket guards: every method returns
//! [`ClientError::OptInDisabled`] before opening any socket when
//! `connect_activity` is off; `pair` additionally requires
//! `transparency_accepted`.

use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

/// Upper bound for HTTP response bodies read into memory.
pub const MAX_RESPONSE_BODY_BYTES: u64 = 4 * 1024 * 1024;

/// Upper bound for a raw draft ZIP uploaded via
/// [`ActivityClient::send_draft_zip`]. Mirrors the tester bot's 32 MiB
/// archive cap on `POST /api/v1/drafts/zip` so oversize payloads fail
/// locally (pre-socket) instead of being rejected after the upload.
pub const MAX_DRAFT_ZIP_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum ClientError {
    OptInDisabled,
    TransparencyNotAccepted,
    MissingToken,
    /// Non-2xx HTTP status with the parsed (or raw) body text.
    Status { status: u16, body: String },
    Network(String),
    Json(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::OptInDisabled => write!(f, "connect_activity is off (opt-in disabled); no network call made"),
            ClientError::TransparencyNotAccepted => write!(f, "transparency screen not accepted; pairing blocked"),
            ClientError::MissingToken => write!(f, "no pairing token stored"),
            ClientError::Status { status, body } => write!(f, "HTTP {status}: {body}"),
            ClientError::Network(m) => write!(f, "network error: {m}"),
            ClientError::Json(m) => write!(f, "json error: {m}"),
        }
    }
}
impl std::error::Error for ClientError {}

impl ClientError {
    pub fn status(&self) -> Option<u16> {
        match self {
            ClientError::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
    pub fn body(&self) -> Option<&str> {
        match self {
            ClientError::Status { body, .. } => Some(body),
            _ => None,
        }
    }
    pub fn body_value(&self) -> Option<Value> {
        match self {
            ClientError::Status { body, .. } => serde_json::from_str(body).ok(),
            _ => None,
        }
    }
    pub fn is_retryable(&self) -> bool {
        match self {
            ClientError::Network(_) => true,
            ClientError::Status { status, .. } => *status >= 500,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HealthResponse {
    pub ok: bool,
    #[serde(default)]
    pub athena_configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PairResponse {
    pub token: String,
    #[serde(default)]
    pub discord_id: String,
    #[serde(default)]
    pub transparency: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Assignment {
    pub claim_id: i64,
    pub build_id: i64,
    pub owner: String,
    pub repo: String,
    #[serde(default)]
    pub repo_url: String,
    pub console: String,
    pub run_code: String,
    #[serde(default)]
    pub snapshot_tag: String,
    #[serde(default)]
    pub snapshot_commit: String,
    #[serde(default)]
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssignmentsResponse {
    #[serde(default)]
    pub discord_id: String,
    #[serde(default)]
    pub assignments: Vec<Assignment>,
    #[serde(default)]
    pub reviews: Vec<ReviewResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReviewResult {
    pub draft_id: i64,
    pub console: String,
    pub status: String,
    pub counted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DraftSendOutcome {
    Accepted,
    LateAccepted,
    PendingReview,
    NotCounted,
    Quarantined { pii_counts: serde_json::Map<String, Value> },
    HardwareMismatch { field: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DraftSendResponse {
    pub status: u16,
    pub outcome: DraftSendOutcome,
    pub raw: Value,
}

/// Raw HTTP result of a multipart ZIP draft upload
/// ([`ActivityClient::send_draft_zip`]). The tester bot returns the same
/// JSON bodies as the JSON draft path (200 accepted / 202 late / 422
/// quarantined or hardware mismatch); the body is preserved verbatim so
/// callers can print or parse it without losing fields.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftZipResponse {
    pub status: u16,
    pub body: String,
}

fn sanitize_zip_file_name(file_name: &str) -> String {
    // Keep only the final path segment and strip characters that would
    // break the Content-Disposition header.
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let cleaned: String = base
        .chars()
        .map(|c| if matches!(c, '"' | '\r' | '\n') { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "draft.zip".to_string()
    } else {
        cleaned.to_string()
    }
}

fn normalize_zip_console(console: Option<&str>) -> Option<String> {
    let raw = console?.trim();
    if raw.is_empty() {
        return None;
    }
    match raw.to_ascii_uppercase().as_str() {
        "S" => Some("S".to_string()),
        "X" => Some("X".to_string()),
        _ => Some(raw.to_string()),
    }
}

/// Build a `multipart/form-data` body for `POST /api/v1/drafts/zip` by
/// hand (no multipart dependency): file part `zip` with the original
/// filename, text part `run_code`, and the optional `console` / `crashed`
/// text parts. Optional parts are omitted entirely when unset: in
/// particular `crashed=false` must NOT be sent, because the tester bot
/// derives the crashed flag from the FairBench ZIP contents when the
/// field is absent and an explicit `false` would override that.
pub fn build_draft_zip_multipart_body(
    zip_bytes: &[u8],
    file_name: &str,
    run_code: &str,
    console: Option<&str>,
    crashed: bool,
    boundary: &str,
) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    let push_text_part = |body: &mut Vec<u8>, name: &str, value: &str| {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    };
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"zip\"; filename=\"{}\"\r\n",
            sanitize_zip_file_name(file_name)
        )
        .as_bytes(),
    );
    body.extend_from_slice(b"Content-Type: application/zip\r\n\r\n");
    body.extend_from_slice(zip_bytes);
    body.extend_from_slice(b"\r\n");
    push_text_part(&mut body, "run_code", run_code.trim());
    if let Some(console) = normalize_zip_console(console) {
        push_text_part(&mut body, "console", &console);
    }
    if crashed {
        push_text_part(&mut body, "crashed", "true");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn draft_zip_boundary() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "----activity-workbench-{:x}-{:x}-{:x}",
        std::process::id(),
        nanos,
        seq
    )
}

pub struct ActivityClient {
    pub settings: Settings,
    agent: ureq::Agent,
}

impl ActivityClient {
    pub fn new(settings: Settings) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).build();
        Self { settings, agent }
    }

    pub fn with_settings(settings: Settings) -> Self {
        Self::new(settings)
    }

    fn guard_optin(&self) -> Result<(), ClientError> {
        if !self.settings.connect_activity {
            return Err(ClientError::OptInDisabled);
        }
        Ok(())
    }

    fn require_token(&self) -> Result<String, ClientError> {
        match &self.settings.token {
            Some(t) if !t.trim().is_empty() => Ok(t.clone()),
            _ => Err(ClientError::MissingToken),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.settings.base_url_trimmed(), path)
    }

    /// Run `op`; retry on network/5xx only when auto_send_runs is on.
    /// 401/404/409/422 are never retried.
    fn with_retry<T, F>(&self, mut op: F) -> Result<T, ClientError>
    where
        F: FnMut() -> Result<T, ClientError>,
    {
        let max_attempts: usize = if self.settings.auto_send_runs { 3 } else { 1 };
        let mut attempt = 0usize;
        loop {
            attempt += 1;
            match op() {
                Ok(v) => return Ok(v),
                Err(e) => {
                    if attempt >= max_attempts || !e.is_retryable() {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(40 * attempt as u64));
                }
            }
        }
    }

    fn read_error_body(resp: ureq::Response) -> String {
        // Cap error bodies too, truncating instead of failing so the HTTP
        // status and leading body text are preserved.
        let mut buf: Vec<u8> = Vec::new();
        let _ = resp.into_reader().take(MAX_RESPONSE_BODY_BYTES).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    }

    fn read_body_limited(resp: ureq::Response) -> Result<String, ClientError> {
        let mut buf: Vec<u8> = Vec::new();
        resp.into_reader()
            .take(MAX_RESPONSE_BODY_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| ClientError::Network(e.to_string()))?;
        if buf.len() as u64 > MAX_RESPONSE_BODY_BYTES {
            return Err(ClientError::Network(format!(
                "response body exceeds maximum size ({MAX_RESPONSE_BODY_BYTES} bytes)"
            )));
        }
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    fn call(&self, req: ureq::Request) -> Result<(u16, String), ClientError> {
        match req.call() {
            Ok(resp) => {
                let status = resp.status();
                let body = Self::read_body_limited(resp)?;
                Ok((status, body))
            }
            Err(ureq::Error::Status(status, resp)) => Err(ClientError::Status { status, body: Self::read_error_body(resp) }),
            Err(e) => Err(ClientError::Network(e.to_string())),
        }
    }

    pub fn health(&self) -> Result<HealthResponse, ClientError> {
        self.guard_optin()?;
        self.with_retry(|| {
            let req = self.agent.get(&self.url("/health"));
            let (_status, body) = self.call(req)?;
            serde_json::from_str(&body).map_err(|e| ClientError::Json(e.to_string()))
        })
    }

    pub fn pair(&self, code: &str, device_label: &str) -> Result<PairResponse, ClientError> {
        self.pair_with_hw_probe(code, device_label, None)
    }

    /// Pair with an optional privacy-clean hardware probe snapshot
    /// (`hw_probe` field, sent only when `Some`). The pre-socket guards are
    /// identical to [`Self::pair`]: opt-in first, then transparency.
    pub fn pair_with_hw_probe(
        &self,
        code: &str,
        device_label: &str,
        hw_probe: Option<Value>,
    ) -> Result<PairResponse, ClientError> {
        self.guard_optin()?;
        if !self.settings.transparency_accepted {
            return Err(ClientError::TransparencyNotAccepted);
        }
        let mut payload = json!({"code": code, "device_label": device_label});
        if let Some(hw) = hw_probe {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("hw_probe".to_string(), hw);
            }
        }
        self.with_retry(|| {
            let req = self.agent.post(&self.url("/luna/pair")).set("Content-Type", "application/json");
            let (_status, body) = self.call_with_json(req, &payload)?;
            serde_json::from_str(&body).map_err(|e| ClientError::Json(e.to_string()))
        })
    }

    fn call_with_bytes(&self, req: ureq::Request, bytes: &[u8]) -> Result<(u16, String), ClientError> {
        match req.send_bytes(bytes) {
            Ok(resp) => {
                let status = resp.status();
                let body = Self::read_body_limited(resp)?;
                Ok((status, body))
            }
            Err(ureq::Error::Status(status, resp)) => Err(ClientError::Status { status, body: Self::read_error_body(resp) }),
            Err(e) => Err(ClientError::Network(e.to_string())),
        }
    }

    fn call_with_json(&self, req: ureq::Request, payload: &Value) -> Result<(u16, String), ClientError> {
        match req.send_json(payload.clone()) {
            Ok(resp) => {
                let status = resp.status();
                let body = Self::read_body_limited(resp)?;
                Ok((status, body))
            }
            Err(ureq::Error::Status(status, resp)) => Err(ClientError::Status { status, body: Self::read_error_body(resp) }),
            Err(e) => Err(ClientError::Network(e.to_string())),
        }
    }

    pub fn unlink(&self) -> Result<bool, ClientError> {
        self.guard_optin()?;
        let token = self.require_token()?;
        self.with_retry(|| {
            let req = self
                .agent
                .post(&self.url("/luna/unlink"))
                .set("Authorization", &format!("Bearer {token}"))
                .set("Content-Type", "application/json");
            let (_status, body) = self.call_with_json(req, &json!({}))?;
            let v: Value = serde_json::from_str(&body).map_err(|e| ClientError::Json(e.to_string()))?;
            match v.get("unlinked").and_then(|x| x.as_bool()) {
                Some(b) => Ok(b),
                None => Err(ClientError::Json(
                    "unlink response missing boolean \"unlinked\" field".to_string(),
                )),
            }
        })
    }

    pub fn assignments(&self) -> Result<AssignmentsResponse, ClientError> {
        self.guard_optin()?;
        let token = self.require_token()?;
        self.with_retry(|| {
            let req = self.agent.get(&self.url("/luna/assignments")).set("Authorization", &format!("Bearer {token}"));
            let (_status, body) = self.call(req)?;
            serde_json::from_str(&body).map_err(|e| ClientError::Json(e.to_string()))
        })
    }

    /// Share only non-ranking frame statistics for a verified assignment.
    pub fn send_camera_summary(&self, flight: &crate::flight::FlightResult) -> Result<(), ClientError> {
        self.guard_optin()?;
        let token = self.require_token()?;
        let receipt = flight.receipt().ok_or_else(|| ClientError::Json("No shareable camera receipt".into()))?;
        let req = self.agent.post(&self.url("/api/v1/flights"))
            .set("Authorization", &format!("Bearer {token}")).set("Content-Type", "application/json");
        let (_, body) = self.call_with_json(req, &receipt)?;
        let ack: Value = serde_json::from_str(&body).map_err(|e| ClientError::Json(e.to_string()))?;
        if ack["status"] != "recorded" || ack["ranking_eligible"] != false || ack["claim_id"] != receipt["claim_id"] || ack["console"] != receipt["console"] {
            return Err(ClientError::Json("Unrecognized camera acknowledgment".into()));
        }
        Ok(())
    }

    /// POST /luna/drafts. 422 quarantine/hardware mismatch maps to a draft outcome.
    pub fn send_draft(&self, payload: &Value) -> Result<DraftSendResponse, ClientError> {
        self.guard_optin()?;
        let token = self.require_token()?;
        // Draft sends retry only under auto_send_runs via with_retry, and
        // 422 (quarantine / hardware mismatch) is never retryable there.
        let result = self.with_retry(|| {
            let req = self
                .agent
                .post(&self.url("/luna/drafts"))
                .set("Authorization", &format!("Bearer {token}"))
                .set("Content-Type", "application/json");
            self.call_with_json(req, payload)
        });
        match result {
            Ok((status, body)) => Self::draft_response(status, &body),
            Err(ClientError::Status { status: 422, body }) => Self::draft_response(422, &body),
            Err(e) => Err(e),
        }
    }

    /// POST /api/v1/drafts/zip (multipart): upload a raw result ZIP
    /// (official kit or FairBench kit) with a `zip` file part, a
    /// `run_code` text field, and optional `console` / `crashed` text
    /// fields (omitted when unset; see
    /// [`build_draft_zip_multipart_body`]). Official kit ZIPs carry their
    /// run code in `run-info.json`, but FairBench ZIPs need the explicit
    /// `run_code` field, so an empty run code fails pre-socket here.
    ///
    /// Pre-socket guards match the other client methods: opt-in first,
    /// then token, then local payload validation. Retries follow
    /// `auto_send_runs` via `with_retry` (network/5xx only). HTTP 200,
    /// 202 and 422 (quarantine / hardware mismatch, which the bot records
    /// as a counts-only draft) return `Ok` with status + body preserved;
    /// other non-2xx statuses surface as `ClientError::Status`.
    ///
    /// The unified bot detects FairBench by its manifest even when build-info
    /// is present. Workbench sends only the locally reviewed text snapshot.
    pub fn send_draft_zip(
        &self,
        zip_bytes: &[u8],
        file_name: &str,
        run_code: &str,
        console: Option<&str>,
        crashed: bool,
    ) -> Result<DraftZipResponse, ClientError> {
        self.guard_optin()?;
        let token = self.require_token()?;
        if zip_bytes.is_empty() {
            return Err(ClientError::Json("zip payload is empty".to_string()));
        }
        if zip_bytes.len() > MAX_DRAFT_ZIP_BYTES {
            return Err(ClientError::Json(format!(
                "zip payload exceeds maximum size ({MAX_DRAFT_ZIP_BYTES} bytes)"
            )));
        }
        if run_code.trim().is_empty() {
            return Err(ClientError::Json(
                "run_code is required for a ZIP draft upload".to_string(),
            ));
        }
        let boundary = draft_zip_boundary();
        let body = build_draft_zip_multipart_body(
            zip_bytes,
            file_name,
            run_code,
            console,
            crashed,
            &boundary,
        );
        let result = self.with_retry(|| {
            let req = self
                .agent
                .post(&self.url("/api/v1/drafts/zip"))
                .timeout(Duration::from_secs(180))
                .set("Authorization", &format!("Bearer {token}"))
                .set(
                    "Content-Type",
                    &format!("multipart/form-data; boundary={boundary}"),
                );
            self.call_with_bytes(req, &body)
        });
        match result {
            Ok((status, body)) => Ok(DraftZipResponse { status, body }),
            Err(ClientError::Status { status: st, body }) if st == 422 => {
                Ok(DraftZipResponse { status: st, body })
            }
            Err(e) => Err(e),
        }
    }

    /// Map a draft-send response body to an outcome. Non-JSON (or
    /// non-object) bodies are decode errors, never `Accepted`: a garbage
    /// `200` is a JSON error and a garbage/other `422` stays an HTTP status
    /// error carrying the raw body.
    pub(crate) fn draft_response(status: u16, body: &str) -> Result<DraftSendResponse, ClientError> {
        let raw: Value = serde_json::from_str(body).map_err(|e| {
            if status == 422 {
                ClientError::Status { status, body: body.to_string() }
            } else {
                ClientError::Json(format!("invalid JSON in HTTP {status} response: {e}"))
            }
        })?;
        if !raw.is_object() {
            return Err(if status == 422 {
                ClientError::Status { status, body: body.to_string() }
            } else {
                ClientError::Json(format!("non-object JSON in HTTP {status} response"))
            });
        }
        let outcome = if status == 202 && raw["contamination_pending"] == true {
            DraftSendOutcome::PendingReview
        } else if status == 202 && raw["late"] == true {
            DraftSendOutcome::LateAccepted
        } else if raw.get("quarantined").and_then(|v| v.as_bool()).unwrap_or(false) {
            let counts = raw
                .get("pii_counts")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            DraftSendOutcome::Quarantined { pii_counts: counts }
        } else if raw.get("error").and_then(|v| v.as_str()) == Some("hardware_profile_mismatch") {
            let field = raw.get("field").and_then(|v| v.as_str()).unwrap_or("gpu").to_string();
            DraftSendOutcome::HardwareMismatch { field }
        } else if status == 422 {
            return Err(ClientError::Status { status, body: body.to_string() });
        } else {
            if status != 200 || raw["accepted"] != true {
                return Err(ClientError::Json("The bot did not confirm draft acceptance".into()));
            }
            if raw["counts_toward_coverage"] == false || raw["crashed"] == true || raw["dirty_parity"] == true {
                DraftSendOutcome::NotCounted
            } else {
                DraftSendOutcome::Accepted
            }
        };
        Ok(DraftSendResponse { status, outcome, raw })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_body_frames_file_and_text_parts() {
        let body = build_draft_zip_multipart_body(
            b"PK\x03\x04zipbytes",
            "fairbench_run.zip",
            " AV-42 ",
            Some("x"),
            false,
            "TESTBOUNDARY",
        );
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.starts_with("--TESTBOUNDARY\r\n"), "body={text:?}");
        assert!(text.ends_with("--TESTBOUNDARY--\r\n"), "body={text:?}");
        assert!(
            text.contains("name=\"zip\"; filename=\"fairbench_run.zip\""),
            "body={text:?}"
        );
        assert!(text.contains("Content-Type: application/zip"), "body={text:?}");
        assert!(text.contains("name=\"run_code\"\r\n\r\nAV-42\r\n"), "body={text:?}");
        assert!(text.contains("name=\"console\"\r\n\r\nX\r\n"), "body={text:?}");
        // crashed=false is omitted so the bot can derive it from the ZIP.
        assert!(!text.contains("name=\"crashed\""), "body={text:?}");
    }

    #[test]
    fn multipart_body_includes_crashed_only_when_true() {
        let body = build_draft_zip_multipart_body(
            b"PK\x03\x04zipbytes",
            "run.zip",
            "AV-42",
            None,
            true,
            "TESTBOUNDARY",
        );
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.contains("name=\"crashed\"\r\n\r\ntrue\r\n"), "body={text:?}");
        assert!(!text.contains("name=\"console\""), "body={text:?}");
    }

    #[test]
    fn multipart_body_sanitizes_filename() {
        let body = build_draft_zip_multipart_body(
            b"PK\x03\x04zipbytes",
            "..\\evil\"name\r\n.zip",
            "AV-42",
            None,
            false,
            "TESTBOUNDARY",
        );
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(
            text.contains("filename=\"evil_name__.zip\""),
            "body={text:?}"
        );
        assert_eq!(sanitize_zip_file_name("  "), "draft.zip");
        assert_eq!(
            sanitize_zip_file_name("C:\\runs\\fairbench_x.zip"),
            "fairbench_x.zip"
        );
    }
}
