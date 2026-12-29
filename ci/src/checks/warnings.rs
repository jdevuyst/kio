//! One diagnostic inventory per authored case. Compiler invocations get
//! separate files so a parallel build cannot satisfy another one's checks.
mod inventory;
use super::{cases::Run, source};
use crate::diagnostics;
use kio_ci_scheduler::Work;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

pub(super) struct Unit {
    case: PathBuf,
    ordinal: usize,
    hosts: Option<AtomicUsize>,
    cache_workdir: bool,
    check_all_roots: bool,
}

impl Unit {
    pub fn new(case: &Path, ordinal: usize, hosts: usize) -> Self {
        Self {
            case: case.to_owned(),
            cache_workdir: true,
            check_all_roots: true,
            ordinal,
            hosts: (hosts != 0).then(|| AtomicUsize::new(hosts)),
        }
    }

    // A focused build already checks diagnostics on its staged package.
    // Checking every original input separately belongs to the source job.
    pub fn focused(case: &Path, ordinal: usize, hosts: usize) -> Self {
        Self {
            check_all_roots: false,
            ..Self::new(case, ordinal, hosts)
        }
    }

    pub fn for_scripts(case: &Path, ordinal: usize, hosts: usize) -> Self {
        Self {
            cache_workdir: false,
            ..Self::new(case, ordinal, hosts)
        }
    }

    pub fn observe(&self, run: &Run, cmd: &mut Command) -> Result<(), String> {
        cmd.env("KIO_TEST_WARNING_DIR", self.directory(run)?)
            .env("KIO_TEST_WARNING_CASE", &self.case);
        Ok(())
    }

    pub fn source_only(&self) -> bool {
        self.hosts.is_none()
    }

    fn directory(&self, run: &Run) -> Result<PathBuf, String> {
        let dir = run
            .scratch
            .work()
            .join(format!("warnings-{}", self.ordinal));
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }

    pub fn compile(
        &self,
        work: &Work,
        run: &Run,
        mut cmd: Command,
        invocation: Invocation<'_>,
    ) -> Result<Output, String> {
        let (command, key, emitted) = match invocation {
            Invocation::Check => ("check", "shared".to_owned(), false),
            Invocation::Test => ("test", "shared".to_owned(), false),
            Invocation::Build(target) => ("build", target.to_owned(), false),
            Invocation::Direct(target) => ("build", format!("direct-{target}"), false),
            Invocation::Emitted(target) => ("build", target.to_owned(), true),
        };
        let (prefix, scope) = if emitted {
            ("emitted", "operational-only")
        } else {
            ("report", "full")
        };
        let path = self
            .directory(run)?
            .join(format!("{prefix}.{command}.{key}"));
        cmd.env("KIO_DEBUG_CORPUS_WARNING_REPORT", &path)
            .env("KIO_DEBUG_CORPUS_WARNING_SCOPE", scope);
        let mut output = work.compiler_output(cmd)?;
        if matches!(invocation, Invocation::Check)
            && matches!(output.status.code(), Some(10..=16 | 20 | 30))
        {
            let root = diagnostics::resolve(self.case.join("workdir"));
            fs::write(
                self.directory(run)?.join("invalid.check"),
                root.as_os_str().as_encoded_bytes(),
            )
            .map_err(|e| e.to_string())?;
        }
        let denied = output.status.code() == Some(90);
        if denied
            || output.status.success() && emitted
            || self.case.join("expected.warnings.json").is_file()
        {
            if path.metadata().is_ok_and(|m| m.len() > 0) {
                let expected = diagnostics::load(&self.case)?;
                diagnostics::verify(&self.case, &expected, command, &path, emitted)?;
                if denied {
                    output.status = ExitStatus::default();
                }
            } else if denied || emitted && output.status.success() {
                return Err(format!(
                    "{command} returned {} without a diagnostic report",
                    output.status
                ));
            }
        }
        Ok(output)
    }

    // For a sampled-out program the source job owns the inventory. Otherwise
    // only the last host has a complete set of reports. No worker waits for
    // other workers while holding a scheduler slot.
    pub fn finish(&self, work: &Work, run: &Run) -> Result<(), String> {
        if let Some(hosts) = &self.hosts
            && hosts.fetch_sub(1, Ordering::AcqRel) != 1
        {
            return Ok(());
        }
        self.inventory(
            work,
            &run.compiler,
            &run.scratch.work().join("typed"),
            &self.directory(run)?,
        )
        .map_err(|error| format!("corpus warnings failed: {error}"))
    }
}

pub(super) enum Invocation<'a> {
    Check,
    Test,
    Build(&'a str),
    Direct(&'a str),
    Emitted(&'a str),
}
