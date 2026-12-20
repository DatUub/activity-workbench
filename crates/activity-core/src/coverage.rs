// SPDX-License-Identifier: GPL-3.0-or-later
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

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn build(os_support: &[&str], gpu_support: &[&str]) -> BuildCoverageSpec {
        BuildCoverageSpec {
            repo: "test-build".to_string(),
            repo_url: String::new(),
            site_build_id: None,
            status: "verified".to_string(),
            latest_release_tag: "v1".to_string(),
            release_carryover: false,
            os_support: strs(os_support),
            gpu_support: strs(gpu_support),
            bonus_slots: BTreeMap::new(),
        }
    }

    fn test_rec(
        tester_id: &str,
        os: &str,
        gpu: &str,
        tier: &str,
        console: &str,
        tag: &str,
    ) -> CountingTestRecord {
        CountingTestRecord {
            tester_id: tester_id.to_string(),
            os: os.to_string(),
            gpu: gpu.to_string(),
            tier: tier.to_string(),
            console: console.to_string(),
            release_tag: tag.to_string(),
        }
    }

    fn test(tester_id: &str, os: &str, gpu: &str, tier: &str, console: &str) -> CountingTestRecord {
        test_rec(tester_id, os, gpu, tier, console, "v1")
    }

    fn claim_rec(
        tester_id: &str,
        os: &str,
        gpu: &str,
        tier: &str,
        console: &str,
        tag: &str,
    ) -> ActiveClaimRecord {
        ActiveClaimRecord {
            tester_id: tester_id.to_string(),
            os: os.to_string(),
            gpu: gpu.to_string(),
            tier: tier.to_string(),
            console: console.to_string(),
            snapshot_tag: tag.to_string(),
        }
    }

    fn claim(tester_id: &str, os: &str, gpu: &str, tier: &str, console: &str) -> ActiveClaimRecord {
        claim_rec(tester_id, os, gpu, tier, console, "v1")
    }

    fn profile(discord_id: &str, os: &str, gpu: &str, tier: &str) -> TesterProfileSummary {
        TesterProfileSummary {
            discord_id: discord_id.to_string(),
            os: os.to_string(),
            gpu: gpu.to_string(),
            tier: tier.to_string(),
        }
    }

    /// One console's worth of geforce + radeon tests at the given tiers.
    fn vendor_pair(
        os: &str,
        console: &str,
        tag: &str,
        gf_tier: &str,
        rd_tier: &str,
    ) -> Vec<CountingTestRecord> {
        vec![
            test_rec(&format!("{os}-{console}-gf"), os, "geforce", gf_tier, console, tag),
            test_rec(&format!("{os}-{console}-rd"), os, "radeon", rd_tier, console, tag),
        ]
    }

    /// Both consoles with low(geforce) + high(radeon) pairs on one OS.
    fn complete_os(os: &str, tag: &str) -> Vec<CountingTestRecord> {
        let mut v = vendor_pair(os, "S", tag, "low", "high");
        v.extend(vendor_pair(os, "X", tag, "low", "high"));
        v
    }

    fn test_refs(tests: &[CountingTestRecord]) -> Vec<&CountingTestRecord> {
        tests.iter().collect()
    }

    fn claim_refs(claims: &[ActiveClaimRecord]) -> Vec<&ActiveClaimRecord> {
        claims.iter().collect()
    }

    #[test]
    fn gate_penalty_only_g1_g2_fail_count() {
        assert_eq!(gate_penalty("fail", "pass", "pass", "pass"), 3);
        assert_eq!(gate_penalty("pass", "fail", "pass", "pass"), 3);
        assert_eq!(gate_penalty("fail", "fail", "fail", "fail"), 6);
        // G3/G4 are ignored even on fail.
        assert_eq!(gate_penalty("pass", "pass", "fail", "fail"), 0);
        // Hold / unchecked never penalize.
        assert_eq!(gate_penalty("hold", "unchecked", "fail", "fail"), 0);
        assert_eq!(gate_penalty("pass", "hold", "x", "y"), 0);
        // Case-insensitive and trimmed.
        assert_eq!(gate_penalty(" FAIL ", "Fail", "pass", "pass"), 6);
        assert_eq!(gate_penalty("", "", "", ""), 0);
    }

    #[test]
    fn linux_and_windows_both_primary_buckets() {
        let b = build(&["windows", "linux"], &["geforce", "radeon"]);
        let cov = compute_build_coverage(&b, &[]);
        assert!(cov.by_os.contains_key("windows"));
        assert!(cov.by_os.contains_key("linux"));
        assert_eq!(cov.by_os.len(), 2);
        for os in ["windows", "linux"] {
            for con in ["S", "X"] {
                let p = &cov.by_os[os][con];
                assert_eq!(p.count, 0, "{os}/{con}");
                assert_eq!(p.target, 2, "{os}/{con}");
                assert!(!p.complete, "{os}/{con}");
            }
        }
        assert!(!cov.complete);
        assert!(cov.bonus.is_empty());

        // Windows-only tests fill Windows but do not fill Linux.
        let tests = complete_os("windows", "v1");
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.by_os["windows"]["S"].complete);
        assert!(cov.by_os["windows"]["X"].complete);
        assert_eq!(cov.by_os["windows"]["S"].count, 2);
        assert!(!cov.by_os["linux"]["S"].complete);
        assert_eq!(cov.by_os["linux"]["S"].count, 0);
        assert_eq!(cov.by_os["linux"]["X"].count, 0);
        assert!(!cov.complete, "linux still incomplete without linux tests");
    }

    #[test]
    fn linux_completes_only_with_both_os_vendor_tier_pairs() {
        let b = build(&["windows", "linux"], &["geforce", "radeon"]);

        // Linux low+low pairs do not satisfy the tier-pair rule.
        let mut tests = complete_os("windows", "v1");
        tests.extend(vendor_pair("linux", "S", "v1", "low", "low"));
        tests.extend(vendor_pair("linux", "X", "v1", "low", "low"));
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.by_os["linux"]["S"].count, 2);
        assert!(!cov.by_os["linux"]["S"].complete);
        assert!(!cov.complete);

        // Proper low+high pairs on both OSes complete the build
        // (linux uses the reversed high+low pairing).
        let mut tests = complete_os("windows", "v1");
        tests.extend(vendor_pair("linux", "S", "v1", "high", "low"));
        tests.extend(vendor_pair("linux", "X", "v1", "high", "low"));
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.by_os["windows"]["S"].complete);
        assert!(cov.by_os["linux"]["S"].complete);
        assert!(cov.by_os["linux"]["X"].complete);
        assert_eq!(cov.by_os["linux"]["X"].count, 2);
        assert!(cov.complete);
    }

    #[test]
    fn release_carryover_requires_matching_tag() {
        let mut b = build(&["windows", "linux"], &["geforce", "radeon"]);
        b.release_carryover = true;
        b.latest_release_tag = "v2".to_string();

        // Fully paired tests from the previous tag do not count.
        let mut old = complete_os("windows", "v1");
        old.extend(complete_os("linux", "v1"));
        let cov = compute_build_coverage(&b, &old);
        assert_eq!(cov.by_os["windows"]["S"].target, 1);
        assert_eq!(cov.by_os["windows"]["S"].count, 0);
        assert!(!cov.by_os["windows"]["S"].complete);
        assert!(!cov.complete);

        // One matching-tag test per console completes that console
        // under carryover (target 1).
        let mut tests = vec![
            test_rec("w-s", "windows", "geforce", "low", "S", "v2"),
            test_rec("w-x", "windows", "radeon", "high", "X", "v2"),
        ];
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.by_os["windows"]["S"].complete);
        assert!(cov.by_os["windows"]["X"].complete);
        assert!(!cov.complete, "linux carryover tests still missing");

        tests.push(test_rec("l-s", "linux", "geforce", "low", "S", "v2"));
        tests.push(test_rec("l-x", "linux", "radeon", "high", "X", "v2"));
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.complete);
    }

    #[test]
    fn two_vendor_completion_windows_only_and_mid_pair() {
        let b = build(&["windows"], &["geforce", "radeon"]);
        // mid+mid is a compatible pair.
        let mut tests = vendor_pair("windows", "S", "v1", "mid", "mid");
        tests.extend(vendor_pair("windows", "X", "v1", "mid", "mid"));
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.by_os["windows"]["S"].complete);
        assert!(cov.complete);

        // Same tester on both sides never forms a pair.
        let dup = vec![
            test("same", "windows", "geforce", "low", "S"),
            test("same", "windows", "radeon", "high", "S"),
        ];
        let cov = compute_build_coverage(&b, &dup);
        assert!(!cov.by_os["windows"]["S"].complete);
    }

    #[test]
    fn single_vendor_build_uses_len1_rule() {
        let b = build(&["windows"], &["geforce"]);

        // Wrong-vendor tests are filtered out of primary progress.
        let wrong = vec![
            test("a", "windows", "radeon", "low", "S"),
            test("b", "windows", "radeon", "high", "S"),
            test("a", "windows", "radeon", "low", "X"),
            test("b", "windows", "radeon", "high", "X"),
        ];
        let cov = compute_build_coverage(&b, &wrong);
        assert_eq!(cov.by_os["windows"]["S"].count, 0);
        assert!(!cov.complete);

        // One geforce test per console is not enough (needs a tier pair).
        let mut tests = vec![
            test("g1", "windows", "geforce", "low", "S"),
            test("g1", "windows", "geforce", "low", "X"),
        ];
        let cov = compute_build_coverage(&b, &tests);
        assert!(!cov.by_os["windows"]["S"].complete);
        assert!(!cov.complete);

        // A second distinct compatible geforce tester completes it.
        tests.push(test("g2", "windows", "geforce", "high", "S"));
        tests.push(test("g2", "windows", "geforce", "high", "X"));
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.by_os["windows"]["S"].complete);
        assert!(cov.by_os["windows"]["X"].complete);
        assert!(cov.complete);
    }

    #[test]
    fn setup_needed_geforce_tester_unaffected_by_arc() {
        let two = strs(&["geforce", "radeon"]);
        let three = strs(&["geforce", "radeon", "arc"]);
        let empty: &[CountingTestRecord] = &[];
        let no_claims: Vec<&ActiveClaimRecord> = Vec::new();

        // Empty slot: a geforce tester is needed on 2- and 3-vendor builds.
        assert!(setup_needed_for_console(
            &test_refs(empty),
            &no_claims,
            &two,
            "geforce",
            "low",
            false
        ));
        assert!(setup_needed_for_console(
            &test_refs(empty),
            &no_claims,
            &three,
            "geforce",
            "low",
            false
        ));

        // Existing radeon test: compatible tier needed, incompatible not.
        let rd_low = vec![test("r1", "windows", "radeon", "low", "S")];
        assert!(setup_needed_for_console(
            &test_refs(&rd_low),
            &no_claims,
            &three,
            "geforce",
            "high",
            false
        ));
        assert!(!setup_needed_for_console(
            &test_refs(&rd_low),
            &no_claims,
            &three,
            "geforce",
            "low",
            false
        ));

        // Same-vendor slot already held on a 2-vendor build.
        let gf_low = vec![test("g1", "windows", "geforce", "low", "S")];
        assert!(!setup_needed_for_console(
            &test_refs(&gf_low),
            &no_claims,
            &two,
            "geforce",
            "high",
            false
        ));

        // Completed pair: nobody else is needed.
        let complete = vendor_pair("windows", "S", "v1", "low", "high");
        assert!(!setup_needed_for_console(
            &test_refs(&complete),
            &no_claims,
            &two,
            "geforce",
            "mid",
            false
        ));

        // Arc is not a primary vendor on the 2-vendor build; unknown
        // tiers are never needed.
        assert!(!setup_needed_for_console(
            &test_refs(empty),
            &no_claims,
            &two,
            "arc",
            "low",
            false
        ));
        assert!(!setup_needed_for_console(
            &test_refs(empty),
            &no_claims,
            &two,
            "geforce",
            "unknown",
            false
        ));

        // Carryover: needed only while the slot is entirely empty.
        assert!(setup_needed_for_console(
            &test_refs(empty),
            &no_claims,
            &two,
            "geforce",
            "low",
            true
        ));
        assert!(!setup_needed_for_console(
            &test_refs(&gf_low),
            &no_claims,
            &two,
            "geforce",
            "low",
            true
        ));
    }

    #[test]
    fn arc_moves_to_bonus_on_three_vendor_build() {
        assert_eq!(
            effective_primary_vendors(&strs(&["geforce", "radeon", "arc"])),
            strs(&["geforce", "radeon"])
        );
        assert_eq!(
            effective_primary_vendors(&strs(&["arc", "geforce", "radeon"])),
            strs(&["geforce", "radeon"])
        );
        // With fewer than 3 vendors arc stays primary.
        assert_eq!(
            effective_primary_vendors(&strs(&["arc", "geforce"])),
            strs(&["arc", "geforce"])
        );
        assert_eq!(
            default_bonus_slots(&strs(&["windows"]), &strs(&["geforce", "radeon", "arc"])),
            BTreeMap::from([("arc".to_string(), 1usize)])
        );
        assert!(default_bonus_slots(&strs(&["windows"]), &strs(&["geforce", "radeon"])).is_empty());
    }

    #[test]
    fn arc_bonus_counted_and_never_blocks_primary() {
        let b = build(&["windows"], &["geforce", "radeon", "arc"]);

        // Primary completion does not require any arc test.
        let tests = complete_os("windows", "v1");
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.complete);
        assert_eq!(cov.bonus["arc"].count, 0);
        assert_eq!(cov.bonus["arc"].target, 1);
        assert!(!cov.bonus["arc"].complete);

        // An arc test alone does not fill the primary radeon side...
        let mut tests = vec![
            test("g1", "windows", "geforce", "low", "S"),
            test("a1", "windows", "arc", "high", "S"),
        ];
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.by_os["windows"]["S"].count, 1);
        assert!(!cov.by_os["windows"]["S"].complete);
        assert!(!cov.complete);
        // ...but it does count toward the arc bonus slot.
        assert_eq!(cov.bonus["arc"].count, 1);
        assert!(cov.bonus["arc"].complete);

        // Arc tests do not inflate primary counts on a complete build.
        tests = complete_os("windows", "v1");
        tests.push(test("a1", "windows", "arc", "low", "S"));
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.by_os["windows"]["S"].count, 2);
        assert!(cov.complete);
        assert!(cov.bonus["arc"].complete);
    }

    #[test]
    fn arc_open_consoles_bonus_path_and_closed_when_target_reached() {
        let b = build(&["windows"], &["geforce", "radeon", "arc"]);
        let tester = profile("arc-tester", "windows", "arc", "mid");

        let open = open_consoles_for_setup(&b, &[], &[], &tester);
        assert_eq!(open, vec!["S", "X"]);

        // One arc test by someone else closes the default target-1 slot.
        let tests = vec![test("other", "windows", "arc", "low", "S")];
        assert!(open_consoles_for_setup(&b, &tests, &[], &tester).is_empty());

        // An active arc claim by someone else also closes it.
        let claims = vec![claim("other", "windows", "arc", "low", "S")];
        assert!(open_consoles_for_setup(&b, &[], &claims, &tester).is_empty());

        // Non-verified builds and tag-less builds never open consoles.
        let mut review = b.clone();
        review.status = "review".to_string();
        assert!(open_consoles_for_setup(&review, &[], &[], &tester).is_empty());
        let mut no_tag = b.clone();
        no_tag.latest_release_tag = String::new();
        assert!(open_consoles_for_setup(&no_tag, &[], &[], &tester).is_empty());
    }

    #[test]
    fn arc_explicit_bonus_slots_respected_and_zero_disables() {
        // Target 2: one arc test leaves the slot open.
        let mut b = build(&["windows"], &["geforce", "radeon", "arc"]);
        b.bonus_slots = BTreeMap::from([("arc".to_string(), 2usize)]);
        let tester = profile("arc-tester", "windows", "arc", "mid");

        let one = vec![test("other", "windows", "arc", "low", "S")];
        let cov = compute_build_coverage(&b, &one);
        assert_eq!(cov.bonus["arc"].target, 2);
        assert_eq!(cov.bonus["arc"].count, 1);
        assert!(!cov.bonus["arc"].complete);
        assert_eq!(
            open_consoles_for_setup(&b, &one, &[], &tester),
            vec!["S", "X"]
        );

        // The tester's own console is filtered out of the open list.
        let own = vec![test("arc-tester", "windows", "arc", "low", "S")];
        assert_eq!(
            open_consoles_for_setup(&b, &own, &[], &tester),
            vec!["X"]
        );

        // Counts are capped at target.
        let three = vec![
            test("o1", "windows", "arc", "low", "S"),
            test("o2", "windows", "arc", "low", "X"),
            test("o3", "windows", "arc", "low", "S"),
        ];
        let cov = compute_build_coverage(&b, &three);
        assert_eq!(cov.bonus["arc"].count, 2);
        assert!(cov.bonus["arc"].complete);

        // Target 0 disables the slot entirely.
        let mut b = build(&["windows"], &["geforce", "radeon", "arc"]);
        b.bonus_slots = BTreeMap::from([("arc".to_string(), 0usize)]);
        let cov = compute_build_coverage(&b, &three);
        assert!(!cov.bonus.contains_key("arc"));
        assert!(open_consoles_for_setup(&b, &[], &[], &tester).is_empty());
    }

    #[test]
    fn macos_is_bonus_on_multi_os_build() {
        assert_eq!(
            effective_primary_oses(&strs(&["windows", "linux", "macos"])),
            strs(&["windows", "linux"])
        );
        assert_eq!(
            effective_primary_oses(&strs(&["macos", "windows"])),
            strs(&["windows"])
        );
        assert_eq!(
            default_bonus_slots(&strs(&["windows", "macos"]), &strs(&["geforce", "radeon"])),
            BTreeMap::from([("macos".to_string(), 1usize)])
        );

        let b = build(&["windows", "macos"], &["geforce", "radeon"]);
        let cov = compute_build_coverage(&b, &[]);
        // macOS is not a primary bucket on this build.
        assert!(cov.by_os.contains_key("windows"));
        assert!(!cov.by_os.contains_key("macos"));
        assert_eq!(cov.bonus["macos"].count, 0);
        assert_eq!(cov.bonus["macos"].target, 1);
        assert!(!cov.complete);

        // Windows completion stands even while the macOS bonus is empty.
        let mut tests = complete_os("windows", "v1");
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.complete);
        assert!(!cov.bonus["macos"].complete);

        // A macOS test counts toward the bonus slot only.
        tests.push(test("m1", "macos", "geforce", "low", "S"));
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.bonus["macos"].count, 1);
        assert!(cov.bonus["macos"].complete);
        assert_eq!(cov.by_os["windows"]["S"].count, 2);
        assert!(cov.complete);
    }

    #[test]
    fn macos_open_consoles_via_bonus() {
        let b = build(&["windows", "macos"], &["geforce", "radeon"]);
        let tester = profile("mac-tester", "macos", "geforce", "low");
        assert_eq!(
            open_consoles_for_setup(&b, &[], &[], &tester),
            vec!["S", "X"]
        );

        let tests = vec![test("other", "macos", "radeon", "high", "X")];
        assert!(open_consoles_for_setup(&b, &tests, &[], &tester).is_empty());

        let claims = vec![claim("other", "macos", "radeon", "high", "X")];
        assert!(open_consoles_for_setup(&b, &[], &claims, &tester).is_empty());

        // A windows tester on the same build still gets the primary path.
        let win_tester = profile("win-tester", "windows", "geforce", "low");
        assert_eq!(
            open_consoles_for_setup(&b, &[], &[], &win_tester),
            vec!["S", "X"]
        );
    }

    #[test]
    fn macos_only_build_keeps_macos_primary() {
        assert_eq!(effective_primary_oses(&strs(&["macos"])), strs(&["macos"]));
        assert!(
            default_bonus_slots(&strs(&["macos"]), &strs(&["geforce", "radeon"])).is_empty()
        );

        let b = build(&["macos"], &["geforce", "radeon"]);
        let cov = compute_build_coverage(&b, &[]);
        assert!(cov.by_os.contains_key("macos"));
        assert!(!cov.complete);

        // Windows tests do not fill a macOS-primary build.
        let cov = compute_build_coverage(&b, &complete_os("windows", "v1"));
        assert_eq!(cov.by_os["macos"]["S"].count, 0);
        assert!(!cov.complete);

        // Completion requires macOS tests.
        let cov = compute_build_coverage(&b, &complete_os("macos", "v1"));
        assert!(cov.by_os["macos"]["S"].complete);
        assert!(cov.complete);

        // A macOS tester takes the primary path on this build.
        let tester = profile("mac-tester", "macos", "geforce", "low");
        assert_eq!(
            open_consoles_for_setup(&b, &[], &[], &tester),
            vec!["S", "X"]
        );
    }

    #[test]
    fn bonus_carryover_counts_only_matching_tag() {
        let mut b = build(&["windows", "macos"], &["geforce", "radeon"]);
        b.release_carryover = true;
        b.latest_release_tag = "v2".to_string();
        let old = vec![test_rec("m1", "macos", "geforce", "low", "S", "v1")];
        let cov = compute_build_coverage(&b, &old);
        assert_eq!(cov.bonus["macos"].count, 0);
        let new = vec![test_rec("m1", "macos", "geforce", "low", "S", "v2")];
        let cov = compute_build_coverage(&b, &new);
        assert_eq!(cov.bonus["macos"].count, 1);
        assert!(cov.bonus["macos"].complete);
    }

    #[test]
    fn format_coverage_line_labels() {
        // Multi-OS primary build gets per-OS labels, including linux.
        let b = build(&["windows", "linux"], &["geforce", "radeon"]);
        let tests = complete_os("windows", "v1");
        let cov = compute_build_coverage(&b, &tests);
        let line = format_coverage_line(&b, &cov, "https://example.test");
        assert!(line.contains("linux: S 0/2"), "line={line}");
        assert!(line.contains("windows: S 2/2 complete"), "line={line}");

        // Arc bonus label.
        let b = build(&["windows"], &["geforce", "radeon", "arc"]);
        let cov = compute_build_coverage(&b, &[]);
        let line = format_coverage_line(&b, &cov, "https://example.test");
        assert!(line.contains("Arc bonus 0/1"), "line={line}");
        let cov = compute_build_coverage(&b, &[test("a1", "windows", "arc", "low", "S")]);
        let line = format_coverage_line(&b, &cov, "https://example.test");
        assert!(line.contains("Arc bonus 1/1"), "line={line}");

        // macOS bonus label.
        let b = build(&["windows", "macos"], &["geforce", "radeon"]);
        let cov = compute_build_coverage(&b, &[]);
        let line = format_coverage_line(&b, &cov, "https://example.test");
        assert!(line.contains("macOS bonus 0/1"), "line={line}");
        let cov = compute_build_coverage(&b, &[test("m1", "macos", "geforce", "low", "S")]);
        let line = format_coverage_line(&b, &cov, "https://example.test");
        assert!(line.contains("macOS bonus 1/1"), "line={line}");

        // Combined build carries every label at once.
        let b = build(
            &["windows", "linux", "macos"],
            &["geforce", "radeon", "arc"],
        );
        let cov = compute_build_coverage(&b, &[]);
        let line = format_coverage_line(&b, &cov, "https://example.test");
        assert!(line.contains("linux:"), "line={line}");
        assert!(line.contains("windows:"), "line={line}");
        assert!(line.contains("Arc bonus 0/1"), "line={line}");
        assert!(line.contains("macOS bonus 0/1"), "line={line}");
    }

    #[test]
    fn bonus_override_both_keys() {
        let mut b = build(&["windows", "macos"], &["geforce", "radeon", "arc"]);
        b.bonus_slots = BTreeMap::from([
            ("macos".to_string(), 2usize),
            ("arc".to_string(), 1usize),
        ]);

        let mut tests = complete_os("windows", "v1");
        tests.push(test("m1", "macos", "geforce", "low", "S"));
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.bonus["macos"].target, 2);
        assert_eq!(cov.bonus["macos"].count, 1);
        assert!(!cov.bonus["macos"].complete);
        assert_eq!(cov.bonus["arc"].target, 1);
        assert!(cov.complete, "primary completion ignores bonus slots");

        tests.push(test("a1", "windows", "arc", "low", "S"));
        let cov = compute_build_coverage(&b, &tests);
        assert!(cov.bonus["arc"].complete);

        // Open-consoles honours both targets independently.
        let mac_tester = profile("mac-tester", "macos", "geforce", "low");
        let mac_tests = vec![test("other", "macos", "geforce", "low", "S")];
        assert_eq!(
            open_consoles_for_setup(&b, &mac_tests, &[], &mac_tester),
            vec!["S", "X"]
        );
        let arc_tester = profile("arc-tester", "windows", "arc", "mid");
        let arc_tests = vec![test("other", "windows", "arc", "low", "S")];
        assert!(open_consoles_for_setup(&b, &arc_tests, &[], &arc_tester).is_empty());
    }

    #[test]
    fn bonus_unknown_keys_current_semantics() {
        // Current behaviour (pinned here): resolved_bonus_slots inserts
        // any non-zero key verbatim (trimmed/lowercased) instead of
        // ignoring unknown keys, and such slots never block primary
        // completion. Keys that match no OS/GPU string count zero.
        let mut b = build(&["windows"], &["geforce", "radeon"]);
        b.bonus_slots = BTreeMap::from([("bogus".to_string(), 2usize)]);
        let tests = complete_os("windows", "v1");
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.bonus["bogus"].count, 0);
        assert_eq!(cov.bonus["bogus"].target, 2);
        assert!(!cov.bonus["bogus"].complete);
        assert!(cov.complete, "unknown bonus slot must not block primary");

        // Zero removes / never creates the key.
        b.bonus_slots = BTreeMap::from([("bogus".to_string(), 0usize)]);
        let cov = compute_build_coverage(&b, &tests);
        assert!(!cov.bonus.contains_key("bogus"));

        // Keys are trimmed and lowercased before insertion, so a
        // decorated ` Arc ` key lands on the canonical `arc` slot even
        // on a build whose gpu_support never enables arc.
        b.bonus_slots = BTreeMap::from([(" Arc ".to_string(), 2usize)]);
        let cov = compute_build_coverage(&b, &tests);
        assert_eq!(cov.bonus["arc"].target, 2);
        assert_eq!(cov.bonus["arc"].count, 0);

        // The fallback matcher counts tests whose normalized OS or GPU
        // equals the unknown key, so a `linux` bonus key counts linux
        // tests even though linux is already a primary OS here.
        let mut b = build(&["windows", "linux"], &["geforce", "radeon"]);
        b.bonus_slots = BTreeMap::from([("linux".to_string(), 1usize)]);
        let linux_tests = vec![test("l1", "linux", "geforce", "low", "S")];
        let cov = compute_build_coverage(&b, &linux_tests);
        assert_eq!(cov.bonus["linux"].count, 1);
        assert!(cov.bonus["linux"].complete);
        let _ = claim_refs(&[]);
        let _ = test_refs(&linux_tests);
    }
}
