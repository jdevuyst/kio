use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn path(bytes: &[u8]) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    std::str::from_utf8(bytes)
        .map(PathBuf::from)
        .map_err(|e| format!("invalid Git path: {e}"))
}

fn directory(repository: &Path, kind: &str) -> Result<PathBuf, String> {
    let output = Command::new("git")
        .current_dir(repository)
        .args(["rev-parse", "--path-format=absolute", kind])
        .output()
        .map_err(|e| format!("cannot launch git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot locate Git directory ({kind}): {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    #[cfg(not(unix))]
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    let path = path(bytes)?;
    if !path.is_absolute() {
        return Err(format!(
            "expected absolute Git directory, got {}",
            path.display()
        ));
    }
    Ok(path)
}

pub fn common_dir(from: &Path) -> Result<PathBuf, String> {
    directory(from, "--git-common-dir")
}

pub fn worktree(from: &Path) -> Result<PathBuf, String> {
    directory(from, "--show-toplevel")
}
