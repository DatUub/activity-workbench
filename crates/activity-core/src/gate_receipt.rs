//! Typed consumption of FairBench `gate_receipt.json` (schema v1) with
//! legacy fallback.
//!
//! The producer (`audit_gates.ps1`) historically emitted an unversioned
//! shape with no `parity` block and no per-gate manual-review flags.
//! Schema v1 additively emits `schema: "activity/gate-receipt"`,
//! `schemaVersion: 1`, an always-present `parity` block, and per-gate
//! `manualReviewRequired` booleans. Decoding mirrors the legacy-consumer
//! behaviour: anything that is not a well-formed v1 receipt (unversioned,
//! unknown/future `schemaVersion`, or a v1 shape that fails typed
//! decoding) falls back to [`GateReceipt::Legacy`] without error, so old
//! run folders stay readable. Syntactically malformed JSON is an `Err`,
//! never a panic.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Schema identifier emitted by the v1 producer.
pub const GATE_RECEIPT_SCHEMA: &str = "activity/gate-receipt";
/// The gate-receipt schema version this consumer understands.
pub const GATE_RECEIPT_SCHEMA_VERSION: u32 = 1;
/// Consumer-side note (gate-receipt item 4) shown when any gate needs a
/// manual review.
pub const GATE_MANUAL_REVIEW_NOTE: &str =
    "Static code-audit gates are verified manually; missing runtime counters do not fail a build.";
/// Alias for [`GATE_MANUAL_REVIEW_NOTE`].
pub const MANUAL_REVIEW_NOTE: &str = GATE_MANUAL_REVIEW_NOTE;

/// Canonical gate keys with display captions, in canonical order.
const GATE_DEFS: [(&str, &str); 5] = [
    ("G1", "G1 Pipelines"),
    ("G2", "G2 RT Geometry"),
    ("G3", "G3 Present Sync"),
    ("G4", "G4 Loops & Mesh"),
    ("Item5", "Item 5 - FG Counters"),
];

/// Keys whose legacy `HOLD` status is treated as manual review when no
/// explicit `manualReviewRequired` flag is present.
const LEGACY_MANUAL_HOLD_KEYS: [&str; 3] = ["G2", "G4", "Item5"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GateReceiptEntryV1 {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub detail: String,
    #[serde(rename = "manualReviewRequired", default)]
    pub manual_review_required: Option<bool>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GateParityV1 {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub detail: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GateReceiptGatesV1 {
    #[serde(rename = "G1", default)]
    pub g1: Option<GateReceiptEntryV1>,
    #[serde(rename = "G2", default)]
    pub g2: Option<GateReceiptEntryV1>,
    #[serde(rename = "G3", default)]
    pub g3: Option<GateReceiptEntryV1>,
    #[serde(rename = "G4", default)]
    pub g4: Option<GateReceiptEntryV1>,
    #[serde(rename = "Item5", default)]
    pub item5: Option<GateReceiptEntryV1>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl GateReceiptGatesV1 {
    fn get(&self, key: &str) -> Option<&GateReceiptEntryV1> {
        match key {
            "G1" => self.g1.as_ref(),
            "G2" => self.g2.as_ref(),
            "G3" => self.g3.as_ref(),
            "G4" => self.g4.as_ref(),
            "Item5" => self.item5.as_ref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GateReceiptV1 {
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(rename = "schemaVersion", default)]
    pub schema_version: Option<u64>,
    #[serde(rename = "generatedUtc", default)]
    pub generated_utc: String,
    #[serde(rename = "runDir", default)]
    pub run_dir: String,
    #[serde(default)]
    pub overall: String,
    #[serde(rename = "runStatus", default)]
    pub run_status: String,
    #[serde(default)]
    pub gates: GateReceiptGatesV1,
    #[serde(default)]
    pub parity: Option<GateParityV1>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One gate row in canonical display form, extracted uniformly from both
/// v1 and legacy receipts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GateEntryView {
    pub key: String,
    pub caption: String,
    /// Raw producer status, uppercased; `"-"` when absent/empty.
    pub status: String,
    pub detail: String,
    pub manual_review_required: Option<bool>,
    pub effective_manual_review: bool,
    pub extra: BTreeMap<String, Value>,
}

impl GateEntryView {
    /// `"MANUAL"` when this gate needs manual review, else the raw status.
    pub fn display_status(&self) -> String {
        display_status(self)
    }
}

/// Returns `"MANUAL"` when `entry` has an effective manual-review flag
/// (explicit v1 flag, or the legacy HOLD heuristic), else the raw status.
pub fn display_status(entry: &GateEntryView) -> String {
    if entry.effective_manual_review {
        "MANUAL".to_string()
    } else if entry.status.trim().is_empty() {
        "-".to_string()
    } else {
        entry.status.clone()
    }
}

/// A decoded gate receipt: typed v1, or the raw legacy JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum GateReceipt {
    V1(GateReceiptV1),
    Legacy(Value),
}

fn schema_version_of(value: &Value) -> Option<u64> {
    let obj = value.as_object()?;
    let version = obj.get("schemaVersion")?;
    if let Some(v) = version.as_u64() {
        return Some(v);
    }
    if let Some(v) = version.as_i64() {
        if v >= 0 {
            return Some(v as u64);
        }
    }
    if let Some(v) = version.as_f64() {
        if v.fract() == 0.0 && v >= 0.0 {
            return Some(v as u64);
        }
    }
    None
}

fn non_empty_trimmed(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn value_as_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => non_empty_trimmed(s),
        _ => None,
    }
}

fn effective_manual_review(key: &str, status_upper: &str, flag: Option<bool>) -> bool {
    match flag {
        Some(b) => b,
        None => status_upper == "HOLD" && LEGACY_MANUAL_HOLD_KEYS.contains(&key),
    }
}

fn normalize_status(raw: &str) -> String {
    let upper = raw.trim().to_ascii_uppercase();
    if upper.is_empty() {
        "-".to_string()
    } else {
        upper
    }
}

/// Decode a `gate_receipt.json` payload.
///
/// Well-formed v1 (`schemaVersion: 1`) decodes to [`GateReceipt::V1`];
/// unversioned, unknown-version, or mistyped-v1 payloads fall back to
/// [`GateReceipt::Legacy`] without error. Malformed JSON returns `Err`.
pub fn decode_gate_receipt(json: &str) -> Result<GateReceipt, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|e| format!("invalid gate receipt JSON: {e}"))?;
    if schema_version_of(&value) == Some(GATE_RECEIPT_SCHEMA_VERSION as u64) {
        match serde_json::from_value::<GateReceiptV1>(value.clone()) {
            Ok(v1) => return Ok(GateReceipt::V1(v1)),
            Err(_) => return Ok(GateReceipt::Legacy(value)),
        }
    }
    Ok(GateReceipt::Legacy(value))
}

impl GateReceipt {
    pub fn is_v1(&self) -> bool {
        matches!(self, GateReceipt::V1(_))
    }

    pub fn is_legacy(&self) -> bool {
        matches!(self, GateReceipt::Legacy(_))
    }

    /// Overall verdict (`PASS`/`HOLD`/`REJECT`), if recorded.
    pub fn overall(&self) -> Option<String> {
        match self {
            GateReceipt::V1(v1) => non_empty_trimmed(&v1.overall),
            GateReceipt::Legacy(v) => value_as_string(v.get("overall")),
        }
    }

    /// Recorded run status (`runStatus` / run-summary `overallStatus`).
    pub fn run_status(&self) -> Option<String> {
        match self {
            GateReceipt::V1(v1) => non_empty_trimmed(&v1.run_status),
            GateReceipt::Legacy(v) => value_as_string(v.get("runStatus")),
        }
    }

    /// Producer timestamp string (`generatedUtc`), if recorded.
    pub fn generated_utc(&self) -> Option<String> {
        match self {
            GateReceipt::V1(v1) => non_empty_trimmed(&v1.generated_utc),
            GateReceipt::Legacy(v) => value_as_string(v.get("generatedUtc")),
        }
    }

    /// Parity `(status, detail)` when a parity block is recorded.
    pub fn parity(&self) -> Option<(String, String)> {
        match self {
            GateReceipt::V1(v1) => v1
                .parity
                .as_ref()
                .map(|p| (normalize_status(&p.status), p.detail.trim().to_string())),
            GateReceipt::Legacy(v) => {
                let parity = v.get("parity")?;
                match parity {
                    Value::Object(_) => {
                        let status = value_as_string(parity.get("status"))
                            .map(|s| s.to_ascii_uppercase())
                            .unwrap_or_else(|| "-".to_string());
                        let detail = value_as_string(parity.get("detail")).unwrap_or_default();
                        Some((status, detail))
                    }
                    Value::String(s) => Some((normalize_status(s), String::new())),
                    _ => None,
                }
            }
        }
    }

    /// All five gates in canonical order; missing gates get status `"-"`.
    pub fn gate_entries(&self) -> Vec<GateEntryView> {
        GATE_DEFS
            .iter()
            .map(|(key, caption)| self.gate_entry(key, caption))
            .collect()
    }

    fn gate_entry(&self, key: &str, caption: &str) -> GateEntryView {
        match self {
            GateReceipt::V1(v1) => match v1.gates.get(key) {
                Some(entry) => {
                    let status = normalize_status(&entry.status);
                    let flag = entry.manual_review_required;
                    GateEntryView {
                        key: key.to_string(),
                        caption: caption.to_string(),
                        status: status.clone(),
                        detail: entry.detail.trim().to_string(),
                        manual_review_required: flag,
                        effective_manual_review: effective_manual_review(key, &status, flag),
                        extra: entry.extra.clone(),
                    }
                }
                None => GateEntryView {
                    key: key.to_string(),
                    caption: caption.to_string(),
                    status: "-".to_string(),
                    detail: String::new(),
                    manual_review_required: None,
                    effective_manual_review: false,
                    extra: BTreeMap::new(),
                },
            },
            GateReceipt::Legacy(v) => {
                let empty_obj = serde_json::Map::new();
                let gates = v
                    .get("gates")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty_obj);
                let raw = gates.get(key);
                let (status_raw, detail, flag, extra) = match raw {
                    Some(Value::Object(obj)) => {
                        let status = value_as_string(obj.get("status")).unwrap_or_default();
                        let detail = value_as_string(obj.get("detail")).unwrap_or_default();
                        let flag = obj.get("manualReviewRequired").and_then(Value::as_bool);
                        let extra: BTreeMap<String, Value> = obj
                            .iter()
                            .filter(|(k, _)| {
                                !matches!(k.as_str(), "status" | "detail" | "manualReviewRequired")
                            })
                            .map(|(k, val)| (k.clone(), val.clone()))
                            .collect();
                        (status, detail, flag, extra)
                    }
                    Some(Value::String(s)) => (s.clone(), String::new(), None, BTreeMap::new()),
                    _ => (String::new(), String::new(), None, BTreeMap::new()),
                };
                let status = normalize_status(&status_raw);
                GateEntryView {
                    key: key.to_string(),
                    caption: caption.to_string(),
                    effective_manual_review: effective_manual_review(key, &status, flag),
                    status,
                    detail,
                    manual_review_required: flag,
                    extra,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry<'a>(receipt: &'a GateReceipt, key: &str) -> GateEntryView {
        receipt
            .gate_entries()
            .into_iter()
            .find(|e| e.key == key)
            .expect("canonical gate present")
    }

    const V1_JSON: &str = r#"{
        "schema": "activity/gate-receipt",
        "schemaVersion": 1,
        "generatedUtc": "2026-12-19T00:00:00Z",
        "runDir": "C:\\runs\\fairbench_1",
        "overall": "HOLD",
        "runStatus": "COMPLETED",
        "futureField": {"x": 1},
        "parity": {"status": "PASS", "detail": "all counters held"},
        "gates": {
            "G1": {"status": "PASS", "detail": "pipelines ok", "producerExtra": 42},
            "G2": {"status": "hold", "detail": "rt counters missing"},
            "G3": {"status": "PASS", "detail": "present sync ok"},
            "G4": {"status": "PASS", "detail": "loops ok"},
            "Item5": {"status": "HOLD", "detail": "sdk counter not emitted"}
        }
    }"#;

    #[test]
    fn v1_parses_statuses_flags_parity_and_extras() {
        let receipt = decode_gate_receipt(V1_JSON).expect("v1 decodes");
        assert!(receipt.is_v1());
        assert_eq!(receipt.overall().as_deref(), Some("HOLD"));
        assert_eq!(receipt.run_status().as_deref(), Some("COMPLETED"));
        assert_eq!(
            receipt.generated_utc().as_deref(),
            Some("2026-12-19T00:00:00Z")
        );
        assert_eq!(
            receipt.parity(),
            Some(("PASS".to_string(), "all counters held".to_string()))
        );
        match &receipt {
            GateReceipt::V1(v1) => {
                assert_eq!(v1.schema.as_deref(), Some(GATE_RECEIPT_SCHEMA));
                assert_eq!(v1.schema_version, Some(1));
                assert!(v1.extra.contains_key("futureField"));
                let g1 = v1.gates.g1.as_ref().expect("G1 present");
                assert_eq!(g1.extra.get("producerExtra"), Some(&serde_json::json!(42)));
            }
            GateReceipt::Legacy(_) => panic!("expected V1"),
        }
        // Raw statuses are uppercased in the view.
        assert_eq!(entry(&receipt, "G2").status, "HOLD");
        assert_eq!(entry(&receipt, "G1").detail, "pipelines ok");
        // Canonical order and captions.
        let keys: Vec<String> = receipt
            .gate_entries()
            .iter()
            .map(|e| e.key.clone())
            .collect();
        assert_eq!(keys, vec!["G1", "G2", "G3", "G4", "Item5"]);
        assert_eq!(entry(&receipt, "G1").caption, "G1 Pipelines");
        assert_eq!(entry(&receipt, "Item5").caption, "Item 5 - FG Counters");
        assert!(entry(&receipt, "G1").extra.contains_key("producerExtra"));
    }

    #[test]
    fn legacy_unversioned_falls_back_and_heuristic_marks_manual_holds() {
        let legacy = r#"{
            "generatedUtc": "2026-01-01T00:00:00Z",
            "runDir": "C:\\runs\\fairbench_old",
            "overall": "HOLD",
            "runStatus": "COMPLETED",
            "gates": {
                "G1": {"status": "PASS", "detail": "ok"},
                "G2": {"status": "HOLD", "detail": "rt counters missing", "rt10sLines": 12},
                "G3": {"status": "HOLD", "detail": "present counters missing"},
                "G4": {"status": "HOLD", "detail": "mesh counters missing"},
                "Item5": {"status": "HOLD", "detail": "sdk counter not emitted"}
            }
        }"#;
        let receipt = decode_gate_receipt(legacy).expect("legacy decodes");
        assert!(receipt.is_legacy());
        assert_eq!(receipt.overall().as_deref(), Some("HOLD"));
        assert_eq!(receipt.parity(), None);
        for key in ["G2", "G4", "Item5"] {
            let e = entry(&receipt, key);
            assert!(e.effective_manual_review, "{key} HOLD should be manual");
            assert_eq!(display_status(&e), "MANUAL");
            assert_eq!(e.display_status(), "MANUAL");
            assert_eq!(e.status, "HOLD");
        }
        assert_eq!(
            entry(&receipt, "G2").extra.get("rt10sLines"),
            Some(&serde_json::json!(12))
        );
        // G3 HOLD has no legacy manual heuristic.
        let g3 = entry(&receipt, "G3");
        assert!(!g3.effective_manual_review);
        assert_eq!(display_status(&g3), "HOLD");
        assert!(!entry(&receipt, "G1").effective_manual_review);
    }

    #[test]
    fn legacy_parity_block_is_read_when_present() {
        let legacy = r#"{
            "overall": "PASS",
            "runStatus": "COMPLETED",
            "parity": {"status": "pass", "detail": "counters held"},
            "gates": {}
        }"#;
        let receipt = decode_gate_receipt(legacy).expect("legacy decodes");
        assert_eq!(
            receipt.parity(),
            Some(("PASS".to_string(), "counters held".to_string()))
        );
    }

    #[test]
    fn v1_explicit_false_overrides_legacy_heuristic() {
        let json = r#"{
            "schema": "activity/gate-receipt",
            "schemaVersion": 1,
            "overall": "HOLD",
            "runStatus": "COMPLETED",
            "parity": {"status": "HOLD", "detail": "counters missing"},
            "gates": {
                "G2": {"status": "HOLD", "detail": "rt counters missing", "manualReviewRequired": false}
            }
        }"#;
        let receipt = decode_gate_receipt(json).expect("v1 decodes");
        let g2 = entry(&receipt, "G2");
        assert_eq!(g2.manual_review_required, Some(false));
        assert!(!g2.effective_manual_review);
        assert_eq!(display_status(&g2), "HOLD");
    }

    #[test]
    fn v1_explicit_true_on_pass_shows_manual() {
        let json = r#"{
            "schema": "activity/gate-receipt",
            "schemaVersion": 1,
            "overall": "PASS",
            "runStatus": "COMPLETED",
            "parity": {"status": "PASS", "detail": ""},
            "gates": {
                "G2": {"status": "PASS", "detail": "rt ok", "manualReviewRequired": true}
            }
        }"#;
        let receipt = decode_gate_receipt(json).expect("v1 decodes");
        let g2 = entry(&receipt, "G2");
        assert_eq!(g2.manual_review_required, Some(true));
        assert!(g2.effective_manual_review);
        assert_eq!(display_status(&g2), "MANUAL");
        assert_eq!(g2.status, "PASS");
    }

    #[test]
    fn future_schema_version_falls_back_without_error() {
        let json = r#"{"schemaVersion": 99, "overall": "PASS", "runStatus": "COMPLETED", "gates": {"G1": {"status": "PASS", "detail": "ok"}}}"#;
        let receipt = decode_gate_receipt(json).expect("future version still decodes");
        assert!(receipt.is_legacy());
        assert_eq!(receipt.overall().as_deref(), Some("PASS"));
        assert_eq!(entry(&receipt, "G1").status, "PASS");
    }

    #[test]
    fn malformed_json_is_err_not_panic() {
        assert!(decode_gate_receipt("{not json").is_err());
        assert!(decode_gate_receipt("").is_err());
        assert!(decode_gate_receipt(r#"{"schemaVersion": 1,"#).is_err());
    }

    #[test]
    fn missing_gate_keys_are_tolerated() {
        let json = r#"{"schemaVersion": 1, "overall": "PASS", "parity": {"status": "PASS", "detail": "ok"}, "gates": {"G1": {"status": "PASS"}}}"#;
        let receipt = decode_gate_receipt(json).expect("sparse v1 decodes");
        assert_eq!(receipt.gate_entries().len(), 5);
        for key in ["G2", "G3", "G4", "Item5"] {
            let e = entry(&receipt, key);
            assert_eq!(e.status, "-");
            assert_eq!(e.detail, "");
            assert_eq!(e.manual_review_required, None);
            assert!(!e.effective_manual_review);
            assert_eq!(display_status(&e), "-");
        }
        // Legacy side tolerates a missing gates block entirely.
        let legacy = decode_gate_receipt(r#"{"overall": "PASS"}"#).expect("sparse legacy decodes");
        assert_eq!(legacy.gate_entries().len(), 5);
        assert_eq!(entry(&legacy, "G1").status, "-");
        assert_eq!(legacy.run_status(), None);
    }

    #[test]
    fn manual_review_note_text() {
        assert_eq!(
            GATE_MANUAL_REVIEW_NOTE,
            "Static code-audit gates are verified manually; missing runtime counters do not fail a build."
        );
    }
}
