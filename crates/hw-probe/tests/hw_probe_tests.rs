use activity_core::telemetry::GpuAdapterInfo;
use hw_probe::{probe_hardware, select_primary_adapter};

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
    assert!(!snap.gpu_name.is_empty(), "GPU name should be non-empty");
    assert!(snap.vram_mb > 0, "VRAM should be > 0 MiB");
    assert!(snap.ram_mb > 0, "RAM should be > 0 MiB");
    assert!(snap.physical_cores > 0, "physical cores should be > 0");

    #[cfg(windows)]
    {
        assert_eq!(snap.probe_source, "windows_dxgi");
        assert!(
            snap.vram_mb > 4096,
            "DXGI 64-bit VRAM should exceed WMI's 4 GiB cap on >4 GiB GPUs, got {} MiB",
            snap.vram_mb
        );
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
