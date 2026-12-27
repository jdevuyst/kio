//! Verify the tool, its manager and its companions once per selected endpoint.
use super::{Environment, Host, Installation, Origin, local::Tool};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub(crate) enum Helper {
    Cargo(&'static str),
    Mypy,
}

pub(crate) fn mypy_version(root: &Path) -> Result<String, String> {
    super::recipe::Config::load(root, "")?.tool("pipx:mypy")
}

impl Helper {
    fn id(self) -> String {
        match self {
            Self::Cargo(name) => format!("cargo:{name}"),
            Self::Mypy => "pipx:mypy".into(),
        }
    }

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
    /// A required host check first tries compatible local tools. If discovery
    /// fails, use the supported upper endpoint and the usual installation offer.
    pub(crate) fn for_check(
        repo: &Path,
        host: &Host,
        range: &super::Support,
        helper: Option<Helper>,
    ) -> Result<Installation, String> {
        let store = super::store::resolve(repo)?;
        let pin = Pin {
            host: host.name,
            id: range.upper(host.latest),
        };
        let verify = || pin.verify_with(repo, &store, helper);
        let tool = match verify() {
            Ok(tool) => tool,
            Err(problem) => {
                install_pins(repo, [(pin, helper)].into(), &problem)?;
                verify()?
            }
        };
        if !range.accepts(&tool.version) {
            return Err(format!(
                "unsupported {} version {}",
                host.name, tool.version
            ));
        }
        Ok(tool)
    }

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

/// The printed commands use the same environment IDs and helper store
/// as the failed probes. Helpers are installed in the development environment.
pub(crate) fn install_pins(
    repo: &Path,
    missing: std::collections::BTreeSet<(Pin, Option<Helper>)>,
    problem: &str,
) -> Result<(), String> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut groups = BTreeMap::<_, BTreeSet<_>>::new();
    let mut helpers = BTreeSet::new();
    for (pin, helper) in missing {
        if let Some(reason) = pin.restriction() {
            return Err(format!("{problem}\n{reason}"));
        }
        groups.entry(pin.id).or_default().insert(pin.host);
        if let Some(helper) = helper {
            groups.entry("development").or_default().insert(pin.host);
            helpers.insert(helper.id());
        }
    }
    let mut commands = Vec::new();
    for (id, hosts) in groups {
        let mut args = vec![hosts.into_iter().collect::<Vec<_>>().join(",")];
        if id != "development" {
            args.push(format!("--environment={id}"));
        } else if !helpers.is_empty() {
            args.push(format!(
                "--helpers={}",
                helpers.iter().cloned().collect::<Vec<_>>().join(",")
            ));
        }
        commands.push(args);
    }
    super::install_missing(repo, &commands, problem)
}

pub(crate) struct CargoHelper {
    pub rust: Environment,
    plugin: PathBuf,
    cargo: PathBuf,
    command: &'static str,
}

impl CargoHelper {
    // Cargo can find a different plugin under CARGO_HOME before searching
    // PATH. Keep the caller's Cargo settings and pass the selected tool the
    // arguments and CARGO executable it would receive from Cargo.
    pub(crate) fn scheduled(&self, launcher: &Path) -> Command {
        let mut child = Command::new(launcher);
        self.rust.apply(&mut child);
        child
            .args(["exec", "--"])
            .arg(&self.plugin)
            .arg(self.command)
            .env("CARGO", &self.cargo);
        child
    }
}

/// Verify the report plugin in the helper directory and select its compiler
/// from the pinned Rust installation.
pub(crate) fn cargo_helper(repo: &Path, helper: &'static str) -> Result<CargoHelper, String> {
    let store = super::store::resolve(repo)?;
    let rust = super::CATALOG.get("rust").expect("Rust is a core tool");
    let pin = Pin {
        host: rust.name,
        id: rust.latest,
    };
    let rust = prepare(repo, &store, &[pin], Some(Helper::Cargo(helper)))?;
    Ok(CargoHelper {
        plugin: rust.companion(helper)?,
        cargo: rust.companion("cargo")?,
        command: helper
            .strip_prefix("cargo-")
            .ok_or("invalid Cargo helper")?,
        rust,
    })
}

fn prepare(
    repo: &Path,
    store: &Path,
    pins: &[Pin],
    helper: Option<Helper>,
) -> Result<Environment, String> {
    let name = helper.map(|h| super::helpers::known(&h.id())).transpose()?;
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

/// Resolve the same development environment as an explicit toolchain
/// request. The check itself never acquires an installer or reads stdin.
pub(crate) fn for_check(from: &Path, args: &[&str]) -> Result<Environment, String> {
    let selection = args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let request = super::request::Request::parse("env", &selection)?;
    let repo = super::store::checkout(from)?;
    let store = super::store::resolve(&repo)?;
    let pins = &request.groups[0];
    let recipe = super::recipe::Recipe::load(&repo, pins, &request.helpers)?;
    let verify = || from_recipe(&repo, &store, pins, &recipe);
    match verify() {
        Ok(setup) => Ok(setup),
        Err(problem) => {
            super::install_missing(&repo, &[selection], &problem)?;
            verify()
        }
    }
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
