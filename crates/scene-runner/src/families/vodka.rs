// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    base_env, ensure_runtime_exe, exe_dir_of, game_dir_of, maybe_rdna4_issue, standard_execute_args,
};
use crate::adapter::{
    AttachStrategy, FamilyAdapter, IssueSeverity, LaunchPlan, ModScanReport, PortFamily,
    PreFlightIssue, RunContext, RunnerError,
};
use crate::mod_scan::scan_mods_with_manifests;

pub struct VodkaAdapter;

impl FamilyAdapter for VodkaAdapter {
    fn family(&self) -> PortFamily {
        PortFamily::Vodka
    }

    fn default_env_prefixes(&self) -> &'static [&'static str] {
        &["LARP_", "VODKA_"]
    }

    fn build_launch_plan(&self, ctx: &RunContext) -> Result<LaunchPlan, RunnerError> {
        let build_pin_verification = ensure_runtime_exe(ctx)?;
        let exe_dir = exe_dir_of(ctx);
        let mut issues = Vec::new();
        for required in ["shader-replace", "D3D12", "fsr"] {
            if !exe_dir.join(required).exists() {
                issues.push(PreFlightIssue {
                    code: format!("vodka_missing_{}", required.to_ascii_lowercase().replace('-', "_")),
                    severity: IssueSeverity::Blocking,
                    message: format!(
                        "Missing vendor bootstrap folder '{required}' beside {}; run vendor scripts/get-runtimes.ps1 first.",
                        ctx.exe_path.display()
                    ),
                });
            }
        }
        if let Some(i) = maybe_rdna4_issue(ctx) {
            issues.push(i);
        }
        let mut env = base_env(ctx);
        env.push((
            "LARP_DATA_DIR".to_string(),
            ctx.run_dir.to_string_lossy().into_owned(),
        ));
        Ok(LaunchPlan {
            family: self.family(),
            exe_path: ctx.exe_path.clone(),
            cwd: exe_dir,
            args: standard_execute_args(ctx),
            env,
            // Stage B-2 verified vodka-rdna lacks on_title_mapped / LOAD_DLLS.
            attach: AttachStrategy::HooksOnly {
                reason: "vodka-rdna lineage lacks on_title_mapped callback; direct-boot patches skipped by port contract".to_string(),
            },
            phase: ctx.phase,
            pre_map_timeout_secs: 60,
            startup_timeout_secs: 300,
            cache_profile_dir: ctx.cache_profile_dir.clone(),
            enable_present_stall_watch: false,
            preflight_issues: issues,
            build_pin_verification,
        })
    }

    fn scan_mods(&self, ctx: &RunContext) -> ModScanReport {
        scan_mods_with_manifests(
            &game_dir_of(ctx),
            &exe_dir_of(ctx),
            ctx.mods_dir.as_deref(),
            ctx.allow_diagnostic_mods,
            &ctx.mod_manifests,
        )
    }
}
