//! Host execution owns the package descriptor, output directory and
//! standard input. A case contributes only its selected protocol options.
pub(super) mod cache;
use super::expected::Expected;
use super::roundtrip::Comparison;
use super::selection::Suite;
use super::{
    artifact::{self, Declarations, Tool},
    options::Options,
};
use crate::corpus::{Entry, Shape, Stderr};
use crate::plan::{Assignment, Breadth, Selection};
use crate::plan::{CaseKey, Inventory, Policy, Resolved, Runner, Versions};
use crate::toolchain::{Baseline, CATALOG, Origin};
use kio_ci_scheduler::Work;
use std::{collections::BTreeMap, time::SystemTime};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub const GROUP: &str = "goldens/00_success";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Profile {
    Ordinary,
    Prime,
    Contributed,
    Client,
}

impl Profile {
    pub fn for_case(suite: Suite, entry: &Entry<'_>) -> Option<Self> {
        if !suite.uses_hosts()
            || entry.body == crate::corpus::Body::Omitted
            || !(entry.case.mode.standard_build()
                || (suite.golden()
                    || matches!(suite, Suite::Poc | Suite::Emissions | Suite::Contrib))
                    && entry.case.mode == crate::corpus::Mode::HostScript)
        {
            return None;
        }
        Some(match suite {
            Suite::Prime => Self::Prime,
            Suite::Contrib => Self::Contributed,
            Suite::Emissions => Self::Client,
            _ => Self::Ordinary,
        })
    }

    pub fn prepare(
        self,
        probes: &mut crate::plan::Probes<'_>,
        preview: bool,
        options: &Options<'_>,
    ) -> Result<(Selection<'static>, Inventory), String> {
        if let Some((witness, endpoints)) = &options.witness {
            if self != Self::Client {
                return Err("baseline tools require an independent host client".into());
            }
            let selection = witness.selection(*endpoints);
            let inventory = probes.for_checks(&selection, preview)?;
            return Ok((selection, inventory));
        }
        let mut selection = Selection::parse(
            &CATALOG,
            if self == Self::Prime {
                &["--impls=js"]
            } else {
                &options.implementations
            },
        )?;
        if self == Self::Client {
            selection = selection.for_host_clients();
        }
        let mut exact = Vec::new();
        if self == Self::Contributed {
            eprintln!("contrib: using the upper test environments");
            for request in &mut selection.requests {
                if !matches!(request.versions, Versions::Edition(_)) {
                    let original =
                        std::mem::replace(&mut request.versions, Versions::Policy(Policy::Upper));
                    if let Versions::Exact(version) = original {
                        exact.push((request.host.name, version));
                    }
                }
            }
        }
        let inventory = probes.for_checks(&selection, preview)?;
        for (host, version) in exact {
            if !inventory
                .installed
                .iter()
                .any(|tool| tool.host == host && tool.version == version)
            {
                return Err(format!(
                    "contrib requires a verified upper environment matching {host}@{version}"
                ));
            }
        }
        Ok((selection, inventory))
    }
}

pub(super) struct Pool<'a> {
    store: Option<&'a crate::cache::Store>,
    resolved: Resolved<'a>,
    selection: &'a Selection<'static>,
    seed: u32,
}

pub(super) struct Plan<'a> {
    pub(super) suite: Suite,
    store: Option<&'a crate::cache::Store>,
    cache_kind: Option<&'static str>,
    pub host: &'static str,
    baseline: &'static Baseline,
    policy: Policy,
    seed: u32,
    assignments: Vec<Assignment<'a>>,
}

impl<'a> Pool<'a> {
    pub fn resolve(
        selection: &'a Selection<'static>,
        options: &mut Options<'_>,
        inventory: &'a Inventory,
        store: Option<&'a crate::cache::Store>,
    ) -> Result<Self, String> {
        let mut sample = selection.breadth == Breadth::Sample && selection.requests.len() > 1;
        for request in &selection.requests {
            let mut baselines = request.baselines();
            let baseline = baselines.next().ok_or("missing generation baseline")?;
            if baselines.next().is_some() {
                return Err("named host runs require one generation per backend".into());
            }
            sample |= request.support(baseline).is_some()
                && matches!(
                    request.versions,
                    Versions::Edition(_) | Versions::Policy(Policy::Any | Policy::Sample)
                );
        }
        let seed = if sample {
            let n = *options.impl_seed.get_or_insert_with(|| {
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_nanos()
            });
            eprintln!("Implementation seed: {n}");
            n
        } else {
            0
        };

        for failure in &inventory.failures {
            eprintln!("unavailable: {failure}");
        }
        let resolved = selection.resolve(&inventory.installed)?;
        for notice in &resolved.notices {
            eprintln!("{notice}");
        }
        eprintln!(
            "Host pool: {}",
            resolved.hosts().collect::<Vec<_>>().join(", ")
        );
        Ok(Self {
            store,
            selection,
            resolved,
            seed,
        })
    }

    pub fn includes(&self, name: &str) -> bool {
        self.resolved.hosts().any(|host| host == name)
    }

    pub fn accepts(&self, entry: &Entry<'_>) -> bool {
        self.resolved
            .hosts()
            .any(|host| entry.case.targets.includes(host))
    }

    pub fn draw(&self, suite: Suite, entry: &Entry<'_>) -> Result<Vec<Plan<'a>>, String> {
        let key = CaseKey {
            scope: suite.name(),
            phase: "regular",
            corpus: suite.name(),
            relative_name: &entry.name,
            seed: self.seed,
        };
        let assignments = self
            .resolved
            .ordinary_case(&key, |host| entry.case.targets.includes(host))
            .ok_or("no selected host applies to this case")?;
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for item in assignments {
            groups.entry(item.host).or_default().push(item);
        }
        let mut plans = Vec::new();
        for (host, assignments) in groups {
            let backend = CATALOG.get(host).expect("selection from catalog");
            let baseline = backend
                .baselines
                .iter()
                .find(|b| b.name == assignments[0].baseline)
                .expect("resolved baseline");
            let request = self
                .selection
                .requests
                .iter()
                .find(|r| r.host.name == host)
                .expect("requested backend");
            let policy = match request.versions {
                Versions::Policy(policy) => policy,
                _ => Policy::Any,
            };
            plans.push(Plan {
                suite,
                host,
                store: backend.runner_cache.and(self.store),
                seed: self.seed,
                cache_kind: backend.runner_cache,
                baseline,
                policy,
                assignments,
            });
        }
        Ok(plans)
    }
}

impl Plan<'_> {
    pub fn tools(&self) -> (Vec<Tool>, Vec<String>) {
        let mut tools = vec![];
        let mut retry = vec![];
        for a in &self.assignments {
            match a.runner {
                Runner::QuickJs => retry.push(format!("--impls=js@{}", a.baseline)),
                Runner::Tool(tool) => {
                    if retry.is_empty() {
                        retry = match &tool.origin {
                            Origin::Local(_)
                                if self.baseline.execution.ordinary_tool().is_none() =>
                            {
                                vec![
                                    format!("--impls={}@{}", self.host, a.baseline),
                                    format!("--impl-seed={}", self.seed),
                                ]
                            }
                            Origin::Local(_) => {
                                vec![format!("--impls={}@{}", self.host, tool.version)]
                            }
                            Origin::Verified { id, .. } => {
                                let policy = if self.policy == Policy::Both {
                                    "both"
                                } else if *id
                                    == self.baseline.execution.host_tool().floor.environment
                                {
                                    "lower"
                                } else {
                                    "upper"
                                };
                                vec![
                                    format!("--impls={}", self.host),
                                    format!("--impl-version={policy}"),
                                ]
                            }
                        };
                    }
                    let suite = match self.suite {
                        Suite::Generated => "kio-gen",
                        _ => self.suite.name(),
                    };
                    tools.push(Tool {
                        cache: self
                            .store
                            .as_ref()
                            .map(|store| store.partition(suite, self.baseline.name, tool)),
                        version: tool.version.to_string(),
                        environment: tool.environment().clone(),
                    });
                }
            }
        }
        if self.suite == Suite::Prime {
            retry.clear();
        }
        (tools, retry)
    }
}

enum Execution {
    Compiled(&'static Baseline),
    Dynamic,
}

pub(super) struct Build {
    pub target: &'static str,
    pub roundtrip: Option<Comparison>,
    execution: Execution,
    pub tools: Vec<Tool>,
    pub retry: Vec<String>,
    pub ordinal: usize,
    pub outcome: Outcome,
}

pub(super) enum Outcome {
    Script,
    Library,
    RejectTest(Expected),
    RejectBuild(Expected),
    Program(Invocation),
}

impl Outcome {
    pub fn expected_mut(&mut self) -> Option<&mut Expected> {
        match self {
            Self::Program(program) => Some(&mut program.expected),
            Self::RejectTest(expected) | Self::RejectBuild(expected) => Some(expected),
            Self::Library | Self::Script => None,
        }
    }

    pub fn program(&self) -> Option<&Invocation> {
        match self {
            Self::Program(program) => Some(program),
            _ => None,
        }
    }
}

pub(super) struct Invocation {
    args: Vec<String>,
    stdin: Option<PathBuf>,
    expected: Expected,
    observation: bool,
    cache_kind: Option<&'static str>,
}

impl Invocation {
    fn load(
        entry: &Entry<'_>,
        name: &str,
        target: &str,
        options: Vec<String>,
        stderr: Stderr,
        cache_kind: Option<&'static str>,
    ) -> Result<Self, String> {
        let mut args = vec!["--package-name".into(), name.to_owned()];
        args.extend(options);
        args.push(format!("out/{target}"));
        let path = entry.dir.join("input.stdin");
        let stdin = match fs::metadata(&path) {
            Ok(m) if m.is_file() => Some(path),
            Ok(_) => return Err("expected input.stdin to be a file".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("input.stdin: {e}")),
        };
        let expected = Expected::load(entry, stderr)?;

        Ok(Self {
            args,
            stdin,
            expected,
            observation: entry.case.mode == crate::corpus::Mode::Observation,
            cache_kind: cache_kind.filter(|_| entry.case.cache_rerun),
        })
    }

    fn command(&self, runner: &Path, dir: &Path) -> Result<(Command, Option<fs::File>), String> {
        let mut cmd = Command::new(runner);
        cmd.current_dir(dir).args(&self.args);
        let input = self
            .stdin
            .as_ref()
            .map(fs::File::open)
            .transpose()
            .map_err(|e| format!("input.stdin: {e}"))?;
        Ok((cmd, input))
    }
}

impl Build {
    pub fn dynamic(
        entry: &Entry<'_>,
        options: Vec<String>,
        stderr: Stderr,
        ordinal: usize,
    ) -> Result<Self, String> {
        let target = "kio-prime";
        let invocation =
            Invocation::load(entry, entry.root_package()?, target, options, stderr, None)?;
        Ok(Self {
            execution: Execution::Dynamic,
            target,
            ordinal,
            tools: vec![],
            retry: vec![],
            roundtrip: None,
            outcome: Outcome::Program(invocation),
        })
    }

    pub fn baseline(&self) -> Option<&'static Baseline> {
        match self.execution {
            Execution::Compiled(baseline) => Some(baseline),
            Execution::Dynamic => None,
        }
    }

    pub fn runner(&self) -> &'static str {
        match self.execution {
            Execution::Compiled(_) => self.target,
            Execution::Dynamic => super::cases::dynamic::RUNNER,
        }
    }

    pub fn script(
        entry: &Entry<'_>,
        plan: &Plan<'_>,
        ordinal: usize,
        validate_golden: bool,
    ) -> Result<Self, String> {
        let (tools, retry) = plan.tools();
        let roundtrip = if plan.suite == Suite::Poc {
            Some(Comparison::Required(entry.root_package()?.to_owned()))
        } else if validate_golden {
            entry
                .root_package()
                .ok()
                .map(|package| Comparison::IfBuildable {
                    package: package.to_owned(),
                    status: entry.case.status,
                })
        } else {
            None
        };
        Ok(Self {
            target: plan.host,
            roundtrip,
            execution: Execution::Compiled(plan.baseline),
            tools,
            outcome: Outcome::Script,
            retry,
            ordinal,
        })
    }

    pub fn plan(
        entry: &Entry<'_>,
        options: Option<Vec<String>>,
        stderr: Stderr,
        plan: &Plan<'_>,
        ordinal: usize,
        roundtrip: bool,
    ) -> Result<Self, String> {
        let Shape::Exact(name) = &entry.case.shape else {
            return Err("host build requires one top-level package".into());
        };
        let (tools, retry) = plan.tools();
        let target = plan.host;
        let outcome = if entry.case.status != 0 && entry.bucket() != crate::corpus::RUNTIME_EXIT {
            let expected = Expected::load(entry, stderr)?;
            match (entry.case.prime, entry.case.status) {
                (true, 50) => return Err("Prime packages have no kio test phase".into()),
                (true, _) | (_, 40) => Outcome::RejectBuild(expected),
                _ => Outcome::RejectTest(expected),
            }
        } else if let Some(options) = options {
            Outcome::Program(Invocation::load(
                entry,
                name,
                target,
                options,
                stderr,
                plan.cache_kind,
            )?)
        } else {
            Outcome::Library
        };
        Ok(Self {
            target,
            roundtrip: roundtrip.then(|| match outcome {
                Outcome::RejectTest(_) | Outcome::RejectBuild(_) => Comparison::IfBuildable {
                    package: name.clone(),
                    status: entry.case.status,
                },
                _ => Comparison::Required(name.clone()),
            }),
            execution: Execution::Compiled(plan.baseline),
            tools,
            outcome,
            retry,
            ordinal,
        })
    }

    pub fn describe(&self) -> Vec<String> {
        if matches!(
            self.outcome,
            Outcome::RejectTest(_) | Outcome::RejectBuild(_)
        ) {
            return Vec::new();
        }
        let mut phases = Vec::new();
        let Some(generation) = self.baseline() else {
            let invocation = self.outcome.program().expect("guest execution");
            return vec![format!("dyn_load_prime {}", invocation.args.join(" "))];
        };
        let baseline = generation.name;
        if self.target == "ts" {
            phases.extend(
                self.tools
                    .iter()
                    .map(|tool| format!("tsc {} --strict --noEmit ({baseline})", tool.version)),
            );
        } else if self.target == "python" {
            phases.extend(
                self.tools
                    .iter()
                    .map(|tool| format!("pyright strict ({baseline}, Python {})", tool.version)),
            );
        }
        if let Some(program) = self.outcome.program() {
            let args = program.args.join(" ");
            let stdin = if program.stdin.is_some() {
                " < input.stdin"
            } else {
                ""
            };
            if let Some(js) = generation.execution.javascript() {
                phases.push(format!("QuickJS ({}) {args}{stdin}", js.edition));
            } else {
                phases.extend(self.tools.iter().map(|tool| {
                    format!(
                        "{} {} ({baseline}) {args}{stdin}",
                        self.target,
                        tool.runner_label()
                    )
                }));
            }
            if program.observation {
                phases.push("check observed I32 with kio test".into());
            }
            if let Some(kind) = program.cache_kind {
                phases.push(format!("check cold and warm {kind} cache results"));
            }
        }
        phases
    }

    pub fn declarations(
        &self,
        work: &Work,
        dir: &Path,
        output: &Declarations,
    ) -> Result<(), String> {
        match output {
            Declarations::TypeScript(file) => {
                artifact::validate_tree(dir, file.parent().expect("declaration directory"))?;
                artifact::require_typescript(file)?;
                self.each_version(|tool| tool.check_typescript(work, dir, file))
            }
            Declarations::Python(package) => {
                artifact::validate_tree(dir, package)?;
                let floor = self
                    .baseline()
                    .expect("Python declarations")
                    .execution
                    .host_tool()
                    .floor
                    .line;
                let stubs = artifact::Stubs::prepare(dir, package, floor)?;
                self.each_version(|tool| stubs.check(work, dir, tool))
            }
        }
    }

    pub fn execute(
        &self,
        work: &Work,
        runner: &Path,
        dir: &Path,
        run: &super::cases::Run,
        build: Output,
    ) -> Result<(), String> {
        let scratch = run.scratch.work();
        let program = self.outcome.program().expect("selected program");
        let execute = |tool: Option<&Tool>| -> Result<(), String> {
            let (mut cmd, input) = program.command(runner, dir)?;
            if matches!(self.execution, Execution::Dynamic) {
                cmd.env("KIO_DYN_LOAD_PRIME_DRIVER_JS", run.driver(work)?);
            }
            if let Some(tool) = tool {
                tool.environment.apply(&mut cmd);
                if let Some(probe) = &run.probe {
                    probe.apply(&mut cmd);
                } else if let Some(partition) = &tool.cache {
                    partition.apply(&mut cmd);
                }
            }
            let mut actual = work
                .output_from(cmd, input)
                .map_err(|e| format!("{}: {e}", runner.display()))?;
            if program.observation && actual.status.success() {
                super::generated::observation::compare(
                    work,
                    &run.compiler,
                    dir,
                    &mut actual.stdout,
                )?;
            }
            let mut combined = build.clone();
            combined.stdout.extend(actual.stdout);
            combined.stderr.extend(actual.stderr);
            combined.status = actual.status;
            program
                .expected
                .compare_output(
                    work,
                    &scratch,
                    combined.status.code(),
                    &combined.stdout,
                    &combined.stderr,
                    tool.map(|t| t.version.as_str()),
                )
                .map_err(|error| format!("{}: {error}", runner.display()))
        };
        match self.execution {
            Execution::Dynamic => execute(None),
            Execution::Compiled(b) if b.execution.javascript().is_some() => execute(None),
            Execution::Compiled(_) => self.each_version(|tool| execute(Some(tool))),
        }
    }

    // Each selected version needs a verdict, even if an earlier one failed.
    fn each_version(&self, run: impl Fn(&Tool) -> Result<(), String>) -> Result<(), String> {
        assert!(!self.tools.is_empty(), "resolved external host has a tool");
        let failures = self
            .tools
            .iter()
            .filter_map(|tool| {
                run(tool)
                    .err()
                    .map(|e| format!("{} {}: {e}", self.target, tool.version))
            })
            .collect::<Vec<_>>();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }
}
