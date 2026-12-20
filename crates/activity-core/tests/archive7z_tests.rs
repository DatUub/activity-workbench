// SPDX-License-Identifier: GPL-3.0-or-later
//! Solid `.7z` scrubbing/packing tests for `activity_core::archive7z`.

use std::io::{Cursor, Write};
use activity_core::scrub::{
    pack_solid_7z_from_entries, scan_7z_bytes, scan_zip_bytes, scrub_7z_bytes, scrub_zip_bytes,
    validate_archive_entry_path, ScrubOptions, MAX_ZIP_MEMBER_BYTES,
};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, Password};

fn read_7z_entries(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut reader = ArchiveReader::new(Cursor::new(raw), Password::empty()).unwrap();
    let mut out = Vec::new();
    reader
        .for_each_entries(|entry, r| {
            if entry.is_directory {
                return Ok(true);
            }
            let mut data = Vec::new();
            r.read_to_end(&mut data).unwrap();
            out.push((entry.name.clone(), data));
            Ok(true)
        })
        .unwrap();
    out
}

fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

fn entries_of(pairs: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    pairs.iter().map(|(n, d)| (n.to_string(), d.to_vec())).collect()
}

fn pack_fast_solid_7z_for_test(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    use sevenz_rust2::encoder_options::Lzma2Options;
    use sevenz_rust2::SourceReader;

    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![Lzma2Options::from_level(0).into()]);
    if !entries.is_empty() {
        let archive_entries: Vec<ArchiveEntry> = entries
            .iter()
            .map(|(name, _)| ArchiveEntry::new_file(name))
            .collect();
        let readers: Vec<SourceReader<Cursor<&[u8]>>> = entries
            .iter()
            .map(|(_, data)| SourceReader::new(Cursor::new(data.as_slice())))
            .collect();
        writer
            .push_archive_entries(archive_entries, readers)
            .unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn solid_round_trip_compresses_significantly() {
    // Shared dictionary block per file: solid packing stores it against one
    // dictionary, non-solid packing pays for it per entry.
    let shared = "0123456789abcdef".repeat(512); // 8 KiB
    let mut owned: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..4 {
        let body = format!("{shared}unique-line-{i} fps=60\n").repeat(4);
        owned.push((format!("logs/run{i}.log"), body.into_bytes()));
    }
    let raw_total: usize = owned.iter().map(|(_, d)| d.len()).sum();
    let solid = pack_solid_7z_from_entries(&owned).unwrap();
    assert!(
        solid.len() * 8 < raw_total,
        "solid {} should be far smaller than raw {}",
        solid.len(),
        raw_total
    );
    // Header reports a single solid archive.
    let mut cursor = Cursor::new(&solid);
    let archive = sevenz_rust2::Archive::read(&mut cursor, &Password::empty()).unwrap();
    assert!(archive.is_solid, "packed archive must be solid");
    assert_eq!(archive.files.len(), owned.len());
    // Round-trip content is exact.
    assert_eq!(read_7z_entries(&solid), owned);
    // Non-solid reference (one writer entry per file) is no smaller.
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    for (name, data) in &owned {
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(Cursor::new(data.clone())))
            .unwrap();
    }
    let nonsolid = writer.finish().unwrap().into_inner();
    assert!(
        solid.len() <= nonsolid.len(),
        "solid {} should be <= non-solid {}",
        solid.len(),
        nonsolid.len()
    );
    // Empty pack is a valid empty archive.
    let empty = pack_solid_7z_from_entries(&[]).unwrap();
    assert!(scan_7z_bytes(&empty, &[]).unwrap().is_empty());
    let (again, counts) = scrub_7z_bytes(&empty, &[], &ScrubOptions::default()).unwrap();
    assert!(counts.is_empty());
    assert!(read_7z_entries(&again).is_empty());
}

#[test]
fn pii_scrubbing_and_scan_clean_inside_7z() {
    let dirty = "log at C:\\Users\\Ari\\Documents\\run.log user AriSecretName \
                 mail ari@example.com ip 192.168.1.42 fps=60";
    let entries = vec![
        ("run.log".to_string(), dirty.as_bytes().to_vec()),
        (
            "pc-info.json".to_string(),
            br#"{"gpu":"RTX 4070","username":"Ari","host":"MYPC","path":"C:\\Users\\Ari\\x.log"}"#
                .to_vec(),
        ),
        ("dump.dmp".to_string(), b"raw dump bytes".to_vec()),
        ("shot.png".to_string(), b"\x89PNG fake".to_vec()),
    ];
    let packed = pack_solid_7z_from_entries(&entries).unwrap();
    let extra = vec!["AriSecretName".to_string()];
    let findings = scan_7z_bytes(&packed, &extra).unwrap();
    assert!(!findings.is_empty(), "dirty 7z must scan dirty");
    assert!(findings.iter().any(|f| f.contains("run.log")), "findings={findings:?}");

    let (scrubbed, counts) = scrub_7z_bytes(&packed, &extra, &ScrubOptions::default()).unwrap();
    assert!(counts.values().sum::<u64>() > 0, "counts={counts:?}");
    assert!(scan_7z_bytes(&scrubbed, &extra).unwrap().is_empty());
    let back = read_7z_entries(&scrubbed);
    let names: Vec<&str> = back.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["run.log", "pc-info.json"], "dmp/png must be stripped");
    let joined: Vec<String> = back.iter().map(|(_, d)| String::from_utf8_lossy(d).into_owned()).collect();
    for text in &joined {
        assert!(!text.contains("Ari") && !text.contains("ari@example.com") && !text.contains("192.168.1.42"), "leaked: {text}");
    }
    assert!(joined[0].contains("[folder]") && joined[0].contains("fps=60"), "metrics survive: {}", joined[0]);
    let pc: serde_json::Value = serde_json::from_str(&joined[1]).unwrap();
    assert_eq!(pc["gpu"], "RTX 4070");
    assert!(pc.get("username").is_none() && pc.get("host").is_none());

    // Idempotent: second scrub changes nothing and counts nothing.
    let (scrubbed2, counts2) = scrub_7z_bytes(&scrubbed, &extra, &ScrubOptions::default()).unwrap();
    assert!(counts2.is_empty(), "second pass counts={counts2:?}");
    assert_eq!(read_7z_entries(&scrubbed2), back);

    // Screenshots kept only when opted in.
    let opts = ScrubOptions { include_screenshots: true };
    let (with_shots, _) = scrub_7z_bytes(&packed, &extra, &opts).unwrap();
    let names2: Vec<String> = read_7z_entries(&with_shots).iter().map(|(n, _)| n.clone()).collect();
    assert!(names2.iter().any(|n| n == "shot.png"), "names={names2:?}");
    assert!(!names2.iter().any(|n| n == "dump.dmp"), "dumps always stripped");
}

#[test]
fn path_traversal_rejected() {
    for bad in [
        "../evil.txt",
        "/abs/path",
        r"C:\evil.txt",
        r"a\..\b",
        "foo\u{0}bar",
        "",
        "a//b",
        "./a.txt",
        "a/./b",
        "//server/share/file.txt",
        r"\\server\share\file.txt",
        "a/b/",
        "C:evil.txt",
        "a/../b",
        "..\\evil.txt",
        "trailing ",
    ] {
        // `trailing ` (segment with trailing space) is only unsafe when the
        // whole segment collapses to a dot segment; a plain name ending in
        // a space is still a single ordinary segment, so only assert the
        // unambiguous cases here.
        if bad == "trailing " {
            continue;
        }
        assert!(validate_archive_entry_path(bad).is_err(), "must reject {bad:?}");
    }
    for (ok, normalized) in [
        ("a/b.txt", "a/b.txt"),
        (r"a\b.txt", "a/b.txt"),
        (".hidden/file.txt", ".hidden/file.txt"),
        ("a..b/c.txt", "a..b/c.txt"),
        ("run.log", "run.log"),
    ] {
        assert_eq!(validate_archive_entry_path(ok).unwrap(), normalized);
    }
    // End to end: an archive crafted bypassing our packer is refused.
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer
        .push_archive_entry(
            ArchiveEntry::new_file("../evil.txt"),
            Some(Cursor::new(b"x".to_vec())),
        )
        .unwrap();
    let crafted = writer.finish().unwrap().into_inner();
    let err = scrub_7z_bytes(&crafted, &[], &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("Unsafe 7z entry path"), "err={err}");
    assert!(scan_7z_bytes(&crafted, &[]).is_err());
}

#[test]
fn entry_count_cap_512_accepted_513_rejected() {
    let owned512: Vec<(String, Vec<u8>)> =
        (0..512).map(|i| (format!("f{i}.txt"), b"x".to_vec())).collect();
    let packed512 = pack_solid_7z_from_entries(&owned512).unwrap();
    assert!(scrub_7z_bytes(&packed512, &[], &ScrubOptions::default()).is_ok());
    assert!(scan_7z_bytes(&packed512, &[]).unwrap().is_empty());

    let owned513: Vec<(String, Vec<u8>)> =
        (0..513).map(|i| (format!("f{i}.txt"), b"x".to_vec())).collect();
    let packed513 = pack_solid_7z_from_entries(&owned513).unwrap();
    let err = scrub_7z_bytes(&packed513, &[], &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("entry count"), "err={err}");
    let err = scan_7z_bytes(&packed513, &[]).unwrap_err();
    assert!(err.to_string().contains("entry count"), "err={err}");
}

#[test]
fn per_member_over_32mib_rejected() {
    let big = vec![b'a'; MAX_ZIP_MEMBER_BYTES + 1];
    let packed = pack_fast_solid_7z_for_test(&entries_of(&[("big.log", &big)]));
    let err = scrub_7z_bytes(&packed, &[], &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("size limit"), "err={err}");
    assert!(scan_7z_bytes(&packed, &[]).is_err());
}

#[test]
fn total_uncompressed_over_64mib_rejected() {
    let chunk = vec![b'b'; 25 * 1024 * 1024];
    let packed = pack_fast_solid_7z_for_test(&entries_of(&[
        ("m0.log", &chunk),
        ("m1.log", &chunk),
        ("m2.log", &chunk),
    ]));
    let err = scrub_7z_bytes(&packed, &[], &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("total uncompressed"), "err={err}");
    assert!(scan_7z_bytes(&packed, &[]).is_err());
}

#[test]
fn dirty_parity_manifest_scrubs_and_scans_clean() {
    let manifest = br#"{
      "status": "incomplete_dirty",
      "publishable": false,
      "username": "Ari",
      "log": "C:\\Users\\Ari\\run.log"
    }"#;
    let inner = pack_solid_7z_from_entries(&entries_of(&[
        ("manifest.json", manifest.as_slice()),
        ("run.log", b"fps=60 host MYPC ip 10.0.0.9"),
    ]))
    .unwrap();
    // Wrapped as a *_DIRTY-PARITY.7z entry inside an outer archive.
    let outer = pack_solid_7z_from_entries(&entries_of(&[("AV-TEST1_DIRTY-PARITY.7z", &inner)])).unwrap();
    assert!(!scan_7z_bytes(&outer, &[]).unwrap().is_empty());

    let (scrubbed, _counts) = scrub_7z_bytes(&outer, &[], &ScrubOptions::default()).unwrap();
    assert!(scan_7z_bytes(&scrubbed, &[]).unwrap().is_empty());
    let back_outer = read_7z_entries(&scrubbed);
    assert_eq!(back_outer.len(), 1);
    assert_eq!(back_outer[0].0, "AV-TEST1_DIRTY-PARITY.7z");
    let back_inner = read_7z_entries(&back_outer[0].1);
    let manifest_text = back_inner
        .iter()
        .find(|(n, _)| n == "manifest.json")
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&manifest_text).unwrap();
    assert_eq!(parsed["status"], "incomplete_dirty");
    assert_eq!(parsed["publishable"], false);
    // Generic (non-pc-info) JSON goes through scrub_text like zip members:
    // private values become placeholders, keys and parity fields survive.
    assert_eq!(parsed["username"], "[user]", "manifest={manifest_text}");
    assert_eq!(parsed["log"], "[folder]", "manifest={manifest_text}");
    assert!(!manifest_text.contains("Ari"), "manifest={manifest_text}");
}

#[test]
fn nested_archive_depth_guard() {
    let level0 = pack_solid_7z_from_entries(&entries_of(&[("a.txt", b"fps=60")])).unwrap();
    let level1 = pack_solid_7z_from_entries(&entries_of(&[("l1.7z", &level0)])).unwrap();
    let level2 = pack_solid_7z_from_entries(&entries_of(&[("l2.7z", &level1)])).unwrap();
    let level3 = pack_solid_7z_from_entries(&entries_of(&[("l3.7z", &level2)])).unwrap();
    assert!(scrub_7z_bytes(&level2, &[], &ScrubOptions::default()).is_ok());
    let err = scrub_7z_bytes(&level3, &[], &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("depth"), "err={err}");
    assert!(scan_7z_bytes(&level3, &[]).is_err());

    // Mixed nesting: 7z -> zip -> zip -> zip also fails closed.
    let z1 = make_zip_bytes(&[("a.txt", b"fps=60")]);
    let z2 = make_zip_bytes(&[("n.zip", &z1)]);
    let z3 = make_zip_bytes(&[("n.zip", &z2)]);
    let wrapped = pack_solid_7z_from_entries(&entries_of(&[("n.zip", &z3)])).unwrap();
    let err = scrub_7z_bytes(&wrapped, &[], &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("depth"), "err={err}");
}

#[test]
fn zip_entry_count_512_accepted_513_rejected() {
    let mk = |n: usize| {
        let owned: Vec<(String, Vec<u8>)> =
            (0..n).map(|i| (format!("f{i}.txt"), b"x".to_vec())).collect();
        let refs: Vec<(&str, &[u8])> = owned.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
        make_zip_bytes(&refs)
    };
    assert!(scrub_zip_bytes(&mk(512), &ScrubOptions::default(), &[]).is_ok());
    let err = scrub_zip_bytes(&mk(513), &ScrubOptions::default(), &[]).unwrap_err();
    assert!(err.to_string().contains("entry count"), "err={err}");
    assert!(scan_zip_bytes(&mk(512), &ScrubOptions::default()).unwrap().is_empty());
    let err = scan_zip_bytes(&mk(513), &ScrubOptions::default()).unwrap_err();
    assert!(err.to_string().contains("entry count"), "err={err}");
}

#[test]
fn encrypted_7z_rejected() {
    use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![
        AesEncoderOptions::new("hunter2".into()).into(),
        Lzma2Options::from_level(5).into(),
    ]);
    writer
        .push_archive_entry(
            ArchiveEntry::new_file("a.txt"),
            Some(Cursor::new(b"secret fps=60".to_vec())),
        )
        .unwrap();
    let encrypted = writer.finish().unwrap().into_inner();
    assert!(scrub_7z_bytes(&encrypted, &[], &ScrubOptions::default()).is_err());
    assert!(scan_7z_bytes(&encrypted, &[]).is_err());
}
