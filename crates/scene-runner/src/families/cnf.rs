// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    base_env, ensure_runtime_exe, exe_dir_of, game_dir_of, maybe_rdna4_issue, standard_execute_args,
};
use crate::adapter::{
    AttachStrategy, FamilyAdapter, IssueSeverity, LaunchPlan, ModScanReport, PortFamily,
    PreFlightIssue, RunContext, RunnerError,
};
use crate::mod_scan::scan_mods_with_manifests;

pub struct CnfAdapter;

impl FamilyAdapter for CnfAdapter {
    fn family(&self) -> PortFamily {
        PortFamily::Cnf
    }

    fn default_env_prefixes(&self) -> &'static [&'static str] {
        &["LARP_", "CNF_"]
    }

    fn build_launch_plan(&self, ctx: &RunContext) -> Result<LaunchPlan, RunnerError> {
        let build_pin_verification = ensure_runtime_exe(ctx)?;
        let exe_dir = exe_dir_of(ctx);
        let mut env = base_env(ctx);
        env.push((
            "LARP_DATA_DIR".to_string(),
            ctx.run_dir.to_string_lossy().into_owned(),
        ));
        let mut issues = Vec::new();
        // CNF zip places shader-replace beside target/, one level above target/release.
        let beside = exe_dir.join("shader-replace");
        let parent_sr = exe_dir.parent().map(|p| p.join("shader-replace"));
        if beside.is_dir() {
            env.push((
                "LARP_SHADER_REPLACE".to_string(),
                beside.to_string_lossy().into_owned(),
            ));
        } else if let Some(sr) = parent_sr.filter(|p| p.is_dir()) {
            env.push((
                "LARP_SHADER_REPLACE".to_string(),
                sr.to_string_lossy().into_owned(),
            ));
        } else {
            issues.push(PreFlightIssue {
                code: "cnf_missing_shader_replace".to_string(),
                severity: IssueSeverity::Blocking,
                message: "Could not locate CNF shader-replace folder beside exe or one directory above.".to_string(),
            });
        }
        if let Some(i) = maybe_rdna4_issue(ctx) {
            issues.push(i);
        }
        Ok(LaunchPlan {
            family: self.family(),
            exe_path: ctx.exe_path.clone(),
            cwd: exe_dir,
            args: standard_execute_args(ctx),
            env,
            attach: AttachStrategy::EarlyCreateRemoteThread,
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
