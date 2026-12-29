//! A case owns its complete input tree, its compiler cache and child temporaries.
//! Never follow fixture links while copying or removing the tree.
use super::{Expected, Isolated, Run, source};
use crate::checks::Verdict;
use kio_ci_scheduler::Work;
use std::{
    collections::BTreeSet,
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) struct Invocation {
    pub(super) root: PathBuf,
    pub(super) case: PathBuf,
    retained: bool,
}

impl Invocation {
    pub fn create(
        run: &Run,
        source: &Path,
        ordinal: impl std::fmt::Display,
    ) -> Result<Self, String> {
        // A retained directory must survive removal of work/ without moving
        // the files named by diagnostics or breaking absolute paths in logs.
        let root = run.scratch.directory().join(format!("case-{ordinal}"));
        let relative = source
            .strip_prefix(&run.fixtures)
            .map_err(|_| format!("{} is outside test-data", source.display()))?;
        let tree = root.join("test-data");
        fs::create_dir(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        let invocation = Self {
            case: tree.join(relative),
            root,
            retained: false,
        };
        fs::create_dir(invocation.temp())
            .and_then(|()| copy_inputs(&run.fixtures, source, &tree))
            .map_err(|e| format!("copying {}: {e}", source.display()))?;
        Ok(invocation)
    }

    fn temp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    pub fn configure(&self, cmd: &mut Command) {
        let tmp = self.temp();
        for name in ["TMPDIR", "TEMP", "TMP"] {
            cmd.env(name, &tmp);
        }
        cmd.env("KIO_DEBUG_TYPED_CACHE_ROOT", self.root.join("typed"));
    }

    pub(super) fn execute(
        &mut self,
        work: &Work,
        run: &Run,
        expected: &Expected,
        operation: Isolated,
        warnings: Option<&super::Unit>,
    ) -> Result<(), String> {
        if matches!(operation, Isolated::DocCheck) {
            let mut cmd = source::command(&run.compiler, &self.case);
            self.configure(&mut cmd);
            cmd.args(["doc", "check"]);
            return expected.check(work, &run.scratch.work(), &work.compiler_output(cmd)?);
        }
        let mut cmd = self.script_command(run)?;
        if let Some(unit) = warnings {
            unit.observe(run, &mut cmd)?;
        }
        let result = self.run_script(work, &cmd)?;
        expected.check_script(work, &run.scratch.work(), &result, None)
    }

    pub(super) fn script_command(&self, run: &Run) -> Result<Command, String> {
        let mut cmd = source::command(&run.compiler, &self.case);
        self.configure(&mut cmd);
        let tools = &run.script_tools().common;
        let bin = tools
            .compiler
            .parent()
            .expect("script tools have a directory");
        let path = env::join_paths(
            std::iter::once(bin.to_owned())
                .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())),
        )
        .map_err(|e| e.to_string())?;
        cmd.env("KIO_BIN", &tools.compiler)
            .env("PATH", path)
            .env_remove("KIO_PRIME_BIN")
            .env("KIO_ENCODE_PRIME", &tools.encoder)
            .env("KIO_CASE_TOOL", &tools.case_tool)
            .env(
                "KIO_TEST_ROOT",
                run.fixtures
                    .parent()
                    .expect("test-data belongs to a checkout"),
            )
            .env("KIO_CI_SCHEDULE_DIR", &run.schedule)
            .env_remove("KIO_CI_CASE_PACKAGE")
            .env_remove("KIO_TEST_WARNING_DIR")
            .env_remove("KIO_TEST_WARNING_CASE")
            .env_remove("KIO_TEST_WARNING_INPUT")
            .env_remove("KIO_TEST_EQUIV_SCOPE");
        Ok(cmd)
    }

    pub(super) fn run_script(
        &mut self,
        work: &kio_ci_scheduler::Work,
        config: &Command,
    ) -> Result<crate::shell::Captured, String> {
        work.time_step(|| {
            crate::shell::run(
                work,
                &self.case.join("run.sh"),
                config,
                &self.root,
                &mut self.retained,
            )
        })
    }

    pub fn finish(mut self, verdict: Verdict, keep_failed: bool) -> Verdict {
        if keep_failed && let Err(error) = verdict {
            self.retained = true;
            return Err(format!("{error}\nRetained case: {}", self.root.display()));
        }
        verdict
    }
}

impl Drop for Invocation {
    fn drop(&mut self) {
        if !self.retained
            && let Err(e) = fs::remove_dir_all(&self.root)
        {
            eprintln!("cannot clean {}: {e}", self.root.display());
        }
    }
}

// Keep relative paths between packages intact. Follow the same local path
// declarations as the dependency check. Missing files and malformed input
// belong to the compiler, including in tests that expect a rejection.
fn copy_inputs(fixtures: &Path, case: &Path, tree: &Path) -> io::Result<()> {
    let fixtures = fixtures.canonicalize()?;
    let case = case.canonicalize()?;
    let mut pending = BTreeSet::from([case.clone()]);
    let mut copied: Vec<PathBuf> = Vec::new();
    while let Some(source) = pending.pop_first() {
        if copied.iter().any(|p| source.starts_with(p)) {
            continue;
        }
        let relative = source.strip_prefix(&fixtures).map_err(|_| {
            io::Error::other(format!("{} resolves outside test-data", source.display()))
        })?;
        if relative.as_os_str().is_empty() || copied.iter().any(|p| p.starts_with(&source)) {
            return Err(io::Error::other(format!(
                "overlapping fixture root {}",
                source.display()
            )));
        }
        let destination = tree.join(relative);
        fs::create_dir_all(destination.parent().expect("private fixture tree"))?;
        copy_contents(&source, &destination, &mut pending, source != case)?;
        copied.push(source);
    }
    Ok(())
}

fn copy_contents(
    source: &Path,
    destination: &Path,
    pending: &mut BTreeSet<PathBuf>,
    package: bool,
) -> io::Result<()> {
    fs::create_dir(destination)?;
    for item in fs::read_dir(source)? {
        let item = item?;
        let to = destination.join(item.file_name());
        let kind = item.file_type()?;
        if kind.is_dir() {
            if !package || item.file_name() != "out" {
                copy_contents(&item.path(), &to, pending, false)?;
            }
        } else if kind.is_file() {
            if item.file_name().as_encoded_bytes().ends_with(b".dep.kio") {
                let contents = fs::read(item.path())?;
                if let Ok(text) = std::str::from_utf8(&contents) {
                    for path in text.lines().filter_map(source::local_path) {
                        let file = source.join(path);
                        if Path::new(path).is_relative() && file.is_file() {
                            pending.insert(file.parent().expect("package file").canonicalize()?);
                        }
                    }
                }
            }
            fs::copy(item.path(), to)?;
        } else if kind.is_symlink() {
            let link = fs::read_link(item.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(link, to)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::{FileTypeExt, symlink_dir, symlink_file};
                if kind.is_symlink_dir() {
                    symlink_dir(link, to)?;
                } else {
                    symlink_file(link, to)?;
                }
            }
        } else {
            return Err(io::Error::other(format!(
                "unexpected input {}",
                item.path().display()
            )));
        }
    }
    Ok(())
}
