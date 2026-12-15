//! Verify the tool, its manager and its companions once per selected endpoint.
use super::{Environment, Host, Installation, Origin, local::Tool};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub(crate) enum Helper {
    Cargo(&'static str),
    Mypy,
}

pub(crate) fn mypy_version(root: &Path) -> Result<String, String> {
    super::recipe::Config::load(root, "")?.tool("pipx:mypy")
}

impl Helper {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Cargo(name) => name,
            Self::Mypy => "mypy",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Pin {
    pub host: &'static str,
    pub id: &'static str,
}

impl Pin {
    pub(super) fn restriction(self) -> Option<&'static str> {
        // The historical runtime is accepted only for a trusted offline
        // host fixture. Ordinary ES2020 cases use the embedded engine.
        if self.host == "js"
            && self.id == "node14"
            && !cfg!(all(target_os = "linux", target_arch = "x86_64"))
        {
            Some("the Node 14 host check requires Linux x64")
        } else {
            None
        }
    }

    pub fn verify(self, repo: &Path, store: &Path) -> Result<Installation, String> {
        self.verify_with(repo, store, None)
    }

    pub(crate) fn verify_with(
        self,
        repo: &Path,
        store: &Path,
        helper: Option<Helper>,
    ) -> Result<Installation, String> {
        let environment = prepare(repo, store, &[self], helper)?;
        let tool = Tool::for_host(self.host).ok_or("missing version probe")?;
        let version = tool
            .read_version(&environment)
            .ok_or_else(|| format!("cannot read version of {}", environment.program.display()))?;
        Ok(Installation {
            host: self.host,
            version,
            origin: Origin::Verified {
                id: self.id,
                environment,
            },
        })
    }
}

/// Verify the report plugin in the helper directory and select its compiler
/// from the pinned Rust installation.
pub(crate) fn cargo_helper(repo: &Path, helper: &'static str) -> Result<Environment, String> {
    let store = super::store::resolve(repo)?;
    let rust = super::CATALOG.get("rust").expect("Rust is a core tool");
    let pin = Pin {
        host: rust.name,
        id: rust.latest,
    };
    prepare(repo, &store, &[pin], Some(Helper::Cargo(helper)))
}

fn prepare(
    repo: &Path,
    store: &Path,
    pins: &[Pin],
    helper: Option<Helper>,
) -> Result<Environment, String> {
    let name = match helper {
        Some(Helper::Cargo(name)) => Some(super::helpers::known(&format!("cargo:{name}"))?),
        Some(Helper::Mypy) => Some("pipx:mypy"),
        None => None,
    };
    let recipe = super::recipe::Recipe::load(repo, pins, name.as_slice())?;
    from_recipe(repo, store, pins, &recipe)
}

pub(super) fn from_recipe(
    repo: &Path,
    store: &Path,
    pins: &[Pin],
    recipe: &super::recipe::Recipe,
) -> Result<Environment, String> {
    let first = pins.first().ok_or("select at least one language")?;
    let config = super::snapshot::select(repo, store, recipe, None)?;
    let manager = super::manager::Manager::load(repo)?.installed(store)?;
    let mut setup = super::managed::managed(store, &config, manager, recipe)?;
    let programs = super::attest::verify(repo, store, recipe, &mut setup)?;
    if !recipe.helpers.is_empty() {
        super::helpers::activate(&mut setup, store, &config, recipe, &programs)?;
    }
    for pin in pins {
        let tool = Tool::for_host(pin.host).ok_or("missing version probe")?;
        let selected = programs.path(tool.command)?;
        if pin == first {
            setup.program = selected.to_owned();
        }
    }
    Ok(setup)
}

pub(super) fn selection(hosts: &[&'static Host], environment: &str) -> Result<Vec<Pin>, String> {
    hosts
        .iter()
        .map(|host| {
            let id = std::iter::once(host.latest)
                .chain(host.baselines.iter().flat_map(|base| {
                    let range = base.execution.host_tool();
                    [range.floor.environment, range.upper(host.latest)]
                }))
                .find(|id| *id == environment)
                .ok_or_else(|| format!("unknown environment {environment:?} for {}", host.name))?;
            Ok(Pin {
                host: host.name,
                id,
            })
        })
        .collect()
}

/// The consumer check and its setup must use the same Node and CLI.
pub fn devcontainer(repo: &Path) -> Result<Environment, String> {
    for_command(
        repo,
        &["js".into(), "--helpers=npm:@devcontainers/cli".into()],
    )
}

pub fn for_command(from: &Path, args: &[String]) -> Result<Environment, String> {
    let request = super::request::Request::parse("env", args)?;
    for_pins(from, &request.groups[0], &request.helpers)
}

pub(super) fn for_pins(
    from: &Path,
    pins: &[Pin],
    helpers: &[&'static str],
) -> Result<Environment, String> {
    if pins.iter().any(|pin| pin.id == "node14") {
        return Err("the historical Node runtime is reserved for the offline host check".into());
    }
    let repo = super::store::checkout(from)?;
    let store = super::store::resolve(&repo)?;
    let recipe = super::recipe::Recipe::load(&repo, pins, helpers)?;
    let worker = from_recipe(&repo, &store, pins, &recipe)?;
    let names = pins
        .iter()
        .map(|pin| pin.host)
        .collect::<Vec<_>>()
        .join(",");
    let environment = pins[0].id;
    eprintln!("Verified {names} ({environment}) in {}", store.display());
    Ok(worker)
}
