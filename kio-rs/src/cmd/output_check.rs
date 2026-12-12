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
    ) -> ExitCode {
        let mut differences = BTreeMap::new();
        for (root, expected) in self.trees.into_inner().expect("emission complete") {
            if let Err(error) = compare_tree(&root, expected, &mut differences) {
                cap_errln!(cap, "error: cannot compare {}: {error}", report_path(&root));
                return ExitCode::Build;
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
