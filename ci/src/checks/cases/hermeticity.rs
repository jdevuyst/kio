//! Exercise the ordinary golden path with a cold runner cache. Put the
//! compiler's default cache beside it so any file there is a leak.
use super::{
    Coverage, Goal, Job, Mode, Options, Route, Run, Suite, Verdict, host, index, route, select,
};
use crate::checks::hygiene::{compiler::Snapshot, tools};
use crate::{
    exec::schedule_root,
    plan::Selection,
    scratch::Scratch,
    toolchain::{CATALOG, store},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(in crate::checks) struct Probe {
    xdg: PathBuf,
    cache: PathBuf,
    kind: &'static str,
}

impl Probe {
    fn new(dir: &Path, kind: &'static str) -> Result<Self, String> {
        let xdg = dir.join("xdg");
        let cache = dir.join("artifacts");
        for path in [&xdg, &cache] {
            fs::create_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(Self { xdg, cache, kind })
    }

    pub(in crate::checks) fn apply(&self, cmd: &mut Command) {
        // A shim's own cache is independent of the adapter under test.
        if env::var_os("MISE_CACHE_DIR").is_none_or(|p| p.is_empty()) {
            let base = env::var_os("XDG_CACHE_HOME")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| env::home_dir().map(|h| h.join(".cache")));
            if let Some(base) = base {
                cmd.env("MISE_CACHE_DIR", base.join("mise"));
            }
        }
        cmd.env("XDG_CACHE_HOME", &self.xdg)
            .env("KIO_TEST_RUNNER_BUILD_CACHE_DIR", &self.cache)
            .env_remove("KIO_TEST_RUNNER_COMPILER_WRAPPER")
            .env_remove("KIO_TEST_RUNNER_CACHE_DISABLE");
        host::cache::isolate(cmd, self.kind);
    }

    fn verify(&self) -> Result<(), String> {
        let mut pending = vec![self.xdg.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let entry = entry.map_err(|e| e.to_string())?;
                if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                    pending.push(entry.path());
                } else {
                    return Err(format!(
                        "runner wrote outside its cache: {}. Redirect the compiler cache into the staging directory or runner cache",
                        entry.path().display()
                    ));
                }
            }
        }
        host::cache::require_artifact(&self.cache, self.kind)
    }
}

pub(in crate::checks) fn check(root: &Path, compiler: &Snapshot) -> Verdict {
    let suite = Suite::Goldens;
    let index = index(root, suite.name())?;
    let fixture = super::super::fixtures::Goldens::read(root)?.cache_isolation;
    let case = format!("00_success/{fixture}");
    let names = [case.clone()].into();
    let mut entries = select(
        &index,
        suite,
        Coverage::Named(&names),
        false,
        Default::default(),
    )?;
    let [entry] = entries.as_mut_slice() else {
        return Err(format!("missing golden {case}"));
    };
    if entry.case.mode != Mode::Arguments || entry.case.status != 0 {
        return Err(format!("{case} must run a successful host program"));
    }
    // This probe reuses the host program to test the runner cache.
    // Cold compiler comparisons run outside that cache.
    entry.case.compare_prime = false;
    let mut selection = Selection::parse(&CATALOG, &["--discover-impls", "--all-impls"])?;
    selection.requests.retain(|r| r.host.runner_cache.is_some());
    if selection
        .requests
        .iter()
        .any(|r| !entry.case.targets.includes(r.host.name))
    {
        return Err(format!("{case} must cover every cache-backed runner"));
    }
    let inventory = selection.inventory(&store::resolve(root)?, root)?;
    let pool = host::Pool::resolve(&selection, &mut Options::default(), &inventory, None)?;
    let plans = pool
        .draw(suite, entry)
        .map_err(|e| format!("no cache-backed target probed: {e}"))?;
    let mut failures = vec![];
    for plan in &plans {
        let target = plan.host;
        let probe = || -> Verdict {
            let Route::Run(action) = route(entry, target) else {
                return Err(format!("cannot run {case}"));
            };
            let job = Job::prepare(entry, action, 0, Goal::Named(Some(plan)), suite, None)?;
            let scratch = Scratch::create(root)?;
            let runner = tools::runner(root, &scratch.work(), target)?;
            let kind = CATALOG
                .get(target)
                .and_then(|h| h.runner_cache)
                .expect("cache-backed selection");
            let run = Run {
                kind: super::Compiler::Kio,
                fixtures: root.join("test-data"),
                compiler: compiler.kio.clone(),
                companion: Some(compiler.prime.clone()),
                runners: [(target, runner)].into(),
                schedule: schedule_root(root)?,
                driver: Default::default(),
                proxy: Default::default(),
                keep_failed: false,
                probe: Some(Probe::new(&scratch.work(), kind)?),
                scratch,
            };
            let verdict = job.run(&run, false).verdict()?;
            run.probe.as_ref().expect("probe run").verify()?;
            Ok(verdict)
        };
        match probe() {
            Ok(verdict) => eprintln!("{target}: {verdict}"),
            Err(e) => failures.push(format!("{target}: {e}")),
        }
    }
    if plans.is_empty() {
        return Err("no cache-backed target probed".into());
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    Ok(format!("{} isolated runner caches", plans.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::artifact::Stage;

    #[test]
    fn require_real_artifacts_and_reject_even_hidden_sibling_files() {
        let dir =
            Stage::empty(env::temp_dir().join(format!("kio cache probe {}", std::process::id())))
                .unwrap();
        let probe = Probe::new(&dir.0, "rlib").unwrap();
        let artifact = probe.cache.join("rlib");
        fs::create_dir(&artifact).unwrap();
        fs::write(artifact.join("meta.json"), "{}").unwrap();
        assert!(probe.verify().unwrap_err().contains("no artifact"));
        let staging = artifact.join("v1/rustc-12345678/target/tmp/half-written");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("lib.rlib"), "partial").unwrap();
        assert!(probe.verify().unwrap_err().contains("no artifact"));
        let key = artifact
            .join("v1/rustc-12345678/target/rlibs")
            .join("0".repeat(64));
        fs::create_dir_all(&key).unwrap();
        fs::write(key.join("lib.rlib"), "").unwrap();
        assert!(probe.verify().unwrap_err().contains("no artifact"));
        fs::write(key.join("lib.rlib"), "compiled").unwrap();
        let hidden = probe.xdg.join("kio").join(".compiler");
        fs::create_dir_all(&hidden).unwrap();
        probe.verify().unwrap();
        fs::write(hidden.join("leak"), "object").unwrap();
        let problem = probe.verify().unwrap_err();
        assert!(
            problem.contains("outside its cache") && problem.contains("leak"),
            "{problem}"
        );
        let mut cmd = Command::new("runner");
        probe.apply(&mut cmd);
        let changes = cmd.get_envs().collect::<std::collections::BTreeMap<_, _>>();
        let get = |key: &str| *changes.get(std::ffi::OsStr::new(key)).unwrap();
        assert_eq!(get("XDG_CACHE_HOME"), Some(probe.xdg.as_os_str()));
        assert_eq!(
            get("KIO_TEST_RUNNER_BUILD_CACHE_DIR"),
            Some(probe.cache.as_os_str())
        );
        assert_eq!(get("KIO_TEST_RUNNER_CACHE_DISABLE"), None);
        assert_eq!(get("KIO_TEST_RUNNER_COMPILER_WRAPPER"), None);
        assert!(!changes.contains_key(std::ffi::OsStr::new("HOME")));
    }
}
