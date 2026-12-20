// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::build_pin::{is_valid_http_url, BuildPin, BuildPinError, SaveMigrationState};
use std::str::FromStr;

fn sha_pair() -> (String, String) {
    ("cd".repeat(32), "ef".repeat(32))
}

#[test]
fn build_pin_validates_and_verifies_matching_hashes() {
    let (expected, _) = sha_pair();
    let pin = BuildPin::new(
        "vodka-0.8.1",
        "https://example.invalid/vodka.zip",
        expected.clone(),
        Some(expected.to_uppercase()),
        SaveMigrationState::Migrated,
    );
    pin.validate().unwrap();
    pin.check_expected_vs_actual().unwrap();
    assert!(pin.is_verified());
    assert_eq!(pin.save_migration_state.as_str(), "migrated");
}

#[test]
fn build_pin_rejects_bad_url_bad_sha_and_hash_mismatch() {
    let (expected, actual) = sha_pair();

    let bad_url = BuildPin::new(
        "vodka",
        "ftp://example.invalid/vodka.zip",
        expected.clone(),
        Some(expected.clone()),
        SaveMigrationState::Unknown,
    );
    assert!(matches!(
        bad_url.validate(),
        Err(BuildPinError::InvalidDownloadUrl(_))
    ));
    assert!(!is_valid_http_url("https://"));
    assert!(!is_valid_http_url("example.invalid/vodka.zip"));
    assert!(is_valid_http_url("http://example.invalid/vodka.zip"));

    let bad_sha = BuildPin::new(
        "vodka",
        "https://example.invalid/vodka.zip",
        "nope",
        None,
        SaveMigrationState::Pending,
    );
    assert!(matches!(
        bad_sha.validate(),
        Err(BuildPinError::InvalidExpectedSha256(_))
    ));
    assert!(matches!(
        bad_sha.check_expected_vs_actual(),
        Err(BuildPinError::InvalidExpectedSha256(_))
    ));

    let mismatch = BuildPin::new(
        "vodka",
        "https://example.invalid/vodka.zip",
        expected.clone(),
        Some(actual.clone()),
        SaveMigrationState::NotRequired,
    );
    assert!(matches!(
        mismatch.check_expected_vs_actual(),
        Err(BuildPinError::HashMismatch { .. })
    ));
    assert!(!mismatch.is_verified());

    let not_fetched = BuildPin::new(
        "vodka",
        "https://example.invalid/vodka.zip",
        expected,
        None,
        SaveMigrationState::Pending,
    );
    not_fetched.validate().unwrap();
    assert!(matches!(
        not_fetched.check_expected_vs_actual(),
        Err(BuildPinError::MissingActualSha256)
    ));
}

#[test]
fn save_migration_state_round_trips_and_rejects_unknown_words() {
    for state in [
        SaveMigrationState::NotRequired,
        SaveMigrationState::Pending,
        SaveMigrationState::Migrated,
        SaveMigrationState::Failed,
        SaveMigrationState::Unknown,
    ] {
        assert_eq!(SaveMigrationState::from_str(state.as_str()).unwrap(), state);
    }
    assert!(matches!(
        SaveMigrationState::from_str("half-done"),
        Err(BuildPinError::InvalidSaveMigrationState(_))
    ));
}
