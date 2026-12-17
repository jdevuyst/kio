//! Resolve one project store without creating it or depending on the
//! branch name. Version declarations still come from the invoking checkout.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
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
                crate::git::primary(repo)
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
    fn invalid_roots_never_create_a_store() {
        let temp = env::temp_dir();
        assert!(validate(temp.ancestors().last().unwrap().to_owned()).is_err());
        assert!(validate(PathBuf::from("store")).is_err());
    }
}
