// SPDX-License-Identifier: GPL-3.0-or-later
//! macOS probe based on `system_profiler SPDisplaysDataType -json`.
//!
//! Parsing lives in `crate::parsers` so it is tested on every platform. This
//! module only runs the command and shapes the snapshot. Apple silicon
//! reports unified memory rather than dedicated VRAM, so its dedicated VRAM
//! stays zero and its shared figure is filled from total system RAM when
//! system_profiler reports no shared figure of its own. Any command failure
//! still yields a sysinfo snapshot with an empty adapter list.

use crate::parsers;
use crate::{probe_sysinfo, select_primary_adapter, ProbeError};
use activity_core::telemetry::{GpuAdapterInfo, HwProbeSnapshot};
use std::process::{Command, Stdio};

fn run_system_profiler() -> Option<String> {
    let output = Command::new("system_profiler")
        .args(["SPDisplaysDataType", "-json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

pub(crate) fn probe_macos() -> Result<HwProbeSnapshot, ProbeError> {
    let sys = probe_sysinfo()?;
    let mut adapters: Vec<GpuAdapterInfo> = run_system_profiler()
        .map(|text| parsers::parse_system_profiler_json(&text))
        .unwrap_or_default();
    for adapter in adapters.iter_mut() {
        let is_apple_silicon = adapter
            .name
            .trim()
            .to_ascii_lowercase()
            .starts_with("apple m");
        if is_apple_silicon && adapter.shared_system_mb == 0 {
            adapter.shared_system_mb = sys.ram_mb;
        }
    }
    let primary = select_primary_adapter(&adapters)
        .cloned()
        .unwrap_or_default();
    Ok(HwProbeSnapshot {
        gpu_name: primary.name.clone(),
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
        probe_source: "macos_system_profiler".to_string(),
    })
}
