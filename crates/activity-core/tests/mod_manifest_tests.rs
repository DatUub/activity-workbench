// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::mod_manifest::{
    compute_mod_manifest_fingerprint, load_mod_manifest_file, parse_mod_manifest_bytes,
    ModManifestError, MAX_MOD_MANIFEST_BYTES,
};

fn sample_sha() -> String {
    "ab".repeat(32)
}

fn valid_json(sha: &str) -> String {
    format!(
        r##"{{
        "schema_version": 1,
        "id": "script-tweaks",
        "version": "0.4.4",
        "framework": {{ "name": "scripthook-vi", "version": ">=0.4.0" }},
        "builds": ["1.0.2.1"],
        "entry": "script_tweaks.asi",
        "sha256": "{sha}",
        "needs": ["camera", "weather"]
    }}"##
    )
}

#[test]
fn valid_manifest_parses_and_fingerprint_is_stable() {
    let manifest = parse_mod_manifest_bytes(valid_json(&sample_sha()).as_bytes()).unwrap();
    assert_eq!(manifest.id, "script-tweaks");
    assert_eq!(manifest.version, "0.4.4");
    assert_eq!(manifest.framework.name, "scripthook-vi");
    assert_eq!(manifest.framework.version.as_deref(), Some(">=0.4.0"));
    assert_eq!(manifest.builds, vec!["1.0.2.1".to_string()]);
    assert_eq!(manifest.entry, "script_tweaks.asi");
    assert_eq!(manifest.sha256, sample_sha());
    assert_eq!(
        manifest.needs,
        vec!["camera".to_string(), "weather".to_string()]
    );
    assert_eq!(manifest.features(), manifest.needs.as_slice());
    manifest.validate().unwrap();

    let fp = manifest.fingerprint();
    assert_eq!(fp.len(), 64);
    assert!(fp
        .bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert_eq!(fp, compute_mod_manifest_fingerprint(&manifest));

    // Same meaning, different key order, uppercase sha, extra fields,
    // and features spelled as "features" all land on the same fingerprint.
    let reordered = format!(
        r##"{{
        "unknown_future_field": true,
        "needs": ["weather", "camera", "camera"],
        "sha256": "{}",
        "entry_point": "script_tweaks.asi",
        "builds": ["1.0.2.1", "1.0.2.1"],
        "framework": "scripthook-vi",
        "version": "0.4.4",
        "id": "script-tweaks"
    }}"##,
        sample_sha().to_uppercase()
    );
    let other = parse_mod_manifest_bytes(reordered.as_bytes()).unwrap();
    assert_eq!(other.sha256, sample_sha());
    // The framework string form has no version requirement, so the
    // canonical forms differ only there and fingerprints must differ.
    assert_ne!(other.canonical_json(), manifest.canonical_json());
    assert_ne!(other.fingerprint(), fp);
    let same =
        parse_mod_manifest_bytes(valid_json(&sample_sha().to_uppercase()).as_bytes()).unwrap();
    assert_eq!(same.fingerprint(), fp);
}

#[test]
fn missing_id_and_missing_entry_are_rejected() {
    let no_id = br#"{
        "version": "1.0",
        "framework": {"name": "scripthook-vi"},
        "entry": "a.asi",
        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    }"#;
    assert!(matches!(
        parse_mod_manifest_bytes(no_id),
        Err(ModManifestError::MissingId)
    ));

    let no_entry = br#"{
        "id": "tweaks",
        "version": "1.0",
        "framework": {"name": "scripthook-vi"},
        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    }"#;
    assert!(matches!(
        parse_mod_manifest_bytes(no_entry),
        Err(ModManifestError::MissingEntry)
    ));
}

#[test]
fn bad_sha_and_bad_schema_are_rejected() {
    let bad_sha = valid_json("not-a-hash");
    assert!(matches!(
        parse_mod_manifest_bytes(bad_sha.as_bytes()),
        Err(ModManifestError::InvalidSha256(_))
    ));
    let short_sha = valid_json(&"a".repeat(63));
    assert!(matches!(
        parse_mod_manifest_bytes(short_sha.as_bytes()),
        Err(ModManifestError::InvalidSha256(_))
    ));
    let v2 = br#"{
        "schema_version": 2,
        "id": "tweaks",
        "version": "1.0",
        "framework": {"name": "scripthook-vi"},
        "entry": "a.asi",
        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    }"#;
    assert!(matches!(
        parse_mod_manifest_bytes(v2),
        Err(ModManifestError::UnsupportedSchemaVersion(Some(2)))
    ));
    let big = vec![b' '; MAX_MOD_MANIFEST_BYTES + 1];
    assert!(matches!(
        parse_mod_manifest_bytes(&big),
        Err(ModManifestError::TooLarge { .. })
    ));
    // A directory is rejected as a non-regular file.
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        load_mod_manifest_file(dir.path()),
        Err(ModManifestError::SymlinkOrNonRegularFile)
    ));
    let file = dir.path().join("mod.json");
    std::fs::write(&file, valid_json(&sample_sha())).unwrap();
    assert_eq!(load_mod_manifest_file(&file).unwrap().id, "script-tweaks");
}

#[test]
fn path_shaped_entry_and_bad_id_are_rejected() {
    let traversal = valid_json(&sample_sha()).replace("script_tweaks.asi", "../outside.asi");
    assert!(matches!(
        parse_mod_manifest_bytes(traversal.as_bytes()),
        Err(ModManifestError::InvalidEntry(_))
    ));
    let bad_id = valid_json(&sample_sha()).replace("script-tweaks", "bad/id");
    assert!(matches!(
        parse_mod_manifest_bytes(bad_id.as_bytes()),
        Err(ModManifestError::InvalidId(_))
    ));
}
