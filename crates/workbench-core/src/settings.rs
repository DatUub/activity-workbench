//! Persistent opt-in settings.
//!
//! All four opt-in switches default `false`. Location:
//! `%APPDATA%\activity-workbench\settings.json` on Windows,
//! `~/.config/activity-workbench/settings.json` on Linux(xdg config).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_API_BASE_URL: &str = "http://127.0.0.1:8765";

/// Idle-preflight defaults, mirroring `run_fairbench.ps1` in the FairBench
/// kit (`-IdlePreflight` on, `-MaxBackgroundCpuPct 15`,
/// `-MaxBackgroundGpuPct 20`, `-IdleTimeoutSec 120`).
pub const DEFAULT_IDLE_PREFLIGHT: bool = true;
pub const DEFAULT_MAX_BACKGROUND_CPU_PCT: f64 = 15.0;
pub const DEFAULT_MAX_BACKGROUND_GPU_PCT: f64 = 20.0;
pub const DEFAULT_IDLE_TIMEOUT_SEC: u32 = 120;

fn default_api_base_url() -> String {
    DEFAULT_API_BASE_URL.to_string()
}
fn default_device_label() -> String {
    "activity-workbench".to_string()
}
fn default_idle_preflight() -> bool {
    DEFAULT_IDLE_PREFLIGHT
}
fn default_max_background_cpu_pct() -> f64 {
    DEFAULT_MAX_BACKGROUND_CPU_PCT
}
fn default_max_background_gpu_pct() -> f64 {
    DEFAULT_MAX_BACKGROUND_GPU_PCT
}
fn default_idle_timeout_sec() -> u32 {
    DEFAULT_IDLE_TIMEOUT_SEC
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub connect_activity: bool,
    #[serde(default)]
    pub send_screenshots: bool,
    #[serde(default)]
    pub auto_send_runs: bool,
    #[serde(default)]
    pub check_github_updates: bool,
    #[serde(default = "default_api_base_url")]
    pub api_base_url: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub discord_id: Option<String>,
    #[serde(default)]
    pub transparency_accepted: bool,
    #[serde(default = "default_device_label")]
    pub device_label: String,
    /// Optional override for the FairBench kit folder (UI Advanced picker).
    #[serde(default)]
    pub kit_path_override: Option<String>,
    /// Idle preflight before a FairBench launch (default on, kit script
    /// `-IdlePreflight`; off passes `-NoIdlePreflight`).
    #[serde(default = "default_idle_preflight")]
    pub idle_preflight: bool,
    /// Background CPU limit (percent) for the idle preflight samples.
    #[serde(default = "default_max_background_cpu_pct")]
    pub max_background_cpu_pct: f64,
    /// Background GPU limit (percent) for the idle preflight samples.
    #[serde(default = "default_max_background_gpu_pct")]
    pub max_background_gpu_pct: f64,
    /// Idle-preflight wait budget in seconds before proceeding anyway.
    #[serde(default = "default_idle_timeout_sec")]
    pub idle_timeout_sec: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            connect_activity: false,
            send_screenshots: false,
            auto_send_runs: false,
            check_github_updates: false,
            api_base_url: default_api_base_url(),
            token: None,
            discord_id: None,
            transparency_accepted: false,
            device_label: default_device_label(),
            kit_path_override: None,
            idle_preflight: DEFAULT_IDLE_PREFLIGHT,
            max_background_cpu_pct: DEFAULT_MAX_BACKGROUND_CPU_PCT,
            max_background_gpu_pct: DEFAULT_MAX_BACKGROUND_GPU_PCT,
            idle_timeout_sec: DEFAULT_IDLE_TIMEOUT_SEC,
        }
    }
}

impl Settings {
    /// Default settings path. Honours `ACTIVITY_WORKBENCH_SETTINGS` override
    /// (used by tests and the CLI sandbox), otherwise the platform config dir.
    pub fn default_path() -> PathBuf {
        if let Ok(p) = std::env::var("ACTIVITY_WORKBENCH_SETTINGS") {
            if !p.trim().is_empty() {
                return PathBuf::from(p);
            }
        }
        if let Some(home) = std::env::var_os("ACTIVITY_WORKBENCH_HOME") {
            return PathBuf::from(home).join("settings.json");
        }
        let base = dirs::config_dir().unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
        });
        base.join("activity-workbench").join("settings.json")
    }

    /// Explicit path override helper for tests.
    pub fn path_with_override(override_path: Option<PathBuf>) -> PathBuf {
        override_path.unwrap_or_else(Self::default_path)
    }

    pub fn app_data_dir() -> PathBuf {
        if let Ok(p) = std::env::var("ACTIVITY_WORKBENCH_HOME") {
            if !p.trim().is_empty() {
                return PathBuf::from(p);
            }
        }
        if let Some(settings_path) = std::env::var_os("ACTIVITY_WORKBENCH_SETTINGS") {
            if let Some(parent) = PathBuf::from(settings_path).parent().map(|p| p.to_path_buf()) {
                return parent;
            }
        }
        let base = dirs::config_dir().unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
        });
        base.join("activity-workbench")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        Self::load_from_with_warning(path).0
    }

    /// Load with a warning surfaced when the file exists but is corrupt, so
    /// callers can tell the user instead of silently wiping stored tokens
    /// with defaults. The corrupt file is left untouched until an explicit
    /// save. A missing file yields defaults with no warning.
    pub fn load_from_with_warning(path: &std::path::Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Self>(&text) {
                Ok(s) => (s, None),
                Err(e) => (
                    Self::default(),
                    Some(format!(
                        "settings.json at {} is corrupt ({e}); loaded defaults without overwriting it. Re-pair if needed.",
                        path.display()
                    )),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(format!("could not read settings at {} ({e}); loaded defaults.", path.display())),
            ),
        }
    }

    pub fn load_with_warning() -> (Self, Option<String>) {
        Self::load_from_with_warning(&Self::default_path())
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::default_path())
    }

    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Atomic save: write a sibling temp file, then rename over the
        // destination so a crash mid-write cannot truncate settings.
        let tmp_path = {
            let mut os = path.as_os_str().to_owned();
            os.push(format!(".tmp-{}", std::process::id()));
            PathBuf::from(os)
        };
        std::fs::write(&tmp_path, &text)?;
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => Ok(()),
            Err(first) => {
                // Windows rename should replace, but fall back to
                // remove-then-rename once before giving up.
                let _ = std::fs::remove_file(path);
                std::fs::rename(&tmp_path, path).map_err(|_| first)
            }
        }
    }

    pub fn base_url_trimmed(&self) -> String {
        self.api_base_url.trim().trim_end_matches('/').to_string()
    }
}
