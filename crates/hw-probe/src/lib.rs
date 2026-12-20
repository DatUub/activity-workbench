// SPDX-License-Identifier: GPL-3.0-or-later
//! Automatic cross-platform hardware verifier for actiVIty Workbench.
//!
//! Windows uses DXGI `EnumAdapters1` for true 64-bit `DedicatedVideoMemory`,
//! avoiding the WMI 4 GiB 32-bit cap. Linux uses DRM sysfs under
//! `/sys/class/drm` with best effort `nvidia-smi` enrichment. macOS uses
//! `system_profiler SPDisplaysDataType -json`. Every platform also uses
//! `sysinfo` for CPU, RAM, and OS. Pure text parsers shared by the Linux and
//! macOS probes live in [`parsers`] and run on all platforms.

use activity_core::telemetry::{GpuAdapterInfo, HwProbeSnapshot};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

/// Pure, platform independent parsers for Linux sysfs trees, `nvidia-smi`
/// output, and macOS `system_profiler` JSON.
pub mod parsers;

#[cfg(windows)]
mod windows_dxgi;

// The Linux and macOS modules use only std, so they also compile under
// `cfg(test)` on other platforms. That lets `cargo test` on Windows catch
// syntax and type errors in code that only runs on those operating systems.
#[cfg(any(target_os = "linux", test))]
#[allow(dead_code)]
mod linux_sysfs;

#[cfg(any(target_os = "macos", test))]
#[allow(dead_code)]
mod macos_probe;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod fallback_stub;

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
    #[cfg(target_os = "linux")]
    {
        linux_sysfs::probe_linux()
    }
    #[cfg(target_os = "macos")]
    {
        macos_probe::probe_macos()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        fallback_stub::probe_fallback()
    }
}
