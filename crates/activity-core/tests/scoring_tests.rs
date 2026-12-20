// SPDX-License-Identifier: GPL-3.0-or-later
//! Rust port of all 14 test classes from `activity-bot/tests/test_scoring.py`.

use activity_core::scoring::{
    assign_ranks, blend_vendor_estimates, canonical_console, canonical_rig, compute_composite_score,
    cpu_weight, estimate_gamma, fit_model, fps_from_y_ceiling, fps_from_y_log, fps_from_y_sat_log,
    graphics_component, inverse_transform, normalize_observations, performance_component,
    predict_ref_fps_from_model, predict_ref_fps_naive, rig_tier, rig_vendor, saturation_weight,
    spearman_rho, transform_y, version_era_from_title, y_ceiling, y_log, y_sat_log, FitConfig,
    Observation, TransformGroup, F_CAP, F_SAT, HUBER_DELTA,
};
use std::collections::BTreeMap;

const ANCHOR: &str = "NVIDIA RTX 5050 Laptop 8 GB";
const FAST: &str = "NVIDIA RTX 5070 Ti 16 GB";
const SLOW: &str = "NVIDIA RTX 3050 8 GB";
const AMD_RIG: &str = "AMD RX 7800 XT 16 GB";
const AMD_9070: &str = "AMD Radeon RX 9070 XT";
const MID_RIG: &str = "NVIDIA RTX 4060 8 GB";
const RIG5090: &str = "NVIDIA RTX 5090 32 GB";
const RIG5070: &str = "NVIDIA RTX 5070 12 GB";

fn obs(build: &str, rig: &str, fps: f64) -> Observation {
    Observation::make(build, fps, rig, "Xbox Series S", Some("unknown"), None, "fairbench", None)
}

fn obs_full(
    build: &str,
    rig: &str,
    fps: f64,
    console: &str,
    kit: &str,
    util: Option<f64>,
    title: Option<&str>,
) -> Observation {
    Observation::make(build, fps, rig, console, None, title, kit, util)
}

fn fps_at(beta: f64, alpha: f64) -> f64 {
    fps_from_y_sat_log(beta + alpha).unwrap()
}

fn fps_at_ceiling(beta: f64, alpha: f64) -> f64 {
    fps_from_y_ceiling(beta + alpha, F_CAP).unwrap()
}

fn synthetic_grid(noise: f64) -> (Vec<Observation>, Vec<(&'static str, f64)>, Vec<(&'static str, f64)>) {
    let betas = vec![
        ("b1", 10.0f64.ln()),
        ("b2", 14.0f64.ln()),
        ("b3", 18.0f64.ln()),
        ("b4", 12.0f64.ln()),
        ("b5", 16.0f64.ln()),
        ("b6", 20.0f64.ln()),
    ];
    let alphas = vec![(ANCHOR, 0.0), (FAST, 0.8), (SLOW, -0.35), (AMD_RIG, 0.55)];
    let mut out = Vec::new();
    let mut idx = 0usize;
    for &(build, beta) in &betas {
        for &(rig, alpha) in &alphas {
            idx += 1;
            let mut fps = fps_at(beta, alpha);
            if noise > 0.0 {
                fps *= 1.0 + noise * (idx as f64 * 7.3).sin();
            }
            out.push(obs(build, rig, fps));
        }
    }
    (out, betas, alphas)
}

fn synthetic_ceiling_grid() -> (Vec<Observation>, Vec<(&'static str, f64)>) {
    let betas = vec![
        ("b1", 2.6),
        ("b2", 3.0),
        ("b3", 3.4),
        ("b4", 2.9),
        ("b5", 3.2),
        ("b6", 3.7),
    ];
    let alphas = vec![(ANCHOR, 0.0), (FAST, -1.3), (SLOW, 0.5), (AMD_RIG, -0.9)];
    let mut out = Vec::new();
    for &(build, beta) in &betas {
        for &(rig, alpha) in &alphas {
            out.push(obs(build, rig, fps_at_ceiling(beta, alpha)));
        }
    }
    (out, betas)
}

fn skey(build: &str, era: &str, console: &str, kit: &str) -> (String, String, String, String) {
    (build.into(), era.into(), console.into(), kit.into())
}

#[test]
fn canonicalization_matches_python() {
    assert_eq!(
        canonical_rig(Some("NVIDIA RTX 5070 Ti 16 GB (desktop)")),
        "NVIDIA RTX 5070 Ti 16 GB"
    );
    assert_eq!(
        canonical_rig(Some("nvidia rtx 5070 ti 16 gb (desktop)")),
        "NVIDIA RTX 5070 Ti 16 GB"
    );
    assert_ne!(
        canonical_rig(Some("NVIDIA RTX 5050 Laptop 8 GB")),
        canonical_rig(Some("NVIDIA RTX 5050 8 GB"))
    );
    assert_eq!(rig_vendor(FAST), "nvidia");
    assert_eq!(rig_vendor(AMD_9070), "amd");
    assert_eq!(rig_vendor(AMD_RIG), "amd");
    assert_eq!(version_era_from_title(Some("vodka v0.7.6 fair run")), "0.7.6");
    assert_eq!(version_era_from_title(Some("Dagorhir 0.2.0 (4475ef2)")), "0.2.0");
    assert_eq!(version_era_from_title(Some("mothercore v0.3.1-rc.3 fair run")), "0.3.1-rc.3");
    assert_eq!(version_era_from_title(Some("SHADDER v10.0 fair run")), "10.0");
    assert_eq!(version_era_from_title(Some("MiniXS fair run")), "unknown");
    assert_eq!(version_era_from_title(None), "unknown");
    assert_eq!(canonical_console(Some("series-x")), "Xbox Series X");
    assert_eq!(canonical_console(Some("Xbox Series S")), "Xbox Series S");
}

#[test]
fn tier_mapping_and_priors() {
    for rig in [
        "NVIDIA RTX 5050 Laptop 8 GB",
        "NVIDIA RTX 5050 8 GB",
        "NVIDIA RTX 5060 8 GB",
        "NVIDIA RTX 3060 12 GB",
        "Intel Arc B580 12 GB",
        "AMD Radeon 890M Graphics",
        "AMD Radeon(TM) 890M Graphics",
    ] {
        assert_eq!(rig_tier(rig), "Low", "{rig}");
    }
    assert_eq!(rig_tier("NVIDIA RTX 4070 12 GB"), "Mid");
    assert_eq!(rig_tier(RIG5070), "Mid");
    assert_eq!(rig_tier(AMD_RIG), "Mid");
    assert_eq!(rig_tier(FAST), "High");
    assert_eq!(rig_tier(AMD_9070), "High");
    assert_eq!(rig_tier("NVIDIA RTX 5080 16 GB"), "High");
    assert_eq!(rig_tier("NVIDIA RTX 4090"), "High");
    assert_eq!(rig_tier(RIG5090), "High");
    assert_ne!(rig_tier(FAST), rig_tier(RIG5070));
    assert_eq!(TransformGroup::SatLog.default_prior("Low"), 0.0);
    assert_eq!(TransformGroup::SatLog.default_prior("Mid"), 0.55);
    assert_eq!(TransformGroup::SatLog.default_prior("High"), 0.80);
    assert_eq!(rig_tier(ANCHOR), "Low");
}

#[test]
fn transforms_roundtrip_and_caps() {
    for fps in [0.5, 3.0, 9.0, 20.0, 30.0, 45.0, 55.0] {
        let back = fps_from_y_sat_log(y_sat_log(fps, F_SAT).unwrap()).unwrap();
        assert!((back - fps).abs() < 0.05);
    }
    assert_eq!(y_sat_log(57.2, F_SAT), y_sat_log(55.0, F_SAT));
    assert_eq!(y_sat_log(100.0, F_SAT), Some(55.0f64.ln()));
    assert_eq!(y_sat_log(0.01, F_SAT), Some(0.2f64.ln()));
    assert_eq!(saturation_weight(None), 1.0);
    assert_eq!(saturation_weight(Some(53.9)), 1.0);
    assert_eq!(saturation_weight(Some(54.0)), 0.35);
    assert_eq!(HUBER_DELTA, 0.18);
    assert!((transform_y(20.0, "sat_log_huber", F_CAP, F_SAT).unwrap() - 20.0f64.ln()).abs() < 1e-12);
    assert!((inverse_transform(y_sat_log(30.0, F_SAT).unwrap(), "sat_log", F_CAP, F_SAT).unwrap() - 30.0).abs() < 1e-9);
    for fps in [3.0, 9.0, 20.0, 30.0, 45.0, 59.0] {
        let back = fps_from_y_ceiling(y_ceiling(fps, F_CAP).unwrap(), F_CAP).unwrap();
        assert!((back - fps).abs() < 0.05);
    }
    assert_eq!(y_ceiling(61.0, F_CAP), y_ceiling(100.0, F_CAP));
    assert!((fps_from_y_log(y_log(25.0).unwrap()).unwrap() - 25.0).abs() < 1e-9);
}

#[test]
fn ground_truth_recovery_sat_log_and_ceiling() {
    let (data, betas, alphas) = synthetic_grid(0.015);
    let model = fit_model(&data, &FitConfig::default());
    assert_eq!(model.transform, "sat_log");
    assert_eq!(model.f_sat, 55.0);
    for (rig, truth) in alphas {
        if rig == ANCHOR {
            continue;
        }
        let info = &model.rigs[rig];
        assert!((info.alpha_mle.unwrap() - truth).abs() < 0.15);
        assert!((info.multiplier_vs_anchor.unwrap() - info.alpha_final.exp()).abs() < 1e-9);
    }
    for (build, beta) in betas {
        let entry = &model.strata[&skey(build, "unknown", "Xbox Series S", "fairbench")];
        let true_fps = beta.exp();
        assert!((entry.ref_fps_pooled.unwrap() - true_fps).abs() < true_fps * 0.08);
    }

    let (cdata, cbetas) = synthetic_ceiling_grid();
    let ceil_cfg = FitConfig {
        transform: "excess_time_ceiling".into(),
        ..FitConfig::default()
    };
    let log_cfg = FitConfig {
        transform: "log".into(),
        ..FitConfig::default()
    };
    let ceil_m = fit_model(&cdata, &ceil_cfg);
    let log_m = fit_model(&cdata, &log_cfg);
    let mut ceil_errs = Vec::new();
    let mut log_errs = Vec::new();
    for (build, beta) in cbetas {
        let true_fps = fps_from_y_ceiling(beta, F_CAP).unwrap();
        let k = skey(build, "unknown", "Xbox Series S", "fairbench");
        ceil_errs.push((ceil_m.strata[&k].ref_fps_pooled.unwrap() - true_fps).abs() / true_fps);
        log_errs.push((log_m.strata[&k].ref_fps_pooled.unwrap() - true_fps).abs() / true_fps);
    }
    assert!(ceil_errs.iter().copied().fold(0.0, f64::max) < 0.03);
    assert!(
        (ceil_errs.iter().sum::<f64>() / ceil_errs.len() as f64)
            < (log_errs.iter().sum::<f64>() / log_errs.len() as f64)
    );
}

#[test]
fn series_separation_and_unpaired_sx_exclusion() {
    let mut data = Vec::new();
    let gamma_true = 0.30;
    for (idx, beta) in [9.0f64.ln(), 12.0f64.ln(), 15.0f64.ln(), 11.0f64.ln()]
        .into_iter()
        .enumerate()
    {
        let b = format!("pair{idx}");
        for (rig, alpha) in [(ANCHOR, 0.0), (FAST, 0.8)] {
            data.push(obs_full(&b, rig, fps_at(beta, alpha), "Xbox Series S", "fairbench", None, None));
            data.push(obs_full(
                &b,
                rig,
                fps_at(beta, alpha + gamma_true),
                "Xbox Series X",
                "fairbench",
                None,
                None,
            ));
        }
    }
    let norm = normalize_observations(&data, "sat_log", F_CAP, F_SAT);
    let (gamma, diffs) = estimate_gamma(&norm);
    assert!(diffs.len() >= 6);
    assert!((gamma.unwrap() - gamma_true).abs() < 0.08);
    let model = fit_model(&data, &FitConfig::default());
    assert!((model.gamma.unwrap() - gamma_true).abs() < 0.08);
    assert!((model.strata[&skey("pair0", "unknown", "Xbox Series S", "fairbench")].ref_fps_pooled.unwrap() - 9.0).abs() < 1.0);

    let mut unpaired = Vec::new();
    for (idx, beta) in [12.0f64.ln(), 15.0f64.ln(), 18.0f64.ln()].into_iter().enumerate() {
        let b = format!("ssonly{idx}");
        unpaired.push(obs(&b, ANCHOR, fps_at(beta, 0.0)));
        unpaired.push(obs(&b, FAST, fps_at(beta, 0.8)));
    }
    let sx_obs = obs_full("sxonly", FAST, 30.0, "Xbox Series X", "fairbench", None, None);
    unpaired.push(sx_obs.clone());
    let u_model = fit_model(&unpaired, &FitConfig::default());
    assert!(u_model.gamma.is_none());
    assert!(!u_model.strata.contains_key(&skey("sxonly", "unknown", "Xbox Series X", "fairbench")));
    assert!(predict_ref_fps_from_model(&u_model, &[sx_obs]).is_none());
}

#[test]
fn kit_isolation_and_cpu_bound_downweight() {
    let mut data = Vec::new();
    for (idx, r) in [12.0f64, 16.0, 20.0, 14.0].into_iter().enumerate() {
        let b = format!("kit{idx}");
        let beta = r.ln();
        data.push(obs_full(&b, ANCHOR, fps_at(beta, 0.0), "Xbox Series S", "fairbench", None, None));
        data.push(obs_full(&b, FAST, fps_at(beta, 0.8), "Xbox Series S", "fairbench", None, None));
        data.push(obs_full(&b, ANCHOR, fps_at(beta - 0.9, 0.0), "Xbox Series S", "oldtest", None, None));
        data.push(obs_full(&b, FAST, fps_at(beta - 0.9, 0.8), "Xbox Series S", "oldtest", None, None));
    }
    let fair = fit_model(&data, &FitConfig::default());
    let old = fit_model(
        &data,
        &FitConfig {
            kits: vec!["oldtest".into()],
            ..FitConfig::default()
        },
    );
    let fair_fps = fair.strata[&skey("kit0", "unknown", "Xbox Series S", "fairbench")].ref_fps_pooled.unwrap();
    let old_fps = old.strata[&skey("kit0", "unknown", "Xbox Series S", "oldtest")].ref_fps_pooled.unwrap();
    assert!((fair_fps - 12.0).abs() < 1.0);
    assert!(fair_fps - old_fps > 5.0);

    assert_eq!(cpu_weight(None), (1.0, false));
    assert_eq!(cpu_weight(Some(65.0)), (1.0, false));
    assert_eq!(cpu_weight(Some(30.0)), (0.25, true));
    assert!((cpu_weight(Some(47.5)).0 - 0.625).abs() < 1e-12);

    let build_cpu = |util: Option<f64>| {
        let mut d = Vec::new();
        for (idx, r) in [10.0f64, 14.0, 18.0, 12.0].into_iter().enumerate() {
            let b = format!("clean{idx}");
            let beta = r.ln();
            d.push(obs(&b, ANCHOR, fps_at(beta, 0.0)));
            d.push(obs(&b, FAST, fps_at(beta, 0.8)));
        }
        let bt = 9.0f64.ln();
        d.push(obs("target", ANCHOR, fps_at(bt, 0.0)));
        d.push(obs_full("target", FAST, fps_at(bt, 1.65), "Xbox Series S", "fairbench", util, None));
        d
    };
    let weighted = fit_model(&build_cpu(Some(40.0)), &FitConfig::default());
    let plain = fit_model(&build_cpu(None), &FitConfig::default());
    let aw = weighted.rigs[FAST].alpha_mle.unwrap();
    let ap = plain.rigs[FAST].alpha_mle.unwrap();
    assert!((aw - 0.8).abs() < (ap - 0.8).abs());
    assert!(weighted.strata[&skey("target", "unknown", "Xbox Series S", "fairbench")].cpu_bound);
}

#[test]
fn cold_start_gate_and_vendor_asymmetry() {
    let mut few = Vec::new();
    for (idx, r) in [12.0f64, 16.0].into_iter().enumerate() {
        let b = format!("few{idx}");
        let beta = r.ln();
        few.push(obs(&b, ANCHOR, fps_at(beta, 0.0)));
        few.push(obs(&b, MID_RIG, fps_at(beta, 0.35)));
    }
    few.push(obs("lonely", MID_RIG, fps_at(13.0f64.ln(), 0.35)));
    let m_few = fit_model(&few, &FitConfig::default());
    let info = &m_few.rigs[MID_RIG];
    assert!(!info.calibrated);
    assert_eq!(info.n_overlap, 2);
    assert!((info.alpha_final - info.alpha_prior).abs() < (info.alpha_mle.unwrap() - info.alpha_prior).abs());
    assert!(m_few.strata[&skey("lonely", "unknown", "Xbox Series S", "fairbench")].provisional);

    let mut over = Vec::new();
    for (idx, r) in [10.0f64, 14.0, 18.0, 12.0, 16.0].into_iter().enumerate() {
        let b = format!("over{idx}");
        let beta = r.ln();
        over.push(obs(&b, ANCHOR, fps_at(beta, 0.0)));
        over.push(obs(&b, MID_RIG, fps_at(beta, 0.35)));
    }
    assert!(fit_model(&over, &FitConfig::default()).rigs[MID_RIG].calibrated);

    let mut asym_data = Vec::new();
    for (idx, r) in [10.0f64, 13.0, 16.0].into_iter().enumerate() {
        let b = format!("cal{idx}");
        let beta = r.ln();
        asym_data.push(obs(&b, ANCHOR, fps_at(beta, 0.0)));
        asym_data.push(obs(&b, AMD_9070, fps_at(beta, 0.8)));
        asym_data.push(obs(&b, FAST, fps_at(beta, 1.0)));
    }
    asym_data.push(obs("asym", AMD_9070, fps_at(22.0f64.ln(), 0.8)));
    asym_data.push(obs("asym", FAST, fps_at(7.0f64.ln(), 1.0)));
    let m_asym = fit_model(&asym_data, &FitConfig::default());
    let entry = &m_asym.strata[&skey("asym", "unknown", "Xbox Series S", "fairbench")];
    assert!(entry.vendor_asymmetric);
    assert!(entry.ref_fps_blended.unwrap() > 7.0 && entry.ref_fps_blended.unwrap() < 16.0);

    let (outlier, asym, diff) = blend_vendor_estimates(Some(10.0), Some(55.0), "sat_log", F_CAP, 0.37, F_SAT);
    let (solid, _, _) = blend_vendor_estimates(Some(30.0), Some(32.0), "sat_log", F_CAP, 0.37, F_SAT);
    assert!(asym && diff.unwrap() > 0.37);
    assert!(outlier.unwrap() < solid.unwrap());
    let ranks = assign_ranks(&[("outlier", outlier), ("solid", solid)]);
    assert_eq!(ranks["solid"], 1);
}

#[test]
fn four_part_score_saturated_only_and_exact_versions() {
    let mut gates = BTreeMap::new();
    gates.insert("g1".into(), "fail".into());
    gates.insert("g2".into(), "fail".into());
    gates.insert("g3".into(), "fail".into());
    gates.insert("g4".into(), "fail".into());
    assert_eq!(graphics_component(Some(90.0), Some(&gates), false), Some(84.0));
    assert_eq!(graphics_component(Some(90.0), Some(&gates), true), Some(90.0));
    let mut hold = BTreeMap::new();
    hold.insert("g1".into(), "hold".into());
    hold.insert("g2".into(), "hold".into());
    assert_eq!(graphics_component(Some(90.0), Some(&hold), false), Some(90.0));

    let res = compute_composite_score(Some(15.0), Some(100.0), Some(100.0), Some(100.0), None, false);
    assert!((res.exact.unwrap() - 83.75).abs() < 1e-9);
    assert_eq!(res.value, Some(84));
    assert_eq!(performance_component(Some(45.0)), Some(100.0));

    let mut bg = Vec::new();
    for idx in 0..3 {
        let b = format!("cal{idx}");
        bg.push(obs(&b, ANCHOR, 15.0));
        bg.push(obs(&b, RIG5090, fps_at(15.0f64.ln(), 0.8)));
    }
    bg.push(obs("vivi-like", RIG5090, 57.2));
    bg.push(obs("victory-like", RIG5090, 57.6));
    bg.push(obs("victory-like", FAST, 53.2));
    bg.push(obs("calm", RIG5090, 40.0));
    let m_sat = fit_model(&bg, &FitConfig::default());
    assert!(m_sat.strata[&skey("vivi-like", "unknown", "Xbox Series S", "fairbench")].saturated_only);
    assert!(m_sat.strata[&skey("victory-like", "unknown", "Xbox Series S", "fairbench")].saturated_only);
    assert!(!m_sat.strata[&skey("calm", "unknown", "Xbox Series S", "fairbench")].saturated_only);

    let titled = vec![
        obs_full("vodka", ANCHOR, 24.3, "Xbox Series S", "fairbench", None, Some("vodka v0.7.0 fair run")),
        obs_full("vodka", ANCHOR, 29.6, "Xbox Series S", "fairbench", None, Some("vodka v0.7.6 fair run")),
        obs_full("mothercore", ANCHOR, 20.0, "Xbox Series S", "fairbench", None, Some("mothercore v0.3.1")),
        obs_full("mothercore", ANCHOR, 22.0, "Xbox Series S", "fairbench", None, Some("mothercore v0.3.1-rc.3")),
    ];
    let m_ver = fit_model(&titled, &FitConfig::default());
    assert!(m_ver.strata.contains_key(&skey("vodka", "0.7.0", "Xbox Series S", "fairbench")));
    assert!(m_ver.strata.contains_key(&skey("vodka", "0.7.6", "Xbox Series S", "fairbench")));
    assert!(m_ver.strata.contains_key(&skey("mothercore", "0.3.1-rc.3", "Xbox Series S", "fairbench")));
}

#[test]
fn baselines_anchor_spearman_and_bit_identical_determinism() {
    let mut train = Vec::new();
    for (idx, r) in [12.0f64, 16.0, 20.0].into_iter().enumerate() {
        let b = format!("n{idx}");
        train.push(obs(&b, ANCHOR, fps_at(r.ln(), 0.0)));
        train.push(obs(&b, FAST, fps_at(r.ln(), 0.8)));
    }
    let pred = predict_ref_fps_naive(&train, &[obs("t", FAST, fps_at(15.0f64.ln(), 0.8))], ANCHOR, &["fairbench"]);
    assert!((pred.unwrap() - 15.0).abs() < 2.5);

    let (data, _, _) = synthetic_grid(0.015);
    let mut rev = data.clone();
    rev.reverse();
    let cfg = FitConfig::default();
    let m1 = fit_model(&data, &cfg);
    let m2 = fit_model(&rev, &cfg);
    assert_eq!(m1.alphas, m2.alphas);
    assert_eq!(m1.strata, m2.strata);
    assert_eq!(m1.rigs, m2.rigs);
    assert!((spearman_rho(&[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]).unwrap() - 1.0).abs() < 1e-12);
    assert!(spearman_rho(&[(1.0, f64::NAN), (2.0, 2.0)]).is_none());
}
