#[path = "mock_server.rs"]
mod mock_server;

use mock_server::{assert_no_connection, bound_listener_no_accept, MockServer};
use serde_json::json;
use workbench_core::client::{ActivityClient, ClientError, DraftSendOutcome};
use workbench_core::settings::Settings;

fn settings_for(base: &str) -> Settings {
    let mut s = Settings::default();
    s.connect_activity = true;
    s.transparency_accepted = true;
    s.token = Some("tok-123".to_string());
    s.api_base_url = base.to_string();
    s.device_label = "test-device".to_string();
    s
}

#[test]
fn optin_disabled_never_opens_socket() {
    let (listener, base) = bound_listener_no_accept();
    let mut s = settings_for(&base);
    s.connect_activity = false;
    let client = ActivityClient::new(s);
    assert_eq!(client.health().unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.pair("AV-X", "dev").unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.unlink().unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.assignments().unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.send_draft(&json!({"run_code": "AV-1"})).unwrap_err(), ClientError::OptInDisabled);
    assert_no_connection(&listener);
}

#[test]
fn transparency_gate_blocks_pair_before_socket() {
    let (listener, base) = bound_listener_no_accept();
    let mut s = settings_for(&base);
    s.transparency_accepted = false;
    let client = ActivityClient::new(s);
    assert_eq!(client.pair("AV-X", "dev").unwrap_err(), ClientError::TransparencyNotAccepted);
    assert_no_connection(&listener);
}

#[test]
fn health_ok() {
    let server = MockServer::start(vec![(200, r#"{"ok":true,"athena_configured":true}"#.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let h = client.health().unwrap();
    assert!(h.ok && h.athena_configured);
    assert!(server.captured()[0].contains("GET /health"));
    server.finish();
}

#[test]
fn pair_ok_sends_code_and_label() {
    let server = MockServer::start(vec![(
        200,
        r#"{"token":"tok-abc","discord_id":"42","transparency":{"v":1}}"#.to_string(),
    )]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let resp = client.pair("CODE123", "my-device").unwrap();
    assert_eq!(resp.token, "tok-abc");
    assert_eq!(resp.discord_id, "42");
    let req = server.captured()[0].clone();
    assert!(req.contains("POST /luna/pair"), "req={req}");
    assert!(req.contains("\"CODE123\"") && req.contains("\"my-device\""), "req={req}");
    server.finish();
}

#[test]
fn pair_invalid_code_401() {
    let server = MockServer::start(vec![(401, r#"{"error":"invalid_or_expired_code"}"#.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let err = client.pair("BAD", "dev").unwrap_err();
    assert_eq!(err.status(), Some(401));
    server.finish();
}

#[test]
fn unlink_ok_with_bearer_token() {
    let server = MockServer::start(vec![(200, r#"{"unlinked":true}"#.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    assert!(client.unlink().unwrap());
    let req = server.captured()[0].clone();
    assert!(req.contains("POST /luna/unlink"));
    assert!(req.contains("Bearer tok-123"));
    server.finish();
}

#[test]
fn assignments_parse_including_both() {
    let body = r#"{"discord_id":"42","assignments":[{"claim_id":1,"build_id":2,"owner":"o","repo":"r","repo_url":"https://example.invalid/o/r","console":"BOTH","run_code":"AV-9","snapshot_tag":"v1","snapshot_commit":"abc","expires_at":4102444800}]}"#;
    let server = MockServer::start(vec![(200, body.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let resp = client.assignments().unwrap();
    assert_eq!(resp.discord_id, "42");
    assert_eq!(resp.assignments.len(), 1);
    assert_eq!(resp.assignments[0].console, "BOTH");
    assert_eq!(resp.assignments[0].run_code, "AV-9");
    server.finish();
}

fn draft_payload() -> serde_json::Value {
    json!({"run_code": "AV-1", "console": "S", "crashed": false, "pc_info": {"gpu": "RTX"}, "payload": {"files": {"a.log": "fps=60"}}})
}

#[test]
fn drafts_200_accepted() {
    let server = MockServer::start(vec![(200, r#"{"accepted":true}"#.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let resp = client.send_draft(&draft_payload()).unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.outcome, DraftSendOutcome::Accepted);
    assert!(server.captured()[0].contains("POST /luna/drafts"));
    server.finish();
}

#[test]
fn drafts_202_late_accepted() {
    let server = MockServer::start(vec![(202, r#"{"late":true,"awaiting_lead_override":true}"#.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let resp = client.send_draft(&draft_payload()).unwrap();
    assert_eq!(resp.status, 202);
    assert_eq!(resp.outcome, DraftSendOutcome::LateAccepted);
    server.finish();
}

#[test]
fn drafts_401_and_409_are_errors() {
    let server = MockServer::start(vec![
        (401, r#"{"error":"invalid_token"}"#.to_string()),
        (409, r#"{"error":"claim_not_accepting_drafts"}"#.to_string()),
    ]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    // auto_send off: 401 must not retry, so second response serves the 409 call.
    assert_eq!(client.send_draft(&draft_payload()).unwrap_err().status(), Some(401));
    assert_eq!(client.send_draft(&draft_payload()).unwrap_err().status(), Some(409));
    server.finish();
}

#[test]
fn drafts_422_quarantine_and_hardware_mismatch_outcomes() {
    let server = MockServer::start(vec![
        (422, r#"{"quarantined":true,"pii_counts":{"emails":2,"tokens":1}}"#.to_string()),
        (422, r#"{"error":"hardware_profile_mismatch","field":"gpu"}"#.to_string()),
        (422, r#"{"error":"hardware_profile_mismatch","field":"os"}"#.to_string()),
    ]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    let r1 = client.send_draft(&draft_payload()).unwrap();
    match r1.outcome {
        DraftSendOutcome::Quarantined { pii_counts } => {
            assert_eq!(pii_counts.get("emails").and_then(|v| v.as_u64()), Some(2));
        }
        other => panic!("expected quarantine, got {other:?}"),
    }
    let r2 = client.send_draft(&draft_payload()).unwrap();
    assert_eq!(r2.outcome, DraftSendOutcome::HardwareMismatch { field: "gpu".to_string() });
    let r3 = client.send_draft(&draft_payload()).unwrap();
    assert_eq!(r3.outcome, DraftSendOutcome::HardwareMismatch { field: "os".to_string() });
    server.finish();
}

#[test]
fn retry_500_then_200_only_when_auto_send_on() {
    // auto on: 500 then 200 succeeds with exactly 2 requests.
    let server = MockServer::start(vec![
        (500, "boom".to_string()),
        (200, r#"{"accepted":true}"#.to_string()),
    ]);
    let mut s = settings_for(&server.base_url);
    s.auto_send_runs = true;
    let client = ActivityClient::new(s);
    assert_eq!(client.send_draft(&draft_payload()).unwrap().status, 200);
    assert_eq!(server.request_count(), 2);
    server.finish();

    // auto off: single attempt.
    let server2 = MockServer::start(vec![(500, "boom".to_string())]);
    let client2 = ActivityClient::new(settings_for(&server2.base_url));
    assert_eq!(client2.send_draft(&draft_payload()).unwrap_err().status(), Some(500));
    assert_eq!(server2.request_count(), 1);
    server2.finish();
}

#[test]
fn retry_never_on_422_even_with_auto_send() {
    let server = MockServer::start(vec![(422, r#"{"quarantined":true,"pii_counts":{}}"#.to_string())]);
    let mut s = settings_for(&server.base_url);
    s.auto_send_runs = true;
    let client = ActivityClient::new(s);
    let resp = client.send_draft(&draft_payload()).unwrap();
    assert_eq!(resp.status, 422);
    assert_eq!(server.request_count(), 1);
    server.finish();
}
