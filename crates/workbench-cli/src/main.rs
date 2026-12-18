//! activity-workbench-cli
//!
//! Subcommands:
//!   scrub <input> [-o <output>] [--include-screenshots]
//!   scan <input>
//!   draft build --input <path> --code <AV-...> --console <S|X> [--crashed] [--include-screenshots] [--out <dir>] [--expires-at <unix>]
//!   draft list [--out <dir>]
//!   draft send <draft-id> [--out <dir>]
//!   draft batch-send [--out <dir>]
//!   status

use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use workbench_core::client::ActivityClient;
use workbench_core::drafts::{batch_send_pending, build_draft, send_draft, BuildOptions, DraftQueue};
use serde_json::Value;
use workbench_core::scrub::{
    decode_text_bytes, extension_of, is_binary_ext, is_text_ext, scan_pii, scan_zip_bytes, scrub_text,
    scrub_zip_bytes, ScrubOptions, MAX_FILE_BYTES,
};
use workbench_core::settings::Settings;

#[derive(Parser)]
#[command(name = "activity-workbench-cli", version, about = "actiVIty Workbench CLI: PII scrubber, draft builder and opt-in client")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Scrub a ZIP archive, text file, or directory.
    Scrub {
        input: PathBuf,
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
        #[arg(long = "include-screenshots")]
        include_screenshots: bool,
    },
    /// Scan only: print PII hit counts as JSON.
    Scan {
        input: PathBuf,
    },
    /// Local draft queue operations.
    Draft {
        #[command(subcommand)]
        action: DraftAction,
    },
    /// Settings + connection status (no socket when connect_activity is off).
    Status,
}

#[derive(Subcommand)]
enum DraftAction {
    Build {
        #[arg(long = "input")]
        input: PathBuf,
        #[arg(long = "code")]
        code: String,
        #[arg(long = "console")]
        console: String,
        #[arg(long = "crashed")]
        crashed: bool,
        #[arg(long = "include-screenshots")]
        include_screenshots: bool,
        #[arg(long = "out")]
        out: Option<PathBuf>,
        #[arg(long = "expires-at")]
        expires_at: Option<i64>,
    },
    List {
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
    Send {
        draft_id: String,
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
    BatchSend {
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
}

fn queue_dir(out: Option<PathBuf>) -> PathBuf {
    out.unwrap_or_else(DraftQueue::default_dir)
}

fn default_scrub_output(input: &Path) -> PathBuf {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".to_string());
    let ext = extension_of(&input.to_string_lossy());
    let parent = input.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    if input.is_dir() {
        parent.join(format!("{stem}-scrubbed.zip"))
    } else if ext.is_empty() {
        parent.join(format!("{stem}-scrubbed"))
    } else {
        parent.join(format!("{stem}-scrubbed{ext}"))
    }
}

fn read_limited(path: &Path) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let meta = std::fs::metadata(path)?;
    if meta.len() as usize > MAX_FILE_BYTES {
        return Err(format!("Input file exceeds limit ({MAX_FILE_BYTES} bytes).").into());
    }
    Ok(std::fs::read(path)?)
}

/// Binary detection for single-file scrub: known text extensions and UTF-16
/// BOMs are text; binary extensions are binary; otherwise a NUL byte in the
/// first 512 bytes marks the file as binary instead of lossy-decoding it.
fn is_binary_file(path: &Path, raw: &[u8]) -> bool {
    let ext = extension_of(&path.to_string_lossy());
    if is_text_ext(&ext) || raw.starts_with(b"\xff\xfe") || raw.starts_with(b"\xfe\xff") {
        return false;
    }
    if is_binary_ext(&ext) {
        return true;
    }
    raw.iter().take(512).any(|&b| b == 0)
}

/// Walk a directory collecting files, guarding symlink cycles via the set
/// of canonical directory paths already visited.
fn walk_files(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    use std::collections::BTreeSet;
    fn walk(p: &Path, acc: &mut Vec<PathBuf>, visited: &mut BTreeSet<PathBuf>) -> std::io::Result<()> {
        if !visited.insert(std::fs::canonicalize(p)?) {
            return Ok(());
        }
        for e in std::fs::read_dir(p)? {
            let e = e?;
            let path = e.path();
            let is_dir = match e.file_type() {
                Ok(ft) if ft.is_dir() => true,
                Ok(ft) if ft.is_symlink() => path.is_dir(),
                _ => false,
            };
            if is_dir {
                walk(&path, acc, visited)?;
            } else {
                acc.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    let mut visited = BTreeSet::new();
    walk(root, &mut files, &mut visited)?;
    files.sort();
    Ok(files)
}


fn run() -> Result<i32, Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Scrub { input, output, include_screenshots } => {
            let opts = ScrubOptions { include_screenshots };
            let out_path = output.clone().unwrap_or_else(|| default_scrub_output(&input));
            if !input.exists() {
                return Err(format!("input not found: {}", input.display()).into());
            }
            if input.is_dir() {
                // Scrub a directory by packing it through the draft queue
                // collector is lossy; instead pack with the core scrubber:
                // create a staging archive in memory via per-file scrubbing.
                let (bytes, report) = scrub_directory(&input, &opts)?;
                std::fs::write(&out_path, bytes)?;
                println!("{}", serde_json::json!({"output": out_path.display().to_string(), "replacements": report}));
                return Ok(0);
            }
            let raw = read_limited(&input)?;
            if extension_of(&input.to_string_lossy()) == ".zip" {
                let (bytes, report) = scrub_zip_bytes(&raw, &opts, &[])?;
                std::fs::write(&out_path, bytes)?;
                println!("{}", serde_json::json!({"output": out_path.display().to_string(), "replacements": report}));
            } else if is_binary_file(&input, &raw) {
                // Never lossy-decode binary files: copy bytes verbatim so
                // the output is not corrupted.
                std::fs::write(&out_path, &raw)?;
                println!(
                    "{}",
                    serde_json::json!({"output": out_path.display().to_string(), "replacements": BTreeMap::<String, BTreeMap<String, u64>>::new(), "binary": true})
                );
            } else {
                let text = decode_text_bytes(&raw);
                let (scrubbed, counts) = scrub_text(&text, &[]);
                std::fs::write(&out_path, scrubbed.as_bytes())?;
                let mut report: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
                if !counts.is_empty() {
                    let name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".to_string());
                    report.insert(name, counts);
                }
                println!("{}", serde_json::json!({"output": out_path.display().to_string(), "replacements": report}));
            }
            Ok(0)
        }
        Commands::Scan { input } => {
            if !input.exists() {
                return Err(format!("input not found: {}", input.display()).into());
            }
            let opts = ScrubOptions::default();
            if input.is_dir() {
                // Scan every text file under the directory with true
                // scan_pii findings (percent-decoding included).
                let mut totals: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
                for f in walk_files(&input)? {
                    let rel = f.strip_prefix(&input).unwrap_or(&f).to_string_lossy().replace('\\', "/");
                    let raw = read_limited(&f)?;
                    if extension_of(&rel) == ".zip" {
                        let report = scan_zip_bytes(&raw, &opts)?;
                        for (k, v) in report {
                            totals.insert(format!("{rel}/{k}"), v);
                        }
                    } else if !is_binary_file(&f, &raw) {
                        let counts = scan_pii(&decode_text_bytes(&raw), &[]);
                        if !counts.is_empty() {
                            totals.insert(rel, counts);
                        }
                    }
                }
                println!("{}", serde_json::to_string_pretty(&totals)?);
                return Ok(0);
            }
            let raw = read_limited(&input)?;
            if extension_of(&input.to_string_lossy()) == ".zip" {
                // True scan findings, not the scrub replacement report.
                let report = scan_zip_bytes(&raw, &opts)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if is_binary_file(&input, &raw) {
                println!("{{}}");
            } else {
                let counts = scan_pii(&decode_text_bytes(&raw), &[]);
                println!("{}", serde_json::to_string_pretty(&counts)?);
            }
            Ok(0)
        }
        Commands::Draft { action } => match action {
            DraftAction::Build { input, code, console, crashed, include_screenshots, out, expires_at } => {
                let queue = DraftQueue::new(queue_dir(out));
                let draft = build_draft(
                    &queue,
                    &input,
                    &code,
                    &console,
                    &BuildOptions { include_screenshots, crashed, expires_at },
                )?;
                println!(
                    "{}",
                    serde_json::json!({
                        "id": draft.id,
                        "status": draft.status.as_str(),
                        "run_code": draft.run_code,
                        "console": draft.console,
                        "crashed": draft.crashed,
                        "replacement_counts": draft.replacement_counts,
                        "total_replacements": draft.total_replacements(),
                        "files": draft.files.iter().map(|f| serde_json::json!({"name": f.name, "counts": f.counts, "preview": f.preview})).collect::<Vec<_>>(),
                    })
                );
                Ok(0)
            }
            DraftAction::List { out } => {
                let queue = DraftQueue::new(queue_dir(out));
                let drafts = queue.list();
                let rows: Vec<_> = drafts
                    .iter()
                    .map(|d| {
                        serde_json::json!({
                            "id": d.id,
                            "status": d.status.as_str(),
                            "run_code": d.run_code,
                            "console": d.console,
                            "crashed": d.crashed,
                            "expires_at": d.expires_at,
                            "replacement_counts": d.replacement_counts,
                            "pii_counts": d.pii_counts,
                            "mismatch_field": d.mismatch_field,
                            "files": d.files.len(),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
                Ok(0)
            }
            DraftAction::Send { draft_id, out } => {
                let queue = DraftQueue::new(queue_dir(out));
                let mut draft = match queue.load(&draft_id) {
                    Ok(d) => d,
                    Err(e) => {
                        println!(
                            "{}",
                            serde_json::json!({"id": draft_id, "status": Value::Null, "error": e.to_string()})
                        );
                        return Ok(1);
                    }
                };
                let client = ActivityClient::new(Settings::load());
                match send_draft(&queue, &client, &mut draft) {
                    Ok(status) => {
                        println!("{}", serde_json::json!({"id": draft.id, "status": status.as_str()}));
                        Ok(0)
                    }
                    Err(e) => {
                        println!("{}", serde_json::json!({"id": draft.id, "status": draft.status.as_str(), "error": e.to_string()}));
                        Ok(1)
                    }
                }
            }
            DraftAction::BatchSend { out } => {
                let queue = DraftQueue::new(queue_dir(out));
                let client = ActivityClient::new(Settings::load());
                let results = batch_send_pending(&queue, &client);
                let rows: Vec<_> = results
                    .iter()
                    .map(|r| serde_json::json!({"id": r.draft_id, "status": r.status.as_ref().map(|s| s.as_str()), "error": r.error}))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
                if results.iter().any(|r| r.error.is_some()) {
                    Ok(1)
                } else {
                    Ok(0)
                }
            }
        },
        Commands::Status => {
            let (settings, settings_warning) = Settings::load_with_warning();
            let mut out = serde_json::json!({
                "connect_activity": settings.connect_activity,
                "send_screenshots": settings.send_screenshots,
                "auto_send_runs": settings.auto_send_runs,
                "check_github_updates": settings.check_github_updates,
                "api_base_url": settings.api_base_url,
                "device_label": settings.device_label,
                "paired": settings.token.is_some(),
                "discord_id": settings.discord_id,
                "transparency_accepted": settings.transparency_accepted,
                "kit_path_override": settings.kit_path_override,
                "settings_warning": settings_warning,
                "health": Value::Null,
            });
            if settings.connect_activity {
                let client = ActivityClient::new(settings);
                match client.health() {
                    Ok(h) => out["health"] = serde_json::json!({"ok": h.ok, "athena_configured": h.athena_configured}),
                    Err(e) => out["health_error"] = serde_json::json!(e.to_string()),
                }
            }
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(0)
        }
    }
}

fn scrub_directory(
    input: &Path,
    opts: &ScrubOptions,
) -> Result<(Vec<u8>, BTreeMap<String, BTreeMap<String, u64>>), Box<dyn std::error::Error>> {
    // Serialize per-file scrubbing into a ZIP using the draft collector on a
    // staging representation: reuse core zip scrubbing by first packing the
    // raw files with a minimal stored-method writer implemented here.
    let files = walk_files(input)?;

    // Build a stored (uncompressed) ZIP in memory, then let the core
    // scrubber rewrite it (handles nesting, pc-info, stripping, deflate).
    // File sizes are bounded before anything is read into RAM.
    let mut staging: Vec<u8> = Vec::new();
    {
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        for f in &files {
            let rel = f.strip_prefix(input).unwrap_or(f).to_string_lossy().replace('\\', "/");
            if workbench_core::scrub::is_stripped_entry(&rel, opts) {
                continue;
            }
            entries.push((rel, read_limited(f)?));
        }
        write_stored_zip(&mut staging, &entries);
    }
    let (bytes, report) = scrub_zip_bytes(&staging, opts, &[])?;
    Ok((bytes, report))
}

/// Minimal ZIP writer (stored method) sufficient for staging directory input
/// before core scrubbing. Avoids a direct `zip` dependency in the CLI crate.
fn write_stored_zip(out: &mut Vec<u8>, entries: &[(String, Vec<u8>)]) {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    let mut central: Vec<Vec<u8>> = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_bytes = name.as_bytes();
        // Local file header
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        // Central directory entry
        let mut c: Vec<u8> = Vec::new();
        c.extend_from_slice(&0x02014b50u32.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // extra
        c.extend_from_slice(&0u16.to_le_bytes()); // comment
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        c.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name_bytes);
        central.push(c);
    }
    let cd_start = out.len() as u32;
    for c in &central {
        out.extend_from_slice(c);
    }
    let cd_size = out.len() as u32 - cd_start;
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
