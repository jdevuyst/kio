use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::ast::{DependencyFile, SourceOrigin, Surface};
use crate::error::Error;
use crate::pass::resolve::LocatedError;
use crate::path_comparison::{self, ClaimPlacement, DirectoryClaims, EntryComparison};
use crate::path_display::DisplayPath;
use crate::span::Span;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    Preview,
    Materialize,
    Clean { dry_run: bool },
}

pub(crate) struct Ownership {
    inputs: BTreeSet<PathBuf>,
    ancestor_inputs: BTreeMap<PathBuf, PathBuf>,
    access_links: BTreeMap<PathBuf, PathBuf>,
    pub(crate) portability: BTreeSet<String>,
    pub(crate) notices: BTreeSet<String>,
}

impl Ownership {
    pub(crate) fn check<'a>(
        root: &Path,
        declared: impl IntoIterator<Item = (&'a Path, &'a DependencyFile<Surface>)>,
        selected: Option<&BTreeSet<String>>,
        operation: Operation,
    ) -> Result<Self, LocatedError> {
        let root = super::canonicalize(root).map_err(|error| {
            ownership_error(root, format!("cannot resolve the package root: {error}"))
        })?;
        let declarations: Vec<_> = declared.into_iter().collect();
        let outputs: BTreeMap<_, _> = declarations
            .iter()
            .filter(|(_, dependency)| selected.is_none_or(|names| names.contains(&dependency.name)))
            .map(|(declaration, dependency)| (root.join(&dependency.name), *declaration))
            .collect();
        let mut files = Vec::new();
        let mut source_roots = BTreeSet::new();
        for (declaration, dependency) in &declarations {
            let SourceOrigin::Path { path, .. } = &dependency.source.origin else {
                continue;
            };
            let access = root.join(path);
            let resolved = match super::canonicalize(&access) {
                Ok(resolved) => resolved,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    continue;
                }
                Err(error) => {
                    return Err(ownership_error(
                        declaration,
                        format!(
                            "cannot inspect dependency source `{}`: {error}",
                            DisplayPath(&access),
                        ),
                    ));
                }
            };
            if !resolved.is_file()
                || !resolved
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(crate::file_kind::is_package_file)
            {
                continue;
            }
            files.push(access);
            files.push(resolved.clone());
            let source_root = resolved.parent().expect("the source manifest has a parent");
            if source_roots.insert(source_root.to_owned()) {
                // The ordinary walker respects an ancestor source's nested package boundary.
                super::collect_kio_files(source_root, source_root, &mut files)
                    .map_err(super::WalkError::into_located)?;
            }
        }

        let mut inputs = BTreeSet::new();
        for path in files {
            inputs.extend(fs::canonicalize(&path).ok());
            inputs.insert(path);
        }
        let mut input_ancestors = BTreeMap::new();
        for path in &inputs {
            for ancestor in path.ancestors().skip(1) {
                input_ancestors.entry(ancestor).or_insert(path);
            }
        }
        let mut access_links = BTreeMap::new();
        let mut ancestor_inputs = BTreeMap::new();
        for (ancestor, input) in input_ancestors {
            if ancestor.is_symlink() {
                access_links.insert(ancestor.to_owned(), input.clone());
            }
            let ancestor = path_comparison::normalize(ancestor)
                .map_err(|error| ownership_error(input, error.to_string()))?;
            ancestor_inputs
                .entry(ancestor)
                .or_insert_with(|| input.clone());
        }
        let mut guard = Self {
            inputs,
            ancestor_inputs,
            access_links,
            portability: BTreeSet::new(),
            notices: BTreeSet::new(),
        };
        if guard.inputs.is_empty() {
            return Ok(guard);
        }
        for (output, declaration) in outputs {
            guard.check_output(&output, declaration, operation)?;
        }
        Ok(guard)
    }

    fn check_output(
        &mut self,
        output: &Path,
        declaration: &Path,
        operation: Operation,
    ) -> Result<(), LocatedError> {
        let mut directories = vec![output.to_owned()];
        if !matches!(operation, Operation::Clean { .. }) && output.is_dir() {
            collect_directory_aliases(output, &mut directories, &mut BTreeSet::new()).map_err(
                |error| {
                    ownership_error(
                        declaration,
                        format!(
                            "cannot inspect materialized directory `{}`: {error}",
                            DisplayPath(output),
                        ),
                    )
                },
            )?;
        }
        for directory in directories {
            self.check_directory(&directory, declaration, operation)?;
        }
        Ok(())
    }

    fn check_directory(
        &mut self,
        output: &Path,
        declaration: &Path,
        operation: Operation,
    ) -> Result<(), LocatedError> {
        let terminal_link = matches!(operation, Operation::Clean { .. }) && output.is_symlink();
        let normalized = if terminal_link {
            // Cleaning a terminal link deletes the access entry, not its referent.
            output.to_owned()
        } else {
            path_comparison::normalize(output).map_err(|error| {
                ownership_error(
                    declaration,
                    format!(
                        "cannot resolve materialized directory `{}`: {error}",
                        DisplayPath(output),
                    ),
                )
            })?
        };
        if let Some(input) = self
            .inputs
            .iter()
            .find(|input| input.starts_with(output) || input.starts_with(&normalized))
        {
            return Err(directory_conflict(declaration, output, input));
        }
        if terminal_link {
            for (link, input) in &self.access_links {
                match path_comparison::lookup_link_entry(output, link)
                    .map_err(|error| ownership_error(declaration, error.to_string()))?
                {
                    EntryComparison::Same => {
                        return Err(directory_conflict(declaration, output, input));
                    }
                    EntryComparison::Distinct => {}
                    EntryComparison::Undetermined => {
                        self.notices.insert(format!(
                            "could not determine whether cleaning `{}` affects access to dependency input `{}`",
                            DisplayPath(output), DisplayPath(input),
                        ));
                    }
                }
            }
            return Ok(());
        }

        let key = path_comparison::portable_key(&normalized);
        let mut uncertain = Vec::new();
        for (ancestor, input) in &self.ancestor_inputs {
            let folded = path_comparison::portable_key(ancestor) == key;
            let relation = path_comparison::lookup_normalized_entry(&normalized, ancestor)
                .map_err(|error| {
                    ownership_error(
                        declaration,
                        format!(
                            "cannot compare materialized directory `{}` with input `{}`: {error}",
                            DisplayPath(output),
                            DisplayPath(input),
                        ),
                    )
                })?;
            match relation {
                EntryComparison::Same => {
                    return Err(directory_conflict(declaration, output, input));
                }
                EntryComparison::Distinct if folded => {
                    self.portability.insert(portability_notice(output, input));
                }
                EntryComparison::Undetermined => uncertain.push((ancestor, input, folded)),
                EntryComparison::Distinct => {}
            }
        }
        if uncertain.is_empty() {
            return Ok(());
        }
        if matches!(
            operation,
            Operation::Preview | Operation::Clean { dry_run: true }
        ) {
            for (_, input, _) in uncertain {
                self.notices.insert(format!(
                    "whether materialized directory `{}` contains dependency input `{}` will be checked when applying",
                    DisplayPath(output), DisplayPath(input),
                ));
            }
            return Ok(());
        }

        let watched = self
            .ancestor_inputs
            .keys()
            .map(PathBuf::as_path)
            .chain(normalized.ancestors())
            .collect();
        let mut claims = DirectoryClaims::new(&watched, 1)
            .map_err(|error| ownership_error(declaration, error))?;
        let comparison = (|| {
            match claims
                .place(&normalized, 0)
                .map_err(|error| ownership_error(declaration, error))?
            {
                ClaimPlacement::Placed => {}
                ClaimPlacement::Occupied(_) => {
                    return Err(ownership_error(
                        declaration,
                        format!(
                            "materialized directory `{}` changed during admission",
                            DisplayPath(output)
                        ),
                    ));
                }
                ClaimPlacement::Unavailable(error) => {
                    return Err(ownership_error(
                        declaration,
                        format!(
                            "cannot check materialized directory `{}`: {error}",
                            DisplayPath(output)
                        ),
                    ));
                }
            }
            for (ancestor, input, folded) in uncertain {
                if claims
                    .owner(ancestor)
                    .map_err(|error| ownership_error(declaration, error))?
                    .is_some()
                {
                    return Err(directory_conflict(declaration, output, input));
                }
                if folded {
                    self.portability.insert(portability_notice(output, input));
                }
            }
            Ok(())
        })();
        claims.clear().map_err(|error| {
            ownership_error(
                declaration,
                format!("cannot remove the temporary materialization check: {error}"),
            )
        })?;
        comparison
    }
}

fn collect_directory_aliases(
    dir: &Path,
    aliases: &mut Vec<PathBuf>,
    visited: &mut BTreeSet<PathBuf>,
) -> io::Result<()> {
    if !visited.insert(fs::canonicalize(dir)?) {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_directory_aliases(&path, aliases, visited)?;
        } else if kind.is_symlink() && path.is_dir() {
            aliases.push(path.clone());
            collect_directory_aliases(&path, aliases, visited)?;
        }
    }
    Ok(())
}

fn ownership_error(declaration: &Path, message: String) -> LocatedError {
    LocatedError {
        file_path: declaration.to_path_buf(),
        error: Error::dep(Span::new(0, 0), message),
    }
}

fn directory_conflict(declaration: &Path, output: &Path, input: &Path) -> LocatedError {
    ownership_error(
        declaration,
        format!(
            "materialized directory `{}` contains dependency input `{}`",
            DisplayPath(output),
            DisplayPath(input),
        ),
    )
}

fn portability_notice(output: &Path, input: &Path) -> String {
    format!(
        "materialized directory `{}` could contain dependency input `{}` on another filesystem",
        DisplayPath(output),
        DisplayPath(input),
    )
}
