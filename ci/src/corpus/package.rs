//! The standard runner needs a unique top-level package identity. A script
//! may own several packages and select its own entry point.
use super::{Index, Mode, metadata, read};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Shape {
    Missing,
    Multiple { root: Option<String> },
    Nested,
    Symlink,
    WorkdirSymlink,
    Exact(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Targets {
    Any,
    Named(Vec<String>),
}

impl Targets {
    pub fn has_host(&self) -> bool {
        matches!(self, Self::Named(names) if crate::toolchain::CATALOG.hosts().any(|h| names.iter().any(|name| h.name == name)))
    }
    pub fn includes(&self, host: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Named(names) => names.iter().any(|n| n == host),
        }
    }
}

// Fixture build headers have a line-oriented convention. The compiler
// still owns the syntax and validity of each declaration.
pub(super) struct TargetHeader<'a> {
    pub backend: &'a str,
    pub named: Option<&'a str>,
}

pub(super) fn target(line: &str) -> Option<TargetHeader<'_>> {
    let rest = line
        .trim_start_matches(|c: char| c == ';' || c.is_ascii_whitespace())
        .strip_prefix("target ")?;
    let named = rest.strip_prefix('(');
    let rest = named.unwrap_or(rest);
    let name = &rest[..rest.find([' ', ',', '{'])?];
    let first = name.as_bytes().first()?;
    ((*first == b'_' || first.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')))
    .then_some(TargetHeader {
        backend: name,
        named,
    })
}

impl super::Entry<'_> {
    pub(crate) fn root_package(&self) -> Result<&str, String> {
        match &self.case.shape {
            Shape::Exact(name) | Shape::Multiple { root: Some(name) } => Ok(name),
            _ => Err(format!(
                "{}: expected one regular root package",
                self.dir.display()
            )),
        }
    }
}

fn parents<'a>(manifest: &'a Path, work: &'a Path) -> impl Iterator<Item = &'a Path> {
    manifest
        .ancestors()
        .skip(1)
        .take_while(move |dir| *dir != work)
}

impl Index {
    fn visible(&self, path: &Path, work: &Path) -> bool {
        !parents(path, work).any(|dir| {
            self.generated.contains(dir)
                || dir.ends_with("workdir") && dir.parent().is_some_and(|p| self.contains(p))
        })
    }

    // Recursive cleanup prunes output and hidden names even inside src.
    // A host case instead accounts for every authored package boundary.
    pub(crate) fn workspaces_with_output(&self) -> Vec<PathBuf> {
        self.paths()
            .map(|dir| dir.join("workdir"))
            .filter(|work| {
                self.packages
                    .range(work.clone()..)
                    .take_while(|(p, _)| p.starts_with(work))
                    .any(|(p, _)| {
                        self.visible(p, work)
                            && !parents(p, work).any(super::output_or_hidden)
                            && p.parent().is_some_and(|dir| dir.join("out").is_dir())
                    })
            })
            .collect()
    }

    fn shape(&self, work: &Path) -> Result<(Shape, Option<PathBuf>), String> {
        if work.is_symlink() {
            return Ok((Shape::WorkdirSymlink, None));
        }
        let mut n = 0;
        let mut root = None;
        let mut root_count = 0;
        let mut symlink = false;
        'packages: for (path, &link) in self
            .packages
            .range(work.to_owned()..)
            .take_while(|(p, _)| p.starts_with(work))
        {
            if !self.visible(path, work) {
                continue;
            }
            for dir in parents(path, work) {
                if super::skip_source_directory(dir)
                    .map_err(|e| format!("{}: {e}", dir.display()))?
                {
                    continue 'packages;
                }
            }
            n += 1;
            symlink |= link;
            if path.parent() == Some(work) {
                root_count += 1;
                if !link && root.is_none() {
                    root = Some(path.clone());
                }
            }
        }
        let name = root
            .as_ref()
            .map(|path| {
                path.file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.strip_suffix(".pkg.kio"))
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .ok_or("invalid package filename")
            })
            .transpose()?;
        let shape = match (n, symlink, name) {
            (0, _, _) => Shape::Missing,
            (1, true, _) => Shape::Symlink,
            (1, false, None) => Shape::Nested,
            (1, false, Some(name)) => Shape::Exact(name),
            (_, _, name) => Shape::Multiple {
                root: name.filter(|_| root_count == 1),
            },
        };
        Ok((shape, root))
    }

    pub(super) fn package(
        &self,
        dir: &Path,
        mode: Mode,
        status: u8,
    ) -> Result<(Shape, Targets), String> {
        let (shape, manifest) = self.shape(&dir.join("workdir"))?;
        if mode == Mode::Arguments && !matches!(shape, Shape::Exact(_)) {
            return Err(format!(
                "run.args needs one regular top-level package, found {shape:?}"
            ));
        }
        let marker = |name: &str| metadata(&dir.join(name)).map(|m| m.is_some_and(|v| v.is_file()));
        if mode == Mode::ComparePrime && (marker("NO_BUILD_BLOCK")? || manifest.is_none()) {
            return Err("COMPARE_KIO_PRIME requires a declared target".into());
        }
        let unknown = marker("UNKNOWN_BUILD_TARGET")?;
        if unknown && (!matches!(mode, Mode::HostScript | Mode::CompilerScript) || status != 40) {
            return Err("UNKNOWN_BUILD_TARGET requires run.sh and expected.exit 40".into());
        }
        if !unknown && (manifest.is_none() || marker("NO_BUILD_BLOCK")?) {
            return Ok((shape, Targets::Any));
        }
        let source = manifest
            .as_deref()
            .map(read)
            .transpose()?
            .unwrap_or_default();
        let targets: Vec<_> = source
            .lines()
            .filter_map(target)
            .map(|header| header.backend.to_owned())
            .collect();
        if targets.is_empty() && mode == Mode::ComparePrime {
            return Err("COMPARE_KIO_PRIME requires a declared target".into());
        }
        if targets.is_empty() && !mode.frontend() {
            return Err("missing build targets, expected a build block or NO_BUILD_BLOCK".into());
        }
        Ok((
            shape,
            if unknown && !targets.is_empty() {
                Targets::Any
            } else {
                Targets::Named(targets)
            },
        ))
    }
}
