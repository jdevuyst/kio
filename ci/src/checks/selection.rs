//! Resolve whole-check filters before inspecting corpora or toolchains.
//! A path matches a registered leaf or a complete directory component.
use super::{CHECKS, Check, HELP, Scope, options::Options};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

fn covers(path: &str, name: &str) -> bool {
    name == path
        || name
            .strip_prefix(path)
            .is_some_and(|tail| tail.starts_with('/'))
}

pub(super) fn registered(path: &str) -> impl Iterator<Item = &'static Check> + '_ {
    CHECKS.iter().filter(move |check| covers(path, check.id))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Suite {
    Kiodoc,
    Generated,
    Compile,
    Goldens,
    Prime,
    Dynamic,
    Castles,
    Emissions,
    Poc,
    Contrib,
}

impl Suite {
    pub const ALL: [Self; 10] = [
        Self::Kiodoc,
        Self::Generated,
        Self::Compile,
        Self::Goldens,
        Self::Prime,
        Self::Dynamic,
        Self::Castles,
        Self::Emissions,
        Self::Poc,
        Self::Contrib,
    ];

    pub const VERIFIERS: [Self; 2] = [Self::Prime, Self::Dynamic];

    pub fn golden(self) -> bool {
        self == Self::Goldens || Self::VERIFIERS.contains(&self)
    }

    pub fn uses_hosts(self) -> bool {
        !matches!(self, Self::Compile | Self::Kiodoc | Self::Dynamic)
    }

    pub fn source_checks(self) -> bool {
        matches!(
            self,
            Self::Goldens
                | Self::Prime
                | Self::Dynamic
                | Self::Castles
                | Self::Poc
                | Self::Contrib
                | Self::Emissions
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Generated => "generative-tests",
            Self::Kiodoc => "kiodoc",
            Self::Compile => "golden-compile",
            Self::Goldens => "goldens",
            Self::Prime => "kio-prime",
            Self::Dynamic => "dyn-load-prime",
            Self::Castles => "castles",
            Self::Emissions => "emissions",
            Self::Poc => "poc",
            Self::Contrib => "contrib",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn cap(self) -> Option<NonZeroUsize> {
        match self {
            Self::Compile | Self::Goldens | Self::Prime => NonZeroUsize::new(100),
            Self::Dynamic => NonZeroUsize::new(50),
            Self::Emissions => NonZeroUsize::new(1),
            Self::Castles | Self::Poc | Self::Contrib => NonZeroUsize::new(10),
            Self::Generated | Self::Kiodoc => None,
        }
    }
}

pub(super) enum Cases {
    Group,
    Named(BTreeSet<String>),
}

#[derive(Default)]
pub(super) struct Request {
    pub exclusions: Vec<String>,
    pub checks: BTreeMap<String, &'static Check>,
    pub suites: BTreeMap<Suite, Cases>,
}

impl Request {
    pub fn resolve(names: &[&str], options: &Options<'_>) -> Result<Self, String> {
        let exclusions = &options.exclusions;
        let mut request = Self::default();
        if names.is_empty() {
            for check in CHECKS {
                if !matches!(check.scope, Scope::Focused) {
                    request.checks.insert(check.id.to_owned(), check);
                }
            }
            for suite in Suite::ALL {
                // The compile sweep is a subset of ordinary goldens. Resolve
                // the fixed passes below, using the same host selection rules.
                if suite != Suite::Compile && !Suite::VERIFIERS.contains(&suite) {
                    request.suites.insert(suite, Cases::Group);
                }
            }
        }
        let mut seen = BTreeSet::new();
        for &name in names {
            if !seen.insert(name) {
                return Err(format!("repeated check {name}"));
            }
            let (group, case) = name
                .split_once('/')
                .map_or((name, None), |(g, c)| (g, Some(c)));
            if let Some(suite) = Suite::named(group) {
                match case {
                    Some("") => return Err(format!("missing case under {group}")),
                    Some(case) => {
                        let selection = request
                            .suites
                            .entry(suite)
                            .or_insert_with(|| Cases::Named(BTreeSet::new()));
                        let Cases::Named(names) = selection else {
                            return Err(format!("select {group} or individual cases, not both"));
                        };
                        names.insert(case.to_owned());
                    }
                    None => {
                        if request.suites.insert(suite, Cases::Group).is_some() {
                            return Err(format!("select {group} or individual cases, not both"));
                        }
                    }
                }
            } else {
                let mut matches = registered(name).peekable();
                if matches.peek().is_none() {
                    return Err(format!("unknown native check {name:?}\n{HELP}"));
                }
                for check in matches {
                    request.checks.insert(check.id.to_owned(), check);
                }
            }
        }
        // A host list narrows the ordinary suite. Fixed verifiers are
        // independent of that list and can be added back explicitly.
        let grouped = matches!(request.suites.get(&Suite::Goldens), Some(Cases::Group))
            && !exclusions.contains(Suite::Goldens.name());
        if !options.verifiers.is_empty() && !grouped {
            return Err("--impl-verification requires the goldens group".into());
        }
        if grouped {
            for leaf in Suite::VERIFIERS {
                if options.verifiers.contains(&leaf) {
                    if exclusions.contains(leaf.name()) || request.suites.contains_key(&leaf) {
                        return Err(format!("conflicting selection for {}", leaf.name()));
                    }
                    request.suites.insert(leaf, Cases::Group);
                } else if !options.named_hosts() {
                    request.suites.entry(leaf).or_insert(Cases::Group);
                }
            }
        }
        // Resolve every exclusion against the original union, so an
        // overlapping parent and leaf mean the same in either order.
        let mut removed = BTreeSet::new();
        for &name in exclusions {
            if let Some(suite) = Suite::named(name)
                && request.suites.remove(&suite).is_some()
            {
                removed.insert(name.to_owned());
                continue;
            }
            let mut matching = request
                .checks
                .keys()
                .filter(|id| covers(name, id))
                .peekable();
            if matching.peek().is_none() {
                return Err(format!(
                    "--exclude={name} does not match a selected check or group"
                ));
            }
            removed.extend(matching.cloned());
        }
        request.checks.retain(|id, _| !removed.contains(id));
        if request.checks.is_empty() && request.suites.is_empty() {
            return Err("exclusions removed every selected check".into());
        }
        // The sweep operates on the same source directories as named
        // goldens and must not race their dependency setup.
        if request.suites.contains_key(&Suite::Compile) && request.suites.keys().any(|s| s.golden())
        {
            return Err("choose compile checks or named goldens in this request".into());
        }
        request.exclusions.extend(removed);
        if names.is_empty() {
            request.checks.retain(|id, check| {
                if let Some(platform) = check.missing_platform() {
                    request.exclusions.push(format!("{id} requires {platform}"));
                    false
                } else {
                    true
                }
            });
            if request.checks.is_empty() && request.suites.is_empty() {
                return Err("no checks apply to this platform".into());
            }
        }
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_check_has_a_unique_unambiguous_path() {
        for check in CHECKS {
            let id = check.id;
            assert!(
                id.split('/')
                    .all(|part| !part.is_empty() && !part.starts_with('-')),
                "{id}"
            );
            assert_eq!(registered(id).count(), 1, "ambiguous check path {id}");
            let group = id.split('/').next().unwrap();
            assert!(Suite::named(group).is_none(), "{id} shadowed by {group}");
            if let Scope::Platform(platform) = check.scope {
                assert!(
                    matches!(platform, "linux" | "macos" | "windows" | "unix"),
                    "{id} requires unknown platform {platform}"
                );
            }
        }
    }

    #[test]
    fn standard_selection_includes_every_applicable_check_once() {
        let request = Request::resolve(&[], &Options::default()).unwrap();
        assert_eq!(request.suites.len(), Suite::ALL.len() - 1);
        assert!(!request.suites.contains_key(&Suite::Compile));
        let mut focused_count = 0;
        for check in CHECKS {
            let focused = matches!(check.scope, Scope::Focused);
            focused_count += usize::from(focused);
            assert_eq!(
                request.checks.contains_key(check.id),
                !focused && check.missing_platform().is_none(),
                "{}",
                check.id
            );
            if let Some(platform) = check.missing_platform() {
                assert!(
                    request
                        .exclusions
                        .contains(&format!("{} requires {platform}", check.id))
                );
            }
        }
        assert_eq!(
            request.checks.len() + request.exclusions.len() + focused_count,
            CHECKS.len()
        );
    }
}
