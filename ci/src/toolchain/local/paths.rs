//! Ordered, read-only discovery. Prefer PATH to managed stores. Never run
//! a version manager or consult a registry to enumerate installations.
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn children(path: &Path) -> Vec<PathBuf> {
    let mut children: Vec<_> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| p.is_dir())
        .collect();
    children.sort();
    children
}

fn mise(root: &Path, dirs: &mut Vec<PathBuf>) {
    let mut npm = Vec::new();
    let mut maven = Vec::new();
    for tool in children(&root.join("installs")) {
        let name = tool.file_name().unwrap_or_default().to_string_lossy();
        for install in children(&tool) {
            dirs.push(install.join("bin"));
            if name.starts_with("npm-") {
                npm.push(install.join("node_modules/.bin"));
            } else if name == "maven" {
                for distribution in children(&install) {
                    if distribution
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("apache-maven-"))
                    {
                        maven.push(distribution.join("bin"));
                    }
                }
            }
        }
    }
    dirs.extend(npm);
    dirs.extend(maven);
}

fn setting(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(super) fn directories(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    let home = env::home_dir();
    let general = setting("XDG_DATA_HOME")
        .or_else(|| home.as_ref().map(|p| p.join(".local/share")))
        .map(|p| p.join("mise"));
    let mut seen = HashSet::new();
    for store in [
        setting("MISE_DATA_DIR").or_else(|| general.clone()),
        setting("KIO_GENERAL_MISE_DATA_DIR").or(general),
        Some(root.join("mise/helpers")),
        Some(root.join("mise/data")),
    ]
    .into_iter()
    .flatten()
    {
        if seen.insert(store.clone()) {
            mise(&store, &mut dirs);
        }
    }
    let rustup = setting("RUSTUP_HOME").or_else(|| home.as_ref().map(|p| p.join(".rustup")));
    for path in [Some(root.join("rustup")), rustup].into_iter().flatten() {
        dirs.extend(
            children(&path.join("toolchains"))
                .iter()
                .map(|p| p.join("bin")),
        );
    }
    dirs.extend(children(&root.join("ghcup/cabal")));
    for base in [
        Some(root.join("ghcup")),
        setting("GHCUP_INSTALL_BASE_PREFIX").or(home),
    ]
    .into_iter()
    .flatten()
    {
        let path = base.join(if cfg!(windows) { "ghcup" } else { ".ghcup" });
        dirs.extend(children(&path.join("ghc")).iter().map(|p| p.join("bin")));
        dirs.push(path.join("bin"));
    }
    unique(dirs)
}

pub(super) fn unique(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    dirs.into_iter()
        .filter(|d| d.is_absolute() && d.is_dir() && d.file_name().is_none_or(|n| n != "shims"))
        .filter_map(|d| d.canonicalize().ok())
        .filter(|d| {
            d.file_name().is_none_or(|n| n != "shims")
                && env::join_paths([d]).is_ok()
                && seen.insert(d.clone())
        })
        .collect()
}

pub(in crate::toolchain) fn executable(dir: &Path, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        ["exe", "com", "cmd", "bat"]
            .into_iter()
            .map(|ext| dir.join(name).with_extension(ext))
            .find(|p| p.is_file())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        let meta = path.metadata().ok()?;
        (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some(path)
    }
}

/// Resolve the JDK owning javac, including installations selected through
/// system alternatives. A launcher alone does not establish a usable JDK.
pub(super) fn jdk_bin(javac: &Path) -> Option<PathBuf> {
    let path = javac.canonicalize().ok()?;
    let bin = path.parent()?;
    let root = bin.parent()?;
    (bin.ends_with("bin") && root.join("release").is_file() && root.join("lib/modules").is_file())
        .then(|| bin.to_owned())
}
