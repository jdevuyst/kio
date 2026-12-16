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

/// Mise's macOS bin links put the Swift driver one directory too high to
/// find libSwiftScan. Use the original launchers until mise supplies their
/// native paths. Preserve argv[0] (swift and swiftc share a driver).
pub(in crate::toolchain) fn swift_bin(bin: &Path) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") || !bin.ends_with("bin") {
        return None;
    }
    let install = bin.parent()?;
    if !install.parent()?.ends_with("installs/swift") {
        return None;
    }
    let root = install.canonicalize().ok()?;
    let native = install.join("usr/bin");
    for name in ["swiftc", "swift", "swift-package"] {
        let launcher = executable(bin, name)?;
        let original = executable(&native, name)?;
        let target = original.canonicalize().ok()?;
        if !target.starts_with(&root) || launcher.canonicalize().ok()? != target {
            return None;
        }
    }
    Some(native)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn swift_uses_only_matching_launchers_in_the_same_mise_install() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = crate::scratch::new_directory(&env::temp_dir(), "kio-swift-").unwrap();
    let root = dir.join("installs/swift/example");
    let link = root.join("bin");
    let native = root.join("usr/bin");
    fs::create_dir_all(&link).unwrap();
    fs::create_dir_all(&native).unwrap();
    let driver = native.join("swift-driver");
    fs::write(&driver, "").unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["swiftc", "swift", "swift-package"] {
        symlink("swift-driver", native.join(name)).unwrap();
        symlink(native.join(name), link.join(name)).unwrap();
    }
    assert_eq!(swift_bin(&link).as_ref(), Some(&native));
    assert_eq!(swift_bin(&native), None);
    let helper = link.join("swift-package");
    fs::remove_file(&helper).unwrap();
    assert_eq!(swift_bin(&link), None);
    fs::copy(&driver, &helper).unwrap();
    assert_eq!(swift_bin(&link), None);
    fs::remove_file(&helper).unwrap();
    symlink(native.join("swift-package"), &helper).unwrap();
    fs::rename(&driver, dir.join("external")).unwrap();
    symlink(dir.join("external"), &driver).unwrap();
    assert_eq!(swift_bin(&link), None);
    fs::remove_dir_all(dir).unwrap();
}
