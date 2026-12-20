// SPDX-License-Identifier: GPL-3.0-or-later
//! External-API smoke tests for `build_fetch`: the trait, target
//! construction, and `prepare_build` must be usable from outside
//! the crate (the UI drives them exactly this way).

use std::path::{Path, PathBuf};
use workbench_core::build_fetch::{
    build_dir_for, parse_site_builds, parse_version_info, prepare_build, BuildTarget,
    CommandResult, CommandRunner,
};

struct ScriptedRunner;

impl CommandRunner for ScriptedRunner {
    fn which(&self, program: &str) -> bool {
        matches!(program, "git" | "cargo")
    }
    fn run(
        &mut self,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        on_line: &mut dyn FnMut(String),
    ) -> Result<CommandResult, String> {
        if program == "git" && args.iter().any(|a| *a == "clone") {
            let dir = PathBuf::from(args[args.len() - 1]);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Cargo.toml"), "[workspace]\n").unwrap();
            on_line("Cloning into...".to_string());
        } else if program == "cargo" {
            let root = cwd.unwrap().to_path_buf();
            let exe_dir = root.join("target/release");
            std::fs::create_dir_all(&exe_dir).unwrap();
            std::fs::write(exe_dir.join("game.exe"), b"fake").unwrap();
            std::fs::write(exe_dir.join("game-launcher.exe"), b"fake").unwrap();
            on_line("Finished release".to_string());
        }
        Ok(CommandResult {
            success: true,
            exit_code: Some(0),
            tail: Vec::new(),
        })
    }
}

#[test]
fn public_api_builds_clone_with_fake_tools() {
    let builds = parse_site_builds(
        r#"{"builds":[{"id":"mothercore","name":"mothercore","author":"motherforge",
             "repoUrl":"https://github.com/motherforge/mothercore","status":"Playable",
             "verified":true,"removedAt":null,
             "fair":{"integrity":{"version":"v0.3.6 (f0e9a92)"}}}]}"#,
    )
    .unwrap();
    assert_eq!(
        parse_version_info(Some("267a2c3")),
        (None, Some("267a2c3".to_string()))
    );

    let tmp = tempfile::tempdir().unwrap();
    let target = BuildTarget::from_site_build(&builds[0]).unwrap();
    let mut runner = ScriptedRunner;
    let mut lines: Vec<String> = Vec::new();
    let exe = prepare_build(&target, tmp.path(), false, &mut runner, &mut |l| {
        lines.push(l)
    })
    .unwrap();
    let expected = build_dir_for(tmp.path(), &target).join("target/release/game.exe");
    assert_eq!(exe, expected);
    assert!(exe.is_file());
    assert!(lines.iter().any(|l| l.starts_with("clone:")));
}
