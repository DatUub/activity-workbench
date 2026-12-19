//! Phase 2 Linux/non-Windows stub reading `/sys/class/drm` best-effort + `sysinfo`.

use crate::{probe_sysinfo, select_primary_adapter, ProbeError};
use activity_core::telemetry::{GpuAdapterInfo, HwProbeSnapshot};
use std::path::Path;

fn parse_hex_file(path: &Path) -> u32 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok())
        .unwrap_or(0)
}

fn parse_u64_file(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub(crate) fn probe_non_windows() -> Result<HwProbeSnapshot, ProbeError> {
    let sys = probe_sysinfo()?;
    let mut adapters = Vec::new();
    let drm = Path::new("/sys/class/drm");
    if let Ok(entries) = std::fs::read_dir(drm) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            let vendor_id = parse_hex_file(&dev.join("vendor"));
            let device_id = parse_hex_file(&dev.join("device"));
            if vendor_id == 0 && device_id == 0 {
                continue;
            }
            let vram_bytes = parse_u64_file(&dev.join("mem_info_vram_total"));
            let label = match vendor_id {
                0x1002 => format!("AMD GPU 0x{device_id:04x}"),
                0x10DE => format!("NVIDIA GPU 0x{device_id:04x}"),
                0x8086 => format!("Intel GPU 0x{device_id:04x}"),
                _ => format!("GPU 0x{vendor_id:04x}:0x{device_id:04x}"),
            };
            adapters.push(GpuAdapterInfo {
                name: label,
                vendor_id,
                device_id,
                dedicated_vram_mb: vram_bytes / (1024 * 1024),
                shared_system_mb: 0,
                is_software: false,
            });
        }
    }
    let primary = select_primary_adapter(&adapters).cloned().unwrap_or_default();
    Ok(HwProbeSnapshot {
        gpu_name: primary.name,
        vendor_id: primary.vendor_id,
        device_id: primary.device_id,
        driver_version: None,
        vram_mb: primary.dedicated_vram_mb,
        all_gpus: adapters,
        cpu_model: sys.cpu_model,
        physical_cores: sys.physical_cores,
        logical_cores: sys.logical_cores,
        ram_mb: sys.ram_mb,
        os_name: sys.os_name,
        os_version: sys.os_version,
        probe_source: "linux_drm_stub".to_string(),
    })
}
