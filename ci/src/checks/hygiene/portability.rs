//! The portability jobs use Cargo's default compiler features. The smoke
//! package exercises every emitter without needing a host runtime.
use super::{Verdict, Workspace};
use crate::{checks::source, exec::schedule_root, scratch::Scratch, toolchain::CATALOG};
use kio_ci_scheduler::Work;
use std::{fs, path::Path};

pub(in crate::checks) fn scheduler(root: &Path) -> Verdict {
    let scratch = Scratch::create(root)?;
    let mut child = std::process::Command::new(crate::checks::launcher::path()?);
    child.args(["test", "--help"]).current_dir(root);
    kio_ci_scheduler::self_test::run_with_probe(
        &scratch.work().join("isolated"),
        child,
        format!("{}\n", crate::checks::HELP).as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    Ok("isolated work, Cargo and compiler permits and a supervised child".into())
}

pub(in crate::checks) fn scheduler_tests(root: &Path) -> Verdict {
    Workspace::open(root, "ci/infra/kio-ci-scheduler-rs")?.cargo(&[
        "test",
        "--locked",
        "--",
        "--nocapture",
    ])?;
    Ok("scheduler crate tests".into())
}

pub(in crate::checks) fn library(root: &Path) -> Verdict {
    Workspace::open(root, "kio-rs")?.cargo(&["test", "--lib"])?;
    Ok("default-feature compiler library tests".into())
}

pub(in crate::checks) fn tests(root: &Path) -> Verdict {
    Workspace::open(root, "kio-rs")?.cargo(&["test"])?;
    Ok("default-feature compiler tests including integrations".into())
}

pub(in crate::checks) fn smoke(root: &Path, builds: &super::compiler::Build) -> Verdict {
    let compiler = builds.default_binary(root)?;
    let scratch = Scratch::create(root)?;
    let dir = scratch.work().join("package");
    fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let work = Work::acquire(&schedule_root(root)?)?;
    let invoke = |args: &[&str]| {
        let mut cmd = source::command(compiler, &dir);
        cmd.args(args);
        let output = work.compiler_output(cmd)?;
        Workspace::success(&format!("kio {}", args.join(" ")), output)
    };
    let inventory = invoke(&["debug", "baselines"])?;
    CATALOG.check_compiler(std::str::from_utf8(&inventory.stdout).map_err(|e| e.to_string())?)?;
    invoke(&["init", "smoke"])?;

    // Keep the module created by init. The build must exercise the entire
    // roster even on a machine without any of the target toolchains.
    let mut package = String::from("pkg smoke;\n\nbuild {\n  cache \"out/.kio-cache/\";\n");
    let targets = CATALOG.hosts().map(|h| h.name).collect::<Vec<_>>();
    for name in &targets {
        package.push_str(&format!("  target {name} {{ out \"out/{name}/\"; }};\n"));
    }
    package.push_str("}\n\nbridge {\n  main;\n}\n");
    fs::write(dir.join("smoke.pkg.kio"), package).map_err(|e| format!("smoke.pkg.kio: {e}"))?;
    for step in ["check", "test", "build"] {
        invoke(&[step])?;
    }
    for name in &targets {
        if !dir.join("out").join(name).join(".kio-generated").is_file() {
            return Err(format!("kio build produced no marked output for {name}"));
        }
    }
    Ok(format!(
        "smoke package checked, tested and built for {} (compile only)",
        targets.join(", ")
    ))
}
