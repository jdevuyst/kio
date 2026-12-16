//! The worker limit belongs to this run. Only the compiler limit changes
//! shared admission for the launcher and the programs it starts.
use crate::scheduler::{label, positive};
use kio_ci_scheduler::{CompilerSession, CompilerSetting};
use std::{num::NonZeroUsize, path::Path};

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
            "--scheduler-compiler-jobs" => &mut self.compiler,
            _ => return Ok(false),
        };
        if slot.is_some() {
            return Err(format!("repeated {flag}"));
        }
        *slot = Some(positive(flag, n)?);
        Ok(true)
    }

    pub fn is_set(&self) -> bool {
        self.workers.is_some() || self.compiler.is_some()
    }

    pub fn workers(&self, tasks: usize) -> Result<usize, String> {
        let capacity = kio_ci_scheduler::Work::parallelism()?.min(tasks);
        Ok(self.workers.map_or(capacity, |n| capacity.min(n.get())))
    }

    pub fn join(&self, root: &Path) -> Result<Monitor, String> {
        let session = CompilerSession::join(crate::exec::schedule_root(root)?, self.compiler)?;
        Ok(Monitor {
            last: session.initial,
            session: Some(session),
            reliable: true,
        })
    }
}

pub(super) struct Monitor {
    session: Option<CompilerSession>,
    last: CompilerSetting,
    reliable: bool,
}

impl Monitor {
    pub fn private() -> Self {
        Self {
            session: None,
            last: CompilerSetting::default(),
            reliable: true,
        }
    }

    pub fn jobs(&self) -> Option<NonZeroUsize> {
        self.last.jobs
    }

    // An unavailable observation must never stop collecting check results.
    pub fn refresh(&mut self, live: bool) {
        let Some(session) = &self.session else { return };
        let current = match session.current() {
            Ok(setting) => setting,
            Err(error) => {
                if self.reliable && live {
                    eprintln!("Cannot observe shared compiler limit: {error}");
                }
                self.reliable = false;
                return;
            }
        };
        if live && self.last.jobs != current.jobs {
            eprintln!(
                "Shared compiler limit changed from {} to {}",
                label(self.last.jobs),
                label(current.jobs)
            );
        }
        self.last = current;
    }

    pub fn unchanged(&self) -> bool {
        self.reliable
            && self
                .session
                .as_ref()
                .is_none_or(|session| self.last == session.initial)
    }
}
