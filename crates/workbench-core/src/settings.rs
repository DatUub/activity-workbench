// SPDX-License-Identifier: GPL-3.0-or-later
//! Persistent opt-in settings.
//!
//! All four opt-in switches default `false`. Portable layout: the
//! settings file and every other runtime artifact (`logs/`,
//! `drafts/`, `dirty/`, `failed_runs/`) live in the program folder —
//! the directory of the running executable, falling back to the
//! current working directory. `ACTIVITY_WORKBENCH_HOME` overrides
//! that base directory and `ACTIVITY_WORKBENCH_SETTINGS` overrides
//! the settings file path directly.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_API_BASE_URL: &str = "http://127.0.0.1:8765";

/// Idle-preflight defaults, mirroring `run_fairbench.ps1` in the FairBench
/// kit (`-IdlePreflight` on, `-MaxBackgroundCpuPct 15`,
/// `-MaxBackgroundGpuPct 20`, `-IdleTimeoutSec 120`).
pub const DEFAULT_IDLE_PREFLIGHT: bool = true;
pub const DEFAULT_MAX_BACKGROUND_CPU_PCT: f64 = 15.0;
pub const DEFAULT_MAX_BACKGROUND_GPU_PCT: f64 = 20.0;
pub const DEFAULT_IDLE_TIMEOUT_SEC: u32 = 120;

fn default_accent() -> String {
    "pink".into()
}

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
fn default_camera_first() -> bool {
    true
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
    #[serde(default)]
    pub game_exe: String,
    /// Same accent keys as the actiVIty website. Empty or unknown uses pink.
    #[serde(default = "default_accent")]
    pub accent: String,
    #[serde(default)]
    pub run_queue: Vec<crate::claims::RunSpec>,
    /// Explicit opt-in to acquiring pinned tools from GitHub and NuGet.
    #[serde(default)]
    pub download_tools: bool,
    #[serde(default = "default_camera_first")]
    pub camera_first: bool,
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
            game_exe: String::new(),
            accent: default_accent(),
            run_queue: Vec::new(),
            download_tools: false,
            camera_first: true,
            idle_preflight: DEFAULT_IDLE_PREFLIGHT,
            max_background_cpu_pct: DEFAULT_MAX_BACKGROUND_CPU_PCT,
            max_background_gpu_pct: DEFAULT_MAX_BACKGROUND_GPU_PCT,
            idle_timeout_sec: DEFAULT_IDLE_TIMEOUT_SEC,
        }
    }
}

impl Settings {
    pub fn tool_downloads_enabled(&self) -> bool {
        self.download_tools && self.transparency_accepted
    }

    /// Resolve the portable base directory (pure, for tests): a
    /// non-empty override (`ACTIVITY_WORKBENCH_HOME`) wins, then the
    /// executable directory, then `cwd` (the caller passes `"."` when
    /// no current directory is available).
    pub fn portable_base_dir(
        override_home: Option<&str>,
        exe_dir: Option<&Path>,
        cwd: &Path,
    ) -> PathBuf {
        if let Some(dir) = override_home {
            let dir = dir.trim();
            if !dir.is_empty() {
                return PathBuf::from(dir);
            }
        }
        if let Some(dir) = exe_dir {
            if !dir.as_os_str().is_empty() {
                return dir.to_path_buf();
            }
        }
        cwd.to_path_buf()
    }

    /// Resolve the settings file path (pure, for tests): a non-empty
    /// `ACTIVITY_WORKBENCH_SETTINGS` override wins, otherwise
    /// `<base_dir>/settings.json`.
    pub fn settings_path_with_overrides(
        settings_override: Option<&str>,
        base_dir: &Path,
    ) -> PathBuf {
        if let Some(path) = settings_override {
            let path = path.trim();
            if !path.is_empty() {
                return PathBuf::from(path);
            }
        }
        base_dir.join("settings.json")
    }

    /// Portable base directory for all Workbench runtime files
    /// (`settings.json`, `logs/`, `drafts/`, `dirty/`,
    /// `failed_runs/`): `$ACTIVITY_WORKBENCH_HOME` when set, else the
    /// directory of the running executable, else the current working
    /// directory (`"."` when that is unavailable too).
    pub fn app_data_dir() -> PathBuf {
        let override_home = std::env::var("ACTIVITY_WORKBENCH_HOME").ok();
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.to_path_buf()));
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self::portable_base_dir(override_home.as_deref(), exe_dir.as_deref(), &cwd)
    }

    /// Default settings path: `$ACTIVITY_WORKBENCH_SETTINGS` when set,
    /// otherwise `<portable base>/settings.json` (which honours
    /// `$ACTIVITY_WORKBENCH_HOME` through `app_data_dir`).
    pub fn default_path() -> PathBuf {
        let settings_override = std::env::var("ACTIVITY_WORKBENCH_SETTINGS").ok();
        Self::settings_path_with_overrides(settings_override.as_deref(), &Self::app_data_dir())
    }

    /// Explicit path override helper for tests.
    pub fn path_with_override(override_path: Option<PathBuf>) -> PathBuf {
        override_path.unwrap_or_else(Self::default_path)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_base_dir_prefers_override_then_exe_dir_then_cwd() {
        let exe_dir = Path::new("/opt/activity-workbench");
        let cwd = Path::new("/home/tester/work");
        assert_eq!(
            Settings::portable_base_dir(Some("/portable/home"), Some(exe_dir), cwd),
            PathBuf::from("/portable/home")
        );
        // Blank overrides are ignored.
        assert_eq!(
            Settings::portable_base_dir(Some("  "), Some(exe_dir), cwd),
            exe_dir.to_path_buf()
        );
        assert_eq!(
            Settings::portable_base_dir(None, Some(exe_dir), cwd),
            exe_dir.to_path_buf()
        );
        assert_eq!(
            Settings::portable_base_dir(None, None, cwd),
            cwd.to_path_buf()
        );
        assert_eq!(
            Settings::portable_base_dir(None, Some(Path::new("")), cwd),
            cwd.to_path_buf()
        );
        assert_eq!(
            Settings::portable_base_dir(None, None, Path::new(".")),
            PathBuf::from(".")
        );
    }

    #[test]
    fn settings_path_prefers_override_then_base_settings_json() {
        let base = Path::new("/opt/activity-workbench");
        assert_eq!(
            Settings::settings_path_with_overrides(Some("/tmp/tester/settings.json"), base),
            PathBuf::from("/tmp/tester/settings.json")
        );
        assert_eq!(
            Settings::settings_path_with_overrides(Some("  "), base),
            base.join("settings.json")
        );
        assert_eq!(
            Settings::settings_path_with_overrides(None, base),
            base.join("settings.json")
        );
    }

    #[test]
    fn portable_runtime_layout_lives_under_the_base_dir() {
        // A temp dir stands in for the program folder: every runtime
        // artifact joins directly under the base, with no config-dir
        // nesting in between.
        let tmp = tempfile::tempdir().unwrap();
        let base = Settings::portable_base_dir(tmp.path().to_str(), None, Path::new("/elsewhere"));
        assert_eq!(base, tmp.path().to_path_buf());
        assert_eq!(
            base.join("settings.json"),
            tmp.path().join("settings.json")
        );
        assert_eq!(
            base.join("logs").join("workbench.log"),
            tmp.path().join("logs").join("workbench.log")
        );
        assert_eq!(
            base.join("logs").join("workbench.latest.log"),
            tmp.path().join("logs").join("workbench.latest.log")
        );
        assert_eq!(base.join("dirty"), tmp.path().join("dirty"));
        assert_eq!(base.join("failed_runs"), tmp.path().join("failed_runs"));
        assert_eq!(base.join("drafts"), tmp.path().join("drafts"));
    }

    #[test]
    fn tool_downloads_enabled_works_without_discord_connect() {
        let mut s = Settings::default();
        assert!(!s.tool_downloads_enabled());

        s.download_tools = true;
        assert!(!s.tool_downloads_enabled());

        s.transparency_accepted = true;
        assert!(!s.connect_activity);
        assert!(s.token.is_none());
        assert!(s.tool_downloads_enabled());
    }
}
