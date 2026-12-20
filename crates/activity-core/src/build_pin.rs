// SPDX-License-Identifier: GPL-3.0-or-later
//! XSEmu-style build pin fields as a small library type.
//!
//! A `BuildPin` records, for one claimed build, the runtime name, the
//! download URL, the expected SHA-256, the actual SHA-256 once fetched,
//! and the save migration state. This is a type and validation helper
//! only. Launch refusal on mismatch belongs to the caller.

use crate::mod_manifest::{is_valid_sha256_hex, normalize_sha256_hex};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

pub const MAX_BUILD_PIN_RUNTIME_CHARS: usize = 128;

/// Whether saves needed migration for a pinned build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveMigrationState {
    NotRequired,
    Pending,
    Migrated,
    Failed,
    #[default]
    Unknown,
}

impl SaveMigrationState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotRequired => "not_required",
            Self::Pending => "pending",
            Self::Migrated => "migrated",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }
}

impl FromStr for SaveMigrationState {
    type Err = BuildPinError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim().to_ascii_lowercase().as_str() {
            "not_required" | "not-required" | "none" => Ok(Self::NotRequired),
            "pending" => Ok(Self::Pending),
            "migrated" => Ok(Self::Migrated),
            "failed" => Ok(Self::Failed),
            "unknown" => Ok(Self::Unknown),
            other => Err(BuildPinError::InvalidSaveMigrationState(other.to_string())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildPinError {
    MissingRuntime,
    InvalidRuntime(String),
    InvalidDownloadUrl(String),
    InvalidExpectedSha256(String),
    InvalidActualSha256(String),
    MissingActualSha256,
    HashMismatch { expected: String, actual: String },
    InvalidSaveMigrationState(String),
}

impl std::fmt::Display for BuildPinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingRuntime => write!(f, "build pin missing runtime name"),
            Self::InvalidRuntime(v) => write!(f, "build pin invalid runtime name: {v:?}"),
            Self::InvalidDownloadUrl(v) => {
                write!(f, "build pin download_url must be http(s): {v:?}")
            }
            Self::InvalidExpectedSha256(v) => {
                write!(f, "build pin expected_sha256 must be 64 hex chars: {v:?}")
            }
            Self::InvalidActualSha256(v) => {
                write!(f, "build pin actual_sha256 must be 64 hex chars: {v:?}")
            }
            Self::MissingActualSha256 => write!(f, "build pin has no actual_sha256 yet"),
            Self::HashMismatch { expected, actual } => {
                write!(
                    f,
                    "build pin sha256 mismatch: expected {expected}, actual {actual}"
                )
            }
            Self::InvalidSaveMigrationState(v) => {
                write!(f, "build pin invalid save migration state: {v:?}")
            }
        }
    }
}

impl std::error::Error for BuildPinError {}

/// True when `url` starts with `http://` or `https://`, has a non-empty
/// host part, and holds no whitespace or control chars.
pub fn is_valid_http_url(url: &str) -> bool {
    let url = url.trim();
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    match rest {
        Some(rest) => {
            let host = rest.split('/').next().unwrap_or("");
            !host.is_empty() && host.chars().all(|c| !c.is_control())
        }
        None => false,
    }
}

/// One pinned build: runtime name, download URL, expected and actual
/// SHA-256, and save migration state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildPin {
    pub runtime: String,
    pub download_url: String,
    pub expected_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    #[serde(default)]
    pub save_migration_state: SaveMigrationState,
}

impl BuildPin {
    pub fn new(
        runtime: impl Into<String>,
        download_url: impl Into<String>,
        expected_sha256: impl Into<String>,
        actual_sha256: Option<String>,
        save_migration_state: SaveMigrationState,
    ) -> Self {
        Self {
            runtime: runtime.into(),
            download_url: download_url.into(),
            expected_sha256: expected_sha256.into(),
            actual_sha256,
            save_migration_state,
        }
    }

    /// Validate field shapes. The actual hash may still be absent when
    /// the pin is declared before a download happens.
    pub fn validate(&self) -> Result<(), BuildPinError> {
        let runtime = self.runtime.trim();
        if runtime.is_empty() {
            return Err(BuildPinError::MissingRuntime);
        }
        if runtime.chars().count() > MAX_BUILD_PIN_RUNTIME_CHARS
            || runtime.chars().any(|c| c.is_control())
        {
            return Err(BuildPinError::InvalidRuntime(self.runtime.clone()));
        }
        if !is_valid_http_url(&self.download_url) {
            return Err(BuildPinError::InvalidDownloadUrl(self.download_url.clone()));
        }
        if !is_valid_sha256_hex(&self.expected_sha256) {
            return Err(BuildPinError::InvalidExpectedSha256(
                self.expected_sha256.clone(),
            ));
        }
        if let Some(actual) = self.actual_sha256.as_deref() {
            if !actual.trim().is_empty() && !is_valid_sha256_hex(actual) {
                return Err(BuildPinError::InvalidActualSha256(actual.to_string()));
            }
        }
        Ok(())
    }

    /// Refuse when the actual hash is absent or differs from expected.
    pub fn check_expected_vs_actual(&self) -> Result<(), BuildPinError> {
        self.validate()?;
        let Some(actual_raw) = self
            .actual_sha256
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(BuildPinError::MissingActualSha256);
        };
        let expected = normalize_sha256_hex(&self.expected_sha256)
            .expect("validate above guarantees the expected shape");
        let actual =
            normalize_sha256_hex(actual_raw).expect("validate above guarantees the actual shape");
        if expected == actual {
            Ok(())
        } else {
            Err(BuildPinError::HashMismatch { expected, actual })
        }
    }

    /// True only when the pin is well-formed and the hashes agree.
    pub fn is_verified(&self) -> bool {
        self.check_expected_vs_actual().is_ok()
    }
}
