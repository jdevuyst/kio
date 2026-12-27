//! Selected output admission and portability warnings before parallel publication.

use super::DisplayPath;
use crate::cmd::build::BackendError;
use crate::cmd::compilation_warnings::OutputPortabilityWarning;
use crate::output_layout::{Admission, Destination, Layout};
use crate::path_comparison::{FileIdentity, file_identity, portable_key};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct Output {
    pub root: PathBuf,
    pub target: String,
    pub package: String,
    pub configured: String,
    pub owner: crate::output_layout::Owner,
    pub path: PathBuf,
    pub spellings: Vec<PathBuf>,
}

impl Output {
    // On another volume a spelling can collide before a parent link is
    // followed, at the link being replaced, or at the resolved destination.
    fn portable_paths(&self) -> impl Iterator<Item = PathBuf> {
        std::iter::once(&self.path)
            .chain(&self.spellings)
            .map(|path| portable_key(path))
    }
}

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "target `{}` in `{}` (out `{}`)",
            self.target.escape_debug(),
            DisplayPath(&self.root),
            self.configured.escape_debug()
        )
    }
}

#[derive(Debug)]
pub(in crate::cmd::build) struct OutputGuard {
    pub(super) outputs: Vec<Output>,
    paths: BTreeMap<PathBuf, usize>,
    files: BTreeMap<FileIdentity, usize>,
    pub(super) layout: Layout,
    admission: Admission,
}

impl OutputGuard {
    pub(super) fn new(outputs: Vec<Output>) -> Result<Self, String> {
        let mut paths = BTreeMap::new();
        let mut files = BTreeMap::new();
        for (id, output) in outputs.iter().enumerate() {
            if let Some(peer) = paths.insert(output.path.clone(), id) {
                return Err(conflict(output, &outputs[peer]));
            }
            // An existing regular file cannot hold a directory claim. A
            // confirmed native alias still protects authored files and hard links.
            if output.path.is_file()
                && let Some(file) = file_identity(&output.path)
                && let Some(peer) = files.insert(file, id)
            {
                return Err(conflict(output, &outputs[peer]));
            }
        }
        for output in &outputs {
            for ancestor in output.path.ancestors().skip(1) {
                if let Some(&peer) = paths.get(ancestor) {
                    return Err(conflict(output, &outputs[peer]));
                }
            }
        }
        Ok(Self {
            outputs,
            paths,
            files,
            layout: Layout::default(),
            admission: Admission::default(),
        })
    }

    pub(super) fn protect_input(&mut self, input: &Path, reported: &Path) -> Result<(), String> {
        if self.outputs.is_empty() {
            return Ok(());
        }
        if !self.files.is_empty()
            && let Some(file) = file_identity(input)
            && let Some(&id) = self.files.get(&file)
        {
            return Err(contains_input(&self.outputs[id], reported));
        }
        for ancestor in input.ancestors() {
            if let Some(&id) = self.paths.get(ancestor) {
                return Err(contains_input(&self.outputs[id], reported));
            }
        }
        self.layout.protect_input_parents(input, reported);
        Ok(())
    }

    pub(in crate::cmd::build) fn check_ownership(&self) -> Result<(), String> {
        for (id, output) in self.outputs.iter().enumerate() {
            if self.admission.failures.contains_key(&id) {
                continue;
            }
            output
                .owner
                .inspect(&output.root.join(&output.configured))?;
        }
        Ok(())
    }

    pub(in crate::cmd::build) fn clean(&self, dry_run: bool) -> Result<(), String> {
        self.layout.clean(
            self.outputs
                .iter()
                .map(|o| (o.root.join(&o.configured), &o.owner)),
            dry_run,
        )
    }

    pub(in crate::cmd::build) fn admit(mut self) -> Result<Self, String> {
        if self.outputs.is_empty() {
            return Ok(self);
        }
        let destinations = self
            .outputs
            .iter()
            .map(|output| {
                Destination::new(output.to_string(), &output.root.join(&output.configured))
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.admission = self.layout.admit(&destinations)?;
        Ok(self)
    }

    pub(in crate::cmd::build) fn dispatch(
        &self,
        root: &Path,
        target: &str,
        build: impl FnOnce() -> Result<(), BackendError>,
    ) -> Result<Vec<OutputPortabilityWarning>, BackendError> {
        let Some((id, output)) = self
            .outputs
            .iter()
            .enumerate()
            .find(|(_, o)| o.root == root && o.target == target)
        else {
            return build().map(|()| Vec::new());
        };
        if let Some(error) = self.admission.failures.get(&id) {
            return Err(BackendError::Build(error.clone()));
        }
        build()?;
        let mut warnings = Vec::new();
        if self.outputs.len() > 1 {
            let paths = output.portable_paths().collect::<Vec<_>>();
            for other in &self.outputs[..id] {
                if other.portable_paths().any(|other_path| {
                    paths
                        .iter()
                        .any(|path| path.starts_with(&other_path) || other_path.starts_with(path))
                }) {
                    warnings.push(OutputPortabilityWarning {
                        target: output.target.clone(),
                        out: output.configured.clone(),
                        other_root: other.root.clone(),
                        other_package: other.package.clone(),
                        other_target: other.target.clone(),
                        other_out: other.configured.clone(),
                    });
                }
            }
        }
        Ok(warnings)
    }
}

fn conflict(left: &Output, right: &Output) -> String {
    format!(
        "conflicting output directories: {left} and {right}. Choose separate output directories."
    )
}

fn contains_input(output: &Output, input: &Path) -> String {
    format!(
        "output directory for {output} contains input `{}`",
        DisplayPath(input)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // Exercise native admission with paths that the earlier spelling pass left distinct.
    fn output(root: &Path, target: &str, path: &str) -> Output {
        Output {
            root: root.into(),
            package: "app".into(),
            owner: crate::output_layout::Owner {
                marker: String::new(),
            },
            target: target.into(),
            configured: path.into(),
            path: root.join(path),
            spellings: Vec::new(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn portability_checks_each_link_spelling_after_resolving_parent_traversals() {
        use crate::path_comparison::{PathUse, normalize_with_links};
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let root = &fs::canonicalize(work.path()).unwrap();
        fs::create_dir(root.join("out")).unwrap();
        fs::create_dir_all(root.join("landing/sub")).unwrap();
        symlink("out", root.join("via")).unwrap();
        symlink("../landing/sub", root.join("out/Report")).unwrap();
        for (configured, peer, expected) in [
            ("via/Report", "out/report", 1),
            ("via/Report/child", "via/report", 1),
            ("via/Report/child", "out/report", 1),
            ("via/Report/child", "out/report/CHILD", 1),
            ("via/Report/child", "landing/sub/CHILD", 1),
            ("via/Report/child", "out/report/sibling", 0),
            ("out/Report/../x", "out/x", 0),
            ("out/Report/../x", "landing/X", 1),
        ] {
            let mut child = output(root, "A", configured);
            let (resolved, links) = normalize_with_links(&child.path, PathUse::Output).unwrap();
            child.path = resolved;
            child.spellings = links.output_spellings;
            // Model a distinct peer on a case-sensitive volume even when
            // this test runs on a host that folds case.
            let guard = OutputGuard::new(vec![child, output(root, "B", peer)]).unwrap();
            let warnings = guard.dispatch(root, "B", || Ok(())).unwrap();
            assert_eq!(warnings.len(), expected, "{configured} and {peer}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn native_lookup_proves_an_input_ancestor_is_the_selected_directory() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let dir = work.path().join("source");
        fs::create_dir(&dir).unwrap();
        let input = dir.join("main.kio");
        fs::write(&input, "mod main;").unwrap();
        let alias = work.path().join("alias");
        symlink(&dir, &alias).unwrap();

        let mut guard = OutputGuard::new(vec![output(work.path(), "web", "alias")]).unwrap();
        guard.protect_input(&input, &input).unwrap();
        assert!(guard.admit().unwrap_err().contains("contains input"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_unusable_target_still_observes_a_claim_in_its_ancestor() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let root = work.path();
        fs::create_dir(root.join("parent")).unwrap();
        fs::write(root.join("parent/item"), b"keep").unwrap();
        symlink("parent", root.join("alias")).unwrap();
        let outputs = |first| {
            vec![
                output(root, "first", first),
                output(root, "other", "alias/item"),
            ]
        };

        let error = OutputGuard::new(outputs("parent"))
            .unwrap()
            .admit()
            .unwrap_err();
        assert!(error.contains("conflicting output directories"), "{error}");
        assert_eq!(fs::read(root.join("parent/item")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(root.join("parent")).unwrap().count(), 1);

        let guard = OutputGuard::new(outputs("elsewhere"))
            .unwrap()
            .admit()
            .unwrap();
        assert!(guard.dispatch(root, "first", || Ok(())).is_ok());
        let Err(BackendError::Build(error)) = guard.dispatch(root, "other", || Ok(())) else {
            panic!("the file target must report its ordinary directory preparation error");
        };
        assert!(error.contains("not a directory"), "{error}");
    }

    #[test]
    fn disjoint_admission_leaves_no_files_and_releases_unused_directories() {
        let work = tempfile::tempdir().unwrap();
        let roots = ["out/js", "out/rust"].map(|p| output(work.path(), p, p));
        let guard = OutputGuard::new(roots.into()).unwrap().admit().unwrap();
        assert_eq!(fs::read_dir(work.path().join("out/js")).unwrap().count(), 0);
        drop(guard);
        assert!(!work.path().join("out").exists());
    }
}
