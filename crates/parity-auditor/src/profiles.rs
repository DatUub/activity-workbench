// SPDX-License-Identifier: GPL-3.0-or-later
//! Canonical Series S (1080p) and Series X (4K) console-parity profiles.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsoleParityProfile {
    SeriesS1080p,
    SeriesX4k,
}

impl ConsoleParityProfile {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SeriesS1080p => "series_s_1080p",
            Self::SeriesX4k => "series_x_4k",
        }
    }

    pub fn from_console(raw: &str) -> Self {
        let low = raw.trim().to_ascii_lowercase();
        if low == "x" || low.contains("series-x") || low.contains("series x") || low.contains("4k") {
            Self::SeriesX4k
        } else {
            Self::SeriesS1080p
        }
    }

    pub fn expected_settings(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        match self {
            Self::SeriesS1080p => {
                m.insert("output".to_string(), "1920x1080".to_string());
                m.insert("base_profile".to_string(), "Series S".to_string());
            }
            Self::SeriesX4k => {
                m.insert("output".to_string(), "3840x2160".to_string());
                m.insert("base_profile".to_string(), "Series X".to_string());
            }
        }
        m.insert("upscaler".to_string(), "off".to_string());
        m.insert("frame_generation".to_string(), "off".to_string());
        m.insert("rt_enabled".to_string(), "on".to_string());
        m
    }
}
