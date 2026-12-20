// SPDX-License-Identifier: GPL-3.0-or-later
//! Fallback probe for platforms without a graphics backend in this crate.
//!
//! CPU, RAM, and OS still come from sysinfo. The adapter list stays empty so
//! callers can tell an unsupported platform apart from a machine with no GPU
//! by checking `probe_source`.

use crate::{probe_sysinfo, ProbeError};
use activity_core::telemetry::HwProbeSnapshot;

pub(crate) fn probe_fallback() -> Result<HwProbeSnapshot, ProbeError> {
    let sys = probe_sysinfo()?;
    Ok(HwProbeSnapshot {
        gpu_name: String::new(),
        vendor_id: 0,
        device_id: 0,
        driver_version: None,
        vram_mb: 0,
        all_gpus: Vec::new(),
        cpu_model: sys.cpu_model,
        physical_cores: sys.physical_cores,
        logical_cores: sys.logical_cores,
        ram_mb: sys.ram_mb,
        os_name: sys.os_name,
        os_version: sys.os_version,
        probe_source: "unsupported_platform".to_string(),
    })
}
