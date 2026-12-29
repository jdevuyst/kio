//! A managed command sees the selected pins even if its working directory
//! contains a different mise configuration. Leave the parent shell alone.
use super::{Environment, recipe::Recipe};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

impl Recipe {
    pub fn direct(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.versions
            .iter()
            .filter(|(name, _)| !matches!(*name, "mise" | "rustup" | "ghc" | "cabal-install"))
            .map(|(name, v)| (*name, v.as_str()))
    }
    pub fn version(&self, name: &str) -> Option<&str> {
        self.versions
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
    }
}

pub(super) fn managed(
    root: &Path,
    config: &Path,
    manager: PathBuf,
    recipe: &Recipe,
) -> Result<Environment, String> {
    let enabled = recipe
        .direct()
        .map(|(name, _)| name)
        .collect::<Vec<_>>()
        .join(",");
    isolated(root, config, manager, recipe.environment, &enabled)
}

pub(super) fn helper_store(root: &Path) -> Result<PathBuf, String> {
    let helpers = env::var_os("KIO_GENERAL_MISE_DATA_DIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("mise/helpers"));
    if !helpers.is_absolute() {
        return Err("KIO_GENERAL_MISE_DATA_DIR must be an absolute directory".into());
    }
    Ok(helpers)
}

pub(super) fn isolated(
    root: &Path,
    config: &Path,
    manager: PathBuf,
    environment: &str,
    enabled: &str,
) -> Result<Environment, String> {
    let helpers = helper_store(root)?;
    let mut vars = BTreeMap::<String, Option<OsString>>::new();
    vars.insert(
        "KIO_GENERAL_MISE_DATA_DIR".into(),
        Some(helpers.into_os_string()),
    );
    for (key, _) in env::vars_os() {
        if let Some(name) = key.to_str()
            && name.starts_with("MISE_")
            && name.ends_with("_VERSION")
        {
            vars.insert(name.to_owned(), None);
        }
    }
    for key in [
        "MISE_CONFIG_FILE",
        "MISE_SHARED_INSTALL_DIRS",
        "GHCUP_USE_XDG_DIRS",
    ] {
        vars.insert(key.into(), None);
    }
    for (key, dir) in [
        ("KIO_TOOLCHAINS_ROOT", ""),
        ("MISE_DATA_DIR", "mise/data"),
        ("MISE_CACHE_DIR", "mise/cache"),
        ("MISE_TMP_DIR", "mise/tmp"),
        ("MISE_STATE_DIR", "mise/state"),
        ("MISE_CONFIG_DIR", "mise/config"),
        ("MISE_SYSTEM_CONFIG_DIR", "mise/system-config"),
        ("MISE_SYSTEM_DATA_DIR", "mise/system-data"),
        ("MISE_TRUSTED_CONFIG_PATHS", "config"),
        ("RUSTUP_HOME", "rustup"),
        ("GHCUP_INSTALL_BASE_PREFIX", "ghcup"),
        ("CABAL_DIR", "cabal"),
        ("npm_config_cache", "npm/cache"),
    ] {
        let path = if dir.is_empty() {
            root.to_owned()
        } else {
            root.join(dir)
        };
        vars.insert(key.into(), Some(path.into_os_string()));
    }
    let overlay = if environment == "development" {
        "empty.toml"
    } else {
        "selected/mise.toml"
    };
    let id = config
        .file_name()
        .and_then(|p| p.to_str())
        .ok_or("missing configuration identity")?;
    for (key, value) in [
        ("MISE_GLOBAL_CONFIG_ROOT", config.to_owned()),
        ("MISE_GLOBAL_CONFIG_FILE", config.join(overlay)),
        ("MISE_SYSTEM_CONFIG_FILE", config.join(".mise/config.toml")),
        ("MISE_CEILING_PATHS", config.to_owned()),
    ] {
        vars.insert(key.into(), Some(value.into_os_string()));
    }
    for (key, value) in [
        ("KIO_TOOLCHAIN_IDENTITY", id),
        ("KIO_TOOLCHAIN_ENVIRONMENT", environment),
        (
            "MISE_OVERRIDE_CONFIG_FILENAMES",
            &format!("/.kio-disabled-{id}/config.toml"),
        ),
        ("MISE_OVERRIDE_TOOL_VERSIONS_FILENAMES", "none"),
        ("MISE_ENABLE_TOOLS", enabled),
        ("MISE_USE_TOML", "1"),
        ("MISE_IDIOMATIC_VERSION_FILE", "0"),
        ("MISE_AUTO_ENV", "0"),
        ("MISE_NO_CONFIG", "0"),
        ("MISE_NO_ENV", "1"),
        ("MISE_NO_HOOKS", "1"),
        ("MISE_AUTO_INSTALL", "0"),
        ("MISE_EXEC_AUTO_INSTALL", "0"),
        ("MISE_SELF_UPDATE_AVAILABLE", "0"),
        ("MISE_ENV", ""),
        ("MISE_COLOR", "0"),
        ("MISE_OFFLINE", "1"),
        ("RUSTUP_AUTO_INSTALL", "0"),
        ("GOENV", "off"),
        ("GOTOOLCHAIN", "local"),
    ] {
        vars.insert(key.into(), Some(value.into()));
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let bin = manager.parent().ok_or("missing manager directory")?;
    let search = env::join_paths(std::iter::once(bin.to_owned()).chain(env::split_paths(&path)))
        .map_err(|e| e.to_string())?;
    Ok(Environment {
        program: manager,
        search,
        variables: vars,
    })
}

pub(super) fn output(cmd: &mut Command) -> Result<String, String> {
    let output = cmd
        .output()
        .map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    if !output.status.success() {
        return Err(format!(
            "{} ({}): {}",
            cmd.get_program().to_string_lossy(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|e| e.to_string())?
        .trim_end()
        .to_string())
}
