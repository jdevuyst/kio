//! Intentional fixture maintenance uses the same inventory and exemptions
//! as the normal checks, independently of host selection or execution.
use super::{Dependencies, Formatting, Mode, Sources, dependencies, format_source, prime};
use crate::{
    checks::{Suite, cases, hygiene::compiler::Build, repo},
    corpus::Coverage,
    exec::schedule_root,
};
use kio_ci_scheduler::Work;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::{Path, PathBuf},
};

const HELP: &str = "Usage: kio-ci test update-sources SUITE/CASE...
       kio-ci test update-sources --committed-deps
Format named fixtures, refresh materialized dependencies and correct Kio′ markers.
Use --committed-deps alone to refresh the committed dependency trees only.";

fn select(root: &Path, args: &[String]) -> Result<BTreeMap<PathBuf, Sources>, String> {
    let mut names = BTreeMap::<Suite, BTreeSet<String>>::new();
    for name in args {
        let (suite, case) = name.split_once('/').ok_or(HELP)?;
        let suite = match Suite::named(suite) {
            Some(s @ (Suite::Goldens | Suite::Castles | Suite::Poc | Suite::Emissions)) => s,
            _ => return Err(HELP.into()),
        };
        if case.is_empty() || !names.entry(suite).or_default().insert(case.to_owned()) {
            return Err(format!("invalid or repeated case {name:?}"));
        }
    }
    let mut plan = BTreeMap::new();
    for (suite, cases) in names {
        let index = cases::index(root, suite.name())?;
        let selected = cases::cohort(&index, suite.name(), Coverage::Named(&cases))?;
        for entry in selected {
            if !cases.contains(&entry.name) {
                continue;
            }
            if entry.case.known_failing {
                return Err(format!("cannot rewrite known failure {}", entry.name));
            }
            let sources = Sources::plan(entry.dir, plan.len(), 0, suite)?;
            plan.insert(entry.dir.to_owned(), sources);
        }
    }
    if plan.len() != args.len() {
        return Err("expected distinct named source cases".into());
    }
    Ok(plan)
}

pub(in crate::checks) fn run(from: &Path, args: &[String]) -> Result<i32, String> {
    if args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(0);
    }
    if args.is_empty() {
        return Err(HELP.into());
    }
    let root = crate::git::worktree(from)?;
    let mut packages = BTreeMap::new();
    let cases = if args == ["--committed-deps"] {
        for file in repo::dependencies::committed_manifests(&root)? {
            dependencies::include(&mut packages, &file)
                .map_err(|e| format!("{}: {e}", file.display()))?;
        }
        BTreeMap::new()
    } else {
        select(&root, args)?
    };
    for (case, sources) in &cases {
        if matches!(sources.package, Some(Dependencies::Verify)) {
            packages.extend(
                dependencies::Trees::discover(&case.join("workdir"))
                    .map_err(|e| e.to_string())?
                    .packages,
            );
        }
    }
    let order = dependencies::order(packages)?;
    let build = Build::default();
    let compiler = if let Some(raw) = env::var_os("KIO_BIN") {
        cases::executable("KIO_BIN", &raw)?
    } else {
        build.default_binary(&root)?.to_owned()
    };
    let work = Work::acquire(&schedule_root(&root)?)?;
    // Format all producers before copying even the first dependency tree.
    for (case, sources) in &cases {
        if matches!(sources.format, Formatting::Check) {
            format_source(&work, &compiler, case, Mode::Update)?;
        }
    }
    for package in order {
        super::fetch(&work, &compiler, &package)?;
        println!("refreshed dependencies in {}", package.display());
    }
    for (case, sources) in &cases {
        if sources.package.is_some() {
            prime::tracked(&work, &case.join("workdir"), Mode::Update)?;
        }
    }
    Ok(0)
}
