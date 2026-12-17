//! Manage the shared runner stores, independently of the package and
//! dependency caches managed by the installed compiler.
#[path = "../infra/kio-test-runner-rs/src/shared/build_cache/budget.rs"]
mod budget;
#[path = "../infra/kio-test-runner-rs/src/shared/build_cache/eviction.rs"]
mod eviction;
#[path = "../infra/kio-test-runner-rs/src/shared/build_cache/schema.rs"]
mod schema;
pub(crate) use schema::linked;
use schema::{Artifact, artifact};

use crate::toolchain::CATALOG;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const HELP: &str = "Usage: kio-ci cache info [--suite=NAME] [--backend=NAME] [--cache-base=DIR]
       kio-ci cache info downloads
       kio-ci cache clear downloads [--dry-run]
       kio-ci cache info runners
       kio-ci cache clear cases [--dry-run]
       kio-ci cache gc|clear runners [--dry-run]
       kio-ci cache path --suite=NAME --backend=NAME [--cache-base=DIR]
       kio-ci cache gc --suite=NAME --backend=NAME [--cache-base=DIR] [--dry-run]
       kio-ci cache clear --suite=NAME --backend=NAME [--cache-base=DIR] [--dry-run]

info and path are read-only. gc evicts the oldest idle artifacts over
the per-partition budget (KIO_TEST_RUNNER_BUILD_CACHE_SIZE, default 8G).
clear selects all idle artifacts. Preview gc or clear with --dry-run.
Use downloads for shared tool archives and the editor server download.
Use runners for every suite and backend in the shared store.
Use cases to clear only the local package caches in fixture workspaces.
Busy, unrecognized and linked files stay in place.
Use --cache-base with one suite to inspect its custom directory.
The free-disk-space skill covers agent-assisted cleanup across worktrees.";

const SUITES: &[&str] = &["goldens", "castles", "contrib", "poc", "kio-gen", "kiodoc"];

pub(crate) const DRIVER_STORE: &str = ".kio-cache/goldens/dyn-load-prime-driver";
pub(crate) const DRIVER: &str = "dyn_load_prime_driver.js";

pub(crate) fn editor_cache_home() -> Result<PathBuf, String> {
    env::var_os("XDG_CACHE_HOME")
        .filter(|path| Path::new(path).is_absolute())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|h| h.join(".cache")))
        .ok_or_else(|| "no cache home for VS Code Server".into())
}
pub(crate) fn editor_archive(arch: &str) -> PathBuf {
    Path::new("kio/devcontainer").join(format!("vscode-server-linux-{arch}.tar.gz"))
}

pub(crate) fn shared_base() -> Result<PathBuf, String> {
    let var = |key| {
        env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let root = var("XDG_CACHE_HOME")
        .or_else(|| {
            var("HOME")
                .or_else(env::home_dir)
                .map(|home| home.join(".cache"))
        })
        .ok_or("cannot locate the cache, set XDG_CACHE_HOME or pass --cache-base")?;
    Ok(root.join("kio"))
}

/// Runner keys cover compiler identity, options and source bytes.
/// The outer directories keep budgets separate for each environment.
pub(crate) struct Store {
    root: PathBuf,
    custom: bool,
    budget: u64,
}

pub(crate) struct Partition {
    path: PathBuf,
    budget: u64,
}

impl Store {
    pub fn resolve(base: Option<&str>) -> Result<Self, String> {
        let path = match base {
            Some(dir) => PathBuf::from(dir),
            None => shared_base()?,
        };
        let root = std::path::absolute(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        reject_link(&root)?;
        Ok(Self {
            root,
            custom: base.is_some(),
            budget: budget_bytes()?,
        })
    }

    pub fn partition(
        &self,
        suite: &str,
        baseline: &str,
        tool: &crate::toolchain::Installation,
    ) -> Partition {
        let mut path = self.root.clone();
        if !self.custom {
            path.push(suite);
        }
        let environment = match &tool.origin {
            crate::toolchain::Origin::Local(_) => "local",
            crate::toolchain::Origin::Verified { id, .. } => id,
        };
        path.extend([tool.host, baseline, environment]);
        path.push(tool.version.to_string());
        Partition {
            path,
            budget: self.budget,
        }
    }
}

impl Partition {
    pub fn apply(&self, cmd: &mut std::process::Command) {
        cmd.env("KIO_TEST_RUNNER_BUILD_CACHE_DIR", &self.path)
            .env("KIO_TEST_RUNNER_BUILD_CACHE_SIZE", self.budget.to_string());
    }
}

struct Filter<'a> {
    suite: Option<&'a str>,
    backend: Option<&'a str>,
    base: Option<&'a str>,
    preview: bool,
}

impl<'a> Filter<'a> {
    fn parse(args: &'a [String]) -> Result<Self, String> {
        let mut filter = Self {
            suite: None,
            backend: None,
            base: None,
            preview: false,
        };
        for arg in args {
            if arg == "--dry-run" && !filter.preview {
                filter.preview = true;
                continue;
            }
            let Some((flag, value)) = arg.split_once('=') else {
                return Err(HELP.into());
            };
            let slot = match flag {
                "--suite" if SUITES.contains(&value) => &mut filter.suite,
                "--backend" if CATALOG.get(value).is_some_and(|h| h.runner_cache.is_some()) => {
                    &mut filter.backend
                }
                "--cache-base" if !value.is_empty() => &mut filter.base,
                _ => return Err(format!("invalid runner cache selection {arg:?}\n{HELP}")),
            };
            if slot.replace(value).is_some() {
                return Err(format!("repeated {flag}"));
            }
        }
        if filter.base.is_some() && filter.suite.is_none() {
            return Err("--cache-base requires --suite".into());
        }
        Ok(filter)
    }
}

#[derive(Default)]
struct Size {
    libraries: u64,
    drivers: u64,
    other: u64,
    links: usize,
    partitions: Vec<PathBuf>,
}

fn reject_link(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(meta) if linked(&meta) => Err(format!(
            "refusing to follow linked cache root {}",
            path.display()
        )),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
        _ => Ok(()),
    }
}

fn line(args: std::fmt::Arguments<'_>) -> Result<(), String> {
    use std::io::Write;
    writeln!(io::stdout().lock(), "{args}").map_err(|e| format!("writing cache output: {e}"))
}

impl Size {
    fn total(&self) -> u128 {
        u128::from(self.libraries) + u128::from(self.drivers) + u128::from(self.other)
    }

    fn print(&self, suite: &str, backend: &str, kind: &str, root: &Path) -> Result<(), String> {
        let total = self.total();
        line(format_args!(
            "{}  {total} B  {}",
            crate::presentation::heading(&format!("{suite}/{backend}")),
            root.display()
        ))?;
        if kind == "rlib" {
            line(format_args!(
                "  libraries {} B  drivers {} B  other {} B",
                self.libraries, self.drivers, self.other
            ))?;
        } else {
            line(format_args!(
                "  artifacts {} B  other {} B",
                self.drivers, self.other
            ))?;
        }
        if self.links > 0 {
            line(format_args!("  skipped {} links", self.links))?;
        }
        Ok(())
    }

    fn inspect(root: &Path, kind: &str) -> io::Result<Self> {
        let mut size = Self::default();
        let mut pending = vec![root.to_owned()];
        while let Some(path) = pending.pop() {
            let meta = match path.symlink_metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if linked(&meta) {
                size.links += 1;
            } else if meta.is_dir() {
                // Runner roots are either the backend itself or a
                // baseline/environment/toolchain partition under it.
                if path.ends_with(kind) {
                    let relative = path.strip_prefix(root).expect("walk started at root");
                    if matches!(relative.components().count(), 1 | 4)
                        && !relative.iter().any(|part| part == "tmp")
                    {
                        size.partitions.push(path.parent().unwrap().to_owned());
                    }
                }
                for child in fs::read_dir(path)? {
                    pending.push(child?.path());
                }
            } else if meta.is_file() {
                let relative = path.strip_prefix(root).expect("walk started at root");
                let counter = match artifact(relative, kind) {
                    Some(Artifact::Library) => &mut size.libraries,
                    Some(Artifact::Driver) => &mut size.drivers,
                    None => &mut size.other,
                };
                *counter = counter
                    .checked_add(meta.len())
                    .ok_or_else(|| io::Error::other("cache size overflow"))?;
            }
        }
        Ok(size)
    }
}

pub(crate) fn published(root: &Path, kind: &str) -> io::Result<bool> {
    let size = Size::inspect(root, kind)?;
    Ok(size.libraries != 0 || size.drivers != 0)
}

fn budget_bytes() -> Result<u64, String> {
    Ok(budget::cache_size_from_env()?.unwrap_or(8 * 1024 * 1024 * 1024))
}

fn clean(
    base: &Path,
    root: &Path,
    kind: &str,
    size: &Size,
    max_bytes: u64,
    preview: bool,
) -> Result<i32, String> {
    let mut report = eviction::Sweep::default();
    for partition in &size.partitions {
        if partition
            .ancestors()
            .take_while(|p| p.starts_with(base))
            .any(|p| reject_link(p).is_err())
        {
            return Err(format!(
                "runner cache path changed during inspection: {}",
                partition.display()
            ));
        }
        let part = eviction::sweep(partition, kind, max_bytes, None, preview);
        report.entries += part.entries;
        report.skipped += part.skipped;
        report.matched_bytes += part.matched_bytes;
        report.reclaimed_bytes += part.reclaimed_bytes;
    }
    line(format_args!(
        "{} {}",
        crate::presentation::heading("Shared runner cache:"),
        root.display()
    ))?;
    if max_bytes != 0 {
        line(format_args!("Budget per partition: {max_bytes} B"))?;
    }
    let verb = if preview { "Would remove" } else { "Removed" };
    let noun = if report.entries == 1 {
        "entry"
    } else {
        "entries"
    };
    line(format_args!(
        "{verb} {} {noun} ({} B).",
        report.entries, report.reclaimed_bytes
    ))?;
    if report.skipped != 0 {
        line(format_args!(
            "Busy, changed or unavailable entries skipped: {}",
            report.skipped
        ))?;
    }
    line(format_args!(
        "Other files left untouched: {} B. Links skipped: {}.",
        size.total().saturating_sub(report.matched_bytes),
        size.links
    ))?;
    Ok(i32::from(report.skipped != 0))
}

pub fn command(args: &[String]) -> Result<i32, String> {
    let Some((action, args)) = args.split_first() else {
        return Err(HELP.into());
    };
    match action.as_str() {
        "--help" | "-h" if args.is_empty() => {
            line(format_args!("{}", crate::presentation::help(HELP)))?;
            line(format_args!("Suites: {}", SUITES.join(", ")))?;
            let hosts = CATALOG
                .hosts()
                .filter(|h| h.runner_cache.is_some())
                .map(|h| h.name)
                .collect::<Vec<_>>();
            line(format_args!("Backends: {}", hosts.join(", ")))?;
            return Ok(0);
        }
        "path" | "info" | "gc" | "clear" => {}
        _ => return Err(HELP.into()),
    };
    if action == "info" && args == ["downloads"] {
        return crate::toolchain::downloads(true);
    }
    if action == "clear" {
        let scope = match args {
            [name] => Some((name.as_str(), false)),
            [flag, name] if flag == "--dry-run" => Some((name.as_str(), true)),
            [name, flag] if flag == "--dry-run" => Some((name.as_str(), true)),
            _ => None,
        };
        match scope {
            Some(("downloads", preview)) => return crate::toolchain::downloads(preview),
            Some(("cases", preview)) => return crate::clean::case_caches(preview),
            _ => {}
        }
    }
    let all = args.first().is_some_and(|arg| arg == "runners");
    let filter = Filter::parse(if all { &args[1..] } else { args })?;
    if all && (filter.suite.is_some() || filter.backend.is_some() || action == "path") {
        return Err("use runners alone or select a suite and backend".into());
    }
    if filter.preview && !matches!(action.as_str(), "clear" | "gc") {
        return Err("--dry-run applies only to cache gc and cache clear".into());
    }
    let base = match filter.base {
        Some(dir) => PathBuf::from(dir),
        None => shared_base()?,
    };
    let directory = |suite: &str| {
        if filter.base.is_some() {
            base.clone()
        } else {
            base.join(suite)
        }
    };
    let exact = filter.suite.is_some() && filter.backend.is_some();
    if action != "info" && !exact && !all {
        return Err(format!("cache {action} requires --suite and --backend"));
    }
    if action == "path" {
        let root = directory(filter.suite.expect("selected suite"))
            .join(filter.backend.expect("selected backend"));
        line(format_args!(
            "{}",
            root.to_str()
                .ok_or("cannot print a non-UTF-8 runner cache path")?
        ))?;
        return Ok(0);
    }
    let budget = if action == "clear" {
        0
    } else {
        budget_bytes()?
    };
    reject_link(&base)?;
    if action == "info" {
        line(format_args!(
            "Runner artifacts can be shared across worktrees. Sizes count regular files in bytes."
        ))?;
        line(format_args!("GC budget per partition: {budget} B"))?;
    }

    // Resolve and inspect every selected partition before the first sweep.
    // Eviction still rechecks the files and takes each reader lock.
    let mut selected = Vec::new();
    for &suite in SUITES {
        if filter.suite.is_some_and(|s| s != suite) {
            continue;
        }
        let suite_root = directory(suite);
        reject_link(&suite_root)?;
        for host in CATALOG.hosts() {
            let Some(kind) = host.runner_cache else {
                continue;
            };
            if filter.backend.is_some_and(|b| b != host.name) {
                continue;
            }
            let root = suite_root.join(host.name);
            if action != "info" {
                reject_link(&root)?;
            }
            let size =
                crate::presentation::during(&format!("Measuring {suite}/{}", host.name), || {
                    Size::inspect(&root, kind)
                })
                .map_err(|e| format!("{}: {e}", root.display()))?;
            if exact || size.total() != 0 || size.links != 0 {
                selected.push((suite, host.name, kind, root, size));
            }
        }
    }
    if selected.is_empty() {
        line(format_args!(
            "No runner cache files found under {}.",
            base.display()
        ))?;
    }
    let mut status = 0;
    for (suite, host, kind, root, size) in selected {
        if action == "info" {
            size.print(suite, host, kind, &root)?;
        } else {
            status |= clean(&base, &root, kind, &size, budget, filter.preview)?;
        }
    }
    Ok(status)
}
