//! Resolve one project store without creating it or depending on the
//! branch name. Version declarations still come from the invoking checkout.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const OVERRIDE: &str = "KIO_TOOLCHAINS_ROOT";

pub fn checkout(from: &Path) -> Result<PathBuf, String> {
    let here = env::current_dir().map_err(|e| e.to_string())?.join(from);
    for dir in here.ancestors() {
        if dir.join(".git").try_exists().map_err(|e| e.to_string())?
            || (dir.join("ci/Cargo.toml").is_file() && dir.join("ci/src/lib.rs").is_file())
            || (dir.join("HEAD").is_file() && dir.join("objects").is_dir())
        {
            return Ok(dir.to_owned());
        }
    }
    Err("run this command from a Kio checkout or source tree".into())
}

pub fn resolve(repo: &Path) -> Result<PathBuf, String> {
    let root = match env::var_os(OVERRIDE).filter(|p| !p.is_empty()) {
        Some(value) => PathBuf::from(value),
        None => {
            let primary = if repo.join(".git").try_exists().map_err(|e| e.to_string())?
                || repo.join("HEAD").is_file()
            {
                primary(repo)
                    .map_err(|e| format!("{e}. Set {OVERRIDE} to an absolute directory"))?
            } else {
                repo.to_owned()
            };
            primary.join(".toolchains")
        }
    };
    validate(root)
}

fn validate(root: PathBuf) -> Result<PathBuf, String> {
    if !root.is_absolute() {
        return Err(format!("{OVERRIDE} must be an absolute directory"));
    }
    let path = match fs::canonicalize(&root) {
        Ok(p) if p.is_dir() => p,
        Ok(_) => return Err(format!("{} is not a directory", root.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if root
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            {
                return Err(format!("cannot resolve '..' in {}", root.display()));
            }
            return Ok(root);
        }
        Err(e) => return Err(format!("{}: {e}", root.display())),
    };
    if path.parent().is_none() {
        return Err(format!("{OVERRIDE} cannot be a filesystem root"));
    }
    // Keep the caller's path spelling, including ordinary Windows drive paths.
    Ok(root)
}

fn primary(repo: &Path) -> Result<PathBuf, String> {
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
    let dir = first_worktree(&output.stdout)?;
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
    let path = crate::git::path(raw)?;
    if !path.is_absolute() {
        return Err("expected an absolute worktree path".into());
    }
    match fields.next() {
        Some(b"bare") => Err("a bare repository has no primary checkout".into()),
        Some(head) if head.starts_with(b"HEAD ") => Ok(path),
        _ => Err("incomplete primary worktree record".into()),
    }
}

// Share the writer lock with the bootstrap script. An abandoned lock
// must be investigated on its own machine before removing it.
pub(super) struct Writer(PathBuf);

impl Writer {
    pub fn staging(&self) -> &Path {
        &self.0
    }

    pub fn acquire(root: &Path) -> Result<Self, String> {
        use std::time::{Duration, Instant};
        fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let lock = root.join("setup.lock");
        let start = Instant::now();
        let mut announced = false;
        loop {
            match fs::create_dir(&lock) {
                Ok(()) => {
                    let writer = Self(lock);
                    fs::write(writer.0.join("pid"), format!("{}\n", std::process::id())).map_err(
                        |e| format!("cannot identify writer in {}: {e}", writer.0.display()),
                    )?;
                    return Ok(writer);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if lock.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
                        return Err(format!("invalid setup lock at {}", lock.display()));
                    }
                    if start.elapsed() >= Duration::from_secs(3600) {
                        return Err(format!(
                            "{} is still locked. Check the owner before cleanup.",
                            lock.display()
                        ));
                    }
                    if !announced {
                        eprintln!("Waiting for setup of {}", root.display());
                        announced = true;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(format!("cannot lock {}: {e}", root.display())),
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(self.0.join("pid"))
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Cannot remove setup PID in {}: {e}", self.0.display());
        }
        if let Err(e) = fs::remove_dir(&self.0) {
            eprintln!("Cannot release {}: {e}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_primary_worktree_owns_the_store() {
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

    #[test]
    fn invalid_roots_never_create_a_store() {
        let temp = env::temp_dir();
        assert!(validate(temp.ancestors().last().unwrap().to_owned()).is_err());
        assert!(validate(PathBuf::from("store")).is_err());
    }
}
