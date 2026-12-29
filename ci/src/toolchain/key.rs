//! A cache restore can supply candidate files. The selection still
//! has to pass the normal version and origin checks before execution.
use super::recipe::Recipe;
use crate::digest::Key;
use std::{env, fs, path::Path};

impl Key {
    fn host(&mut self) -> Result<(), String> {
        self.add(
            "image",
            env::var_os("ImageOS")
                .unwrap_or_default()
                .as_encoded_bytes(),
        );
        if cfg!(target_os = "linux") {
            let release = Path::new("/etc/os-release");
            if release.try_exists().map_err(|e| e.to_string())? {
                self.add("os-release", &fs::read(release).map_err(|e| e.to_string())?);
            }
            match std::process::Command::new("ldd")
                .arg("--version")
                .env("LC_ALL", "C")
                .output()
            {
                Ok(out) => {
                    self.add("ldd-out", &out.stdout);
                    self.add("ldd-err", &out.stderr);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("ldd: {e}")),
            }
        }
        Ok(())
    }
}

pub(super) fn cache_key(repo: &Path, store: &Path, recipe: &Recipe) -> Result<String, String> {
    let mut key = Key::default();
    key.host()?;
    key.add("platform", recipe.platform.as_bytes());
    key.add("store", store.as_os_str().as_encoded_bytes());
    if !recipe.helpers.is_empty() {
        let helpers = super::managed::helper_store(store)?;
        for part in helpers.components() {
            key.add("helper-store", part.as_os_str().as_encoded_bytes());
        }
    }
    key.add("environment", recipe.environment.as_bytes());
    for (name, version) in &recipe.versions {
        key.add(name, version.as_bytes());
    }
    for tool in &recipe.helpers {
        key.add(tool.id, tool.version.as_bytes());
    }
    key.directory(repo, ".mise", false, |name| {
        (name.starts_with("config") && name.ends_with(".toml"))
            || (name.starts_with("mise") && name.ends_with(".lock"))
    })?;
    key.directory(repo, "tools/toolchains", false, |name| {
        name.ends_with(".sh")
            || name.ends_with(".toml")
            || name.ends_with(".version")
            || name.ends_with(".sha256")
    })?;
    for file in [
        "ci/bootstrap.sh",
        "ci/bootstrap.ps1",
        "ci/Cargo.toml",
        "ci/Cargo.lock",
        "ci/src/toolchain.rs",
        "ci/src/digest.rs",
    ] {
        key.file(repo, file)?;
    }
    key.directory(repo, "ci/src/toolchain", true, |name| name.ends_with(".rs"))?;
    Ok(format!("{}-{}", recipe.platform, key.finish()))
}
