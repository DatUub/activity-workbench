//! Sync HTTP client for the `activity-bot/api_server.py` contract.
//!
//! Hard pre-socket guards: every method returns
//! [`ClientError::OptInDisabled`] before opening any socket when
//! `connect_activity` is off; `pair` additionally requires
//! `transparency_accepted`.

use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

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
}

#[derive(Debug, Clone, PartialEq)]
pub enum DraftSendOutcome {
    Accepted,
    LateAccepted,
    Quarantined { pii_counts: serde_json::Map<String, Value> },
    HardwareMismatch { field: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DraftSendResponse {
    pub status: u16,
    pub outcome: DraftSendOutcome,
    pub raw: Value,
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
        resp.into_string().unwrap_or_default()
    }

    fn call(&self, req: ureq::Request) -> Result<(u16, String), ClientError> {
        match req.call() {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.into_string().map_err(|e| ClientError::Network(e.to_string()))?;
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
        self.guard_optin()?;
        if !self.settings.transparency_accepted {
            return Err(ClientError::TransparencyNotAccepted);
        }
        let payload = json!({"code": code, "device_label": device_label});
        self.with_retry(|| {
            let req = self.agent.post(&self.url("/luna/pair")).set("Content-Type", "application/json");
            let (_status, body) = self.call_with_json(req, &payload)?;
            serde_json::from_str(&body).map_err(|e| ClientError::Json(e.to_string()))
        })
    }

    fn call_with_json(&self, req: ureq::Request, payload: &Value) -> Result<(u16, String), ClientError> {
        match req.send_json(payload.clone()) {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.into_string().map_err(|e| ClientError::Network(e.to_string()))?;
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
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            Ok(v.get("unlinked").and_then(|x| x.as_bool()).unwrap_or(false))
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

    /// POST /luna/drafts. 200/202 map to outcomes; 422 quarantine/hardware
    /// mismatch also map to outcomes (not errors) so drafts can record them.
    /// 401/404/409/5xx-after-retries surface as `ClientError::Status`.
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
            Ok((status, body)) => {
                let raw: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                Ok(Self::draft_response(status, raw))
            }
            Err(ClientError::Status { status: 422, body }) => {
                let raw: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                Ok(Self::draft_response(422, raw))
            }
            Err(e) => Err(e),
        }
    }

    fn draft_response(status: u16, raw: Value) -> DraftSendResponse {
        let outcome = if status == 202 {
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
        } else {
            DraftSendOutcome::Accepted
        };
        DraftSendResponse { status, outcome, raw }
    }
}
