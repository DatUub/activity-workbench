// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_env, ensure_runtime_exe, exe_dir_of, game_dir_of, standard_execute_args};
use crate::adapter::{
    AttachStrategy, FamilyAdapter, LaunchPlan, ModScanReport, PortFamily, RunContext, RunPhase,
    RunnerError,
};
use crate::mod_scan::scan_mods_with_manifests;

pub struct SixmoonAdapter;

impl FamilyAdapter for SixmoonAdapter {
    fn family(&self) -> PortFamily {
        PortFamily::Sixmoon
    }

    fn default_env_prefixes(&self) -> &'static [&'static str] {
        &["SIXMOON_"]
    }

    fn build_launch_plan(&self, ctx: &RunContext) -> Result<LaunchPlan, RunnerError> {
        let build_pin_verification = ensure_runtime_exe(ctx)?;
        let exe_dir = exe_dir_of(ctx);
        let mut env = base_env(ctx);
        env.push((
            "SIXMOON_DATA_DIR".to_string(),
            ctx.run_dir.to_string_lossy().into_owned(),
        ));
        // Sixmoon explicitly separates `play` (preparation) from `run --execute`.
        let args = match ctx.phase {
            RunPhase::PreMap | RunPhase::CacheWarmup => vec![
                "play".to_string(),
                ctx.game_exe.to_string_lossy().into_owned(),
                "--console".to_string(),
                ctx.console.cli_flag_value().to_string(),
            ],
            RunPhase::MeasuredFlight => standard_execute_args(ctx),
        };
        Ok(LaunchPlan {
            family: self.family(),
            exe_path: ctx.exe_path.clone(),
            cwd: exe_dir,
            args,
            env,
            attach: AttachStrategy::EarlyCreateRemoteThread,
            phase: ctx.phase,
            pre_map_timeout_secs: 600,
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
