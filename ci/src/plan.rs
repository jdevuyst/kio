//! Separate host selection from the number of hosts drawn per case.
//! Resolve every explicit request before passing any work to the sampler.

pub mod compile;
mod draw;
mod resolve;
pub mod witness;

pub use draw::{Assignment, CaseKey, Runner};
pub(crate) use resolve::Probes;
pub use resolve::{Inventory, Resolved};

use crate::toolchain::{Baseline, Catalog, Host, Version};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breadth {
    Sample,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Any,
    Sample,
    Lower,
    Upper,
    Both,
}

pub use crate::toolchain::Endpoints;

impl FromStr for Policy {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        match value {
            "any" => Ok(Self::Any),
            "sample" => Ok(Self::Sample),
            "lower" => Ok(Self::Lower),
            "upper" => Ok(Self::Upper),
            "both" => Ok(Self::Both),
            _ => Err(format!(
                "invalid --impl-version={value}, expected any, sample, lower, upper or both"
            )),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Versions {
    Exact(Version),
    Edition(&'static str),
    Policy(Policy),
}

#[derive(Debug)]
pub struct Request<'a> {
    pub host: &'a Host,
    pub versions: Versions,
    consumer: Consumer,
}

#[derive(Debug, PartialEq, Eq)]
enum Consumer {
    Protocol,
    HostClient,
    Witness(&'static str),
}

impl<'a> Request<'a> {
    fn named(catalog: &'a Catalog, entry: &str, policy: Policy) -> Result<Self, String> {
        let (name, exact) = entry
            .split_once('@')
            .map_or((entry, None), |(n, v)| (n, Some(v)));
        let host = catalog
            .get(name)
            .ok_or_else(|| format!("unknown backend {name:?} in --impls"))?;
        let fixed_engine = host
            .baselines
            .iter()
            .all(|b| b.execution.ordinary_tool().is_none());
        let versions = match exact {
            None => Versions::Policy(policy),
            Some(value) if fixed_engine => {
                let baseline =
                    host.baselines
                        .iter()
                        .find(|b| b.name == value)
                        .ok_or_else(|| {
                            format!("expected a generation baseline for {name}, got {value:?}")
                        })?;
                Versions::Edition(baseline.name)
            }
            Some(value) => Versions::Exact(value.parse().map_err(|e| format!("{name}: {e}"))?),
        };
        let request = Self {
            host,
            versions,
            consumer: Consumer::Protocol,
        };
        if request.baselines().next().is_none() {
            return Err(format!(
                "{entry} is incompatible with every supported {name} baseline"
            ));
        }
        Ok(request)
    }

    fn helper(&self) -> Option<crate::toolchain::verified::Helper> {
        (self.consumer != Consumer::Protocol && self.host.name == "python")
            .then_some(crate::toolchain::verified::Helper::Mypy)
    }

    pub(crate) fn support<'b>(
        &self,
        baseline: &'b Baseline,
    ) -> Option<&'b crate::toolchain::Support> {
        match self.consumer {
            Consumer::Protocol => baseline.execution.ordinary_tool(),
            Consumer::HostClient | Consumer::Witness(_) => Some(baseline.execution.host_tool()),
        }
    }

    pub fn baselines(&self) -> impl Iterator<Item = &Baseline> {
        self.host
            .baselines
            .iter()
            .filter(|line| !matches!(self.consumer, Consumer::Witness(name) if name != line.name))
            .filter(|line| match &self.versions {
                Versions::Exact(v) => line
                    .execution
                    .ordinary_tool()
                    .is_some_and(|tool| tool.accepts(v)),
                Versions::Edition(name) => line.name == *name,
                Versions::Policy(_) => true,
            })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Pool {
    #[default]
    Discover,
    Named,
    Pinned,
}

#[derive(Debug)]
pub struct Selection<'a> {
    pub pool: Pool,
    pub breadth: Breadth,
    pub requests: Vec<Request<'a>>,
}

fn set_once<T>(slot: &mut Option<T>, value: T, choices: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(format!("choose only one of {choices}"));
    }
    Ok(())
}

impl<'a> Selection<'a> {
    /// A host client runs its own tools. In particular JS clients use
    /// Node, whereas protocol cases run in the embedded QuickJS engine.
    /// The historical Node pin is reserved for its trusted offline witness.
    pub fn for_host_clients(mut self) -> Self {
        for request in &mut self.requests {
            request.consumer = Consumer::HostClient;
            if request
                .host
                .baselines
                .iter()
                .all(|b| b.execution.ordinary_tool().is_none())
                && let Versions::Policy(policy) = &mut request.versions
                && *policy != Policy::Any
            {
                *policy = Policy::Upper;
            }
        }
        self
    }

    pub fn parse(catalog: &'a Catalog, args: &[&str]) -> Result<Self, String> {
        let mut pool = None;
        let mut breadth = None;
        let mut policy = None;
        let mut names = None;
        const POOLS: &str = "--discover-impls, --impls=LIST, --pinned-impls";
        const DRAWS: &str = "--sample-impls, --all-impls";
        for &arg in args {
            match arg {
                "--discover-impls" => set_once(&mut pool, Pool::Discover, POOLS)?,
                "--pinned-impls" => set_once(&mut pool, Pool::Pinned, POOLS)?,
                "--sample-impls" => set_once(&mut breadth, Breadth::Sample, DRAWS)?,
                "--all-impls" => set_once(&mut breadth, Breadth::All, DRAWS)?,
                _ if let Some(list) = arg.strip_prefix("--impls=") => {
                    set_once(&mut pool, Pool::Named, POOLS)?;
                    names = Some(list);
                }
                _ if let Some(value) = arg.strip_prefix("--impl-version=") => {
                    if policy.is_some() {
                        return Err("repeated --impl-version".into());
                    }
                    policy = Some(value.parse::<Policy>()?);
                }
                _ => return Err(format!("unknown implementation option {arg:?}")),
            }
        }
        let pool = pool.unwrap_or_default();
        let requested_policy = match (pool, policy) {
            (Pool::Pinned, Some(Policy::Any)) => {
                return Err("--pinned-impls requires pinned versions".into());
            }
            (Pool::Pinned, None) => Policy::Sample,
            (_, value) => value.unwrap_or(Policy::Any),
        };
        let mut requests = Vec::new();
        if let Some(names) = names {
            for entry in names.split(',') {
                let request = Request::named(catalog, entry, requested_policy)?;
                let name = request.host.name;
                if requests.iter().any(|r: &Request| r.host.name == name) {
                    return Err(format!("repeated backend {name} in --impls"));
                }
                requests.push(request);
            }
            if policy.is_some()
                && requests
                    .iter()
                    .all(|r| !matches!(r.versions, Versions::Policy(_)))
            {
                return Err("--impl-version has no unversioned backend to select".into());
            }
        } else {
            requests.extend(catalog.hosts().map(|host| Request {
                host,
                versions: Versions::Policy(requested_policy),
                consumer: Consumer::Protocol,
            }));
        }
        Ok(Self {
            pool,
            breadth: breadth.unwrap_or(Breadth::Sample),
            requests,
        })
    }
}
