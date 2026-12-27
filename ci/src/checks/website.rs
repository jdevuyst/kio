//! Exercise the complete website job. The site itself remains a standalone
//! npm project. Only its caller knows about the compiler scheduler.
use super::{Verdict, hygiene::compiler::Build};
use crate::{exec::schedule_root, toolchain::Environment};
use kio_ci_scheduler::Work;
use std::{path::Path, process::Command};

fn check(work: &Work, env: &Environment, mut cmd: Command) -> Result<(), String> {
    let label = format!("{cmd:?}");
    env.apply(&mut cmd);
    let result = work.output(cmd).map_err(|e| format!("{label}: {e}"))?;
    if result.status.success() {
        return Ok(());
    }
    Err(format!(
        "{label} failed ({})\n{}{}",
        result.status,
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    ))
}

pub(super) fn website(root: &Path, build: &Build, env: &Environment) -> Verdict {
    let tools = build.get(root)?;
    let work = Work::acquire(&schedule_root(root)?)?;
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    for program in ["node", npm, "wasm-pack", "cargo"] {
        let mut version = Command::new(program);
        version.current_dir(root).arg("--version");
        check(&work, env, version)?;
    }
    let launcher = crate::checks::launcher::path()?;
    for args in [
        &["ci", "--no-fund", "--no-audit"][..],
        &["run", "check:examples"],
        &["run", "build"],
        &["run", "audit"],
        &["run", "smoke"],
        &["run", "browser:smoke"],
        &["run", "browser:history"],
    ] {
        let mut cmd = match args {
            ["run", "build" | "check:examples"] => {
                let mut cmd = Command::new(&launcher);
                cmd.args(["exec", "--", npm]);
                // Only the build can start Cargo. The example check uses
                // our private compiler directly.
                if args[1] == "check:examples" {
                    cmd.env_remove("KIO_CI_SERIALIZE_CARGO");
                }
                cmd
            }
            _ => Command::new(npm),
        };
        cmd.current_dir(root.join("website"))
            .args(args)
            .env("KIO_BIN", &tools.kio);
        check(&work, env, cmd)?;
    }
    Ok("examples, WebAssembly and website build, audit, smoke and Firefox history checks".into())
}
