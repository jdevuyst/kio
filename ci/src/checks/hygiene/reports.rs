//! Exercise the report harnesses without running the analysis campaigns.
use super::{Verdict, Workspace};
use crate::{
    reports::{coverage, fuzz, mutation::Scope},
    toolchain::local::on_path,
};
use std::path::Path;

pub(in crate::checks) fn smoke(root: &Path) -> Verdict {
    let workspace = Workspace::open(root, "kio-rs")?;
    coverage::self_test(root, &workspace.work)?;
    fuzz::self_test()?;
    let scope = Scope::check(root)?;
    let mut summary = vec!["reachability, fuzz status and mutation scope passed".to_owned()];
    for tool in ["cargo-fuzz", "cargo-mutants", "cargo-llvm-cov"] {
        if !on_path(tool) {
            summary.push(format!("{tool} absent, skipped"));
            continue;
        }
        match tool {
            "cargo-fuzz" => {
                fuzz::list(root, &workspace.work)?;
            }
            "cargo-mutants" => {
                let helper = crate::toolchain::verified::cargo_helper(root, "cargo-mutants")?;
                let mut list = helper.scheduled(&workspace.launcher);
                list.current_dir(&workspace.dir).arg("--list");
                scope.configure(&mut list);
                let candidates = workspace.check(list)?;
                scope.validate(
                    std::str::from_utf8(&candidates.stdout).map_err(|e| e.to_string())?,
                )?;
            }
            "cargo-llvm-cov" => coverage_flags(root, &workspace)?,
            _ => unreachable!(),
        }
        summary.push(format!("{tool} passed"));
    }
    Ok(summary.join(", "))
}

fn coverage_flags(root: &Path, workspace: &Workspace) -> Result<(), String> {
    let scratch = crate::scratch::Scratch::create(root)?;
    let target = scratch.work();
    let helper = crate::toolchain::verified::cargo_helper(root, "cargo-llvm-cov")?;
    let probe = |args: &[&str]| {
        let mut cmd = helper.scheduled(&workspace.launcher);
        cmd.current_dir(&workspace.dir)
            .args(["--profile=dev", "--all-features"]);
        coverage::clear(&mut cmd);
        cmd.env("CARGO_TARGET_DIR", &target).args(args);
        let out = workspace.check(cmd)?;
        String::from_utf8(out.stdout).map_err(|e| e.to_string())
    };
    let exports = probe(&["show-env", "--export-prefix", "--remap-path-prefix"])?;
    coverage::Instrument::parse(&exports, &target)?;
    let help = probe(&["report", "--help"])?;
    for flag in ["--lcov", "--json", "--failure-mode"] {
        if !help.contains(flag) {
            return Err(format!("cargo llvm-cov report lacks {flag}"));
        }
    }
    Ok(())
}
