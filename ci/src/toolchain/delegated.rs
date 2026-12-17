//! rustup and GHCup install their own tools. Authenticate the initializer
//! and the delegated metadata before either can affect the shared store.
use super::{
    Environment,
    install::run,
    managed::output,
    manager::{checksum, directory, download},
    recipe::{Recipe, document},
    store::Writer,
};
use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn checked(path: &Path, hash: &str) -> Result<bool, String> {
    if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid delegated tool checksum".into());
    }
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Ok(m) if m.is_file() => {}
        _ => return Err(format!("expected a regular file at {}", path.display())),
    }
    let got = checksum(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if got
        .iter()
        .enumerate()
        .any(|(i, b)| u8::from_str_radix(&hash[2 * i..2 * i + 2], 16) != Ok(*b))
    {
        return Err(format!("checksum mismatch at {}", path.display()));
    }
    Ok(true)
}

fn fetch(
    root: &Path,
    writer: &Writer,
    name: &str,
    url: &str,
    hash: &str,
) -> Result<PathBuf, String> {
    let dest = directory(root, "downloads")?.join(name);
    if !checked(&dest, hash)? {
        let stage = writer.staging().join(name);
        let file = File::create_new(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
        let result = download(name, url, file).and_then(|()| {
            if !checked(&stage, hash)? {
                return Err("download disappeared".into());
            }
            fs::rename(&stage, &dest).map_err(|e| e.to_string())
        });
        if let Err(reason) = result {
            fs::remove_file(&stage)
                .map_err(|e| format!("{reason}. Cannot remove {}: {e}", stage.display()))?;
            return Err(reason);
        }
    }
    Ok(dest)
}

pub(super) fn rustup(
    repo: &Path,
    root: &Path,
    writer: &Writer,
    recipe: &Recipe,
    setup: &Environment,
) -> Result<(), String> {
    let version = recipe.version("rustup").ok_or("missing rustup pin")?;
    let manifest = document(&repo.join("tools/toolchains/rustup.toml"))?;
    let platform = &manifest["platform"][&recipe.platform];
    let hash = platform["sha256"]
        .as_str()
        .ok_or("missing rustup checksum")?;
    let triple = platform["triple"].as_str().ok_or("missing rustup triple")?;
    let home = directory(root, "cargo-manager")?;
    let suffix = env::consts::EXE_SUFFIX;
    let path = directory(&home, "bin")?.join(format!("rustup{suffix}"));
    let command = |exe: &Path| {
        let mut cmd = Command::new(exe);
        setup.apply(&mut cmd);
        cmd.env("CARGO_HOME", &home);
        cmd
    };
    if !checked(&path, hash)? {
        if !version.split('.').all(|v| v.parse::<u32>().is_ok()) {
            return Err("invalid rustup version".into());
        }
        let file = format!("rustup-init-{version}-{}{suffix}", recipe.platform);
        let url = format!(
            "https://static.rust-lang.org/rustup/archive/{version}/{triple}/rustup-init{suffix}"
        );
        let init = fetch(root, writer, &file, &url, hash)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&init, fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        run(
            command(&init).args([
                "-y",
                "--no-modify-path",
                "--default-toolchain",
                "none",
                "--profile",
                "minimal",
            ]),
            "rustup initialization",
        )?;
        if !checked(&path, hash)? {
            return Err("owned rustup missing after initialization".into());
        }
    }
    if output(command(&path).arg("--version"))?
        .split_whitespace()
        .nth(1)
        != Some(version)
    {
        return Err(format!("expected rustup {version}"));
    }
    run(
        command(&path).args(["set", "auto-self-update", "disable"]),
        "rustup configuration",
    )
}

fn cabal(dir: &Path, v: &str, setup: &Environment) -> Result<(), String> {
    let exe = dir.join(format!("cabal{}", env::consts::EXE_SUFFIX));
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        || !exe.symlink_metadata().is_ok_and(|m| m.is_file())
    {
        return Err(format!("invalid cabal-install at {}", dir.display()));
    }
    let mut cmd = Command::new(exe);
    setup.apply(&mut cmd);
    if output(cmd.arg("--numeric-version"))? != v {
        return Err(format!("expected cabal-install {v}"));
    }
    Ok(())
}

pub(super) fn ghcup_metadata(
    repo: &Path,
    root: &Path,
    writer: Option<&Writer>,
) -> Result<String, String> {
    let config = document(&repo.join("tools/toolchains/ghcup.toml"))?;
    let metadata = &config["metadata"];
    let url = metadata["url"]
        .as_str()
        .ok_or("missing GHCup metadata URL")?;
    let hash = metadata["sha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("invalid GHCup metadata checksum")?;
    let name = format!("ghcup-{hash}.yaml");
    let file = match writer {
        Some(writer) => fetch(root, writer, &name, url, hash)?,
        None => {
            let rel = Path::new("downloads").join(&name);
            let file = root.join(&rel);
            if crate::clean::local(root, &rel)?.is_none() || !checked(&file, hash)? {
                return Err(
                    "missing verified GHCup catalog. Run kio-ci toolchain install haskell first"
                        .into(),
                );
            }
            file
        }
    };
    let source = file
        .to_str()
        .ok_or("invalid path to GHCup metadata")?
        .replace('\\', "/")
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F");
    let prefix = if cfg!(windows) { "file:///" } else { "file://" };
    Ok(format!("{prefix}{source}"))
}

pub(super) fn haskell(
    repo: &Path,
    root: &Path,
    writer: &Writer,
    recipe: &Recipe,
    setup: &Environment,
) -> Result<(), String> {
    let source = ghcup_metadata(repo, root, Some(writer))?;
    let tool = recipe.version("ghcup").ok_or("missing GHCup pin")?;
    let compiler = recipe.version("ghc").ok_or("missing GHC pin")?;
    let v = recipe.version("cabal-install").ok_or("missing Cabal pin")?;
    if !v.split('.').all(|n| n.parse::<u32>().is_ok()) {
        return Err("invalid Cabal version".into());
    }
    let id = format!("ghcup@{tool}");
    let dir = PathBuf::from(output(setup.command().args(["where", &id]))?)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let exe = PathBuf::from(output(
        setup.command().args(["which", "ghcup", "--tool", &id]),
    )?);
    let store = root.canonicalize().map_err(|e| e.to_string())?;
    if !dir.starts_with(store.join("mise/data/installs"))
        || !exe.canonicalize().is_ok_and(|p| p.starts_with(&dir))
    {
        return Err("GHCup escaped its installation".into());
    }
    let mut cmd = Command::new(&exe);
    setup.apply(&mut cmd);
    if output(cmd.arg("--numeric-version"))? != tool {
        return Err(format!("expected GHCup {tool}"));
    }
    let install = |name: &str, version: &str| {
        let mut cmd = Command::new(&exe);
        setup.apply(&mut cmd);
        cmd.args([
            "--url-source",
            &source,
            "--metadata-fetching-mode",
            "Strict",
            "--cache",
            "install",
            name,
            version,
        ]);
        cmd
    };
    run(install("ghc", compiler).arg("--no-set"), "GHC installation")?;
    let dest = directory(&directory(root, "ghcup")?, "cabal")?.join(v);
    match dest.symlink_metadata() {
        Ok(_) => return cabal(&dest, v, setup),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    let stage = writer.staging().join("cabal");
    let result = run(
        install("cabal", v).arg("--isolate").arg(&stage),
        "Cabal installation",
    )
    .and_then(|()| cabal(&stage, v, setup))
    .and_then(|()| fs::rename(&stage, &dest).map_err(|e| e.to_string()));
    if result.is_err() && stage.exists() {
        fs::remove_dir_all(&stage)
            .map_err(|e| format!("cannot remove {}: {e}", stage.display()))?;
    }
    result
}
