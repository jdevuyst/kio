//! Golden and castle verdicts and the compile-only portability sweep.
//! A frontend verdict is independent of the chosen host.
pub(super) mod contract;
pub(super) mod dynamic;
mod equiv;
pub(super) mod hermeticity;
mod invocation;
mod script;
use super::generated::Programs;
use super::host::Outcome;
use super::selection::{Cases, Suite};
use super::source::{self, Sources, needs_fetch};
use super::warnings::{Invocation, Unit};
use super::workers::Attempt;
use super::{Verdict, artifact, expected::Expected, host, options::Options};
use crate::scratch::Scratch;
use crate::{
    corpus::{Body, Coverage, Entry, Index, Mode, Routing, Stderr, arguments},
    exec::schedule_root,
    plan::compile::{Action, Route, route},
};
use kio_ci_scheduler::Work;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Copy)]
enum Step {
    Fetch,
    Test,
    Check,
    Build(&'static str),
}
impl Step {
    fn args(self) -> Vec<&'static str> {
        match self {
            Self::Fetch => vec!["dep", "fetch"],
            Self::Test => vec!["test"],
            Self::Check => vec!["check"],
            Self::Build(target) => vec!["build", target],
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Goal<'a> {
    Compile,
    Dynamic,
    Named(Option<&'a host::Plan<'a>>),
}
impl Goal<'_> {
    fn target(self) -> &'static str {
        match self {
            Self::Named(Some(plan)) => plan.host,
            Self::Dynamic => "kio-prime",
            _ => "js",
        }
    }
}

enum Preparation {
    Ready,
    Fetch,
}

#[derive(Clone, Copy)]
enum Isolated {
    DocCheck,
    DocScript,
    CompilerScript,
}

enum Task {
    Source(Arc<Sources>),
    Check(Expected),
    HostScript(Box<script::Script>),
    Isolated {
        expected: Expected,
        ordinal: usize,
        operation: Isolated,
    },
    Build {
        preparation: Preparation,
        test: bool,
        host: Option<Box<host::Build>>,
    },
}

// A case can have several host verdicts. Only the producer of each
// shared step writes the package directory, and the result is immutable.
#[derive(Default)]
struct Setup {
    recheck: OnceLock<Result<(), String>>,
    fetch: OnceLock<Result<std::process::Output, String>>,
    test: OnceLock<Result<std::process::Output, String>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Compiler {
    Default,
    Kio,
    Prime,
}

impl Compiler {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Prime => "kio-prime",
            Self::Default | Self::Kio => "kio",
        }
    }

    fn for_suite(suite: Suite) -> Self {
        match suite {
            Suite::Compile => Self::Default,
            Suite::Prime => Self::Prime,
            _ => Self::Kio,
        }
    }
}

pub(super) struct Job {
    known_failing: bool,
    pub(super) compiler: Compiler,
    // A grouped case shares its dependency preparation with its source
    // check, regardless of which worker reaches the case first.
    sources: Option<Arc<Sources>>,
    generated: Option<Arc<Programs>>,
    recheck: Option<usize>,
    pub(super) hints: crate::corpus::Hints,
    shared: Option<(String, Arc<Setup>)>,
    dir: PathBuf,
    task: Task,
}

pub(super) fn directory(root: &Path, group: &str) -> PathBuf {
    root.join("test-data")
        .join(if group == Suite::Compile.name() {
            host::GROUP
        } else if group == Suite::Prime.name() || group == Suite::Dynamic.name() {
            Suite::Goldens.name()
        } else if group == Suite::Kiodoc.name() {
            "kiodoc-cases"
        } else {
            group
        })
}
pub(super) fn index(root: &Path, group: &str) -> Result<Index, String> {
    let path = directory(root, group);
    let index = Index::scan(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if group == Suite::Emissions.name() {
        let inventory = crate::corpus::emissions::inventory(&path)?;
        let required = inventory
            .values()
            .flatten()
            .map(PathBuf::as_path)
            .collect::<BTreeSet<_>>();
        let actual = index.paths().collect::<BTreeSet<_>>();
        if let Some(dir) = actual.symmetric_difference(&required).next() {
            return Err(format!("unmatched emission case: {}", dir.display()));
        }
    }
    Ok(index)
}

fn documentation(entry: &Entry<'_>) -> Result<Isolated, String> {
    if entry.case.known_failing || entry.case.prime || entry.case.cache_rerun {
        return Err("expected an ordinary documentation case".into());
    }
    match entry.case.mode {
        Mode::DocCheck => Ok(Isolated::DocCheck),
        Mode::HostScript | Mode::CompilerScript => {
            crate::shell::validate(&entry.dir.join("run.sh"))?;
            Ok(Isolated::DocScript)
        }
        _ => Err("expected run.doc-check or run.sh".into()),
    }
}

pub(super) fn cohort<'a>(
    index: &'a Index,
    group: &str,
    coverage: Coverage<'_>,
) -> Result<Vec<Entry<'a>>, String> {
    if group == Suite::Contrib.name() {
        index.validate_contributions()?;
        if index.paths().next().is_none() && !matches!(coverage, Coverage::Named(_)) {
            eprintln!("contrib: no cases");
            return Ok(Vec::new());
        }
    }
    let entries = index.select(Routing::AllowFrontend, coverage, |dir| {
        match Suite::named(group) {
            Some(Suite::Prime) => {
                dir.join("IS_KIO_PRIME").is_file() && !dir.join("SKIP_KIO_PRIME_RUN").is_file()
            }
            Some(Suite::Dynamic) => dir.join("DYN_LOAD_PRIME").is_file(),
            _ => true,
        }
    })?;
    for entry in &entries {
        if group == Suite::Dynamic.name() {
            let enabled = super::repo::dynamic::marker(entry.dir)
                .map_err(|e| format!("{group}/{}: {e}", entry.name))?;
            if !enabled || entry.bucket() != "00_success" {
                return Err(format!("ineligible dynamic case {}", entry.name));
            }
        }
        if entry.case.mode == Mode::DocCheck && group != Suite::Kiodoc.name() {
            return Err(format!(
                "{}: run.doc-check requires a documentation case",
                entry.name
            ));
        }
        if entry.case.mode == Mode::Observation {
            return Err(format!(
                "{}: run.observe requires a generated case",
                entry.name
            ));
        }
    }
    if group == Suite::Castles.name() {
        index.validate_castles(&entries)?;
    } else if group == Suite::Poc.name() {
        index.validate_poc(&entries)?;
    }
    Ok(entries)
}

pub(super) fn list(root: &Path, group: &str) -> Result<(), String> {
    let index = index(root, group)?;
    let entries = cohort(&index, group, Coverage::All)?;
    let rows = entries.into_iter().filter_map(|entry| {
        let support = if group == Suite::Kiodoc.name() {
            documentation(&entry).map(|_| ())
        } else if group == Suite::Compile.name() {
            let route = route(&entry, "js");
            return Some(format!("{group}/{}\t{route:?}", entry.name));
        } else if entry.case.known_failing && group != Suite::Contrib.name() {
            return None;
        } else if matches!(entry.case.mode, Mode::CompilerScript | Mode::HostScript) {
            crate::shell::validate(&entry.dir.join("run.sh"))
        } else if entry.case.mode == Mode::CheckOnly
            || (entry.case.mode.standard_build()
                && (entry.case.status == 0 || entry.case.mode == Mode::Arguments)
                && crate::toolchain::CATALOG
                    .hosts()
                    .any(|h| matches!(route(&entry, h.name), Route::Run(_))))
        {
            Ok(())
        } else {
            return None;
        };
        match support {
            Ok(()) => Some(format!("{group}/{}", entry.name)),
            Err(reason) => {
                eprintln!("UNSUPPORTED {group}/{}\t{reason}", entry.name);
                None
            }
        }
    });
    super::write_lines(std::io::stdout().lock(), rows).map(drop)
}

fn select<'a>(
    index: &'a Index,
    suite: Suite,
    coverage: Coverage<'_>,
) -> Result<Vec<Entry<'a>>, String> {
    let group = suite.name();
    let source_only;
    let names;
    let coverage = if suite.source_checks()
        && let Coverage::Named(requests) = coverage
    {
        let mut sources = BTreeSet::new();
        let mut selected = BTreeSet::new();
        for request in requests {
            // A fixture can itself be named "source" or "full".
            let name = match request.rsplit_once('/') {
                Some((name, "source")) if !index.has_case(request) => {
                    sources.insert(name);
                    name
                }
                Some((name, "full")) if suite.golden() && !index.has_case(request) => name,
                _ => request,
            };
            if !selected.insert(name.to_owned()) {
                return Err(format!("{group}/{name} already includes its source checks"));
            }
        }
        source_only = sources;
        names = selected;
        Coverage::Named(&names)
    } else {
        source_only = BTreeSet::new();
        coverage
    };
    let entries = cohort(index, group, coverage)?;
    if entries.is_empty() {
        return Ok(entries);
    }
    let total = entries.len();
    let mut selected = Vec::new();
    let mut skipped = Vec::new();
    for mut entry in entries {
        match coverage {
            Coverage::Named(names) if !names.contains(&entry.name) => continue,
            _ if entry.body == Body::Omitted && !suite.source_checks() => continue,
            _ => {}
        }
        if entry.case.known_failing && suite != Suite::Contrib {
            return Err(format!(
                "{group}/{}: KNOWN_FAILING is for contributed reproducers",
                entry.name
            ));
        }
        if source_only.contains(entry.name.as_str()) {
            if entry.case.known_failing {
                return Err(format!(
                    "{group}/{}: no source checks for KNOWN_FAILING",
                    entry.name
                ));
            }
            entry.body = Body::Omitted;
        }
        if suite == Suite::Compile
            && let Route::Skip(reason) = route(&entry, "js")
        {
            if matches!(coverage, Coverage::Named(_)) {
                return Err(format!("{group}/{}: excluded ({reason:?})", entry.name));
            }
            skipped.push((entry.name, reason));
        } else {
            selected.push(entry);
        }
    }
    if suite == Suite::Emissions {
        // Each backend is a separate bucket. Count only the buckets the
        // selected pool can execute, once its tools have been verified.
        return Ok(selected);
    }
    match coverage {
        Coverage::All => eprintln!("{group}: all cases"),
        Coverage::Manifest(names) => eprintln!("{group}: smoke set, {} selected", names.len()),
        Coverage::Sample { per_bucket, seed } => {
            eprintln!("{group}: cap {per_bucket} per bucket, case seed {seed:?}")
        }
        Coverage::Named(_) => return Ok(selected),
    }
    if matches!(suite, Suite::Prime | Suite::Goldens) {
        // Applicability also depends on the hosts in the resolved pool.
        return Ok(selected);
    }
    let programs = selected.iter().filter(|e| e.body != Body::Omitted).count();
    let count = programs + skipped.len();
    eprintln!(
        "{group}: {count}/{total} selected, {} runnable, {} excluded, {} outside selection",
        programs,
        skipped.len(),
        total - count
    );
    for (name, reason) in skipped {
        eprintln!("SKIP {group}/{name}\t{reason:?}");
    }
    if suite.source_checks() {
        eprintln!(
            "{group}: {} source checks, {} without a program run",
            total
                - selected
                    .iter()
                    .filter(|entry| entry.case.known_failing)
                    .count(),
            total - programs
        );
    }
    if selected.is_empty() {
        return Err(format!("{group}: no applicable checks in selection"));
    }
    Ok(selected)
}

pub(super) fn prepare(
    root: &Path,
    suites: &BTreeMap<Suite, Cases>,
    options: &mut Options<'_>,
    preview: bool,
) -> Result<BTreeMap<String, Job>, String> {
    // Keep the indexes alive while entries borrow their source paths.
    // Finish every case draw before probing tools for the selected work.
    let indexes = suites
        .keys()
        .filter(|s| **s != Suite::Generated)
        .map(|s| index(root, s.name()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut entries = Vec::new();
    for ((&suite, cases), index) in suites
        .iter()
        .filter(|(s, _)| **s != Suite::Generated)
        .zip(&indexes)
    {
        let selected = select(index, suite, options.coverage(suite, cases, root)?)?;
        entries.extend(selected.into_iter().map(|e| (suite, e)));
    }

    let mut profiles = entries
        .iter()
        .filter_map(|(suite, entry)| host::Profile::for_case(*suite, entry))
        .collect::<BTreeSet<_>>();
    if suites.contains_key(&Suite::Generated) {
        profiles.insert(host::Profile::Ordinary);
    }
    let fixed_only = profiles.iter().all(|p| *p == host::Profile::Prime);
    // Only the case metadata tells us whether a named golden needs a
    // host. Drop inapplicable defaults before preparing tools and replay.
    if fixed_only && options.inherited_hosts {
        options.implementations.clear();
    }
    if fixed_only && (!options.implementations.is_empty() || options.impl_seed.is_some()) {
        if suites.contains_key(&Suite::Contrib)
            || matches!(suites.get(&Suite::Goldens), Some(Cases::Group))
        {
            crate::plan::Selection::parse(&crate::toolchain::CATALOG, &options.implementations)?;
        } else {
            return Err("implementation options including --impl-seed require a host case".into());
        }
    }
    let mut inventories = BTreeMap::new();
    if !profiles.is_empty() {
        let store = crate::toolchain::store::resolve(root)?;
        let mut probes = crate::plan::Probes::new(root, &store);
        for profile in profiles {
            inventories.insert(profile, profile.prepare(&mut probes, preview, options)?);
        }
    }
    options.memory.unwrap_or_default().prepare(
        inventories
            .values_mut()
            .flat_map(|(_, inventory)| &mut inventory.installed),
    );
    let store = inventories
        .iter()
        .any(|(profile, (_, inventory))| {
            *profile != host::Profile::Client
                && inventory.installed.iter().any(|tool| {
                    crate::toolchain::CATALOG
                        .get(tool.host)
                        .is_some_and(|host| host.runner_cache.is_some())
                })
        })
        .then(|| crate::cache::Store::resolve(options.cache_base))
        .transpose()?;
    let mut pools = BTreeMap::new();
    for (&profile, (selection, inventory)) in &inventories {
        pools.insert(
            profile,
            host::Pool::resolve(
                selection,
                options,
                inventory,
                if profile == host::Profile::Client {
                    None
                } else {
                    store.as_ref()
                },
            )?,
        );
    }

    for selected_suite in [Suite::Goldens, Suite::Prime] {
        if !matches!(suites.get(&selected_suite), Some(Cases::Group)) {
            continue;
        }
        let group = selected_suite.name();
        let mut total = 0;
        let mut selected = 0;
        let mut excluded = 0;
        for (suite, entry) in &mut entries {
            if *suite != selected_suite {
                continue;
            }
            total += 1;
            if entry.body == Body::Omitted {
                continue;
            }
            selected += 1;
            if let Some(profile) = host::Profile::for_case(*suite, entry)
                && !pools[&profile].accepts(entry)
            {
                eprintln!("SKIP {group}/{}: no selected host applies", entry.name);
                entry.body = Body::Omitted;
                excluded += 1;
            }
        }
        let programs = selected - excluded;
        eprintln!(
            "{group}: {selected}/{total} selected, {programs} runnable, {excluded} excluded, {} outside selection",
            total - selected
        );
        eprintln!(
            "{group}: {total} source checks, {} without a program run",
            total - programs
        );
    }

    if let Some(clients) = pools.get(&host::Profile::Client) {
        let group = matches!(suites.get(&Suite::Emissions), Some(Cases::Group));
        if group {
            entries.retain(|(suite, entry)| {
                *suite != Suite::Emissions || clients.includes(entry.bucket())
            });
        }
        let mut programs = 0;
        let mut sources = 0;
        for (_, entry) in entries.iter().filter(|(s, _)| *s == Suite::Emissions) {
            sources += 1;
            if entry.body != Body::Omitted {
                if !clients.includes(entry.bucket()) {
                    return Err(format!(
                        "emissions/{}: backend outside selected host pool",
                        entry.name
                    ));
                }
                programs += 1;
            }
        }
        if programs == 0 {
            return Err("emissions: no applicable programs in selected buckets".into());
        }
        eprintln!("emissions: {programs} programs, {sources} source checks");
    }
    let programs = match suites.get(&Suite::Generated) {
        Some(cases) => Programs::prepare(root, cases, options, preview)?,
        None => None,
    };
    if let Some(inputs) = &programs {
        let cases = &suites[&Suite::Generated];
        entries.extend(
            inputs
                .select(cases)?
                .into_iter()
                .map(|entry| (Suite::Generated, entry)),
        );
    }
    let loader = suites
        .contains_key(&Suite::Poc)
        .then(|| crate::poc::Libraries::read(root))
        .transpose()?
        .map(|pocs| root.join(pocs.loader));
    let mut jobs = BTreeMap::new();
    let staged_laws = OnceLock::new();
    for (ordinal, (suite, entry)) in entries.into_iter().enumerate() {
        let id = format!("{}/{}", suite.name(), entry.name);
        if suite == Suite::Kiodoc {
            let job = Job::documentation(&entry, ordinal).map_err(|e| format!("{id}: {e}"))?;
            jobs.insert(id, job);
            continue;
        }
        let generated = if suite == Suite::Generated {
            programs.clone()
        } else {
            None
        };
        let hosts = if let Some(profile) = host::Profile::for_case(suite, &entry) {
            Some(
                pools[&profile]
                    .draw(suite, &entry)
                    .map_err(|e| format!("{id}: {e}"))?,
            )
        } else {
            None
        };
        let full = suite.golden()
            && match &suites[&suite] {
                Cases::Group => true,
                Cases::Named(requests) => requests.contains(&format!("{}/full", entry.name)),
            };
        let source = if suite.source_checks()
            && !entry.case.known_failing
            && (!suite.golden() || full || entry.body == Body::Omitted)
        {
            let source = Arc::new(Sources::plan(
                &entry,
                ordinal,
                hosts.as_ref().map_or(
                    usize::from(suite == Suite::Dynamic && entry.body != Body::Omitted),
                    Vec::len,
                ),
                suite,
            )?);
            jobs.insert(
                format!("{id}/source"),
                Job {
                    known_failing: false,
                    compiler: Compiler::for_suite(suite),
                    generated: None,
                    sources: None,
                    recheck: None,
                    hints: entry.case.hints,
                    shared: None,
                    dir: entry.dir.join("workdir"),
                    task: Task::Source(Arc::clone(&source)),
                },
            );
            if entry.body == Body::Omitted {
                continue;
            }
            Some(source)
        } else {
            None
        };
        // The check ID doubles as its focused rerun selector.
        let id = if full { format!("{id}/full") } else { id };
        if let Some(plans) = hosts {
            let shared = (plans.len() > 1).then(|| Arc::new(Setup::default()));
            let script_checks = (entry.case.mode == Mode::HostScript).then(|| match &source {
                Some(source) if suite.golden() || suite == Suite::Contrib => {
                    script::Checks::Case(Arc::clone(source))
                }
                Some(source) if suite == Suite::Emissions => {
                    script::Checks::Client(Arc::clone(source))
                }
                Some(source) => script::Checks::Library(Arc::clone(source)),
                None if entry.case.known_failing => script::Checks::Reproducer,
                None => script::Checks::Script(Arc::new(Unit::for_scripts(
                    entry.dir,
                    ordinal,
                    plans.len(),
                ))),
            });
            let builds_loader = script_checks.is_some()
                && (loader.as_deref() == Some(entry.dir)
                    || (suite.golden()
                        && crate::corpus::loader_host(entry.dir)
                            .map_err(|e| format!("{id}: {e}"))?));
            let loader_laws = if builds_loader && suite.golden() {
                staged_laws
                    .get_or_init(|| -> Result<Arc<[PathBuf]>, String> {
                        let loader = root
                            .join(crate::poc::Libraries::read(root)?.loader)
                            .join("workdir");
                        equiv::loader_sources(&loader).map(Arc::from).map_err(|e| {
                            format!("checking loader laws in {}: {e}", loader.display())
                        })
                    })
                    .clone()?
            } else {
                Arc::default()
            };
            for plan in plans {
                let target = plan.host;
                let mut job = if let Some(checks) = &script_checks {
                    let bytes = if builds_loader {
                        super::memory::loader_bytes(target)
                    } else {
                        0
                    };
                    script::Script::prepare(
                        &entry,
                        &plan,
                        ordinal,
                        checks.clone(),
                        bytes,
                        Arc::clone(&loader_laws),
                    )
                } else {
                    let Route::Run(action) = route(&entry, target) else {
                        return Err(format!("{id}: cannot run {target}"));
                    };
                    Job::prepare(
                        &entry,
                        action,
                        ordinal,
                        Goal::Named(Some(&plan)),
                        suite,
                        source.clone(),
                    )
                }
                .map_err(|e| format!("{id} [{target}]: {e}"))?;
                job.generated = generated.clone();
                let key = if let Some(setup) = &shared {
                    job.shared = Some((id.clone(), Arc::clone(setup)));
                    format!("{id} [{target}]")
                } else {
                    id.clone()
                };
                if jobs.insert(key.clone(), job).is_some() {
                    return Err(format!("duplicate task {key}"));
                }
            }
            continue;
        }
        let goal = match suite {
            Suite::Compile => Goal::Compile,
            Suite::Dynamic => Goal::Dynamic,
            _ => Goal::Named(None),
        };
        let Route::Run(action) = route(&entry, goal.target()) else {
            return Err(format!("{id}: unsupported case, use the integrated gate"));
        };
        let mut job = Job::prepare(&entry, action, ordinal, goal, suite, source)
            .map_err(|e| format!("{id}: {e}"))?;
        job.generated = generated;
        jobs.insert(id, job);
    }
    Ok(jobs)
}

pub(super) struct Run {
    kind: Compiler,
    pub(super) fixtures: PathBuf,
    pub(super) compiler: PathBuf,
    companion: Option<PathBuf>,
    runners: BTreeMap<&'static str, PathBuf>,
    schedule: PathBuf,
    driver: OnceLock<Result<PathBuf, String>>,
    proxy: Option<script::Tools>,
    keep_failed: bool,
    pub(super) probe: Option<hermeticity::Probe>,
    pub(super) scratch: Scratch,
}

pub(super) fn executable(key: &str, raw: &std::ffi::OsStr) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err(format!("set {key} to the built executable"));
    }
    let exe = fs::canonicalize(raw).map_err(|e| format!("{key} {raw:?}: {e}"))?;
    if !exe.is_file() {
        return Err(format!("{key}: {} is not a file", exe.display()));
    }
    Ok(exe)
}

fn sibling_prime(kio: &Path) -> Result<Option<PathBuf>, String> {
    let sibling = crate::compilers::executable(
        kio.parent().expect("validated executable path"),
        "kio-prime",
    );
    match fs::canonicalize(&sibling) {
        Ok(path) if path.is_file() => Ok(Some(path)),
        Ok(_) => Err(format!(
            "{} must be a separate kio-prime executable",
            sibling.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", sibling.display())),
    }
}

impl Run {
    pub(super) fn prime(&self) -> &Path {
        match self.kind {
            Compiler::Prime => &self.compiler,
            _ => self
                .companion
                .as_deref()
                .expect("Kio′ compiler in round-trip plan"),
        }
    }

    fn script_tools(&self) -> &script::Tools {
        self.proxy.as_ref().expect("script tools in the case plan")
    }

    pub(super) fn hash_tools(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        for path in std::iter::once(&self.compiler)
            .chain(&self.companion)
            .chain(self.runners.values())
        {
            path.metadata()
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
                .hash(state);
        }
    }
    // Print paths together after the transient preparation line is gone.
    pub fn report_paths(&self) {
        if let Some(path) = &self.companion {
            eprintln!("Prime compiler: {}", path.display());
        }
        for (target, path) in &self.runners {
            eprintln!("Host runner ({target}): {}", path.display());
        }
        eprintln!("Compiler: {}", self.compiler.display());
        eprintln!("Work: {}", self.scratch.work().display());
    }

    pub fn prepare<'a>(
        root: &Path,
        builds: &super::hygiene::compiler::Build,
        keep_failed: bool,
        jobs: impl Iterator<Item = &'a Job>,
    ) -> Result<BTreeMap<Compiler, Self>, String> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for job in jobs {
            groups.entry(job.compiler).or_default().push(job);
        }
        groups
            .into_iter()
            .map(|(compiler, group)| {
                let run = Self::new(root, builds, compiler, &group, keep_failed)?;
                Ok((compiler, run))
            })
            .collect()
    }

    fn new(
        root: &Path,
        builds: &super::hygiene::compiler::Build,
        kind: Compiler,
        jobs: &[&Job],
        keep_failed: bool,
    ) -> Result<Self, String> {
        let hosts: BTreeSet<_> = jobs.iter().filter_map(|job| job.runner_target()).collect();
        let needs_prime = jobs.iter().any(|job| job.requires_prime());
        if hosts.len() > 1 && env::var_os("KIO_RUNNER").is_some() {
            return Err("KIO_RUNNER names one runner. Unset it for a multi-host run.".into());
        }
        let schedule = schedule_root(root)?;
        let scratch = Scratch::create(root)?;
        let selected = env::var_os("KIO_BIN");
        let kio = selected
            .as_deref()
            .map(|raw| executable("KIO_BIN", raw))
            .transpose()?;
        let companion = match (kind, env::var_os("KIO_PRIME_BIN"), selected) {
            (Compiler::Default, _, _) => None,
            (_, Some(raw), _) => Some(executable("KIO_PRIME_BIN", &raw)?),
            // Use the sibling of the selected path even when kio is a symlink.
            (_, None, Some(raw)) => sibling_prime(Path::new(&raw))?,
            (_, None, None) => None,
        };
        if kio.is_some() && kio == companion {
            return Err("KIO_PRIME_BIN must select a separate kio-prime executable".into());
        }
        let (compiler, companion) = match (kind, kio, companion) {
            (Compiler::Prime, _, Some(prime)) => (prime, None),
            (Compiler::Prime, Some(_), None) => {
                return Err("set KIO_PRIME_BIN or place kio-prime beside KIO_BIN".into());
            }
            (Compiler::Prime, None, None) => (builds.get(root)?.prime.clone(), None),
            (_, Some(kio), companion) => (kio, companion),
            (Compiler::Default, None, _) => (builds.default_binary(root)?.to_owned(), None),
            (Compiler::Kio, None, companion) => {
                let pair = builds.get(root)?;
                (
                    pair.kio.clone(),
                    Some(companion.unwrap_or_else(|| pair.prime.clone())),
                )
            }
        };
        if needs_prime && kind != Compiler::Prime && companion.is_none() {
            return Err("this run needs kio-prime for a round trip. Set KIO_PRIME_BIN or place kio-prime beside KIO_BIN".into());
        }
        let mut runners = BTreeMap::new();
        for target in hosts {
            let path = if let Some(raw) = env::var_os("KIO_RUNNER") {
                executable("KIO_RUNNER", &raw)?
            } else {
                super::hygiene::tools::runner(root, &scratch.work(), target)
                    .map_err(|e| format!("cannot build the {target} runner: {e}"))?
            };
            runners.insert(target, path);
        }
        // Finish copying executable files before any worker forks a child.
        // An inherited writer can keep Linux from executing the copy.
        let proxy = if jobs.iter().any(|job| job.requires_script()) {
            let common = crate::proxy::CaseTools::install(
                &scratch.work().join("bin"),
                &crate::checks::launcher::path()?,
                root,
                &compiler,
                kind == Compiler::Prime,
                companion.as_deref(),
            )?;
            Some(script::Tools::prepare(common, root, &runners, jobs)?)
        } else {
            None
        };
        Ok(Self {
            kind,
            fixtures: root.join("test-data"),
            compiler,
            companion,
            runners,
            schedule,
            driver: OnceLock::new(),
            proxy,
            probe: None,
            keep_failed,
            scratch,
        })
    }
}

impl Job {
    fn documentation(entry: &Entry<'_>, ordinal: usize) -> Result<Self, String> {
        let dir = entry.dir;
        let operation = documentation(entry)?;
        let expected = Expected::load(entry, Stderr::load(dir)?)?;
        Ok(Self {
            known_failing: false,
            compiler: Compiler::Kio,
            generated: None,
            sources: None,
            recheck: None,
            hints: entry.case.hints,
            shared: None,
            dir: dir.to_owned(),
            task: Task::Isolated {
                expected,
                ordinal,
                operation,
            },
        })
    }

    fn prepare(
        entry: &crate::corpus::Entry<'_>,
        action: Action,
        ordinal: usize,
        goal: Goal<'_>,
        suite: Suite,
        source: Option<Arc<Sources>>,
    ) -> Result<Self, String> {
        let case = entry.dir;
        let recheck = (suite == Suite::Goldens
            && !entry.case.prime
            && case.join("WARM_REBUILD_STABLE").is_file())
        .then_some(ordinal);
        let mode = entry.case.mode;
        if entry.case.status != 0 && (matches!(goal, Goal::Compile) || mode == Mode::TestOnly) {
            return Err("expected an ordinary success case".into());
        }
        if matches!(goal, Goal::Named(_)) && !mode.standard_build() && !mode.frontend() {
            return Err("choose a run.args, run.test-only or frontend case".into());
        }
        let dir = case.join("workdir");
        let stderr = Stderr::load(case)?;
        let task = match action {
            Action::Check | Action::CompilerScript => {
                if let Some(law) = equiv::required(entry)
                    .map_err(|e| format!("checking equiv sources: {e}"))?
                    .first()
                {
                    return Err(format!(
                        "a reachable equiv law in {} requires kio test",
                        law.display()
                    ));
                }
                let expected = Expected::load(entry, stderr)?;
                if action == Action::CompilerScript {
                    crate::shell::validate(&case.join("run.sh"))?;
                    Task::Isolated {
                        expected,
                        ordinal,
                        operation: Isolated::CompilerScript,
                    }
                } else {
                    Task::Check(expected)
                }
            }
            Action::Build | Action::TestAndBuild => {
                // Executable cases can request dependency refresh. Libraries
                // test and build the checked-in sources directly.
                let args = if mode == Mode::Observation {
                    Some(super::generated::observation::arguments(case)?)
                } else if mode == Mode::Arguments {
                    Some(arguments(
                        &fs::read_to_string(case.join("run.args"))
                            .map_err(|e| format!("run.args: {e}"))?,
                        goal.target(),
                    )?)
                } else {
                    None
                };
                let preparation = if source.is_none() && args.is_some() && needs_fetch(&dir)? {
                    Preparation::Fetch
                } else {
                    Preparation::Ready
                };
                let host = match goal {
                    Goal::Compile => None,
                    Goal::Dynamic => Some(Box::new(host::Build::dynamic(
                        entry,
                        args.ok_or("dynamic guest requires run.args")?,
                        stderr,
                        ordinal,
                    )?)),
                    Goal::Named(None) => {
                        return Err("choose --impls=HOST for a host verdict".into());
                    }
                    Goal::Named(Some(plan)) => Some(Box::new(host::Build::plan(
                        entry,
                        args,
                        stderr,
                        plan,
                        ordinal,
                        source.is_some(),
                    )?)),
                };
                Task::Build {
                    host,
                    preparation,
                    test: action == Action::TestAndBuild,
                }
            }
        };
        Ok(Self {
            known_failing: entry.case.known_failing,
            compiler: Compiler::for_suite(suite),
            generated: None,
            sources: source,
            dir,
            task,
            recheck,
            shared: None,
            hints: entry.case.hints,
        })
    }

    fn host(&self) -> Option<&host::Build> {
        match &self.task {
            Task::Source(_) | Task::Check(_) | Task::Isolated { .. } => None,
            Task::HostScript(script) => Some(&script.host),
            Task::Build { host, .. } => host.as_deref(),
        }
    }

    pub(super) fn expectation_dir(&self) -> Result<PathBuf, String> {
        if self.known_failing || self.generated.is_some() {
            return Err("cannot refresh a known failure or generated case".into());
        }
        if self.shared.is_some() || self.host().is_some_and(|h| h.tools.len() > 1) {
            return Err("select one implementation and one version".into());
        }
        match self.task {
            Task::Isolated {
                operation: Isolated::DocCheck | Isolated::DocScript,
                ..
            } => Ok(self.dir.clone()),
            _ => Ok(self.dir.parent().expect("case workdir").to_owned()),
        }
    }

    pub(super) fn expected_mut(&mut self) -> Option<&mut Expected> {
        match &mut self.task {
            Task::Source(_) | Task::Build { host: None, .. } => None,
            Task::Check(expected) | Task::Isolated { expected, .. } => Some(expected),
            Task::HostScript(script) => Some(&mut script.expected),
            Task::Build {
                host: Some(build), ..
            } => build.outcome.expected_mut(),
        }
    }

    fn outcome(&self) -> Option<&Outcome> {
        self.host().map(|host| &host.outcome)
    }

    pub fn retry_options(&self) -> Vec<String> {
        let mut flags = self.host().map_or_else(Vec::new, |h| h.retry.clone());
        if let Some(programs) = &self.generated {
            flags.extend(programs.batch.retry_options());
        }
        flags
    }

    pub(super) fn initial_bytes(&self) -> u64 {
        match &self.task {
            Task::HostScript(script) => script.initial_bytes,
            _ => 0,
        }
    }

    fn requires_script(&self) -> bool {
        match self.task {
            Task::HostScript(_) => true,
            Task::Isolated { operation, .. } => match operation {
                Isolated::CompilerScript | Isolated::DocScript => true,
                Isolated::DocCheck => false,
            },
            Task::Check(_) | Task::Source(_) | Task::Build { .. } => false,
        }
    }

    pub fn requires_prime(&self) -> bool {
        self.host().is_some_and(|host| host.roundtrip.is_some())
    }

    pub fn uses_runner_cache(&self) -> bool {
        self.runner_target()
            .and_then(|name| crate::toolchain::CATALOG.get(name))
            .is_some_and(|host| host.runner_cache.is_some())
    }

    pub fn runner_target(&self) -> Option<&'static str> {
        if let Task::HostScript(script) = &self.task {
            return script.runner_target();
        }
        self.host()
            .filter(|host| host.outcome.program().is_some())
            .map(|host| host.runner())
    }
    pub fn case_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.shared.as_ref().map_or(id, |(name, _)| name.as_str())
    }

    pub fn description(&self) -> String {
        let description = self.describe(None);
        if self.known_failing {
            format!("{description} (expect KNOWN_FAILING to reproduce)")
        } else {
            description
        }
    }

    fn describe(&self, compared: Option<&str>) -> String {
        if let Task::Source(source) = &self.task {
            return source.describe(self.compiler);
        }
        let mut steps = match &self.task {
            Task::HostScript(script) => {
                let mut phases = Vec::new();
                if matches!(
                    script.host.roundtrip,
                    Some(super::roundtrip::Comparison::Required(_))
                ) {
                    phases.push(format!("kio build {}", script.host.target));
                    phases.extend(script.host.describe());
                }
                phases.push(script.description());
                phases
            }
            Task::Isolated { operation, .. } => vec![
                match operation {
                    Isolated::DocCheck => "kio doc check",
                    Isolated::CompilerScript | Isolated::DocScript => "Brush run.sh",
                }
                .to_string(),
            ],
            _ => self
                .steps()
                .map(|step| format!("{} {}", self.compiler.name(), step.args().join(" ")))
                .chain(self.host().into_iter().flat_map(host::Build::describe))
                .collect(),
        };
        if let Some(comparison) = self.host().and_then(|host| host.roundtrip.as_ref()) {
            let planned = match comparison {
                super::roundtrip::Comparison::Required(_) => "compare direct and Kio′ output",
                super::roundtrip::Comparison::IfBuildable { .. } => {
                    "compare direct and Kio′ output if buildable"
                }
            };
            steps.push(compared.unwrap_or(planned).into());
        }
        if self.recheck.is_some() {
            steps.push("compare cold and warm kio check".into());
        }
        if self.warnings().is_some() {
            steps.push("check compiler warnings".into());
        }
        steps.join(" then ")
    }

    fn steps(&self) -> impl Iterator<Item = Step> {
        let (fetch, test, last) = match &self.task {
            Task::Source(_) => unreachable!("source checks have their own plan"),
            Task::Check(_) => (false, false, Step::Check),
            Task::HostScript(script) => (false, false, Step::Build(script.host.target)),
            Task::Isolated { .. } => unreachable!("isolated cases own the whole invocation"),
            Task::Build {
                preparation, test, ..
            } => (
                matches!(preparation, Preparation::Fetch),
                *test,
                Step::Build(self.host().map_or("js", |h| h.target)),
            ),
        };
        [
            fetch.then_some(Step::Fetch),
            test.then_some(Step::Test),
            (!matches!(self.outcome(), Some(Outcome::RejectTest(_)))).then_some(last),
        ]
        .into_iter()
        .flatten()
    }

    pub fn run(&self, run: &Run, measure: bool) -> Attempt {
        let mut work = match Work::acquire(&run.schedule) {
            Ok(work) => work,
            Err(error) => return Attempt::Finished(Err(error), None),
        };
        if measure {
            work.measure_service()
        }
        let result = self.run_steps(run, &work).map(|detail| {
            if self.known_failing {
                format!("warning: KNOWN_FAILING reproduced during {detail}")
            } else {
                detail
            }
        });
        // Only repeat independent checks. Shared preparations cache
        // results across jobs and a dependency fetch can modify inputs.
        if let Err(reason) = &result
            && self.shared.is_none()
            && self.recheck.is_none()
            && matches!(
                &self.task,
                Task::Check(_)
                    | Task::Isolated {
                        operation: Isolated::DocCheck,
                        ..
                    }
            )
            && work.only_launch_refused_for_memory()
        {
            return Attempt::Refused(format!("launch refused for lack of memory: {reason}"));
        }
        Attempt::Finished(result, work.service_time())
    }

    fn warnings(&self) -> Option<&Unit> {
        match &self.task {
            Task::HostScript(script) => script.warnings(),
            Task::Build { .. } => self.sources.as_ref().map(|s| &s.warnings),
            _ => None,
        }
    }

    fn run_steps(&self, run: &Run, work: &Work) -> Verdict {
        if let Some(source) = &self.sources {
            source.check(work, run, &self.dir).ready.clone()?;
        }
        match &self.task {
            Task::HostScript(script) => return script.execute(self, run, work),
            Task::Isolated {
                expected,
                ordinal,
                operation,
            } => {
                let case = if matches!(operation, Isolated::CompilerScript) {
                    self.dir.parent().expect("case workdir")
                } else {
                    source::check_dependencies(work, &run.compiler, &self.dir)?;
                    &self.dir
                };
                let mut private = invocation::Invocation::create(run, case, *ordinal)?;
                let result = private
                    .execute(work, run, expected, *operation)
                    .map(|()| self.describe(None));
                let verdict = self.finish(run, work, result);
                return private.finish(verdict, run.keep_failed);
            }
            Task::Source(source) => {
                let report = source.check(work, run, &self.dir);
                report.ready.clone()?;
                report.assertions.clone()?;
                return Ok(source.describe(self.compiler));
            }
            _ => {}
        }
        self.finish(run, work, self.execute(run, work))
    }

    fn finish(&self, run: &Run, work: &Work, result: Verdict) -> Verdict {
        let result = result.and_then(|description| {
            if let Some(host) = self.host()
                && let Some(comparison) = &host.roundtrip
            {
                let unit = self
                    .warnings()
                    .expect("round-trip cases have a warning inventory");
                let checked =
                    super::roundtrip::check(work, run, &self.dir, host, comparison, unit)?;
                return Ok(self.describe(Some(checked)));
            }
            Ok(description)
        });
        if let Some(ordinal) = self.recheck {
            let check = || super::warm::check(work, run, &self.dir, ordinal);
            let compared = match &self.shared {
                Some((_, setup)) => setup.recheck.get_or_init(check).clone(),
                None => check(),
            };
            if let Err(error) = compared {
                return Err(match result {
                    Err(prior) => format!("{prior}\n{error}"),
                    Ok(_) => error,
                });
            }
        }
        if let Some(unit) = self.warnings()
            && let Err(error) = unit.finish(work, run)
        {
            return Err(match result {
                Err(prior) => format!("{prior}\n{error}"),
                Ok(_) => error,
            });
        }
        result
    }

    fn execute(&self, run: &Run, work: &Work) -> Verdict {
        let kio = &run.compiler;
        for step in self.steps() {
            let args = step.args();
            let stage = if let Step::Build(_) = step
                && let Some(host) = self.host()
            {
                let generated_root = self.generated.as_ref().map(|p| p.root());
                let stage = artifact::Stage::create(
                    generated_root.as_deref().unwrap_or(&run.fixtures),
                    &self.dir,
                    &run.scratch.work(),
                    host.target,
                    host.ordinal,
                )?;
                // Rejected packages may have no output plan. Only the build
                // itself can supply the expected rejection.
                let outputs = if let Some(baseline) = host.baseline()
                    && !self.known_failing
                    && !matches!(host.outcome, Outcome::RejectBuild(_))
                {
                    artifact::plan(
                        work,
                        kio,
                        &stage.0,
                        host.target,
                        baseline.name,
                        matches!(host.outcome, Outcome::Script),
                    )?
                } else {
                    Vec::new()
                };
                Some((stage, outputs))
            } else {
                None
            };
            let build_dir = stage
                .as_ref()
                .map_or(self.dir.as_path(), |(stage, _)| stage.0.as_path());
            let mut cmd = source::command(kio, build_dir);
            cmd.args(&args);
            cmd.env(
                "KIO_DEBUG_TYPED_CACHE_ROOT",
                run.scratch.work().join("typed"),
            );
            let execute = || {
                if matches!(step, Step::Fetch) {
                    work.output(cmd)
                } else if let Some(unit) = self.warnings() {
                    let invocation = match step {
                        Step::Test => Invocation::Test,
                        Step::Build(target) => Invocation::Build(target),
                        _ => unreachable!("validated host runs only test and build"),
                    };
                    unit.compile(work, run, cmd, invocation)
                } else {
                    work.compiler_output(cmd)
                }
                .map_err(|e| format!("{} {}: {e}", kio.display(), args.join(" ")))
            };
            let mut result = match (&self.shared, step) {
                (Some((_, shared)), Step::Fetch) => shared.fetch.get_or_init(execute).clone(),
                (Some((_, shared)), Step::Test) => shared.test.get_or_init(execute).clone(),
                _ => execute(),
            }?;
            if let Task::Check(expected) = &self.task {
                expected.check(work, &run.scratch.work(), &result)?;
                return Ok(self.describe(None));
            }
            match (step, self.outcome()) {
                (Step::Test, Some(Outcome::RejectTest(expected))) => {
                    // The standard harness sends failed test output to stderr,
                    // with the test report before the diagnostics.
                    result.stdout.append(&mut result.stderr);
                    result.stderr = std::mem::take(&mut result.stdout);
                    expected.check(work, &run.scratch.work(), &result)?;
                    return Ok(self.describe(None));
                }
                (Step::Build(_), Some(Outcome::RejectBuild(expected))) => {
                    expected.check(work, &run.scratch.work(), &result)?;
                    return Ok(self.describe(None));
                }
                _ => {}
            }
            if !result.status.success() {
                if self.known_failing
                    && matches!(step, Step::Test | Step::Build(_))
                    && matches!(result.status.code(), Some(1..=125))
                {
                    return Ok(format!("kio {} ({})", args.join(" "), result.status));
                }
                return Err(format!(
                    "kio {} failed ({})\n{}{}",
                    args.join(" "),
                    result.status,
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                ));
            }
            if let Step::Build(_) = step
                && let Some(host) = self.host()
            {
                let (_, declarations) = stage.as_ref().expect("host build always staged");
                for (package, output) in declarations {
                    artifact::validate_tree(build_dir, package)?;
                    host.declarations(work, package, output)?;
                }
                if let Some(program) = host.outcome.program() {
                    let runner = run
                        .runners
                        .get(host.runner())
                        .expect("runner required by plan");
                    host.execute(work, runner, build_dir, run, result)?;
                    host.verify_cache(work, run, &self.dir, runner, program)?;
                } else if self.known_failing {
                    return Err(super::expected::STALE.into());
                }
            }
        }
        Ok(self.describe(None))
    }
}
