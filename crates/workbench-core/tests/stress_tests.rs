// SPDX-License-Identifier: GPL-3.0-or-later
//! Adversarial / stress tests for workbench-core (Wave-2 hardening).
//!
//! These tests assert the fixed secure behaviour at the edges: encoded
//! and UNC/drive paths, PEM blocks, extra-name matching, nested ZIP
//! counts, garbage HTTP bodies, the quarantine send gate, expiry
//! persistence, and console validation.

#[path = "mock_server.rs"]
mod mock_server;

use mock_server::{assert_no_connection, bound_listener_no_accept, MockServer};
use serde_json::json;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use workbench_core::claims::{expand_assignment, expand_assignments, sha256_file, verify_sha256};
use workbench_core::client::{ActivityClient, Assignment, ClientError, DraftSendOutcome};
use workbench_core::drafts::{
    batch_send_pending, build_draft, send_draft as send_queued_draft, BuildOptions, Draft,
    DraftError, DraftQueue, DraftStatus,
};
use workbench_core::scrub::{
    counts_total, decode_text_bytes, sanitize_zip_member_name, scan_payload_for_pii, scan_pii,
    scrub_payload, scrub_text, scrub_zip_bytes, ScrubOptions, MAX_ZIP_BYTES, MAX_ZIP_DEPTH,
    MAX_ZIP_MEMBER_BYTES, MAX_ZIP_TOTAL_UNCOMPRESSED,
};
use workbench_core::settings::Settings;
use workbench_core::telemetry::{FrameStats, PcInfo};

// ---------------------------------------------------------------- helpers

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    try_make_zip(entries).expect("zip writer accepted test entries")
}

fn try_make_zip(entries: &[(&str, &[u8])]) -> Option<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut cursor);
        let opts: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            w.start_file(*name, opts).ok()?;
            w.write_all(data).ok()?;
        }
        w.finish().ok()?;
    }
    Some(cursor.into_inner())
}

fn read_zip(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut arch = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut out = Vec::new();
    for i in 0..arch.len() {
        let mut e = arch.by_index(i).unwrap();
        let mut buf = Vec::new();
        e.read_to_end(&mut buf).unwrap();
        out.push((e.name().to_string(), buf));
    }
    out
}

fn zip_text(zip_bytes: &[u8], wanted: &str) -> String {
    let entries = read_zip(zip_bytes);
    let (_, data) = entries
        .iter()
        .find(|(n, _)| n == wanted)
        .unwrap_or_else(|| panic!("{wanted} missing from {:?}", entries.iter().map(|e| &e.0).collect::<Vec<_>>()));
    String::from_utf8_lossy(data).into_owned()
}

fn utf16_bytes(text: &str, little_endian: bool, bom: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    if bom {
        out.extend_from_slice(if little_endian { &[0xff, 0xfe] } else { &[0xfe, 0xff] });
    }
    for u in text.encode_utf16() {
        out.extend_from_slice(&if little_endian { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    out
}

fn settings_for(base: &str) -> Settings {
    let mut s = Settings::default();
    s.connect_activity = true;
    s.transparency_accepted = true;
    s.token = Some("tok-123".to_string());
    s.api_base_url = base.to_string();
    s.device_label = "stress-device".to_string();
    s
}

fn closed_port_base() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

/// Listener that accepts then immediately drops every connection.
/// Thread is intentionally leaked (test process exit reclaims it):
/// we only need the server-side connection *count* per client attempt.
fn drop_server() -> (String, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let count: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let counter = count.clone();
    std::thread::spawn(move || loop {
        match listener.accept() {
            Ok((stream, _)) => {
                *counter.lock().unwrap() += 1;
                drop(stream);
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    });
    (format!("http://{addr}"), count)
}

fn attempts_since(count: &Arc<Mutex<usize>>, before: usize) -> usize {
    // Client has already returned an error, which can only happen after
    // the server dropped the socket, i.e. after the counter bumped.
    std::thread::sleep(std::time::Duration::from_millis(30));
    *count.lock().unwrap() - before
}

fn write_clean_run(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("run.log"), r"C:\Users\Ari\run.log fps=60 username=ari").unwrap();
    std::fs::write(
        dir.join("pc-info.json"),
        br#"{"gpu":"RTX 4070","os":"Windows 11","username":"Ari","serial":"SN1"}"#,
    )
    .unwrap();
}

fn build_in(
    queue: &DraftQueue,
    input: &Path,
    code: &str,
    console: &str,
    crashed: bool,
    expires_at: Option<i64>,
) -> Draft {
    build_draft(
        queue,
        input,
        code,
        console,
        &BuildOptions { crashed, expires_at, ..Default::default() },
    )
    .unwrap()
}

fn bare_draft(id: &str, status: DraftStatus, expires_at: Option<i64>) -> Draft {
    Draft {
        id: id.to_string(),
        run_code: "AV-BOUNDARY".to_string(),
        console: "S".to_string(),
        crashed: false,
        status,
        review: None,
        pending_before_expiry: false,
        created_at: 100,
        expires_at,
        mismatch_field: None,
        pii_counts: Default::default(),
        replacement_counts: Default::default(),
        files: Vec::new(),
        pc_info: PcInfo::default(),
        stats: FrameStats::default(),
        samples: Vec::new(),
        last_error: None,
        source_path: String::new(),
        crash_summary: None,
    }
}

fn assignment_with_console(console: &str) -> Assignment {
    Assignment {
        claim_id: 7,
        build_id: 9,
        owner: "owner".into(),
        repo: "repo".into(),
        repo_url: "https://example.invalid/owner/repo".into(),
        console: console.into(),
        run_code: "AV-1234".into(),
        snapshot_tag: "v1".into(),
        snapshot_commit: "abc123".into(),
        expires_at: 4102444800,
    }
}

// ---------------------------------------------------------------- scrub: corrupt / empty / slip / depth

#[test]
fn corrupt_zip_variants_are_clean_errors() {
    let valid = make_zip(&[("a.log", b"C:\\Users\\Ari\\a.log fps=60".as_ref())]);
    let truncated = valid[..valid.len() / 2].to_vec();
    let zeros = vec![0xffu8; 4096];
    let cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"not a zip at all, just text".to_vec(),
        b"PK\x03\x04garbagegarbagegarbage".to_vec(),
        b"PK\x05\x06".to_vec(),
        truncated,
        zeros,
        b"\x00\x00\x00\x00\x00\x00\x00\x00".to_vec(),
    ];
    for (i, raw) in cases.iter().enumerate() {
        match scrub_zip_bytes(raw, &ScrubOptions::default(), &[]) {
            Err(e) => assert!(!e.to_string().trim().is_empty(), "case {i} empty error"),
            Ok(_) => panic!("case {i}: corrupt input must be Err, raw={raw:?}"),
        }
    }
    // Same guarantee through the draft builder (corrupt .zip file on disk).
    let tmp = tempfile::tempdir().unwrap();
    let bad_zip = tmp.path().join("broken.zip");
    std::fs::write(&bad_zip, b"PK\x03\x04totally bogus").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let err = build_draft(&queue, &bad_zip, "AV-BAD1", "S", &BuildOptions::default()).unwrap_err();
    assert!(!err.to_string().trim().is_empty());
    // Nonexistent input is a clean Message error, not a panic.
    let missing = tmp.path().join("nope.zip");
    let err = build_draft(&queue, &missing, "AV-BAD2", "S", &BuildOptions::default()).unwrap_err();
    assert!(err.to_string().contains("input not found"), "err={err}");
}

#[test]
fn empty_zip_is_ok_but_empty_slice_is_err() {
    let empty_zip = make_zip(&[]);
    let (out, report) = scrub_zip_bytes(&empty_zip, &ScrubOptions::default(), &[]).unwrap();
    assert!(read_zip(&out).is_empty());
    assert!(report.is_empty());
    assert!(scrub_zip_bytes(b"", &ScrubOptions::default(), &[]).is_err());
}

#[test]
fn sanitize_zip_member_name_strips_slip_and_absolute_parts() {
    let cases = [
        ("../../evil.txt", "evil.txt"),
        ("..\\..\\evil.txt", "evil.txt"),
        ("/abs/path/file.log", "abs/path/file.log"),
        ("a/./b/../c.log", "a/b/c.log"),
        ("a//b///c.log", "a/b/c.log"),
        ("C:\\Users\\Ari\\x.log", "Users/Ari/x.log"),
        ("C:/x.log", "x.log"),
        ("C:evil.log", "C:evil.log"), // single segment, no slash: kept verbatim
        ("", "entry"),
        ("/", "entry"),
        ("..", "entry"),
        ("./", "entry"),
        ("normal/dir/file.log", "normal/dir/file.log"),
    ];
    for (input, want) in cases {
        assert_eq!(sanitize_zip_member_name(input), want, "input={input:?}");
    }
}

#[test]
fn zip_slip_entries_never_escape_when_writer_accepts_them() {
    // Direct sanitizer assertions above are the deterministic guarantee.
    // End-to-end: if zip-rs refuses to even write traversal names, that
    // refusal (None) is also a safe outcome; if it writes them, the
    // scrubbed output names must contain no traversal.
    let slip = try_make_zip(&[
        ("../../evil.txt", b"C:\\Users\\Ari\\evil.log fps=60".as_ref()),
        ("logs/ok.log", b"fps=60".as_ref()),
    ]);
    if let Some(raw) = slip {
        let (out, _) = scrub_zip_bytes(&raw, &ScrubOptions::default(), &[]).unwrap();
        let names: Vec<String> = read_zip(&out).into_iter().map(|(n, _)| n).collect();
        for n in &names {
            assert!(!n.contains(".."), "slip survived scrub: {n}");
            assert!(!n.starts_with('/'), "absolute name survived: {n}");
            assert!(!n.contains('\\'), "backslash name survived: {n}");
        }
        assert!(names.iter().any(|n| n.ends_with("evil.txt")), "names={names:?}");
        // And through the draft builder: file names in the draft are sanitized.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("slip.zip");
        std::fs::write(&path, &raw).unwrap();
        let queue = DraftQueue::new(tmp.path().join("queue"));
        let draft = build_in(&queue, &path, "AV-SLIP1", "S", false, None);
        for f in &draft.files {
            assert!(!f.name.contains(".."), "draft file slipped: {}", f.name);
        }
        assert!(draft.files.iter().any(|f| f.name.ends_with("evil.txt")));
    }
    // Colliding sanitized names: clean Ok (both safe) or clean Err; never panic,
    // and never an unsafe name. (zip-rs currently permits writing both.)
    if let Some(raw) = try_make_zip(&[
        ("x/../../evil.txt", b"fps=1".as_ref()),
        ("evil.txt", b"fps=2".as_ref()),
    ]) {
        match scrub_zip_bytes(&raw, &ScrubOptions::default(), &[]) {
            Ok((out, _report)) => {
                for (n, _) in read_zip(&out) {
                    assert!(!n.contains(".."), "name={n}");
                }
            }
            Err(e) => assert!(!e.to_string().trim().is_empty()),
        }
    }
}

#[test]
fn depth3_nested_zip_is_clean_err_depth2_ok() {
    assert_eq!(MAX_ZIP_DEPTH, 2);
    let innermost = make_zip(&[("deep.log", br"C:\Users\Ari\deep.log fps=1".as_ref())]);
    let level2 = make_zip(&[("level3.zip", innermost.as_slice())]);
    let level1 = make_zip(&[("level2.zip", level2.as_slice())]);
    let outer = make_zip(&[
        ("level1.zip", level1.as_slice()),
        ("top.log", b"top fps=60".as_ref()),
    ]);
    let err = scrub_zip_bytes(&outer, &ScrubOptions::default(), &[]).unwrap_err();
    assert!(err.to_string().contains("depth"), "err={err}");
    // Depth 2 (one wrapping zip inside the outer) still scrubs fine.
    let inner = make_zip(&[("deep.log", br"C:\Users\Ari\deep.log fps=1".as_ref())]);
    let outer2 = make_zip(&[("inner.zip", inner.as_slice())]);
    let (out, report) = scrub_zip_bytes(&outer2, &ScrubOptions::default(), &[]).unwrap();
    assert!(report.keys().any(|k| k.contains("inner.zip")), "report={report:?}");
    let _ = zip_text(&out, "inner.zip");
    // Draft builder enforces the same depth in its own collector.
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("deep.zip");
    std::fs::write(&path, &outer).unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let err = build_draft(&queue, &path, "AV-DEEP1", "S", &BuildOptions::default()).unwrap_err();
    assert!(err.to_string().contains("depth"), "err={err}");
}

// ---------------------------------------------------------------- scrub: UTF-16 / zero-byte / invalid bytes

#[test]
fn utf16_bom_and_no_bom_le_be_all_decode() {
    let text = "C:\\Users\\Ari\\run.log café /home/ari/x.log fps=60 (longer sample line 12345)";
    for le in [true, false] {
        for bom in [true, false] {
            let bytes = utf16_bytes(text, le, bom);
            assert_eq!(decode_text_bytes(&bytes), text, "le={le} bom={bom}");
            let (out, _) = scrub_text(&decode_text_bytes(&bytes), &[]);
            assert!(out.contains("[folder]"), "le={le} bom={bom} out={out}");
            assert!(!out.contains("Ari") && !out.contains("/home/ari"), "out={out}");
        }
    }
    // Plain UTF-8 (incl. multibyte emoji) is passed through untouched.
    let utf8 = "fps=60 🚀 café /home/ari/run.log π≈3.14";
    assert_eq!(decode_text_bytes(utf8.as_bytes()), utf8);
    // Short UTF16LE-no-BOM single char: heuristic needs >=4 bytes, falls
    // back to lossy UTF-8, then scrub_text strips the NUL.
    let single = utf16_bytes("a", true, false);
    let decoded = decode_text_bytes(&single);
    assert_eq!(scrub_text(&decoded, &[]).0, "a");
}

#[test]
fn utf16_truncated_and_lone_surrogates_do_not_panic() {
    let text = "hello /home/ari/run.log world this is a long enough log line";
    let mut odd = utf16_bytes(text, true, true);
    odd.push(0xff); // dangling half-unit at end: chunks_exact drops it
    assert_eq!(decode_text_bytes(&odd), text);
    // Lone surrogates + a valid char, with BOM.
    let mut bad: Vec<u8> = vec![0xff, 0xfe];
    for u in [0xd800u16, b'a' as u16, 0xdc00u16, b'b' as u16] {
        bad.extend_from_slice(&u.to_le_bytes());
    }
    let decoded = decode_text_bytes(&bad);
    assert!(decoded.contains('a') && decoded.contains('b'), "decoded={decoded:?}");
    assert!(decoded.contains('\u{fffd}'), "lossy replacement expected: {decoded:?}");
    // Zero bytes / single byte / NUL-only inputs.
    assert_eq!(decode_text_bytes(&[]), "");
    assert_eq!(decode_text_bytes(&[0x61]), "a");
    let _ = decode_text_bytes(&[0, 0, 0, 0, 0]);
    let (out, counts) = scrub_text("a\0b fps=60", &[]);
    assert_eq!(out, "ab fps=60");
    assert!(counts.is_empty());
}

#[test]
fn utf16_inside_zip_entries_scrubs() {
    let le_bom = utf16_bytes("C:\\Users\\Ari\\run.log fps=90 VK_ERROR_OK", true, true);
    let be_nobom_text = "log at /home/ari/run.log username=ari fps=61 some extra padding text here";
    let be_nobom = utf16_bytes(be_nobom_text, false, false);
    let dat_bom = utf16_bytes("mail ari@example.com fps=62 padding padding", true, true);
    let zip_bytes = make_zip(&[
        ("logs/run.log", le_bom.as_slice()),
        ("notes.txt", be_nobom.as_slice()),
        ("blob.dat", dat_bom.as_slice()),
    ]);
    let (out, _) = scrub_zip_bytes(&zip_bytes, &ScrubOptions::default(), &[]).unwrap();
    let log = zip_text(&out, "logs/run.log");
    assert!(log.contains("[folder]") && !log.contains("Ari"), "log={log}");
    let notes = zip_text(&out, "notes.txt");
    assert!(notes.contains("[folder]") && !notes.contains("/home/ari"), "notes={notes}");
    assert!(notes.contains("username=[user]"), "notes={notes}");
    let blob = zip_text(&out, "blob.dat");
    assert!(!blob.contains("ari@example.com") && blob.contains("[redacted]"), "blob={blob}");
}

#[test]
fn zero_byte_files_everywhere() {
    assert_eq!(decode_text_bytes(&[]), "");
    let (t, c) = scrub_text("", &[]);
    assert_eq!(t, "");
    assert!(c.is_empty());
    // ZIP entry: zero-byte .log kept, empty text.
    let zip_bytes = make_zip(&[
        ("empty.log", b"".as_ref()),
        ("pc-info.json", b"".as_ref()),
        ("real.log", b"fps=60".as_ref()),
    ]);
    let (out, report) = scrub_zip_bytes(&zip_bytes, &ScrubOptions::default(), &[]).unwrap();
    let entries = read_zip(&out);
    assert!(entries.iter().any(|(n, d)| n == "empty.log" && d.is_empty()), "entries={:?}", entries.iter().map(|e| &e.0).collect::<Vec<_>>());
    assert!(entries.iter().any(|(n, _)| n == "pc-info.json"));
    assert!(report.is_empty(), "zero-byte files produce no counts: {report:?}");
    // Draft builder: empty dir + zero-byte files of several kinds.
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("empty.log"), b"").unwrap();
    std::fs::write(run.join("empty.bin"), b"").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-ZERO1", "S", false, None);
    assert_eq!(draft.file_text("empty.log"), Some(""));
    assert!(draft.files.iter().any(|f| f.name == "empty.bin"), "files={:?}", draft.files.iter().map(|f| &f.name).collect::<Vec<_>>());
    assert_eq!(draft.stats.total_frames, 0);
}

#[test]
fn invalid_utf8_in_zip_text_entry_is_lossy_not_panic() {
    // Invalid UTF-8 sequences become U+FFFD; the intact ASCII tail still
    // scrubs normally. (A leading FF FE would take the UTF-16 path instead,
    // so these fixtures deliberately do not start with a BOM.)
    let zip_bytes = make_zip(&[("run.log", b"\x80\x81\x82 garbage C:\\Users\\Ari\\x.log fps=60".as_ref())]);
    let (out, _) = scrub_zip_bytes(&zip_bytes, &ScrubOptions::default(), &[]).unwrap();
    let text = zip_text(&out, "run.log");
    assert!(text.contains("fps=60"), "text={text}");
    assert!(text.contains("[folder]") && !text.contains("Ari"), "text={text}");
    let zip2 = make_zip(&[("run.log", b"\x80\x81\x82 binary-ish \xf0\x28\x8c\x28 C:\\Users\\Ari\\y.log fps=61".as_ref())]);
    let (out2, _) = scrub_zip_bytes(&zip2, &ScrubOptions::default(), &[]).unwrap();
    let text2 = zip_text(&out2, "run.log");
    assert!(text2.contains("fps=61"), "text2={text2}");
}

// ---------------------------------------------------------------- scrub: bounds / multi-MB

#[test]
fn multi_mb_log_scrubs_fully_preview_truncates_at_4000() {
    // ~2 MiB of repeated dirty lines + a unique tail marker.
    let line = "fps=60 draws=12345 C:\\Users\\Ari\\run.log username=ari VK_ERROR_OK\n";
    let reps = (2 * 1024 * 1024) / line.len() + 1;
    let mut big = line.repeat(reps);
    big.push_str("TAILMARKER fps=61");
    let (out, counts) = scrub_text(&big, &[]);
    assert!(!out.contains("C:\\Users\\Ari"), "path survived multi-MB scrub");
    assert!(!out.contains("username=ari"), "username survived");
    assert!(out.contains("TAILMARKER fps=61"));
    assert!(out.contains("VK_ERROR_OK") && out.contains("fps=60"));
    assert_eq!(counts.get("folder_paths").copied().unwrap_or(0), reps as u64, "counts={counts:?}");
    // Draft preview is truncated to 4000 chars while full text is kept.
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    let mut log = "x".repeat(10_000);
    log.push_str("TAILEND");
    std::fs::write(run.join("run.log"), &log).unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-BIG1", "S", false, None);
    let f = draft.files.iter().find(|f| f.name == "run.log").unwrap();
    assert_eq!(f.preview.chars().count(), 4000);
    assert!(!f.preview.contains("TAILEND"));
    assert!(f.text.contains("TAILEND") && f.text.chars().count() > 10_000);
}

#[test]
fn zip_bounds_raw_member_total_and_entry_count() {
    // Raw compressed-size guard fires before parsing (fast, no valid zip needed).
    let raw_big = vec![0u8; MAX_ZIP_BYTES + 1];
    let err = scrub_zip_bytes(&raw_big, &ScrubOptions::default(), &[]).unwrap_err();
    assert!(err.to_string().contains("compressed size"), "err={err}");
    // Entry-count guard: 513 tiny entries.
    let owned: Vec<(String, Vec<u8>)> = (0..513).map(|i| (format!("f{i}.txt"), b"x".to_vec())).collect();
    let refs: Vec<(&str, &[u8])> = owned.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let many = make_zip(&refs);
    let err = scrub_zip_bytes(&many, &ScrubOptions::default(), &[]).unwrap_err();
    assert!(err.to_string().contains("entry count"), "err={err}");
    // Exactly 512 entries is allowed.
    let owned512: Vec<(String, Vec<u8>)> = (0..512).map(|i| (format!("f{i}.txt"), b"x".to_vec())).collect();
    let refs512: Vec<(&str, &[u8])> = owned512.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let ok512 = make_zip(&refs512);
    assert!(scrub_zip_bytes(&ok512, &ScrubOptions::default(), &[]).is_ok());
    // Single-member guard: one byte over the per-member limit uncompressed.
    let big_member = vec![b'a'; MAX_ZIP_MEMBER_BYTES + 1];
    let zip_big = make_zip(&[("big.log", big_member.as_slice())]);
    let err = scrub_zip_bytes(&zip_big, &ScrubOptions::default(), &[]).unwrap_err();
    assert!(err.to_string().contains("exceeds size limit"), "err={err}");
    // Total-uncompressed guard: 3 members at the per-member limit each pass
    // individually, but their sum exceeds the total uncompressed budget.
    let chunk = vec![b'b'; MAX_ZIP_MEMBER_BYTES];
    debug_assert!(chunk.len() * 3 > MAX_ZIP_TOTAL_UNCOMPRESSED);
    let refs3: Vec<(&str, &[u8])> = vec![
        ("m0.log", chunk.as_slice()),
        ("m1.log", chunk.as_slice()),
        ("m2.log", chunk.as_slice()),
    ];
    let zip_total = make_zip(&refs3);
    let err = scrub_zip_bytes(&zip_total, &ScrubOptions::default(), &[]).unwrap_err();
    assert!(err.to_string().contains("total uncompressed"), "err={err}");
}

#[test]
fn draft_builder_rejects_oversized_single_file_without_reading_it() {
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("huge.log");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(33 * 1024 * 1024).unwrap();
    drop(f);
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let err = build_draft(&queue, &big, "AV-HUGE1", "S", &BuildOptions::default()).unwrap_err();
    assert!(err.to_string().contains("exceeds size limit"), "err={err}");
    // Same via directory collection.
    let err = build_draft(&queue, tmp.path(), "AV-HUGE2", "S", &BuildOptions::default()).unwrap_err();
    assert!(err.to_string().contains("exceeds size limit"), "err={err}");
}

// ---------------------------------------------------------------- scrub: idempotency / encoded / UNC / misc

#[test]
fn double_scrub_is_idempotent_text_payload_and_zip() {
    let dirty = "C:\\Users\\Ari\\run.log /home/ari/x.log username=ari hostname=PC1 \
        password=hunter2 mail ari@example.com mac AA:BB:CC:DD:EE:FF ip 192.168.1.42 \
        C%3A%5CUsers%5CAri%5Cy.log \\\\SERVER\\share\\Users\\Ari\\z.log fps=60";
    let (once, c1) = scrub_text(dirty, &[]);
    assert!(!c1.is_empty());
    let (twice, c2) = scrub_text(&once, &[]);
    assert_eq!(twice, once);
    assert!(c2.is_empty(), "second pass must count zero new replacements: {c2:?} out={twice}");
    // Payload level.
    let payload = json!({"files": {"a.log": dirty}, "pc_info": {"gpu": "RTX", "username": "Ari"}});
    let (clean1, _) = scrub_payload(&payload, &[]);
    let (clean2, c2p) = scrub_payload(&clean1, &[]);
    assert_eq!(clean2, clean1);
    assert!(c2p.is_empty(), "payload second pass counts={c2p:?}");
    assert!(scan_payload_for_pii(&clean1, &[]).is_empty());
    // ZIP level: second scrub report empty, entry contents identical.
    let zip_bytes = make_zip(&[
        ("a.log", dirty.as_bytes()),
        ("pc-info.json", br#"{"gpu":"RTX","username":"Ari","host":"H"}"#.as_ref()),
    ]);
    let (out1, _) = scrub_zip_bytes(&zip_bytes, &ScrubOptions::default(), &[]).unwrap();
    let (out2, report2) = scrub_zip_bytes(&out1, &ScrubOptions::default(), &[]).unwrap();
    assert!(report2.is_empty(), "zip second-pass report={report2:?}");
    assert_eq!(read_zip(&out1), read_zip(&out2));
}

#[test]
fn url_encoded_and_unc_paths() {
    // URL-encoded Windows path.
    let (out, counts) = scrub_text("f=C%3A%5CUsers%5CAri%5CDocuments%20and%20Settings%5Crun.log fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("Ari"), "out={out}");
    assert!(counts.get("folder_paths").copied().unwrap_or(0) >= 1);
    // URL-encoded POSIX path.
    let (out, _) = scrub_text("p=%2Fhome%2Fari%2Frun.log fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("%2Fhome%2Fari"), "out={out}");
    // URL-encoded UNC (\\server\Users\...).
    let (out, _) = scrub_text("p=%5C%5Cserver%5CUsers%5CAri%5Crun.log fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("Ari"), "out={out}");
    // Plain UNC with Users segment (backslashes and forward slashes).
    for input in [
        r"\\SERVER\share\Users\Ari\run.log fps=60",
        "//server/share/Users/ari/run.log fps=60",
    ] {
        let (out, _) = scrub_text(input, &[]);
        assert!(out.contains("[folder]"), "input={input} out={out}");
        assert!(!out.to_lowercase().contains("ari\\run") && !out.to_lowercase().contains("ari/run"), "out={out}");
    }
    // Fixed: UNC shares and drive paths without a Users segment are
    // scrubbed too (host/share and drive roots are private), while URLs
    // and bare metric numbers are left alone.
    let (out, _) = scrub_text(r"\\SERVER\share\games\run.log fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("SERVER"), "UNC share must be scrubbed: {out}");
    assert!(out.contains("fps=60"), "metrics must survive: {out}");
    let (out, _) = scrub_text(r"C:\Games\Ari\run.log fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("Ari"), "drive path must be scrubbed: {out}");
    let (out, _) = scrub_text("see https://example.invalid/owner/repo fps=60", &[]);
    assert!(out.contains("https://example.invalid/owner/repo"), "URLs must not be drive-scrubbed: {out}");
    // Bare / double-encoded / mixed encoded path forms.
    for input in [
        r"p=%5CUsers%5CAri%5Crun.log fps=60",
        r"p=%255CUsers%255CAri%255Crun.log fps=60",
        r"p=file%3A%2F%2FC%3A%5CUsers%5CAri%5Crun.log fps=60",
        r"p=/home%2Fari%2Frun.log fps=60",
        r"p=C:%5CUsers%5CAri%5Crun.log fps=60",
    ] {
        let (out, _) = scrub_text(input, &[]);
        assert!(out.contains("[folder]") && !out.contains("Ari") && !out.contains("ari"), "input={input} out={out}");
    }
    // Proton-style Linux home under a drive letter & full urlenc UNC without remainder.
    let (out, _) = scrub_text(r"Z:\home\ari\run.log fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("ari"), "proton home path: {out}");
    let (out, _) = scrub_text(r"%5C%5CDESKTOP-XYZ%5CUsers%5CJohnDoe%5Crun.log fps=59.9", &[]);
    assert_eq!(out, "[folder] fps=59.9", "urlenc UNC left host prefix behind: {out}");
    // Nested hardware `host` dict survives while scalar `host` string & nested private keys are dropped.
    let (pc, _) = workbench_core::scrub::scrub_pc_info(&json!({"host": {"cpu": "Ryzen 7", "hostname": "PRIVATE"}, "os": "linux"}), &[]);
    assert_eq!(pc["host"]["cpu"], "Ryzen 7");
    assert!(pc["host"].get("hostname").is_none());
    let (pc_str, _) = workbench_core::scrub::scrub_pc_info(&json!({"host": "PRIVATE", "os": "linux"}), &[]);
    assert!(pc_str.get("host").is_none());
}

#[test]
fn encoded_unc_prefix_and_sid_count_parity() {
    // Encoded UNC with a share segment between host and Users (and its
    // double-encoded, encoded-IP-host, and mixed-separator forms): the
    // whole encoded prefix must be consumed, never left before [folder].
    for input in [
        r"%5C%5CDESKTOP-XYZ%5Cshare%5CUsers%5CJohnDoe%5Crun.log fps=59.9",
        r"%255C%255CDESKTOP-XYZ%255Cshare%255CUsers%255CJohnDoe%255Crun.log fps=59.9",
        r"%255C%255CDESKTOP-XYZ%255CUsers%255CJohnDoe%255Crun.log fps=59.9",
        r"%5C%5C192%2E168%2E1%2E42%5CUsers%5CJohnDoe%5Crun.log fps=59.9",
        r"%5C%5CDESKTOP-XYZ\Users\JohnDoe\run.log fps=59.9",
        r"p=%5C%5CDESKTOP-XYZ%5Cshare%5CUsers%5CJohnDoe%5Crun.log fps=59.9",
    ] {
        let (out, counts) = scrub_text(input, &[]);
        assert_eq!(counts.get("folder_paths").copied().unwrap_or(0), 1, "input={input} out={out} counts={counts:?}");
        assert!(!out.to_lowercase().contains("desktop-xyz") && !out.to_lowercase().contains("johndoe"), "input={input} out={out}");
        assert!(out.contains("[folder]") && out.contains("fps=59.9"), "input={input} out={out}");
        assert!(!out.contains("%5C") && !out.contains("%255C"), "encoded prefix leaked: input={input} out={out}");
    }
    // The share-segment case scrubs to exactly "[folder] fps=59.9".
    let (out, _) = scrub_text(r"%5C%5CDESKTOP-XYZ%5Cshare%5CUsers%5CJohnDoe%5Crun.log fps=59.9", &[]);
    assert_eq!(out, "[folder] fps=59.9");
    // Encoded UNC share path without a Users segment mirrors plain UNC.
    let (out, _) = scrub_text(r"%5C%5Cserver%5Cshare%5Cgames%5Crun.log fps=60", &[]);
    assert_eq!(out, "[folder] fps=60", "encoded UNC share must be scrubbed: {out}");
    // A bare Windows SID counts under both buckets (Python parity: a single
    // SID is tokens=1 + user_fields=1, total 2), in scrub and scan alike.
    let sid_input = "owner S-1-5-21-1111111111-2222222222-3333333333-1001 fps=59.9";
    let (out, counts) = scrub_text(sid_input, &[]);
    assert!(out.contains("[redacted]") && !out.contains("S-1-5-21"), "out={out}");
    assert_eq!(counts.get("tokens").copied().unwrap_or(0), 1, "counts={counts:?}");
    assert_eq!(counts.get("user_fields").copied().unwrap_or(0), 1, "counts={counts:?}");
    assert_eq!(workbench_core::scrub::total_counts(&counts), 2, "counts={counts:?}");
    let scanned = scan_pii(sid_input, &[]);
    assert_eq!(scanned.get("tokens").copied().unwrap_or(0), 1, "scanned={scanned:?}");
    assert_eq!(scanned.get("user_fields").copied().unwrap_or(0), 1, "scanned={scanned:?}");
    // SID + JWT: tokens=2 (one each), user_fields=1 (the SID only).
    let (_, counts2) = scrub_text("owner S-1-5-21-111-222-333-1001 tok eyJaaaaaaaa.eyJaaaaaaaa.aaaaaaaaaaaa fps=60", &[]);
    assert_eq!(counts2.get("tokens").copied().unwrap_or(0), 2, "counts={counts2:?}");
    assert_eq!(counts2.get("user_fields").copied().unwrap_or(0), 1, "counts={counts2:?}");
    // Idempotent: the scrubbed SID output does not recount on a second pass.
    let (out2, counts3) = scrub_text(&out, &[]);
    assert_eq!(out2, out);
    assert!(counts3.is_empty(), "second pass must count zero: {counts3:?}");
    // .gif is a screenshot extension through the draft builder too: stripped
    // by default, kept only when screenshots are opted in.
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("run.log"), "fps=60").unwrap();
    std::fs::write(run.join("shot.gif"), b"GIF89a-fake").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-GIF1", "S", false, None);
    assert!(!draft.files.iter().any(|f| f.name == "shot.gif"), "gif must be stripped by default: {:?}", draft.files.iter().map(|f| &f.name).collect::<Vec<_>>());
    let draft_gc = build_draft(
        &queue,
        &run,
        "AV-GIF2",
        "S",
        &BuildOptions { include_screenshots: true, ..Default::default() },
    )
    .unwrap();
    assert!(draft_gc.files.iter().any(|f| f.name == "shot.gif"), "gif kept when opted in: {:?}", draft_gc.files.iter().map(|f| &f.name).collect::<Vec<_>>());
}

#[test]
fn scan_pii_percent_decodes_once_for_encoded_email() {
    // Fixed: scrub_text itself redacts URL-encoded emails (%40).
    let (out, counts) = scrub_text("contact ari%40example.com fps=60", &[]);
    assert!(!out.contains("ari%40example.com"), "encoded email must be scrubbed: {out}");
    assert!(out.contains("[redacted]"), "out={out}");
    assert!(counts.get("emails").copied().unwrap_or(0) >= 1, "counts={counts:?}");
    let scanned = scan_pii("contact ari%40example.com fps=60", &[]);
    assert!(scanned.get("emails").copied().unwrap_or(0) >= 1, "scanned={scanned:?}");
    // The scan gate uses scan_pii semantics, so a raw encoded payload is
    // still flagged; the scrubbed payload is clean.
    let payload = json!({"files": {"a.log": "contact ari%40example.com fps=60"}});
    assert!(!scan_payload_for_pii(&payload, &[]).is_empty());
    let (clean, _) = scrub_payload(&payload, &[]);
    assert!(scan_payload_for_pii(&clean, &[]).is_empty(), "scrubbed payload must scan clean");
}

#[test]
fn scrub_edge_names_ipv6_and_regex_metachars() {
    // extra_names shorter than 3 chars are ignored; metachars are escaped.
    let (out, _) = scrub_text("Al met a+b here fps=60", &["Al".to_string(), "a+b".to_string()]);
    assert!(out.contains("Al"), "short name must be ignored: {out}");
    assert!(!out.contains("a+b"), "metachar name must be treated literally: {out}");
    assert!(out.contains("[user]"));
    // Fixed: names ending in non-word chars match reliably (no \b trap).
    let (out_named, _) = scrub_text("met a+b[.] here fps=60", &["a+b[.]".to_string()]);
    assert!(!out_named.contains("a+b[.]") && out_named.contains("[user]"), "non-word-ending name must be scrubbed: {out_named}");
    // Empty / whitespace-only extra names: no panic, no-op.
    let (out2, _) = scrub_text("fps=60", &["".to_string(), "   ".to_string()]);
    assert_eq!(out2, "fps=60");
    // IPv6: loopback/unspecified preserved, global redacted.
    let (out3, counts3) = scrub_text("a ::1 b :: c 2001:db8::1 d fe80::1%eth0 e fps=60", &[]);
    assert!(out3.contains("::1"), "out={out3}");
    assert!(!out3.contains("2001:db8::1"), "out={out3}");
    assert!(counts3.get("network_ids").copied().unwrap_or(0) >= 1, "counts={counts3:?}");
    // Fixed: an unterminated PEM block loses header and base64 body lines
    // even though the END marker is missing; following prose survives.
    let (pem_out, _) = scrub_text("-----BEGIN PRIVATE KEY-----\nQUJDREVGRw==\nrest fps=60", &[]);
    assert!(!pem_out.contains("QUJDREVGRw==") && !pem_out.contains("BEGIN"), "unterminated PEM must be eaten: {pem_out}");
    assert!(pem_out.contains("rest fps=60"), "prose after PEM must survive: {pem_out}");
    let (pem_ok, _) = scrub_text("-----BEGIN PRIVATE KEY-----\nQUJDREVGRw==\n-----END PRIVATE KEY-----\nrest fps=60", &[]);
    assert!(!pem_ok.contains("QUJDREVGRw=="), "terminated PEM must be eaten: {pem_ok}");
}

#[test]
fn nested_report_counts_total_does_not_double_count_at_depth2() {
    // Fixed: at two levels of wrapping the report holds only the leaf entry
    // ("level1.zip/level2.zip/deep.log"), with no parent-total duplicate,
    // so counts_total sums the single folder-path hit once.
    // Two wraps total: outer -> "level1.zip" -> "level2.zip" -> deep.log.
    let innermost = make_zip(&[("deep.log", br"C:\Users\Ari\deep.log fps=1".as_ref())]);
    let level2_zip = make_zip(&[("level2.zip", innermost.as_slice())]);
    let outer = make_zip(&[("level1.zip", level2_zip.as_slice())]);
    let (_out, report) = scrub_zip_bytes(&outer, &ScrubOptions::default(), &[]).unwrap();
    assert!(report.contains_key("level1.zip/level2.zip/deep.log"), "report={report:?}");
    assert!(!report.contains_key("level1.zip/level2.zip"), "parent-total duplicate must be gone, report={report:?}");
    let totals = counts_total(&report);
    assert_eq!(totals.get("folder_paths").copied().unwrap_or(0), 1, "totals={totals:?} report={report:?}");
}

// ---------------------------------------------------------------- client

#[test]
fn trailing_slash_base_url_never_doubles_slash() {
    // Unit level: settings trimming.
    for (raw, want) in [
        ("http://127.0.0.1:9", "http://127.0.0.1:9"),
        ("http://127.0.0.1:9/", "http://127.0.0.1:9"),
        ("http://127.0.0.1:9///", "http://127.0.0.1:9"),
        ("  http://127.0.0.1:9/  ", "http://127.0.0.1:9"),
        ("http://127.0.0.1:9/api/", "http://127.0.0.1:9/api"),
    ] {
        let mut s = Settings::default();
        s.api_base_url = raw.to_string();
        assert_eq!(s.base_url_trimmed(), want, "raw={raw:?}");
    }
    // Wire level: request line must be exactly "GET /health" / "POST /luna/...".
    let server = MockServer::start(vec![
        (200, r#"{"ok":true}"#.to_string()),
        (200, r#"{"accepted":true}"#.to_string()),
    ]);
    let c1 = ActivityClient::new(settings_for(&format!("{}/", server.base_url)));
    assert!(c1.health().unwrap().ok);
    let c2 = ActivityClient::new(settings_for(&format!("{}///", server.base_url)));
    assert_eq!(c2.send_draft(&json!({"run_code": "AV-1"})).unwrap().status, 200);
    let reqs = server.captured();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].starts_with("GET /health"), "req0={}", reqs[0].lines().next().unwrap_or(""));
    assert!(reqs[1].starts_with("POST /luna/drafts"), "req1={}", reqs[1].lines().next().unwrap_or(""));
    assert!(!reqs.iter().any(|r| r.contains("//luna") || r.contains("//health")), "doubled slash in {reqs:?}");
    server.finish();
}

#[test]
fn non_json_html_500_502_bodies_preserved_as_status_errors() {
    let html500 = "<html><head><title>500</title></head><body>Internal Server Error</body></html>";
    let server = MockServer::start(vec![(500, html500.to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url)); // auto_send off
    let err = client.health().unwrap_err();
    assert_eq!(err.status(), Some(500));
    assert!(err.body().unwrap_or("").contains("Internal Server Error"), "body={err:?}");
    assert!(err.body_value().is_none(), "HTML must not parse as JSON: {err:?}");
    assert!(err.is_retryable());
    assert_eq!(server.request_count(), 1, "auto_send off => exactly one attempt");
    server.finish();

    let html502 = "<html><body>502 Bad Gateway nginx</body></html>";
    let server2 = MockServer::start(vec![(502, html502.to_string())]);
    let client2 = ActivityClient::new(settings_for(&server2.base_url));
    let err2 = client2.assignments().unwrap_err();
    assert_eq!(err2.status(), Some(502));
    assert!(err2.body().unwrap_or("").contains("502 Bad Gateway"), "body={err2:?}");
    assert_eq!(server2.request_count(), 1);
    server2.finish();
}

#[test]
fn retry_exhaustion_on_502_html_when_auto_send_on() {
    let server = MockServer::start(vec![
        (502, "<html>bad gateway 1</html>".to_string()),
        (502, "<html>bad gateway 2</html>".to_string()),
        (502, "<html>bad gateway 3</html>".to_string()),
    ]);
    let mut s = settings_for(&server.base_url);
    s.auto_send_runs = true;
    let client = ActivityClient::new(s);
    let err = client.send_draft(&json!({"run_code": "AV-1"})).unwrap_err();
    assert_eq!(err.status(), Some(502));
    assert!(err.body().unwrap_or("").contains("bad gateway 3"), "last body wins: {err:?}");
    assert_eq!(server.request_count(), 3, "auto on => 3 attempts on retryable 5xx");
    server.finish();
}

#[test]
fn garbage_200_and_html_422_bodies_are_decode_errors() {
    // Health with non-JSON 200: clean Json error, no panic, no retry.
    let server = MockServer::start(vec![(200, "this is not json".to_string())]);
    let client = ActivityClient::new(settings_for(&server.base_url));
    match client.health() {
        Err(ClientError::Json(_)) => {}
        other => panic!("expected Json error, got {other:?}"),
    }
    assert_eq!(server.request_count(), 1);
    server.finish();
    // Fixed: send_draft never maps a garbage 200 or an HTML 422 body to
    // Accepted. Garbage 200 is a Json decode error; HTML 422 stays a
    // structured HTTP status error with the raw body preserved.
    let server2 = MockServer::start(vec![
        (200, "not json at all".to_string()),
        (422, "<html>Unprocessable Entity</html>".to_string()),
        (200, "also not json".to_string()),
    ]);
    let client2 = ActivityClient::new(settings_for(&server2.base_url));
    match client2.send_draft(&json!({"run_code": "AV-1"})) {
        Err(ClientError::Json(_)) => {}
        other => panic!("expected Json error for garbage 200, got {other:?}"),
    }
    let err422 = client2.send_draft(&json!({"run_code": "AV-1"})).unwrap_err();
    assert_eq!(err422.status(), Some(422), "err={err422:?}");
    assert!(err422.body().unwrap_or("").contains("Unprocessable Entity"), "body preserved: {err422:?}");
    // unlink on a garbage 200 is an error too, not Ok(false).
    match client2.unlink() {
        Err(ClientError::Json(_)) => {}
        other => panic!("expected Json error for garbage unlink 200, got {other:?}"),
    }
    assert_eq!(server2.request_count(), 3);
    server2.finish();
    let _ = DraftSendOutcome::Accepted;
}

#[test]
fn optin_disabled_blocks_every_method_before_any_socket() {
    let (listener, base) = bound_listener_no_accept();
    let mut s = settings_for(&base);
    s.connect_activity = false;
    s.transparency_accepted = false; // OptIn must win over Transparency for pair()
    s.token = Some("tok".to_string()); // token presence must not matter
    let client = ActivityClient::new(s);
    assert_eq!(client.health().unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.pair("CODE", "dev").unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.unlink().unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.assignments().unwrap_err(), ClientError::OptInDisabled);
    assert_eq!(client.send_draft(&json!({"run_code": "AV-1"})).unwrap_err(), ClientError::OptInDisabled);
    assert_no_connection(&listener);
    drop(listener);
}

#[test]
fn missing_token_and_transparency_gates_block_before_socket() {
    let (listener, base) = bound_listener_no_accept();
    let mut s = settings_for(&base);
    s.token = None;
    let client = ActivityClient::new(s);
    assert_eq!(client.unlink().unwrap_err(), ClientError::MissingToken);
    assert_eq!(client.assignments().unwrap_err(), ClientError::MissingToken);
    assert_eq!(client.send_draft(&json!({"run_code": "AV-1"})).unwrap_err(), ClientError::MissingToken);
    // Whitespace-only token is also missing.
    let mut s2 = settings_for(&base);
    s2.token = Some("   ".to_string());
    assert_eq!(ActivityClient::new(s2).assignments().unwrap_err(), ClientError::MissingToken);
    // Transparency gate: pair blocked pre-socket; other methods unaffected.
    let mut s3 = settings_for(&base);
    s3.transparency_accepted = false;
    assert_eq!(ActivityClient::new(s3).pair("CODE", "dev").unwrap_err(), ClientError::TransparencyNotAccepted);
    assert_no_connection(&listener);
    drop(listener);
}

#[test]
fn unreachable_closed_port_is_network_error_in_both_retry_modes() {
    for auto in [false, true] {
        let mut s = settings_for(&closed_port_base());
        s.auto_send_runs = auto;
        let client = ActivityClient::new(s);
        match client.health() {
            Err(ClientError::Network(_)) => {}
            other => panic!("auto={auto} expected Network, got {other:?}"),
        }
    }
}

#[test]
fn drop_server_counts_exact_retry_attempts() {
    let (base, count) = drop_server();
    // health: auto off = 1 connection, auto on = 3 connections.
    let mut before = *count.lock().unwrap();
    let c_off = ActivityClient::new(settings_for(&base));
    assert!(c_off.health().is_err());
    assert_eq!(attempts_since(&count, before), 1, "health auto off");
    before = *count.lock().unwrap();
    let mut s_on = settings_for(&base);
    s_on.auto_send_runs = true;
    let c_on = ActivityClient::new(s_on);
    assert!(c_on.health().is_err());
    assert_eq!(attempts_since(&count, before), 3, "health auto on");
    // send_draft: same contract.
    before = *count.lock().unwrap();
    let c_off2 = ActivityClient::new(settings_for(&base));
    assert!(c_off2.send_draft(&json!({"run_code": "AV-1"})).is_err());
    assert_eq!(attempts_since(&count, before), 1, "send_draft auto off");
    before = *count.lock().unwrap();
    let mut s_on2 = settings_for(&base);
    s_on2.auto_send_runs = true;
    let c_on2 = ActivityClient::new(s_on2);
    assert!(c_on2.send_draft(&json!({"run_code": "AV-1"})).is_err());
    assert_eq!(attempts_since(&count, before), 3, "send_draft auto on");
}

// ---------------------------------------------------------------- drafts

#[test]
fn corrupt_manifests_are_skipped_without_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_clean_run(&run);
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let good = build_in(&queue, &run, "AV-GOOD1", "S", false, None);
    // Corrupt siblings of every flavour.
    for name in ["bad-json", "bad-empty", "bad-truncated", "bad-missing-fields", "bad-utf8"] {
        std::fs::create_dir_all(queue.dir.join(name)).unwrap();
    }
    std::fs::write(queue.dir.join("bad-json/manifest.json"), "{not json!!").unwrap();
    std::fs::write(queue.dir.join("bad-empty/manifest.json"), "").unwrap();
    std::fs::write(queue.dir.join("bad-truncated/manifest.json"), "{\"id\":").unwrap();
    std::fs::write(queue.dir.join("bad-missing-fields/manifest.json"), "{}").unwrap();
    std::fs::write(queue.dir.join("bad-utf8/manifest.json"), vec![0xff, 0xfe, 0x00, 0x61]).unwrap();
    // Stray top-level .json file and a dir with no manifest at all.
    std::fs::write(queue.dir.join("stray.json"), "garbage").unwrap();
    std::fs::create_dir_all(queue.dir.join("no-manifest")).unwrap();
    let listed = queue.list();
    assert_eq!(listed.len(), 1, "only the good draft survives: {:?}", listed.iter().map(|d| &d.id).collect::<Vec<_>>());
    assert_eq!(listed[0].id, good.id);
    assert!(queue.get(&good.id).is_some());
    assert!(queue.get("bad-json").is_none());
    // load(): corrupt => Json error; absent => Io error. Neither panics.
    assert!(matches!(queue.load("bad-json"), Err(DraftError::Json(_))), "load bad={:?}", queue.load("bad-json"));
    assert!(matches!(queue.load("never-existed"), Err(DraftError::Io(_))));
}

#[test]
fn queue_list_on_missing_dir_and_file_path_is_empty_not_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = DraftQueue::new(tmp.path().join("does-not-exist"));
    assert!(missing.list().is_empty());
    assert!(missing.get("anything").is_none());
    let file_path = tmp.path().join("a-file");
    std::fs::write(&file_path, "not a dir").unwrap();
    let file_queue = DraftQueue::new(file_path);
    assert!(file_queue.list().is_empty());
}

#[test]
fn expiry_boundary_now_equals_expires_at_is_not_expired() {
    let mut d = bare_draft("d1", DraftStatus::Pending, Some(1000));
    assert!(!d.is_expired(999));
    assert!(!d.is_expired(1000), "now == expires_at must NOT be expired (strict >)");
    assert!(d.is_expired(1001));
    assert_eq!(d.countdown_secs(900), Some(100));
    assert_eq!(d.countdown_secs(1000), Some(0));
    assert_eq!(d.countdown_secs(1100), Some(0), "countdown clamps at 0");
    d.refresh_expiry(1000);
    assert_eq!(d.status, DraftStatus::Pending);
    d.refresh_expiry(1001);
    assert_eq!(d.status, DraftStatus::DeadExpired);
    // Terminal-success statuses never decay to dead_expired.
    for st in [DraftStatus::Sent, DraftStatus::LateAccepted] {
        let mut s = bare_draft("d2", st.clone(), Some(1000));
        s.refresh_expiry(9999);
        assert_eq!(s.status, st.clone(), "status {st} must be sticky");
    }
    // Quarantined / hardware-mismatch DO decay.
    for st in [DraftStatus::QuarantinedPii, DraftStatus::HardwareMismatch] {
        let mut q = bare_draft("d3", st, Some(1000));
        q.refresh_expiry(1001);
        assert_eq!(q.status, DraftStatus::DeadExpired);
    }
    // No expiry instant: never expires.
    let none_d = bare_draft("d4", DraftStatus::Pending, None);
    assert!(!none_d.is_expired(i64::MAX));
    assert_eq!(none_d.countdown_secs(0), None);
}

#[test]
fn list_and_load_persist_expiry_refresh_consistently() {
    let tmp = tempfile::tempdir().unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let now = chrono::Utc::now().timestamp();
    let past = bare_draft("past1", DraftStatus::Pending, Some(now - 5));
    queue.save(&past).unwrap();
    let future = bare_draft("future1", DraftStatus::Pending, Some(now + 3600));
    queue.save(&future).unwrap();
    let listed = queue.list();
    assert_eq!(listed.iter().find(|d| d.id == "past1").unwrap().status, DraftStatus::DeadExpired);
    assert_eq!(listed.iter().find(|d| d.id == "future1").unwrap().status, DraftStatus::Pending);
    // Fixed: list() persists the expiry transition, and load() also
    // refreshes, so both report DeadExpired for the expired draft.
    let loaded = queue.load("past1").unwrap();
    assert_eq!(loaded.status, DraftStatus::DeadExpired, "expiry refresh must persist");
    // A non-expired quarantined draft keeps its status and counts through
    // list()/load() refresh cycles (no overwrite back to pending).
    let mut quarantined = bare_draft("quar1", DraftStatus::QuarantinedPii, Some(now + 3600));
    quarantined.pii_counts.insert("emails".to_string(), 2);
    queue.save(&quarantined).unwrap();
    assert_eq!(queue.list().iter().find(|d| d.id == "quar1").unwrap().status, DraftStatus::QuarantinedPii);
    let loaded_q = queue.load("quar1").unwrap();
    assert_eq!(loaded_q.status, DraftStatus::QuarantinedPii);
    assert_eq!(loaded_q.pii_counts.get("emails"), Some(&2));
}

#[test]
fn batch_send_mixed_200_422_500_outcomes() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_clean_run(&run);
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let _a = build_in(&queue, &run, "AV-MIX1", "S", false, None);
    let _b = build_in(&queue, &run, "AV-MIX2", "X", false, None);
    let _c = build_in(&queue, &run, "AV-MIX3", "S", false, None);
    // Response order follows queue.list() order (created_at desc, id asc),
    // so assert on the outcome multiset + per-draft persisted status.
    let server = MockServer::start(vec![
        (200, r#"{"accepted":true}"#.to_string()),
        (422, r#"{"quarantined":true,"pii_counts":{"emails":2}}"#.to_string()),
        (500, "<html>boom</html>".to_string()),
    ]);
    let client = ActivityClient::new(settings_for(&server.base_url)); // auto off: 500 = 1 attempt
    let results = batch_send_pending(&queue, &client);
    assert_eq!(results.len(), 3);
    assert_eq!(server.request_count(), 3);
    let oks: Vec<_> = results.iter().filter(|r| r.error.is_none()).collect();
    assert_eq!(oks.len(), 2);
    assert!(oks.iter().any(|r| r.status == Some(DraftStatus::Sent)), "results={results:?}");
    assert!(oks.iter().any(|r| r.status == Some(DraftStatus::QuarantinedPii)), "results={results:?}");
    let errs: Vec<_> = results.iter().filter(|r| r.error.is_some()).collect();
    assert_eq!(errs.len(), 1);
    assert!(errs[0].error.as_deref().unwrap_or("").contains("500"), "err={:?}", errs[0].error);
    assert_eq!(errs[0].status, None);
    // Persisted queue reflects all three outcomes; the 500 draft stays
    // Pending with last_error recorded.
    let persisted = queue.list();
    let count = |st: DraftStatus| persisted.iter().filter(|d| d.status == st).count();
    assert_eq!(count(DraftStatus::Sent), 1);
    assert_eq!(count(DraftStatus::QuarantinedPii), 1);
    assert_eq!(count(DraftStatus::Pending), 1);
    let pending = persisted.iter().find(|d| d.status == DraftStatus::Pending).unwrap();
    assert!(pending.last_error.as_deref().unwrap_or("").contains("500"), "last_error={:?}", pending.last_error);
    let quarantined = persisted.iter().find(|d| d.status == DraftStatus::QuarantinedPii).unwrap();
    assert_eq!(quarantined.pii_counts.get("emails"), Some(&2));
    server.finish();
}

#[test]
fn crashed_draft_without_csv_has_zero_frames_and_preserves_diagnostics() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("failed");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(
        run.join("crash.log"),
        "DXGI_ERROR_DEVICE_REMOVED 0x887A0005 module=game.dll exit_code=3 path=C:\\Users\\Ari\\logs\\crash.log",
    )
    .unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-CRASHX", "X", true, None);
    assert!(draft.crashed);
    assert_eq!(draft.stats.total_frames, 0, "no CSV and no JSON metrics => 0 frames");
    assert!(draft.samples.is_empty());
    assert_eq!(draft.stats.avg_fps, 0.0);
    let text = draft.file_text("crash.log").unwrap();
    assert!(text.contains("DXGI_ERROR_DEVICE_REMOVED") && text.contains("0x887A0005") && text.contains("game.dll"), "text={text}");
    assert!(!text.contains("Ari"));
    // With a JSON summary carrying metrics (still no CSV): total_frames and
    // avg_fps are lifted from the JSON.
    let run2 = tmp.path().join("failed2");
    std::fs::create_dir_all(&run2).unwrap();
    std::fs::write(run2.join("crash.log"), "VK_ERROR_DEVICE_LOST 0x887A0005 game.dll").unwrap();
    std::fs::write(run2.join("summary.json"), r#"{"totalRows":321,"avgFps":55.5}"#).unwrap();
    let draft2 = build_in(&queue, &run2, "AV-CRASHY", "S", true, None);
    assert_eq!(draft2.stats.total_frames, 321);
    assert_eq!(draft2.stats.avg_fps, 55.5);
    assert!(draft2.samples.is_empty());
}

#[test]
fn empty_directory_builds_empty_pending_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("empty-run");
    std::fs::create_dir_all(&run).unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-EMPTY1", "S", false, None);
    assert!(draft.files.is_empty());
    assert_eq!(draft.stats.total_frames, 0);
    assert_eq!(draft.status, DraftStatus::Pending);
    assert_eq!(draft.total_replacements(), 0);
}

#[test]
fn screenshot_flag_keeps_name_but_binary_bytes_not_in_text_request() {
    // With include_screenshots the .png is collected as a DraftFile with
    // empty text. The request payload carries text files only, so binary
    // screenshot bytes are never serialized into it (no lossy corruption).
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("run.log"), "fps=60").unwrap();
    std::fs::write(run.join("screen.png"), b"\x89PNG\r\n\x1a\nfake-png-bytes").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_draft(
        &queue,
        &run,
        "AV-SHOT1",
        "S",
        &BuildOptions { include_screenshots: true, ..Default::default() },
    )
    .unwrap();
    assert!(draft.files.iter().any(|f| f.name == "screen.png"), "files={:?}", draft.files.iter().map(|f| &f.name).collect::<Vec<_>>());
    let req = draft.to_request();
    assert!(!req.payload.files.contains_key("screen.png"), "binary screenshot bytes must not enter the text payload: {:?}", req.payload.files.keys().collect::<Vec<_>>());
    assert!(req.payload.files.contains_key("run.log"));
}

#[test]
fn non_pending_drafts_are_never_resent() {
    // Fixed send gate: only Pending drafts transmit. A quarantined,
    // sent, late-accepted, or hardware-mismatch draft is rejected with a
    // descriptive error before any socket opens (proven with a listener
    // that would flag any connection).
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_clean_run(&run);
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let (listener, base) = bound_listener_no_accept();
    let client = ActivityClient::new(settings_for(&base));
    for status in [
        DraftStatus::QuarantinedPii,
        DraftStatus::Sent,
        DraftStatus::LateAccepted,
        DraftStatus::HardwareMismatch,
    ] {
        let mut d = build_in(&queue, &run, "AV-GATE1", "S", false, None);
        d.status = status.clone();
        queue.save(&d).unwrap();
        let err = send_queued_draft(&queue, &client, &mut d).unwrap_err();
        assert!(
            err.to_string().contains("cannot be sent") && err.to_string().contains(status.as_str()),
            "status={status} err={err}"
        );
        assert_eq!(queue.get(&d.id).unwrap().status, status, "status must be unchanged");
    }
    assert_no_connection(&listener);
    drop(listener);
    // Contrast: a *Pending* draft whose text is mutated dirty after build
    // IS quarantined locally with no socket at all (opt-in-off client
    // would error if the gate were skipped).
    let mut d2 = build_in(&queue, &run, "AV-DIRTY1", "S", false, None);
    assert_eq!(d2.status, DraftStatus::Pending);
    d2.files.iter_mut().find(|f| f.name == "run.log").unwrap().text = "mail ari@example.com fps=60".to_string();
    queue.save(&d2).unwrap();
    let offline = ActivityClient::new(Settings::default());
    let st = send_queued_draft(&queue, &offline, &mut d2).unwrap();
    assert_eq!(st, DraftStatus::QuarantinedPii);
    assert_eq!(queue.get(&d2.id).unwrap().status, DraftStatus::QuarantinedPii);
    // An already-Sent draft cannot be re-sent: exactly one transmission.
    let server = MockServer::start(vec![(200, r#"{"accepted":true}"#.to_string())]);
    let client2 = ActivityClient::new(settings_for(&server.base_url));
    let mut d3 = build_in(&queue, &run, "AV-RESEND", "S", false, None);
    assert_eq!(send_queued_draft(&queue, &client2, &mut d3).unwrap(), DraftStatus::Sent);
    let err = send_queued_draft(&queue, &client2, &mut d3).unwrap_err();
    assert!(err.to_string().contains("cannot be sent"), "err={err}");
    assert_eq!(server.request_count(), 1, "duplicate send must not transmit");
    server.finish();
}

// ---------------------------------------------------------------- claims

#[test]
fn claims_both_case_and_whitespace_matrix() {
    for raw in ["BOTH", "both", "Both", "bOtH", " both ", "  BOTH\t", "\nBoth "] {
        let specs = expand_assignment(&assignment_with_console(raw));
        assert_eq!(specs.len(), 2, "raw={raw:?}");
        assert_eq!(specs[0].console, "S", "raw={raw:?}");
        assert_eq!(specs[1].console, "X", "raw={raw:?}");
        // Both specs carry the claim/run fields verbatim.
        for s in &specs {
            assert_eq!(s.claim_id, 7);
            assert_eq!(s.build_id, 9);
            assert_eq!(s.run_code, "AV-1234");
            assert_eq!(s.owner, "owner");
            assert_eq!(s.snapshot_tag, "v1");
            assert_eq!(s.expires_at, 4102444800);
        }
    }
    for (raw, want) in [("S", "S"), ("s", "S"), (" s ", "S"), ("X", "X"), ("x", "X"), ("\tX\n", "X")] {
        let specs = expand_assignment(&assignment_with_console(raw));
        assert_eq!(specs.len(), 1, "raw={raw:?}");
        assert_eq!(specs[0].console, want, "raw={raw:?}");
    }
    // Empty assignment list expands to nothing.
    assert!(expand_assignments(&[]).is_empty());
    // Mixed list: BOTH counts twice.
    let list = vec![
        assignment_with_console("both"),
        assignment_with_console("S"),
        assignment_with_console("x"),
    ];
    assert_eq!(expand_assignments(&list).len(), 4);
}

#[test]
fn claims_invalid_console_is_rejected() {
    // Fixed: unknown consoles (incl. empty) are rejected by expanding to
    // no specs. Only S/X/BOTH (trimmed, case-insensitive) are valid on
    // assignments, and only S/X on drafts.
    for raw in ["PS5", " ps5 ", "", "   ", "Series S", "S/X", "both consoles", "series-s"] {
        let specs = expand_assignment(&assignment_with_console(raw));
        assert!(specs.is_empty(), "raw={raw:?} must be rejected, got {specs:?}");
    }
    // Draft building validates the same way (S/X only).
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_clean_run(&run);
    let queue = DraftQueue::new(tmp.path().join("queue"));
    for bad in ["", "PS5", "BOTH", "Series S"] {
        let err = build_draft(&queue, &run, "AV-BADCON", bad, &BuildOptions::default()).unwrap_err();
        assert!(err.to_string().contains("invalid console"), "console={bad:?} err={err}");
    }
    let ok = build_draft(&queue, &run, "AV-OKCON", " s ", &BuildOptions::default()).unwrap();
    assert_eq!(ok.console, "S", "lowercase/whitespace console normalizes to S");
}

#[test]
fn claims_verify_sha256_case_whitespace_length_and_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let path: PathBuf = tmp.path().join("f.bin");
    std::fs::write(&path, b"abc").unwrap();
    let lower = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let upper = lower.to_ascii_uppercase();
    let mixed = "Ba7816Bf8F01cFeA414140De5dae2223B00361A396177A9cb410ff61F20015Ad";
    assert!(verify_sha256(&path, lower).unwrap());
    assert!(verify_sha256(&path, &upper).unwrap(), "uppercase hex must verify");
    assert!(verify_sha256(&path, mixed).unwrap(), "mixed-case hex must verify");
    assert!(verify_sha256(&path, &format!("  {lower}  ")).unwrap(), "surrounding spaces trimmed");
    assert!(verify_sha256(&path, &format!("\t{upper}\n")).unwrap());
    // Wrong / short / empty expected values are Ok(false), never Err/panic.
    assert!(!verify_sha256(&path, "0000000000000000000000000000000000000000000000000000000000000000").unwrap());
    assert!(!verify_sha256(&path, "abc").unwrap());
    assert!(!verify_sha256(&path, "").unwrap());
    assert!(!verify_sha256(&path, "   ").unwrap());
    assert!(!verify_sha256(&path, &format!("{lower}00")).unwrap());
    // sha256_file agrees with the known vector.
    assert_eq!(sha256_file(&path).unwrap(), lower);
    // Empty file known vector.
    let empty = tmp.path().join("empty.bin");
    std::fs::write(&empty, b"").unwrap();
    assert!(verify_sha256(&empty, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855").unwrap());
    // Missing file: Err (io), for both helpers. Directory path: Err too.
    let missing = tmp.path().join("does-not-exist.bin");
    assert!(verify_sha256(&missing, lower).is_err());
    assert!(sha256_file(&missing).is_err());
    assert!(verify_sha256(tmp.path(), lower).is_err(), "directory path must error, not panic");
    assert!(sha256_file(tmp.path()).is_err());
}

// ---------------------------------------------------------------- Wave-2 fixes: misc

#[test]
fn proton_steam_sid_mfa_ipv4_gif_and_trailing_punct() {
    // Steam userdata tree (id + files) is folder-scrubbed.
    let (out, _) = scrub_text(r"C:\Program Files\Steam\userdata\76561198012345678\config.vdf fps=60", &[]);
    assert!(out.contains("[folder]") && !out.contains("76561198012345678"), "steam: {out}");
    // Windows SID.
    let (out, _) = scrub_text("user S-1-5-21-111-222-333-1001 fps=60", &[]);
    assert!(out.contains("[redacted]") && !out.contains("S-1-5-21"), "sid: {out}");
    // Discord MFA token.
    let (out, _) = scrub_text("tok mfa.abcDEF1234567890abcDEF12 end fps=60", &[]);
    assert!(out.contains("[redacted]") && !out.contains("mfa."), "mfa: {out}");
    // New pc-info private keys are dropped.
    let info = json!({
        "gpu": "RTX", "sid": "S-1-5-21-1-2-3-4", "user_sid": "S-1-5-21-1-2-3-4",
        "windows_sid": "S-1-5-21-1-2-3-4", "host": "MYPC", "machine_name": "MYPC",
        "device_name": "MYPC", "pc_name": "MYPC", "computer_name": "MYPC"
    });
    let (cleaned, _) = workbench_core::scrub::scrub_pc_info(&info, &[]);
    for k in ["sid", "user_sid", "windows_sid", "host", "machine_name", "device_name", "pc_name", "computer_name"] {
        assert!(cleaned.get(k).is_none(), "{k} must be dropped: {cleaned}");
    }
    assert_eq!(cleaned["gpu"], "RTX");
    // Invalid IPv4 octets are not addresses: preserved, not redacted.
    let (out, counts) = scrub_text("a 999.999.999.999 b 300.1.1.1 c 192.168.1.42 fps=60", &[]);
    assert!(out.contains("999.999.999.999") && out.contains("300.1.1.1"), "invalid IPv4 preserved: {out}");
    assert!(!out.contains("192.168.1.42"), "valid IPv4 redacted: {out}");
    assert_eq!(counts.get("network_ids").copied().unwrap_or(0), 1, "counts={counts:?}");
    // gif is a screenshot extension: stripped by default, kept when opted in.
    let zip_bytes = make_zip(&[
        ("shot.gif", b"gif-bytes".as_ref()),
        ("a.log", b"fps=60".as_ref()),
    ]);
    let (out_bytes, _) = scrub_zip_bytes(&zip_bytes, &ScrubOptions::default(), &[]).unwrap();
    assert!(!read_zip(&out_bytes).iter().any(|(n, _)| n == "shot.gif"), "gif stripped by default");
    let (out_bytes, _) = scrub_zip_bytes(&zip_bytes, &ScrubOptions { include_screenshots: true }, &[]).unwrap();
    assert!(read_zip(&out_bytes).iter().any(|(n, _)| n == "shot.gif"), "gif kept when screenshots opted in");
    // Trailing punctuation after a path survives the [folder] replacement.
    let (out, _) = scrub_text(r"see C:\Users\Ari\run.log, next fps=60", &[]);
    assert!(out.contains("[folder], next"), "comma must survive: {out}");
    let (out, _) = scrub_text("path=/home/ari/run.log; fps=60", &[]);
    assert!(out.contains("[folder]; fps=60"), "semicolon must survive: {out}");
}

#[test]
fn crash_summary_populated_only_when_crashed() {
    let tmp = tempfile::tempdir().unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let run = tmp.path().join("failed");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(
        run.join("crash.log"),
        "DXGI_ERROR_DEVICE_REMOVED 0x887A0005 module=game.dll VK_ERROR_DEVICE_LOST physx.dll",
    )
    .unwrap();
    let crashed = build_in(&queue, &run, "AV-CSUM1", "X", true, None);
    let summary = crashed.crash_summary.clone().expect("crashed draft carries a summary");
    for needle in ["DXGI_ERROR_DEVICE_REMOVED", "0x887A0005", "game.dll", "VK_ERROR_DEVICE_LOST"] {
        assert!(summary.contains(needle), "summary={summary}");
    }
    let req = crashed.to_request();
    assert_eq!(req.payload.crash_summary.as_deref(), Some(summary.as_str()));
    assert!(req.payload.pacing.is_none() && req.payload.stability.is_none() && req.payload.graphics.is_none() && req.payload.gates.is_none());
    let not_crashed = build_in(&queue, &run, "AV-CSUM2", "X", false, None);
    assert!(not_crashed.crash_summary.is_none());
    assert!(not_crashed.to_request().payload.crash_summary.is_none(), "no summary without crashed=true");
    let value = not_crashed.to_request().to_value();
    assert!(value["payload"].get("crash_summary").is_none(), "crash_summary omitted when none: {value}");
}

#[test]
fn csv_frametime_column_wins_over_frame_index() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("frames.csv"), "frame,msbetweenpresents\n1,16.7\n2,17.5\n3,16.9\n").unwrap();
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-CSV1", "S", false, None);
    assert_eq!(draft.samples.len(), 3, "samples={:?}", draft.samples);
    assert!((draft.samples[0] - 16.7).abs() < 1e-9 && (draft.samples[1] - 17.5).abs() < 1e-9, "samples={:?}", draft.samples);
    // Named frame_time_ms header works too.
    let run2 = tmp.path().join("run2");
    std::fs::create_dir_all(&run2).unwrap();
    std::fs::write(run2.join("frames.csv"), "frame_time_ms,frame\n8.25,1\n9.5,2\n").unwrap();
    let draft2 = build_in(&queue, &run2, "AV-CSV2", "S", false, None);
    assert_eq!(draft2.samples, vec![8.25, 9.5], "samples={:?}", draft2.samples);
}

#[test]
fn queue_delete_removes_draft_and_missing_is_false() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("run");
    write_clean_run(&run);
    let queue = DraftQueue::new(tmp.path().join("queue"));
    let draft = build_in(&queue, &run, "AV-DEL1", "S", false, None);
    assert!(queue.delete(&draft.id).unwrap());
    assert!(queue.list().is_empty());
    assert!(!queue.delete(&draft.id).unwrap(), "second delete reports false");
    assert!(queue.delete("../outside").is_err(), "path traversal id rejected");
}

#[test]
fn settings_corrupt_warns_and_save_is_atomic() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");
    std::fs::write(&path, "{not json").unwrap();
    let (loaded, warning) = Settings::load_from_with_warning(&path);
    assert!(warning.is_some(), "corrupt settings must surface a warning");
    assert!(loaded.token.is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json", "corrupt file untouched by load");
    // Atomic save round-trips and leaves no temp files behind.
    let mut s = Settings::default();
    s.token = Some("tok-atomic".to_string());
    s.kit_path_override = Some(r"C:\kits\fairbench".to_string());
    s.save_to(&path).unwrap();
    let (reloaded, warning2) = Settings::load_from_with_warning(&path);
    assert!(warning2.is_none());
    assert_eq!(reloaded.token.as_deref(), Some("tok-atomic"));
    assert_eq!(reloaded.kit_path_override.as_deref(), Some(r"C:\kits\fairbench"));
    let leftovers: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
    assert!(Settings::default().kit_path_override.is_none());
}
