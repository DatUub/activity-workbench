//! Automatic cross-platform hardware verifier for actiVIty Workbench.
//!
//! Uses Windows DXGI `EnumAdapters1` for true 64-bit `DedicatedVideoMemory`
//! (avoiding WMI's 4 GiB 32-bit cap) plus `sysinfo` for CPU, RAM, and OS.

use activity_core::telemetry::{GpuAdapterInfo, HwProbeSnapshot};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[cfg(windows)]
mod windows_dxgi;

#[cfg(not(windows))]
mod linux_stub;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    SystemInfo(String),
    Graphics(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::SystemInfo(m) => write!(f, "sysinfo error: {m}"),
            ProbeError::Graphics(m) => write!(f, "graphics probe error: {m}"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// Select the primary hardware GPU: exclude software/WARP adapters (including
/// Microsoft `0x1414`), then pick the adapter with the largest dedicated VRAM
/// (ties broken by enumeration order). Falls back to the first enumerated
/// adapter only when all adapters are software.
pub fn select_primary_adapter(adapters: &[GpuAdapterInfo]) -> Option<&GpuAdapterInfo> {
    let best_hw = adapters
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.is_software && a.vendor_id != 0x1414)
        .max_by(|(ia, a), (ib, b)| {
            a.dedicated_vram_mb
                .cmp(&b.dedicated_vram_mb)
                .then_with(|| ib.cmp(ia))
        })
        .map(|(_, a)| a);
    best_hw.or_else(|| adapters.first())
}

pub(crate) struct SysSnapshot {
    pub cpu_model: String,
    pub physical_cores: u32,
    pub logical_cores: u32,
    pub ram_mb: u64,
    pub os_name: String,
    pub os_version: String,
}

pub(crate) fn probe_sysinfo() -> Result<SysSnapshot, ProbeError> {
    let refresh = RefreshKind::nothing()
        .with_cpu(CpuRefreshKind::everything())
        .with_memory(MemoryRefreshKind::everything());
    let sys = System::new_with_specifics(refresh)
        .map_err(|e| ProbeError::SystemInfo(e.to_string()))?;
    let cpus = sys.cpus();
    let cpu_model = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();
    let logical_cores = cpus.len() as u32;
    let physical_cores = System::physical_core_count()
        .map(|n| n as u32)
        .unwrap_or(logical_cores);
    let ram_mb = sys.total_memory() / (1024 * 1024);
    let os_name = System::name().unwrap_or_default();
    let os_version = System::long_os_version()
        .or_else(|_| System::os_version())
        .unwrap_or_default();
    Ok(SysSnapshot {
        cpu_model,
        physical_cores,
        logical_cores,
        ram_mb,
        os_name,
        os_version,
    })
}

/// Probe local GPU, VRAM, driver, CPU, RAM, and OS. Privacy-clean by design:
/// never collects hostnames, usernames, serial numbers, MACs, or IPs.
pub fn probe_hardware() -> Result<HwProbeSnapshot, ProbeError> {
    #[cfg(windows)]
    {
        windows_dxgi::probe_windows()
    }
    #[cfg(not(windows))]
    {
        linux_stub::probe_non_windows()
    }
}
