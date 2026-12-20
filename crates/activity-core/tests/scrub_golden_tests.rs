// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared Python/Rust scrub golden corpus (Rust side).
//!
//! The corpus JSON is mirrored byte-identically at
//! `activity-bot/tests/fixtures/scrub_golden.json` with a Python test
//! asserting the same expectations there. Every case asserts one shared
//! `expected` output; there are zero known divergences. Keep both copies
//! in sync when adding cases.

use serde_json::Value;
use std::path::PathBuf;
use activity_core::scrub::{scan_pii, scrub_text};

#[test]
fn system_prefix_exempt_only_when_followed_by_folder() {
    // Already-scrubbed system prefixes stay put: idempotent, scan clean.
    for clean in [
        r"C:\Program Files (x86)\[folder]",
        r"C:\Program Files\[folder] fps=60",
        r"C:/Program Files (x86)/[folder]",
        r"c:\program files (x86)\[folder]",
        r"C:\Windows\[folder] fps=60",
    ] {
        let (out, counts) = scrub_text(clean, &[]);
        assert_eq!(out, clean, "input={clean}");
        assert!(counts.is_empty(), "input={clean} counts={counts:?}");
        assert!(scan_pii(clean, &[]).is_empty(), "input={clean} must scan clean");
    }
    // Steam userdata still collapses to the preserved system prefix.
    let (out, _) = scrub_text(
        r"C:\Program Files (x86)\Steam\userdata\12345678\730\local\cfg\file.vdf",
        &[],
    );
    assert_eq!(out, r"C:\Program Files (x86)\[folder]");
    // Every other drive path still scrubs whole to [folder].
    for (input, gone) in [
        (r"D:\MySecret\foo", "MySecret"),
        (r"C:\Games\Private\foo", "Private"),
        (r"C:\Users\Ari\run.log fps=60", "Ari"),
        (r"C:\Windows\Temp\secret\file.log fps=60", "secret"),
        (r"C:\Program Files (x86)\Users\Ari\secret.log fps=60", "Ari"),
    ] {
        let (out, counts) = scrub_text(input, &[]);
        assert!(out.contains("[folder]") && !out.contains(gone), "input={input} out={out}");
        assert!(
            counts.get("folder_paths").copied().unwrap_or(0) >= 1,
            "input={input} counts={counts:?}"
        );
        assert!(!scan_pii(input, &[]).is_empty(), "input={input} must scan dirty");
    }
}

fn corpus() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("scrub_golden.json");
    let text = std::fs::read_to_string(&path).expect("scrub_golden.json corpus must exist");
    serde_json::from_str(&text).expect("scrub_golden.json must be valid JSON")
}

#[test]
fn golden_cases_match_expected_scan_clean_and_idempotent() {
    let corpus = corpus();
    let cases = corpus["cases"].as_array().expect("corpus cases array");
    assert!(cases.len() >= 12, "corpus should cover the agreed case set");
    for case in cases {
        let name = case["name"].as_str().unwrap_or("?");
        assert!(
            case.get("expected_by_impl").is_none(),
            "case {name} must not carry an expected_by_impl divergence"
        );
        let input = case["input"].as_str().expect("case input");
        let expected = case
            .get("expected")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("case {name} needs expected"));
        let (out, _counts) = scrub_text(input, &[]);
        assert_eq!(out, expected, "case {name}");
        assert!(scan_pii(&out, &[]).is_empty(), "case {name} must scan clean");
        let (again, _) = scrub_text(&out, &[]);
        assert_eq!(again, out, "case {name} must be idempotent");
    }
}
