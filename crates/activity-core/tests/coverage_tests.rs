// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::coverage::{
    compute_build_coverage, default_bonus_slots, effective_primary_oses, effective_primary_vendors,
    format_coverage_line, gate_penalty, open_consoles_for_setup, ActiveClaimRecord,
    BuildCoverageSpec, CountingTestRecord, TesterProfileSummary,
};
use activity_core::hardware::{
    classify_hw_mismatch, infer_gpu_vendor, normalize_gpu, normalize_os, vendor_from_pci_id,
    HardwareMismatchVerdict,
};
use serde_json::json;
use std::collections::BTreeMap;

fn base_build() -> BuildCoverageSpec {
    BuildCoverageSpec {
        repo: "mothercore".to_string(),
        repo_url: "https://github.com/motherforge/mothercore".to_string(),
        site_build_id: Some("mc-01".to_string()),
        status: "verified".to_string(),
        latest_release_tag: "v0.3.1".to_string(),
        release_carryover: false,
        os_support: vec!["windows".to_string()],
        gpu_support: vec!["geforce".to_string(), "radeon".to_string()],
        bonus_slots: BTreeMap::new(),
    }
}

#[test]
fn gate_penalties_match_site_and_keep_hold_free() {
    assert_eq!(gate_penalty("pass", "hold", "fail", "fail"), 0);
    assert_eq!(gate_penalty("fail", "hold", "pass", "pass"), 3);
    assert_eq!(gate_penalty("fail", "fail", "fail", "fail"), 6);
    assert_eq!(gate_penalty("unchecked", "unchecked", "unchecked", "unchecked"), 0);
}

#[test]
fn two_vendor_tier_pair_and_claim_locking() {
    let build = base_build();
    let nv_low = TesterProfileSummary {
        discord_id: "u1".into(),
        os: "windows".into(),
        gpu: "geforce".into(),
        tier: "low".into(),
    };
    let amd_high = TesterProfileSummary {
        discord_id: "u2".into(),
        os: "windows".into(),
        gpu: "radeon".into(),
        tier: "high".into(),
    };
    let amd_mid = TesterProfileSummary {
        discord_id: "u3".into(),
        os: "windows".into(),
        gpu: "radeon".into(),
        tier: "mid".into(),
    };

    // Empty build: everyone primary can claim S and X.
    assert_eq!(open_consoles_for_setup(&build, &[], &[], &nv_low), vec!["S", "X"]);

    // u1 claims S (nv low): nv cannot claim S again; amd_high can, amd_mid cannot.
    let claims = vec![ActiveClaimRecord {
        tester_id: "u1".into(),
        os: "windows".into(),
        gpu: "geforce".into(),
        tier: "low".into(),
        console: "S".into(),
        snapshot_tag: "v0.3.1".into(),
    }];
    assert_eq!(open_consoles_for_setup(&build, &[], &claims, &nv_low), vec!["X"]);
    assert_eq!(open_consoles_for_setup(&build, &[], &claims, &amd_high), vec!["S", "X"]);
    assert_eq!(open_consoles_for_setup(&build, &[], &claims, &amd_mid), vec!["X"]);

    // Counting tests: nv low + amd high satisfy S completely.
    let tests = vec![
        CountingTestRecord {
            tester_id: "u1".into(),
            os: "windows".into(),
            gpu: "geforce".into(),
            tier: "low".into(),
            console: "S".into(),
            release_tag: "v0.3.1".into(),
        },
        CountingTestRecord {
            tester_id: "u2".into(),
            os: "windows".into(),
            gpu: "radeon".into(),
            tier: "high".into(),
            console: "S".into(),
            release_tag: "v0.3.1".into(),
        },
    ];
    let cov = compute_build_coverage(&build, &tests);
    assert!(cov.by_os["windows"]["S"].complete);
    assert!(!cov.by_os["windows"]["X"].complete);
    assert!(!cov.complete);
    assert_eq!(open_consoles_for_setup(&build, &tests, &[], &amd_high), vec!["X"]);
}

#[test]
fn single_vendor_requires_distinct_testers_and_carryover_needs_one() {
    let mut build = base_build();
    build.gpu_support = vec!["radeon".into()];

    let t1 = CountingTestRecord {
        tester_id: "u1".into(),
        os: "windows".into(),
        gpu: "radeon".into(),
        tier: "mid".into(),
        console: "S".into(),
        release_tag: "v0.3.1".into(),
    };
    let cov1 = compute_build_coverage(&build, &[t1.clone()]);
    assert!(!cov1.by_os["windows"]["S"].complete);

    // Same tester cannot finish S alone even with compatible tier.
    let t1_dup = CountingTestRecord {
        tier: "mid".into(),
        ..t1.clone()
    };
    assert!(!compute_build_coverage(&build, &[t1.clone(), t1_dup]).by_os["windows"]["S"].complete);

    // Distinct tester with mid finishes mid+mid.
    let t2 = CountingTestRecord {
        tester_id: "u2".into(),
        ..t1.clone()
    };
    assert!(compute_build_coverage(&build, &[t1, t2]).by_os["windows"]["S"].complete);

    // Release carryover needs 1 fresh test matching latest_release_tag.
    build.release_carryover = true;
    build.latest_release_tag = "v0.3.2".into();
    let fresh = CountingTestRecord {
        tester_id: "u3".into(),
        os: "windows".into(),
        gpu: "radeon".into(),
        tier: "high".into(),
        console: "BOTH".into(),
        release_tag: "v0.3.2".into(),
    };
    let cov_co = compute_build_coverage(&build, &[fresh]);
    assert!(cov_co.complete);
    assert_eq!(cov_co.by_os["windows"]["S"].target, 1);
}

#[test]
fn b9_arc_and_macos_bonus_slots_never_block_primary() {
    let mut build = base_build();
    build.os_support = vec!["windows".into(), "macos".into()];
    build.gpu_support = vec!["geforce".into(), "radeon".into(), "arc".into()];

    assert_eq!(effective_primary_vendors(&build.gpu_support), vec!["geforce", "radeon"]);
    assert_eq!(effective_primary_oses(&build.os_support), vec!["windows"]);
    let defaults = default_bonus_slots(&build.os_support, &build.gpu_support);
    assert_eq!(defaults.get("arc").copied(), Some(1));
    assert_eq!(defaults.get("macos").copied(), Some(1));

    let arc_tester = TesterProfileSummary {
        discord_id: "arc1".into(),
        os: "windows".into(),
        gpu: "arc".into(),
        tier: "low".into(),
    };
    let mac_tester = TesterProfileSummary {
        discord_id: "mac1".into(),
        os: "macos".into(),
        gpu: "radeon".into(),
        tier: "mid".into(),
    };

    assert_eq!(open_consoles_for_setup(&build, &[], &[], &arc_tester), vec!["S", "X"]);
    assert_eq!(open_consoles_for_setup(&build, &[], &[], &mac_tester), vec!["S", "X"]);

    // Completing primary Windows (geforce low + radeon high on BOTH) marks build complete
    // even while Arc and macOS bonus slots remain 0/1.
    let primary_tests = vec![
        CountingTestRecord {
            tester_id: "nv1".into(),
            os: "windows".into(),
            gpu: "geforce".into(),
            tier: "low".into(),
            console: "BOTH".into(),
            release_tag: "v0.3.1".into(),
        },
        CountingTestRecord {
            tester_id: "amd1".into(),
            os: "windows".into(),
            gpu: "radeon".into(),
            tier: "high".into(),
            console: "BOTH".into(),
            release_tag: "v0.3.1".into(),
        },
    ];
    let cov = compute_build_coverage(&build, &primary_tests);
    assert!(cov.complete);
    assert_eq!(cov.bonus["arc"].count, 0);
    assert!(!cov.bonus["arc"].complete);
    assert_eq!(cov.bonus["macos"].count, 0);

    let line = format_coverage_line(&build, &cov, "https://activity.wtf");
    assert!(line.contains("Arc bonus 0/1"), "line={line}");
    assert!(line.contains("macOS bonus 0/1"), "line={line}");
    assert!(line.contains("[site](https://activity.wtf/builds/mc-01)"), "line={line}");

    // Arc-only and macOS-only builds stay primary.
    assert_eq!(effective_primary_vendors(&["arc".to_string()]), vec!["arc"]);
    assert_eq!(effective_primary_oses(&["macos".to_string()]), vec!["macos"]);
    assert!(default_bonus_slots(&["macos".to_string()], &["arc".to_string()]).is_empty());
}

#[test]
fn b5_split_hw_mismatch_and_pci_vendor_ids() {
    assert_eq!(vendor_from_pci_id(0x1002), Some("radeon"));
    assert_eq!(vendor_from_pci_id(0x10DE), Some("geforce"));
    assert_eq!(vendor_from_pci_id(0x8086), Some("arc"));
    assert_eq!(vendor_from_pci_id(0x1414), None);
    assert_eq!(normalize_gpu("AMD"), "radeon");
    assert_eq!(normalize_os("SteamOS 3.7"), "linux");
    assert_eq!(infer_gpu_vendor("Intel Arc B580"), "arc");

    let mut stored = BTreeMap::new();
    stored.insert("gpu".to_string(), json!("AMD Radeon RX 7800 XT"));
    stored.insert("cpu".to_string(), json!("AMD Ryzen 7 5800X3D"));
    stored.insert("ram".to_string(), json!("32768"));

    let mut os_flip = BTreeMap::new();
    os_flip.insert("os".to_string(), json!("Linux"));
    os_flip.insert("gpu".to_string(), json!("AMD Radeon RX 7800 XT"));
    assert_eq!(
        classify_hw_mismatch("windows", "radeon", &stored, &os_flip),
        HardwareMismatchVerdict::HardBlock {
            field: "os".to_string(),
            expected: "windows".to_string(),
            actual: "linux".to_string(),
        }
    );

    let mut vendor_flip = BTreeMap::new();
    vendor_flip.insert("os".to_string(), json!("Windows 11"));
    vendor_flip.insert("gpu".to_string(), json!("NVIDIA GeForce RTX 4070"));
    assert_eq!(
        classify_hw_mismatch("windows", "radeon", &stored, &vendor_flip),
        HardwareMismatchVerdict::HardBlock {
            field: "gpu".to_string(),
            expected: "radeon".to_string(),
            actual: "geforce".to_string(),
        }
    );

    let mut same_vendor_upgrade = BTreeMap::new();
    same_vendor_upgrade.insert("os".to_string(), json!("Windows 11"));
    same_vendor_upgrade.insert("gpu".to_string(), json!("AMD Radeon RX 9070 XT"));
    same_vendor_upgrade.insert("cpu".to_string(), json!("AMD Ryzen 7 5800X3D"));
    same_vendor_upgrade.insert("ram_mb".to_string(), json!(32768));
    match classify_hw_mismatch("windows", "radeon", &stored, &same_vendor_upgrade) {
        HardwareMismatchVerdict::UpgradeAlert { diffs } => {
            assert_eq!(diffs.len(), 1);
            assert!(diffs.contains_key("gpu"));
        }
        other => panic!("expected UpgradeAlert, got {other:?}"),
    }

    let mut match_info = BTreeMap::new();
    match_info.insert("os".to_string(), json!("Windows 11"));
    match_info.insert("gpu".to_string(), json!("amd radeon rx 7800 xt"));
    match_info.insert("cpu".to_string(), json!("AMD Ryzen 7 5800X3D"));
    match_info.insert("ram_mb".to_string(), json!(32768));
    assert_eq!(
        classify_hw_mismatch("windows", "radeon", &stored, &match_info),
        HardwareMismatchVerdict::Match
    );
}
