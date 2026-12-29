//! A profile supplies ordinary arguments. The planner and workers only
//! see the expansion, so copying a displayed command takes the same path.
use super::{
    options::{HostOption, Options},
    results,
    selection::{Cases, Request, Suite},
};

enum Workload {
    // Use the default inventory. The argument selects a global case policy.
    Standard(&'static str),
    // Select only these checks and the suites with explicit caps.
    Portability(&'static [&'static str]),
}

struct Profile {
    name: &'static str,
    description: &'static str,
    workload: Workload,
    caps: &'static [(Suite, usize)],
    hosts: &'static [&'static str],
}

const PROFILES: &[Profile] = &[
    Profile {
        name: "linux-ci",
        description: "Standard checks with sampled cases, pinned hosts and sampled tool versions",
        workload: Workload::Standard("--sample-cases"),
        hosts: &["--pinned-impls", "--sample-impls", "--impl-version=sample"],
        caps: &[(Suite::Dynamic, 10)],
    },
    Profile {
        name: "exhaustive",
        description: "Standard checks with every eligible case, all pinned hosts and both endpoints",
        workload: Workload::Standard("--all-cases"),
        hosts: &["--pinned-impls", "--all-impls", "--impl-version=both"],
        caps: &[],
    },
    Profile {
        name: "macos-ci",
        description: "macOS compiler, editor, documentation, castle and JavaScript compilation checks",
        workload: Workload::Portability(&[
            "scheduler-self-test",
            "scheduler-tests",
            "compiler-tests",
            "castle-contract-selftest",
            "kiodoc",
            "docs/package",
            "lsp-tests",
        ]),
        caps: &[(Suite::Compile, 100), (Suite::Castles, 5)],
        hosts: &[
            "--impls=js,ts,rust,swift",
            "--all-impls",
            "--impl-version=upper",
        ],
    },
    Profile {
        name: "windows-ci",
        description: "Windows portability checks and JavaScript compilation without running host code",
        workload: Workload::Portability(&[
            "scheduler-self-test",
            "scheduler-tests",
            "compiler-library",
            "compiler-smoke",
        ]),
        caps: &[(Suite::Compile, 100)],
        hosts: &[],
    },
];

fn named(name: &str) -> Result<&'static Profile, String> {
    PROFILES
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| format!("unknown profile {name:?}. Use kio-ci test profile list"))
}

impl Profile {
    fn expand(&self, args: Vec<String>) -> Result<Vec<String>, String> {
        // Validate explicit options together before applying defaults. In
        // particular two explicit policies for one scope still conflict.
        let (options, mut filters) = Options::parse(&args)?;
        let mut expanded = Vec::new();
        let use_portability_checks =
            filters.is_empty() && matches!(self.workload, Workload::Portability(_));
        if let Workload::Portability(checks) = self.workload
            && use_portability_checks
        {
            filters.extend_from_slice(checks);
            filters.extend(self.caps.iter().map(|(suite, _)| suite.name()));
            expanded.extend(checks.iter().map(|s| (*s).to_owned()));
        }

        // Exclusions and the named host pool can remove inherited scopes.
        // Derive defaults from the same logical groups the planner will see.
        let request = Request::resolve(&filters, &options)?;
        let mut hosts = Vec::new();
        let has = |axis| {
            options
                .implementations
                .iter()
                .any(|arg| HostOption::of(arg) == Some(axis))
        };
        if !options.lint_only
            && request
                .suites
                .keys()
                .any(|suite| suite.uses_hosts() && *suite != Suite::Prime)
        {
            for &flag in self.hosts {
                let axis = HostOption::of(flag).expect("implementation setting in profile");
                // The version default belongs to the pool. A replacement
                // pool gets its own default, including exact version lists.
                if !has(axis) && !(axis == HostOption::Version && has(HostOption::Pool)) {
                    hosts.push(flag.to_owned());
                }
            }
        }
        if !use_portability_checks {
            expanded.append(&mut hosts);
        }
        if let Workload::Standard(global) = self.workload
            && !options.has_global_policy()
            && request
                .suites
                .iter()
                .any(|(suite, cases)| suite.cap().is_some() && matches!(cases, Cases::Group))
        {
            expanded.push(global.to_owned());
        }
        for &(suite, cap) in self.caps {
            if use_portability_checks {
                expanded.push(suite.name().into());
            }
            if matches!(request.suites.get(&suite), Some(Cases::Group))
                && options.inherits_cap(suite)
            {
                expanded.push(format!("--case-coverage={}:{cap}", suite.name()));
            }
        }
        expanded.extend(hosts);
        expanded.extend(args);
        Ok(expanded)
    }
}

pub(super) fn expand(args: &[String]) -> Result<Vec<String>, String> {
    let mut profile = None;
    let mut explicit = Vec::new();
    for arg in args {
        if let Some(name) = arg.strip_prefix("--profile=") {
            if profile.replace(named(name)?).is_some() {
                return Err("choose one --profile".into());
            }
        } else {
            explicit.push(arg.clone());
        }
    }
    match profile {
        Some(p) => p.expand(explicit),
        None => Ok(explicit),
    }
}

pub(super) fn describe(args: &[String]) -> Result<(), String> {
    match args {
        [] => {
            println!("Select checks with kio-ci test run. Use kio-ci test list to see them.");
            for suite in Suite::ALL {
                if let Some(n) = suite.cap() {
                    println!("{} samples up to {n} cases per bucket.", suite.name());
                }
            }
            println!(
                "Use kio-ci test profile list for named selections and kio-ci test profile show NAME for a command."
            );
        }
        [action] if action == "list" => {
            for p in PROFILES {
                println!("{}\t{}", p.name, p.description);
            }
        }
        [action, name] if action == "show" => {
            let args = named(name)?.expand(vec![])?;
            println!("{}", results::command(args.iter().map(String::as_str)));
        }
        _ => return Err("usage: kio-ci test profile [list | show NAME]".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_focused_check_is_reachable_from_a_portability_job() {
        let mut reachable = std::collections::BTreeSet::new();
        for profile in PROFILES {
            if matches!(profile.workload, Workload::Portability(_)) {
                let args = profile.expand(Vec::new()).unwrap();
                let (options, names) = Options::parse(&args).unwrap();
                let request = Request::resolve(&names, &options).unwrap();
                reachable.extend(request.checks.into_keys());
            }
        }
        for check in super::super::CHECKS {
            if matches!(check.scope, super::super::Scope::Focused) {
                assert!(
                    reachable.contains(check.id),
                    "no portability job runs {}",
                    check.id
                );
            }
        }
    }

    #[test]
    fn global_and_scoped_overrides_replace_only_inherited_options() {
        let profile = named("linux-ci").unwrap();
        let flags = |args: &[&str]| {
            profile
                .expand(args.iter().map(|s| (*s).to_owned()).collect())
                .unwrap()
        };
        let seed = "--case-seed=two words";
        assert_eq!(
            flags(&["--all-cases", seed]),
            [
                "--pinned-impls",
                "--sample-impls",
                "--impl-version=sample",
                "--all-cases",
                seed
            ]
        );
        let cap = "--case-coverage=goldens:5";
        assert_eq!(
            flags(&["--discover-impls", cap]),
            ["--sample-impls", "--sample-cases", "--discover-impls", cap]
        );
        assert_eq!(
            flags(&["dyn-load-prime"]),
            [
                "--sample-cases",
                "--case-coverage=dyn-load-prime:10",
                "dyn-load-prime"
            ]
        );
        assert_eq!(flags(&["kio-prime"]), ["--sample-cases", "kio-prime"]);
        assert_eq!(
            flags(&["--exclude=goldens"]),
            [
                "--pinned-impls",
                "--sample-impls",
                "--impl-version=sample",
                "--sample-cases",
                "--exclude=goldens"
            ]
        );
        assert_eq!(
            flags(&["--exclude=dyn-load-prime"]),
            [
                "--pinned-impls",
                "--sample-impls",
                "--impl-version=sample",
                "--sample-cases",
                "--exclude=dyn-load-prime"
            ]
        );
    }
}
