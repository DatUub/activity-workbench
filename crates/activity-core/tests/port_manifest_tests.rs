// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::port_manifest::{
    compare_port_settings, compute_port_fingerprint, from_environment, load_port_manifest_file,
    parse_port_manifest_bytes, virage_known_port_stem, PortCompareOutcome, PortManifestError,
    PortSettings, PortSettingsSource, MAX_PORT_MANIFEST_BYTES,
};
use std::collections::BTreeMap;

#[test]
fn valid_manifest_parses_and_fingerprints_deterministically() {
    let raw = br#"{
        "schema_version": 1,
        "port": "vodka",
        "version": "0.7.6",
        "commit": "abc1234",
        "settings": {
            "vram_budget_mib": 12288,
            "upscaler": "fsr3",
            "frame_generation": false,
            "aspect": "21:9",
            "dropped_path": "C:\\Users\\Ari\\cache",
            "auth_token": "secret123"
        },
        "info": {
            "build_id": "b99f876b",
            "dxgi_budget_mib": 15100
        }
    }"#;
    let ps = parse_port_manifest_bytes(raw).unwrap();
    assert_eq!(ps.source, PortSettingsSource::Manifest);
    assert_eq!(ps.port.as_deref(), Some("vodka"));
    assert_eq!(ps.version.as_deref(), Some("0.7.6"));
    assert_eq!(ps.commit.as_deref(), Some("abc1234"));
    assert_eq!(ps.settings.get("vram_budget_mib").map(String::as_str), Some("12288"));
    assert_eq!(ps.settings.get("aspect").map(String::as_str), Some("21:9"));
    assert_eq!(ps.settings.get("frame_generation").map(String::as_str), Some("false"));
    assert!(!ps.settings.contains_key("dropped_path"));
    assert!(!ps.settings.contains_key("auth_token"));
    assert_eq!(ps.info.get("build_id").map(String::as_str), Some("b99f876b"));

    let fp = ps.fingerprint.clone().expect("fingerprint");
    assert!(fp.starts_with("port_cfg#") && fp.len() == "port_cfg#".len() + 12);
    assert_eq!(fp, compute_port_fingerprint("vodka", &ps.settings));

    // Order-independent BTreeMap hash check.
    let mut manual = BTreeMap::new();
    manual.insert("aspect".to_string(), "21:9".to_string());
    manual.insert("frame_generation".to_string(), "false".to_string());
    manual.insert("upscaler".to_string(), "fsr3".to_string());
    manual.insert("vram_budget_mib".to_string(), "12288".to_string());
    assert_eq!(fp, compute_port_fingerprint("vodka", &manual));
}

#[test]
fn oversized_and_bad_schema_manifest_rejected() {
    let big = vec![b' '; MAX_PORT_MANIFEST_BYTES + 1];
    assert!(matches!(
        parse_port_manifest_bytes(&big),
        Err(PortManifestError::TooLarge { .. })
    ));
    let v2 = br#"{"schema_version": 2, "port": "vodka", "settings": {}}"#;
    assert!(matches!(
        parse_port_manifest_bytes(v2),
        Err(PortManifestError::UnsupportedSchemaVersion(Some(2)))
    ));
    let no_port = br#"{"schema_version": 1, "port": "", "settings": {}}"#;
    assert!(matches!(
        parse_port_manifest_bytes(no_port),
        Err(PortManifestError::MissingPort)
    ));
    let dir = tempfile::tempdir().unwrap();
    let bad_path = dir.path().join("port.json");
    std::fs::write(&bad_path, v2).unwrap();
    assert!(matches!(
        load_port_manifest_file(&bad_path),
        Err(PortManifestError::UnsupportedSchemaVersion(Some(2)))
    ));
    // Directory is rejected as non-regular file.
    assert!(matches!(
        load_port_manifest_file(dir.path()),
        Err(PortManifestError::SymlinkOrNonRegularFile)
    ));
}

#[test]
fn env_fallback_filters_paths_dlls_and_secrets_for_xel_and_larp() {
    let xel_ps = from_environment(
        Some("xel"),
        [
            ("XEL_DATA_ROOT", r"D:\runs\xel"),
            ("XEL_STOP_FILE", r"D:\runs\xel\xel-stop"),
            ("XEL_DXIL_CACHE", r"D:\cache\dxil"),
            ("XEL_API_KEY", "abc"),
            ("XEL_UPSCALE_MODE", "fsr3"),
            ("XEL_ASPECT", "21:9"),
            ("LARP_IGNORE_OTHER_PORT", "1"),
            ("XEL_PROFILE_NAME", "custom"),
        ],
    );
    assert_eq!(xel_ps.source, PortSettingsSource::Environment);
    assert_eq!(xel_ps.settings.len(), 2);
    assert_eq!(xel_ps.settings.get("XEL_UPSCALE_MODE").map(String::as_str), Some("fsr3"));
    assert_eq!(xel_ps.settings.get("XEL_ASPECT").map(String::as_str), Some("21:9"));

    let larp_ps = from_environment(
        Some("larp"),
        [
            ("LARP_LOAD_DLLS", r"C:\virage.dll"),
            ("LARP_RT_HOLD_FRAMES", "60"),
            ("LARP_DROP_UNBUILT_RT", "1"),
            ("LARP_EXPANDED_ENV", "%LOCALAPPDATA%"),
        ],
    );
    assert_eq!(larp_ps.settings.len(), 2);
    assert!(!larp_ps.settings.contains_key("LARP_LOAD_DLLS"));
    assert!(!larp_ps.settings.contains_key("LARP_EXPANDED_ENV"));
}

#[test]
fn virage_known_port_stems_reject_xeleration() {
    assert_eq!(virage_known_port_stem("xel.exe"), Some("xel"));
    assert_eq!(virage_known_port_stem(r"D:\bin\xel-uma.exe"), Some("xel"));
    assert_eq!(virage_known_port_stem("xel_test.exe"), Some("xel"));
    assert_eq!(virage_known_port_stem("xeleration.exe"), None);
    assert_eq!(virage_known_port_stem("xcl.exe"), Some("xcl"));
    assert_eq!(virage_known_port_stem("larp.exe"), Some("larp"));
    assert_eq!(virage_known_port_stem("MiniXS.exe"), Some("minixs"));
    assert_eq!(virage_known_port_stem("vodka.exe"), Some("vodka"));
    assert_eq!(virage_known_port_stem("victory-amd.exe"), Some("victory"));
    assert_eq!(virage_known_port_stem("oceandrive.exe"), Some("victory"));
    assert_eq!(virage_known_port_stem("vertex.exe"), Some("victory"));
    assert_eq!(virage_known_port_stem("darner.exe"), Some("victory"));
    assert_eq!(virage_known_port_stem("vividia.exe"), Some("victory"));
    assert_eq!(virage_known_port_stem("revive.exe"), Some("victory"));
    assert_eq!(virage_known_port_stem("kelvaroq-engine.exe"), Some("kelvaroq"));
    assert_eq!(virage_known_port_stem("tequila.exe"), Some("tequila"));
    assert_eq!(virage_known_port_stem("mothercore.exe"), Some("mothercore"));
    assert_eq!(virage_known_port_stem("jaxe.exe"), Some("jaxe"));
    assert_eq!(virage_known_port_stem("vesper.exe"), Some("vesper"));
    assert_eq!(virage_known_port_stem("leonida.exe"), Some("mandy"));
    assert_eq!(virage_known_port_stem("mandy.exe"), Some("mandy"));
    assert_eq!(virage_known_port_stem("sixmoon-amd.exe"), Some("sixmoon"));
    assert_eq!(virage_known_port_stem("clancy-larp.exe"), Some("clancy"));
    assert_eq!(virage_known_port_stem("dagorhir.exe"), Some("dagorhir"));
    assert_eq!(virage_known_port_stem("funk-larp.exe"), Some("funk"));
    assert_eq!(virage_known_port_stem("shadder.exe"), Some("shadder"));
    assert_eq!(virage_known_port_stem("kaixabank.exe"), Some("kaixabank"));
    assert_eq!(virage_known_port_stem("cnf.exe"), Some("cnf"));
    assert_eq!(virage_known_port_stem("vibox.exe"), Some("vibox"));
    assert_eq!(virage_known_port_stem("legend.exe"), Some("legend"));
    assert_eq!(virage_known_port_stem("larpception.exe"), Some("larp"));
    assert_eq!(virage_known_port_stem("foxhound.exe"), Some("larp"));
    assert_eq!(virage_known_port_stem("unknown-port.exe"), None);
}

#[test]
fn env_prefixes_cover_all_port_families() {
    use activity_core::port_manifest::env_prefixes_for_port;
    assert_eq!(env_prefixes_for_port("victory"), &["VICTORY_"]);
    assert_eq!(env_prefixes_for_port("kelvaroq"), &["KELVAROQ_"]);
    assert_eq!(env_prefixes_for_port("tequila"), &["LARP_", "TEQUILA_"]);
    assert_eq!(env_prefixes_for_port("mothercore"), &["MOTHERCORE_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("jaxe"), &["JAXE_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("vesper"), &["VESPER_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("mandy"), &["LEONIDA_", "MANDY_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("sixmoon"), &["SIXMOON_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("xcl"), &["XCL_", "XEL_"]);
    assert_eq!(env_prefixes_for_port("clancy"), &["CLANCY_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("dagorhir"), &["DAGORHIR_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("funk"), &["FUNK_LARP_", "FUNK_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("shadder"), &["SHADDER_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("kaixabank"), &["KAIXABANK_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("cnf"), &["CNF_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("vibox"), &["VIBOX_", "LARP_"]);
    assert_eq!(env_prefixes_for_port("legend"), &["LEGEND_", "LARP_"]);
}

#[test]
fn compare_port_settings_covers_all_outcomes() {
    let a = from_environment(Some("vodka"), [("VODKA_A", "1"), ("LARP_X", "2")]);
    let b = from_environment(Some("vodka"), [("VODKA_A", "1"), ("LARP_X", "2")]);
    let c = from_environment(Some("vodka"), [("VODKA_A", "9"), ("LARP_X", "2"), ("LARP_Y", "3")]);
    let v = from_environment(Some("victory"), [("VICTORY_A", "1")]);

    assert_eq!(compare_port_settings(&a, &b), PortCompareOutcome::ComparableSamePort);
    assert_eq!(
        compare_port_settings(&a, &c),
        PortCompareOutcome::SettingsMismatch {
            port: "vodka".to_string(),
            differing_keys: vec!["LARP_Y".to_string(), "VODKA_A".to_string()],
        }
    );
    assert_eq!(
        compare_port_settings(&a, &v),
        PortCompareOutcome::DifferentPorts {
            port_a: "vodka".to_string(),
            port_b: "victory".to_string(),
        }
    );
    assert_eq!(
        compare_port_settings(&a, &PortSettings::unknown()),
        PortCompareOutcome::UnknownSource
    );
}
