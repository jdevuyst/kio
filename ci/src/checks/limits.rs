//! The worker limit belongs to this run. Only the compiler limit changes
//! shared admission for the launcher and the programs it starts.
use std::{env, num::NonZeroUsize, process::Command};

const COMPILER: &str = "KIO_CI_SCHEDULE_COMPILER_JOBS";

#[derive(Default)]
pub(super) struct Limits {
    workers: Option<NonZeroUsize>,
    compiler: Option<NonZeroUsize>,
}

impl Limits {
    pub fn parse(&mut self, arg: &str) -> Result<bool, String> {
        let Some((flag, n)) = arg.split_once('=') else {
            return Ok(false);
        };
        let slot = match flag {
            "--jobs" => &mut self.workers,
            "--shared-compiler-jobs" => &mut self.compiler,
            _ => return Ok(false),
        };
        if slot.is_some() {
            return Err(format!("repeated {flag}"));
        }
        if n.bytes().all(|b| b.is_ascii_digit())
            && let Ok(value) = n.parse()
        {
            *slot = Some(value);
            Ok(true)
        } else {
            Err(format!("{flag} requires a positive integer"))
        }
    }

    pub fn is_set(&self) -> bool {
        self.workers.is_some() || self.compiler.is_some()
    }

    pub fn workers(&self, tasks: usize) -> Result<usize, String> {
        let capacity = kio_ci_scheduler::Work::parallelism()?.min(tasks);
        Ok(self.workers.map_or(capacity, |n| capacity.min(n.get())))
    }

    // Set the shared compiler limit before acquiring permits or starting
    // threads. Reuse the arguments so reproduction commands retain both flags.
    pub fn install_compiler_limit(&self, args: &[String]) -> Result<Option<i32>, String> {
        let Some(limit) = self.compiler else {
            return Ok(None);
        };
        let value = limit.to_string();
        if env::var(COMPILER).ok().as_ref() == Some(&value) {
            return Ok(None);
        }
        let mut child = Command::new(env::current_exe().map_err(|e| e.to_string())?);
        child.arg("test").args(args).env(COMPILER, value);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            Err(format!("cannot apply scheduler limits: {}", child.exec()))
        }
        #[cfg(not(unix))]
        {
            child
                .status()
                .map(|s| Some(s.code().unwrap_or(1)))
                .map_err(|e| format!("cannot apply scheduler limits: {e}"))
        }
    }
}

pub(super) fn compiler_limit() -> String {
    env::var(COMPILER).unwrap_or_else(|_| "adaptive".into())
}
