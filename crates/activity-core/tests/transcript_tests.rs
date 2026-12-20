// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::transcript::parse_tester_transcript;

#[test]
fn parses_full_bot1_transcript_with_multiline_specs_and_accept_log() {
    let raw = r#"Tester application · case 0042 · opened by TestPilot (123456789012345678) 2026-12-18 18:00 UTC

[2026-12-18 18:00] activity-bot: <@123456789012345678> <@&1582899826348130486>
    GPU: Radeon (AMD)
    Operating system: Windows
    2FA: confirmed on
    Discord handle: TestPilot
    Age (13+ required): 21
    Hardware Specifications: AMD Radeon RX 9070 XT 16GB,
    AMD Ryzen 7 5800X3D,
    Hardware Specifications (cont.): 32GB DDR4
    Do you currently work/own any builds?: No
    Average tests you can run per week?: 3-5 tests per week

Case log:
2026-12-18 18:00 UTC opened by TestPilot (123456789012345678)
2026-12-18 18:10 UTC accepted by LeadAri (987654321098765432)
"#;
    let parsed = parse_tester_transcript(raw);
    assert_eq!(parsed.case_id.as_deref(), Some("0042"));
    assert_eq!(parsed.discord_handle.as_deref(), Some("TestPilot"));
    assert_eq!(parsed.discord_id.as_deref(), Some("123456789012345678"));
    assert_eq!(parsed.age, Some(21));
    assert_eq!(parsed.gpu_vendor.as_deref(), Some("radeon"));
    assert_eq!(parsed.os_name.as_deref(), Some("windows"));
    assert!(parsed.twofa_confirmed);
    assert_eq!(parsed.parsed_gpu_model.as_deref(), Some("AMD Radeon RX 9070 XT 16GB"));
    assert_eq!(parsed.parsed_cpu_model.as_deref(), Some("AMD Ryzen 7 5800X3D"));
    assert_eq!(parsed.parsed_ram.as_deref(), Some("32GB DDR4"));
    assert_eq!(parsed.inferred_tier, "high");
    assert_eq!(parsed.tests_per_week.as_deref(), Some("3-5 tests per week"));
    assert_eq!(parsed.own_builds.as_deref(), Some("No"));
    assert!(parsed.accepted_in_log);
    assert!(parsed.warnings.is_empty(), "warnings={:?}", parsed.warnings);
    assert!(parsed.requires_human_confirm);
}

#[test]
fn parses_plain_kv_and_flags_vendor_conflict_and_underage() {
    let raw = "\
GPU: GeForce (NVIDIA)
OS: Linux
Age: 12
Specs: AMD Radeon RX 7800 XT, Ryzen 5 7600, 32GB
";
    let parsed = parse_tester_transcript(raw);
    assert_eq!(parsed.gpu_vendor.as_deref(), Some("geforce"));
    assert_eq!(parsed.os_name.as_deref(), Some("linux"));
    assert_eq!(parsed.age, Some(12));
    assert_eq!(parsed.inferred_tier, "mid");
    assert!(!parsed.accepted_in_log);
    assert!(parsed.requires_human_confirm);
    assert!(parsed.warnings.iter().any(|w| w.contains("below the 13+")));
    assert!(parsed.warnings.iter().any(|w| w.contains("conflicts with specs")));
}
