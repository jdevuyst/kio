//! Host scripts own their command sequence. The harness supplies the selected
//! compiler, runner, toolchain and observations for each independent invocation.
use super::{Expected, Job, Run, Sources, Task, Unit, equiv, host, invocation::Invocation};
use crate::{
    checks::{Verdict, artifact::Tool},
    corpus::{Entry, Shape, Stderr},
};
use kio_ci_scheduler::Work;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(super) enum Checks {
    Script(Arc<Unit>),
    Case(Arc<Sources>),
    Reproducer,
    Library(Arc<Sources>),
    Client(Arc<Sources>),
}

// Only the runner and the executable search path affect the proxy files.
// Apply the rest of the environment separately for each invocation.
type Bindings = (Option<&'static str>, Option<OsString>);

struct HostBin {
    dir: PathBuf,
    runner: Option<PathBuf>,
}

pub(super) struct Tools {
    pub common: crate::proxy::CaseTools,
    hosts: BTreeMap<Bindings, HostBin>,
}

impl Tools {
    pub(super) fn prepare(
        common: crate::proxy::CaseTools,
        root: &Path,
        runners: &BTreeMap<&'static str, PathBuf>,
        jobs: &[&Job],
    ) -> Result<Self, String> {
        let launcher = &common.compiler;
        let base = launcher.parent().expect("script tools have a directory");
        let mut hosts = BTreeMap::new();
        for job in jobs {
            let Task::HostScript(script) = &job.task else {
                continue;
            };
            for tool in script.tools() {
                let dir = base.join(format!("host-{}", hosts.len()));
                let std::collections::btree_map::Entry::Vacant(slot) =
                    hosts.entry(script.bindings(tool))
                else {
                    continue;
                };
                fs::create_dir(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
                let snapshot = dir.join(".launcher");
                fs::hard_link(launcher, &snapshot)
                    .or_else(|_| fs::copy(launcher, &snapshot).map(|_| ()))
                    .map_err(|e| format!("linking script proxies: {e}"))?;
                let runner = script
                    .runner_target()
                    .map(|target| {
                        crate::proxy::install_runner(&dir, launcher, root, &runners[target])
                    })
                    .transpose()?;
                if let Some(tool) = tool {
                    crate::proxy::install_hosts(&dir, launcher, root, &tool.environment)?;
                }
                slot.insert(HostBin { dir, runner });
            }
        }
        Ok(Self { common, hosts })
    }
}

pub(super) struct Script {
    pub(super) expected: Expected,
    pub(super) initial_bytes: u64,
    package: Option<String>,
    pub(super) host: host::Build,
    checks: Checks,
    laws: Vec<PathBuf>,
    loader_laws: Arc<[PathBuf]>,
    law_status: u8,
}

impl Script {
    pub(super) fn prepare(
        entry: &Entry<'_>,
        plan: &host::Plan<'_>,
        ordinal: usize,
        checks: Checks,
        initial_bytes: u64,
        loader_laws: Arc<[PathBuf]>,
    ) -> Result<Job, String> {
        crate::shell::validate(&entry.dir.join("run.sh"))?;
        let script = Self {
            initial_bytes,
            expected: Expected::load(entry, Stderr::load(entry.dir)?)?,
            package: match &entry.case.shape {
                Shape::Exact(name) => Some(name.clone()),
                _ => None,
            },
            host: host::Build::script(
                entry,
                plan,
                ordinal,
                entry.case.compare_prime && matches!(checks, Checks::Case(_) | Checks::Script(_)),
            )?,
            checks,
            loader_laws,
            laws: equiv::required(entry).map_err(|e| format!("checking equiv sources: {e}"))?,
            law_status: if entry.case.status == 50 { 50 } else { 0 },
        };
        Ok(Job {
            known_failing: entry.case.known_failing,
            compiler: super::Compiler::for_suite(plan.suite),
            sources: match &script.checks {
                Checks::Case(s) | Checks::Library(s) => Some(Arc::clone(s)),
                _ => None,
            },
            generated: None,
            recheck: (!entry.case.prime && entry.dir.join("WARM_REBUILD_STABLE").is_file())
                .then_some(ordinal),
            hints: entry.case.hints,
            shared: None,
            retry_with_pool: false,
            selector: None,
            focused_warnings: None,
            retry_checks: Default::default(),
            dir: entry.dir.join("workdir"),
            task: Task::HostScript(Box::new(script)),
        })
    }

    pub(super) fn warnings(&self) -> Option<&Unit> {
        match &self.checks {
            Checks::Reproducer => None,
            Checks::Script(unit) => Some(unit),
            Checks::Case(source) | Checks::Library(source) | Checks::Client(source) => {
                Some(&source.warnings)
            }
        }
    }

    pub(super) fn runner_target(&self) -> Option<&'static str> {
        (!matches!(self.checks, Checks::Client(_))).then_some(self.host.target)
    }

    fn bindings(&self, tool: Option<&Tool>) -> Bindings {
        (
            self.runner_target(),
            tool.map(|t| t.environment.search.clone()),
        )
    }

    fn tools(&self) -> impl Iterator<Item = Option<&Tool>> {
        self.host
            .tools
            .iter()
            .map(Some)
            .chain(self.host.tools.is_empty().then_some(None))
    }

    pub(super) fn description(&self) -> String {
        let versions = self
            .host
            .tools
            .iter()
            .map(|t| t.runner_label())
            .collect::<Vec<_>>();
        if matches!(self.checks, Checks::Client(_)) && self.host.target == "js" {
            format!(
                "Brush run.sh (js {}, Node {})",
                self.host.baseline().expect("script host baseline").name,
                versions.join(", ")
            )
        } else if versions.is_empty() {
            format!("Brush run.sh ({})", self.host.target)
        } else {
            format!(
                "Brush run.sh ({} {})",
                self.host.target,
                versions.join(", ")
            )
        }
    }

    pub(super) fn execute(&self, job: &Job, run: &Run, work: &Work) -> Verdict {
        let mut failures = vec![];
        if matches!(&self.checks, Checks::Library(_)) {
            // A demo can exercise a nested package. Check the original
            // library independently and report both failures if needed.
            if let Err(reason) = job.execute(run, work) {
                failures.push(format!("library: {reason}"));
            }
        }
        let mut copies = Vec::new();
        let case = job.dir.parent().expect("case workdir");
        for (index, tool) in self.tools().enumerate() {
            let name = format!("{}-{}-{index}", self.host.ordinal, self.host.target);
            let result = Invocation::create(run, case, name).and_then(|mut private| {
                let result = self.once(&mut private, work, run, tool);
                // The warning inventory and warm recheck can still fail after
                // the last script exits. Hold copies until the host verdict.
                if run.keep_failed {
                    copies.push(private);
                }
                result
            });
            if let Err(error) = result {
                failures.push(format!(
                    "{} {}: {error}",
                    self.host.target,
                    tool.map_or("QuickJS", |t| t.version.as_str())
                ));
            }
        }
        let result = if failures.is_empty() {
            Ok(job.describe(None))
        } else {
            Err(failures.join("\n"))
        };
        copies
            .into_iter()
            .fold(job.finish(run, work, result), |verdict, copy| {
                copy.finish(verdict, true)
            })
    }

    fn once(
        &self,
        private: &mut Invocation,
        work: &Work,
        run: &Run,
        tool: Option<&Tool>,
    ) -> Result<(), String> {
        let mut cmd = private.script_command(run)?;
        let tools = run.script_tools();
        let bin = &tools.hosts[&self.bindings(tool)];
        if let Some(runner) = &bin.runner {
            cmd.env("KIO_RUNNER", runner);
        } else if self.host.target == "go" {
            cmd.env("GOCACHE", run.scratch.work().join("go-cache"));
        }
        cmd.env_remove("KIO_CASE_TSC");
        let path = if let Some(tool) = tool {
            tool.environment.apply(&mut cmd);
            // A Node client can load the TypeScript library relative to its
            // compiler, but the executable it sees on PATH is a CI proxy.
            if matches!(self.host.target, "js" | "ts")
                && let Some(tsc) = tool.environment.find("tsc")
            {
                cmd.env(
                    "KIO_CASE_TSC",
                    std::path::absolute(tsc).map_err(|e| e.to_string())?,
                );
            }
            if let Some(cache) = &tool.cache {
                cache.apply(&mut cmd);
            }
            tool.environment.search.clone()
        } else {
            env::var_os("PATH").unwrap_or_default()
        };
        let path = env::join_paths(
            [
                bin.dir.clone(),
                tools.common.compiler.parent().unwrap().to_owned(),
            ]
            .into_iter()
            .chain(env::split_paths(&path)),
        )
        .map_err(|e| e.to_string())?;
        cmd.env("PATH", path).env("KIO_TARGET", self.host.target);
        if matches!(self.checks, Checks::Client(_)) && self.host.target == "haskell" {
            crate::toolchain::offline_cabal(&private.root, &mut [&mut cmd])?;
        }
        if let Some(package) = &self.package {
            cmd.env("KIO_CI_CASE_PACKAGE", package);
        }
        if let Some(unit) = self.warnings() {
            unit.observe(run, &mut cmd)?;
        }
        let scope = private.root.join("equiv");
        if !self.laws.is_empty() || !self.loader_laws.is_empty() {
            self.scope(&scope, &private.case)
                .map_err(|e| format!("preparing equivalence check: {e}"))?;
            cmd.env("KIO_TEST_EQUIV_SCOPE", &scope);
        }
        let result = private.run_script(work, &cmd)?;
        let comparison = self.expected.check_script(
            work,
            &run.scratch.work(),
            &result,
            tool.map(|t| t.version.as_str()),
        );
        for (laws, marker, status, package) in [
            (
                &self.laws[..],
                "discharged",
                self.law_status,
                "case package",
            ),
            (
                &self.loader_laws[..],
                "loader-discharged",
                0,
                "staged loader",
            ),
        ] {
            if laws.is_empty() || scope.join(marker).is_file() {
                continue;
            }
            let reason =
                format!("run.sh needs a completed kio test (exit {status}) for the {package}");
            return Err(match comparison {
                Err(e) => format!("{e}\n{reason}"),
                Ok(()) => reason,
            });
        }
        comparison
    }

    fn scope(&self, scope: &Path, case: &Path) -> std::io::Result<()> {
        fs::create_dir(scope)?;
        let sources = scope.join("sources");
        let write = |name: &Path, paths: &[PathBuf]| {
            let mut list = String::new();
            for path in paths {
                list.push_str(
                    path.to_str()
                        .ok_or_else(|| std::io::Error::other("non-Unicode law path"))?,
                );
                list.push('\n');
            }
            fs::write(name, list)
        };
        write(&sources, &self.laws)?;
        if !self.loader_laws.is_empty() {
            write(&scope.join("loader-sources"), &self.loader_laws)?;
        }
        fs::write(
            scope.join("inputs"),
            format!(
                "{}\n{}\n{}\n",
                case.canonicalize()?.join("workdir").display(),
                sources.display(),
                self.law_status
            ),
        )
    }
}
