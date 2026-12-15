//! The shared scheduler and standalone children read the same two
//! limits. Install explicit overrides once before planning or acquiring
//! permits. Never mutate the process environment under running threads.
use std::{env, num::NonZeroUsize, process::Command};

const JOBS: &str = "KIO_CI_SCHEDULE_JOBS";
const COMPILER: &str = "KIO_CI_SCHEDULE_COMPILER_JOBS";

#[derive(Default)]
pub(super) struct Limits {
    work: Option<NonZeroUsize>,
    compiler: Option<NonZeroUsize>,
}

impl Limits {
    pub fn parse(&mut self, arg: &str) -> Result<bool, String> {
        let Some((flag, n)) = arg.split_once('=') else {
            return Ok(false);
        };
        let slot = match flag {
            "--jobs" => &mut self.work,
            "--compiler-jobs" => &mut self.compiler,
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
        self.work.is_some() || self.compiler.is_some()
    }

    // Only explicit differences need a new environment. Reusing the
    // original arguments keeps the overrides in reproduction commands.
    pub fn install(&self, args: &[String]) -> Result<Option<i32>, String> {
        let mut overrides = Vec::new();
        for (var, value) in [(JOBS, self.work), (COMPILER, self.compiler)] {
            if let Some(count) = value {
                let n = count.to_string();
                if env::var(var).ok().as_ref() != Some(&n) {
                    overrides.push((var, n));
                }
            }
        }
        if overrides.is_empty() {
            return Ok(None);
        }
        let mut child = Command::new(env::current_exe().map_err(|e| e.to_string())?);
        child.arg("test").args(args).envs(overrides);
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
