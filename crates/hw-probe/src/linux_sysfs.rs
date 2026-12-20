// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux probe based on DRM sysfs, with best effort NVIDIA enrichment.
//!
//! Adapters come from `/sys/class/drm/cardN/device`. AMD VRAM comes from
//! `mem_info_vram_total` when the amdgpu driver exposes it. Sysfs has no
//! NVIDIA VRAM file, so when an NVIDIA adapter is present and `nvidia-smi`
//! is on PATH it runs once with a short timeout to fill in the real model
//! name, VRAM, and driver version. Every NVIDIA step is best effort and
//! never fails the probe. The snapshot driver version is the module version
//! from `/sys/module/<driver>/version`, or the NVIDIA version sources.

use crate::parsers;
use crate::{probe_sysinfo, select_primary_adapter, ProbeError};
use activity_core::telemetry::{GpuAdapterInfo, HwProbeSnapshot};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const NVIDIA_SMI_TIMEOUT: Duration = Duration::from_secs(2);

fn find_nvidia_smi() -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("nvidia-smi");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for candidate in ["/usr/bin/nvidia-smi", "/usr/local/bin/nvidia-smi"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => return None,
        }
    };
    if !status.success() {
        return None;
    }
    let mut text = String::new();
    stdout.read_to_string(&mut text).ok()?;
    Some(text)
}

fn run_nvidia_smi(binary: &Path) -> Option<String> {
    let mut cmd = Command::new(binary);
    cmd.args([
        "--query-gpu=name,memory.total,driver_version",
        "--format=csv,noheader,nounits",
    ]);
    run_with_timeout(&mut cmd, NVIDIA_SMI_TIMEOUT)
}

fn read_nvidia_proc_version() -> Option<String> {
    let text = std::fs::read_to_string("/proc/driver/nvidia/version").ok()?;
    parsers::parse_nvidia_proc_version(&text)
}

pub(crate) fn probe_linux() -> Result<HwProbeSnapshot, ProbeError> {
    let sys = probe_sysinfo()?;
    let mut with_drivers = parsers::parse_drm_root(Path::new("/sys/class/drm"), Path::new("/sys"));

    if with_drivers.iter().any(|a| a.adapter.vendor_id == 0x10DE) {
        if let Some(binary) = find_nvidia_smi() {
            if let Some(output) = run_nvidia_smi(&binary) {
                let gpus = parsers::parse_nvidia_smi_csv(&output);
                if !gpus.is_empty() {
                    parsers::apply_nvidia_smi(&mut with_drivers, &gpus);
                }
            }
        }
        if let Some(version) = read_nvidia_proc_version() {
            parsers::set_driver_version_if_missing(&mut with_drivers, 0x10DE, &version);
        }
    }

    let adapters: Vec<GpuAdapterInfo> = with_drivers.iter().map(|a| a.adapter.clone()).collect();
    let primary_index = select_primary_adapter(&adapters)
        .and_then(|primary| adapters.iter().position(|a| std::ptr::eq(a, primary)));
    let primary = primary_index
        .map(|i| adapters[i].clone())
        .unwrap_or_default();
    let driver_version = primary_index.and_then(|i| with_drivers[i].driver_version.clone());

    Ok(HwProbeSnapshot {
        gpu_name: primary.name,
        vendor_id: primary.vendor_id,
        device_id: primary.device_id,
        driver_version,
        vram_mb: primary.dedicated_vram_mb,
        all_gpus: adapters,
        cpu_model: sys.cpu_model,
        physical_cores: sys.physical_cores,
        logical_cores: sys.logical_cores,
        ram_mb: sys.ram_mb,
        os_name: sys.os_name,
        os_version: sys.os_version,
        probe_source: "linux_sysfs".to_string(),
    })
}
