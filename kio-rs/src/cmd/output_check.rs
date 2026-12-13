//! Compare the same bytes the build would publish. Only the requested
//! roots participate. Never scan the parent of a missing output directory.
use crate::cmd::package_fanout::CapturedOutput;
use crate::exit_code::ExitCode;
use crate::path_display::report_path;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

type Files = BTreeMap<PathBuf, Vec<u8>>;

/// A staged comparison can only read output paths within the private
/// snapshot. Ignoring a missing file never exempts tracked content.
#[derive(Clone)]
pub(crate) struct Index {
    pub root: PathBuf,
    pub ignore_missing: bool,
    pub required: Vec<PathBuf>,
}

impl Index {
    pub(crate) fn relative(&self, path: &Path) -> io::Result<PathBuf> {
        let err = || io::Error::other("staged path is outside the Git working tree");
        let mut relative = PathBuf::new();
        for component in path
            .strip_prefix(&self.root)
            .map_err(|_| err())?
            .components()
        {
            use std::path::Component;
            match component {
                Component::Normal(part) if !part.eq_ignore_ascii_case(".git") => {
                    relative.push(part)
                }
                Component::CurDir => {}
                Component::ParentDir if relative.pop() => {}
                _ => return Err(err()),
            }
        }
        Ok(relative)
    }

    fn ignored(&self, missing: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
        if missing.is_empty() || !self.ignore_missing {
            return Ok(Vec::new());
        }
        // Git runs in the temporary repository. Its template is empty
        // and no system, user or caller-supplied excludes participate.
        let mut input = Vec::new();
        let mut names = BTreeMap::new();
        for path in missing {
            if self.required.iter().any(|dir| path.starts_with(dir)) {
                continue;
            }
            let relative = self.relative(path)?;
            let name = relative
                .to_str()
                .ok_or_else(|| io::Error::other("generated path is not UTF-8"))?;
            let name = if cfg!(windows) {
                name.replace('\\', "/")
            } else {
                name.to_owned()
            };
            input.extend(name.as_bytes());
            input.push(0);
            names.insert(name.as_bytes().to_owned(), path.clone());
        }
        if input.is_empty() {
            return Ok(Vec::new());
        }
        let mut git = self.git();
        git.args(["check-ignore", "--no-index", "--stdin", "-z"]);
        let mut child = git
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped ignore input");
        let output = std::thread::scope(|s| -> io::Result<_> {
            let writer = s.spawn(move || {
                use std::io::Write;
                stdin.write_all(&input)
            });
            let output = child.wait_with_output();
            writer.join().expect("write names to Git")?;
            output
        })?;
        if !matches!(output.status.code(), Some(0 | 1)) {
            return Err(io::Error::other("cannot evaluate staged Git ignore rules"));
        }
        output
            .stdout
            .split(|&b| b == 0)
            .filter(|name| !name.is_empty())
            .map(|name| {
                names
                    .remove(name)
                    .ok_or_else(|| io::Error::other("unexpected path from Git"))
            })
            .collect()
    }

    pub(crate) fn git(&self) -> std::process::Command {
        let mut git = crate::cmd::init::project::git(&self.root);
        let empty = self.root.with_file_name("empty");
        git.env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &empty)
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG")
            .env("GIT_CEILING_DIRECTORIES", self.root.parent().unwrap())
            .arg("-c")
            .arg(format!("core.excludesFile={}", empty.display()));
        git
    }
}

/// Parallel emitters write separate trees. Kiodoc may replace a built-in
/// asset with an author's copy, so compare only after rendering completes.
#[derive(Default)]
pub(crate) struct Generated {
    trees: Mutex<BTreeMap<PathBuf, Files>>,
}

impl Generated {
    pub(crate) fn write(&self, root: &Path, file: &Path, bytes: &[u8]) {
        assert!(
            file.strip_prefix(root).is_ok_and(|relative| relative
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))),
            "the emitter owns only files under its output root"
        );
        let mut trees = self.trees.lock().expect("output collector lock");
        trees
            .entry(root.to_owned())
            .or_default()
            .insert(file.to_owned(), bytes.to_vec());
    }

    pub(crate) fn compare(
        self,
        package: &Path,
        cap: &mut CapturedOutput,
        command: &str,
        index: Option<&Index>,
    ) -> ExitCode {
        let mut differences = BTreeMap::new();
        for (root, expected) in self.trees.into_inner().expect("emission complete") {
            if let Some(index) = index
                && let Err(e) = index.relative(&root)
            {
                cap_errln!(cap, "error: cannot compare {}: {e}", report_path(&root));
                return ExitCode::Build;
            }
            let count = expected.len();
            if let Err(error) = compare_tree(&root, expected, &mut differences) {
                cap_errln!(cap, "error: cannot compare {}: {error}", report_path(&root));
                return ExitCode::Build;
            }
            if let Some(index) = index {
                let missing = differences
                    .iter()
                    .filter(|(p, kind)| p.starts_with(&root) && **kind == "missing")
                    .map(|(p, _)| p.clone())
                    .collect::<Vec<_>>();
                let ignored = match index.ignored(&missing) {
                    Ok(paths) => paths,
                    Err(e) => {
                        cap_errln!(cap, "error: cannot compare staged outputs: {e}");
                        return ExitCode::Build;
                    }
                };
                for path in &ignored {
                    differences.remove(path);
                }
                cap_outln!(
                    cap,
                    "  {}  {} checked, {} skipped by staged .gitignore",
                    report_path(root.strip_prefix(package).unwrap_or(&root)),
                    count.saturating_sub(ignored.len()),
                    ignored.len()
                );
            }
        }
        if differences.is_empty() {
            return ExitCode::Success;
        }
        let color = crate::diagnostic::ColorMode::for_stdout();
        for (path, kind) in differences {
            let kind = crate::diagnostic::style_fail(kind, color);
            cap_outln!(
                cap,
                "{kind}  {}",
                report_path(path.strip_prefix(package).unwrap_or(&path))
            );
        }
        cap_errln!(
            cap,
            "Review extra files before regenerating outputs with `{command}`."
        );
        ExitCode::BuildDiff
    }
}

fn compare_tree(
    root: &Path,
    mut expected: Files,
    differences: &mut BTreeMap<PathBuf, &'static str>,
) -> io::Result<()> {
    // Walk actual directory entries, never construct a read through a
    // symlink from an expected filename. A link is itself a difference.
    let mut dirs = vec![root.to_owned()];
    while let Some(path) = dirs.pop() {
        let metadata = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if metadata.is_dir() {
            for entry in fs::read_dir(&path)? {
                dirs.push(entry?.path());
            }
        } else if let Some(bytes) = expected.remove(&path) {
            if !metadata.is_file()
                || metadata.len() != bytes.len() as u64
                || fs::read(&path)? != bytes
            {
                differences.insert(path, "changed");
            }
        } else {
            differences.insert(path, "extra");
        }
    }
    for path in expected.into_keys() {
        differences.insert(path, "missing");
    }
    Ok(())
}

/// A generation error takes priority over stale files in another package.
pub(crate) fn combine(previous: ExitCode, next: ExitCode) -> ExitCode {
    match (previous, next) {
        (ExitCode::Success, _) => next,
        (ExitCode::BuildDiff, code) if code != ExitCode::Success => code,
        _ => previous,
    }
}
