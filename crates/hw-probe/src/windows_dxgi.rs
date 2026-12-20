// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows DXGI 64-bit VRAM + Display-class driver version probe.

use crate::{probe_sysinfo, select_primary_adapter, ProbeError};
use activity_core::telemetry::{GpuAdapterInfo, HwProbeSnapshot};
use windows::core::{w, PCWSTR};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
    REG_VALUE_TYPE,
};

fn decode_utf16_z(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn query_reg_sz(hkey: HKEY, name: PCWSTR) -> Option<String> {
    let mut val_type = REG_VALUE_TYPE(0);
    let mut byte_len: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(hkey, name, None, Some(&mut val_type), None, Some(&mut byte_len))
    };
    if status.is_err() || val_type != REG_SZ || byte_len < 2 {
        return None;
    }
    let word_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; word_len];
    let byte_ptr = buf.as_mut_ptr() as *mut u8;
    let status2 = unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut val_type),
            Some(byte_ptr),
            Some(&mut byte_len),
        )
    };
    if status2.is_err() || val_type != REG_SZ {
        return None;
    }
    Some(decode_utf16_z(&buf))
}

fn lookup_driver_version(vendor_id: u32, device_id: u32) -> Option<String> {
    let needle = format!("ven_{vendor_id:04x}&dev_{device_id:04x}");
    for idx in 0..16u32 {
        let subkey = format!(
            "SYSTEM\\CurrentControlSet\\Control\\Class\\{{4d36e968-e325-11ce-bfc1-08002be10318}}\\{idx:04}\0"
        );
        let wide: Vec<u16> = subkey.encode_utf16().collect();
        let mut hkey = HKEY::default();
        let open_res = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR::from_raw(wide.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if open_res.is_err() {
            continue;
        }
        let matched = query_reg_sz(hkey, w!("MatchingDeviceId"))
            .map(|m| m.to_ascii_lowercase().contains(&needle))
            .unwrap_or(false);
        let version = if matched {
            query_reg_sz(hkey, w!("DriverVersion")).filter(|s| !s.is_empty())
        } else {
            None
        };
        let _ = unsafe { RegCloseKey(hkey) };
        if version.is_some() {
            return version;
        }
    }
    None
}

pub(crate) fn probe_windows() -> Result<HwProbeSnapshot, ProbeError> {
    let sys = probe_sysinfo()?;
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }
        .map_err(|e| ProbeError::Graphics(format!("CreateDXGIFactory1 failed: {e}")))?;

    let mut adapters = Vec::new();
    let mut idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let name = decode_utf16_z(&desc.Description);
            let is_software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0
                || desc.VendorId == 0x1414;
            adapters.push(GpuAdapterInfo {
                name,
                vendor_id: desc.VendorId,
                device_id: desc.DeviceId,
                dedicated_vram_mb: (desc.DedicatedVideoMemory as u64) / (1024 * 1024),
                shared_system_mb: (desc.SharedSystemMemory as u64) / (1024 * 1024),
                is_software,
            });
        }
        idx += 1;
    }

    let primary = select_primary_adapter(&adapters).cloned().unwrap_or_default();
    let driver_version = if primary.vendor_id != 0 || primary.device_id != 0 {
        lookup_driver_version(primary.vendor_id, primary.device_id)
    } else {
        None
    };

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
        probe_source: "windows_dxgi".to_string(),
    })
}
