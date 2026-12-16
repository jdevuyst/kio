//! Keep helpers in a separate part of the project store. They can use the
//! verified languages but cannot take their place on the worker PATH.
use super::{
    Environment,
    install::run,
    locate::Programs,
    managed::output,
    recipe::{Config, Recipe},
};
use std::{path::Path, process::Command};

const MINIMAL: &[&str] = &[
    "tree-sitter",
    "actionlint",
    "zizmor",
    "sccache",
    "shellcheck",
    "pipx",
    "yamllint",
    "ripgrep",
    "aqua:wasm-bindgen/wasm-pack",
    "pipx:mypy",
    "npm:markdownlint-cli2",
    "http:kio-firefox",
];
const PROOFS: &[&str] = &["http:kio-lean", "http:kio-verus"];
const OPTIONAL: &[&str] = &[
    "cargo:cargo-fuzz",
    "cargo:cargo-mutants",
    "cargo:cargo-llvm-cov",
    "cargo:cargo-audit",
    "aqua:axodotdev/cargo-dist",
    "npm:@devcontainers/cli",
];

pub(super) enum Profile {
    Minimal,
    Core,
}

impl Profile {
    pub(super) fn helpers(self) -> impl Iterator<Item = &'static str> {
        let extra: &[&str] = match self {
            Self::Minimal => &[],
            Self::Core => PROOFS,
        };
        MINIMAL.iter().chain(extra).copied()
    }
}

#[derive(Debug)]
pub(super) struct Tool {
    pub id: &'static str,
    pub version: String,
}

impl Tool {
    fn executable(&self) -> &'static str {
        match self.id {
            "ripgrep" => "rg",
            "http:kio-firefox" => "firefox",
            "http:kio-lean" => "lean",
            "http:kio-verus" => "verus",
            "aqua:axodotdev/cargo-dist" => "dist",
            "npm:@devcontainers/cli" => "devcontainer",
            other => other.rsplit([':', '/']).next().unwrap(),
        }
    }
    pub fn spec(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }
}

pub(super) fn known(name: &str) -> Result<&'static str, String> {
    Profile::Core
        .helpers()
        .chain(OPTIONAL.iter().copied())
        .find(|&id| id == name)
        .ok_or_else(|| format!("unknown helper {name:?}"))
}

pub(super) fn validate(tools: &[&str], languages: &[&str]) -> Result<(), String> {
    for &tool in tools {
        let required = if tool.starts_with("cargo:") || tool == "http:kio-verus" {
            "rust"
        } else if tool.starts_with("npm:") {
            "node"
        } else if matches!(tool, "pipx:mypy" | "yamllint" | "pipx") {
            "python"
        } else {
            continue;
        };
        if !languages.contains(&required) {
            return Err(format!(
                "{tool} requires {required} in the selected languages"
            ));
        }
    }
    Ok(())
}

pub(super) fn resolve(
    repo: &Path,
    names: &[&'static str],
    base: &Config,
) -> Result<Vec<Tool>, String> {
    let optional = names
        .iter()
        .any(|id| OPTIONAL.contains(id))
        .then(|| Config::load(repo, ".optional"))
        .transpose()?;
    names
        .iter()
        .map(|&id| {
            let config = if OPTIONAL.contains(&id) {
                optional
                    .as_ref()
                    .ok_or("missing optional helper configuration")?
            } else {
                base
            };
            Ok(Tool {
                id,
                version: config.tool(id)?,
            })
        })
        .collect()
}

fn general_store(setup: &Environment) -> Result<&Path, String> {
    setup.variables["KIO_GENERAL_MISE_DATA_DIR"]
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(Path::new)
        .ok_or_else(|| "cannot determine the general tool store".into())
}

fn manager(
    setup: &Environment,
    store: &Path,
    config: &Path,
    recipe: &Recipe,
) -> Result<Command, String> {
    let mut command = setup.command();
    let mut enabled = recipe.direct().map(|(id, _)| id).collect::<Vec<_>>();
    if recipe.helpers.iter().any(|tool| tool.id == "pipx:mypy") {
        enabled.push("pipx");
    }
    enabled.extend(recipe.helpers.iter().map(|tool| tool.id));
    command
        .current_dir(config)
        .env("MISE_DATA_DIR", general_store(setup)?)
        .env("MISE_GLOBAL_CONFIG_FILE", config.join("optional/mise.toml"))
        .env("MISE_SHARED_INSTALL_DIRS", store.join("mise/data/installs"))
        .env("MISE_ENABLE_TOOLS", enabled.join(","));
    Ok(command)
}

pub(super) fn install(
    setup: &Environment,
    store: &Path,
    config: &Path,
    recipe: &Recipe,
) -> Result<(), String> {
    let mut command = manager(setup, store, config, recipe)?;
    command
        .env_remove("MISE_OFFLINE")
        .args(["install", "--locked", "-y"])
        .args(recipe.helpers.iter().map(Tool::spec));
    run(&mut command, "helper installation")
}

pub(super) fn activate(
    setup: &mut Environment,
    store: &Path,
    config: &Path,
    recipe: &Recipe,
    programs: &Programs,
) -> Result<(), String> {
    let installations = general_store(setup)?.join("installs");
    let mut tools = Programs::new(&installations)?;
    // Lean also ships a C toolchain. Its bin directory must never select
    // the compiler for an unrelated host or for the Kio build.
    let mut proof_tools = Programs::new(&installations)?;
    let query = |args: &[&str]| output(manager(setup, store, config, recipe)?.args(args));
    for tool in &recipe.helpers {
        let id = tool.spec();
        let name = tool.executable();
        let owner = query(&["where", &id]).map_err(|e| format!("missing {id}: {e}"))?;
        let path = query(&["which", name, "--tool", &id])?;
        let owner = Path::new(&owner);
        match name {
            "lean" | "verus" => {
                proof_tools.add(name, path.into(), owner)?;
                if name == "lean" {
                    proof_tools.siblings(&owner.join("bin"), &["lake"], owner)?;
                }
            }
            _ => tools.add(name, path.into(), owner)?,
        }
    }
    programs.include_helpers(&tools, setup)?;
    for tool in &recipe.helpers {
        if matches!(tool.id, "http:kio-lean" | "http:kio-verus") {
            let name = tool.executable();
            let reply = proof_tools.probe(setup, name, &["--version"])?;
            let (key, correct) = if name == "lean" {
                (
                    "KIO_LEAN",
                    reply.starts_with(&format!("Lean (version {},", tool.version)),
                )
            } else {
                (
                    "VERUS",
                    reply.lines().any(|line| {
                        line.split_whitespace()
                            .eq(["Version:", tool.version.as_str()])
                    }),
                )
            };
            if !correct {
                return Err(format!("expected {}, got {reply}", tool.spec()));
            }
            setup
                .variables
                .insert(key.into(), Some(proof_tools.path(name)?.into()));
        }
        if tool.id == "pipx:mypy" {
            let name = tool.executable();
            let reply = tools.probe(setup, name, &["--version"])?;
            if reply
                .split_whitespace()
                .take(2)
                .ne([name, tool.version.as_str()])
            {
                return Err(format!("expected {}, got {reply}", tool.spec()));
            }
        }
    }
    setup.variables.insert(
        "MISE_SHARED_INSTALL_DIRS".into(),
        Some(installations.into_os_string()),
    );
    let mut enabled = recipe.direct().map(|(name, _)| name).collect::<Vec<_>>();
    enabled.extend(recipe.helpers.iter().map(|t| t.id));
    setup
        .variables
        .insert("MISE_ENABLE_TOOLS".into(), Some(enabled.join(",").into()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers_cannot_use_an_ambient_language() {
        for (id, required) in [
            ("cargo:cargo-fuzz", "rust"),
            ("http:kio-verus", "rust"),
            ("npm:@devcontainers/cli", "node"),
            ("pipx:mypy", "python"),
        ] {
            assert!(known(id).is_ok());
            assert!(validate(&[id], &[]).is_err());
            validate(&[id], &[required]).unwrap();
        }
    }
}
