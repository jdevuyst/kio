//! Resolve the entire pool before sampling. Each backend has one place in
//! the draw, regardless of its number of baselines or installed versions.
use super::{Breadth, Endpoints, Policy, Pool, Request, Selection, Versions};
use crate::toolchain::verified::{Helper, Pin};
use crate::toolchain::{Installation, Origin, Support, local::Search};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

impl Selection<'_> {
    /// Check only endpoints the selected programs can use. An embedded
    /// engine requires no external runtime pin.
    pub fn ordinary_pins(&self) -> BTreeSet<Pin> {
        let mut pins = BTreeSet::new();
        for request in &self.requests {
            let Versions::Policy(policy) = request.versions else {
                continue;
            };
            let endpoints = match policy {
                Policy::Any => continue,
                Policy::Lower => Endpoints::Lower,
                Policy::Upper => Endpoints::Upper,
                Policy::Both | Policy::Sample => Endpoints::Both,
            };
            for baseline in request.baselines() {
                if let Some(range) = request.support(baseline) {
                    pins.extend(endpoints.pins(request.host, range));
                }
            }
        }
        pins
    }

    /// Offer only environments required to make this selection runnable.
    /// Optional discoveries and exact local versions are outside the
    /// installer's control. A named sample may omit the lower endpoint.
    fn missing(&self, installed: &[Installation]) -> BTreeSet<(Pin, Option<Helper>)> {
        let mut needs = BTreeSet::new();
        if self.pool == Pool::Discover {
            return needs;
        }
        for request in &self.requests {
            let Versions::Policy(policy) = request.versions else {
                continue;
            };
            for baseline in request.baselines() {
                let Some(range) = request.support(baseline) else {
                    continue;
                };
                if request.choices(range, installed, self.pool).is_ok() {
                    continue;
                }
                let endpoints = match policy {
                    Policy::Lower => Endpoints::Lower,
                    Policy::Both => Endpoints::Both,
                    Policy::Sample if self.pool == Pool::Pinned => Endpoints::Both,
                    Policy::Any | Policy::Sample | Policy::Upper => Endpoints::Upper,
                };
                for pin in endpoints.pins(request.host, range) {
                    let present = installed.iter().any(|tool| {
                        tool.host == pin.host
                            && matches!(tool.origin, Origin::Verified {id, ..} if id == pin.id)
                    });
                    if !present {
                        needs.insert((pin, request.helper()));
                    }
                }
            }
        }
        needs
    }

    pub fn inventory(&self, store: &Path, repo: &Path) -> Result<Inventory, String> {
        Probes::new(repo, store).inventory(self)
    }

    pub fn local_inventory(&self, search: &Search) -> Result<Vec<Installation>, String> {
        self.local_with(|host, helper| search.discover_with(host, helper))
    }

    fn local_with(
        &self,
        mut discover: impl FnMut(&'static str, Option<Helper>) -> Result<Vec<Installation>, String>,
    ) -> Result<Vec<Installation>, String> {
        let mut installed = Vec::new();
        for request in &self.requests {
            if !matches!(
                request.versions,
                Versions::Edition(_) | Versions::Exact(_) | Versions::Policy(Policy::Any)
            ) {
                continue;
            }
            let ranges: Vec<_> = request
                .baselines()
                .filter_map(|b| request.support(b))
                .collect();
            if ranges.is_empty() {
                continue;
            }
            for tool in discover(request.host.name, request.helper())? {
                if ranges.iter().any(|range| range.accepts(&tool.version)) {
                    installed.push(tool);
                }
            }
        }
        Ok(installed)
    }
}

// One planning pass shares observations, never eligibility decisions.
// Local discovery cannot satisfy a verified pin, and a host client may
// require a helper that ordinary cases never use.
pub(crate) struct Probes<'a> {
    repo: &'a Path,
    store: &'a Path,
    search: Search,
    local: BTreeMap<(&'static str, Option<Helper>), Vec<Installation>>,
    pinned: BTreeMap<(Pin, Option<Helper>), Result<Installation, String>>,
}

impl<'a> Probes<'a> {
    pub fn new(repo: &'a Path, store: &'a Path) -> Self {
        Self {
            repo,
            store,
            search: Search::from_system(store),
            local: BTreeMap::new(),
            pinned: BTreeMap::new(),
        }
    }

    pub(crate) fn for_checks(
        &mut self,
        selection: &Selection<'_>,
        preview: bool,
    ) -> Result<Inventory, String> {
        let inventory = self.inventory(selection)?;
        if !preview && let Err(problem) = selection.resolve(&inventory.installed) {
            let missing = selection.missing(&inventory.installed);
            if !missing.is_empty() {
                let details = inventory
                    .failures
                    .iter()
                    .chain(std::iter::once(&problem))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                crate::toolchain::verified::install_pins(self.repo, missing, &details)?;
                // Installation changes PATH discovery and cached failures alike.
                *self = Self::new(self.repo, self.store);
                return self.inventory(selection);
            }
        }
        Ok(inventory)
    }

    pub fn inventory(&mut self, selection: &Selection<'_>) -> Result<Inventory, String> {
        let mut installed = selection.local_with(|host, helper| {
            let key = (host, helper);
            if let Some(tools) = self.local.get(&key) {
                return Ok(tools.clone());
            }
            let tools = self.search.discover_with(host, helper)?;
            self.local.insert(key, tools.clone());
            Ok(tools)
        })?;
        let mut failures = Vec::new();
        for pin in selection.ordinary_pins() {
            let helper = selection
                .requests
                .iter()
                .find(|r| r.host.name == pin.host)
                .expect("pin from selected host")
                .helper();
            let result = self
                .pinned
                .entry((pin, helper))
                .or_insert_with(|| pin.verify_with(self.repo, self.store, helper));
            match result {
                Ok(tool) => installed.push(tool.clone()),
                Err(e) => failures.push(format!("{}/{}: {e}", pin.host, pin.id)),
            }
        }
        Ok(Inventory {
            installed,
            failures,
        })
    }
}

/// Keep verifier diagnostics even when discovery permits skipping a host.
pub struct Inventory {
    pub installed: Vec<Installation>,
    pub failures: Vec<String>,
}

#[derive(Debug)]
pub struct Resolved<'a> {
    pub notices: Vec<String>,
    pub(super) breadth: Breadth,
    pub(super) hosts: Vec<Backend<'a>>,
}

#[derive(Debug)]
pub(super) struct Backend<'a> {
    pub name: &'static str,
    pub baselines: Vec<(&'static str, Choices<'a>)>,
}

#[derive(Debug)]
pub(super) enum Choices<'a> {
    Embedded,
    Draw(Vec<&'a Installation>),
    Both(&'a Installation, &'a Installation),
}

impl Resolved<'_> {
    pub fn hosts(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.hosts.iter().map(|host| host.name)
    }
}

impl Selection<'_> {
    /// Inventory order is search priority for duplicate local versions.
    /// Reject a partial named or pinned pool even for a one-backend draw.
    pub fn resolve<'a>(&self, inventory: &'a [Installation]) -> Result<Resolved<'a>, String> {
        let mut hosts = Vec::new();
        let mut notices = Vec::new();
        let mut errors = Vec::new();
        for request in &self.requests {
            let name = request.host.name;
            let mut baselines = Vec::new();
            let mut missing = Vec::new();
            let mut fallback = Vec::new();
            for baseline in request.baselines() {
                let Some(range) = request.support(baseline) else {
                    baselines.push((baseline.name, Choices::Embedded));
                    continue;
                };
                let result = request.choices(range, inventory, self.pool);
                let label = baseline.name;
                match result {
                    Ok((choices, skipped)) => {
                        if let Some(pin) = skipped {
                            fallback.push(format!("sampling {name}/{label} without {pin}"));
                        }
                        baselines.push((label, choices));
                    }
                    Err(e) => missing.push(format!("{name}/{label}: {e}")),
                }
            }
            if missing.is_empty() {
                notices.extend(fallback);
                hosts.push(Backend { name, baselines });
            } else if self.pool == Pool::Discover {
                notices.push(format!("skipping {name} ({})", missing.join(", ")));
            } else {
                errors.extend(missing);
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        if hosts.is_empty() {
            notices.push("no available host implementations".into());
            return Err(notices.join("\n"));
        }
        Ok(Resolved {
            notices,
            breadth: self.breadth,
            hosts,
        })
    }
}

impl Request<'_> {
    fn choices<'a>(
        &self,
        range: &Support,
        inventory: &'a [Installation],
        pool: Pool,
    ) -> Result<(Choices<'a>, Option<&'static str>), String> {
        let candidates = inventory
            .iter()
            .filter(|tool| tool.host == self.host.name && range.accepts(&tool.version))
            .filter(|tool| {
                !(self.consumer == super::Consumer::HostClient
                    && tool.host == "js"
                    && tool.version.compare_line(&[14]).is_eq())
            });
        let policy = match &self.versions {
            Versions::Edition(_) | Versions::Exact(_) | Versions::Policy(Policy::Any) => {
                let mut local = BTreeMap::new();
                for tool in candidates {
                    if matches!(tool.origin, Origin::Local(_)) {
                        local.entry(&tool.version).or_insert(tool);
                    }
                }
                if let Versions::Exact(version) = &self.versions {
                    let tool = local
                        .get(version)
                        .ok_or_else(|| format!("missing exact version {version}"))?;
                    return Ok((Choices::Draw(vec![tool]), None));
                }
                if local.is_empty() {
                    return Err("no compatible installation".into());
                }
                return Ok((Choices::Draw(local.into_values().collect()), None));
            }
            Versions::Policy(policy) => *policy,
        };

        let lower = range.floor.environment;
        let upper = range.upper(self.host.latest);
        let pin = |id| {
            candidates
                .clone()
                .find(|t| matches!(t.origin, Origin::Verified { id: pin, .. } if id == pin))
        };
        let required = |id| pin(id).ok_or_else(|| format!("missing verified {id}"));
        if policy == Policy::Lower || lower == upper {
            return Ok((Choices::Draw(vec![required(lower)?]), None));
        }
        let high = required(upper)?;
        if policy == Policy::Upper {
            return Ok((Choices::Draw(vec![high]), None));
        }
        if policy == Policy::Sample && pool != Pool::Pinned && pin(lower).is_none() {
            return Ok((Choices::Draw(vec![high]), Some(lower)));
        }
        let low = required(lower)?;
        let choices = if low.version == high.version {
            Choices::Draw(vec![high])
        } else if policy == Policy::Both {
            Choices::Both(low, high)
        } else {
            Choices::Draw(vec![low, high])
        };
        Ok((choices, None))
    }
}

#[cfg(test)]
mod probe_tests {
    use super::*;
    use crate::toolchain::{CATALOG, Environment};

    #[test]
    fn install_offers_respect_the_pool_and_the_consumer() {
        let missing = |args: &[&str]| {
            Selection::parse(&CATALOG, args)
                .unwrap()
                .missing(&[])
                .into_iter()
                .map(|(pin, _)| pin.id)
                .collect::<Vec<_>>()
        };
        assert!(missing(&["--discover-impls", "--impl-version=both"]).is_empty());
        assert!(missing(&["--impls=js"]).is_empty());
        assert!(missing(&["--impls=python@3.10.22"]).is_empty());
        assert_eq!(missing(&["--impls=python"]), ["development"]);
        assert_eq!(
            missing(&["--impls=python", "--impl-version=sample"]),
            ["development"]
        );
        assert_eq!(
            missing(&["--impls=python", "--impl-version=both"]),
            ["development", "python3_10"]
        );
        assert!(missing(&["--pinned-impls"]).contains(&"python3_10"));
    }

    #[test]
    fn reusing_a_probe_preserves_version_and_helper_requirements() {
        let empty = Path::new(".");
        let mut probes = Probes {
            repo: empty,
            store: empty,
            search: Search::from_directories(vec![]),
            local: BTreeMap::new(),
            pinned: BTreeMap::new(),
        };
        let python = Selection::parse(&CATALOG, &["--impls=python"]).unwrap();
        assert!(probes.inventory(&python).unwrap().installed.is_empty());
        probes
            .local
            .get_mut(&("python", None))
            .unwrap()
            .push(Installation {
                host: "python",
                version: "3.12.16".parse().unwrap(),
                origin: Origin::Local(Environment {
                    program: "python3".into(),
                    search: Default::default(),
                    variables: BTreeMap::new(),
                }),
            });
        let checked = probes.inventory(&python).unwrap();
        assert_eq!(checked.installed.len(), 1);
        python.resolve(&checked.installed).unwrap();
        let other = Selection::parse(&CATALOG, &["--impls=python@3.10.22"]).unwrap();
        assert!(
            other
                .resolve(&probes.inventory(&other).unwrap().installed)
                .is_err()
        );
        let client = python.for_host_clients();
        assert!(probes.inventory(&client).unwrap().installed.is_empty());
        assert!(probes.local.contains_key(&("python", Some(Helper::Mypy))));

        let pinned =
            Selection::parse(&CATALOG, &["--impls=python", "--impl-version=upper"]).unwrap();
        for pin in pinned.ordinary_pins() {
            probes.pinned.insert((pin, None), Err("unavailable".into()));
        }
        let rejected = probes.inventory(&pinned).unwrap();
        assert!(rejected.installed.is_empty());
        assert_eq!(rejected.failures.len(), 1);
        assert!(rejected.failures[0].ends_with("unavailable"));
    }
}
