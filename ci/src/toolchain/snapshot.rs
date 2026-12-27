//! Installers publish configuration directories atomically. Readers can
//! keep using the pins of one checkout while another checkout installs.
use super::{
    helpers,
    manager::directory,
    recipe::{Config, Recipe},
    store::Writer,
};
use crate::digest::Key;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

// Every selection on the same platform must see the same helper overlay.
// In particular, verifying Rust alone reuses a minimal installation.
fn ryl_source(repo: &Path, platform: &str) -> Result<Option<String>, String> {
    if helpers::ryl(platform) != helpers::CARGO_RYL {
        return Ok(None);
    }
    let base = Config::load(repo, "")?;
    if !base.contains(helpers::RYL) {
        return Ok(None);
    }
    if base.contains(helpers::CARGO_RYL)
        || Config::load(repo, ".optional")?.contains(helpers::CARGO_RYL)
    {
        return Err("cargo:ryl must use the release pinned by github:owenlamont/ryl".into());
    }
    let version = base.tool(helpers::RYL)?;
    if version.split('.').count() != 3 || version.parse::<super::Version>().is_err() {
        return Err(format!("expected an exact ryl release, got {version:?}"));
    }
    Ok(Some(version))
}

fn inputs(repo: &Path, recipe: &Recipe) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let environment = recipe.environment;
    let ryl = ryl_source(repo, &recipe.platform)?;
    if let Some(request) = recipe
        .helpers
        .iter()
        .find(|tool| tool.id == helpers::CARGO_RYL)
        && ryl.as_ref() != Some(&request.version)
    {
        return Err("ryl release changed since planning".into());
    }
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
                let mut overlay = bytes.clone();
                if id == "optional"
                    && let Some(version) = &ryl
                {
                    let tool = helpers::CARGO_RYL;
                    let options = "default-features = \"false\"\nlocked = \"true\"\n";
                    let entry = if target == "mise.toml" {
                        format!(
                            "\n[tools.\"{tool}\"]\nversion = \"{version}\"\ndepends = [\"rust\"]\n"
                        )
                    } else {
                        format!(
                            "\n[[tools.\"{tool}\"]]\nversion = \"{version}\"\nbackend = \"{tool}\"\n\n[tools.\"{tool}\".options]\n"
                        )
                    };
                    overlay.extend_from_slice(entry.as_bytes());
                    overlay.extend_from_slice(options.as_bytes());
                }
                files.push((Path::new(subdir).join(target), overlay));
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
    let mut files = inputs(repo, recipe)?;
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
                "missing toolchain configuration at {}",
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
            let writer = writer.ok_or("missing configuration snapshot for this environment")?;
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

#[test]
fn intel_mac_ryl_uses_the_locked_release_in_the_helper_overlay() {
    use super::recipe::document;
    let root = crate::scratch::new_directory(&std::env::temp_dir(), "kio-ryl-").unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let release = super::recipe::Config::load(repo, "")
        .unwrap()
        .tool("github:owenlamont/ryl")
        .unwrap();
    let writer = Writer::acquire(&root).unwrap();
    for platform in ["macos-arm64", "linux-x64", "macos-x64"] {
        let recipe = Recipe {
            platform: platform.into(),
            environment: "development",
            versions: vec![],
            prerequisites: vec![],
            helpers: vec![],
        };
        let config = select(repo, &root, &recipe, Some(&writer)).unwrap();
        let helper = config.join("optional");
        let declared = document(&helper.join("mise.toml")).unwrap();
        let locked = document(&helper.join("mise.lock")).unwrap();
        let tool = &declared["tools"]["cargo:ryl"];
        let pin = &locked["tools"]["cargo:ryl"];
        if platform == "macos-x64" {
            assert_eq!(tool["version"], release);
            assert_eq!(tool["depends"], serde_json::json!(["rust"]));
            assert_eq!(tool["default-features"], "false");
            assert_eq!(tool["locked"], "true");
            assert_eq!(pin.as_array().unwrap().len(), 1);
            assert_eq!(pin[0]["backend"], "cargo:ryl");
            assert_eq!(pin[0]["version"], release);
            assert_eq!(pin[0]["options"]["default-features"], "false");
            assert_eq!(pin[0]["options"]["locked"], "true");
        } else {
            assert!(tool.is_null() && pin.is_null());
        }
        assert_eq!(select(repo, &root, &recipe, None).unwrap(), config);
    }
    drop(writer);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn intel_mac_ryl_rejects_missing_or_competing_pins() {
    let repo = crate::scratch::new_directory(&std::env::temp_dir(), "kio-ryl-pins-").unwrap();
    let dir = repo.join(".mise");
    fs::create_dir(&dir).unwrap();
    let source = || ryl_source(&repo, "macos-x64");
    fs::write(
        dir.join("config.toml"),
        "[tools]\n'github:owenlamont/ryl' = '1.2.3'\n",
    )
    .unwrap();
    fs::write(dir.join("config.optional.toml"), "[tools]\n").unwrap();
    fs::write(dir.join("mise.optional.lock"), "").unwrap();
    let lock = dir.join("mise.lock");
    fs::write(
        &lock,
        "[[tools.'github:owenlamont/ryl']]\nversion = '1.2.4'\n",
    )
    .unwrap();
    assert!(source().unwrap_err().contains("no matching lock"));
    fs::write(
        &lock,
        "[[tools.'github:owenlamont/ryl']]\nversion = '1.2.3'\n",
    )
    .unwrap();
    assert_eq!(source().unwrap().as_deref(), Some("1.2.3"));
    fs::write(
        dir.join("mise.optional.lock"),
        "[[tools.'cargo:ryl']]\nversion = '1.2.4'\n",
    )
    .unwrap();
    assert!(source().unwrap_err().contains("cargo:ryl"));
    fs::remove_dir_all(repo).unwrap();
}
