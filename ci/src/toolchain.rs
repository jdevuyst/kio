//! The compiler chooses generation baselines. CI chooses tools to exercise them.
mod attest;
mod catalog;
mod delegated;
mod downloads;
pub(crate) use downloads::downloads;
mod export;
mod fresh;
mod helpers;
pub(crate) use helpers::cargo_plugins;
mod inspect;
mod install;
mod inventory;
mod key;
mod locate;
mod managed;
mod manager;
mod recipe;
mod remove;
mod request;
mod setup;
mod uninstall;
pub(crate) use setup::install_missing;
mod smoke;
mod snapshot;
pub mod store;
pub use inspect::inspect;
pub mod local;
pub mod verified;
mod version;
pub use catalog::CATALOG;
use std::collections::BTreeMap;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use verified::Pin;
pub use version::Version;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Endpoints {
    Lower,
    Upper,
    Both,
}

impl Endpoints {
    pub(crate) fn pins(self, host: &Host, range: &Support) -> Vec<Pin> {
        let pin = |id| Pin {
            host: host.name,
            id,
        };
        let low = pin(range.floor.environment);
        let high = pin(range.upper(host.latest));
        match self {
            Endpoints::Lower => vec![low],
            Endpoints::Upper => vec![high],
            Endpoints::Both if low == high => vec![low],
            Endpoints::Both => vec![low, high],
        }
    }
}

#[derive(Debug)]
pub struct Catalog(pub &'static [Host]);

#[derive(Debug)]
pub struct Host {
    pub name: &'static str,
    pub latest: &'static str,
    /// Relative cache directory published by the standard runner.
    pub runner_cache: Option<&'static str>,
    /// Oldest first, matching the compiler's concrete choices.
    pub baselines: &'static [Baseline],
}

#[derive(Debug)]
pub struct Baseline {
    pub name: &'static str,
    pub execution: Execution,
}

#[derive(Debug)]
pub struct JavaScript {
    pub edition: &'static str,
    /// Only for independent Node hosts. Ordinary cases embed locked QuickJS.
    pub node: Support,
}

#[derive(Debug)]
pub enum Execution {
    QuickJs(&'static JavaScript),
    CheckedQuickJs {
        javascript: &'static JavaScript,
        checker: Support,
    },
    Interpreter(Support),
    Compiler(Support),
    CompilerAndRuntime(Support),
}

impl Execution {
    pub fn javascript(&self) -> Option<&'static JavaScript> {
        match self {
            Self::QuickJs(js) | Self::CheckedQuickJs { javascript: js, .. } => Some(js),
            Self::Interpreter(_) | Self::Compiler(_) | Self::CompilerAndRuntime(_) => None,
        }
    }

    /// The tool whose version can vary in an ordinary case.
    pub fn ordinary_tool(&self) -> Option<&Support> {
        match self {
            Self::QuickJs(_) => None,
            _ => Some(self.host_tool()),
        }
    }

    /// Independent hosts exercise a runtime even for an embedded engine.
    pub fn host_tool(&self) -> &Support {
        match self {
            Self::QuickJs(js) => &js.node,
            Self::CheckedQuickJs { checker: tool, .. }
            | Self::Interpreter(tool)
            | Self::Compiler(tool)
            | Self::CompilerAndRuntime(tool) => tool,
        }
    }
}

#[derive(Debug)]
pub struct Endpoint {
    pub line: &'static [u32],
    pub environment: &'static str,
}

#[derive(Debug)]
pub struct Support {
    pub floor: Endpoint,
    pub ceiling: Option<Endpoint>,
}

impl Support {
    pub const fn from_floor(line: &'static [u32], environment: &'static str) -> Self {
        Self {
            floor: Endpoint { line, environment },
            ceiling: None,
        }
    }

    pub fn accepts(&self, version: &Version) -> bool {
        !version.compare_line(self.floor.line).is_lt()
            && self
                .ceiling
                .as_ref()
                .is_none_or(|cap| !version.compare_line(cap.line).is_gt())
    }

    pub fn upper(&self, latest: &'static str) -> &'static str {
        self.ceiling.as_ref().map_or(latest, |cap| cap.environment)
    }
}

fn languages<'a>(names: impl Iterator<Item = &'a str>) -> Result<Vec<&'static Host>, String> {
    let mut hosts = vec![];
    for name in names {
        let host = CATALOG
            .get(name)
            .ok_or_else(|| format!("unknown language {name:?}"))?;
        if hosts.iter().any(|h: &&Host| h.name == name) {
            return Err(format!("duplicate language {name}"));
        }
        hosts.push(host);
    }
    if hosts.is_empty() {
        return Err("no supported languages".into());
    }
    Ok(hosts)
}

impl Catalog {
    pub fn hosts(&self) -> impl Iterator<Item = &Host> {
        self.0.iter()
    }

    pub fn get(&self, name: &str) -> Option<&Host> {
        self.hosts().find(|h| h.name == name)
    }

    /// Check every concrete choice, including its position and shared JS edition.
    /// The compiler and CI can enumerate the backends in different orders.
    pub fn check_compiler(&self, inventory: &str) -> Result<(), String> {
        let mut reported = BTreeMap::<_, Vec<_>>::new();
        for row in inventory.lines() {
            let mut fields = row.split('\t');
            let (Some(host), Some(name), Some(js), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(format!("invalid compiler baseline row {row:?}"));
            };
            reported.entry(host).or_default().push((name, js));
        }
        for host in self.hosts() {
            let Some(actual) = reported.remove(host.name) else {
                return Err(format!(
                    "CI declares {} but the compiler did not report it",
                    host.name
                ));
            };
            let declared: Vec<_> = host
                .baselines
                .iter()
                .map(|b| {
                    (
                        b.name,
                        b.execution.javascript().map_or("-", |js| js.edition),
                    )
                })
                .collect();
            if actual != declared {
                return Err(format!(
                    "{} baselines (name, JS edition) differ. Compiler {actual:?}, CI {declared:?}",
                    host.name
                ));
            }
        }
        if let Some((name, choices)) = reported.first_key_value() {
            return Err(format!(
                "missing CI compatibility declarations for {name} {choices:?}"
            ));
        }
        Ok(())
    }
}

/// Isolate Cabal checks whose dependencies all come from the project or GHC.
/// Even with --offline, a missing config can bootstrap a repository index.
pub(crate) fn offline_cabal(root: &Path, commands: &mut [&mut Command]) -> Result<(), String> {
    let dir = root.join("cabal");
    fs::create_dir_all(&dir)
        .and_then(|()| fs::write(dir.join("config"), "active-repositories: :none\n"))
        .map_err(|e| format!("configuring Cabal in {}: {e}", dir.display()))?;
    for cmd in commands {
        cmd.env("CABAL_DIR", &dir)
            .env_remove("CABAL_CONFIG")
            .env_remove("GHC_PACKAGE_PATH")
            .env("GHC_ENVIRONMENT", "-");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub program: PathBuf,
    pub search: OsString,
    pub variables: BTreeMap<String, Option<OsString>>,
}

impl Environment {
    pub fn apply(&self, cmd: &mut Command) {
        cmd.env("PATH", &self.search);
        for (name, value) in &self.variables {
            match value {
                Some(v) => cmd.env(name, v),
                None => cmd.env_remove(name),
            };
        }
    }

    /// Resolve companions on the same path used to probe the toolchain.
    pub(crate) fn find(&self, name: &str) -> Option<PathBuf> {
        std::env::split_paths(&self.search).find_map(|dir| local::paths::executable(&dir, name))
    }

    pub(crate) fn companion(&self, name: &str) -> Result<PathBuf, String> {
        self.find(name)
            .ok_or_else(|| format!("missing {name} in selected toolchain"))
    }

    /// Use the same executable and environment for probing and execution.
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        self.apply(&mut cmd);
        cmd
    }
}

/// A local search path is never evidence that an installation passed
/// provisioning's exact pin and companion checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Local(Environment),
    Verified {
        id: &'static str,
        environment: Environment,
    },
}

#[derive(Clone, Debug)]
pub struct Installation {
    pub host: &'static str,
    pub version: Version,
    pub origin: Origin,
}

impl Installation {
    pub fn environment(&self) -> &Environment {
        match &self.origin {
            Origin::Local(env)
            | Origin::Verified {
                environment: env, ..
            } => env,
        }
    }
}
