// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_env, ensure_runtime_exe, exe_dir_of, game_dir_of, standard_execute_args};
use crate::adapter::{
    AttachStrategy, FamilyAdapter, LaunchPlan, ModScanReport, PortFamily, RunContext, RunnerError,
};
use crate::mod_scan::scan_mods_with_manifests;

pub struct VictoryAdapter;

impl FamilyAdapter for VictoryAdapter {
    fn family(&self) -> PortFamily {
        PortFamily::Victory
    }

    fn default_env_prefixes(&self) -> &'static [&'static str] {
        &["VICTORY_", "VICTORYX_", "BOGDY_"]
    }

    fn build_launch_plan(&self, ctx: &RunContext) -> Result<LaunchPlan, RunnerError> {
        let build_pin_verification = ensure_runtime_exe(ctx)?;
        let exe_dir = exe_dir_of(ctx);
        let mut env = base_env(ctx);
        let data = ctx.run_dir.to_string_lossy().into_owned();
        env.push(("VICTORY_DATA_DIR".to_string(), data.clone()));
        env.push(("BOGDY_DATA_DIR".to_string(), data));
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
            preflight_issues: Vec::new(),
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
