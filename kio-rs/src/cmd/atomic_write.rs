//! Crash-safe file write: render to a sibling temp file, fsync it, then
//! atomically rename it over the target.
//!
//! Used by the formatter ([`crate::cmd::fmt`]) and the `*.sig.kio`
//! changelog ([`crate::cmd::sig`]) to keep interrupted writes from leaving
//! partial target contents.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn create_temporary(
    parent: &Path,
    mut next: impl FnMut() -> u64,
) -> io::Result<(PathBuf, fs::File)> {
    loop {
        let path = parent.join(format!(".kio-tmp-{}-{}", std::process::id(), next()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

/// Write `bytes` to `target` atomically: an exclusively created sibling
/// temporary file receives the bytes, is `fsync`ed, then `rename`d over the
/// target. POSIX guarantees rename atomicity within a filesystem (the
/// temp file lives in the target's directory, so they share one), so a
/// reader observes either the old contents or the complete new
/// contents, never a truncation. The `fsync` flushes the bytes to disk
/// before the rename publishes them, so a crash after the rename cannot
/// leave a renamed-but-empty file. On any failure the temp file is
/// cleaned up.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(target, bytes, None, |tmp| fs::rename(tmp, target))
}

pub(super) fn replace_preserving_permissions(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let permissions = target.symlink_metadata()?.permissions();
    publish(target, bytes, Some(permissions), |tmp| {
        fs::rename(tmp, target)
    })
}

/// Publish a complete new file only if the destination is still vacant.
pub(super) fn create_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(target, bytes, None, |tmp| {
        fs::hard_link(tmp, target)?;
        if let Err(err) = fs::remove_file(tmp) {
            eprintln!(
                "warning: cannot remove temporary file {}: {err}",
                crate::path_display::DisplayPath(tmp)
            );
        }
        Ok(())
    })
}

fn publish(
    target: &Path,
    bytes: &[u8],
    permissions: Option<fs::Permissions>,
    commit: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    target
        .file_name()
        .ok_or_else(|| io::Error::other("target path has no file name"))?;
    let (tmp_path, mut file) =
        create_temporary(parent, || TEMP_COUNTER.fetch_add(1, Ordering::Relaxed))?;

    let write_result = (|| -> io::Result<()> {
        if let Some(perms) = permissions {
            file.set_permissions(perms)?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(e) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = commit(&tmp_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_publishes_full_contents() {
        let dir = std::env::temp_dir().join(format!("kio-atomic-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("out.sig.kio");
        write_atomic(&target, b"sig app v(1);\n").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "sig app v(1);\n");
        // Overwriting replaces the contents atomically.
        write_atomic(&target, b"sig app v(2);\n").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "sig app v(2);\n");
        // No temp file is left behind at the target's directory.
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "no leftover temp file should remain"
        );
        fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn long_target_name_and_concurrent_writes_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join(format!("{}.kio", "a".repeat(246)));
        let threads: Vec<_> = (0..12)
            .map(|index| {
                let target = target.clone();
                std::thread::spawn(move || {
                    let contents = format!("value {index}\n");
                    write_atomic(&target, contents.as_bytes()).unwrap();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let contents = fs::read_to_string(&target).unwrap();
        assert!((0..12).any(|index| contents == format!("value {index}\n")));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_rename_removes_only_our_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing-directory");
        fs::create_dir(&target).unwrap();
        assert!(write_atomic(&target, b"content").is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn existing_temp_name_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let occupied = dir
            .path()
            .join(format!(".kio-tmp-{}-7", std::process::id()));
        fs::write(&occupied, b"existing").unwrap();
        let mut candidates = [7, 8].into_iter();
        let (path, file) = create_temporary(dir.path(), || candidates.next().unwrap()).unwrap();
        drop(file);
        assert_eq!(fs::read(&occupied).unwrap(), b"existing");
        assert_ne!(path, occupied);
        fs::remove_file(path).unwrap();
    }
}
