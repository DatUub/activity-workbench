// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke test confirming `workbench-core` faithfully re-exports `activity-core`.

use workbench_core::{coverage, hardware, port_manifest, scoring, scrub, telemetry, transcript};

#[test]
fn reexports_match_activity_core() {
    let (cleaned, _) = scrub::scrub_text(r"C:\Users\Ari\run.log fps=30", &[]);
    assert!(cleaned.contains("[folder]") && !cleaned.contains("Ari"));

    let pack = scrub::pack_solid_7z_from_entries(&[("a.log".into(), b"fps=30".to_vec())]).unwrap();
    assert!(scrub::scan_7z_bytes(&pack, &[]).unwrap().is_empty());

    assert_eq!(hardware::vendor_from_pci_id(0x1002), Some("radeon"));
    assert_eq!(coverage::gate_penalty("fail", "hold", "fail", "fail"), 3);
    assert_eq!(scoring::rig_tier("AMD Radeon RX 9070 XT"), "High");
    assert_eq!(port_manifest::virage_known_port_stem("xel.exe"), Some("xel"));
    assert_eq!(port_manifest::virage_known_port_stem("xeleration.exe"), None);
    let parsed = transcript::parse_tester_transcript("GPU: Radeon (AMD)\nOS: Windows");
    assert!(parsed.requires_human_confirm);
    let _ = telemetry::GateEvidence::default();
}
