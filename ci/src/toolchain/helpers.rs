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

pub(super) const RYL: &str = "github:owenlamont/ryl";
pub(super) const CARGO_RYL: &str = "cargo:ryl";

// The upstream release has no Intel Mac archive. Both routes use its pin.
pub(super) fn ryl(platform: &str) -> &'static str {
    if platform == "macos-x64" {
        CARGO_RYL
    } else {
        RYL
    }
}

pub(super) fn pin_name(id: &str) -> &str {
    if id == CARGO_RYL { RYL } else { id }
}

const MINIMAL: &[&str] = &[
    "tree-sitter",
    "actionlint",
    "zizmor",
    "sccache",
    "shellcheck",
    RYL,
    "ripgrep",
    "aqua:wasm-bindgen/wasm-pack",
    "npm:markdownlint-cli2",
];
const CORE_EXTRAS: &[&str] = &[
    "pipx",
    "pipx:mypy",
    "http:kio-firefox",
    "http:kio-lean",
    "http:kio-verus",
];
const COVERAGE: &str = "cargo:cargo-llvm-cov";
const OPTIONAL: &[&str] = &[
    "cargo:cargo-fuzz",
    "cargo:cargo-mutants",
    COVERAGE,
    "cargo:cargo-audit",
    "aqua:axodotdev/cargo-dist",
    "npm:@devcontainers/cli",
];

/// Optional Cargo subcommands can run Cargo themselves even when invoked directly.
pub(crate) fn cargo_plugins() -> impl Iterator<Item = &'static str> {
    OPTIONAL
        .iter()
        .filter_map(|id| id.strip_prefix("cargo:"))
        .filter(|name| name.starts_with("cargo-"))
}

pub(super) enum Profile {
    Minimal,
    Core,
}

impl Profile {
    pub(super) fn languages(&self, os: &str) -> &'static [&'static str] {
        match (os, self) {
            ("windows", _) => &["rust"],
            (_, Self::Minimal) => &["js", "ts", "rust"],
            (_, Self::Core) => &["js", "ts", "python", "rust"],
        }
    }

    pub(super) fn helpers(self, platform: &str) -> impl Iterator<Item = &'static str> {
        let extra: &[&str] = match self {
            Self::Minimal => &[],
            Self::Core => CORE_EXTRAS,
        };
        let linter = ryl(platform);
        MINIMAL
            .iter()
            .chain(extra)
            .map(move |&id| if id == RYL { linter } else { id })
    }
}

#[derive(Debug)]
pub(super) struct Tool {
    pub id: &'static str,
    pub version: String,
}

impl Tool {
    pub(super) fn llvm_component(&self) -> Option<&'static str> {
        (self.id == COVERAGE).then_some("llvm-tools")
    }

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

    fn install_request(&self) -> String {
        // With a command-line version, mise can resolve a Cargo request
        // outside the lock. Select the exact request in the helper overlay.
        if self.id == CARGO_RYL {
            self.id.to_owned()
        } else {
            self.spec()
        }
    }
}

pub(super) fn known(name: &str) -> Result<&'static str, String> {
    Profile::Core
        .helpers(&super::recipe::platform()?)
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
        } else if matches!(tool, "pipx:mypy" | "pipx") {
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
                version: config.tool(pin_name(id))?,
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
    // The caller has verified rustup and still holds the installation lock.
    if let Some(component) = recipe.helpers.iter().find_map(Tool::llvm_component) {
        let rust = recipe.version("rust").ok_or("coverage requires Rust")?;
        let mut rustup = Command::new(setup.companion("rustup")?);
        setup.apply(&mut rustup);
        run(
            rustup.args(["component", "add", component, "--toolchain", rust]),
            "installing Rust coverage tools",
        )?;
    }
    let mut command = manager(setup, store, config, recipe)?;
    command
        .env_remove("MISE_OFFLINE")
        .args(["install", "--locked", "-y"])
        .args(recipe.helpers.iter().map(Tool::install_request));
    run(&mut command, "helper installation")
}

// cargo-llvm-cov otherwise offers to install its dependencies on first use.
// Select just the two matching executables without adding LLVM to PATH.
fn coverage_tools(
    setup: &mut Environment,
    programs: &Programs,
    recipe: &Recipe,
    component: &str,
) -> Result<(), String> {
    let rust = recipe.version("rust").ok_or("coverage requires Rust")?;
    let installed = programs.probe(
        setup,
        "rustup",
        &["component", "list", "--installed", "--toolchain", rust],
    )?;
    let lib = programs.probe(setup, "rustc", &["--print", "target-libdir"])?;
    let host = Path::new(&lib)
        .parent()
        .ok_or("missing Rust host directory")?;
    let triple = host
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("missing Rust host triple")?;
    let required = format!("{component}-{triple}");
    if !installed.lines().any(|name| name == required) {
        return Err(format!(
            "Rust {rust} missing {component}. Run kio-ci toolchain install rust --helpers={COVERAGE}"
        ));
    }
    let owner = programs
        .path("rustc")?
        .parent()
        .and_then(Path::parent)
        .ok_or("missing Rust toolchain")?;
    let mut tools = Programs::new(owner)?;
    tools.siblings(&host.join("bin"), &["llvm-cov", "llvm-profdata"], owner)?;
    for (key, name) in [("LLVM_COV", "llvm-cov"), ("LLVM_PROFDATA", "llvm-profdata")] {
        tools.probe(setup, name, &["--version"])?;
        setup
            .variables
            .insert(key.into(), Some(tools.path(name)?.into()));
    }
    setup
        .variables
        .insert("CARGO_LLVM_COV_SETUP".into(), Some("no".into()));
    Ok(())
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
        if let Some(component) = tool.llvm_component() {
            coverage_tools(setup, programs, recipe, component)?;
        }
        if matches!(tool.id, "pipx:mypy" | CARGO_RYL | COVERAGE) {
            let name = tool.executable();
            let args = if tool.id == COVERAGE {
                &["llvm-cov", "--version"][..]
            } else {
                &["--version"]
            };
            let reply = tools.probe(setup, name, args)?;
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
    fn only_intel_macs_build_ryl_from_the_release_pin() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let config = Config::load(repo, "").unwrap();
        let version = config.tool(RYL).unwrap();
        for platform in [
            "macos-x64",
            "macos-arm64",
            "linux-x64",
            "linux-arm64",
            "windows-x64",
        ] {
            let id = if platform == "macos-x64" {
                CARGO_RYL
            } else {
                RYL
            };
            for profile in [Profile::Minimal, Profile::Core] {
                let linters = profile
                    .helpers(platform)
                    .filter(|&name| pin_name(name) == RYL)
                    .collect::<Vec<_>>();
                assert_eq!(linters, [id]);
            }
            let tool = resolve(repo, &[id], &config).unwrap().pop().unwrap();
            assert_eq!(tool.executable(), "ryl");
            assert_eq!(tool.version, version);
            assert_eq!(tool.spec(), format!("{id}@{version}"));
            if id == CARGO_RYL {
                assert!(validate(&[id], &[]).is_err());
                validate(&[id], &["rust"]).unwrap();
                assert_eq!(tool.install_request(), "cargo:ryl");
            } else {
                validate(&[id], &[]).unwrap();
                assert_eq!(tool.install_request(), tool.spec());
            }
        }
    }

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
