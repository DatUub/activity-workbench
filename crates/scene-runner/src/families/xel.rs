// SPDX-License-Identifier: GPL-3.0-or-later
use super::{base_env, ensure_runtime_exe, exe_dir_of, game_dir_of};
use crate::adapter::{
    AttachStrategy, FamilyAdapter, LaunchPlan, ModScanReport, PortFamily, RunContext, RunnerError,
};
use crate::mod_scan::scan_mods_with_manifests;

pub struct XelAdapter(pub PortFamily);

impl FamilyAdapter for XelAdapter {
    fn family(&self) -> PortFamily {
        self.0
    }

    fn default_env_prefixes(&self) -> &'static [&'static str] {
        if self.0 == PortFamily::Xcl {
            &["XCL_"]
        } else {
            &["XEL_"]
        }
    }

    fn build_launch_plan(&self, ctx: &RunContext) -> Result<LaunchPlan, RunnerError> {
        let build_pin_verification = ensure_runtime_exe(ctx)?;
        let stem = ctx
            .exe_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if stem == "xeleration" {
            return Err(RunnerError::InvalidExecutable(
                "xeleration.exe does not match the XEL/XCL runtime contract".to_string(),
            ));
        }

        let is_xcl = self.0 == PortFamily::Xcl;
        let prefix = if is_xcl { "XCL" } else { "XEL" };
        let stop_file = ctx.run_dir.join(format!("{}-stop", prefix.to_ascii_lowercase()));
        let mut env = base_env(ctx);
        env.push((
            format!("{prefix}_DATA_ROOT"),
            ctx.run_dir.to_string_lossy().into_owned(),
        ));
        env.push((
            format!("{prefix}_STOP_FILE"),
            stop_file.to_string_lossy().into_owned(),
        ));
        if let Some(ref cache_dir) = ctx.cache_profile_dir {
            env.push((
                format!("{prefix}_DXIL_CACHE"),
                cache_dir.join("cache").to_string_lossy().into_owned(),
            ));
        }

        // XEL/XCL takes `run <game> [-- <title args>]` with NO `--execute`.
        let mut args = vec![
            "run".to_string(),
            ctx.game_exe.to_string_lossy().into_owned(),
        ];
        if !ctx.title_args.is_empty() {
            args.push("--".to_string());
            args.extend(ctx.title_args.iter().cloned());
        }

        Ok(LaunchPlan {
            family: self.0,
            exe_path: ctx.exe_path.clone(),
            cwd: ctx.run_dir.clone(),
            args,
            env,
            attach: AttachStrategy::XelChildHostPid {
                stop_file_env: format!("{prefix}_STOP_FILE"),
                prepare_wait_secs: 3 * 3600,
                stop_grace_secs: 60,
            },
            phase: ctx.phase,
            pre_map_timeout_secs: 3 * 3600,
            startup_timeout_secs: 360,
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
