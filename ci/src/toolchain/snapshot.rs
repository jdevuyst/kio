//! Installers publish configuration directories atomically. Readers can
//! keep using the pins of one checkout while another checkout installs.
use super::{manager::directory, recipe::Recipe, store::Writer};
use crate::digest::Key;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn inputs(repo: &Path, environment: &str) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let dir = repo.join(".mise");
    let mut files = vec![(PathBuf::from("empty.toml"), Vec::new())];
    for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "invalid configuration filename")?;
        if (name.starts_with("config") && name.ends_with(".toml"))
            || (name.starts_with("mise") && name.ends_with(".lock"))
        {
            let bytes = fs::read(entry.path()).map_err(|e| format!("{name}: {e}"))?;
            for (id, subdir) in [("optional", "optional"), (environment, "selected")] {
                if id == "development" {
                    continue;
                }
                let target = if name == format!("config.{id}.toml") {
                    "mise.toml"
                } else if name == format!("mise.{id}.lock") {
                    "mise.lock"
                } else {
                    continue;
                };
                files.push((Path::new(subdir).join(target), bytes.clone()));
            }
            files.push((Path::new(".mise").join(name), bytes));
        }
    }
    for name in ["mise.version", "mise.sha256", "rustup.toml", "ghcup.toml"] {
        let file = repo.join("tools/toolchains").join(name);
        if file.try_exists().map_err(|e| e.to_string())? {
            files.push((
                Path::new("tools/toolchains").join(name),
                fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?,
            ));
        }
    }
    Ok(files)
}

pub(super) fn select(
    repo: &Path,
    root: &Path,
    recipe: &Recipe,
    writer: Option<&Writer>,
) -> Result<PathBuf, String> {
    let mut files = inputs(repo, recipe.environment)?;
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut key = Key::default();
    key.add("platform", recipe.platform.as_bytes());
    key.add("environment", recipe.environment.as_bytes());
    for (name, data) in &files {
        key.add(name.to_str().ok_or("invalid configuration path")?, data);
    }
    let config = if writer.is_some() {
        directory(root, "config")?
    } else {
        let path = root.join("config");
        if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(format!(
                "missing toolchain configuration at {}. Run kio-ci toolchain install first",
                path.display()
            ));
        }
        path
    };
    let dest = config.join(key.finish());
    match dest.symlink_metadata() {
        Ok(m) if m.is_dir() => {
            for (name, expected) in files {
                let path = dest.join(name);
                if path
                    .ancestors()
                    .skip(1)
                    .take_while(|p| *p != dest)
                    .any(|p| !p.symlink_metadata().is_ok_and(|m| m.is_dir()))
                    || !path.symlink_metadata().is_ok_and(|m| m.is_file())
                    || !fs::read(&path).is_ok_and(|data| data == expected)
                {
                    return Err(format!(
                        "configuration snapshot mismatch at {}",
                        path.display()
                    ));
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let writer = writer.ok_or(
                "missing configuration snapshot. Run kio-ci toolchain install for this environment",
            )?;
            let stage = directory(writer.staging(), "configuration")?;
            let result = (|| -> io::Result<()> {
                for (name, bytes) in files {
                    let path = stage.join(name);
                    fs::create_dir_all(path.parent().unwrap())?;
                    fs::write(path, bytes)?;
                }
                fs::rename(&stage, &dest)
            })();
            if let Err(e) = result {
                if let Err(cleanup) = fs::remove_dir_all(&stage) {
                    return Err(format!(
                        "cannot publish configuration: {e}. Cannot remove {}: {cleanup}",
                        stage.display()
                    ));
                }
                return Err(format!("cannot publish {}: {e}", dest.display()));
            }
        }
        Ok(_) => {
            return Err(format!(
                "invalid configuration directory {}",
                dest.display()
            ));
        }
        Err(e) => return Err(format!("{}: {e}", dest.display())),
    }
    Ok(dest)
}
