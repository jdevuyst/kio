//! Discover case roots before filtering. Validate the selected cases, keeping
//! the execution mode independent of the package and generation choices.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

pub const RUNTIME_EXIT: &str = "90_runtime_exit";

mod castle;
mod contrib;
pub(crate) mod emissions;
mod inputs;
pub use inputs::{Stderr, arguments};
mod package;
mod scheduling;
mod selection;
pub use package::{Shape, Targets};
pub(crate) use scheduling::Hints;
pub use selection::{Body, Coverage, Entry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Routing {
    HostsRequired,
    AllowFrontend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Arguments,
    Observation,
    ComparePrime,
    TestOnly,
    CheckOnly,
    DocCheck,
    HostScript,
    CompilerScript,
}

impl Mode {
    pub fn standard_build(self) -> bool {
        matches!(
            self,
            Self::Arguments | Self::Observation | Self::ComparePrime
        )
    }

    pub fn frontend(self) -> bool {
        matches!(
            self,
            Self::CheckOnly | Self::TestOnly | Self::DocCheck | Self::CompilerScript
        )
    }

    fn read(dir: &Path) -> Result<Self, String> {
        let mut files = fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .filter_map(|item| match item {
                Ok(file) if file.file_name().as_encoded_bytes().starts_with(b"run.") => {
                    Some(Ok(file.file_name()))
                }
                Ok(_) => None,
                Err(e) => Some(Err(e.to_string())),
            })
            .collect::<Result<Vec<_>, _>>()?;
        files.sort();
        let file = match files.as_slice() {
            [] if empty_marker(dir, "COMPARE_KIO_PRIME")? => return Ok(Self::ComparePrime),
            [] => return Err("no execution file".into()),
            [file] => file,
            _ => return Err(format!("multiple execution files: {files:?}")),
        };
        let mode = match file.to_str() {
            Some("run.args") => Self::Arguments,
            Some("run.test-only") => Self::TestOnly,
            Some("run.check-only") => Self::CheckOnly,
            Some("run.doc-check") => Self::DocCheck,
            Some("run.observe") => Self::Observation,
            Some("run.sh") => Self::HostScript,
            _ => return Err(format!("unknown execution file {file:?}")),
        };
        let meta = fs::symlink_metadata(dir.join(file)).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err(format!("{file:?} must be a regular file"));
        }
        if matches!(mode, Self::CheckOnly | Self::DocCheck | Self::TestOnly) && meta.len() != 0 {
            return Err(format!("{} must be empty", file.to_string_lossy()));
        }
        match mode {
            Self::HostScript if compiler_script(&read(&dir.join("run.sh"))?) => {
                Ok(Self::CompilerScript)
            }
            mode => Ok(mode),
        }
    }
}

fn compiler_script(script: &str) -> bool {
    script
        .lines()
        .take(40)
        .take_while(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
        .any(|line| {
            line.strip_prefix('#')
                .and_then(|s| s.trim_start().strip_prefix("ROUTING:"))
                .is_some_and(|s| s.trim() == "case-binary")
        })
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, String> {
    match fs::metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

// A source refresh may remove this file. Use the same validation before
// relying on the marker for selection or checking the source grammar.
pub(crate) fn prime_marker(dir: &Path) -> Result<bool, String> {
    empty_marker(dir, "IS_KIO_PRIME")
}

fn empty_marker(dir: &Path, name: &str) -> Result<bool, String> {
    let path = dir.join(name);
    match path.symlink_metadata() {
        Ok(info) if info.is_file() && info.len() == 0 => Ok(true),
        Ok(_) => Err(format!(
            "expected an empty regular marker at {}",
            path.display()
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub(crate) fn is_module_file(path: &Path) -> bool {
    let name = path.as_os_str().as_encoded_bytes();
    name.ends_with(b".kio")
        && ![".pkg.kio", ".dep.kio", ".lock.kio", ".sig.kio"]
            .iter()
            .any(|suffix| name.ends_with(suffix.as_bytes()))
}

pub(crate) fn has_package(dir: &Path) -> io::Result<bool> {
    package_declares(dir, None)
}

fn package_declares(dir: &Path, local: Option<&std::ffi::OsStr>) -> io::Result<bool> {
    let mut manifest = false;
    let mut declared = local.is_none();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.ends_with(b".pkg.kio") {
            manifest |= item.path().is_file();
        } else if local
            .is_some_and(|n| bytes.strip_suffix(b".dep.kio") == Some(n.as_encoded_bytes()))
        {
            declared |= item.path().is_file();
        }
        if manifest && declared {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Return the package root and logical module path, including for a
/// directory on the way to a module. A component named `out` inside a
/// module path is ordinary source. A nested manifest starts a new package.
pub(crate) fn module_path(path: &Path) -> io::Result<Option<(&Path, &Path)>> {
    for base in path.ancestors().skip(1) {
        let relative = path.strip_prefix(base).expect("ancestor of path");
        let (root, dependency) = if base.ends_with("src") {
            (base.parent(), None)
        } else if base.ends_with("deps/remapped") {
            (base.ancestors().nth(2), relative.iter().next())
        } else {
            continue;
        };
        let Some(root) = root else { continue };
        if package_declares(root, dependency)? {
            for dir in path.ancestors().skip(1).take_while(|dir| *dir != root) {
                if has_package(dir)? {
                    return Ok(None);
                }
            }
            return Ok(Some((root, relative)));
        }
    }
    Ok(None)
}

fn output_or_hidden(dir: &Path) -> bool {
    dir.file_name().is_some_and(|name| {
        name == "out" || name == "target" || name.as_encoded_bytes().starts_with(b".")
    })
}

pub(crate) fn skip_source_directory(dir: &Path) -> io::Result<bool> {
    Ok(output_or_hidden(dir) && module_path(dir)?.is_none())
}

/// Keep the fetched sources for reproducibility. Only the remapped files
/// participate in compiler checks. A module named src/deps/orig is ordinary.
pub(crate) fn is_dependency_archive(dir: &Path) -> io::Result<bool> {
    if !dir.ends_with("deps/orig") {
        return Ok(false);
    }
    match dir.ancestors().nth(2) {
        Some(root) => has_package(root),
        None => Ok(false),
    }
}

pub(crate) const LOADER_HOST: &str = "DYN_LOAD_HOST";

pub(crate) fn loader_host(dir: &Path) -> io::Result<bool> {
    match dir.join(LOADER_HOST).symlink_metadata() {
        Ok(m) if m.is_file() && m.len() == 0 => Ok(true),
        Ok(_) => Err(io::Error::other(format!(
            "{LOADER_HOST} must be an empty regular file"
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Baselines {
    Vary,
    Preserve,
}

#[derive(Debug)]
pub struct Case {
    pub(crate) hints: Hints,
    pub mode: Mode,
    pub status: u8,
    pub shape: Shape,
    pub targets: Targets,
    pub known_failing: bool,
    pub prime: bool,
    pub compare_prime: bool,
    pub cache_rerun: bool,
    pub baselines: Baselines,
}

impl Case {
    pub fn has_host_target(&self) -> bool {
        matches!(self.shape, Shape::Exact(_)) && self.targets.has_host()
    }
    pub fn builds(&self) -> bool {
        self.mode.standard_build() || (self.mode == Mode::TestOnly && self.compare_prime)
    }

    /// The frontend verdict is required even when no artifact can be built.
    pub fn without_artifact(&self) -> bool {
        self.mode == Mode::CheckOnly
            && (self.shape == Shape::Missing || matches!(self.status, 10..=16 | 20 | 30))
    }
}

#[derive(Default)]
pub struct Index {
    root: PathBuf,
    cases: Vec<PathBuf>,
    packages: BTreeMap<PathBuf, bool>,
    generated: BTreeSet<PathBuf>,
}

// Match bytewise ordering of the complete name. Component-wise path order
// would place a/x before a-other and could change the sample for a seed.
fn compare_paths(a: &Path, b: &Path) -> std::cmp::Ordering {
    fn bytes(p: &Path) -> impl Iterator<Item = u8> + '_ {
        p.as_os_str().as_encoded_bytes().iter().map(|&c| {
            if c == std::path::MAIN_SEPARATOR as u8 {
                b'/'
            } else {
                c
            }
        })
    }
    bytes(a).cmp(bytes(b))
}

impl Index {
    /// Match physical directory traversal. Never follow directory symlinks.
    pub fn scan(root: &Path) -> io::Result<Self> {
        let mut index = Self {
            root: root.to_owned(),
            ..Self::default()
        };
        let mut pending = vec![root.to_owned()];
        let mut incomplete = Vec::new();
        while let Some(dir) = pending.pop() {
            let mut case = false;
            let mut evidence = false;
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let name = entry.file_name();
                if name == "expected.exit" && kind.is_file() {
                    case = true;
                } else if name.as_encoded_bytes().starts_with(b"run.")
                    || name.as_encoded_bytes().starts_with(b"expected.")
                    || name == "COMPARE_KIO_PRIME"
                    || name == "case.txt"
                    || name == "workdir" && kind.is_dir()
                {
                    evidence = true;
                }
                if name == ".kio-generated" && entry.path().try_exists()? {
                    index.generated.insert(dir.clone());
                } else if name.as_encoded_bytes().ends_with(b".pkg.kio")
                    && (kind.is_file()
                        || (kind.is_symlink()
                            && metadata(&entry.path())
                                .map_err(io::Error::other)?
                                .is_some_and(|m| m.is_file())))
                {
                    index.packages.insert(entry.path(), kind.is_symlink());
                }
                if kind.is_dir() {
                    pending.push(entry.path());
                }
            }
            if case {
                index.cases.push(dir);
            } else if evidence {
                incomplete.push(dir);
            }
        }
        index.cases.sort_unstable_by(|a, b| compare_paths(a, b));
        // A case can supply a whole project, including scripts and snapshots
        // of its own. Only unowned inputs indicate a missing case.
        if let Some(dir) = incomplete
            .into_iter()
            .filter(|dir| {
                !dir.ancestors()
                    .skip(1)
                    .any(|ancestor| index.contains(ancestor))
            })
            .min_by(|a, b| compare_paths(a, b))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: missing a regular expected.exit file", dir.display()),
            ));
        }
        Ok(index)
    }

    fn contains(&self, dir: &Path) -> bool {
        self.cases
            .binary_search_by(|p| compare_paths(p, dir))
            .is_ok()
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.cases.iter().map(PathBuf::as_path)
    }

    pub fn inspect(&self, dir: &Path, routing: Routing) -> Result<Case, String> {
        self.inspect_selected(dir, routing)
            .map_err(|e| format!("{}: {e}", dir.display()))
    }

    fn inspect_selected(&self, dir: &Path, routing: Routing) -> Result<Case, String> {
        if !self.contains(dir) {
            return Err("case not discovered".into());
        }
        let mode = Mode::read(dir)?;
        if routing == Routing::HostsRequired && mode.frontend() {
            return Err("this corpus requires a target execution".into());
        }
        let status = read(&dir.join("expected.exit"))?
            .trim()
            .parse::<u8>()
            .map_err(|_| "invalid expected.exit")?;
        let prime = prime_marker(dir)?;
        if prime && mode == Mode::TestOnly {
            return Err(
                "run.test-only requires kio test, which is unavailable with IS_KIO_PRIME".into(),
            );
        }
        let (shape, targets) = self.package(dir, mode, status)?;
        let compare_prime = mode == Mode::ComparePrime || empty_marker(dir, "COMPARE_KIO_PRIME")?;
        if compare_prime
            && (!matches!(mode, Mode::ComparePrime | Mode::Arguments)
                || status != 0
                || !matches!(shape, Shape::Exact(_))
                || !targets.has_host())
        {
            return Err("COMPARE_KIO_PRIME requires a successful package with a declared host target, alone or with run.args".into());
        }
        let known_failing = metadata(&dir.join("KNOWN_FAILING"))?.is_some();
        let baselines = if (mode.standard_build() || mode == Mode::TestOnly)
            && matches!(shape, Shape::Exact(_))
            && status == 0
            && !known_failing
            && metadata(&dir.join("FIXED_BASELINE"))?.is_none()
        {
            Baselines::Vary
        } else {
            Baselines::Preserve
        };
        Ok(Case {
            hints: Hints::read(dir)?,
            mode,
            status,
            shape,
            targets,
            known_failing,
            cache_rerun: metadata(&dir.join("CACHE_HIT_ON_RERUN"))?
                .is_some_and(|meta| meta.is_file()),
            prime,
            compare_prime,
            baselines,
        })
    }
}
