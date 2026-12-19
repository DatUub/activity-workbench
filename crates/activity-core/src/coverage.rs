//! Tier-rule coverage, gate fidelity penalties, and B9 Arc/macOS bonus slots.
//!
//! Mirrors `activity-bot/coverage.py` plus locked decision B9: Windows & Linux
//! are primary; Intel Arc and macOS are bonus slots (default target 1 each)
//! that never block primary coverage completion.

use crate::hardware::{
    expand_console_list, normalize_gpu, normalize_os, normalize_tier, CONSOLES, GPU_VENDORS, TIERS,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Gate penalties matching live site fidelity rules: G1=-3, G2=-3, G3/G4=0.
/// `"hold"` (default G2 state until Lead approval) incurs 0 penalty.
pub fn gate_penalty(g1: &str, g2: &str, g3: &str, g4: &str) -> u32 {
    let mut total = 0;
    if g1.trim().eq_ignore_ascii_case("fail") {
        total += 3;
    }
    if g2.trim().eq_ignore_ascii_case("fail") {
        total += 3;
    }
    let _ = (g3, g4);
    total
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildCoverageSpec {
    pub repo: String,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub site_build_id: Option<String>,
    /// `"review" | "verified" | "listed" | "rejected"`
    pub status: String,
    #[serde(default)]
    pub latest_release_tag: String,
    #[serde(default)]
    pub release_carryover: bool,
    /// e.g. `["windows", "linux", "macos"]`. Empty defaults to `["windows"]`.
    #[serde(default)]
    pub os_support: Vec<String>,
    /// e.g. `["geforce", "radeon", "arc"]`. Empty defaults to `["geforce", "radeon"]`.
    #[serde(default)]
    pub gpu_support: Vec<String>,
    /// Optional explicit bonus slot targets (e.g. `{"arc": 1, "macos": 2}`).
    /// Overrides `default_bonus_slots` for any specified key; `0` disables.
    #[serde(default)]
    pub bonus_slots: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CountingTestRecord {
    pub tester_id: String,
    pub os: String,
    pub gpu: String,
    pub tier: String,
    pub console: String,
    #[serde(default)]
    pub release_tag: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActiveClaimRecord {
    pub tester_id: String,
    pub os: String,
    pub gpu: String,
    pub tier: String,
    pub console: String,
    #[serde(default)]
    pub snapshot_tag: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TesterProfileSummary {
    pub discord_id: String,
    pub os: String,
    pub gpu: String,
    pub tier: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConsoleProgress {
    pub count: usize,
    pub target: usize,
    pub complete: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BonusSlotProgress {
    pub key: String,
    pub count: usize,
    pub target: usize,
    pub complete: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildCoverageSummary {
    pub by_os: BTreeMap<String, BTreeMap<String, ConsoleProgress>>,
    pub bonus: BTreeMap<String, BonusSlotProgress>,
    pub complete: bool,
}

fn compatible_tiers(t1: &str, t2: &str) -> bool {
    let a = normalize_tier(t1);
    let b = normalize_tier(t2);
    (a == "low" && b == "high") || (a == "high" && b == "low") || (a == "mid" && b == "mid")
}

/// Normalize configured GPU list, defaulting empty to `["geforce", "radeon"]`.
fn normalized_gpu_support(raw: &[String]) -> Vec<String> {
    let mut clean = Vec::new();
    let iter_src: Vec<String> = if raw.is_empty() {
        vec!["geforce".to_string(), "radeon".to_string()]
    } else {
        raw.to_vec()
    };
    for v in iter_src {
        let nv = normalize_gpu(&v);
        if GPU_VENDORS.contains(&nv.as_str()) && !clean.contains(&nv) {
            clean.push(nv);
        }
    }
    clean
}

/// Normalize configured OS list, defaulting empty to `["windows"]`.
fn normalized_os_support(raw: &[String]) -> Vec<String> {
    let mut clean = Vec::new();
    let iter_src: Vec<String> = if raw.is_empty() {
        vec!["windows".to_string()]
    } else {
        raw.to_vec()
    };
    for o in iter_src {
        let no = normalize_os(&o);
        if !no.is_empty() && !clean.contains(&no) {
            clean.push(no);
        }
    }
    clean
}

/// Primary GPU vendors. When `>= 3` vendors include `arc`, `arc` moves to B9 bonus slot.
pub fn effective_primary_vendors(vendors: &[String]) -> Vec<String> {
    let mut clean = Vec::new();
    for v in vendors {
        let nv = normalize_gpu(v);
        if GPU_VENDORS.contains(&nv.as_str()) && !clean.contains(&nv) {
            clean.push(nv);
        }
    }
    if clean.len() >= 3 && clean.iter().any(|v| v == "arc") {
        clean.retain(|v| v != "arc");
    }
    clean
}

/// Primary OSes. Windows & Linux are primary when present alongside `macos`;
/// a macOS-only build keeps `macos` as primary.
pub fn effective_primary_oses(oses: &[String]) -> Vec<String> {
    let mut clean = Vec::new();
    for o in oses {
        let no = normalize_os(o);
        if !no.is_empty() && !clean.contains(&no) {
            clean.push(no);
        }
    }
    if clean.iter().any(|o| o != "macos") && clean.iter().any(|o| o == "macos") {
        clean.retain(|o| o != "macos");
    }
    clean
}

/// Default B9 bonus slot targets derived from `os_support` and `gpu_support`.
pub fn default_bonus_slots(os_support: &[String], gpu_support: &[String]) -> BTreeMap<String, usize> {
    let norm_os = normalized_os_support(os_support);
    let primary_os = effective_primary_oses(&norm_os);
    let norm_gpu = normalized_gpu_support(gpu_support);
    let primary_gpu = effective_primary_vendors(&norm_gpu);

    let mut bonus = BTreeMap::new();
    if norm_gpu.iter().any(|g| g == "arc") && !primary_gpu.iter().any(|g| g == "arc") {
        bonus.insert("arc".to_string(), 1);
    }
    if norm_os.iter().any(|o| o == "macos") && !primary_os.iter().any(|o| o == "macos") {
        bonus.insert("macos".to_string(), 1);
    }
    bonus
}

fn resolved_bonus_slots(build: &BuildCoverageSpec) -> BTreeMap<String, usize> {
    let mut bonus = default_bonus_slots(&build.os_support, &build.gpu_support);
    for (k, v) in &build.bonus_slots {
        let key = k.trim().to_ascii_lowercase();
        if *v == 0 {
            bonus.remove(&key);
        } else {
            bonus.insert(key, *v);
        }
    }
    bonus
}

fn tier_pair_satisfied(tests: &[&CountingTestRecord]) -> bool {
    if tests.len() < 2 {
        return false;
    }
    for (i, a) in tests.iter().enumerate() {
        for b in &tests[i + 1..] {
            if !a.tester_id.is_empty() && a.tester_id == b.tester_id {
                continue;
            }
            if compatible_tiers(&a.tier, &b.tier) {
                return true;
            }
        }
    }
    false
}

fn two_vendor_console_complete(tests: &[&CountingTestRecord], vendors: &[String]) -> bool {
    let eff = effective_primary_vendors(vendors);
    if eff.is_empty() {
        return false;
    }
    if eff.len() == 1 {
        let v = &eff[0];
        let matching: Vec<&CountingTestRecord> = tests
            .iter()
            .copied()
            .filter(|t| normalize_gpu(&t.gpu) == *v)
            .collect();
        return tier_pair_satisfied(&matching);
    }
    let v1 = &eff[0];
    let v2 = &eff[1];
    let t1: Vec<&CountingTestRecord> = tests
        .iter()
        .copied()
        .filter(|t| normalize_gpu(&t.gpu) == *v1)
        .collect();
    let t2: Vec<&CountingTestRecord> = tests
        .iter()
        .copied()
        .filter(|t| normalize_gpu(&t.gpu) == *v2)
        .collect();
    for a in &t1 {
        for b in &t2 {
            if tier_pair_satisfied(&[*a, *b]) {
                return true;
            }
        }
    }
    false
}

struct Holder<'a> {
    gpu: &'a str,
    tier: &'a str,
}

/// Return true if a tester with `(gpu, tier)` can still contribute a needed primary test.
pub fn setup_needed_for_console(
    tests: &[&CountingTestRecord],
    active_claims: &[&ActiveClaimRecord],
    vendors: &[String],
    gpu: &str,
    tier: &str,
    release_carryover: bool,
) -> bool {
    let gpu = normalize_gpu(gpu);
    let tier = normalize_tier(tier);
    let eff = effective_primary_vendors(vendors);
    if !eff.contains(&gpu) || !TIERS.contains(&tier.as_str()) {
        return false;
    }
    let tests: Vec<&CountingTestRecord> = tests
        .iter()
        .copied()
        .filter(|t| eff.contains(&normalize_gpu(&t.gpu)))
        .collect();
    let claims: Vec<&ActiveClaimRecord> = active_claims
        .iter()
        .copied()
        .filter(|c| eff.contains(&normalize_gpu(&c.gpu)))
        .collect();

    if release_carryover {
        return tests.is_empty() && claims.is_empty();
    }
    if two_vendor_console_complete(&tests, &eff) {
        return false;
    }

    let mut holders: Vec<Holder<'_>> = Vec::with_capacity(tests.len() + claims.len());
    for t in &tests {
        holders.push(Holder {
            gpu: &t.gpu,
            tier: &t.tier,
        });
    }
    for c in &claims {
        holders.push(Holder {
            gpu: &c.gpu,
            tier: &c.tier,
        });
    }

    if eff.len() == 1 {
        let my_holders: Vec<&Holder<'_>> = holders
            .iter()
            .filter(|h| normalize_gpu(h.gpu) == gpu)
            .collect();
        if my_holders.len() >= 2 {
            return false;
        }
        if !my_holders.is_empty() {
            return my_holders.iter().any(|h| compatible_tiers(h.tier, &tier));
        }
        return true;
    }

    if holders.iter().any(|h| normalize_gpu(h.gpu) == gpu) {
        return false;
    }
    let other_tests: Vec<&&CountingTestRecord> = tests
        .iter()
        .filter(|t| normalize_gpu(&t.gpu) != gpu)
        .collect();
    if !other_tests.is_empty() {
        return other_tests
            .iter()
            .any(|t| compatible_tiers(&t.tier, &tier));
    }
    let other_claims: Vec<&&ActiveClaimRecord> = claims
        .iter()
        .filter(|c| normalize_gpu(&c.gpu) != gpu)
        .collect();
    if !other_claims.is_empty() {
        return other_claims
            .iter()
            .any(|c| compatible_tiers(&c.tier, &tier));
    }
    true
}

fn bonus_slot_key_for_tester(
    tester_os: &str,
    tester_gpu: &str,
    primary_oses: &[String],
    primary_vendors: &[String],
    bonus_slots: &BTreeMap<String, usize>,
) -> Option<String> {
    if tester_os == "macos" && !primary_oses.iter().any(|o| o == "macos") && bonus_slots.contains_key("macos") {
        return Some("macos".to_string());
    }
    if tester_gpu == "arc" && !primary_vendors.iter().any(|g| g == "arc") && bonus_slots.contains_key("arc") {
        return Some("arc".to_string());
    }
    None
}

fn count_bonus_tests_and_claims(
    key: &str,
    build: &BuildCoverageSpec,
    counting_tests: &[CountingTestRecord],
    active_claims: &[ActiveClaimRecord],
) -> (usize, usize) {
    let matches_key = |os: &str, gpu: &str| -> bool {
        match key {
            "macos" => normalize_os(os) == "macos",
            "arc" => normalize_gpu(gpu) == "arc",
            other => normalize_os(os) == other || normalize_gpu(gpu) == other,
        }
    };
    let tag = build.latest_release_tag.as_str();
    let t_count = counting_tests
        .iter()
        .filter(|t| matches_key(&t.os, &t.gpu) && (!build.release_carryover || t.release_tag == tag))
        .count();
    let c_count = active_claims
        .iter()
        .filter(|c| matches_key(&c.os, &c.gpu) && (!build.release_carryover || c.snapshot_tag == tag))
        .count();
    (t_count, c_count)
}

/// Return consoles (`"S"`, `"X"`) claimable by this tester setup, covering both
/// primary slots and B9 Arc/macOS bonus slots.
pub fn open_consoles_for_setup(
    build: &BuildCoverageSpec,
    counting_tests: &[CountingTestRecord],
    active_claims: &[ActiveClaimRecord],
    tester: &TesterProfileSummary,
) -> Vec<&'static str> {
    if !matches!(build.status.as_str(), "verified" | "listed") {
        return Vec::new();
    }
    if build.latest_release_tag.is_empty() {
        return Vec::new();
    }
    let os_support = normalized_os_support(&build.os_support);
    let gpu_support = normalized_gpu_support(&build.gpu_support);
    if os_support.is_empty() || gpu_support.is_empty() {
        return Vec::new();
    }
    let primary_oses = effective_primary_oses(&os_support);
    let primary_vendors = effective_primary_vendors(&gpu_support);
    let bonus_slots = resolved_bonus_slots(build);

    let t_os = normalize_os(&tester.os);
    let t_gpu = normalize_gpu(&tester.gpu);
    let t_tier = normalize_tier(&tester.tier);
    if !os_support.contains(&t_os) || !gpu_support.contains(&t_gpu) {
        return Vec::new();
    }

    let tag = build.latest_release_tag.as_str();

    // B9 bonus-slot path (Arc on 3-vendor builds or macOS on multi-OS builds).
    if let Some(bonus_key) = bonus_slot_key_for_tester(
        &t_os,
        &t_gpu,
        &primary_oses,
        &primary_vendors,
        &bonus_slots,
    ) {
        let target = bonus_slots[&bonus_key];
        let (done, claimed) =
            count_bonus_tests_and_claims(&bonus_key, build, counting_tests, active_claims);
        if done + claimed >= target {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &con in CONSOLES {
            let already_mine = active_claims.iter().any(|c| {
                c.tester_id == tester.discord_id
                    && expand_console_list(&c.console).contains(&con)
                    && (!build.release_carryover || c.snapshot_tag == tag)
            }) || counting_tests.iter().any(|t| {
                t.tester_id == tester.discord_id
                    && expand_console_list(&t.console).contains(&con)
                    && (!build.release_carryover || t.release_tag == tag)
            });
            if !already_mine {
                out.push(con);
            }
        }
        return out;
    }

    if !primary_oses.contains(&t_os)
        || !primary_vendors.contains(&t_gpu)
        || !TIERS.contains(&t_tier.as_str())
    {
        return Vec::new();
    }

    let mut out = Vec::new();
    for &con in CONSOLES {
        let tests_here: Vec<&CountingTestRecord> = counting_tests
            .iter()
            .filter(|t| {
                normalize_os(&t.os) == t_os
                    && expand_console_list(&t.console).contains(&con)
                    && (!build.release_carryover || t.release_tag == tag)
            })
            .collect();
        let claims_here: Vec<&ActiveClaimRecord> = active_claims
            .iter()
            .filter(|c| {
                normalize_os(&c.os) == t_os
                    && expand_console_list(&c.console).contains(&con)
                    && (!build.release_carryover || c.snapshot_tag == tag)
            })
            .collect();
        let already_mine = claims_here.iter().any(|c| c.tester_id == tester.discord_id)
            || tests_here.iter().any(|t| t.tester_id == tester.discord_id);
        if already_mine {
            continue;
        }
        if setup_needed_for_console(
            &tests_here,
            &claims_here,
            &gpu_support,
            &t_gpu,
            &t_tier,
            build.release_carryover,
        ) {
            out.push(con);
        }
    }
    out
}

/// Summarize primary Series S / X progress per OS plus B9 bonus slots.
/// `complete` reflects primary slots only; bonus slots never block completion.
pub fn compute_build_coverage(
    build: &BuildCoverageSpec,
    counting_tests: &[CountingTestRecord],
) -> BuildCoverageSummary {
    let os_support = normalized_os_support(&build.os_support);
    let gpu_support = normalized_gpu_support(&build.gpu_support);
    let primary_oses = effective_primary_oses(&os_support);
    let primary_vendors = effective_primary_vendors(&gpu_support);
    let bonus_slots = resolved_bonus_slots(build);
    let tag = build.latest_release_tag.as_str();

    let mut by_os = BTreeMap::new();
    let mut all_complete = !primary_oses.is_empty() && !primary_vendors.is_empty();

    for os_name in &primary_oses {
        let mut os_info = BTreeMap::new();
        for &con in CONSOLES {
            let tests_here: Vec<&CountingTestRecord> = counting_tests
                .iter()
                .filter(|t| {
                    normalize_os(&t.os) == *os_name
                        && expand_console_list(&t.console).contains(&con)
                        && primary_vendors.contains(&normalize_gpu(&t.gpu))
                        && (!build.release_carryover || t.release_tag == tag)
                })
                .collect();
            let target = if build.release_carryover { 1 } else { 2 };
            let done = if build.release_carryover {
                !tests_here.is_empty()
            } else {
                two_vendor_console_complete(&tests_here, &gpu_support)
            };
            if !done {
                all_complete = false;
            }
            os_info.insert(
                con.to_string(),
                ConsoleProgress {
                    count: tests_here.len().min(target),
                    target,
                    complete: done,
                },
            );
        }
        by_os.insert(os_name.clone(), os_info);
    }

    let mut bonus = BTreeMap::new();
    for (key, target) in bonus_slots {
        let (done_raw, _) = count_bonus_tests_and_claims(&key, build, counting_tests, &[]);
        bonus.insert(
            key.clone(),
            BonusSlotProgress {
                key,
                count: done_raw.min(target),
                target,
                complete: done_raw >= target,
            },
        );
    }

    BuildCoverageSummary {
        by_os,
        bonus,
        complete: all_complete,
    }
}

fn escape_md(text: &str) -> String {
    static ESC_RE: OnceLock<Regex> = OnceLock::new();
    let re = ESC_RE.get_or_init(|| Regex::new(r"([\\*_`~\[\]()])").expect("regex"));
    re.replace_all(text, r"\$1").into_owned()
}

/// Format `#tester-list` line matching `coverage.py` plus B9 bonus badges.
pub fn format_coverage_line(
    build: &BuildCoverageSpec,
    cov: &BuildCoverageSummary,
    site_base_url: &str,
) -> String {
    static SITE_ID_RE: OnceLock<Regex> = OnceLock::new();
    let raw_name = if build.repo.is_empty() {
        "build"
    } else {
        build.repo.as_str()
    };
    let head = format!("**{}**", escape_md(raw_name));
    let mut parts = Vec::new();
    let multi_os = cov.by_os.len() > 1;
    for (os_name, info) in &cov.by_os {
        let s = info.get("S").cloned().unwrap_or_default();
        let x = info.get("X").cloned().unwrap_or_default();
        let s_txt = format!(
            "S {}/{}{}",
            s.count,
            s.target,
            if s.complete { " complete" } else { "" }
        );
        let x_txt = format!(
            "X {}/{}{}",
            x.count,
            x.target,
            if x.complete { " complete" } else { "" }
        );
        let prefix = if multi_os {
            format!("{os_name}: ")
        } else {
            String::new()
        };
        parts.push(format!("{prefix}{s_txt} · {x_txt}"));
    }
    for (key, bp) in &cov.bonus {
        let label = match key.as_str() {
            "arc" => "Arc bonus",
            "macos" => "macOS bonus",
            other => other,
        };
        parts.push(format!("{label} {}/{}", bp.count, bp.target));
    }
    if let Some(ref sid) = build.site_build_id {
        let sid = sid.trim();
        let re = SITE_ID_RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._-]{1,64}$").expect("regex"));
        if !sid.is_empty() && re.is_match(sid) && !sid.contains("..") {
            parts.push(format!(
                "[site]({}/builds/{sid})",
                site_base_url.trim_end_matches('/')
            ));
        }
    }
    if build.repo_url.starts_with("https://") {
        parts.push(format!("[source]({})", build.repo_url));
    }
    format!("{head}: {}", parts.join(" · "))
}
