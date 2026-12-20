// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure parsers shared by the Linux sysfs and macOS probes.
//!
//! Everything in this module is platform independent std only code so it can
//! be unit tested on Windows with fixture trees and fixture text. No function
//! here shells out, reads host identifying data, or panics on malformed
//! input. Malformed lines and fields are skipped or reported as zero.

use activity_core::telemetry::GpuAdapterInfo;
use std::path::Path;

/// A GPU adapter plus the driver version discovered for that adapter.
/// `GpuAdapterInfo` has no per adapter driver field, so probes carry the
/// driver version alongside until the snapshot primary is chosen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdapterWithDriver {
    pub adapter: GpuAdapterInfo,
    pub driver_version: Option<String>,
}

/// One row of `nvidia-smi --query-gpu=name,memory.total,driver_version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvidiaGpu {
    pub name: String,
    pub vram_mb: u64,
    pub driver_version: Option<String>,
}

fn read_trimmed(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Parse a PCI id token such as `0x10de`, `10DE`, or a plain decimal number.
pub fn parse_hex_u32(text: &str) -> u32 {
    let t = text.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    u32::from_str_radix(t, 16).unwrap_or(0)
}

fn parse_u64_file(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn parse_hex_file(path: &Path) -> u32 {
    std::fs::read_to_string(path)
        .map(|s| parse_hex_u32(&s))
        .unwrap_or(0)
}

/// Parse a VRAM string such as `8 GB`, `8192 MB`, or `1.5 GB` into MiB.
/// A bare number with no unit is treated as MiB. Empty or unparsable input
/// yields zero.
pub fn parse_vram_mb(text: &str) -> u64 {
    let t = text.trim();
    if t.is_empty() {
        return 0;
    }
    let mut num_end = 0usize;
    for (i, ch) in t.char_indices() {
        if ch.is_ascii_digit() || ch == '.' || ch == ',' {
            num_end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if num_end == 0 {
        return 0;
    }
    let number: f64 = t[..num_end].replace(',', "").parse().unwrap_or(0.0);
    let unit = t[num_end..].trim().to_ascii_uppercase();
    let factor: f64 = if unit.starts_with("TB") || unit.starts_with("TIB") {
        1024.0 * 1024.0
    } else if unit.starts_with("GB") || unit.starts_with("GIB") || unit == "G" {
        1024.0
    } else if unit.starts_with("KB") || unit.starts_with("KIB") {
        1.0 / 1024.0
    } else {
        // MB, MiB, M, and bare numbers are already MiB.
        1.0
    };
    (number * factor).round() as u64
}

/// Extract the `DRIVER=` value from a DRM `uevent` file body.
pub fn parse_uevent_driver(text: &str) -> Option<String> {
    for line in text.lines() {
        if let Some(value) = line.trim().strip_prefix("DRIVER=") {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Resolve the kernel driver name for one DRM card directory.
/// Order is `device/uevent` DRIVER line, then a plain `device/driver_name`
/// file, then the basename of the `device/driver` symlink. The plain file
/// exists so tests can build fixture trees without creating symlinks. On a
/// real sysfs tree only the uevent and symlink sources are present.
pub fn resolve_driver_name(device_dir: &Path) -> Option<String> {
    if let Ok(uevent) = std::fs::read_to_string(device_dir.join("uevent")) {
        if let Some(driver) = parse_uevent_driver(&uevent) {
            return Some(driver);
        }
    }
    if let Some(driver) = read_trimmed(&device_dir.join("driver_name")) {
        return Some(driver);
    }
    if let Ok(target) = std::fs::read_link(device_dir.join("driver")) {
        if let Some(name) = target.file_name() {
            let name = name.to_string_lossy().trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn drm_label(vendor_id: u32, device_id: u32) -> String {
    match vendor_id {
        0x1002 => format!("AMD Radeon GPU 0x{device_id:04x}"),
        0x10DE => format!("NVIDIA GeForce GPU 0x{device_id:04x}"),
        0x8086 => format!("Intel Arc or Graphics GPU 0x{device_id:04x}"),
        _ => format!("GPU 0x{vendor_id:04x}:0x{device_id:04x}"),
    }
}

/// Parse one `/sys/class/drm/cardN` directory. `sys_root` is the sysfs root
/// that holds `module/<driver>/version`, so tests can point both arguments
/// at a fixture tree. Returns `None` for software or virtual cards such as
/// the Microsoft vendor id `0x1414` and for cards with a zero device id.
pub fn parse_drm_card(card_dir: &Path, sys_root: &Path) -> Option<AdapterWithDriver> {
    let device_dir = card_dir.join("device");
    let vendor_id = parse_hex_file(&device_dir.join("vendor"));
    let device_id = parse_hex_file(&device_dir.join("device"));
    if vendor_id == 0x1414 || device_id == 0 {
        return None;
    }
    let vram_bytes = parse_u64_file(&device_dir.join("mem_info_vram_total"));
    let driver_name = resolve_driver_name(&device_dir);
    let driver_version = driver_name
        .as_ref()
        .and_then(|driver| read_trimmed(&sys_root.join("module").join(driver).join("version")));
    Some(AdapterWithDriver {
        adapter: GpuAdapterInfo {
            name: drm_label(vendor_id, device_id),
            vendor_id,
            device_id,
            dedicated_vram_mb: vram_bytes / (1024 * 1024),
            shared_system_mb: 0,
            is_software: false,
        },
        driver_version,
    })
}

/// Enumerate every `cardN` directory under a DRM root in card order.
/// Names containing `-` are connector entries such as `card0-HDMI-A-1` and
/// are excluded. A missing root yields an empty list.
pub fn parse_drm_root(drm_root: &Path, sys_root: &Path) -> Vec<AdapterWithDriver> {
    let mut cards: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(drm_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            cards.push(entry.path());
        }
    }
    cards.sort_by_key(|path| {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        name.strip_prefix("card")
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(u64::MAX)
    });
    cards
        .iter()
        .filter_map(|card| parse_drm_card(card, sys_root))
        .collect()
}

/// Parse `nvidia-smi --format=csv,noheader,nounits` output with one
/// `name, memory.total MiB, driver_version` row per GPU. Blank lines, a
/// header line, and malformed rows are ignored.
pub fn parse_nvidia_smi_csv(text: &str) -> Vec<NvidiaGpu> {
    let mut gpus = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(',').map(|p| p.trim()).collect();
        if parts.len() < 2 {
            continue;
        }
        if parts[0].eq_ignore_ascii_case("name") {
            continue;
        }
        let name = parts[0].to_string();
        if name.is_empty() {
            continue;
        }
        let Ok(vram_mb) = parts[1].parse::<u64>() else {
            continue;
        };
        let driver_version = parts
            .get(2)
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("N/A"))
            .map(|v| v.to_string());
        gpus.push(NvidiaGpu {
            name,
            vram_mb,
            driver_version,
        });
    }
    gpus
}

/// Parse the driver version from `/proc/driver/nvidia/version` by finding
/// the `Kernel Module  <version>` token.
pub fn parse_nvidia_proc_version(text: &str) -> Option<String> {
    for line in text.lines() {
        if let Some(pos) = line.find("Kernel Module") {
            let rest = &line[pos + "Kernel Module".len()..];
            if let Some(token) = rest.split_whitespace().next() {
                let token = token.trim();
                if !token.is_empty() && token.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

/// Apply nvidia-smi rows to NVIDIA adapters in enumeration order. Each
/// NVIDIA adapter consumes the next row, replacing the generic sysfs label
/// with the real model name, VRAM, and driver version when present.
pub fn apply_nvidia_smi(adapters: &mut [AdapterWithDriver], gpus: &[NvidiaGpu]) {
    let mut next = gpus.iter();
    for entry in adapters.iter_mut() {
        if entry.adapter.vendor_id != 0x10DE {
            continue;
        }
        let Some(gpu) = next.next() else {
            break;
        };
        if !gpu.name.is_empty() {
            entry.adapter.name = gpu.name.clone();
        }
        entry.adapter.dedicated_vram_mb = gpu.vram_mb;
        if gpu.driver_version.is_some() {
            entry.driver_version = gpu.driver_version.clone();
        }
    }
}

/// Fill in a missing driver version for every adapter with the given vendor.
pub fn set_driver_version_if_missing(
    adapters: &mut [AdapterWithDriver],
    vendor_id: u32,
    version: &str,
) {
    if version.trim().is_empty() {
        return;
    }
    for entry in adapters.iter_mut() {
        if entry.adapter.vendor_id == vendor_id && entry.driver_version.is_none() {
            entry.driver_version = Some(version.trim().to_string());
        }
    }
}

// ---------------------------------------------------------------------------
// macOS system_profiler JSON. hw-probe intentionally has no serde_json
// dependency, so this is a small tolerant extractor. It only reads top level
// fields of each object in the SPDisplaysDataType array, which keeps nested
// display entries under spdisplays_ndrvs from leaking into GPU fields.
// Malformed input yields whatever objects could be read.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum JsonField {
    Str(String),
    Raw(String),
}

fn parse_json_string_at(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                i += 1;
                let esc = *bytes.get(i)?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'u' => {
                        let hex = s.get(i + 1..i + 5)?;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        i += 4;
                        if (0xD800..0xDC00).contains(&code) {
                            // High surrogate. Try to combine with a following
                            // low surrogate escape, otherwise emit replacement.
                            let combined = s
                                .get(i + 2..i + 4)
                                .filter(|p| *p == "\\u")
                                .and_then(|_| s.get(i + 4..i + 8))
                                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                                .filter(|low| (0xDC00..0xE000).contains(low))
                                .map(|low| 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00));
                            if let Some(cp) = combined {
                                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                i += 6;
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else {
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            _ => {
                let ch = s[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn top_level_field(obj: &str, key: &str) -> Option<JsonField> {
    let bytes = obj.as_bytes();
    let mut depth: i32 = 0;
    let mut bracket: i32 = 0;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let (text, end) = parse_json_string_at(obj, i)?;
                let colon = skip_ws(bytes, end);
                if depth == 1 && bracket == 0 && text == key && bytes.get(colon) == Some(&b':') {
                    let vstart = skip_ws(bytes, colon + 1);
                    if bytes.get(vstart) == Some(&b'"') {
                        let (value, _) = parse_json_string_at(obj, vstart)?;
                        return Some(JsonField::Str(value));
                    }
                    let mut vend = vstart;
                    while vend < bytes.len() && bytes[vend] != b',' && bytes[vend] != b'}' {
                        vend += 1;
                    }
                    return Some(JsonField::Raw(obj[vstart..vend].trim().to_string()));
                }
                i = end;
            }
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                i += 1;
            }
            b'[' => {
                bracket += 1;
                i += 1;
            }
            b']' => {
                bracket -= 1;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

fn extract_array_objects(text: &str) -> Vec<String> {
    let Some(key_pos) = text.find("\"SPDisplaysDataType\"") else {
        return Vec::new();
    };
    let Some(arr_rel) = text[key_pos..].find('[') else {
        return Vec::new();
    };
    let bytes = text.as_bytes();
    let mut i = key_pos + arr_rel + 1;
    let mut depth: i32 = 0;
    let mut start: Option<usize> = None;
    let mut objects = Vec::new();
    while i < bytes.len() {
        match bytes[i] {
            b'"' => match parse_json_string_at(text, i) {
                Some((_, end)) => i = end,
                None => break,
            },
            b'{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start.take() {
                        objects.push(text[s..=i].to_string());
                    }
                }
                i += 1;
            }
            b']' if depth == 0 => break,
            _ => {
                i += 1;
            }
        }
    }
    objects
}

fn field_string(obj: &str, key: &str) -> Option<String> {
    match top_level_field(obj, key) {
        Some(JsonField::Str(s)) => Some(s),
        Some(JsonField::Raw(s)) => Some(s),
        None => None,
    }
}

fn parse_id_field(field: &JsonField) -> u32 {
    match field {
        JsonField::Str(s) => {
            let t = s.trim();
            let t = t
                .strip_prefix("0x")
                .or_else(|| t.strip_prefix("0X"))
                .unwrap_or(t);
            u32::from_str_radix(t, 16)
                .or_else(|_| t.parse::<u32>())
                .unwrap_or(0)
        }
        JsonField::Raw(s) => s
            .trim()
            .parse::<u32>()
            .or_else(|_| Ok::<u32, std::num::ParseIntError>(parse_hex_u32(s)))
            .unwrap_or(0),
    }
}

fn vendor_id_from_name(name: &str) -> u32 {
    let lower = name.to_ascii_lowercase();
    let t = lower.trim();
    let t = t.strip_prefix("0x").unwrap_or(t);
    if lower.trim_start().starts_with("0x") {
        return parse_hex_u32(lower.trim());
    }
    if lower.contains("nvidia") || lower.contains("geforce") {
        0x10DE
    } else if lower.contains("amd") || lower.contains("radeon") || t == "ati" {
        0x1002
    } else if lower.contains("intel") {
        0x8086
    } else if lower.contains("apple") {
        0x106B
    } else {
        0
    }
}

fn looks_like_gpu(name: &str, obj: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.trim().starts_with("apple m") {
        return true;
    }
    const MARKERS: &[&str] = &[
        "gpu",
        "radeon",
        "geforce",
        "nvidia",
        "amd",
        "intel",
        "arc ",
        "iris",
        "uhd",
        "graphics",
        "quadro",
        "rtx",
        "gtx",
        "apple silicon",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        return true;
    }
    [
        "sppci_model",
        "sppci_device_id",
        "sppci_vendor_id",
        "spdisplays_vram",
        "spdisplays_vram_shared",
    ]
    .iter()
    .any(|k| top_level_field(obj, k).is_some())
}

/// Parse `system_profiler SPDisplaysDataType -json` output into GPU adapters.
///
/// Name comes from `sppci_model` when present, else `_name`. Vendor and
/// device ids come from `sppci_vendor_id`, `sppci_vendor`, and
/// `sppci_device_id` when present, accepting hex strings and numbers.
/// `spdisplays_vram` becomes dedicated VRAM. `spdisplays_vram_shared`
/// becomes shared system memory and is never reported as dedicated VRAM, so
/// Apple silicon unified memory parts keep zero dedicated VRAM. Apple M
/// series parts get vendor id `0x106B` so callers can recognise Apple even
/// though system_profiler reports no PCI ids for them. Display only entries
/// such as built in panels are skipped.
pub fn parse_system_profiler_json(text: &str) -> Vec<GpuAdapterInfo> {
    let mut adapters = Vec::new();
    for obj in extract_array_objects(text) {
        let name = field_string(&obj, "sppci_model")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| field_string(&obj, "_name"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if name.is_empty() || !looks_like_gpu(&name, &obj) {
            continue;
        }
        let mut vendor_id = top_level_field(&obj, "sppci_vendor_id")
            .map(|f| parse_id_field(&f))
            .unwrap_or(0);
        if vendor_id == 0 {
            if let Some(v) = field_string(&obj, "sppci_vendor") {
                vendor_id = vendor_id_from_name(&v);
            }
        }
        if vendor_id == 0 {
            vendor_id = vendor_id_from_name(&name);
        }
        let is_apple_silicon = name.trim().to_ascii_lowercase().starts_with("apple m");
        if is_apple_silicon && vendor_id == 0 {
            vendor_id = 0x106B;
        }
        let device_id = top_level_field(&obj, "sppci_device_id")
            .map(|f| parse_id_field(&f))
            .unwrap_or(0);
        let dedicated_vram_mb = match top_level_field(&obj, "spdisplays_vram") {
            Some(JsonField::Str(s)) => parse_vram_mb(&s),
            Some(JsonField::Raw(s)) => s.trim().parse::<u64>().unwrap_or(0),
            None => 0,
        };
        let shared_system_mb = match top_level_field(&obj, "spdisplays_vram_shared") {
            Some(JsonField::Str(s)) => parse_vram_mb(&s),
            Some(JsonField::Raw(s)) => s.trim().parse::<u64>().unwrap_or(0),
            None => 0,
        };
        adapters.push(GpuAdapterInfo {
            name,
            vendor_id,
            device_id,
            dedicated_vram_mb,
            shared_system_mb,
            is_software: false,
        });
    }
    adapters
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "hw-probe-parsers-{}-{}-{tag}",
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("temp dir");
        p
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent dir");
        }
        std::fs::write(path, content).expect("write fixture file");
    }

    #[test]
    fn parse_vram_mb_units() {
        assert_eq!(parse_vram_mb("8 GB"), 8192);
        assert_eq!(parse_vram_mb("8192 MB"), 8192);
        assert_eq!(parse_vram_mb("16 GB"), 16384);
        assert_eq!(parse_vram_mb("1536 MB"), 1536);
        assert_eq!(parse_vram_mb("1.5 GB"), 1536);
        assert_eq!(parse_vram_mb("512MB"), 512);
        assert_eq!(parse_vram_mb("2048"), 2048);
        assert_eq!(parse_vram_mb(""), 0);
        assert_eq!(parse_vram_mb("nonsense"), 0);
    }

    #[test]
    fn parse_nvidia_smi_csv_rows_and_malformed() {
        let text = "\
NVIDIA GeForce RTX 4070, 12288, 535.86.05\n  NVIDIA GeForce GTX 1660 SUPER , 6144 , 545.23.06  \n\ngarbage line without commas\n, ,\nNVIDIA RTX A4000, N/A, N/A\n";
        let gpus = parse_nvidia_smi_csv(text);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 4070");
        assert_eq!(gpus[0].vram_mb, 12288);
        assert_eq!(gpus[0].driver_version.as_deref(), Some("535.86.05"));
        assert_eq!(gpus[1].name, "NVIDIA GeForce GTX 1660 SUPER");
        assert_eq!(gpus[1].vram_mb, 6144);
        assert_eq!(gpus[1].driver_version.as_deref(), Some("545.23.06"));
        assert!(parse_nvidia_smi_csv("name, memory.total [MiB], driver_version\n").is_empty());
        assert!(parse_nvidia_smi_csv("").is_empty());
    }

    #[test]
    fn parse_nvidia_proc_version_line() {
        let text = "NVRM version: NVIDIA UNIX x86_64 Kernel Module  535.104.05  Tue Jul 11 19:39:07 UTC 2023\nGCC version:  gcc version 12.3.0\n";
        assert_eq!(
            parse_nvidia_proc_version(text).as_deref(),
            Some("535.104.05")
        );
        assert_eq!(parse_nvidia_proc_version("no module line\n"), None);
        assert_eq!(parse_nvidia_proc_version("Kernel Module\n"), None);
    }

    #[test]
    fn parse_uevent_driver_line() {
        assert_eq!(
            parse_uevent_driver("DRIVER=amdgpu\nPCI_ID=1002:164E\n").as_deref(),
            Some("amdgpu")
        );
        assert_eq!(parse_uevent_driver("PCI_ID=1\n"), None);
    }

    #[test]
    fn parse_drm_root_from_fixture_tree() {
        let root = temp_root("drm");
        let sys = root.join("sys");
        let drm = sys.join("class/drm");
        // AMD with uevent driver and mem_info_vram_total of 16 GiB.
        write(&drm.join("card0/device/vendor"), "0x1002\n");
        write(&drm.join("card0/device/device"), "0x164e\n");
        write(
            &drm.join("card0/device/mem_info_vram_total"),
            "17179869184\n",
        );
        write(
            &drm.join("card0/device/uevent"),
            "DRIVER=amdgpu\nPCI_ID=1002:164E\n",
        );
        write(&sys.join("module/amdgpu/version"), "6.5.0\n");
        // NVIDIA with driver_name file, no sysfs VRAM.
        write(&drm.join("card1/device/vendor"), "0x10de\n");
        write(&drm.join("card1/device/device"), "0x2704\n");
        write(&drm.join("card1/device/driver_name"), "nvidia\n");
        write(&sys.join("module/nvidia/version"), "535.104.05\n");
        // Intel Arc with driver_name file.
        write(&drm.join("card2/device/vendor"), "0x8086\n");
        write(&drm.join("card2/device/device"), "0x56a0\n");
        write(&drm.join("card2/device/driver_name"), "i915\n");
        write(&sys.join("module/i915/version"), "6.6.0\n");
        // Connector entry and software card must be excluded.
        write(&drm.join("card0-HDMI-A-1/device/vendor"), "0x1002\n");
        write(&drm.join("card0-HDMI-A-1/device/device"), "0x164e\n");
        write(&drm.join("card3/device/vendor"), "0x1414\n");
        write(&drm.join("card3/device/device"), "0x008c\n");

        let mut adapters = parse_drm_root(&drm, &sys);
        assert_eq!(adapters.len(), 3);
        assert_eq!(adapters[0].adapter.name, "AMD Radeon GPU 0x164e");
        assert_eq!(adapters[0].adapter.vendor_id, 0x1002);
        assert_eq!(adapters[0].adapter.dedicated_vram_mb, 16384);
        assert_eq!(adapters[0].driver_version.as_deref(), Some("6.5.0"));
        assert_eq!(adapters[1].adapter.name, "NVIDIA GeForce GPU 0x2704");
        assert_eq!(adapters[1].adapter.vendor_id, 0x10DE);
        assert_eq!(adapters[1].adapter.dedicated_vram_mb, 0);
        assert_eq!(adapters[2].adapter.name, "Intel Arc or Graphics GPU 0x56a0");
        assert_eq!(adapters[2].adapter.vendor_id, 0x8086);
        assert_eq!(adapters[2].driver_version.as_deref(), Some("6.6.0"));

        let gpus = parse_nvidia_smi_csv("NVIDIA GeForce RTX 4070, 12288, 535.86.05\n");
        apply_nvidia_smi(&mut adapters, &gpus);
        assert_eq!(adapters[1].adapter.name, "NVIDIA GeForce RTX 4070");
        assert_eq!(adapters[1].adapter.dedicated_vram_mb, 12288);
        assert_eq!(adapters[1].driver_version.as_deref(), Some("535.86.05"));
        // Non NVIDIA adapters are untouched by the nvidia-smi application.
        assert_eq!(adapters[0].adapter.dedicated_vram_mb, 16384);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_system_profiler_fixture() {
        let text = r#"{"SPDisplaysDataType":[
{"_name":"Apple M2","spdisplays_builtin":"spdisplays_yes","spdisplays_ndrvs":[{"_name":"Color LCD","spdisplays_resolution":"3024 x 1964"}]},
{"_name":"AMD Radeon Pro 5500M","spdisplays_vram":"8 GB","sppci_bus":"PCIe","sppci_device_id":"0x7340","sppci_vendor_id":"0x1002","sppci_vendor":"AMD","spdisplays_ndrvs":[{"_name":"LG UltraFine"}]},
{"_name":"NVIDIA GeForce RTX 4070","sppci_model":"NVIDIA GeForce RTX 4070","spdisplays_vram":"12 GB","sppci_vendor":"NVIDIA","sppci_device_id":"0x2786","sppci_vendor_id":"0x10de"},
{"_name":"Intel UHD Graphics 630","spdisplays_vram_shared":"1536 MB","sppci_vendor_id":"0x8086","sppci_device_id":"0x3e9b","sppci_vendor":"Intel"},
{"_name":"Color LCD","spdisplays_display_type":"spdisplays_builtin_display"}
]}"#;
        let adapters = parse_system_profiler_json(text);
        assert_eq!(adapters.len(), 4, "adapters: {adapters:?}");
        assert_eq!(adapters[0].name, "Apple M2");
        assert_eq!(adapters[0].vendor_id, 0x106B);
        assert_eq!(adapters[0].device_id, 0);
        assert_eq!(adapters[0].dedicated_vram_mb, 0);
        assert!(!adapters[0].is_software);
        assert_eq!(adapters[1].name, "AMD Radeon Pro 5500M");
        assert_eq!(adapters[1].vendor_id, 0x1002);
        assert_eq!(adapters[1].device_id, 0x7340);
        assert_eq!(adapters[1].dedicated_vram_mb, 8192);
        assert_eq!(adapters[2].name, "NVIDIA GeForce RTX 4070");
        assert_eq!(adapters[2].vendor_id, 0x10DE);
        assert_eq!(adapters[2].device_id, 0x2786);
        assert_eq!(adapters[2].dedicated_vram_mb, 12288);
        assert_eq!(adapters[3].name, "Intel UHD Graphics 630");
        assert_eq!(adapters[3].vendor_id, 0x8086);
        assert_eq!(adapters[3].dedicated_vram_mb, 0);
        assert_eq!(adapters[3].shared_system_mb, 1536);
        assert!(parse_system_profiler_json("not json").is_empty());
        assert!(parse_system_profiler_json("{}").is_empty());
    }
}
