//! Parse coverage separately from check names. A scoped policy takes
//! precedence over the global policy in either argument order.
use super::{
    logs::Destination,
    selection::{Cases, Suite},
};
use crate::corpus::Coverage;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    time::SystemTime,
};

#[derive(Clone, Copy)]
enum Policy {
    All,
    Sample,
    Smoke,
    Cap(NonZeroUsize),
}
fn cap(s: &str) -> Result<Policy, String> {
    if s.bytes().all(|c| c.is_ascii_digit())
        && let Ok(n) = s.parse()
    {
        Ok(Policy::Cap(n))
    } else {
        Err(format!("expected a positive case count, got {s:?}"))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum HostOption {
    Pool,
    Breadth,
    Version,
}
impl HostOption {
    pub fn of(arg: &str) -> Option<Self> {
        match arg {
            "--discover-impls" | "--pinned-impls" => Some(Self::Pool),
            "--sample-impls" | "--all-impls" => Some(Self::Breadth),
            _ if arg.starts_with("--impls=") => Some(Self::Pool),
            _ if arg.starts_with("--impl-version=") => Some(Self::Version),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Output {
    #[default]
    Compare,
    Show,
    Refresh,
}

#[derive(Default)]
pub(super) struct Options<'a> {
    pub limits: super::limits::Limits,
    pub memory: Option<super::memory::Policy>,
    global: Option<Policy>,
    scoped: BTreeMap<Suite, Policy>,
    pub verifiers: BTreeSet<Suite>,
    smoke: BTreeSet<String>,
    pub seed: Option<String>,
    pub gen_count: Option<NonZeroUsize>,
    pub gen_seed: Option<u64>,
    pub exclusions: BTreeSet<&'a str>,
    pub cache_base: Option<&'a str>,
    pub logs: Option<Destination<'a>>,
    pub lint_only: bool,
    pub also_lint: bool,
    pub compare_prime: bool,
    pub no_live: bool,
    pub detailed: bool,
    pub output: Output,
    pub no_history: bool,
    pub scheduler_stats: bool,
    pub keep_failed: bool,
    pub impl_seed: Option<u32>,
    pub implementations: Vec<&'a str>,
    pub inherited_hosts: bool,
    pub witness: Option<(crate::plan::witness::Witness, crate::plan::Endpoints)>,
}

fn once<T>(slot: &mut Option<T>, value: T, what: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        Err(format!("repeated or conflicting {what}"))
    } else {
        Ok(())
    }
}

impl<'a> Options<'a> {
    pub fn for_witness(
        witness: crate::plan::witness::Witness,
        endpoints: crate::plan::Endpoints,
    ) -> Self {
        Self {
            witness: Some((witness, endpoints)),
            ..Self::default()
        }
    }

    pub fn parse(args: &'a [String]) -> Result<(Self, Vec<&'a str>), String> {
        let mut options = Self::default();
        let mut names = Vec::new();
        for arg in args {
            let flag = match arg.as_str() {
                "--lint-only" => Some(&mut options.lint_only),
                "--also-lint" => Some(&mut options.also_lint),
                "--compare-kio-prime" => Some(&mut options.compare_prime),
                _ => None,
            };
            if let Some(flag) = flag {
                if std::mem::replace(flag, true) {
                    return Err(format!("repeated {arg}"));
                }
                continue;
            }
            if let Some(value) = arg.strip_prefix("--memory=") {
                if options.memory.is_some() {
                    return Err("repeated --memory".into());
                }
                options.memory = Some(super::memory::Policy::parse(value)?);
                continue;
            }
            if options.limits.parse(arg)? {
                continue;
            }
            if let Some(path) = arg.strip_prefix("--exclude=") {
                if path.is_empty() || !options.exclusions.insert(path) {
                    return Err(format!("empty or repeated exclusion {path:?}"));
                }
                continue;
            }
            if let Some(dir) = arg.strip_prefix("--cache-base=") {
                if dir.is_empty() {
                    return Err("expected --cache-base=DIR".into());
                }
                once(&mut options.cache_base, dir, "--cache-base")?;
                continue;
            }
            if arg == "--keep-logs" {
                once(&mut options.logs, Destination::Automatic, "--keep-logs")?;
                continue;
            }
            if let Some(path) = arg.strip_prefix("--keep-logs=") {
                if path.is_empty() {
                    return Err("expected --keep-logs=DIR".into());
                }
                once(
                    &mut options.logs,
                    Destination::Explicit(path.as_ref()),
                    "--keep-logs",
                )?;
                continue;
            }
            if arg == "--keep-failed" {
                if std::mem::replace(&mut options.keep_failed, true) {
                    return Err("repeated --keep-failed".into());
                }
                continue;
            }
            if arg == "--scheduler-stats" {
                if std::mem::replace(&mut options.scheduler_stats, true) {
                    return Err("repeated --scheduler-stats".into());
                }
                continue;
            }
            if arg == "--no-history" {
                if std::mem::replace(&mut options.no_history, true) {
                    return Err("repeated --no-history".into());
                }
                continue;
            }
            if arg == "--show-output" {
                if std::mem::replace(&mut options.output, Output::Show) != Output::Compare {
                    return Err("repeated --show-output".into());
                }
                continue;
            }
            if arg == "--detailed" {
                if std::mem::replace(&mut options.detailed, true) {
                    return Err("repeated --detailed".into());
                }
                continue;
            }
            if arg == "--no-live" {
                if std::mem::replace(&mut options.no_live, true) {
                    return Err("repeated --no-live".into());
                }
                continue;
            }
            if let Some(name) = arg.strip_prefix("--impl-verification=") {
                let suite = Suite::named(name)
                    .filter(|s| Suite::VERIFIERS.contains(s))
                    .ok_or_else(|| format!("unknown verification scope {name:?}"))?;
                if !options.verifiers.insert(suite) {
                    return Err(format!("repeated verification scope {name}"));
                }
                continue;
            }
            let global = if arg == "--all-cases" {
                Policy::All
            } else if arg == "--sample-cases" {
                Policy::Sample
            } else if let Some(count) = arg.strip_prefix("--sample-cases=") {
                cap(count)?
            } else if let Some(s) = arg.strip_prefix("--case-coverage=") {
                let (scope, policy) = s
                    .split_once(':')
                    .ok_or("expected --case-coverage=SCOPE:POLICY")?;
                let suite = Suite::named(scope)
                    .filter(|s| s.cap().is_some())
                    .ok_or_else(|| format!("unknown case scope {scope:?}"))?;
                let policy = match policy {
                    "all" => Policy::All,
                    "sample" => Policy::Sample,
                    "smoke" if suite == Suite::Dynamic => Policy::Smoke,
                    n => cap(n)?,
                };
                if options.scoped.insert(suite, policy).is_some() {
                    return Err(format!("repeated case policy for {scope}"));
                }
                continue;
            } else if let Some(n) = arg.strip_prefix("--gen-count=") {
                let count = n
                    .parse::<NonZeroUsize>()
                    .map_err(|_| "expected a positive --gen-count")?;
                once(&mut options.gen_count, count, "--gen-count")?;
                continue;
            } else if let Some(s) = arg.strip_prefix("--gen-seed=") {
                let seed = s
                    .parse::<u64>()
                    .map_err(|_| "expected a numeric --gen-seed")?;
                once(&mut options.gen_seed, seed, "--gen-seed")?;
                continue;
            } else if let Some(seed) = arg.strip_prefix("--case-seed=") {
                if seed.is_empty() || seed.contains(char::is_control) {
                    return Err("expected a nonempty, printable --case-seed".into());
                }
                once(&mut options.seed, seed.into(), "--case-seed")?;
                continue;
            } else if let Some(value) = arg.strip_prefix("--impl-seed=") {
                let n = value
                    .parse::<u32>()
                    .map_err(|_| "expected a numeric --impl-seed")?;
                once(&mut options.impl_seed, n, "--impl-seed")?;
                continue;
            } else if HostOption::of(arg).is_some() {
                options.implementations.push(arg);
                continue;
            } else if arg.starts_with('-') {
                return Err(format!("unknown test option {arg:?}"));
            } else {
                names.push(arg.as_str());
                continue;
            };
            once(&mut options.global, global, "global case policy")?;
        }
        Ok((options, names))
    }

    // A replay must draw the same sample but cannot reuse occupied log paths.
    pub fn replay(&self, names: &[String]) -> Vec<String> {
        let mut replay = names.to_vec();
        if self.inherited_hosts && self.implementations.is_empty() {
            replay.retain(|arg| HostOption::of(arg).is_none());
        }
        for arg in &mut replay {
            if arg.starts_with("--keep-logs=") {
                *arg = "--keep-logs".into();
            }
        }
        for (flag, seed) in [
            ("--case-seed=", self.seed.clone()),
            ("--impl-seed=", self.impl_seed.map(|n| n.to_string())),
            ("--gen-seed=", self.gen_seed.map(|n| n.to_string())),
        ] {
            if let Some(seed) = seed
                && !names.iter().any(|arg| arg.starts_with(flag))
            {
                replay.push(format!("{flag}{seed}"));
            }
        }
        replay
    }

    pub fn named_hosts(&self) -> bool {
        self.implementations
            .iter()
            .any(|arg| arg.starts_with("--impls="))
    }

    fn scoped_policy(&self, suite: Suite) -> Option<Policy> {
        self.scoped.get(&suite).copied().or_else(|| {
            if Suite::VERIFIERS.contains(&suite) {
                self.scoped.get(&Suite::Goldens).copied()
            } else {
                None
            }
        })
    }

    pub fn has_global_policy(&self) -> bool {
        self.global.is_some()
    }

    pub fn inherits_cap(&self, suite: Suite) -> bool {
        self.global.is_none()
            && self.scoped_policy(suite).is_none()
            && !self.exclusions.contains(suite.name())
    }

    pub fn validate(&self, requests: &BTreeMap<Suite, Cases>) -> Result<(), String> {
        if self.lint_only && (self.compare_prime || self.also_lint) {
            return Err(
                "--lint-only cannot be combined with --also-lint or --compare-kio-prime".into(),
            );
        }
        if (self.lint_only || self.also_lint || self.compare_prime)
            && (requests.is_empty()
                || requests.iter().any(|(suite, cases)| {
                    !matches!(cases, Cases::Named(_))
                        || !suite.source_checks()
                        || (self.also_lint && !suite.golden())
                        || (self.compare_prime && !matches!(suite, Suite::Goldens | Suite::Prime))
                }))
        {
            return Err(
                "choose named cases that support the requested lint or Kio′ comparison".into(),
            );
        }
        if self.cache_base.is_some()
            && requests
                .keys()
                .filter(|s| !Suite::VERIFIERS.contains(s))
                .count()
                != 1
        {
            return Err("--cache-base requires one runner suite".into());
        }
        for suite in self.scoped.keys() {
            if !matches!(requests.get(suite), Some(Cases::Group)) {
                return Err(format!("case override needs the {} group", suite.name()));
            }
        }
        if (self.global.is_some() || self.seed.is_some())
            && !requests
                .iter()
                .any(|(suite, cases)| *suite != Suite::Generated && matches!(cases, Cases::Group))
        {
            return Err("case options require a whole suite".into());
        }
        Ok(())
    }

    pub fn coverage<'request>(
        &'request mut self,
        suite: Suite,
        cases: &'request Cases,
        root: &std::path::Path,
    ) -> Result<Coverage<'request>, String> {
        if let Cases::Named(names) = cases {
            return Ok(Coverage::Named(names));
        }
        if suite == Suite::Kiodoc {
            return Ok(Coverage::All);
        }
        let per_bucket = match self.scoped_policy(suite).or(self.global).unwrap_or(
            if matches!(
                suite,
                Suite::Goldens | Suite::Prime | Suite::Poc | Suite::Emissions
            ) {
                Policy::All
            } else {
                Policy::Sample
            },
        ) {
            Policy::All => return Ok(Coverage::All),
            Policy::Smoke => {
                self.smoke = super::fixtures::Goldens::read(root)?
                    .loader_smoke
                    .into_iter()
                    .map(|name| format!("00_success/{name}"))
                    .collect();
                return Ok(Coverage::Manifest(&self.smoke));
            }
            Policy::Sample => suite.cap().ok_or("suite requires named cases")?,
            Policy::Cap(n) => n,
        };
        if self.seed.is_none() {
            let stamp = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            self.seed = Some(stamp.to_string());
        }
        Ok(Coverage::Sample {
            per_bucket,
            seed: self.seed.as_deref().expect("resolved seed"),
        })
    }
}
