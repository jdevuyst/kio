//! Collect exact paths before probing tools. In particular, scripts such
//! as tsc and mvn must use the selected Node and JDK on their first call.
use super::{
    Environment,
    local::{order, paths::executable},
    managed::output,
    recipe::Recipe,
};
use std::{
    collections::BTreeMap,
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn within(path: &Path, owner: &Path) -> Result<(), String> {
    if !path.is_absolute() || !canonical(path)?.starts_with(owner) {
        return Err(format!("{} escaped {}", path.display(), owner.display()));
    }
    Ok(())
}

pub(super) struct Programs {
    owner: PathBuf,
    paths: BTreeMap<&'static str, PathBuf>,
}

impl Programs {
    pub fn new(root: &Path) -> Result<Self, String> {
        Ok(Self {
            owner: canonical(root)?,
            paths: BTreeMap::new(),
        })
    }
    pub fn add(&mut self, name: &'static str, path: PathBuf, owner: &Path) -> Result<(), String> {
        let real = canonical(owner)?;
        within(&path, &real)?;
        let dir = path.parent().ok_or("missing tool directory")?;
        if !real.starts_with(&self.owner)
            || executable(dir, name).as_deref() != Some(path.as_path())
        {
            return Err(format!("missing verified {name} at {}", path.display()));
        }
        if self.paths.insert(name, path).is_some() {
            return Err(format!("duplicate verified {name}"));
        }
        Ok(())
    }
    pub fn siblings(
        &mut self,
        dir: &Path,
        names: &[&'static str],
        owner: &Path,
    ) -> Result<(), String> {
        for &name in names {
            let path = executable(dir, name)
                .ok_or_else(|| format!("missing {name} in {}", dir.display()))?;
            self.add(name, path, owner)?;
        }
        Ok(())
    }
    pub fn select(&mut self, setup: &mut Environment, recipe: &Recipe) -> Result<(), String> {
        for (name, v) in recipe.direct() {
            let names: &[&str] = match name {
                "rust" => continue,
                "node" => &["node"],
                "npm:typescript" => &["tsc"],
                "npm:pyright" => &["pyright"],
                "python" if cfg!(windows) => &["python"],
                "python" => &["python3"],
                "go" => &["go"],
                "java" => &["java", "javac", "jar"],
                "maven" => &["mvn"],
                "swift" => &["swiftc", "swift", "swift-package"],
                "ghcup" => &["ghcup"],
                _ => return Err(format!("no executable contract for {name}")),
            };
            let id = format!("{name}@{v}");
            let dir = PathBuf::from(output(setup.command().args(["where", &id]))?);
            within(&dir, &self.owner.join("mise/data/installs"))?;
            for &exe in names {
                let mut path =
                    PathBuf::from(output(setup.command().args(["which", exe, "--tool", &id]))?);
                if name == "swift"
                    && path == dir.join("bin").join(exe)
                    && let Some(native) = super::local::paths::swift_bin(&dir.join("bin"))
                {
                    path = native.join(exe);
                }
                self.add(exe, path, &dir)?;
            }
            match name {
                "java" => {
                    setup.variables.insert("JAVA_HOME".into(), Some(dir.into()));
                }
                "go" => {
                    setup.variables.insert("GOROOT".into(), Some(dir.into()));
                }
                "python" => {
                    setup.variables.insert("PYTHONHOME".into(), None);
                }
                "swift" if cfg!(target_os = "macos") => {
                    let sdk = super::local::macos_sdk().ok_or("missing macOS SDK")?;
                    setup.variables.insert("SDKROOT".into(), Some(sdk));
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn include_helpers(&self, helpers: &Self, setup: &mut Environment) -> Result<(), String> {
        let mut paths = self.paths.clone();
        for (&name, path) in &helpers.paths {
            if paths.insert(name, path.clone()).is_some() {
                return Err(format!("duplicate verified helper {name}"));
            }
        }
        Self::apply_paths(&paths, setup)
    }

    pub fn apply(&self, setup: &mut Environment) -> Result<(), String> {
        Self::apply_paths(&self.paths, setup)
    }

    fn apply_paths(
        paths: &BTreeMap<&'static str, PathBuf>,
        setup: &mut Environment,
    ) -> Result<(), String> {
        let chosen = paths
            .iter()
            .map(|(&name, path)| (name, path.parent().unwrap()))
            .collect::<Vec<_>>();
        let dirs = order(&chosen).ok_or("verified tools would shadow each other")?;
        let manager = setup.program.parent().ok_or("missing manager directory")?;
        setup.search = env::join_paths(
            std::iter::once(manager.to_owned())
                .chain(dirs.iter().copied().map(Path::to_owned))
                .chain(
                    env::split_paths(&setup.search)
                        .skip(1)
                        .filter(|dir| !dirs.contains(&dir.as_path())),
                ),
        )
        .map_err(|e| e.to_string())?;
        for (&name, path) in paths {
            if setup.find(name).as_ref() != Some(path) {
                return Err(format!(
                    "worker PATH does not select verified {name} at {}",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    pub fn path(&self, name: &str) -> Result<&Path, String> {
        self.paths
            .get(name)
            .map(PathBuf::as_path)
            .ok_or_else(|| format!("missing verified {name}"))
    }

    pub fn probe(&self, setup: &Environment, name: &str, args: &[&str]) -> Result<String, String> {
        let mut cmd = Command::new(self.path(name)?);
        setup.apply(&mut cmd);
        if name == "ghc-pkg" {
            // Only the selected compiler's package database can attest its libraries.
            cmd.env_remove("GHC_PACKAGE_PATH");
        }
        cmd.args(args);
        let output = if matches!(name, "javac" | "java" | "mvn") {
            // The pinned JVM tools write their versions to stdout. The
            // launcher can echo private options on stderr even on success.
            cmd.stderr(std::process::Stdio::null());
            super::local::probe::stdout(cmd)
        } else {
            super::local::probe::query(cmd)
        };
        output
            .map(|text| text.trim_end().to_owned())
            .ok_or_else(|| format!("cannot run {name} {}", args.join(" ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jvm_pin_compares_the_version_stream_alone() {
        // Model a launcher announcing user JVM options on stderr.
        #[cfg(unix)]
        let (shell, args) = (
            "/bin/sh",
            &[
                "-c",
                "echo 'Picked up JAVA_TOOL_OPTIONS' >&2; echo 'javac 21.0.1'",
            ][..],
        );
        #[cfg(windows)]
        let (shell, args) = (
            "cmd.exe",
            &[
                "/D",
                "/C",
                "echo Picked up JAVA_TOOL_OPTIONS 1>&2 & echo javac 21.0.1",
            ][..],
        );
        let setup = Environment {
            program: PathBuf::from(shell),
            search: std::env::var_os("PATH").unwrap_or_default(),
            variables: BTreeMap::new(),
        };
        for name in ["javac", "java", "mvn"] {
            let programs = Programs {
                owner: PathBuf::new(),
                paths: BTreeMap::from([(name, setup.program.clone())]),
            };
            assert_eq!(programs.probe(&setup, name, args).unwrap(), "javac 21.0.1");
        }
    }
}
