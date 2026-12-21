// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-family `FamilyAdapter` implementations grounded in Stage A / B / B-2 / B-3 evidence.

pub mod cnf;
pub mod jaxe;
pub mod larp;
pub mod larp_neo;
pub mod legend;
pub mod mandy;
pub mod sixmoon;
pub mod vesper;
pub mod victory;
pub mod vodka;
pub mod xel;

use crate::adapter::{
    clean_inherited_env, is_gui_launcher_exe, FamilyAdapter, IssueSeverity, PortFamily,
    PreFlightIssue, RunContext, RunnerError,
};
use crate::launch_verify::{verify_build_pin, BuildPinVerification};
use std::path::PathBuf;

pub(crate) fn exe_dir_of(ctx: &RunContext) -> PathBuf {
    ctx.exe_path
        .parent()
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| ctx.run_dir.clone())
}

pub(crate) fn game_dir_of(ctx: &RunContext) -> PathBuf {
    ctx.game_exe
        .parent()
        .map(ToOwned::to_owned)
        .unwrap_or_default()
}

/// Shared launch-plan precondition for every family: reject GUI
/// launchers, then verify a supplied `BuildPin` against the exe on
/// disk. Returns the pin verification to record on the plan, or
/// `None` when the context supplied no pin (default behavior).
pub(crate) fn ensure_runtime_exe(
    ctx: &RunContext,
) -> Result<Option<BuildPinVerification>, RunnerError> {
    if is_gui_launcher_exe(&ctx.exe_path) {
        return Err(RunnerError::GuiLauncherRejected(format!(
            "refusing to drive GUI launcher {}; pass the runtime executable directly",
            ctx.exe_path.display()
        )));
    }
    match ctx.build_pin.as_ref() {
        Some(pin) => Ok(Some(verify_build_pin(&ctx.exe_path, pin)?)),
        None => Ok(None),
    }
}

pub(crate) fn base_env(ctx: &RunContext) -> Vec<(String, String)> {
    clean_inherited_env(&ctx.inherited_env)
}

pub(crate) fn maybe_rdna4_issue(ctx: &RunContext) -> Option<PreFlightIssue> {
    if ctx.rdna4_host && !ctx.has_pr3699_fix {
        Some(PreFlightIssue {
            code: "rdna4_missing_pr3699".to_string(),
            severity: IssueSeverity::Warning,
            message: "RDNA 4 host detected without the PR #3699 empty-TLAS stand-in fix; stock mothercore/LARP builds may hit 0x887A0006 at world entry.".to_string(),
        })
    } else {
        None
    }
}

pub(crate) fn standard_execute_args(ctx: &RunContext) -> Vec<String> {
    let mut args = vec![
        "run".to_string(),
        ctx.game_exe.to_string_lossy().into_owned(),
        "--execute".to_string(),
        "--console".to_string(),
        ctx.console.cli_flag_value().to_string(),
    ];
    if !ctx.title_args.is_empty() {
        args.push("--".to_string());
        args.extend(ctx.title_args.iter().cloned());
    }
    args
}

pub fn adapter_for_family(family: PortFamily) -> Box<dyn FamilyAdapter> {
    match family {
        PortFamily::Victory => Box::new(victory::VictoryAdapter),
        PortFamily::Vodka => Box::new(vodka::VodkaAdapter),
        PortFamily::Larp | PortFamily::Unknown => Box::new(larp::LarpAdapter(family)),
        PortFamily::Tequila => Box::new(larp::LarpAdapter(PortFamily::Tequila)),
        PortFamily::Vibox => Box::new(larp::LarpAdapter(PortFamily::Vibox)),
        PortFamily::Shadder => Box::new(larp::LarpAdapter(PortFamily::Shadder)),
        PortFamily::Darner => Box::new(larp::LarpAdapter(PortFamily::Darner)),
        PortFamily::LarpNeo => Box::new(larp_neo::LarpNeoAdapter),
        PortFamily::Cnf => Box::new(cnf::CnfAdapter),
        PortFamily::Jaxe => Box::new(jaxe::JaxeAdapter),
        PortFamily::Legend => Box::new(legend::LegendAdapter),
        PortFamily::Mandy => Box::new(mandy::MandyAdapter),
        PortFamily::Sixmoon => Box::new(sixmoon::SixmoonAdapter),
        PortFamily::Xel => Box::new(xel::XelAdapter(PortFamily::Xel)),
        PortFamily::Xcl => Box::new(xel::XelAdapter(PortFamily::Xcl)),
        PortFamily::Vesper => Box::new(vesper::VesperAdapter),
    }
}
