//! The same list of checks drives discovery, planning and execution.
//! Names are logical paths even on Windows.
mod artifact;
mod baseline;
mod cases;
mod docs;
mod editor;
mod expected;
mod fixtures;
mod generated;
mod highlight;
mod history;
mod host;
mod hygiene;
mod memory;
mod observations;
pub(crate) use hygiene::package::GENERATED as MANUAL_OUTPUTS;
pub use hygiene::package::package_kio;
pub(crate) use hygiene::tools::retain_prime;
mod integration;
mod launcher;
mod limits;
mod logs;
mod options;
mod profile;
mod ready;
mod refresh;
mod repo;
pub(crate) fn project_manifests() -> impl Iterator<Item = &'static Path> {
    use repo::manifests::{FUZZ, MANIFESTS};
    MANIFESTS
        .iter()
        .map(|(path, _)| *path)
        .chain([FUZZ])
        .map(Path::new)
}
pub(crate) fn case_workspaces(root: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut dirs = Vec::new();
    for suite in Suite::ALL {
        if !suite.source_checks() && suite != Suite::Kiodoc || Suite::VERIFIERS.contains(&suite) {
            continue;
        }
        let base = cases::directory(Path::new(""), suite.name());
        if crate::clean::local(root, &base)?.is_none() {
            continue;
        }
        let index = crate::corpus::Index::scan(&root.join(&base))
            .map_err(|e| format!("{}: {e}", base.display()))?;
        for work in index.workspaces_with_output() {
            let path = work.strip_prefix(root).expect("case below checkout");
            crate::clean::local(root, path)?;
            dirs.push(path.to_owned());
        }
    }
    Ok(dirs)
}

mod results;
mod roundtrip;
mod selection;
mod snapshots;
mod source;
mod warm;
mod warnings;
mod website;
mod workers;

use crate::presentation::write_lines;
use results::Results;
use selection::{Cases, Suite};

use std::{collections::BTreeMap, path::Path};

type Verdict = Result<String, String>;

// Registration leaves settings unbound. Selection resolves the generator
// and test build before either preview or execution sees the plan.
enum Operation<Batch, Tests> {
    Managed {
        tools: &'static [&'static str],
        run: fn(&Path, &hygiene::compiler::Build, &crate::toolchain::Environment) -> Verdict,
    },
    Guide(&'static str),
    GuideControls,
    PythonLayout,
    FormatComments(Batch),
    CompilerTests(Tests),
    SchedulerProbe,
    Builds(fn(&Path, &hygiene::compiler::Build) -> Verdict),
    Independent(fn(&Path) -> Verdict),
    Compiler(fn(&Path, &hygiene::compiler::Snapshot) -> Verdict),
}

enum Scope {
    Standard,
    Platform(&'static str),
    // Smaller alternatives to a standard check used by the portability jobs.
    Focused,
}

const CI_WORKSPACE: &str = "hygiene/kio-ci";

struct Check {
    scope: Scope,
    id: &'static str,
    operation: Operation<(), ()>,
}

impl Check {
    const fn independent(id: &'static str, run: fn(&Path) -> Verdict) -> Self {
        Self {
            id,
            scope: Scope::Standard,
            operation: Operation::Independent(run),
        }
    }
    const fn compiler(
        id: &'static str,
        run: fn(&Path, &hygiene::compiler::Snapshot) -> Verdict,
    ) -> Self {
        Self {
            id,
            scope: Scope::Standard,
            operation: Operation::Compiler(run),
        }
    }

    const fn only_on(self, platform: &'static str) -> Self {
        Self {
            scope: Scope::Platform(platform),
            ..self
        }
    }

    const fn focused(self) -> Self {
        Self {
            scope: Scope::Focused,
            ..self
        }
    }

    fn missing_platform(&self) -> Option<&'static str> {
        match self.scope {
            Scope::Platform(platform)
                if platform != std::env::consts::OS && platform != std::env::consts::FAMILY =>
            {
                Some(platform)
            }
            _ => None,
        }
    }

    fn plan(&self, options: &mut options::Options<'_>) -> Result<Task, String> {
        if let Some(platform) = self.missing_platform() {
            return Err(format!("{} requires {platform}", self.id));
        }
        Ok(Task::Repository(match self.operation {
            Operation::CompilerTests(()) => {
                Operation::CompilerTests(options.memory.unwrap_or_default().compiler_tests())
            }
            Operation::Guide(lang) => Operation::Guide(lang),
            Operation::GuideControls => Operation::GuideControls,
            Operation::PythonLayout => Operation::PythonLayout,
            Operation::SchedulerProbe => Operation::SchedulerProbe,
            Operation::Managed { tools, run } => Operation::Managed { tools, run },
            Operation::Builds(run) => Operation::Builds(run),
            Operation::Independent(run) => Operation::Independent(run),
            Operation::Compiler(run) => Operation::Compiler(run),
            Operation::FormatComments(()) => {
                Operation::FormatComments(generated::Batch::resolve(options, 8)?)
            }
        }))
    }
}

#[derive(Default)]
struct Environments {
    managed: BTreeMap<&'static [&'static str], crate::toolchain::Environment>,
    guides: docs::guides::Tools,
    stubs: Option<artifact::python_layout::Setup>,
}

impl Operation<generated::Batch, memory::TestBuild> {
    fn run(
        &self,
        root: &Path,
        tools: &hygiene::compiler::Build,
        environments: &Environments,
    ) -> Verdict {
        match self {
            Operation::FormatComments(batch) => batch.comments(root, tools.get(root)?),
            Operation::CompilerTests(build) => {
                hygiene::compiler::check(root, tools.get(root)?, *build)
            }
            Operation::SchedulerProbe => hygiene::portability::scheduler(root),
            Operation::Managed {
                tools: selection,
                run,
            } => run(root, tools, &environments.managed[selection]),
            Operation::Guide(lang) => {
                docs::guides::guide(root, tools.get(root)?, lang, &environments.guides)
            }
            Operation::GuideControls => {
                docs::guides::controls::check(root, tools.get(root)?, &environments.guides)
            }
            Operation::PythonLayout => artifact::python_layout::check(
                root,
                environments
                    .stubs
                    .as_ref()
                    .expect("selected Python stub tools"),
            ),
            Operation::Builds(run) => run(root, tools),
            Operation::Independent(run) => run(root),
            Operation::Compiler(run) => run(root, tools.get(root)?),
        }
    }
}

macro_rules! host_guide {
    ($lang:literal) => {
        Check {
            id: concat!("host-docs-snippets/", $lang),
            scope: Scope::Standard,
            operation: Operation::Guide($lang),
        }
    };
}

const CHECKS: &[Check] = &[
    Check {
        id: "host-docs-selftest",
        scope: Scope::Standard,
        operation: Operation::GuideControls,
    },
    host_guide!("js"),
    host_guide!("ts"),
    host_guide!("python"),
    host_guide!("rust"),
    host_guide!("go"),
    host_guide!("java"),
    host_guide!("swift"),
    host_guide!("haskell"),
    Check::independent("smoke-reports", hygiene::reports::smoke),
    Check {
        id: "scheduler-self-test",
        scope: Scope::Standard,
        operation: Operation::SchedulerProbe,
    },
    Check::independent("scheduler-tests", hygiene::portability::scheduler_tests).focused(),
    Check::independent("castle-contract-selftest", cases::contract::check),
    Check {
        id: "python-stub-selftest",
        scope: Scope::Standard,
        operation: Operation::PythonLayout,
    },
    Check::independent("compiler-library", hygiene::portability::library).focused(),
    Check::independent("compiler-tests", hygiene::portability::tests).focused(),
    Check {
        id: "compiler-smoke",
        scope: Scope::Focused,
        operation: Operation::Builds(hygiene::portability::smoke),
    },
    Check {
        id: "verify-proofs",
        scope: Scope::Platform("unix"),
        operation: Operation::Managed {
            tools: &["python,rust", "--helpers=http:kio-lean,http:kio-verus"],
            run: hygiene::compiler::proofs,
        },
    },
    Check::compiler("runner-cache-hermeticity", cases::hermeticity::check),
    Check::compiler("builtin-docs", snapshots::builtin_docs),
    Check::compiler("fmt-canonical-tree", integration::format_tree),
    Check::compiler("lsp-tests", hygiene::compiler::lsp),
    Check::independent("devcontainer-lifecycle", editor::lifecycle::check).only_on("linux"),
    Check::compiler("vscode-e2e", editor::editor).only_on("linux"),
    Check {
        id: "website-e2e",
        scope: Scope::Standard,
        operation: Operation::Managed {
            tools: &["js", "--helpers=http:kio-firefox"],
            run: website::website,
        },
    },
    Check {
        scope: Scope::Standard,
        id: "fmt-comment-conservation",
        operation: Operation::FormatComments(()),
    },
    Check::compiler("highlight-agreement", highlight::agreement),
    Check::compiler("docs/readme", docs::readme),
    Check::compiler("docs/package", docs::package),
    Check::compiler("rust-output-determinism", integration::rust_output),
    Check::independent(CI_WORKSPACE, |root| {
        hygiene::ordinary(root, "ci", &["--locked"])
    }),
    Check::independent("hygiene/kio-ci-scheduler-rs", |root| {
        hygiene::ordinary(root, "ci/infra/kio-ci-scheduler-rs", &["--locked"])
    }),
    Check::independent("hygiene/kio-gen-rs", |root| {
        hygiene::ordinary(root, "ci/infra/kio-gen-rs", &[])
    }),
    Check::independent("hygiene/kio-prime-check-rs", |root| {
        hygiene::ordinary(root, "ci/infra/kio-prime-check-rs", &[])
    }),
    Check::independent("hygiene/kio-repl-wasm", hygiene::repl),
    Check::independent("hygiene/verification", |root| {
        hygiene::ordinary(root, "verification", &["--locked"])
    }),
    Check {
        id: "hygiene/kio-rs",
        scope: Scope::Standard,
        operation: Operation::CompilerTests(()),
    },
    Check::independent("hygiene/kio-test-runner-rs/common", hygiene::runners),
    Check {
        id: "hygiene/kio-test-runner-rs/python",
        scope: Scope::Standard,
        operation: Operation::Managed {
            tools: &["python"],
            run: |root, _, env| hygiene::python_runner(root, env),
        },
    },
    Check::independent("repo-lint/agent-instruction-budget", repo::instructions),
    Check::independent("repo-lint/audit-agents-md-headings-selftest", |root| {
        repo::tools::guidance(root, "audit-agents-md-headings-selftest")
    })
    .only_on("unix"),
    Check::independent("repo-lint/backend-api-stability", repo::stability::check),
    Check::independent("repo-lint/blog-lint", repo::blog::check),
    Check::independent("repo-lint/free-disk-space-preflight-selftest", |root| {
        repo::tools::guidance(root, "free-disk-space-preflight-selftest")
    })
    .only_on("unix"),
    Check::independent("repo-lint/dep-materialization", repo::dependencies::check),
    Check::independent(
        "repo-lint/devcontainer-code-cli-selftest",
        editor::resolver::check,
    )
    .only_on("unix"),
    Check::independent("repo-lint/dyn-load-host-surface", repo::dynamic::hosts),
    Check::independent("repo-lint/dyn-load-prime-coverage", repo::dynamic::coverage),
    Check::independent("repo-lint/emissions-corpus", repo::emissions),
    Check::independent("repo-lint/github-lint", repo::tools::github),
    Check::independent("repo-lint/golden-bucket-exit", repo::buckets),
    Check::independent("repo-lint/golden-reference-deps", repo::references::check),
    Check::independent("repo-lint/handbook-inventory", repo::tools::handbook),
    Check::independent(
        "repo-lint/kio-gen-coverage-isolation-selftest",
        crate::reports::coverage::delta_self_test,
    ),
    Check::independent("repo-lint/license-check", repo::manifests::licenses),
    Check::independent("repo-lint/markdown-lint", repo::tools::markdown),
    Check::independent(
        "repo-lint/mutation-shard-selftest",
        crate::reports::mutation::self_test,
    ),
    Check::independent("repo-lint/sh-lint", repo::tools::shell),
    Check::independent("repo-lint/skill-frontmatter", repo::skills),
    Check::independent("repo-lint/version-check", repo::manifests::versions),
];

pub const HELP: &str = "Usage: kio-ci test list [PATH]
       kio-ci test profile [list | show NAME]
       kio-ci test update-sources SUITE/CASE... | --committed-deps
       kio-ci test update-expected SUITE/CASE... [--impls=HOST]
       kio-ci test snapshots <builtin-docs|highlight-tokens> [-u] [FILTER...]
       kio-ci test preview [--profile=NAME] [CHECK...]
       kio-ci test run [--profile=NAME] [CHECK...]

Choosing checks:
Without paths, run the standard checks for this platform. The default
discovers hosts and samples one per case. Use --profile=linux-ci for the
pinned sample or --profile=exhaustive for every case and both pinned endpoints.
Explicit paths narrow a profile. Case options override its sampling defaults.
Choose repo-lint, hygiene, builtin-docs, fmt-canonical-tree or lsp-tests.
Use host-docs-snippets or host-docs-snippets/HOST for guide examples.
Use scheduler-self-test for a supervised child and scheduler-tests for the crate.
Use compiler-library for default library tests, compiler-tests to include
integrations, or compiler-smoke to check, test and build for every host.
Use golden-compile for the JavaScript portability sweep. Preview never builds.
Run builds the required tools. This sweep samples
100 successes before checking applicability. It does not run host code.
Use test list baseline for fixed host programs. Run or preview one
baseline/HOST/GENERATION alone. Append /lower or /upper for just one endpoint.
Use dyn-load-prime to interpret marked Kio′ images through the Kio loader.
Use kio-prime to run eligible goldens through the Kio′ frontend with JavaScript.
Goldens include both fixed verifiers unless you name a host list with --impls.
  --impl-verification=kio-prime             Add direct Kio′ to a named pool.
  --impl-verification=dyn-load-prime        Add dynamic Kio′ to a named pool.
Use --case-coverage=dyn-load-prime:smoke for the dynamic smoke set.
Use goldens for all regular cases. Sampling caps each exit-code bucket
at 100 by default and still lints every case. A named golden runs the
checks its author specified.
  --compare-kio-prime   Also compare direct output with output compiled through Kio′.
  --also-lint           Run the named golden and lint it.
  --lint-only           Lint named cases without running their tests.
Lint checks formatting, dependency copies, Kio′ markers and compiler
warnings where applicable. It can invoke kio check to collect warnings.
Use kiodoc for the documentation cases or kiodoc/NAME for one.
Use castle-contract-selftest to verify the castle input rule without host tools.
Use castles or contrib for up to ten cases each, or SUITE/NAME for one case.
Use poc for all proof-of-concept packages or poc/NAME for one.
All three lint cases outside the sample too. Use --lint-only to repeat
just that work. Contributions use upper pins.
Use emissions for independent host clients and artifact checks, or
emissions/HOST/NAME for one. Sampling selects one per backend and keeps
format and warning checks for the other cases of each selected backend.
Corpus checks build kio and kio-prime together. Set KIO_BIN to select kio.
Set KIO_PRIME_BIN to select kio-prime or place it beside KIO_BIN.
Use test preview to inspect the selected checks before running them.

Selection:
  --all-cases | --sample-cases[=N]          Set the default case policy for all suites in this run.
  --case-coverage=SUITE:POLICY              Override golden-compile, goldens, kio-prime, dyn-load-prime, castles, poc, emissions or contrib with all, sample or N.
  --exclude=PATH                            Omit a selected check or group.

Resources:
  --jobs=N                                  Limit checks running at once in this run.
  --scheduler-compiler-jobs=N                Set the shared compiler limit once across worktrees. Omit to leave it unchanged.
  --memory=auto|normal|low                  Request lower memory use from supported runners.
  --cache-base=DIR                          Use a custom runner cache for one suite.

Output and replay:
  --keep-failed                             Retain failed scripted case directories for inspection.
  --keep-logs[=DIR]                         Keep run and check logs and the final exit status.
  --scheduler-stats                         Summarize worker time, permit waits and memory pressure.
  --no-history                              Run without reading or updating scheduling history.
  --detailed                                Log starts and results as they happen, without redrawing.
  --no-live                                 Show results only at the end of a run.
  --show-output                             Print captured case streams and exit status in case order.
  --gen-count=N --gen-seed=N                Reproduce generative-tests (default 200 programs)
                                            or fmt-comment-conservation (default 8).
  --case-seed=STRING                        Repeat a sample in preview or run.

For a frontend golden, use goldens/BUCKET/CASE without a runner.
Check the compiler exit status, stdout and diagnostics once per case.
For target builds use goldens/BUCKET/CASE. Libraries and expected compiler
errors need no runner. In 90_runtime_exit, only the host program can supply
the expected exit code. Defaults come first.
  --discover-impls | --impls=js,python | --pinned-impls
  --sample-impls | --all-impls             One or every applicable host per case.
  --impl-version=any|sample|lower|upper|both   Pinned pools default to sample.
  --impl-seed=N                            Repeat host and version draws.
Name exact versions with --impls=python@3.10.22,js@es2020. The version
policy applies to unversioned names. JS runs in QuickJS. TS checks
declarations with tsc before running JavaScript in QuickJS.
KIO_RUNNER can override the executable for a single backend.
Omit paths to run the standard suite for this platform.
Run prints a setup command for missing required managed tools. In an interactive
terminal, answer yes to install them and continue. Enter declines. Preview and
noninteractive runs never install tools.";

enum Task {
    Repository(Operation<generated::Batch, memory::TestBuild>),
    Case(cases::Job),
}

impl Task {
    fn initial_bytes(&self) -> u64 {
        match self {
            Self::Case(job) => job.initial_bytes(),
            Self::Repository(_) => 0,
        }
    }

    fn hints(&self) -> crate::corpus::Hints {
        match self {
            Self::Case(job) => job.hints,
            Self::Repository(Operation::CompilerTests(_)) => crate::corpus::Hints {
                long: true,
                high_memory: true,
            },
            Self::Repository(_) => crate::corpus::Hints::default(),
        }
    }
}

fn select(
    root: &Path,
    options: &mut options::Options<'_>,
    names: Vec<&str>,
    preview: bool,
) -> Result<(BTreeMap<String, Task>, history::Scope), String> {
    let selection::Request {
        checks,
        suites,
        exclusions,
    } = selection::Request::resolve(&names, options)?;
    for reason in exclusions {
        eprintln!("EXCLUDE {reason}");
    }
    options.validate(&suites)?;
    if matches!(suites.get(&Suite::Generated), Some(Cases::Named(_))) && options.gen_seed.is_none()
    {
        return Err("selecting generated cases requires --gen-seed".into());
    }
    if (options.gen_count.is_some() || options.gen_seed.is_some())
        && !suites.contains_key(&Suite::Generated)
        && !checks
            .values()
            .any(|c| matches!(c.operation, Operation::FormatComments(())))
    {
        return Err(
            "generator options require generative-tests or fmt-comment-conservation".into(),
        );
    }
    let mut selected = BTreeMap::new();
    for (id, check) in checks {
        selected.insert(id, check.plan(options)?);
    }
    let scope = if suites.values().any(|cases| matches!(cases, Cases::Group)) {
        history::Scope::Broad
    } else {
        history::Scope::Focused
    };
    for (id, job) in cases::prepare(root, &suites, options, preview)? {
        selected.insert(id, Task::Case(job));
    }
    if options.cache_base.is_some()
        && !selected
            .values()
            .any(|task| matches!(task, Task::Case(job) if job.uses_runner_cache()))
    {
        eprintln!("No selected case uses the runner cache. Leaving --cache-base untouched.");
    }
    if selected.is_empty()
        && !(preview && suites.contains_key(&Suite::Generated))
        && !matches!(suites.get(&Suite::Contrib), Some(Cases::Group))
    {
        return Err("no checks selected".into());
    }
    Ok((selected, scope))
}

pub fn test(root: &Path, args: &[String]) -> Result<i32, String> {
    let Some((action, names)) = args.split_first() else {
        return Err(HELP.into());
    };
    match action.as_str() {
        "-h" | "--help" if names.is_empty() => println!("{}", crate::presentation::help(HELP)),
        "run" | "preview" if matches!(names, [flag] if matches!(flag.as_str(), "-h" | "--help")) => {
            println!("{}", crate::presentation::help(HELP));
        }
        "profile" => profile::describe(names)?,
        "snapshots" => return snapshots::run(root, names),
        "update-sources" => return source::update::run(root, names),
        "update-expected" => return refresh::run(root, names),
        "list" if matches!(names, [group] if group == "baseline") => {
            baseline::list(&crate::git::worktree(root)?)?
        }
        "list" if names.is_empty() => {
            let groups: std::collections::BTreeSet<_> = CHECKS
                .iter()
                .map(|check| check.id.split('/').next().unwrap())
                .collect();
            let rows = std::iter::once("baseline")
                .chain(groups)
                .chain(Suite::ALL.iter().map(|s| s.name()));
            write_lines(std::io::stdout().lock(), rows)?;
        }
        "list"
            if names.len() == 1
                && (Suite::named(&names[0]).is_some() || names[0] == host::GROUP) =>
        {
            if Suite::named(&names[0]) == Some(Suite::Generated) {
                write_lines(std::io::stdout().lock(), ["generative-tests"])?;
            } else {
                cases::list(&crate::git::worktree(root)?, &names[0])?;
            }
        }
        "list" if names.len() == 1 => {
            let mut entries: Vec<_> = selection::registered(&names[0]).collect();
            entries.sort_unstable_by_key(|check| check.id);
            if entries.is_empty() {
                return Err(format!("unknown native check {:?}", names[0]));
            }
            write_lines(std::io::stdout().lock(), entries.iter().map(|c| c.id))?;
        }
        "run" | "preview" => {
            let worktree = crate::git::worktree(root)?;
            if let [path] = names
                && path.starts_with("baseline/")
            {
                return baseline::check(&worktree, path, action == "preview");
            }
            let original = names;
            let names = profile::expand(original)?;
            let (mut options, checks) = options::Options::parse(&names)?;
            options.inherited_hosts = !options.implementations.is_empty()
                && !original
                    .iter()
                    .any(|arg| options::HostOption::of(arg).is_some());
            if options.output == options::Output::Show && (action == "preview" || options.no_live) {
                return Err("--show-output requires test run without --no-live".into());
            }
            if options.detailed && (action == "preview" || options.no_live) {
                return Err("--detailed requires test run without --no-live".into());
            }
            if options.no_live && action == "preview" {
                return Err("--no-live only applies to test run".into());
            }
            if options.scheduler_stats && action == "preview" {
                return Err("--scheduler-stats only applies to test run".into());
            }
            if options.no_history && action == "preview" {
                return Err("--no-history only applies to test run".into());
            }
            if options.limits.is_set() && action == "preview" {
                return Err("--jobs and --scheduler-compiler-jobs only apply to test run".into());
            }
            if options.keep_failed && action == "preview" {
                return Err("--keep-failed only applies to test run".into());
            }
            if options.logs.is_some() && action == "preview" {
                return Err("--keep-logs only applies to test run".into());
            }
            return logs::record(&worktree, options.logs.take(), |logs| {
                let (mut plan, scope) =
                    select(&worktree, &mut options, checks, action == "preview")?;
                if options.output == options::Output::Show {
                    let mut displays = 0;
                    for (id, task) in &mut plan {
                        if let Task::Case(job) = task
                            && let Some(expected) = job.expected_mut()
                        {
                            expected.show_as(id);
                            displays += 1;
                        }
                    }
                    if displays == 0 {
                        return Err("--show-output needs a case with an output comparison".into());
                    }
                }
                // An empty, structurally valid contribution directory is optional.
                if plan.is_empty() {
                    return Ok(0);
                }
                if action == "preview" {
                    let rows = plan.into_iter().map(|(id, task)| match task {
                        Task::Repository(Operation::FormatComments(batch)) => {
                            format!("{id}\t{}", batch.description())
                        }
                        Task::Repository(_) => id,
                        Task::Case(job) => format!("{id}\t{}", job.description()),
                    });
                    write_lines(std::io::stdout().lock(), rows)?;
                } else {
                    if let Some(seed) = options.gen_seed {
                        eprintln!("Generator seed: {seed}");
                    }
                    let replay = options.replay(&names);
                    let scope = (!options.no_history).then_some(scope);
                    return execute(&worktree, &plan, &options, &replay, scope, logs);
                }
                Ok(0)
            });
        }
        _ => return Err(format!("invalid test request {args:?}\n{HELP}")),
    }
    Ok(0)
}

// Selection and reporting use the canonical plan. Only the workers
// see the parallel dispatch order. Preserve ties within each tier.
fn dispatch<'a>(
    plan: &'a BTreeMap<String, Task>,
    workers: usize,
    predicted: Option<&BTreeMap<&str, u64>>,
) -> std::vec::IntoIter<(&'a String, &'a Task)> {
    let mut jobs = plan.iter().collect::<Vec<_>>();
    if workers > 1 {
        let tier = |task: &Task| usize::from(!task.hints().long);
        let time = |id: &str| {
            predicted
                .and_then(|map| map.get(id))
                .copied()
                .unwrap_or_default()
        };
        // One long job can dominate a small plan. In a large plan,
        // several jobs can form a long tail even if none exceeds one
        // worker's share. Keep similar and short jobs together for reuse.
        let mut total = [0u128; 2];
        let mut known = [0u128; 2];
        if let Some(times) = predicted {
            for (id, task) in &jobs {
                if let Some(&duration) = times.get(id.as_str()) {
                    let group = tier(task);
                    total[group] += u128::from(duration);
                    known[group] += 1;
                }
            }
        }
        jobs.sort_by_cached_key(|(id, task)| {
            let group = tier(task);
            let duration = time(id);
            let long = u128::from(duration) * workers as u128 > total[group]
                || u128::from(duration) * known[group] > 2 * total[group];
            let priority = if long { duration } else { 0 };
            (group, std::cmp::Reverse(priority))
        });
    }
    jobs.into_iter()
}

fn execute(
    root: &Path,
    plan: &BTreeMap<String, Task>,
    options: &options::Options<'_>,
    replay: &[String],
    scope: Option<history::Scope>,
    mut logs: Option<&mut logs::Logs>,
) -> Result<i32, String> {
    use std::time::Instant;
    // Verify each distinct request before entering the scheduler. Neither
    // preview nor a worker thread can prompt or start an installation.
    let mut environments = Environments::default();
    for task in plan.values() {
        let Task::Repository(operation) = task else {
            continue;
        };
        match operation {
            Operation::Managed { tools, .. } => {
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    environments.managed.entry(tools)
                {
                    slot.insert(crate::toolchain::verified::for_check(root, tools)?);
                }
            }
            Operation::Guide(lang) => environments.guides.prepare(root, lang)?,
            Operation::GuideControls => {
                for lang in docs::guides::controls::HOSTS {
                    environments.guides.prepare(root, lang)?;
                }
            }
            Operation::PythonLayout => {
                environments.stubs = Some(artifact::python_layout::prepare(root)?)
            }
            _ => {}
        }
    }
    let display = results::Display::for_run(options);
    let live = display.live();
    if let Some(logs) = &mut logs {
        logs.replay(replay)?;
    }
    let started = Instant::now();
    let mut results = Results::new(plan.keys().map(String::as_str))?;
    let launcher = plan
        .contains_key(CI_WORKSPACE)
        .then(|| launcher::Snapshot::capture(root))
        .transpose()?;
    // Serial dispatch preserves the canonical order without changing the
    // shared admission limits or buffering a whole run of output in memory.
    let workers = if options.output != options::Output::Compare {
        1
    } else {
        options.limits.workers(plan.len())?
    };
    // A standalone scheduler probe owns a private queue. Even joining
    // the real queue to observe it would create shared state.
    let private = plan
        .values()
        .all(|task| matches!(task, Task::Repository(Operation::SchedulerProbe)));
    let mut monitor = if private {
        limits::Monitor::private()
    } else {
        options.limits.join(root)?
    };
    if live {
        let queue = if private {
            "Private scheduler".into()
        } else {
            format!(
                "Shared compiler limit: {}",
                crate::scheduler::label(monitor.jobs())
            )
        };
        eprintln!(
            "Selected {}. Workers: {workers}. {queue}",
            results::count(plan.len())
        );
        for task in plan.values() {
            if let Task::Repository(Operation::CompilerTests(build)) = task {
                build.report();
            }
        }
    }
    let compilers = hygiene::compiler::Build::new(!live);
    let mut cases = plan
        .values()
        .filter_map(|task| match task {
            Task::Case(job) => Some(job),
            _ => None,
        })
        .peekable();
    let runs = results::preparing(
        if cases.peek().is_some() {
            display
        } else {
            results::Display::Final
        },
        started,
        &mut monitor,
        || cases::Run::prepare(root, &compilers, options.keep_failed, cases),
    )?;
    for run in runs.values() {
        run.report_paths();
    }
    monitor.refresh(live);
    let mut history = scope.and_then(|scope| {
        match history::History::open(
            root,
            scope,
            plan,
            runs.values(),
            workers,
            monitor.jobs(),
            options.memory.unwrap_or_default(),
        ) {
            Ok(history) => Some(history),
            Err(error) => {
                eprintln!("Scheduling history unavailable: {error}");
                None
            }
        }
    });
    let measure = history.is_some() || options.scheduler_stats;
    let jobs = dispatch(
        plan,
        workers,
        history.as_ref().map(history::History::predictions),
    );
    let jobs = ready::Ready::new(jobs.map(|(id, task)| {
        let initial = task.initial_bytes();
        let peak = history
            .as_ref()
            .map_or(initial, |data| data.reservation(id, initial));
        ready::Entry {
            id,
            task,
            hints: task.hints(),
            bytes: peak,
        }
    }));
    let mut run = observations::Run::new(display, started, options.scheduler_stats);
    let usage = workers::run(
        workers,
        measure,
        jobs,
        |task| {
            if let Some(launcher) = &launcher {
                launcher.bind();
            }
            match task {
                Task::Repository(check) => {
                    let start = measure.then(Instant::now);
                    workers::Attempt::Finished(
                        check.run(root, &compilers, &environments),
                        start.map(|t| t.elapsed()),
                    )
                }
                Task::Case(job) => job.run(&runs[&job.compiler], measure),
            }
        },
        |receive| {
            results.collect(
                receive,
                history.as_mut(),
                live.then_some(&mut monitor),
                &mut run,
                logs.as_deref_mut(),
            )
        },
    )?;
    let elapsed = run.dispatch.elapsed();
    let status = results.report(plan, display, started.elapsed(), replay)?;
    let summary = run.finish(elapsed, workers, usage, plan, logs);
    monitor.refresh(live);
    if history.is_some() && !monitor.unchanged() {
        if live {
            eprintln!("Compiler limit changed or unavailable. Skipping scheduling history.");
        }
    } else if let Some(history) = history
        && let Err(e) = history.save(summary)
    {
        eprintln!("Cannot save scheduling history: {e}");
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_expensive_jobs_can_form_a_tail_together() {
        let plan = CHECKS
            .iter()
            .take(8)
            .enumerate()
            .map(|(i, check)| (i.to_string(), check.plan(&mut Default::default()).unwrap()))
            .collect::<BTreeMap<_, _>>();
        let times = plan
            .keys()
            .map(|id| (id.as_str(), if id.as_str() >= "6" { 100 } else { 10 }))
            .collect();
        let order = |n| {
            dispatch(&plan, n, Some(&times))
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(order(2), ["6", "7", "0", "1", "2", "3", "4", "5"]);
        assert_eq!(order(1), ["0", "1", "2", "3", "4", "5", "6", "7"]);
    }

    #[test]
    fn loader_reservations_follow_the_operation_only() {
        let root = std::env::temp_dir().join(format!("kio-loader-plan-{}", std::process::id()));
        let data = root.join("test-data");
        std::fs::create_dir_all(data.join("meta")).unwrap();
        std::fs::write(
            data.join("meta/poc.tsv"),
            "macro-library\tutil\ndynamic-loader\tengine\n",
        )
        .unwrap();
        for case in [
            "goldens/b/renamed",
            "goldens/b/other",
            "poc/engine",
            "poc/util",
        ] {
            let dir = data.join(case);
            std::fs::create_dir_all(dir.join("workdir")).unwrap();
            for file in ["expected.stdout", "expected.stderr"] {
                std::fs::write(dir.join(file), "").unwrap();
            }
            std::fs::write(
                dir.join("workdir/package.pkg.kio"),
                "build {\n target js {\n }\n}\n",
            )
            .unwrap();
            std::fs::write(dir.join("run.sh"), "true\n").unwrap();
            std::fs::write(dir.join("expected.exit"), "0").unwrap();
        }
        std::fs::write(data.join("poc/README.md"), "").unwrap();
        std::fs::create_dir_all(data.join("poc/engine/workdir/src")).unwrap();
        std::fs::write(data.join("goldens/b/renamed/DYN_LOAD_HOST"), "").unwrap();
        let args = ["--impls=js", "goldens/b/renamed", "goldens/b/other", "poc"].map(String::from);
        let (mut options, names) = options::Options::parse(&args).unwrap();
        let result = select(&root, &mut options, names, true);
        std::fs::remove_dir_all(root).unwrap();
        let (plan, _) = result.unwrap();
        let reserved = plan
            .iter()
            .filter(|(_, task)| task.initial_bytes() > 0)
            .map(|(id, task)| (id.as_str(), task.initial_bytes()))
            .collect::<Vec<_>>();
        assert_eq!(
            reserved,
            [
                ("goldens/b/renamed", memory::loader_bytes("js")),
                ("poc/engine", memory::loader_bytes("js")),
            ]
        );
    }

    #[test]
    fn duration_hints_change_parallel_dispatch_only() {
        let root = std::env::temp_dir().join(format!("kio-dispatch-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let names = [
            "goldens/b/a",
            "goldens/b/b",
            "goldens/b/c",
            "goldens/b/d",
            "goldens/b/other",
        ];
        for (i, name) in names.iter().enumerate() {
            let dir = root.join("test-data").join(name);
            std::fs::create_dir_all(dir.join("workdir")).unwrap();
            for file in [
                "run.check-only",
                "expected.stdout",
                "expected.stderr",
                "workdir/test.pkg.kio",
            ] {
                std::fs::write(dir.join(file), "").unwrap();
            }
            std::fs::write(dir.join("expected.exit"), "0").unwrap();
            let hint = match i {
                0 => r#"{"memory":"high"}"#,
                1 | 3 | 4 => r#"{"duration":"long"}"#,
                _ => continue,
            };
            std::fs::write(dir.join("scheduling.json"), hint).unwrap();
        }
        let plan = select(
            &root,
            &mut options::Options::default(),
            names[..4].to_vec(),
            false,
        );
        std::fs::remove_dir_all(&root).unwrap();
        let (plan, scope) = plan.unwrap();
        assert_eq!(scope, history::Scope::Focused);
        for (i, name) in names[..4].iter().enumerate() {
            let hints = plan[*name].hints();
            assert_eq!(hints.high_memory, i == 0);
            assert_eq!(hints.long, matches!(i, 1 | 3));
        }
        let order = |workers| {
            dispatch(&plan, workers, None)
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(order(1), names[..4]);
        assert_eq!(order(2), [names[1], names[3], names[0], names[2]]);
        let times = BTreeMap::from([(names[2], 800u64), (names[3], 100)]);
        let timed = |workers| {
            dispatch(&plan, workers, Some(&times))
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(timed(1), names[..4]);
        assert_eq!(timed(2), [names[3], names[1], names[2], names[0]]);
        // Small differences cannot justify disrupting locality.
        let plain = names
            .iter()
            .zip(CHECKS)
            .take(4)
            .map(|(id, check)| {
                (
                    id.to_string(),
                    check.plan(&mut options::Options::default()).unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let close = BTreeMap::from([(names[0], 8), (names[1], 7), (names[2], 10), (names[3], 11)]);
        let stable = dispatch(&plain, 2, Some(&close))
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(stable, names[..4]);
        assert_eq!(
            plan.keys().map(String::as_str).collect::<Vec<_>>(),
            names[..4]
        );
    }
}
