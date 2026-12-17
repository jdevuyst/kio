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

pub fn worktree(repository: &Path) -> Result<PathBuf, String> {
    let output = Command::new("git")
        .current_dir(repository)
        .args(["rev-parse", "--path-format=absolute", "--show-toplevel"])
        .output()
        .map_err(|e| format!("cannot launch git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot locate Git directory (--show-toplevel): {}",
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

fn listing(repo: &Path) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()
        .map_err(|e| format!("cannot inspect Git worktrees: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git worktree list: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

pub(crate) fn worktrees(repo: &Path) -> Result<Vec<PathBuf>, String> {
    let data = listing(repo)?;
    first_worktree(&data)?;
    data.split(|&b| b == 0)
        .filter_map(|field| field.strip_prefix(b"worktree "))
        .map(|raw| {
            let dir = path(raw)?;
            if !dir.is_absolute() {
                return Err(format!("cannot inspect worktree {}", dir.display()));
            }
            Ok(dir)
        })
        .collect()
}

pub fn primary(repo: &Path) -> Result<PathBuf, String> {
    let dir = first_worktree(&listing(repo)?)?;
    if !dir.is_dir() || !dir.join(".git").exists() {
        return Err(format!("cannot access primary worktree {}", dir.display()));
    }
    Ok(dir)
}

// Git lists the primary worktree first. The other records, including any
// locked or stale linked checkouts, cannot take its place.
fn first_worktree(data: &[u8]) -> Result<PathBuf, String> {
    let mut fields = data.split(|b| *b == 0);
    let raw = fields
        .next()
        .and_then(|line| line.strip_prefix(b"worktree "))
        .ok_or("missing Git worktree")?;
    let path = path(raw)?;
    if !path.is_absolute() {
        return Err("expected an absolute worktree path".into());
    }
    match fields.next() {
        Some(b"bare") => Err("a bare repository has no primary checkout".into()),
        Some(head) if head.starts_with(b"HEAD ") => Ok(path),
        _ => Err("incomplete primary worktree record".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn only_the_primary_worktree_owns_shared_state() {
        let dir = env::temp_dir().join("a path with spaces");
        let main = format!("worktree {}\0", dir.display());
        let linked = format!(
            "worktree {}\0HEAD 876\0branch refs/heads/main\0\0",
            env::temp_dir().display()
        );
        for head in ["branch refs/heads/alternate", "detached"] {
            let data = format!("{main}HEAD 123\0{head}\0\0{linked}");
            assert_eq!(first_worktree(data.as_bytes()).unwrap(), dir);
        }
        for data in [
            format!("{main}bare\0\0{linked}"),
            main,
            "worktree relative\0HEAD 123\0\0".to_owned(),
        ] {
            assert!(first_worktree(data.as_bytes()).is_err());
        }
    }
}
