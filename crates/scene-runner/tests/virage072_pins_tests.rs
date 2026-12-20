// SPDX-License-Identifier: GPL-3.0-or-later
use scene_runner::{
    build_virage072_command, convert_virage072_run, parse_virage072_run_json, virage_0_7_2_pin,
    Virage072CommandSpec, Virage072ConvertError, ViragePin, ViragePinError, VIRAGE072_PINNED_VERSION,
    VIRAGE_0_7_2_DLL_SHA256, VIRAGE_0_7_2_PIN, VIRAGE_0_7_2_RUNNER_EXE_NAME, VIRAGE_0_7_2_RUNNER_SHA256,
    VIRAGE_0_7_2_TRACK_FILE_SHA256, VIRAGE_0_7_2_TRACK_SHA256, VIRAGE_0_7_2_ZIP_NAME,
    VIRAGE_0_7_2_ZIP_SHA256,
};
use std::path::PathBuf;

fn assert_lower_hex64(field: &str, value: &str) {
    assert_eq!(value.len(), 64, "{field} must be 64 chars: {value:?}");
    assert!(
        value.bytes().all(|b| b.is_ascii_hexdigit()),
        "{field} must be hex: {value:?}"
    );
    assert_eq!(
        value,
        value.to_ascii_lowercase(),
        "{field} must be lowercase: {value:?}"
    );
}

#[test]
fn pinned_v072_pin_validates_with_exact_release_hashes() {
    let pin = virage_0_7_2_pin();
    pin.validate().expect("pinned v0.7.2 pin must validate");
    assert_eq!((*VIRAGE_0_7_2_PIN).clone(), pin);

    assert_eq!(pin.version, "0.7.2");
    assert_eq!(pin.version, VIRAGE072_PINNED_VERSION);

    assert_eq!(
        pin.zip_sha256,
        "f460b2c2f6192d60245040e6ea99ec708b5ce478471a0e466d0d54da227108f5"
    );
    assert_eq!(
        pin.dll_sha256,
        "d056ef20bbcfb06b089aa4f17c70968a00d643c44bde067cbc28a6250576cca5"
    );
    assert_eq!(
        pin.runner_sha256,
        "e43b817e472319c45cad5e2d86b2a44a985df947de4d06e665f466ed364ce777"
    );
    assert_eq!(
        pin.track_sha256,
        "2bac4a4037b3751c0e63d00b4e2539532c882459bea67dd40f024c6a37cb428c"
    );

    assert_eq!(pin.zip_sha256, VIRAGE_0_7_2_ZIP_SHA256);
    assert_eq!(pin.dll_sha256, VIRAGE_0_7_2_DLL_SHA256);
    assert_eq!(pin.runner_sha256, VIRAGE_0_7_2_RUNNER_SHA256);
    assert_eq!(pin.track_sha256, VIRAGE_0_7_2_TRACK_SHA256);

    for (field, value) in [
        ("zip_sha256", pin.zip_sha256.as_str()),
        ("dll_sha256", pin.dll_sha256.as_str()),
        ("runner_sha256", pin.runner_sha256.as_str()),
        ("track_sha256", pin.track_sha256.as_str()),
    ] {
        assert_lower_hex64(field, value);
    }
}

#[test]
fn pinned_v072_actual_release_names_and_track_file_hash_distinction() {
    // The v0.7.2 zip ships virage.exe as the runner; there is no
    // BenchFlightRunner.exe to pin in that release.
    assert_eq!(VIRAGE_0_7_2_RUNNER_EXE_NAME, "virage.exe");
    assert_eq!(VIRAGE_0_7_2_ZIP_NAME, "virage-v0.7.2-win-x64.zip");

    // virage-reference is a composite track in v0.7.2, so the upstream
    // track_sha256 differs from the track file's own sha256.
    assert_eq!(
        VIRAGE_0_7_2_TRACK_FILE_SHA256,
        "761a4558d5ede26d2350a495c1cbba614b4ce0d22380d17fbfced51f51547a4e"
    );
    assert_lower_hex64("track_file_sha256", VIRAGE_0_7_2_TRACK_FILE_SHA256);
    assert_ne!(VIRAGE_0_7_2_TRACK_SHA256, VIRAGE_0_7_2_TRACK_FILE_SHA256);
    assert_eq!(
        virage_0_7_2_pin().track_sha256,
        VIRAGE_0_7_2_TRACK_SHA256,
        "pin must carry the upstream track hash, not the file hash"
    );
}

fn pinned_spec() -> Virage072CommandSpec {
    Virage072CommandSpec {
        pin: virage_0_7_2_pin(),
        virage_exe: PathBuf::from(VIRAGE_0_7_2_RUNNER_EXE_NAME),
        track: "virage-reference".to_string(),
        executable: PathBuf::from("victory.exe"),
        game_exe: PathBuf::from("game.exe"),
        cache_dir: None,
        runs_dir: None,
        env_prefixes: Vec::new(),
        target_args: Vec::new(),
        title_args: Vec::new(),
        load_dlls_envs: Vec::new(),
        mods_dir: None,
        no_inject: false,
    }
}

#[test]
fn builder_accepts_spec_with_real_pinned_hashes() {
    let cmd = build_virage072_command(&pinned_spec()).expect("builder accepts the real pin");
    assert_eq!(
        cmd.argv(),
        vec![
            "virage.exe",
            "--track",
            "virage-reference",
            "--executable",
            "victory.exe",
            "--game",
            "game.exe"
        ]
    );
}

#[test]
fn tampered_hash_rejected_by_check_compatible_with() {
    let pin = virage_0_7_2_pin();

    fn tamper(pin: &mut ViragePin, field: &str) {
        let tampered = "00".repeat(32);
        match field {
            "zip_sha256" => pin.zip_sha256 = tampered,
            "dll_sha256" => pin.dll_sha256 = tampered,
            "runner_sha256" => pin.runner_sha256 = tampered,
            "track_sha256" => pin.track_sha256 = tampered,
            other => panic!("unknown pin field {other}"),
        }
    }

    for field in ["zip_sha256", "dll_sha256", "runner_sha256", "track_sha256"] {
        let mut tampered = pin.clone();
        tamper(&mut tampered, field);
        assert!(matches!(
            pin.check_compatible_with(&tampered),
            Err(ViragePinError::HashMismatch {
                field: f,
                ..
            }) if f == field
        ));
        assert!(matches!(
            tampered.check_compatible_with(&pin),
            Err(ViragePinError::HashMismatch {
                field: f,
                ..
            }) if f == field
        ));
    }

    pin.check_compatible_with(&pin.clone())
        .expect("identical pin is compatible with itself");
}

#[test]
fn converter_accepts_upstream_track_hash_and_refuses_file_hash() {
    let pin = virage_0_7_2_pin();

    let run_json = format!(
        r#"{{ "status": "complete", "track": {{ "name": "virage-reference", "sha256": "{VIRAGE_0_7_2_TRACK_SHA256}" }}, "passes": [] }}"#
    );
    let run = parse_virage072_run_json(&run_json, None).unwrap();
    let env = convert_virage072_run(&run, &pin, Some(&pin)).unwrap();
    assert_eq!(env.track_sha256, VIRAGE_0_7_2_TRACK_SHA256);
    assert_eq!(env.virage_version, "0.7.2");

    // The plain file hash of tracks/virage-reference.toml is not the
    // upstream track_sha256 for this composite track and must refuse.
    let file_hash_json = format!(
        r#"{{ "status": "complete", "track": {{ "name": "virage-reference", "sha256": "{VIRAGE_0_7_2_TRACK_FILE_SHA256}" }}, "passes": [] }}"#
    );
    let run = parse_virage072_run_json(&file_hash_json, None).unwrap();
    assert!(matches!(
        convert_virage072_run(&run, &pin, None),
        Err(Virage072ConvertError::TrackShaMismatch { .. })
    ));
}
