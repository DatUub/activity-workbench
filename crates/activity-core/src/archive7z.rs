// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust solid `.7z` scrubbing and packing.
//!
//! Mirrors the `.zip` policy in `scrub.rs`: same compressed-size, entry
//! count, per-member and total-uncompressed caps, same recursion depth,
//! same strip list, same text/binary member handling, and the same
//! fail-closed nested-archive behavior. Archives are repacked as a single
//! solid LZMA2 block via `sevenz-rust2` (`push_archive_entries`).

use crate::scrub::{
    decode_text_bytes, entries_to_zip_bytes, extension_of, is_stripped_entry, scan_payload_for_pii,
    scan_pii, scrub_pc_info, scrub_payload, scrub_text, Counts, ScrubError, ScrubOptions, ScrubbedEntry,
    BINARY_EXTS, MAX_ZIP_BYTES, MAX_ZIP_DEPTH, MAX_ZIP_ENTRIES, MAX_ZIP_MEMBER_BYTES,
    MAX_ZIP_TOTAL_UNCOMPRESSED, TEXT_EXTS,
};
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use sevenz_rust2::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EncoderMethod, EntryDecision,
    Password, SourceReader,
};

fn sevenz_err(e: sevenz_rust2::Error) -> ScrubError {
    ScrubError::Message(format!("7z error: {e}"))
}

fn add_counts(dst: &mut Counts, src: &Counts) {
    for (k, v) in src {
        *dst.entry(k.clone()).or_insert(0) += *v;
    }
}

/// Reject unsafe archive entry paths and normalize separators to `/`.
///
/// Rejects empty paths, leading or trailing separators, drive prefixes
/// (`C:`), UNC prefixes, `.`/`..` segments (including trailing dot/space
/// variants Windows would collapse), empty segments, colons in any
/// segment, NUL bytes, and other control characters.
pub fn validate_archive_entry_path(name: &str) -> Result<String, ScrubError> {
    let err = |why: &str| ScrubError::Message(format!("Unsafe 7z entry path {name:?}: {why}"));
    if name.is_empty() {
        return Err(err("empty path"));
    }
    if name.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f) {
        return Err(err("control or NUL character"));
    }
    if name.starts_with(['\\', '/']) {
        return Err(err("absolute path"));
    }
    if name.ends_with(['\\', '/']) {
        return Err(err("trailing separator"));
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(err("drive prefix"));
    }
    let normalized = name.replace('\\', "/");
    for part in normalized.split('/') {
        if part.is_empty() {
            return Err(err("empty segment"));
        }
        if part.contains(':') {
            return Err(err("colon in segment"));
        }
        if part == "." || part == ".." {
            return Err(err("dot segment"));
        }
        // Windows strips trailing dots/spaces from segments, so `.. ` or
        // `...` would collapse to a traversal/dot segment on extraction.
        let collapsed = part.trim_end_matches(['.', ' ']);
        if collapsed.is_empty() || collapsed == ".." {
            return Err(err("dot segment"));
        }
    }
    Ok(normalized)
}

/// Pack entries into a single solid LZMA2 `.7z` archive held in memory.
///
/// Every entry path is validated via `validate_archive_entry_path`. An
/// empty entry list yields a valid empty archive (mirroring an empty zip).
pub fn pack_solid_7z_from_entries(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, ScrubError> {
    let mut validated: Vec<(String, &Vec<u8>)> = Vec::with_capacity(entries.len());
    for (name, data) in entries {
        validated.push((validate_archive_entry_path(name)?, data));
    }
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).map_err(sevenz_err)?;
    writer.set_content_methods(vec![EncoderConfiguration::new(EncoderMethod::LZMA2)]);
    if !validated.is_empty() {
        let archive_entries: Vec<ArchiveEntry> = validated
            .iter()
            .map(|(name, _)| ArchiveEntry::new_file(name))
            .collect();
        let readers: Vec<SourceReader<Cursor<&[u8]>>> = validated
            .iter()
            .map(|(_, data)| SourceReader::new(Cursor::new(data.as_slice())))
            .collect();
        writer
            .push_archive_entries(archive_entries, readers)
            .map_err(sevenz_err)?;
    }
    let cursor = writer.finish().map_err(ScrubError::Io)?;
    Ok(cursor.into_inner())
}

fn check_header(raw: &[u8]) -> Result<(), ScrubError> {
    let mut cursor = Cursor::new(raw);
    let archive = sevenz_rust2::Archive::read(&mut cursor, &Password::empty()).map_err(sevenz_err)?;
    if archive.files.len() > MAX_ZIP_ENTRIES {
        return Err(ScrubError::Message(format!(
            "Archive exceeds maximum entry count ({MAX_ZIP_ENTRIES})."
        )));
    }
    for i in 0..archive.files.len() {
        if archive.is_file_encrypted(i) {
            return Err(ScrubError::Message(
                "Encrypted 7z archives are not supported.".to_string(),
            ));
        }
    }
    Ok(())
}

/// Bounded streaming read of one decompressed member: reads at most
/// `MAX_ZIP_MEMBER_BYTES + 1` bytes from the decoder stream itself, so the
/// cap holds even when the header declares a smaller size.
fn read_member_bounded(reader: &mut dyn Read) -> Result<Vec<u8>, ScrubError> {
    let limit = (MAX_ZIP_MEMBER_BYTES as u64).saturating_add(1);
    let mut data = Vec::new();
    reader.take(limit).read_to_end(&mut data)?;
    if data.len() > MAX_ZIP_MEMBER_BYTES {
        return Err(ScrubError::Message(
            "Archive member exceeds size limit.".to_string(),
        ));
    }
    Ok(data)
}

fn is_text_member(ext: &str, data: &[u8]) -> bool {
    TEXT_EXTS.contains(&ext)
        || data.starts_with(b"\xff\xfe")
        || data.starts_with(b"\xfe\xff")
        || (!BINARY_EXTS.contains(&ext) && !data.iter().take(512).any(|&b| b == 0))
}

#[allow(clippy::too_many_arguments)]
fn process_scrub_entry(
    raw_name: &str,
    declared_size: u64,
    reader: &mut dyn Read,
    extra_tokens: &[String],
    opts: &ScrubOptions,
    depth: usize,
    budget: &mut usize,
    out_entries: &mut Vec<(String, Vec<u8>)>,
    counts: &mut Counts,
) -> Result<(), ScrubError> {
    let safe_name = validate_archive_entry_path(raw_name)?;
    if declared_size > MAX_ZIP_MEMBER_BYTES as u64 {
        return Err(ScrubError::Message(format!(
            "Archive member {raw_name:?} exceeds size limit."
        )));
    }
    let data = read_member_bounded(reader)?;
    *budget += data.len();
    if *budget > MAX_ZIP_TOTAL_UNCOMPRESSED {
        return Err(ScrubError::Message(
            "Archive total uncompressed size limit exceeded.".to_string(),
        ));
    }
    if is_stripped_entry(&safe_name, opts) {
        return Ok(());
    }
    let ext = extension_of(&safe_name);
    let base = safe_name.rsplit('/').next().unwrap_or(&safe_name).to_lowercase();

    if ext == ".zip" {
        let nested: Vec<ScrubbedEntry> =
            crate::scrub::scrub_zip_entries_inner(&data, opts, depth + 1, budget, extra_tokens)?;
        let nested_bytes = entries_to_zip_bytes(&nested)?;
        // Merge counts the way scrub_zip_bytes builds its report, then sum
        // leaves only so a parent total never double-counts descendants.
        let mut report: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
        for ne in &nested {
            for (rk, rv) in &ne.report {
                report.insert(format!("{safe_name}/{rk}"), rv.clone());
            }
        }
        for ne in &nested {
            if !ne.counts.is_empty()
                && ne.report.is_empty()
                && !report.contains_key(&format!("{safe_name}/{}", ne.name))
            {
                report.insert(format!("{safe_name}/{}", ne.name), ne.counts.clone());
            }
        }
        let merged = crate::scrub::counts_total(&report);
        add_counts(counts, &merged);
        out_entries.push((safe_name, nested_bytes));
    } else if ext == ".7z" {
        let (nested_entries, nested_counts) = scrub_7z_inner(&data, extra_tokens, opts, depth + 1, budget)?;
        add_counts(counts, &nested_counts);
        let nested_bytes = pack_solid_7z_from_entries(&nested_entries)?;
        out_entries.push((safe_name, nested_bytes));
    } else if base == "pc-info.json" {
        let decoded = decode_text_bytes(&data);
        let (new_data, entry_counts) = match serde_json::from_str::<serde_json::Value>(&decoded) {
            Ok(parsed) if parsed.is_object() => {
                let (cleaned, c) = scrub_pc_info(&parsed, extra_tokens);
                let s = serde_json::to_string_pretty(&cleaned).unwrap_or_default();
                (s.into_bytes(), c)
            }
            Ok(parsed) => {
                let (cleaned, c) = scrub_payload(&parsed, extra_tokens);
                let s = serde_json::to_string_pretty(&cleaned).unwrap_or_default();
                (s.into_bytes(), c)
            }
            Err(_) => {
                let (t, c) = scrub_text(&decoded, extra_tokens);
                (t.into_bytes(), c)
            }
        };
        add_counts(counts, &entry_counts);
        out_entries.push((safe_name, new_data));
    } else if is_text_member(&ext, &data) {
        let (text, entry_counts) = scrub_text(&decode_text_bytes(&data), extra_tokens);
        let new_data = if TEXT_EXTS.contains(&ext.as_str()) || !entry_counts.is_empty() {
            text.into_bytes()
        } else {
            data
        };
        add_counts(counts, &entry_counts);
        out_entries.push((safe_name, new_data));
    } else {
        out_entries.push((safe_name, data));
    }
    Ok(())
}

fn scrub_7z_inner(
    raw: &[u8],
    extra_tokens: &[String],
    opts: &ScrubOptions,
    depth: usize,
    budget: &mut usize,
) -> Result<(Vec<(String, Vec<u8>)>, Counts), ScrubError> {
    if raw.len() > MAX_ZIP_BYTES {
        return Err(ScrubError::Message(format!(
            "Archive exceeds maximum compressed size ({MAX_ZIP_BYTES} bytes)."
        )));
    }
    if depth > MAX_ZIP_DEPTH {
        return Err(ScrubError::Message(
            "Nested archive depth limit exceeded.".to_string(),
        ));
    }
    check_header(raw)?;
    let mut reader = ArchiveReader::new(Cursor::new(raw), Password::empty()).map_err(sevenz_err)?;
    let mut out_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut counts: Counts = BTreeMap::new();
    let mut stored: Option<ScrubError> = None;
    let result = reader.for_each_entries_with_decision(|entry, r| {
        if stored.is_some() {
            return Ok(EntryDecision::Stop);
        }
        if entry.is_directory || entry.is_anti_item {
            return Ok(EntryDecision::Continue);
        }
        let name = entry.name.clone();
        let size = entry.size;
        match process_scrub_entry(
            &name,
            size,
            r,
            extra_tokens,
            opts,
            depth,
            budget,
            &mut out_entries,
            &mut counts,
        ) {
            Ok(()) => Ok(EntryDecision::Continue),
            Err(e) => {
                stored = Some(e);
                Ok(EntryDecision::Stop)
            }
        }
    });
    if let Some(e) = stored {
        return Err(e);
    }
    result.map_err(sevenz_err)?;
    Ok((out_entries, counts))
}

/// Scrub a `.7z` archive's bytes (solid LZMA2 in, solid LZMA2 out).
///
/// Enforces the same caps as `scrub_zip_bytes` (32 MiB compressed,
/// 512 entries, 32 MiB per member decompressed via a bounded streaming
/// read, 64 MiB total uncompressed, depth 2 for nested `.zip`/`.7z`),
/// rejects encrypted archives, strips dumps and (unless opted in)
/// screenshots, scrubs text members, and fails closed if the repacked
/// output still scans dirty under `scan_7z_bytes`.
pub fn scrub_7z_bytes(
    raw: &[u8],
    extra_tokens: &[String],
    opts: &ScrubOptions,
) -> Result<(Vec<u8>, Counts), ScrubError> {
    let mut budget = 0usize;
    let (entries, counts) = scrub_7z_inner(raw, extra_tokens, opts, 0, &mut budget)?;
    let packed = pack_solid_7z_from_entries(&entries)?;
    let findings = scan_7z_bytes(&packed, extra_tokens)?;
    if !findings.is_empty() {
        return Err(ScrubError::Message(format!(
            "Scrubbed 7z archive still contains PII: {}",
            findings.join(", ")
        )));
    }
    Ok((packed, counts))
}

#[allow(clippy::too_many_arguments)]
fn process_scan_entry(
    raw_name: &str,
    declared_size: u64,
    reader: &mut dyn Read,
    extra_tokens: &[String],
    depth: usize,
    budget: &mut usize,
    prefix: &str,
    findings: &mut Vec<String>,
) -> Result<(), ScrubError> {
    let safe_name = validate_archive_entry_path(raw_name)?;
    if declared_size > MAX_ZIP_MEMBER_BYTES as u64 {
        return Err(ScrubError::Message(format!(
            "Archive member {raw_name:?} exceeds size limit."
        )));
    }
    let data = read_member_bounded(reader)?;
    *budget += data.len();
    if *budget > MAX_ZIP_TOTAL_UNCOMPRESSED {
        return Err(ScrubError::Message(
            "Archive total uncompressed size limit exceeded.".to_string(),
        ));
    }
    if is_stripped_entry(&safe_name, &ScrubOptions::default()) {
        return Ok(());
    }
    let full_name = format!("{prefix}{safe_name}");
    let ext = extension_of(&safe_name);
    if ext == ".zip" {
        if depth + 1 > MAX_ZIP_DEPTH {
            return Err(ScrubError::Message(
                "Nested archive depth limit exceeded.".to_string(),
            ));
        }
        let report = crate::scrub::scan_zip_bytes(&data, &ScrubOptions::default())?;
        for (key, entry_counts) in &report {
            for (cat, n) in entry_counts {
                findings.push(format!("{full_name}/{key}:{cat}:{n}"));
            }
        }
        return Ok(());
    }
    if ext == ".7z" {
        scan_7z_inner(&data, extra_tokens, depth + 1, budget, &format!("{full_name}/"), findings)?;
        return Ok(());
    }
    if !is_text_member(&ext, &data) {
        return Ok(());
    }
    let decoded = decode_text_bytes(&data);
    let base = safe_name.rsplit('/').next().unwrap_or(&safe_name).to_lowercase();
    let entry_counts = if base == "pc-info.json" {
        match serde_json::from_str::<serde_json::Value>(&decoded) {
            Ok(parsed) => scan_payload_for_pii(&parsed, extra_tokens),
            Err(_) => scan_pii(&decoded, extra_tokens),
        }
    } else {
        scan_pii(&decoded, extra_tokens)
    };
    for (cat, n) in entry_counts {
        findings.push(format!("{full_name}:{cat}:{n}"));
    }
    Ok(())
}

fn scan_7z_inner(
    raw: &[u8],
    extra_tokens: &[String],
    depth: usize,
    budget: &mut usize,
    prefix: &str,
    findings: &mut Vec<String>,
) -> Result<(), ScrubError> {
    if raw.len() > MAX_ZIP_BYTES {
        return Err(ScrubError::Message(format!(
            "Archive exceeds maximum compressed size ({MAX_ZIP_BYTES} bytes)."
        )));
    }
    if depth > MAX_ZIP_DEPTH {
        return Err(ScrubError::Message(
            "Nested archive depth limit exceeded.".to_string(),
        ));
    }
    check_header(raw)?;
    let mut reader = ArchiveReader::new(Cursor::new(raw), Password::empty()).map_err(sevenz_err)?;
    let mut stored: Option<ScrubError> = None;
    let result = reader.for_each_entries_with_decision(|entry, r| {
        if stored.is_some() {
            return Ok(EntryDecision::Stop);
        }
        if entry.is_directory || entry.is_anti_item {
            return Ok(EntryDecision::Continue);
        }
        let name = entry.name.clone();
        let size = entry.size;
        match process_scan_entry(&name, size, r, extra_tokens, depth, budget, prefix, findings) {
            Ok(()) => Ok(EntryDecision::Continue),
            Err(e) => {
                stored = Some(e);
                Ok(EntryDecision::Stop)
            }
        }
    });
    if let Some(e) = stored {
        return Err(e);
    }
    result.map_err(sevenz_err)?;
    Ok(())
}

/// Scan a `.7z` archive for PII with the same caps, path validation,
/// bounded streaming reads, and recursive nested `.zip`/`.7z` handling as
/// `scrub_7z_bytes`. Returns one finding string per
/// entry/category hit (`name:category:count`); empty means clean.
pub fn scan_7z_bytes(raw: &[u8], extra_tokens: &[String]) -> Result<Vec<String>, ScrubError> {
    let mut budget = 0usize;
    let mut findings: Vec<String> = Vec::new();
    scan_7z_inner(raw, extra_tokens, 0, &mut budget, "", &mut findings)?;
    Ok(findings)
}
