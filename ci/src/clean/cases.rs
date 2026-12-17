//! The corpus index bounds discovery. The compiler owns both the package
//! grammar and removal. Never infer ownership from an ignore rule.
use super::{bytes, error, local, untracked};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    dir: PathBuf,
    build: Vec<PathBuf>,
    doc: Vec<PathBuf>,
    cache: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Build,
    Doc,
    Cache,
}
impl Action {
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Build => &["clean", "build"],
            Self::Doc => &["clean", "doc"],
            Self::Cache => &["cache", "clear", "pkg"],
        }
    }
}

fn compiler(root: &Path) -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("KIO_BIN").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(path);
        return if path.components().count() > 1 {
            path.canonicalize().map_err(|e| error(&path, e))
        } else {
            Ok(path)
        };
    }
    let local = root
        .join("kio-rs/target/debug")
        .join(format!("kio{}", env::consts::EXE_SUFFIX));
    Ok(if local.is_file() {
        local
    } else {
        PathBuf::from("kio")
    })
}

fn inventory(root: &Path, kio: &Path, dirs: &[PathBuf]) -> Result<Vec<Vec<Package>>, String> {
    let out = Command::new(kio)
        .current_dir(root)
        .args(["debug", "package-paths"])
        .args(dirs)
        .output()
        .map_err(|e| {
            error(
                kio,
                format!("{e}. Set KIO_BIN to the compiler for this checkout"),
            )
        })?;
    if !out.status.success() {
        return Err(format!(
            "cannot inspect case packages with {}. Set KIO_BIN to the compiler for this checkout.\n{}",
            kio.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let result: Vec<Vec<Package>> =
        serde_json::from_slice(&out.stdout).map_err(|e| error(kio, e))?;
    if result.len() != dirs.len() || result.iter().any(Vec::is_empty) {
        return Err(error(kio, "incomplete case package inventory"));
    }
    Ok(result)
}

#[derive(PartialEq, Eq)]
struct Job {
    dir: PathBuf,
    action: Action,
    outputs: Vec<PathBuf>,
}

impl Job {
    fn run(&self, root: &Path, kio: &Path, preview: bool) -> Result<(), String> {
        let mut command = Command::new(kio);
        command
            .current_dir(root.join(&self.dir))
            .args(self.action.args())
            .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT");
        if preview {
            command.arg("--dry-run");
        }
        let out = command.output().map_err(|e| error(kio, e))?;
        if !out.status.success() {
            return Err(error(
                &self.dir,
                format!(
                    "kio {} failed ({})\n{}{}",
                    self.action.args().join(" "),
                    out.status,
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
            ));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Plan {
    jobs: Vec<Job>,
    kio: PathBuf,
    retained: Vec<PathBuf>,
    cache_only: bool,
    sizes: std::collections::BTreeMap<PathBuf, u64>,
}

fn existing(root: &Path, pkg: &Path, configured: &Path) -> Result<Option<PathBuf>, String> {
    let inside = configured.strip_prefix("out").map_err(|_| {
        error(
            pkg,
            format!(
                "{} is outside the private out directory",
                configured.display()
            ),
        )
    })?;
    if inside.as_os_str().is_empty()
        || !inside
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(error(
            pkg,
            format!("unsafe case path {}", configured.display()),
        ));
    }
    let path = pkg.join(configured);
    match local(root, &path)? {
        None => Ok(None),
        Some(m) if m.is_dir() => Ok(Some(path)),
        Some(_) => Err(error(&path, "expected a directory")),
    }
}

impl Plan {
    fn collect(root: &Path, cache_only: bool) -> Result<Self, String> {
        let dirs = crate::checks::case_workspaces(root)?;
        let mut plan = Self {
            kio: compiler(root)?,
            cache_only,
            ..Self::default()
        };
        for group in dirs.chunks(32) {
            let rows = inventory(root, &plan.kio, group)?;
            for (work, packages) in group.iter().zip(rows) {
                let mut build = Vec::new();
                let mut doc = Vec::new();
                for package in packages {
                    let dir = if package.dir.as_os_str().is_empty() {
                        work.clone()
                    } else {
                        work.join(&package.dir)
                    };
                    if !dir.starts_with(work) || local(root, &dir)?.is_none() {
                        return Err(error(work, "package outside case workspace"));
                    }
                    if let Some(path) = package.cache
                        && let Some(path) = existing(root, &dir, &path)?
                    {
                        plan.jobs.push(Job {
                            dir: dir.clone(),
                            action: Action::Cache,
                            outputs: vec![path],
                        });
                    }
                    if !cache_only {
                        for (dest, paths) in [(&mut build, package.build), (&mut doc, package.doc)]
                        {
                            for path in paths {
                                if let Some(path) = existing(root, &dir, &path)? {
                                    dest.push(path);
                                }
                            }
                        }
                    }
                }
                for (action, outputs) in [(Action::Build, build), (Action::Doc, doc)] {
                    if outputs.is_empty() {
                        continue;
                    }
                    // An old empty discovery sentinel cannot identify an owner.
                    // Kio checks the exact owner of every marked destination.
                    let mut marked = true;
                    for path in &outputs {
                        let marker = path.join(".kio-generated");
                        marked &= local(root, &marker)?.is_some_and(|m| m.is_file() && m.len() > 0);
                    }
                    if marked {
                        plan.jobs.push(Job {
                            dir: work.clone(),
                            action,
                            outputs,
                        });
                    } else {
                        plan.retained.extend(outputs);
                    }
                }
            }
        }
        let paths = plan
            .jobs
            .iter()
            .flat_map(|job| job.outputs.iter().cloned())
            .collect::<Vec<_>>();
        untracked(root, &paths)?;
        for path in &paths {
            plan.sizes.insert(path.clone(), bytes(&root.join(path))?);
        }
        Ok(plan)
    }

    pub(super) fn prepare(root: &Path, cache_only: bool) -> Result<Self, String> {
        let plan = Self::collect(root, cache_only)?;
        for job in &plan.jobs {
            job.run(root, &plan.kio, true)?;
        }
        Ok(plan)
    }

    pub(super) fn apply(&self, root: &Path, preview: bool) -> Result<i32, String> {
        if !preview {
            let current = Self::collect(root, self.cache_only)?;
            if current.jobs != self.jobs
                || current.retained != self.retained
                || current.sizes != self.sizes
                || current.kio != self.kio
            {
                return Err("case selection changed during inspection. Repeat the preview".into());
            }
        }
        for path in &self.retained {
            eprintln!(
                "Retained {} (missing ownership information in this selection)",
                path.display()
            );
        }
        if !self.retained.is_empty() {
            eprintln!("Review these directories and move aside any files you want to keep.");
        }
        for job in &self.jobs {
            for path in &job.outputs {
                println!(
                    "  {:>13} B  {}  (kio {})",
                    self.sizes[path],
                    path.display(),
                    job.action.args().join(" ")
                );
            }
            if !preview {
                for path in &job.outputs {
                    if local(root, path)?.is_none() {
                        return Err(error(path, "case output changed during cleanup"));
                    }
                }
                job.run(root, &self.kio, false)?;
            }
        }
        println!(
            "{} {} package operations. Retained {} output directories.",
            if preview { "Planned" } else { "Completed" },
            self.jobs.len(),
            self.retained.len()
        );
        Ok(i32::from(!self.retained.is_empty()))
    }
}

pub(super) fn summary(root: &Path) -> Result<(), String> {
    let work = crate::checks::case_workspaces(root)?;
    println!(
        "{} case workspaces with local output. Preview with kio-ci clean cases --dry-run.",
        work.len()
    );
    Ok(())
}
