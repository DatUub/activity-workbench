// SPDX-License-Identifier: GPL-3.0-or-later
//! Deterministic multi-PC scoring engine for actiVIty builds.
//!
//! Pure Rust port of `activity-bot/scoring.py`. Zero randomness anywhere; uses
//! `BTreeMap` and `BTreeSet` exclusively and sorts observations identically so
//! repeated runs and shuffled inputs produce bit-identical output.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const F_CAP: f64 = 62.0;
pub const F_SAT: f64 = 55.0;
pub const F_SAT_FREECAM: f64 = 240.0;
pub const HUBER_DELTA: f64 = 0.18;
pub const NEAR_CAP_FPS: f64 = 54.0;
pub const NEAR_CAP_FPS_FREECAM: f64 = 230.0;
pub const NEAR_CAP_WEIGHT: f64 = 0.35;
pub const SATURATED_ONLY_FPS: f64 = 53.0;
pub const SATURATED_ONLY_FPS_FREECAM: f64 = 225.0;

pub fn is_unlocked_kit(kit_standard: &str) -> bool {
    let lower = kit_standard.trim().to_ascii_lowercase();
    lower.contains("virage-freecam") || lower.contains("virage_freecam") || lower.contains("freecam")
}
pub const ANCHOR_DEFAULT: &str = "NVIDIA RTX 5050 Laptop 8 GB";
pub const VENDOR_ASYMMETRY_LOG: f64 = 0.37;
pub const SHRINK_LAMBDA: f64 = 2.0;
pub const CALIBRATION_MIN_OVERLAP: usize = 3;
pub const CALIBRATION_MAX_MEDIAN_REL_ERR: f64 = 0.25;

pub const W_PERFORMANCE: f64 = 0.325;
pub const W_PACING: f64 = 0.125;
pub const W_STABILITY: f64 = 0.275;
pub const W_GRAPHICS: f64 = 0.275;

const HIGH_TOKENS: &[&str] = &[
    "5090", "5080", "5070 TI", "4090", "4080", "9070 XT", "3080", "3090", "7900", "7700 XT",
    "6800 XT", "6950", "6900",
];
const LOW_TOKENS: &[&str] = &[
    "5050", "5060", "3060", "B580", "890M", "3050", "1650", "1660", "RX 6400", "RX 6500",
    "INTEGRATED", "UHD", "IRIS XE", "VEGA",
];
const MID_TOKENS: &[&str] = &[
    "4070", "5070", "7800 XT", "4060", "4050", "2060", "2070", "RX 7600", "RX 5700", "RX 6600",
    "ARC A750", "ARC A770",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformGroup {
    SatLog,
    Ceiling,
    Log,
}

impl TransformGroup {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "ceiling" | "excess" | "excess_time" | "excess-time" | "excess_time_ceiling"
            | "excess-time-ceiling" => Self::Ceiling,
            "log" | "log_linear" | "log-linear" | "plain_log" | "ln" => Self::Log,
            _ => Self::SatLog,
        }
    }

    pub fn default_prior(self, tier: &str) -> f64 {
        match self {
            Self::Ceiling => match tier {
                "Low" => 0.45,
                "Mid" => 0.0,
                "High" => -1.10,
                _ => 0.0,
            },
            Self::SatLog | Self::Log => match tier {
                "Low" => 0.0,
                "Mid" => 0.55,
                "High" => 0.80,
                _ => 0.0,
            },
        }
    }
}

pub fn finite(v: f64) -> Option<f64> {
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

fn exp_clamped(y: f64) -> Option<f64> {
    if y.is_nan() {
        return None;
    }
    let clamped = y.clamp(-25.0, 25.0);
    finite(clamped.exp())
}

fn median(mut vals: Vec<f64>) -> Option<f64> {
    vals.retain(|v| v.is_finite());
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(f64::total_cmp);
    let n = vals.len();
    if n % 2 == 1 {
        Some(vals[n / 2])
    } else {
        Some(0.5 * (vals[n / 2 - 1] + vals[n / 2]))
    }
}

fn weighted_mean(pairs: &[(f64, f64)]) -> Option<f64> {
    let mut total_w = 0.0;
    let mut total = 0.0;
    for &(v, w) in pairs {
        if !v.is_finite() || !w.is_finite() || w <= 0.0 {
            continue;
        }
        total += v * w;
        total_w += w;
    }
    if total_w <= 0.0 || !total_w.is_finite() {
        return None;
    }
    finite(total / total_w)
}

fn weighted_median(pairs: &[(f64, f64)]) -> Option<f64> {
    let mut items: Vec<(f64, f64)> = pairs
        .iter()
        .copied()
        .filter(|&(v, w)| v.is_finite() && w.is_finite() && w > 0.0)
        .collect();
    if items.is_empty() {
        return None;
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let total: f64 = items.iter().map(|&(_, w)| w).sum();
    if total <= 0.0 || !total.is_finite() {
        return None;
    }
    let mut acc = 0.0;
    for &(v, w) in &items {
        acc += w;
        if acc >= total / 2.0 {
            return Some(v);
        }
    }
    Some(items[items.len() - 1].0)
}

pub fn canonical_console(value: Option<&str>) -> String {
    let Some(raw) = value else {
        return "Xbox Series S".to_string();
    };
    let text = raw.trim().to_ascii_lowercase().replace('_', "-");
    if text.contains("series-x") || matches!(text.as_str(), "sx" | "series x" | "xbox series x") {
        return "Xbox Series X".to_string();
    }
    if text.contains("series-s") || matches!(text.as_str(), "ss" | "series s" | "xbox series s") {
        return "Xbox Series S".to_string();
    }
    if text.contains("series x") {
        return "Xbox Series X".to_string();
    }
    raw.trim().to_string()
}

pub fn canonical_rig(raw: Option<&str>) -> String {
    static PAREN_RE: OnceLock<Regex> = OnceLock::new();
    static REPLS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let Some(raw) = raw else {
        return "Unknown GPU".to_string();
    };
    let paren_re = PAREN_RE.get_or_init(|| Regex::new(r"\([^)]*\)").expect("regex"));
    let stripped = paren_re.replace_all(raw, " ");
    let mut text = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    let repls = REPLS.get_or_init(|| {
        [
            (r"(?i)\bnvidia\b", "NVIDIA"),
            (r"(?i)\bgeforce\b", "GeForce"),
            (r"(?i)\bquadro\b", "Quadro"),
            (r"(?i)\btitan\b", "Titan"),
            (r"(?i)\bamd\b", "AMD"),
            (r"(?i)\bradeon\b", "Radeon"),
            (r"(?i)\brdna\b", "RDNA"),
            (r"(?i)\bvega\b", "Vega"),
            (r"(?i)\bintel\b", "Intel"),
            (r"(?i)\barc\b", "Arc"),
            (r"(?i)\brtx\b", "RTX"),
            (r"(?i)\bgtx\b", "GTX"),
            (r"(?i)\brx\b", "RX"),
            (r"(?i)\bgpu\b", "GPU"),
            (r"(?i)\bti\b", "Ti"),
            (r"(?i)\bxt\b", "XT"),
            (r"(?i)\bgb\b", "GB"),
        ]
        .into_iter()
        .map(|(p, r)| (Regex::new(p).expect("regex"), r))
        .collect()
    });
    for (re, rep) in repls {
        text = re.replace_all(&text, *rep).into_owned();
    }
    text
}

pub fn rig_vendor(rig_id: &str) -> &'static str {
    static RX_WORD: OnceLock<Regex> = OnceLock::new();
    static ARC_MODEL: OnceLock<Regex> = OnceLock::new();
    let text = rig_id.to_ascii_lowercase();
    // Token set mirrors `hardware::infer_gpu_vendor` (which reports these
    // as "geforce"); scoring keeps its historic "nvidia" vocabulary.
    if text.contains("nvidia")
        || text.contains("rtx")
        || text.contains("gtx")
        || text.contains("geforce")
        || text.contains("quadro")
        || text.contains("titan")
    {
        return "nvidia";
    }
    let rx_re = RX_WORD.get_or_init(|| Regex::new(r"\brx(?:\b|\d)").expect("regex"));
    if text.contains("amd")
        || text.contains("radeon")
        || text.contains("rdna")
        || text.contains("vega")
        || rx_re.is_match(&text)
    {
        return "amd";
    }
    if text.contains("intel") || text.contains("arc") {
        return "intel";
    }
    // Bare Arc model numbers ("B580", "A770") with no brand token, matching
    // `hardware::infer_gpu_vendor`. NVIDIA/AMD checks above run first, so
    // e.g. "RTX A5000" (four digits, and NVIDIA) is unaffected.
    let arc_model_re = ARC_MODEL.get_or_init(|| Regex::new(r"\b[ab]\d{3}\b").expect("regex"));
    if arc_model_re.is_match(&text) {
        return "intel";
    }
    "other"
}

pub fn rig_tier(rig_id: &str) -> &'static str {
    let text = rig_id.to_ascii_uppercase();
    for tok in HIGH_TOKENS {
        if text.contains(tok) {
            return "High";
        }
    }
    for tok in LOW_TOKENS {
        if text.contains(tok) {
            return "Low";
        }
    }
    for tok in MID_TOKENS {
        if text.contains(tok) {
            return "Mid";
        }
    }
    "Unknown"
}

pub fn version_era_from_title(title: Option<&str>) -> String {
    static VER_RE: OnceLock<Regex> = OnceLock::new();
    let Some(title) = title else {
        return "unknown".to_string();
    };
    if title.is_empty() {
        return "unknown".to_string();
    }
    let re = VER_RE.get_or_init(|| {
        Regex::new(r"(?i)v?(\d+\.\d+(?:\.\d+)?(?:-[a-z0-9.]+)?)").expect("regex")
    });
    re.captures(title)
        .map(|c| c[1].to_ascii_lowercase())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn version_sort_key(era: &str) -> (u8, [u64; 4], String) {
    let text = era.to_ascii_lowercase();
    if text.is_empty() || text == "unknown" {
        return (0, [0, 0, 0, 0], String::new());
    }
    let (core, pre) = match text.split_once('-') {
        Some((c, p)) => (c, p.to_string()),
        None => (text.as_str(), String::new()),
    };
    let mut nums = [0u64; 4];
    for (i, part) in core.split('.').take(4).enumerate() {
        if let Ok(n) = part.parse::<u64>() {
            nums[i] = n;
        }
    }
    (1, nums, pre)
}

pub fn kit_standard_from(texts: &[&str], old_result: bool) -> &'static str {
    if old_result {
        return "oldtest";
    }
    let joined = texts.join(" ").to_ascii_lowercase();
    if is_unlocked_kit(&joined) {
        "virage-freecam-2pass"
    } else if joined.contains("fair") {
        "fairbench"
    } else {
        "legacy"
    }
}

pub fn y_ceiling(fps: f64, f_cap: f64) -> Option<f64> {
    if !fps.is_finite() || fps <= 0.0 || !f_cap.is_finite() || f_cap <= 0.0 {
        return None;
    }
    let excess = 1000.0 / fps - 1000.0 / f_cap;
    finite(excess.max(0.5).ln())
}

pub fn fps_from_y_ceiling(y: f64, f_cap: f64) -> Option<f64> {
    if !f_cap.is_finite() || f_cap <= 0.0 || y.is_nan() {
        return None;
    }
    let clamped = y.min(25.0);
    finite(1000.0 / (1000.0 / f_cap + clamped.exp()))
}

pub fn y_log(fps: f64) -> Option<f64> {
    if !fps.is_finite() || fps <= 0.0 {
        return None;
    }
    finite(fps.ln())
}

pub fn fps_from_y_log(y: f64) -> Option<f64> {
    exp_clamped(y)
}

pub fn y_sat_log(fps: f64, f_sat: f64) -> Option<f64> {
    if !f_sat.is_finite() || f_sat <= 0.0 || fps.is_nan() || fps <= 0.0 {
        return None;
    }
    if fps.is_infinite() {
        return finite(f_sat.ln());
    }
    finite(fps.clamp(0.2, f_sat).ln())
}

pub fn fps_from_y_sat_log(y: f64) -> Option<f64> {
    exp_clamped(y)
}

pub fn transform_y(fps: f64, transform: &str, f_cap: f64, f_sat: f64) -> Option<f64> {
    match TransformGroup::from_name(transform) {
        TransformGroup::Log => y_log(fps),
        TransformGroup::Ceiling => y_ceiling(fps, f_cap),
        TransformGroup::SatLog => y_sat_log(fps, f_sat),
    }
}

pub fn inverse_transform(y: f64, transform: &str, f_cap: f64, f_sat: f64) -> Option<f64> {
    let _ = f_sat;
    match TransformGroup::from_name(transform) {
        TransformGroup::Log => fps_from_y_log(y),
        TransformGroup::Ceiling => fps_from_y_ceiling(y, f_cap),
        TransformGroup::SatLog => fps_from_y_sat_log(y),
    }
}

pub fn huber_weight(residual: f64, delta: f64) -> f64 {
    if !residual.is_finite() {
        return 0.0;
    }
    let d = if delta.is_finite() && delta > 0.0 {
        delta
    } else {
        HUBER_DELTA
    };
    let a = residual.abs();
    if a <= d {
        1.0
    } else {
        d / a
    }
}

pub fn saturation_weight(fps: Option<f64>) -> f64 {
    match fps {
        Some(v) if !v.is_nan() && v >= NEAR_CAP_FPS => NEAR_CAP_WEIGHT,
        _ => 1.0,
    }
}

pub fn saturation_weight_for_kit(fps: Option<f64>, kit_standard: &str) -> f64 {
    let threshold = if is_unlocked_kit(kit_standard) {
        NEAR_CAP_FPS_FREECAM
    } else {
        NEAR_CAP_FPS
    };
    match fps {
        Some(v) if !v.is_nan() && v >= threshold => NEAR_CAP_WEIGHT,
        _ => 1.0,
    }
}

pub fn cpu_weight(gpu_util_avg_pct: Option<f64>) -> (f64, bool) {
    let Some(util) = gpu_util_avg_pct.and_then(finite) else {
        return (1.0, false);
    };
    if util >= 65.0 {
        return (1.0, false);
    }
    if util <= 30.0 {
        return (0.25, true);
    }
    (0.25 + 0.75 * (util - 30.0) / 35.0, true)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub build_id: String,
    pub version_era: String,
    pub console_profile: String,
    pub kit_standard: String,
    pub rig: String,
    pub gpu_raw: String,
    pub vendor: String,
    pub tier: String,
    pub fps: f64,
    pub gpu_util_avg_pct: Option<f64>,
    pub cpu_bound: bool,
    pub base_weight: f64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub cpu: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub recorded_at: Option<String>,
    #[serde(default)]
    pub y: f64,
}

impl Observation {
    pub fn make(
        build_id: impl Into<String>,
        fps: f64,
        gpu: &str,
        console_profile: &str,
        version_era: Option<&str>,
        title: Option<&str>,
        kit_standard: &str,
        gpu_util_avg_pct: Option<f64>,
    ) -> Self {
        let rig = canonical_rig(Some(gpu));
        let era = version_era
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| version_era_from_title(title));
        let util = gpu_util_avg_pct.and_then(finite);
        let (base_weight, cpu_bound) = cpu_weight(util);
        Self {
            build_id: build_id.into(),
            version_era: era,
            console_profile: canonical_console(Some(console_profile)),
            kit_standard: kit_standard.to_string(),
            vendor: rig_vendor(&rig).to_string(),
            tier: rig_tier(&rig).to_string(),
            rig,
            gpu_raw: gpu.to_string(),
            fps,
            gpu_util_avg_pct: util,
            cpu_bound,
            base_weight,
            source: String::new(),
            cpu: None,
            title: title.map(ToOwned::to_owned),
            recorded_at: None,
            y: 0.0,
        }
    }
}

pub type StratumKey = (String, String, String, String);
pub type StratumFamily = (String, String, String);

pub fn stratum_key(obs: &Observation) -> StratumKey {
    (
        obs.build_id.clone(),
        obs.version_era.clone(),
        obs.console_profile.clone(),
        obs.kit_standard.clone(),
    )
}

pub fn stratum_family(obs: &Observation) -> StratumFamily {
    (
        obs.build_id.clone(),
        obs.version_era.clone(),
        obs.kit_standard.clone(),
    )
}

fn cmp_opt_num(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a.and_then(finite), b.and_then(finite)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => x.total_cmp(&y),
    }
}

fn cmp_obs(a: &Observation, b: &Observation) -> Ordering {
    a.build_id
        .cmp(&b.build_id)
        .then_with(|| a.version_era.cmp(&b.version_era))
        .then_with(|| a.console_profile.cmp(&b.console_profile))
        .then_with(|| a.kit_standard.cmp(&b.kit_standard))
        .then_with(|| a.rig.cmp(&b.rig))
        .then_with(|| cmp_opt_num(Some(a.fps), Some(b.fps)))
        .then_with(|| cmp_opt_num(a.gpu_util_avg_pct, b.gpu_util_avg_pct))
        .then_with(|| cmp_opt_num(Some(a.base_weight), Some(b.base_weight)))
        .then_with(|| (a.cpu_bound as u8).cmp(&(b.cpu_bound as u8)))
}

fn obs_weight(obs: &Observation, residual: f64, huber_delta: f64) -> f64 {
    if !obs.base_weight.is_finite() || obs.base_weight <= 0.0 {
        return 0.0;
    }
    obs.base_weight * huber_weight(residual, huber_delta) * saturation_weight_for_kit(Some(obs.fps), &obs.kit_standard)
}

pub fn normalize_observations(
    observations: &[Observation],
    transform: &str,
    f_cap: f64,
    f_sat: f64,
) -> Vec<Observation> {
    let mut out = Vec::new();
    for raw in observations {
        if !raw.fps.is_finite() || raw.fps <= 0.0 {
            continue;
        }
        let mut obs = raw.clone();
        obs.console_profile = canonical_console(Some(&obs.console_profile));
        obs.gpu_util_avg_pct = obs.gpu_util_avg_pct.and_then(finite);
        let (calc_w, cpu_bound) = cpu_weight(obs.gpu_util_avg_pct);
        obs.base_weight = if obs.base_weight.is_finite() && obs.base_weight > 0.0 {
            obs.base_weight
        } else {
            calc_w
        };
        obs.cpu_bound = cpu_bound;
        let (eff_cap, eff_sat) = if is_unlocked_kit(&obs.kit_standard) {
            (f_cap.max(F_SAT_FREECAM + 10.0), f_sat.max(F_SAT_FREECAM))
        } else {
            (f_cap, f_sat)
        };
        let Some(y) = transform_y(obs.fps, transform, eff_cap, eff_sat).and_then(finite) else {
            continue;
        };
        obs.y = y;
        out.push(obs);
    }
    out.sort_by(cmp_obs);
    out
}

pub fn estimate_gamma(observations: &[Observation]) -> (Option<f64>, Vec<f64>) {
    let mut families: BTreeMap<(StratumFamily, String), (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    for obs in observations {
        if !obs.y.is_finite() {
            continue;
        }
        if obs.console_profile != "Xbox Series S" && obs.console_profile != "Xbox Series X" {
            continue;
        }
        let entry = families
            .entry((stratum_family(obs), obs.rig.clone()))
            .or_default();
        if obs.console_profile == "Xbox Series S" {
            entry.0.push(obs.y);
        } else {
            entry.1.push(obs.y);
        }
    }
    let mut diffs = Vec::new();
    for (_key, (ss, sx)) in families {
        if !ss.is_empty() && !sx.is_empty() {
            if let (Some(mx), Some(ms)) = (median(sx), median(ss)) {
                let d = mx - ms;
                if d.is_finite() {
                    diffs.push(d);
                }
            }
        }
    }
    if diffs.is_empty() {
        return (None, Vec::new());
    }
    let gamma = median(diffs.clone());
    (gamma, diffs)
}

fn connected_to_anchor(observations: &[Observation], anchor_rig: &str) -> BTreeSet<String> {
    let mut rigs_by_stratum: BTreeMap<StratumKey, BTreeSet<String>> = BTreeMap::new();
    for obs in observations {
        rigs_by_stratum
            .entry(stratum_key(obs))
            .or_default()
            .insert(obs.rig.clone());
    }
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for rigs in rigs_by_stratum.values() {
        for r in rigs {
            adj.entry(r.clone()).or_default().extend(rigs.iter().cloned());
        }
    }
    let mut seen = BTreeSet::new();
    seen.insert(anchor_rig.to_string());
    let mut stack = vec![anchor_rig.to_string()];
    while let Some(curr) = stack.pop() {
        if let Some(nbrs) = adj.get(&curr) {
            for nxt in nbrs {
                if seen.insert(nxt.clone()) {
                    stack.push(nxt.clone());
                }
            }
        }
    }
    seen
}

/// Conservative vendor blend: when `|y_nv - y_amd| > threshold`, weight the
/// slower vendor at 65% in transformed space.
pub fn blend_vendor_estimates(
    nvidia_fps: Option<f64>,
    amd_fps: Option<f64>,
    transform: &str,
    f_cap: f64,
    threshold: f64,
    f_sat: f64,
) -> (Option<f64>, bool, Option<f64>) {
    let clean = |v: Option<f64>| v.and_then(|x| if x.is_finite() && x > 0.0 { Some(x) } else { None });
    let nv = clean(nvidia_fps);
    let amd = clean(amd_fps);
    match (nv, amd) {
        (None, None) => return (None, false, None),
        (None, Some(a)) => return (Some(a), false, None),
        (Some(n), None) => return (Some(n), false, None),
        (Some(n), Some(a)) => {
            let y_nv = transform_y(n, transform, f_cap, f_sat).and_then(finite);
            let y_amd = transform_y(a, transform, f_cap, f_sat).and_then(finite);
            let (yn, ya) = match (y_nv, y_amd) {
                (Some(xn), Some(xa)) => (xn, xa),
                (Some(_), None) => return (Some(n), false, None),
                (None, Some(_)) => return (Some(a), false, None),
                (None, None) => return (None, false, None),
            };
            let diff = (yn - ya).abs();
            if !diff.is_finite() {
                return (None, false, None);
            }
            let thresh = if threshold.is_finite() && threshold >= 0.0 {
                threshold
            } else {
                VENDOR_ASYMMETRY_LOG
            };
            let asymmetric = diff > thresh;
            if !asymmetric {
                let y_blend = 0.5 * (yn + ya);
                let blended = inverse_transform(y_blend, transform, f_cap, f_sat)
                    .or_else(|| exp_clamped(0.5 * (n.ln() + a.ln())));
                return (blended, false, Some(diff));
            }
            let (y_slow, y_fast) = if TransformGroup::from_name(transform) == TransformGroup::Ceiling {
                (yn.max(ya), yn.min(ya))
            } else {
                (yn.min(ya), yn.max(ya))
            };
            let y_blend = 0.65 * y_slow + 0.35 * y_fast;
            let blended = inverse_transform(y_blend, transform, f_cap, f_sat)
                .unwrap_or(if (yn - y_slow).abs() < f64::EPSILON { n } else { a });
            (Some(blended), true, Some(diff))
        }
    }
}

fn irls_fit(
    observations: &[&Observation],
    anchor_rig: &str,
    gamma: Option<f64>,
    huber_delta: f64,
    max_iter: usize,
    tol: f64,
) -> (BTreeMap<String, f64>, BTreeMap<StratumKey, f64>) {
    let hd = if huber_delta.is_finite() && huber_delta > 0.0 {
        huber_delta
    } else {
        HUBER_DELTA
    };
    let obs: Vec<&Observation> = observations.iter().copied().filter(|o| o.y.is_finite()).collect();
    let mut by_stratum: BTreeMap<StratumKey, Vec<&Observation>> = BTreeMap::new();
    let mut by_rig: BTreeMap<String, Vec<&Observation>> = BTreeMap::new();
    let mut alpha: BTreeMap<String, f64> = BTreeMap::new();
    alpha.insert(anchor_rig.to_string(), 0.0);

    for o in &obs {
        by_stratum.entry(stratum_key(o)).or_default().push(o);
        by_rig.entry(o.rig.clone()).or_default().push(o);
        alpha.entry(o.rig.clone()).or_insert(0.0);
    }

    let offset = |o: &Observation, alpha_map: &BTreeMap<String, f64>| -> f64 {
        let extra = match gamma {
            Some(g) if o.console_profile == "Xbox Series X" => g,
            _ => 0.0,
        };
        alpha_map.get(&o.rig).copied().unwrap_or(0.0) + extra
    };

    let mut beta: BTreeMap<StratumKey, f64> = BTreeMap::new();
    for (s, list) in &by_stratum {
        beta.insert(
            s.clone(),
            median(list.iter().map(|o| o.y).collect()).unwrap_or(0.0),
        );
    }

    let rig_keys: Vec<String> = alpha.keys().cloned().collect();
    for _ in 0..max_iter {
        let mut max_change = 0.0f64;
        for (s, list) in &by_stratum {
            let b_curr = beta[s];
            let mut num = 0.0;
            let mut den = 0.0;
            for o in list {
                let off = offset(o, &alpha);
                let resid = o.y - b_curr - off;
                let w = obs_weight(o, resid, hd);
                num += w * (o.y - off);
                den += w;
            }
            if den > 0.0 && num.is_finite() && den.is_finite() {
                let next = num / den;
                if next.is_finite() {
                    max_change = max_change.max((next - b_curr).abs());
                    beta.insert(s.clone(), next);
                }
            }
        }
        for rig in &rig_keys {
            if rig == anchor_rig {
                continue;
            }
            let Some(list) = by_rig.get(rig) else {
                continue;
            };
            let a_curr = alpha[rig];
            let mut num = 0.0;
            let mut den = 0.0;
            for o in list {
                let extra = match gamma {
                    Some(g) if o.console_profile == "Xbox Series X" => g,
                    _ => 0.0,
                };
                let b_s = beta[&stratum_key(o)];
                let resid = o.y - b_s - a_curr - extra;
                let w = obs_weight(o, resid, hd);
                num += w * (o.y - b_s - extra);
                den += w;
            }
            if den > 0.0 && num.is_finite() && den.is_finite() {
                let next = num / den;
                if next.is_finite() {
                    max_change = max_change.max((next - a_curr).abs());
                    alpha.insert(rig.clone(), next);
                }
            }
        }
        alpha.insert(anchor_rig.to_string(), 0.0);
        if max_change < tol {
            break;
        }
    }
    (alpha, beta)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitConfig {
    pub anchor_rig: String,
    pub transform: String,
    pub f_cap: f64,
    pub f_sat: f64,
    pub huber_delta: f64,
    pub shrink_lambda: f64,
    pub kits: Vec<String>,
    pub max_iter: usize,
    pub tol: f64,
}

impl Default for FitConfig {
    fn default() -> Self {
        Self {
            anchor_rig: ANCHOR_DEFAULT.to_string(),
            transform: "sat_log".to_string(),
            f_cap: F_CAP,
            f_sat: F_SAT,
            huber_delta: HUBER_DELTA,
            shrink_lambda: SHRINK_LAMBDA,
            kits: vec!["fairbench".to_string(), "virage-freecam-2pass".to_string()],
            max_iter: 200,
            tol: 1e-10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigFitInfo {
    pub vendor: String,
    pub tier: String,
    pub alpha_mle: Option<f64>,
    pub alpha_prior: f64,
    pub alpha_final: f64,
    pub multiplier_vs_anchor: Option<f64>,
    pub n_obs: usize,
    pub weight_sum: f64,
    pub n_overlap: usize,
    pub median_rel_err: Option<f64>,
    pub calibrated: bool,
    pub anchored_component: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StratumFitInfo {
    pub beta: Option<f64>,
    pub ref_fps_pooled: Option<f64>,
    pub ref_fps_blended: Option<f64>,
    pub nvidia_ref_fps: Option<f64>,
    pub amd_ref_fps: Option<f64>,
    pub intel_ref_fps: Option<f64>,
    pub other_ref_fps: Option<f64>,
    pub vendor_asymmetric: bool,
    pub vendor_log_diff: Option<f64>,
    pub n_obs: usize,
    pub n_non_anchor_obs: usize,
    pub rigs: Vec<String>,
    pub has_anchor_run: bool,
    pub saturated_only: bool,
    pub provisional: bool,
    pub cpu_bound: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FittedModel {
    pub anchor_rig: String,
    pub transform: String,
    pub transform_group: TransformGroup,
    pub f_cap: f64,
    pub f_sat: f64,
    pub huber_delta: f64,
    pub shrink_lambda: f64,
    pub kits: Vec<String>,
    pub gamma: Option<f64>,
    pub gamma_diffs: Vec<f64>,
    pub sx_excluded: usize,
    pub n_observations_used: usize,
    pub n_observations_total: usize,
    pub asymmetric_strata_loo: Vec<StratumKey>,
    pub n_pass2_excluded_obs: usize,
    pub rigs: BTreeMap<String, RigFitInfo>,
    pub alphas: BTreeMap<String, f64>,
    pub tier_priors: BTreeMap<String, f64>,
    pub strata: BTreeMap<StratumKey, StratumFitInfo>,
}

pub fn fit_model(observations: &[Observation], cfg: &FitConfig) -> FittedModel {
    let hd = if cfg.huber_delta.is_finite() && cfg.huber_delta > 0.0 {
        cfg.huber_delta
    } else {
        HUBER_DELTA
    };
    let shrink = if cfg.shrink_lambda.is_finite() && cfg.shrink_lambda >= 0.0 {
        cfg.shrink_lambda
    } else {
        SHRINK_LAMBDA
    };
    let anchor = canonical_rig(Some(&cfg.anchor_rig));
    let group = TransformGroup::from_name(&cfg.transform);
    let obs_all = normalize_observations(observations, &cfg.transform, cfg.f_cap, cfg.f_sat);
    let obs: Vec<Observation> = obs_all
        .iter()
        .filter(|o| cfg.kits.contains(&o.kit_standard))
        .cloned()
        .collect();
    let (gamma, gamma_diffs) = estimate_gamma(&obs);
    let gamma = gamma.and_then(finite);

    let mut usable = Vec::new();
    let mut sx_excluded = 0usize;
    for o in obs {
        if o.console_profile == "Xbox Series X" && gamma.is_none() {
            sx_excluded += 1;
            continue;
        }
        usable.push(o);
    }

    let anchored_rigs = connected_to_anchor(&usable, &anchor);
    let anchored_obs: Vec<&Observation> = usable
        .iter()
        .filter(|o| anchored_rigs.contains(&o.rig))
        .collect();

    let gamma_extra = |o: &Observation| -> f64 {
        match gamma {
            Some(g) if o.console_profile == "Xbox Series X" => g,
            _ => 0.0,
        }
    };

    // Leave-one-stratum-out vendor-asymmetry detection.
    let mut strata_obs: BTreeMap<StratumKey, Vec<&Observation>> = BTreeMap::new();
    for &o in &anchored_obs {
        strata_obs.entry(stratum_key(o)).or_default().push(o);
    }
    let mut asymmetric_strata: BTreeSet<StratumKey> = BTreeSet::new();
    for (skey, s_list) in &strata_obs {
        let has_nv = s_list.iter().any(|o| o.vendor == "nvidia");
        let has_amd = s_list.iter().any(|o| o.vendor == "amd");
        if !(has_nv && has_amd) {
            continue;
        }
        let train: Vec<&Observation> = anchored_obs
            .iter()
            .copied()
            .filter(|o| stratum_key(o) != *skey)
            .collect();
        if train.is_empty() {
            continue;
        }
        let (alpha_loo, _) = irls_fit(&train, &anchor, gamma, hd, cfg.max_iter, cfg.tol);
        let loo_alpha = |rig: &str| -> f64 {
            if let Some(&v) = alpha_loo.get(rig) {
                if v.is_finite() {
                    return v;
                }
            }
            let target_tier = rig_tier(rig);
            let tier_vals: Vec<f64> = alpha_loo
                .iter()
                .filter(|(r, _)| rig_tier(r) == target_tier)
                .map(|(_, &a)| a)
                .collect();
            if let Some(m) = median(tier_vals) {
                return m;
            }
            median(alpha_loo.values().copied().collect()).unwrap_or(0.0)
        };

        let mut vendor_betas: BTreeMap<&str, f64> = BTreeMap::new();
        for vendor in ["nvidia", "amd"] {
            let pairs: Vec<(f64, f64)> = s_list
                .iter()
                .filter(|o| o.vendor == vendor)
                .map(|o| {
                    (
                        o.y - loo_alpha(&o.rig) - gamma_extra(o),
                        o.base_weight * saturation_weight_for_kit(Some(o.fps), &o.kit_standard),
                    )
                })
                .collect();
            if let Some(b) = weighted_mean(&pairs) {
                vendor_betas.insert(vendor, b);
            }
        }
        if let (Some(&bn), Some(&ba)) = (vendor_betas.get("nvidia"), vendor_betas.get("amd")) {
            if (bn - ba).abs() > VENDOR_ASYMMETRY_LOG {
                asymmetric_strata.insert(skey.clone());
            }
        }
    }

    let fit_obs: Vec<&Observation> = anchored_obs
        .iter()
        .copied()
        .filter(|o| !asymmetric_strata.contains(&stratum_key(o)))
        .collect();
    let n_pass2_excluded = anchored_obs.len() - fit_obs.len();

    let (alpha_mle, beta_mle) = if fit_obs.is_empty() {
        (BTreeMap::new(), BTreeMap::new())
    } else {
        irls_fit(&fit_obs, &anchor, gamma, hd, cfg.max_iter, cfg.tol)
    };

    // Informative weight from multi-rig strata only.
    let mut informative: BTreeMap<String, f64> = BTreeMap::new();
    if !fit_obs.is_empty() {
        let mut rigs_per_stratum: BTreeMap<StratumKey, BTreeSet<String>> = BTreeMap::new();
        for &o in &fit_obs {
            rigs_per_stratum
                .entry(stratum_key(o))
                .or_default()
                .insert(o.rig.clone());
        }
        for &o in &fit_obs {
            let sk = stratum_key(o);
            if rigs_per_stratum.get(&sk).map_or(0, BTreeSet::len) < 2 {
                continue;
            }
            if let (Some(&a), Some(&b)) = (alpha_mle.get(&o.rig), beta_mle.get(&sk)) {
                let resid = o.y - b - a - gamma_extra(o);
                *informative.entry(o.rig.clone()).or_insert(0.0) += obs_weight(o, resid, hd);
            }
        }
    }

    // Direct anchor overlap per rig.
    let mut strata_with_anchor: BTreeMap<StratumKey, Vec<&Observation>> = BTreeMap::new();
    let mut rigs_seen: BTreeSet<String> = BTreeSet::new();
    rigs_seen.insert(anchor.clone());
    for o in &usable {
        rigs_seen.insert(o.rig.clone());
        if o.rig == anchor {
            strata_with_anchor
                .entry(stratum_key(o))
                .or_default()
                .push(o);
        }
    }

    let mut overlap: BTreeMap<String, (usize, Option<f64>)> = BTreeMap::new();
    for rig in &rigs_seen {
        if rig == &anchor {
            overlap.insert(rig.clone(), (0, Some(0.0)));
            continue;
        }
        let Some(&alpha_r) = alpha_mle.get(rig).filter(|v| v.is_finite()) else {
            overlap.insert(rig.clone(), (0, None));
            continue;
        };
        let mut n_overlap = 0usize;
        let mut errs = Vec::new();
        for (skey, anchor_list) in &strata_with_anchor {
            if asymmetric_strata.contains(skey) {
                continue;
            }
            let rig_obs: Vec<&Observation> = usable
                .iter()
                .filter(|o| stratum_key(o) == *skey && &o.rig == rig)
                .collect();
            if rig_obs.is_empty() {
                continue;
            }
            n_overlap += 1;
            let Some(beta_s) = median(anchor_list.iter().map(|o| o.y - gamma_extra(o)).collect())
            else {
                continue;
            };
            let pred = inverse_transform(beta_s + alpha_r, &cfg.transform, cfg.f_cap, cfg.f_sat);
            let obs_fps = median(rig_obs.iter().map(|o| o.fps).collect());
            if let (Some(p), Some(ofps)) = (pred, obs_fps) {
                if ofps > 0.0 {
                    let err = (p - ofps).abs() / ofps;
                    if err.is_finite() {
                        errs.push(err);
                    }
                }
            }
        }
        overlap.insert(rig.clone(), (n_overlap, median(errs)));
    }

    // First pass rig info (priors computed next).
    let mut pre_rigs: BTreeMap<String, (usize, f64, usize, Option<f64>, bool, Option<f64>)> =
        BTreeMap::new();
    for rig in &rigs_seen {
        let (n_overlap, med_err) = overlap.get(rig).copied().unwrap_or((0, None));
        let n_obs = usable.iter().filter(|o| &o.rig == rig).count();
        let weight_sum = if rig == &anchor {
            n_obs as f64
        } else {
            informative.get(rig).copied().unwrap_or(0.0)
        };
        let is_anchored = anchored_rigs.contains(rig);
        let calibrated = if rig == &anchor {
            true
        } else if !is_anchored {
            false
        } else {
            n_overlap >= CALIBRATION_MIN_OVERLAP
                && med_err.map_or(false, |e| e <= CALIBRATION_MAX_MEDIAN_REL_ERR)
        };
        let a_mle = if rig == &anchor {
            Some(0.0)
        } else if is_anchored {
            alpha_mle.get(rig).copied().and_then(finite)
        } else {
            None
        };
        pre_rigs.insert(
            rig.clone(),
            (n_obs, weight_sum, n_overlap, med_err, calibrated, a_mle),
        );
    }

    let mut tier_priors: BTreeMap<String, f64> = BTreeMap::new();
    for tier in ["Low", "Mid", "High", "Unknown"] {
        let vals: Vec<f64> = pre_rigs
            .iter()
            .filter(|(r, (_, _, _, _, cal, a))| *cal && rig_tier(r) == tier && a.is_some())
            .filter_map(|(_, (_, _, _, _, _, a))| *a)
            .collect();
        let prior = median(vals).unwrap_or_else(|| group.default_prior(tier));
        tier_priors.insert(tier.to_string(), prior);
    }

    let calibrated_alphas: Vec<f64> = pre_rigs
        .values()
        .filter(|(_, _, _, _, cal, _)| *cal)
        .filter_map(|(_, _, _, _, _, a)| *a)
        .collect();
    let global_prior =
        median(calibrated_alphas).unwrap_or_else(|| group.default_prior("Unknown"));

    let mut rigs: BTreeMap<String, RigFitInfo> = BTreeMap::new();
    let mut alpha_final: BTreeMap<String, f64> = BTreeMap::new();
    for (rig, (n_obs, weight_sum, n_overlap, med_err, calibrated, a_mle)) in pre_rigs {
        let tier = rig_tier(&rig).to_string();
        let prior = tier_priors
            .get(&tier)
            .copied()
            .and_then(finite)
            .unwrap_or(global_prior);
        let a_final = if rig == anchor {
            0.0
        } else if let Some(mle) = a_mle {
            if weight_sum > 0.0 && weight_sum.is_finite() {
                finite((weight_sum * mle + shrink * prior) / (weight_sum + shrink)).unwrap_or(prior)
            } else {
                prior
            }
        } else {
            prior
        };
        alpha_final.insert(rig.clone(), a_final);
        rigs.insert(
            rig.clone(),
            RigFitInfo {
                vendor: rig_vendor(&rig).to_string(),
                tier,
                alpha_mle: a_mle,
                alpha_prior: prior,
                alpha_final: a_final,
                multiplier_vs_anchor: exp_clamped(a_final),
                n_obs,
                weight_sum,
                n_overlap,
                median_rel_err: med_err,
                calibrated,
                anchored_component: anchored_rigs.contains(&rig),
            },
        );
    }

    let beta_from = |obs_list: &[&Observation]| -> Option<f64> {
        let pairs: Vec<(f64, f64)> = obs_list
            .iter()
            .filter_map(|o| {
                let a = alpha_final.get(&o.rig).copied().and_then(finite)?;
                let extra = gamma_extra(o);
                let resid = match beta_mle.get(&stratum_key(o)).copied().and_then(finite) {
                    Some(b) => o.y - b - a - extra,
                    None => o.y - a - extra,
                };
                let h = huber_weight(resid, hd);
                Some((
                    o.y - a - extra,
                    o.base_weight * h * saturation_weight_for_kit(Some(o.fps), &o.kit_standard),
                ))
            })
            .collect();
        weighted_mean(&pairs)
    };

    let mut all_strata: BTreeMap<StratumKey, Vec<&Observation>> = BTreeMap::new();
    for o in &usable {
        all_strata.entry(stratum_key(o)).or_default().push(o);
    }

    let mut strata: BTreeMap<StratumKey, StratumFitInfo> = BTreeMap::new();
    for (skey, s_obs) in all_strata {
        let beta = beta_from(&s_obs).and_then(finite);
        let pooled =
            beta.and_then(|b| inverse_transform(b, &cfg.transform, cfg.f_cap, cfg.f_sat));
        let mut vendor_fps: BTreeMap<&str, f64> = BTreeMap::new();
        for vendor in ["nvidia", "amd", "intel", "other"] {
            let v_obs: Vec<&Observation> =
                s_obs.iter().copied().filter(|o| o.vendor == vendor).collect();
            if v_obs.is_empty() {
                continue;
            }
            if let Some(b) = beta_from(&v_obs) {
                if let Some(v) = inverse_transform(b, &cfg.transform, cfg.f_cap, cfg.f_sat) {
                    vendor_fps.insert(vendor, v);
                }
            }
        }
        let (blended_opt, asymmetric, log_diff) = blend_vendor_estimates(
            vendor_fps.get("nvidia").copied(),
            vendor_fps.get("amd").copied(),
            &cfg.transform,
            cfg.f_cap,
            VENDOR_ASYMMETRY_LOG,
            cfg.f_sat,
        );
        let blended = blended_opt.or(pooled);
        let has_anchor = s_obs.iter().any(|o| o.rig == anchor);
        let has_calibrated = has_anchor
            || s_obs
                .iter()
                .any(|o| rigs.get(&o.rig).map_or(false, |r| r.calibrated));
        let non_anchor: Vec<&&Observation> = s_obs.iter().filter(|o| o.rig != anchor).collect();
        let sat_threshold = if is_unlocked_kit(&skey.3) {
            SATURATED_ONLY_FPS_FREECAM
        } else {
            SATURATED_ONLY_FPS
        };
        let saturated_only = !has_anchor
            && !non_anchor.is_empty()
            && non_anchor.iter().all(|o| o.fps >= sat_threshold);
        let mut rig_list: BTreeSet<String> = BTreeSet::new();
        for o in &s_obs {
            rig_list.insert(o.rig.clone());
        }
        let cpu_bound = s_obs.iter().any(|o| o.cpu_bound);
        strata.insert(
            skey,
            StratumFitInfo {
                beta,
                ref_fps_pooled: pooled,
                ref_fps_blended: blended,
                nvidia_ref_fps: vendor_fps.get("nvidia").copied(),
                amd_ref_fps: vendor_fps.get("amd").copied(),
                intel_ref_fps: vendor_fps.get("intel").copied(),
                other_ref_fps: vendor_fps.get("other").copied(),
                vendor_asymmetric: asymmetric,
                vendor_log_diff: log_diff,
                n_obs: s_obs.len(),
                n_non_anchor_obs: non_anchor.len(),
                rigs: rig_list.into_iter().collect(),
                has_anchor_run: has_anchor,
                saturated_only,
                provisional: !has_calibrated || saturated_only,
                cpu_bound,
            },
        );
    }

    FittedModel {
        anchor_rig: anchor,
        transform: cfg.transform.clone(),
        transform_group: group,
        f_cap: cfg.f_cap,
        f_sat: cfg.f_sat,
        huber_delta: hd,
        shrink_lambda: shrink,
        kits: cfg.kits.clone(),
        gamma,
        gamma_diffs,
        sx_excluded,
        n_observations_used: usable.len(),
        n_observations_total: obs_all.len(),
        asymmetric_strata_loo: asymmetric_strata.into_iter().collect(),
        n_pass2_excluded_obs: n_pass2_excluded,
        rigs,
        alphas: alpha_final,
        tier_priors,
        strata,
    }
}

pub fn beta_from_observations(observations: &[Observation], model: &FittedModel) -> Option<f64> {
    let obs_all = normalize_observations(observations, &model.transform, model.f_cap, model.f_sat);
    let pairs: Vec<(f64, f64)> = obs_all
        .iter()
        .filter_map(|o| {
            let a = model.alphas.get(&o.rig).copied().and_then(finite)?;
            if o.console_profile == "Xbox Series X" && model.gamma.is_none() {
                return None;
            }
            let extra = match model.gamma {
                Some(g) if o.console_profile == "Xbox Series X" => g,
                _ => 0.0,
            };
            Some((
                o.y - a - extra,
                o.base_weight * saturation_weight_for_kit(Some(o.fps), &o.kit_standard),
            ))
        })
        .collect();
    weighted_median(&pairs)
}

pub fn predict_ref_fps_from_model(
    model: &FittedModel,
    target_observations: &[Observation],
) -> Option<f64> {
    let beta = beta_from_observations(target_observations, model)?;
    inverse_transform(beta, &model.transform, model.f_cap, model.f_sat)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NaiveModel {
    pub anchor_rig: String,
    pub ss_factors: BTreeMap<String, f64>,
    pub sx_factors: BTreeMap<String, f64>,
    pub ss_counts: BTreeMap<String, usize>,
    pub sx_counts: BTreeMap<String, usize>,
}

pub fn fit_naive(observations: &[Observation], anchor_rig: &str, kits: &[&str]) -> NaiveModel {
    let anchor = canonical_rig(Some(anchor_rig));
    let obs = normalize_observations(observations, "sat_log", F_CAP, F_SAT);
    let mut families: BTreeMap<StratumFamily, Vec<&Observation>> = BTreeMap::new();
    for o in &obs {
        if kits.contains(&o.kit_standard.as_str()) {
            families.entry(stratum_family(o)).or_default().push(o);
        }
    }
    let mut ss_ratios: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut sx_ratios: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for members in families.values() {
        let anchor_ss: Vec<f64> = members
            .iter()
            .filter(|o| o.rig == anchor && o.console_profile == "Xbox Series S")
            .map(|o| o.fps)
            .collect();
        let Some(anchor_fps) = median(anchor_ss).filter(|&v| v > 0.0) else {
            continue;
        };
        let mut by_rc: BTreeMap<(String, String), Vec<f64>> = BTreeMap::new();
        for o in members {
            if o.rig == anchor {
                continue;
            }
            by_rc
                .entry((o.rig.clone(), o.console_profile.clone()))
                .or_default()
                .push(o.fps);
        }
        for ((rig, console), fps_list) in by_rc {
            if let Some(rig_fps) = median(fps_list).filter(|&v| v > 0.0) {
                if let Some(ratio) = finite(anchor_fps / rig_fps) {
                    if console == "Xbox Series S" {
                        ss_ratios.entry(rig).or_default().push(ratio);
                    } else {
                        sx_ratios.entry(rig).or_default().push(ratio);
                    }
                }
            }
        }
    }
    let ss_counts = ss_ratios.iter().map(|(k, v)| (k.clone(), v.len())).collect();
    let sx_counts = sx_ratios.iter().map(|(k, v)| (k.clone(), v.len())).collect();
    let ss_factors = ss_ratios
        .into_iter()
        .filter_map(|(k, v)| median(v).map(|m| (k, m)))
        .collect();
    let sx_factors = sx_ratios
        .into_iter()
        .filter_map(|(k, v)| median(v).map(|m| (k, m)))
        .collect();
    NaiveModel {
        anchor_rig: anchor,
        ss_factors,
        sx_factors,
        ss_counts,
        sx_counts,
    }
}

pub fn predict_ref_fps_naive(
    train_observations: &[Observation],
    target_observations: &[Observation],
    anchor_rig: &str,
    kits: &[&str],
) -> Option<f64> {
    let model = fit_naive(train_observations, anchor_rig, kits);
    let mut preds = Vec::new();
    for o in normalize_observations(target_observations, "sat_log", F_CAP, F_SAT) {
        if o.rig == model.anchor_rig {
            if o.console_profile == "Xbox Series S" {
                preds.push(o.fps);
            }
            continue;
        }
        let table = if o.console_profile == "Xbox Series S" {
            &model.ss_factors
        } else {
            &model.sx_factors
        };
        if let Some(&factor) = table.get(&o.rig) {
            if let Some(pred) = finite(o.fps * factor) {
                preds.push(pred);
            }
        }
    }
    median(preds)
}

pub fn performance_component(ref_ss_fps: Option<f64>) -> Option<f64> {
    let fps = ref_ss_fps?;
    if fps.is_nan() {
        return None;
    }
    if fps >= 30.0 {
        return Some(100.0);
    }
    if fps <= 0.0 {
        return Some(0.0);
    }
    Some(fps / 30.0 * 100.0)
}

fn gate_failed(gates: Option<&BTreeMap<String, String>>, key: &str) -> bool {
    gates
        .and_then(|g| g.get(key))
        .map_or(false, |v| v.trim().eq_ignore_ascii_case("fail"))
}

pub fn graphics_component(
    graphics_base: Option<f64>,
    gates: Option<&BTreeMap<String, String>>,
    gates_already_applied: bool,
) -> Option<f64> {
    let base = graphics_base?;
    if base.is_nan() {
        return None;
    }
    let mut penalty = 0.0;
    if !gates_already_applied {
        if gate_failed(gates, "g1") {
            penalty += 3.0;
        }
        if gate_failed(gates, "g2") {
            penalty += 3.0;
        }
    }
    if base == f64::INFINITY {
        return Some(100.0);
    }
    if base == f64::NEG_INFINITY {
        return Some(0.0);
    }
    Some((base - penalty).clamp(0.0, 100.0))
}

fn clamp_score_part(v: Option<f64>) -> Option<f64> {
    let num = v?;
    if num.is_nan() {
        return None;
    }
    if num == f64::INFINITY {
        return Some(100.0);
    }
    if num == f64::NEG_INFINITY {
        return Some(0.0);
    }
    Some(num.clamp(0.0, 100.0))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompositeScore {
    pub performance: Option<f64>,
    pub pacing: Option<f64>,
    pub stability: Option<f64>,
    pub graphics: Option<f64>,
    pub coverage: f64,
    pub exact: Option<f64>,
    pub value: Option<u32>,
}

pub fn compute_composite_score(
    ref_ss_fps: Option<f64>,
    pacing: Option<f64>,
    stability: Option<f64>,
    graphics: Option<f64>,
    gates: Option<&BTreeMap<String, String>>,
    gates_already_applied: bool,
) -> CompositeScore {
    let perf = clamp_score_part(performance_component(ref_ss_fps));
    let pac = clamp_score_part(pacing);
    let stab = clamp_score_part(stability);
    let gfx = clamp_score_part(graphics_component(graphics, gates, gates_already_applied));

    let items = [
        (perf, W_PERFORMANCE),
        (pac, W_PACING),
        (stab, W_STABILITY),
        (gfx, W_GRAPHICS),
    ];
    let mut coverage = 0.0;
    let mut weighted_sum = 0.0;
    for (part, w) in items {
        if let Some(p) = part {
            coverage += w;
            weighted_sum += p * w;
        }
    }
    let (exact, value) = if coverage > 0.0 {
        match finite(weighted_sum / coverage) {
            Some(ex) => {
                let ex = ex.clamp(0.0, 100.0);
                let val = (ex + 0.5).floor().clamp(0.0, 100.0) as u32;
                (Some(ex), Some(val))
            }
            None => (None, None),
        }
    } else {
        (None, None)
    };
    CompositeScore {
        performance: perf,
        pacing: pac,
        stability: stab,
        graphics: gfx,
        coverage,
        exact,
        value,
    }
}

pub fn assign_ranks(entries: &[(&str, Option<f64>)]) -> BTreeMap<String, usize> {
    let mut ordered: Vec<(&str, Option<f64>)> = entries.to_vec();
    ordered.sort_by(|a, b| match (a.1.and_then(finite), b.1.and_then(finite)) {
        (Some(x), Some(y)) => y.total_cmp(&x).then_with(|| a.0.cmp(b.0)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.0.cmp(b.0),
    });
    ordered
        .into_iter()
        .enumerate()
        .map(|(i, (id, _))| (id.to_string(), i + 1))
        .collect()
}

pub fn spearman_rho(pairs: &[(f64, f64)]) -> Option<f64> {
    if pairs.len() < 2 {
        return None;
    }
    if pairs.iter().any(|&(x, y)| !x.is_finite() || !y.is_finite()) {
        return None;
    }
    let n = pairs.len() as f64;
    let mx = pairs.iter().map(|&(x, _)| x).sum::<f64>() / n;
    let my = pairs.iter().map(|&(_, y)| y).sum::<f64>() / n;
    let num: f64 = pairs.iter().map(|&(x, y)| (x - mx) * (y - my)).sum();
    let den_x: f64 = pairs.iter().map(|&(x, _)| (x - mx) * (x - mx)).sum();
    let den_y: f64 = pairs.iter().map(|&(_, y)| (y - my) * (y - my)).sum();
    if den_x <= 0.0 || den_y <= 0.0 || !num.is_finite() || !den_x.is_finite() || !den_y.is_finite()
    {
        return None;
    }
    finite(num / (den_x * den_y).sqrt())
}

#[cfg(test)]
mod tests {
    // NOTE on vocabulary: `hardware`/`coverage` call the three GPU families
    // "geforce" / "radeon" / "arc" (and "" for unknown). Scoring's historic
    // vocabulary, relied on by `fit_model` strata (`nvidia_ref_fps`,
    // `amd_ref_fps`, `intel_ref_fps`, `other_ref_fps`), is "nvidia" / "amd" /
    // "intel" / "other". These tests assert the scoring vocabulary: inputs
    // of the GeForce family must classify as "nvidia", Radeon as "amd", and
    // Arc as "intel".
    use super::*;

    fn obs(build: &str, rig: &str, fps: f64) -> Observation {
        Observation::make(
            build,
            fps,
            rig,
            "Xbox Series S",
            Some("unknown"),
            None,
            "fairbench",
            None,
        )
    }

    fn fps_at(beta: f64, alpha: f64) -> f64 {
        fps_from_y_sat_log(beta + alpha).unwrap()
    }

    fn skey(build: &str, console: &str) -> StratumKey {
        (
            build.to_string(),
            "unknown".to_string(),
            console.to_string(),
            "fairbench".to_string(),
        )
    }

    #[test]
    fn rig_vendor_nvidia_geforce_family() {
        for rig in [
            "NVIDIA GeForce RTX 4080",
            "GeForce RTX 4090",
            "NVIDIA RTX A5000",
            "RTX A5000",
            "GTX 1660",
            "GeForce GTX 1660 SUPER",
            "Quadro P2000",
            "NVIDIA Quadro RTX A5000",
            "Titan V",
            "Titan RTX",
        ] {
            assert_eq!(rig_vendor(rig), "nvidia", "{rig}");
            assert_eq!(
                rig_vendor(&canonical_rig(Some(rig))),
                "nvidia",
                "canonical: {rig}"
            );
        }
    }

    #[test]
    fn rig_vendor_amd_radeon_family() {
        for rig in [
            "AMD Radeon RX 7900 XTX",
            "Radeon RX 9070 XT",
            "Radeon Pro W6800",
            "RX 6800",
            "AMD RX 7800 XT 16 GB",
            "RX7900XTX",
            "RX-7900 XTX",
            "Vega 64",
            "RDNA 3",
        ] {
            assert_eq!(rig_vendor(rig), "amd", "{rig}");
            assert_eq!(
                rig_vendor(&canonical_rig(Some(rig))),
                "amd",
                "canonical: {rig}"
            );
        }
    }

    #[test]
    fn rig_vendor_intel_arc_family() {
        for rig in [
            "Intel Arc A770",
            "Intel(R) Arc(TM) B580 Graphics",
            "ARC A380",
            "Intel Arc B580 12 GB",
            "Arc A750",
            "ARC A770",
            "B580",
            "A770",
        ] {
            assert_eq!(rig_vendor(rig), "intel", "{rig}");
            assert_eq!(
                rig_vendor(&canonical_rig(Some(rig))),
                "intel",
                "canonical: {rig}"
            );
        }
    }

    #[test]
    fn rig_vendor_standalone_vendor_strings_and_unknown() {
        // Bare vendor tokens (as produced by hardware::normalize_gpu),
        // both directly and after canonical_rig.
        for (raw, vendor) in [
            ("geforce", "nvidia"),
            ("nvidia", "nvidia"),
            ("radeon", "amd"),
            ("amd", "amd"),
            ("arc", "intel"),
            ("intel", "intel"),
        ] {
            assert_eq!(rig_vendor(raw), vendor, "{raw}");
            assert_eq!(rig_vendor(&canonical_rig(Some(raw))), vendor, "{raw}");
        }
        // Scoring's unknown bucket is "other" (hardware uses "").
        for rig in ["", "Unknown GPU", "Apple M2"] {
            assert_eq!(rig_vendor(rig), "other", "{rig}");
        }
        assert_eq!(rig_vendor(&canonical_rig(None)), "other");
    }

    #[test]
    fn canonical_rig_existing_names_keep_vendor_and_tier() {
        // Pre-existing behavior for rigs already in use.
        assert_eq!(
            canonical_rig(Some("NVIDIA RTX 5070 Ti 16 GB (desktop)")),
            "NVIDIA RTX 5070 Ti 16 GB"
        );
        assert_eq!(
            canonical_rig(Some("nvidia rtx 5070 ti 16 gb (desktop)")),
            "NVIDIA RTX 5070 Ti 16 GB"
        );
        for (rig, vendor) in [
            ("NVIDIA RTX 5050 Laptop 8 GB", "nvidia"),
            ("NVIDIA RTX 4070 12 GB", "nvidia"),
            ("AMD RX 7800 XT 16 GB", "amd"),
            ("AMD Radeon RX 9070 XT", "amd"),
            ("Intel Arc B580 12 GB", "intel"),
            ("ARC A770", "intel"),
        ] {
            assert_eq!(rig_vendor(rig), vendor, "{rig}");
            assert_eq!(rig_vendor(&canonical_rig(Some(rig))), vendor, "{rig}");
        }
        // Tier tokens are checked against an uppercased rig, so they are
        // unaffected by the title-case canonical form.
        assert_eq!(rig_tier(&canonical_rig(Some("ARC A770"))), "Mid");
        assert_eq!(rig_tier("Intel Arc B580 12 GB"), "Low");
        assert_eq!(rig_tier("NVIDIA GeForce RTX 4080"), "High");
    }

    #[test]
    fn canonical_rig_normalizes_geforce_and_arc_case() {
        assert_eq!(canonical_rig(Some("geforce")), "GeForce");
        assert_eq!(canonical_rig(Some("radeon")), "Radeon");
        assert_eq!(canonical_rig(Some("arc")), "Arc");
        assert_eq!(
            canonical_rig(Some("nvidia geforce rtx 4080")),
            "NVIDIA GeForce RTX 4080"
        );
        assert_eq!(canonical_rig(Some("ARC A770")), "Arc A770");
        assert_eq!(canonical_rig(Some("ARC A380")), "Arc A380");
        assert_eq!(canonical_rig(Some("quadro p2000")), "Quadro p2000");
        assert_eq!(canonical_rig(Some("TITAN V")), "Titan V");
        // Parentheticals are stripped before token normalization.
        assert_eq!(
            canonical_rig(Some("Intel(R) Arc(TM) B580 Graphics")),
            "Intel Arc B580 Graphics"
        );
        // The same GPU spelled with different casing now shares one rig key.
        assert_eq!(
            canonical_rig(Some("arc a770")),
            canonical_rig(Some("ARC a770"))
        );
        assert_ne!(
            canonical_rig(Some("NVIDIA RTX 5050 Laptop 8 GB")),
            canonical_rig(Some("NVIDIA RTX 5050 8 GB"))
        );
    }

    #[test]
    fn observation_make_assigns_vendor_for_arc_and_nvidia() {
        let arc = Observation::make(
            "b1",
            20.0,
            "Intel(R) Arc(TM) B580 Graphics",
            "Xbox Series S",
            Some("unknown"),
            None,
            "fairbench",
            None,
        );
        assert_eq!(arc.rig, "Intel Arc B580 Graphics");
        assert_eq!(arc.vendor, "intel");
        assert_eq!(arc.tier, "Low");

        let arc770 = obs("b1", "Intel Arc A770", 25.0);
        assert_eq!(arc770.vendor, "intel");
        assert_eq!(arc770.tier, "Mid");

        let quadro = obs("b1", "Quadro P2000", 12.0);
        assert_eq!(quadro.vendor, "nvidia");

        let titan = obs("b1", "Titan V", 18.0);
        assert_eq!(titan.vendor, "nvidia");

        let geforce = obs("b1", "NVIDIA GeForce RTX 4080", 40.0);
        assert_eq!(geforce.vendor, "nvidia");
        assert_eq!(geforce.tier, "High");
    }

    #[test]
    fn fit_model_with_arc_and_nvidia_is_deterministic() {
        let anchor = ANCHOR_DEFAULT;
        let arc_rig = "Intel Arc A770";
        let fast_rig = "NVIDIA GeForce RTX 4070";
        let rigs = [(anchor, 0.0), (arc_rig, 0.55), (fast_rig, 0.35)];
        let mut data = Vec::new();
        for (idx, true_fps) in [10.0f64, 14.0, 18.0, 12.0].into_iter().enumerate() {
            let build = format!("b{idx}");
            for (rig, alpha) in rigs {
                data.push(obs(&build, rig, fps_at(true_fps.ln(), alpha)));
            }
        }

        let cfg = FitConfig::default();
        let model = fit_model(&data, &cfg);

        let arc_info = &model.rigs[arc_rig];
        assert_eq!(arc_info.vendor, "intel");
        assert!((arc_info.alpha_mle.unwrap() - 0.55).abs() < 0.15);
        assert_eq!(model.rigs[fast_rig].vendor, "nvidia");
        assert_eq!(model.rigs[anchor].vendor, "nvidia");

        for (idx, true_fps) in [10.0f64, 14.0, 18.0, 12.0].into_iter().enumerate() {
            let entry = &model.strata[&skey(&format!("b{idx}"), "Xbox Series S")];
            let intel_fps = entry.intel_ref_fps.expect("intel stratum estimate");
            assert!(intel_fps.is_finite() && intel_fps > 0.0);
            assert!(
                (intel_fps - true_fps).abs() < true_fps * 0.25,
                "b{idx}: intel {intel_fps} vs true {true_fps}"
            );
            assert!(entry.nvidia_ref_fps.is_some());
            assert!(!entry.vendor_asymmetric);
            let pooled = entry.ref_fps_pooled.unwrap();
            assert!((pooled - true_fps).abs() < true_fps * 0.08);
        }

        // Predicting from an Arc observation runs and is finite.
        let target = obs("target", arc_rig, fps_at(15.0f64.ln(), 0.55));
        let pred = predict_ref_fps_from_model(&model, &[target]).unwrap();
        assert!(pred.is_finite() && pred > 0.0);
        assert!((pred - 15.0).abs() < 15.0 * 0.25);

        // Bit-identical under reversed input order.
        let mut reversed = data.clone();
        reversed.reverse();
        let model2 = fit_model(&reversed, &cfg);
        assert_eq!(model.alphas, model2.alphas);
        assert_eq!(model.strata, model2.strata);
        assert_eq!(model.rigs, model2.rigs);
    }

    #[test]
    fn console_profile_is_xbox_only_linux_macos_pass_through() {
        // Scoring has no tester-OS field: `console_profile` is the Xbox
        // Series target profile. OS normalization ("windows"/"linux"/
        // "macos") lives in `hardware::normalize_os`; scoring must not
        // invent platform strata, so non-Xbox values pass through as
        // opaque distinct profile strings and are ignored by gamma.
        assert_eq!(canonical_console(Some("series-x")), "Xbox Series X");
        assert_eq!(canonical_console(Some("Xbox Series S")), "Xbox Series S");
        assert_eq!(canonical_console(Some("linux")), "linux");
        assert_eq!(canonical_console(Some("macos")), "macos");

        let mut data = Vec::new();
        for idx in 0..2 {
            let build = format!("lx{idx}");
            for (rig, alpha) in [(ANCHOR_DEFAULT, 0.0), ("Intel Arc A770", 0.55)] {
                let mut o = obs(&build, rig, fps_at(12.0f64.ln(), alpha));
                o.console_profile = "linux".to_string();
                data.push(o);
            }
        }
        let norm = normalize_observations(&data, "sat_log", F_CAP, F_SAT);
        let (gamma, diffs) = estimate_gamma(&norm);
        assert!(gamma.is_none() && diffs.is_empty());

        let model = fit_model(&data, &FitConfig::default());
        assert!(model.strata.contains_key(&skey("lx0", "linux")));
        assert!(model.strata[&skey("lx0", "linux")].intel_ref_fps.is_some());
    }

    #[test]
    fn freecam_kit_scores_unlocked_fps_without_60fps_saturation() {
        assert_eq!(kit_standard_from(&["virage-freecam-2pass"], false), "virage-freecam-2pass");
        assert_eq!(kit_standard_from(&["fairbench"], false), "fairbench");
        assert_eq!(kit_standard_from(&["virage-freecam-2pass"], true), "oldtest");
        assert!(is_unlocked_kit("virage-freecam-2pass"));
        assert!(!is_unlocked_kit("fairbench"));

        assert_eq!(saturation_weight(Some(90.0)), NEAR_CAP_WEIGHT);
        assert_eq!(saturation_weight_for_kit(Some(90.0), "fairbench"), NEAR_CAP_WEIGHT);
        assert_eq!(saturation_weight_for_kit(Some(90.0), "virage-freecam-2pass"), 1.0);
        assert_eq!(saturation_weight_for_kit(Some(235.0), "virage-freecam-2pass"), NEAR_CAP_WEIGHT);

        let o_90 = Observation::make("fc1", 90.0, "NVIDIA RTX 4070", "Xbox Series S", Some("v1"), None, "virage-freecam-2pass", None);
        let o_140 = Observation::make("fc2", 140.0, "NVIDIA RTX 4070", "Xbox Series S", Some("v1"), None, "virage-freecam-2pass", None);
        let o_fb_90 = Observation::make("fb1", 90.0, "NVIDIA RTX 4070", "Xbox Series S", Some("v1"), None, "fairbench", None);
        let o_fb_140 = Observation::make("fb2", 140.0, "NVIDIA RTX 4070", "Xbox Series S", Some("v1"), None, "fairbench", None);

        let norm = normalize_observations(&[o_90.clone(), o_140.clone(), o_fb_90, o_fb_140], "sat_log", F_CAP, F_SAT);
        let y_of = |id: &str| norm.iter().find(|o| o.build_id == id).unwrap().y;
        assert!((y_of("fc1") - 90.0f64.ln()).abs() < 1e-9);
        assert!((y_of("fc2") - 140.0f64.ln()).abs() < 1e-9);
        assert!(y_of("fc2") > y_of("fc1") + 0.4);
        assert!((y_of("fb1") - F_SAT.ln()).abs() < 1e-9);
        assert!((y_of("fb2") - F_SAT.ln()).abs() < 1e-9);

        let cfg = FitConfig::default();
        assert!(cfg.kits.contains(&"virage-freecam-2pass".to_string()));
        assert!(cfg.kits.contains(&"fairbench".to_string()));
        let model = fit_model(&[o_90, o_140], &cfg);
        let k1 = ("fc1".to_string(), "v1".to_string(), "Xbox Series S".to_string(), "virage-freecam-2pass".to_string());
        assert!(model.strata.contains_key(&k1));
        assert!(!model.strata[&k1].saturated_only);
    }
}
