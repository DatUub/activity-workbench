// SPDX-License-Identifier: GPL-3.0-or-later
use activity_core::telemetry::GpuAdapterInfo;
use hw_probe::parsers::{
    apply_nvidia_smi, parse_drm_root, parse_nvidia_proc_version, parse_nvidia_smi_csv,
    parse_system_profiler_json, parse_vram_mb, set_driver_version_if_missing, AdapterWithDriver,
};
use hw_probe::{probe_hardware, select_primary_adapter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn gpu(
    name: &str,
    vendor_id: u32,
    device_id: u32,
    dedicated_vram_mb: u64,
    shared_system_mb: u64,
    is_software: bool,
) -> GpuAdapterInfo {
    GpuAdapterInfo {
        name: name.to_string(),
        vendor_id,
        device_id,
        dedicated_vram_mb,
        shared_system_mb,
        is_software,
    }
}

static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn fixture_root(tag: &str) -> PathBuf {
    let n = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut p = std::env::temp_dir();
    p.push(format!("hw-probe-it-{}-{n}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("fixture dir");
    p
}

fn write_fixture(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("fixture parent dir");
    }
    std::fs::write(path, content).expect("fixture file");
}

#[test]
fn select_primary_adapter_skips_software_and_picks_largest_vram() {
    let adapters = vec![
        GpuAdapterInfo {
            name: "Microsoft Basic Render Driver".into(),
            vendor_id: 0x1414,
            device_id: 0x008C,
            dedicated_vram_mb: 0,
            shared_system_mb: 16384,
            is_software: true,
        },
        GpuAdapterInfo {
            name: "Integrated Graphics".into(),
            vendor_id: 0x1002,
            device_id: 0x164E,
            dedicated_vram_mb: 512,
            shared_system_mb: 8192,
            is_software: false,
        },
        GpuAdapterInfo {
            name: "AMD Radeon RX 9070 XT".into(),
            vendor_id: 0x1002,
            device_id: 0x7550,
            dedicated_vram_mb: 16304,
            shared_system_mb: 16384,
            is_software: false,
        },
    ];
    let primary = select_primary_adapter(&adapters).unwrap();
    assert_eq!(primary.name, "AMD Radeon RX 9070 XT");
    assert_eq!(primary.dedicated_vram_mb, 16304);

    // Falls back to software only when no hardware adapter exists.
    let only_sw = vec![adapters[0].clone()];
    assert_eq!(select_primary_adapter(&only_sw).unwrap().vendor_id, 0x1414);
    assert!(select_primary_adapter(&[]).is_none());
}

#[test]
fn live_probe_returns_real_gpu_64bit_vram_and_privacy_clean_pc_info() {
    let snap = probe_hardware().expect("probe_hardware");
    println!(
        "hw-probe: gpu='{}' vendor=0x{:04x} device=0x{:04x} vram={} MiB driver={:?} cpu='{}' cores={}/{} ram={} MiB os='{} {}' src={}",
        snap.gpu_name,
        snap.vendor_id,
        snap.device_id,
        snap.vram_mb,
        snap.driver_version,
        snap.cpu_model,
        snap.physical_cores,
        snap.logical_cores,
        snap.ram_mb,
        snap.os_name,
        snap.os_version,
        snap.probe_source
    );
    assert!(snap.ram_mb > 0, "RAM should be > 0 MiB");
    assert!(snap.physical_cores > 0, "physical cores should be > 0");

    #[cfg(windows)]
    {
        assert!(!snap.gpu_name.is_empty(), "GPU name should be non-empty");
        assert!(snap.vram_mb > 0, "VRAM should be > 0 MiB");
        assert_eq!(snap.probe_source, "windows_dxgi");
        assert!(
            snap.vram_mb > 4096,
            "DXGI 64-bit VRAM should exceed WMI's 4 GiB cap on >4 GiB GPUs, got {} MiB",
            snap.vram_mb
        );
    }

    // Headless servers (for example the bot host) have no GPU: the probe
    // must still return clean CPU/RAM/OS data with the right source, and an
    // empty adapter list is valid there. When a DRM card is present, its
    // name must be populated.
    #[cfg(target_os = "linux")]
    {
        assert_eq!(snap.probe_source, "linux_sysfs");
        if !snap.all_gpus.is_empty() {
            assert!(!snap.gpu_name.is_empty(), "GPU name should be non-empty when adapters exist");
        }
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(snap.probe_source, "macos_system_profiler");
        if !snap.all_gpus.is_empty() {
            assert!(!snap.gpu_name.is_empty(), "GPU name should be non-empty when adapters exist");
        }
    }

    let pc = snap.to_pc_info();
    assert_eq!(pc.gpu, snap.gpu_name);
    assert_eq!(pc.vram_mb, snap.vram_mb);
    assert!(
        !pc.os.to_ascii_lowercase().starts_with("windows windows"),
        "duplicate OS prefix in pc.os: '{}'",
        pc.os
    );
    assert!(!pc.extra.contains_key("hostname"));
    assert!(!pc.extra.contains_key("username"));
    assert!(!pc.extra.contains_key("serial"));
}

#[test]
fn select_primary_adapter_prefers_nvidia_then_arc_over_software() {
    let adapters = vec![
        gpu(
            "Microsoft Basic Render Driver",
            0x1414,
            0x008C,
            0,
            32768,
            true,
        ),
        gpu("AMD Radeon Graphics iGPU", 0x1002, 0x164E, 512, 8192, false),
        gpu("Intel Arc A770", 0x8086, 0x56A0, 12288, 0, false),
        gpu("NVIDIA GeForce RTX 4080", 0x10DE, 0x2704, 16384, 0, false),
    ];
    let primary = select_primary_adapter(&adapters).unwrap();
    assert_eq!(primary.vendor_id, 0x10DE);
    assert_eq!(primary.name, "NVIDIA GeForce RTX 4080");
    assert_eq!(primary.dedicated_vram_mb, 16384);

    // Arc is picked ahead of the software fallback when no larger card exists.
    let arc_only = vec![
        adapters[0].clone(),
        adapters[3].clone(),
        adapters[2].clone(),
    ];
    let mut arc_vs_sw = arc_only;
    arc_vs_sw[1].dedicated_vram_mb = 0;
    let primary = select_primary_adapter(&arc_vs_sw).unwrap();
    assert_eq!(primary.vendor_id, 0x8086);
    assert_eq!(primary.name, "Intel Arc A770");
}

#[test]
fn linux_drm_fixture_tree_with_nvidia_smi_enrichment() {
    let root = fixture_root("linux");
    let sys = root.join("sys");
    let drm = sys.join("class/drm");
    // card0 Intel Arc through a driver_name file.
    write_fixture(&drm.join("card0/device/vendor"), "0x8086\n");
    write_fixture(&drm.join("card0/device/device"), "0x56a0\n");
    write_fixture(&drm.join("card0/device/driver_name"), "i915\n");
    write_fixture(&sys.join("module/i915/version"), "6.8.0\n");
    // card1 AMD with 8 GiB from mem_info_vram_total and a uevent driver.
    write_fixture(&drm.join("card1/device/vendor"), "0x1002\n");
    write_fixture(&drm.join("card1/device/device"), "0x7550\n");
    write_fixture(
        &drm.join("card1/device/mem_info_vram_total"),
        "8589934592\n",
    );
    write_fixture(
        &drm.join("card1/device/uevent"),
        "DRIVER=amdgpu\nPCI_ID=1002:7550\n",
    );
    write_fixture(&sys.join("module/amdgpu/version"), "6.8.1\n");
    // card2 and card3 NVIDIA with no sysfs VRAM.
    write_fixture(&drm.join("card2/device/vendor"), "0x10de\n");
    write_fixture(&drm.join("card2/device/device"), "0x2704\n");
    write_fixture(&drm.join("card2/device/uevent"), "DRIVER=nvidia\n");
    write_fixture(&drm.join("card3/device/vendor"), "0x10de\n");
    write_fixture(&drm.join("card3/device/device"), "0x2689\n");
    write_fixture(&drm.join("card3/device/driver_name"), "nvidia\n");
    // Connector entry and software card are excluded.
    write_fixture(&drm.join("card1-DP-1/device/vendor"), "0x1002\n");
    write_fixture(&drm.join("card1-DP-1/device/device"), "0x7550\n");
    write_fixture(&drm.join("card4/device/vendor"), "0x1414\n");
    write_fixture(&drm.join("card4/device/device"), "0x008c\n");

    let mut adapters = parse_drm_root(&drm, &sys);
    assert_eq!(adapters.len(), 4, "adapters: {adapters:?}");
    assert_eq!(adapters[0].adapter.name, "Intel Arc or Graphics GPU 0x56a0");
    assert_eq!(adapters[0].adapter.vendor_id, 0x8086);
    assert_eq!(adapters[0].driver_version.as_deref(), Some("6.8.0"));
    assert_eq!(adapters[1].adapter.name, "AMD Radeon GPU 0x7550");
    assert_eq!(adapters[1].adapter.dedicated_vram_mb, 8192);
    assert_eq!(adapters[1].driver_version.as_deref(), Some("6.8.1"));
    assert_eq!(adapters[2].adapter.name, "NVIDIA GeForce GPU 0x2704");
    assert_eq!(adapters[2].adapter.dedicated_vram_mb, 0);

    let gpus = parse_nvidia_smi_csv(
        "NVIDIA GeForce RTX 4080, 16384, 550.40.07\nNVIDIA GeForce RTX 4070 Ti SUPER, 16384, 550.40.07\n",
    );
    apply_nvidia_smi(&mut adapters, &gpus);
    assert_eq!(adapters[2].adapter.name, "NVIDIA GeForce RTX 4080");
    assert_eq!(adapters[2].adapter.dedicated_vram_mb, 16384);
    assert_eq!(adapters[2].driver_version.as_deref(), Some("550.40.07"));
    assert_eq!(adapters[3].adapter.name, "NVIDIA GeForce RTX 4070 Ti SUPER");
    assert_eq!(adapters[3].adapter.dedicated_vram_mb, 16384);
    assert!(!adapters[0].adapter.is_software);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nvidia_proc_version_fills_missing_driver_version() {
    let proc =
        "NVRM version: NVIDIA UNIX x86_64 Kernel Module  550.40.07  Mon Apr 15 04:12:15 UTC 2024\n";
    let version = parse_nvidia_proc_version(proc).expect("proc version");
    let mut adapters = vec![AdapterWithDriver {
        adapter: gpu("NVIDIA GeForce GPU 0x2704", 0x10DE, 0x2704, 0, 0, false),
        driver_version: None,
    }];
    set_driver_version_if_missing(&mut adapters, 0x10DE, &version);
    assert_eq!(adapters[0].driver_version.as_deref(), Some("550.40.07"));
    assert_eq!(parse_vram_mb("8 GB"), 8192);
    assert_eq!(parse_vram_mb("8192 MB"), 8192);
    assert_eq!(parse_vram_mb("16 GB"), 16384);
}

#[test]
fn macos_system_profiler_fixture_parsing() {
    let text = r#"{"SPDisplaysDataType":[
{"_name":"Apple M3 Pro","spdisplays_ndrvs":[{"_name":"Color LCD"}]},
{"_name":"Intel Arc A770","spdisplays_vram":"16 GB","sppci_vendor":"Intel","sppci_device_id":"0x56a0"},
{"_name":"NVIDIA GeForce RTX 4080","spdisplays_vram":"16384 MB","sppci_vendor_id":4318,"sppci_device_id":9988},
{"_name":"AMD Radeon RX 7900 XTX","sppci_model":"AMD Radeon RX 7900 XTX","spdisplays_vram":"24 GB","sppci_vendor_id":"0x1002","sppci_device_id":"0x744c","sppci_vendor":"AMD"},
{"_name":"Studio Display","spdisplays_display_type":"spdisplays_external_display"}
]}"#;
    let adapters = parse_system_profiler_json(text);
    assert_eq!(adapters.len(), 4, "adapters: {adapters:?}");
    assert_eq!(adapters[0].name, "Apple M3 Pro");
    assert_eq!(adapters[0].vendor_id, 0x106B);
    assert_eq!(adapters[0].device_id, 0);
    assert_eq!(adapters[0].dedicated_vram_mb, 0);
    assert_eq!(adapters[1].name, "Intel Arc A770");
    assert_eq!(adapters[1].vendor_id, 0x8086);
    assert_eq!(adapters[1].device_id, 0x56A0);
    assert_eq!(adapters[1].dedicated_vram_mb, 16384);
    assert_eq!(adapters[2].vendor_id, 0x10DE);
    assert_eq!(adapters[2].device_id, 0x2704);
    assert_eq!(adapters[2].dedicated_vram_mb, 16384);
    assert_eq!(adapters[3].name, "AMD Radeon RX 7900 XTX");
    assert_eq!(adapters[3].vendor_id, 0x1002);
    assert_eq!(adapters[3].dedicated_vram_mb, 24576);
    assert_eq!(select_primary_adapter(&adapters).unwrap().vendor_id, 0x1002);
}

#[test]
fn nvidia_smi_csv_parser_handles_whitespace_and_bad_rows() {
    let text = "  NVIDIA GeForce RTX 4070 ,  12288 , 535.86.05 \n\nnot a gpu row\nNVIDIA GeForce GTX 1660 SUPER,6144,545.23.06\n,,\n";
    let gpus = parse_nvidia_smi_csv(text);
    assert_eq!(gpus.len(), 2);
    assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 4070");
    assert_eq!(gpus[0].vram_mb, 12288);
    assert_eq!(gpus[1].vram_mb, 6144);
    assert_eq!(gpus[1].driver_version.as_deref(), Some("545.23.06"));
}
