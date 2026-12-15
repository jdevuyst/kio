//! Refresh only the named fixtures. Each committed expectation must have
//! one unambiguous producer, and every selected check must have succeeded.
use super::{Suite, Task, options::Options};
use crate::scratch::Scratch;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

const HELP: &str = "Usage: kio-ci test update-expected SUITE/CASE... [--impls=HOST]
Name each fixture explicitly. Select a single host for a host case.
Preserve diagnostic patterns, ignored stderr and the exit category of each bucket.";

pub(super) struct Actual {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Option<Vec<u8>>,
}

pub(super) type Capture = Arc<OnceLock<Actual>>;

struct Update {
    dir: PathBuf,
    result: Capture,
}

impl Update {
    fn prepare(job: &mut super::cases::Job) -> Result<Self, String> {
        let dir = job.expectation_dir()?;
        let result = Capture::default();
        job.expected_mut()
            .ok_or("case has no output comparison")?
            .capture(result.clone());
        Ok(Self { dir, result })
    }

    fn changes(self) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
        let observed = Arc::into_inner(self.result)
            .expect("plan released capture")
            .into_inner()
            .ok_or("case produced no observable output")?;
        let mut files = vec![
            ("expected.stdout", observed.stdout),
            (
                "expected.exit",
                format!("{}\n", observed.status).into_bytes(),
            ),
        ];
        if let Some(bytes) = observed.stderr {
            files.push(("expected.stderr", bytes));
        }
        let mut changes = Vec::new();
        for (name, bytes) in files {
            let path = self.dir.join(name);
            let m = path
                .symlink_metadata()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if !m.is_file() {
                return Err(format!("expected a regular file at {}", path.display()));
            }
            let old = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if old != bytes {
                changes.push((path, bytes));
            }
        }
        Ok(changes)
    }
}

pub(super) fn run(root: &Path, args: &[String]) -> Result<i32, String> {
    if args == ["-h"] || args == ["--help"] {
        println!("{HELP}");
        return Ok(0);
    }
    for arg in args {
        if let Some(host) = arg.strip_prefix("--impls=") {
            if host.is_empty() || host.contains(',') {
                return Err(HELP.into());
            }
        } else {
            let (suite, name) = arg.split_once('/').ok_or(HELP)?;
            if arg.starts_with('-')
                || name.is_empty()
                || matches!(
                    Suite::named(suite),
                    None | Some(Suite::Generated | Suite::Contrib)
                )
            {
                return Err(HELP.into());
            }
        }
    }
    let root = &crate::git::worktree(root)?;
    let (mut options, names) = Options::parse(args)?;
    if names.is_empty() {
        return Err(HELP.into());
    }
    options.output = super::options::Output::Refresh;
    let mut plan = super::select(root, &mut options, names.clone(), false)?.0;
    let mut updates = BTreeMap::new();
    for name in names {
        let Some(Task::Case(job)) = plan.get_mut(name) else {
            return Err(format!("{name}: select one case and one implementation"));
        };
        if job.runner_target().is_some()
            && options.implementations.is_empty()
            && !name.starts_with("dyn-load-prime/")
        {
            return Err(format!(
                "{name}: specify --impls=HOST to refresh a host case"
            ));
        }
        let update = Update::prepare(job).map_err(|e| format!("{name}: {e}"))?;
        if updates.insert(update.dir.clone(), update).is_some() {
            return Err(format!("{name}: duplicate update for the same fixture"));
        }
    }
    let status = super::execute(root, &plan, &options, args, None, None)?;
    if status != 0 {
        return Ok(status);
    }
    drop(plan);
    let scratch = Scratch::create(root)?;
    let mut staged = Vec::new();
    for update in updates.into_values() {
        for (path, bytes) in update.changes()? {
            let tmp = scratch.work().join(format!("new-{}", staged.len()));
            fs::write(&tmp, bytes).map_err(|e| format!("staging {}: {e}", path.display()))?;
            staged.push((tmp, path));
        }
    }
    for (tmp, path) in &staged {
        fs::rename(tmp, path).map_err(|e| format!("updating {}: {e}", path.display()))?;
        println!(
            "updated {}",
            path.strip_prefix(root).unwrap_or(path).display()
        );
    }
    println!("{} expected files updated", staged.len());
    Ok(0)
}
