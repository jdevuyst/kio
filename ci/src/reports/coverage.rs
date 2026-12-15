//! Each report owns its build directory. Child processes get instrumentation
//! settings explicitly. The already built scheduler and host runners do not.
mod delta;
mod instrument;
pub(super) use delta::run as generated;
pub(crate) use delta::self_test as delta_self_test;
mod normalizer;

use crate::{
    exec::schedule_root,
    scratch,
    toolchain::{Environment, verified::cargo_helper},
};
pub(crate) use instrument::{Instrument, clear};
use kio_ci_scheduler::Work;
pub(super) use normalizer::run as reachability;
pub(crate) use normalizer::self_test;
use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};

fn io(e: io::Error) -> String {
    e.to_string()
}

#[derive(Clone, Copy)]
enum Build {
    Library,
    Release,
}

impl Build {
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Library => &["--profile=dev", "--all-features"],
            Self::Release => &["--release"],
        }
    }
}

struct Report<'a> {
    root: &'a Path,
    output: PathBuf,
    target: PathBuf,
    build: Build,
    rust: Environment,
    launcher: PathBuf,
}

impl<'a> Report<'a> {
    fn new(root: &'a Path, name: &str, build: Build) -> Result<Self, String> {
        if root.to_string_lossy().contains(['%', '\n', '\r']) {
            return Err("unsupported coverage path".into());
        }
        let rust = cargo_helper(root, "cargo-llvm-cov")?;
        let launcher = env::current_exe().map_err(io)?;
        let output = scratch::new_report(root, name)?;
        eprintln!("{name} evidence: {}", output.display());
        let target = output.join("work/coverage");
        fs::create_dir_all(&target).map_err(io)?;
        Ok(Self {
            root,
            output,
            target,
            build,
            rust,
            launcher,
        })
    }

    fn finish(&self, keep: bool) -> Result<(), String> {
        let dir = if keep {
            self.output.join("work")
        } else {
            self.output.clone()
        };
        fs::remove_dir_all(&dir).map_err(|e| format!("cleaning {}: {e}", dir.display()))
    }

    fn binary(&self, name: &str) -> PathBuf {
        self.target
            .join(match self.build {
                Build::Library => "debug",
                Build::Release => "release",
            })
            .join(format!("{name}{}", env::consts::EXE_SUFFIX))
    }

    fn cargo(&self, subcommand: &str) -> Command {
        let mut cmd = Command::new(&self.launcher);
        self.rust.apply(&mut cmd);
        instrument::clear(&mut cmd);
        cmd.current_dir(self.root.join("kio-rs"))
            .args(["exec", "cargo", subcommand])
            .env("CARGO_TARGET_DIR", &self.target);
        cmd
    }

    fn llvm(&self) -> Command {
        let mut cmd = self.cargo("llvm-cov");
        cmd.args(self.build.options());
        cmd
    }

    fn instrument(&self) -> Result<Instrument, String> {
        let mut cmd = self.llvm();
        cmd.args(["show-env", "--export-prefix"]);
        if matches!(self.build, Build::Library) {
            cmd.arg("--remap-path-prefix");
        }
        self.checked(cmd, "show-env.log", Some("show-env.sh"))?;
        let exports = fs::read_to_string(self.output.join("show-env.sh")).map_err(io)?;
        Instrument::parse(&exports, &self.target)
    }

    fn compile(&self, flags: &Instrument, subcommand: &str) -> Command {
        let mut cmd = self.cargo(subcommand);
        cmd.args(self.build.options());
        flags.apply(&mut cmd);
        cmd
    }

    fn export(&self, format: &str, name: &str) -> Result<(), String> {
        let mut cmd = self.llvm();
        cmd.args(["report", &format!("--{format}"), "--failure-mode=any"])
            .env("CARGO_LLVM_COV_TARGET_DIR", &self.target);
        self.checked(cmd, &format!("{name}-export.log"), Some(name))?;
        if fs::metadata(self.output.join(name)).map_err(io)?.len() == 0 {
            return Err(format!("empty LLVM export {name}"));
        }
        Ok(())
    }

    // Stream large exports to files. Keep the full diagnostics if a child
    // fails. Only a leaf may hold a work slot while its child runs.
    fn log(&self, mut cmd: Command, log: &str, data: Option<&str>) -> Result<i32, String> {
        let stderr = File::create_new(self.output.join(log)).map_err(io)?;
        let stdout = if let Some(name) = data {
            File::create_new(self.output.join(name)).map_err(io)?
        } else {
            stderr.try_clone().map_err(io)?
        };
        cmd.stderr(stderr).stdout(stdout);
        cmd.status()
            .map_err(io)?
            .code()
            .ok_or_else(|| format!("interrupted, see {log}"))
    }

    fn checked(&self, mut cmd: Command, log: &str, data: Option<&str>) -> Result<(), String> {
        let work = Work::acquire(&schedule_root(self.root)?)?;
        work.children().prepare(&mut cmd)?;
        let status = self.log(cmd, log, data)?;
        if status != 0 {
            return Err(format!(
                "exit {status}, see {}",
                self.output.join(log).display()
            ));
        }
        Ok(())
    }

    fn tests(&self, prefix: &str) -> Command {
        let mut cmd = Command::new(&self.launcher);
        instrument::clear(&mut cmd);
        cmd.current_dir(self.root)
            .args(["test", "run", "--no-history", "--no-live"])
            .env_remove("KIO_RUNNER")
            .env("KIO_BIN", self.binary("kio"))
            .env("LLVM_PROFILE_FILE", profile(&self.target, prefix));
        cmd
    }
}

// Online merging bounds the number of raw profiles by instrumented
// binary signature, regardless of how many times a cohort invokes Kio.
fn profile(target: &Path, prefix: &str) -> PathBuf {
    target.join(format!("{prefix}-%m.profraw"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_profiles_have_separate_bounded_merge_pools() {
        let target = Path::new("isolated");
        for cohort in ["unit", "golden", "poc"] {
            assert_eq!(
                profile(target, cohort),
                target.join(format!("{cohort}-%m.profraw"))
            );
        }
    }
}
