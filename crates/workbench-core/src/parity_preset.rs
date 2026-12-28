// SPDX-License-Identifier: GPL-3.0-or-later
//! FairBench Kit 4 1:1 Series S and Series X console-parity presets for Freecam.
//!
//! Single source of truth: embeds `assets/fairbench-kit/config/series_s.json`
//! and `series_x.json` at compile time so every Freecam launch injects the
//! closest 1:1 console settings via VIrage `--title-settings` (`7952987A/settings.ini`)
//! and all 45 anti-shortcut environment switches while keeping FPS unlocked.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const SERIES_S_JSON: &str =
    include_str!("../../../assets/fairbench-kit/config/series_s.json"); // GPL-3.0-only (ERROR890), see COPYRIGHT.md
const SERIES_X_JSON: &str =
    include_str!("../../../assets/fairbench-kit/config/series_x.json"); // GPL-3.0-only (ERROR890), see COPYRIGHT.md

pub const PARITY_PRESET_ID: &str = "fairbench-kit4-1to1";
pub const TITLE_ID_DIR: &str = "7952987A";
pub const DEFAULT_FPS_CAP: u32 = 240;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct FairBenchKit4Switch {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct FairBenchKit4Cut {
    pub pattern: String,
    pub what: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FairBenchKit4Preset {
    pub profile: String,
    #[serde(rename = "deviceType")]
    pub device_type: String,
    pub standard: String,
    pub resolution: String,
    pub width: u32,
    pub height: u32,
    #[serde(rename = "frameRate")]
    pub frame_rate: u32,
    pub upscaler: String,
    #[serde(rename = "frameGeneration")]
    pub frame_generation: bool,
    #[serde(rename = "rtTier")]
    pub rt_tier: BTreeMap<String, String>,
    #[serde(rename = "wipeEnvPrefixes")]
    pub wipe_env_prefixes: Vec<String>,
    pub switches: Vec<FairBenchKit4Switch>,
    #[serde(rename = "settingsIni")]
    pub settings_ini: BTreeMap<String, String>,
    #[serde(default)]
    pub expect: BTreeMap<String, String>,
    #[serde(default)]
    pub cuts: Vec<FairBenchKit4Cut>,
}

static SERIES_S_PRESET: LazyLock<FairBenchKit4Preset> = LazyLock::new(|| {
    serde_json::from_str(SERIES_S_JSON).expect("embedded series_s.json must deserialize")
});
static SERIES_X_PRESET: LazyLock<FairBenchKit4Preset> = LazyLock::new(|| {
    serde_json::from_str(SERIES_X_JSON).expect("embedded series_x.json must deserialize")
});

/// Look up the embedded FairBench Kit 4 preset for `series-s`/`S` or `series-x`/`X`.
pub fn kit4_preset(profile: &str) -> Result<&'static FairBenchKit4Preset, String> {
    match profile.trim().to_ascii_lowercase().as_str() {
        "series-s" | "series_s" | "series s" | "s" => Ok(&SERIES_S_PRESET),
        "series-x" | "series_x" | "series x" | "x" => Ok(&SERIES_X_PRESET),
        other => Err(format!("Unknown console parity profile: {other}")),
    }
}

/// Compact parity metadata persisted in `summary.json` and Freecam bundles.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlightParityMeta {
    pub preset: String,
    pub profile: String,
    pub device_type: String,
    pub resolution: String,
    pub upscaler: String,
    pub frame_generation: bool,
    pub fps_cap: u32,
    pub bvh_quality: String,
    pub settings_ini_keys: usize,
    pub parity_switches: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_settings_sha256: Option<String>,
}

/// The 21 renamed `[untested]` keys between FairBench Kit 4 `series_*.json`
/// and `larp-game/src/settings.rs` (`vodka`, `tequila`, `larp`, `dagorhir`, `allan`).
pub const LARP_KEY_ALIASES: &[(&str, &str)] = &[
    ("decoration_texture_shift", "decoration_resolution_shift"),
    ("object_detail_distance", "lod_scale"),
    ("texture_distance_all", "tex_lod_scale_global"),
    ("texture_distance_high_mat", "tex_lod_scale_mat_high"),
    ("texture_distance_medium_mat", "tex_lod_scale_mat_med"),
    ("texture_distance_low_mat", "tex_lod_scale_mat_low"),
    ("texture_distance_buildings", "tex_lod_scale_buildings"),
    ("texture_distance_objects", "tex_lod_scale_objects"),
    ("texture_distance_hd_models", "tex_lod_scale_hd"),
    ("texture_distance_lone_hd", "tex_lod_scale_orphan_hd"),
    ("texture_distance_distant", "tex_lod_scale_lod"),
    ("texture_distance_far_1", "tex_lod_scale_slod1"),
    ("texture_distance_far_2", "tex_lod_scale_slod2"),
    ("texture_distance_far_3", "tex_lod_scale_slod3"),
    ("texture_distance_far_4", "tex_lod_scale_slod4"),
    ("texture_upgrades_a_frame", "max_tex_upgrades_per_frame"),
    ("people_texture_limit", "ped_max_texture_quality"),
    ("people_props_texture_limit", "ped_prop_max_texture_quality"),
    ("vehicle_texture_limit", "vehicle_max_texture_quality"),
    ("weapon_texture_limit", "weapon_max_texture_quality"),
    ("texture_level_bias", "manual_mip_bias"),
];

const PICTURE_LAYER_LOCKS: &[(&str, &str)] = &[
    ("upscaler", "off"),
    ("frame_generation", "off"),
    ("ray_reconstruction", "off"),
    ("neural_rendering", "off"),
    ("reflex", "off"),
    ("texture_detail", "full"),
    ("depth_of_field", "on"),
    ("vignette", "on"),
    ("aim_vignette", "on"),
    ("dark_edges", "on"),
    ("heat_haze", "on"),
    ("draw_scale", "100%"),
    ("crowd_density", "100%"),
    ("traffic_density", "100%"),
];

const PICTURE_KIT4_KEYS: &[&str] = &[
    "resolution",
    "frame_rate",
    "scaling_mode",
    "taa",
    "motion_blur",
    "motion_blur_limit",
    "motion_blur_scale",
    "gamma",
    "sync_interval",
];

/// Strip inline `;` or `#` comments from FairBench INI values (`"60 ; console 30"` -> `"60"`).
pub fn clean_ini_value(raw: &str) -> String {
    raw.split([';', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Normalize requested FPS cap (`0` falls back to `DEFAULT_FPS_CAP`, clamped `1..=1000`).
pub fn effective_fps_cap(fps_cap: u32) -> u32 {
    if fps_cap == 0 {
        DEFAULT_FPS_CAP
    } else {
        fps_cap.clamp(1, 1000)
    }
}

/// Closest non-throttling `larp-game/src/settings.rs` INI choice for `frame_rate`.
/// Env `<PFX>_FRAME_RATE=<cap>` still overrides this to the exact cap (e.g. `240`).
pub fn ini_frame_rate_choice(fps_cap: u32) -> &'static str {
    let cap = effective_fps_cap(fps_cap);
    if cap <= 20 {
        "20"
    } else if cap <= 30 {
        "30"
    } else if cap <= 40 {
        "40"
    } else {
        "60"
    }
}

/// Compute lowercase hex SHA-256 of UTF-8 text.
pub fn sha256_str(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

/// Render a deterministic ASCII `settings.ini` matching FairBench Kit 4 1:1 console
/// parity structured into `[picture]` and `[untested]` with all 21 `larp-game` aliases.
pub fn render_title_settings_ini(preset: &FairBenchKit4Preset, fps_cap: u32) -> (String, usize) {
    let cap = effective_fps_cap(fps_cap);
    let mut out = String::new();
    let mut written: BTreeSet<String> = BTreeSet::new();

    out.push_str(&format!(
        "; Generated by actiVIty Workbench ({PARITY_PRESET_ID})\n"
    ));
    out.push_str(&format!(
        "; Profile: {} ({}) | Resolution: {} | Upscaler: off | FG: off | FPS cap: {cap}\n\n",
        preset.profile, preset.device_type, preset.resolution
    ));

    out.push_str("[picture]\n");
    let mut push_kv = |key: &str, value: &str, buf: &mut String| {
        if written.insert(key.to_string()) {
            buf.push_str(key);
            buf.push_str(" = ");
            buf.push_str(value);
            buf.push('\n');
        }
    };

    for (k, v) in PICTURE_LAYER_LOCKS {
        push_kv(k, v, &mut out);
    }
    for &key in PICTURE_KIT4_KEYS {
        let value = if key == "resolution" {
            preset.resolution.clone()
        } else if key == "frame_rate" {
            ini_frame_rate_choice(cap).to_string()
        } else if key == "sync_interval" {
            "1".to_string()
        } else {
            preset
                .settings_ini
                .get(key)
                .map(|v| clean_ini_value(v))
                .unwrap_or_default()
        };
        if !value.is_empty() {
            push_kv(key, &value, &mut out);
        }
    }

    out.push_str("\n[untested]\n");
    let picture_set: BTreeSet<&str> = PICTURE_KIT4_KEYS.iter().copied().collect();
    for (key, raw_val) in &preset.settings_ini {
        if picture_set.contains(key.as_str()) {
            continue;
        }
        let val = clean_ini_value(raw_val);
        if !val.is_empty() {
            push_kv(key, &val, &mut out);
        }
    }
    for (fb_key, larp_alias) in LARP_KEY_ALIASES {
        if let Some(raw_val) = preset.settings_ini.get(*fb_key) {
            let val = clean_ini_value(raw_val);
            if !val.is_empty() {
                push_kv(larp_alias, &val, &mut out);
            }
        }
    }

    let count = written.len();
    (out, count)
}

/// Stage `<pass_dir>/title-settings/7952987A/settings.ini` (directory basename
/// MUST be `7952987A` so VIrage copies it to `<run>/data/7952987A/settings.ini`).
pub fn stage_title_settings_dir(
    pass_dir: &Path,
    preset: &FairBenchKit4Preset,
    fps_cap: u32,
) -> Result<(PathBuf, String, usize), String> {
    let target_dir = pass_dir.join("title-settings").join(TITLE_ID_DIR);
    fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
    let (ini_text, key_count) = render_title_settings_ini(preset, fps_cap);
    let sha = sha256_str(&ini_text);
    let ini_path = target_dir.join("settings.ini");
    fs::write(&ini_path, ini_text.as_bytes()).map_err(|e| e.to_string())?;
    Ok((target_dir, sha, key_count))
}

/// Build FairBench Kit 4 parity environment overrides + removals for all detected
/// prefixes while unlocking FPS (`*_FRAME_RATE=<cap>`, `*_VSYNC=0`) and NEVER
/// setting `*_NO_MODS=1` (so VIrage `--mods-dir` loads `virage.dll`).
pub fn flight_parity_env_vars(
    preset: &FairBenchKit4Preset,
    family: scene_runner::PortFamily,
    env_prefixes: &[String],
    fps_cap: u32,
) -> (Vec<(String, String)>, Vec<String>) {
    let cap_str = effective_fps_cap(fps_cap).to_string();
    let mut set_map: BTreeMap<String, String> = BTreeMap::new();
    let mut remove_set: BTreeSet<String> = BTreeSet::new();

    let family_uses_interval = matches!(
        family,
        scene_runner::PortFamily::Victory
            | scene_runner::PortFamily::Jaxe
            | scene_runner::PortFamily::Vesper
            | scene_runner::PortFamily::Unknown
    );

    for pfx in env_prefixes {
        for sw in &preset.switches {
            if sw.name == "FRAME_RATE" {
                continue;
            }
            let full = format!("{pfx}{}", sw.name);
            if sw.value.is_empty() {
                set_map.remove(&full);
                remove_set.insert(full);
            } else {
                remove_set.remove(&full);
                set_map.insert(full, sw.value.clone());
            }
        }

        for (suffix, val) in [
            ("RESOLUTION", preset.resolution.as_str()),
            ("DEVICE_TYPE", preset.device_type.as_str()),
            ("NVPROFILE", "0"),
            ("NZPROFILE", "0"),
            ("MFG_UNLOCKER", "0"),
            ("NO_MFG_UNLOCKER", "1"),
            ("RR", "0"),
            ("DRAW_SCALE", "1.0"),
            ("CROWD_DENSITY", "1.0"),
            ("TRAFFIC_DENSITY", "1.0"),
            ("FRAME_RATE", cap_str.as_str()),
            ("VSYNC", "0"),
        ] {
            let full = format!("{pfx}{suffix}");
            remove_set.remove(&full);
            set_map.insert(full, val.to_string());
        }

        // Never disable mods dir loading under VIrage.
        let no_mods = format!("{pfx}NO_MODS");
        set_map.remove(&no_mods);
        remove_set.insert(no_mods);

        if family_uses_interval
            || matches!(
                pfx.as_str(),
                "VICTORY_" | "KELVAROQ_" | "JAXE_" | "VESPER_" | "BOGDY_" | "VICTYX_" | "VIC_"
            )
        {
            for (suffix, val) in [
                ("FRAME_INTERVAL_MS", "0"),
                ("FRAME_INTERVAL_US", "1000"),
                ("TITLE_FPS", cap_str.as_str()),
            ] {
                let full = format!("{pfx}{suffix}");
                remove_set.remove(&full);
                set_map.insert(full, val.to_string());
            }
        }

        if pfx == "JAXE_" {
            for (k, v) in [
                ("JAXE_DISPLAY_MODE", preset.resolution.as_str()),
                ("JAXE_WINDOW_MODE", "windowed"),
                ("JAXE_UPSCALER", "6"),
                ("JAXE_FSR_4K", "0"),
                ("JAXE_FSR_PC", "0"),
                ("JAXE_FIDELITYFX_FRAMEGEN", "0"),
                ("JAXE_ALLOW_TEARING", "1"),
            ] {
                remove_set.remove(k);
                set_map.insert(k.to_string(), v.to_string());
            }
        }

        if pfx == "VESPER_" {
            for (k, v) in [
                ("VESPER_DISPLAY_MODE", preset.resolution.as_str()),
                ("VESPER_BORDERLESS", "0"),
                ("VESPER_UPSCALER", "off"),
                ("VESPER_FSR_4K", "0"),
                ("VESPER_PORT_RT", "1"),
                ("VESPER_FRAME_INTERVAL_MS", "0"),
                ("VESPER_TITLE_FPS", cap_str.as_str()),
            ] {
                remove_set.remove(k);
                set_map.insert(k.to_string(), v.to_string());
            }
        }
    }

    (
        set_map.into_iter().collect(),
        remove_set.into_iter().collect(),
    )
}

/// One-line human summary for UI preflight and logs.
pub fn preset_summary_line(profile_or_console: &str, fps_cap: u32) -> String {
    let cap = effective_fps_cap(fps_cap);
    match profile_or_console.trim().to_ascii_uppercase().as_str() {
        "X" | "SERIES-X" | "SERIES_X" | "SERIES X" => format!(
            "FairBench Kit 4 1:1 \u{00b7} Series X 3840x2160 \u{00b7} BVH high \u{00b7} Tex high \u{00b7} Upscaler/FG off \u{00b7} Shortcuts off \u{00b7} FPS unlocked {cap}"
        ),
        "BOTH" => format!(
            "FairBench Kit 4 1:1 \u{00b7} Series S (1080p, BVH low) + Series X (4K, BVH high) \u{00b7} Upscaler/FG off \u{00b7} FPS unlocked {cap}"
        ),
        _ => format!(
            "FairBench Kit 4 1:1 \u{00b7} Series S 1920x1080 \u{00b7} BVH low \u{00b7} Tex med \u{00b7} Upscaler/FG off \u{00b7} Shortcuts off \u{00b7} FPS unlocked {cap}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_s_and_x_presets_differ_on_console_parity_keys_and_include_aliases() {
        let s = kit4_preset("series-s").unwrap();
        let x = kit4_preset("series-x").unwrap();
        assert_eq!(s.resolution, "1920x1080");
        assert_eq!(x.resolution, "3840x2160");
        assert_eq!(s.device_type, "series_s");
        assert_eq!(x.device_type, "series_x");
        assert_eq!(s.rt_tier.get("bvh_quality").map(String::as_str), Some("low"));
        assert_eq!(x.rt_tier.get("bvh_quality").map(String::as_str), Some("high"));
        assert_eq!(s.switches.len(), 46);
        assert_eq!(x.switches.len(), 46);

        let diff_count = s
            .settings_ini
            .iter()
            .filter(|(k, v)| x.settings_ini.get(*k) != Some(*v))
            .count();
        assert_eq!(diff_count, 24, "expected 24 differing keys between Series S and X");

        let (s_ini, s_count) = render_title_settings_ini(s, 240);
        let (x_ini, x_count) = render_title_settings_ini(x, 240);
        assert_eq!(s_count, x_count);
        assert!(s_count >= 110, "expected >=110 INI keys, got {s_count}");
        assert!(s_ini.contains("[picture]") && s_ini.contains("[untested]"));
        assert!(!s_ini.contains("; console 30") && !s_ini.contains("; console 2"));
        assert!(!s_ini.contains('\0'));

        for (text, res, bvh, tex, shift, grass, veh, wep, bias) in [
            (&s_ini, "1920x1080", "low", "medium", "1", "0.8", "medium", "low", "-1.5"),
            (&x_ini, "3840x2160", "high", "high", "0", "1", "ultra", "medium", "0"),
        ] {
            assert!(text.contains(&format!("resolution = {res}")));
            assert!(text.contains(&format!("bvh_quality = {bvh}")));
            assert!(text.contains(&format!("texture_quality = {tex}")));
            assert!(text.contains(&format!("decoration_texture_shift = {shift}")));
            assert!(text.contains(&format!("decoration_resolution_shift = {shift}")));
            assert!(text.contains(&format!("grass_lod = {grass}")));
            assert!(text.contains(&format!("vehicle_texture_limit = {veh}")));
            assert!(text.contains(&format!("vehicle_max_texture_quality = {veh}")));
            assert!(text.contains(&format!("weapon_texture_limit = {wep}")));
            assert!(text.contains(&format!("weapon_max_texture_quality = {wep}")));
            assert!(text.contains(&format!("texture_level_bias = {bias}")));
            assert!(text.contains(&format!("manual_mip_bias = {bias}")));
            assert!(text.contains("frame_rate = 60"));
            assert!(text.contains("sync_interval = 1"));
            assert!(text.contains("upscaler = off"));
            assert!(text.contains("frame_generation = off"));
        }

        // Verify zero duplicate keys and presence of all 21 larp-game aliases.
        let mut seen = BTreeSet::new();
        for line in s_ini.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with([';', '[']) {
                continue;
            }
            let (k, _) = t.split_once('=').unwrap();
            assert!(seen.insert(k.trim().to_string()), "duplicate key {k}");
        }
        for (_, alias) in LARP_KEY_ALIASES {
            assert!(seen.contains(*alias), "missing larp-game alias {alias}");
        }
    }

    #[test]
    fn stage_title_settings_dir_uses_7952987a_basename_and_valid_sha256() {
        let tmp = tempfile::tempdir().unwrap();
        let preset = kit4_preset("series-s").unwrap();
        let (dir, sha, count) = stage_title_settings_dir(tmp.path(), preset, 240).unwrap();
        assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("7952987A"));
        assert!(dir.join("settings.ini").is_file());
        assert_eq!(sha.len(), 64);
        assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(count >= 110);
    }

    #[test]
    fn flight_parity_env_vars_sets_switches_unlocks_fps_and_never_disables_mods() {
        let s = kit4_preset("series-s").unwrap();
        let prefixes = vec!["LARP_".to_string()];
        let (set_vars, rem_vars) =
            flight_parity_env_vars(s, scene_runner::PortFamily::Vodka, &prefixes, 240);
        let map: BTreeMap<String, String> = set_vars.into_iter().collect();
        for (k, v) in [
            ("LARP_RESOLUTION", "1920x1080"),
            ("LARP_DEVICE_TYPE", "series_s"),
            ("LARP_UPSCALER", "off"),
            ("LARP_DLSS", "0"),
            ("LARP_FSR", "0"),
            ("LARP_FRAME_GENERATION", "0"),
            ("LARP_FRAMEGEN", "0"),
            ("LARP_REFLEX", "off"),
            ("LARP_TEXTURE_DETAIL", "full"),
            ("LARP_RT_FAST_BUILD", "off"),
            ("LARP_NV_FAST_FLOAT", "0"),
            ("LARP_F16_NATIVE", "0"),
            ("LARP_FP16", "0"),
            ("LARP_FAST_MATH", "0"),
            ("LARP_TAA_BYPASS", "0"),
            ("LARP_ASYNC_PIPELINES", "0"),
            ("LARP_LAZY_PIPELINES", "0"),
            ("LARP_TITLE_DEFAULTS", "0"),
            ("LARP_NVPROFILE", "0"),
            ("LARP_NZPROFILE", "0"),
            ("LARP_RR", "0"),
            ("LARP_FRAME_RATE", "240"),
            ("LARP_VSYNC", "0"),
            ("LARP_MFG_UNLOCKER", "0"),
            ("LARP_NO_MFG_UNLOCKER", "1"),
        ] {
            assert_eq!(map.get(k).map(String::as_str), Some(v), "key {k}");
        }
        assert!(!map.contains_key("LARP_NO_MODS"));
        assert!(rem_vars.iter().any(|k| k == "LARP_NO_MODS"));
        assert!(rem_vars.iter().any(|k| k == "LARP_LEAVE_OUT"));
        assert!(rem_vars.iter().any(|k| k == "LARP_SKIP_PIPELINES"));

        let x = kit4_preset("series-x").unwrap();
        let (jaxe_set, jaxe_rem) = flight_parity_env_vars(
            x,
            scene_runner::PortFamily::Jaxe,
            &["JAXE_".to_string()],
            240,
        );
        let jm: BTreeMap<String, String> = jaxe_set.into_iter().collect();
        assert_eq!(jm.get("JAXE_DISPLAY_MODE").map(String::as_str), Some("3840x2160"));
        assert_eq!(jm.get("JAXE_UPSCALER").map(String::as_str), Some("6"));
        assert_eq!(jm.get("JAXE_FSR_4K").map(String::as_str), Some("0"));
        assert_eq!(jm.get("JAXE_FSR_PC").map(String::as_str), Some("0"));
        assert_eq!(jm.get("JAXE_FIDELITYFX_FRAMEGEN").map(String::as_str), Some("0"));
        assert_eq!(jm.get("JAXE_ALLOW_TEARING").map(String::as_str), Some("1"));
        assert_eq!(jm.get("JAXE_FRAME_INTERVAL_MS").map(String::as_str), Some("0"));
        assert_eq!(jm.get("JAXE_FRAME_INTERVAL_US").map(String::as_str), Some("1000"));
        assert_eq!(jm.get("JAXE_TITLE_FPS").map(String::as_str), Some("240"));
        assert!(!jm.contains_key("JAXE_NO_MODS"));
        assert!(jaxe_rem.iter().any(|k| k == "JAXE_NO_MODS"));
    }
}
