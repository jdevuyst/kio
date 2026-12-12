//! File changes for one project setup. A preview and a write use the
//! same expected contents. Rollback never recursively deletes a directory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Error, Result};
use crate::path_display::report_path;

pub(super) struct Stage(pub(super) PathBuf);

impl Stage {
    pub(super) fn new(parent: &Path, purpose: &str) -> Result<Self> {
        fs::create_dir_all(parent)?;
        for index in 0..1000 {
            let path = parent.join(format!(".kio-{purpose}-{}-{index}", std::process::id()));
            #[cfg(unix)]
            let result = {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(&path)
            };
            #[cfg(not(unix))]
            let result = fs::create_dir(&path);
            match result {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::io("cannot allocate temporary setup directory"))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("warning: cannot remove temporary setup directory: {error}");
        }
    }
}

pub(super) struct Edit {
    pub path: PathBuf,
    pub remove: bool,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

fn parents(
    root: &Path,
    path: &Path,
    mut missing: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut dir = root.to_owned();
    for component in path.parent().unwrap().components() {
        dir.push(component);
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} is not a regular directory",
                    report_path(&dir)
                )));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => missing(&dir)?,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

pub(super) fn read(root: &Path, path: &Path) -> io::Result<Option<Vec<u8>>> {
    parents(root, path, |_| Ok(()))?;
    let file = root.join(path);
    match file.symlink_metadata() {
        Ok(meta) if meta.is_file() => fs::read(file).map(Some),
        Ok(_) => Err(io::Error::other(
            "expected a regular file, found a directory or link",
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

impl Edit {
    pub fn new(path: impl Into<PathBuf>, contents: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            remove: false,
            before: None,
            after: Some(contents.into()),
        }
    }

    fn apply(&self, root: &Path, undo: bool, created: &mut Vec<PathBuf>) -> io::Result<()> {
        let (expected, next) = if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if read(root, &self.path)? != *expected {
            return Err(io::Error::other("file changed after setup was planned"));
        }
        let file = root.join(&self.path);
        match (expected, next) {
            (None, Some(bytes)) => {
                parents(root, &self.path, |dir| {
                    fs::create_dir(dir)?;
                    created.push(dir.to_owned());
                    Ok(())
                })?;
                super::super::atomic_write::create_atomic(&file, bytes)
            }
            (Some(_), Some(bytes)) => {
                super::super::atomic_write::replace_preserving_permissions(&file, bytes)
            }
            (Some(_), None) => fs::remove_file(file),
            (None, None) => unreachable!("the setup planner only stages changes"),
        }
    }
}

pub(super) fn apply(
    root: &Path,
    edits: &[Edit],
    finish: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut created = Vec::new();
    let mut applied = 0;
    let result = edits
        .iter()
        .try_for_each(|edit| {
            edit.apply(root, false, &mut created).map_err(|error| {
                Error::io(format!(
                    "cannot change {}: {error}",
                    report_path(&edit.path)
                ))
            })?;
            applied += 1;
            Ok(())
        })
        .and_then(|()| finish());
    if let Err(mut failure) = result {
        for edit in edits[..applied].iter().rev() {
            if let Err(error) = edit.apply(root, true, &mut Vec::new()) {
                failure.message.push_str(&format!(
                    "\nCould not restore {}: {error}",
                    report_path(&edit.path)
                ));
            }
        }
        for dir in created.into_iter().rev() {
            if let Err(error) = fs::remove_dir(&dir) {
                failure
                    .message
                    .push_str(&format!("\nLeft {} in place: {error}", report_path(&dir)));
            }
        }
        return Err(failure);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_at_each_step_preserves_preexisting_and_concurrent_changes() {
        for stop in 0..=3 {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            fs::write(root.join("old"), "initial").unwrap();
            let edits = [
                Edit::new("package", "created"),
                Edit {
                    path: "old".into(),
                    remove: false,
                    before: Some(b"initial".to_vec()),
                    after: Some(b"new".to_vec()),
                },
                Edit::new("nested/skill", "skill"),
            ];
            if stop < edits.len() {
                let path = root.join(&edits[stop].path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "concurrent").unwrap();
            }
            assert!(apply(root, &edits, || Err(Error::io("injected failure"))).is_err());
            for (i, edit) in edits.iter().enumerate() {
                let expected = if stop == i {
                    Some(b"concurrent".to_vec())
                } else {
                    edit.before.clone()
                };
                assert_eq!(read(root, &edit.path).unwrap(), expected);
            }
            assert_eq!(root.join("nested").exists(), stop == 2);
        }
    }
}
