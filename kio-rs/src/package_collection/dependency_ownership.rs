use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::ast::SourceOrigin;
use crate::error::Error;
use crate::pass::resolve::LocatedError;
use crate::path_comparison::{
    self, ClaimPlacement, DirectoryClaims, EntryComparison, LinkEntries, PathUse,
};
use crate::path_display::DisplayPath;
use crate::span::Span;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    Preview,
    Remap { dry_run: bool },
    Fetch,
    Update,
    Clean { dry_run: bool },
}

pub(crate) struct Ownership {
    inputs: BTreeMap<PathBuf, PathBuf>,
    ancestor_inputs: BTreeMap<PathBuf, PathBuf>,
    access_links: BTreeMap<PathBuf, PathBuf>,
    pub(crate) portability: BTreeSet<String>,
    pub(crate) notices: BTreeSet<String>,
}

impl Ownership {
    pub(super) fn check(
        parsed: &super::ParsedPackage,
        inputs: &[PathBuf],
        selected: Option<&BTreeSet<String>>,
        operation: Operation,
    ) -> Result<Self, LocatedError> {
        let root = &parsed.root_dir;
        let outputs: BTreeMap<_, _> = parsed
            .dep_files
            .iter()
            .filter(|(_, dependency)| selected.is_none_or(|names| names.contains(&dependency.name)))
            .flat_map(|(declaration, dependency)| {
                [crate::file_kind::ORIGINALS, crate::file_kind::REMAPPED]
                    .into_iter()
                    .filter(move |base| {
                        !matches!(operation, Operation::Remap { .. })
                            || *base != crate::file_kind::ORIGINALS
                    })
                    .map(move |base| (root.join(base).join(&dependency.name), declaration))
            })
            .collect();
        let mut listings = BTreeMap::new();
        if let Some(&declaration) = outputs.values().next() {
            // Every command uses the same storage parents, including remap
            // which reads one tree and writes the other. A manifest in any
            // of these parents would hide the selected dependency.
            for base in [
                "deps",
                crate::file_kind::ORIGINALS,
                crate::file_kind::REMAPPED,
            ] {
                let dir = root.join(base);
                path_comparison::check_output_entry(root, &dir, &mut listings)
                    .and_then(|()| check_storage_parent(&dir))
                    .map_err(|e| ownership_error(declaration, e.to_string()))?;
            }
        }
        let mut files = inputs.to_vec();
        // A shared checkout must survive cleanup and pruning even when the
        // selected dependency comes from a local path.
        files.extend(crate::git_dep::store::existing_root());
        if let Some(entry) = &parsed.package_file
            && let Some(docs) = entry
                .package_file
                .build
                .as_ref()
                .and_then(|b| b.docs.as_ref())
        {
            files.extend(
                crate::output_layout::Layout::documentation_inputs(root, docs)
                    .map_err(|message| ownership_error(&entry.file_path, message))?,
            );
        }
        let mut source_roots = BTreeSet::new();
        for (declaration, dependency) in &parsed.dep_files {
            if let SourceOrigin::Git(_) = &dependency.source.origin {
                // Git opens the pin by native lookup. A walk can miss a
                // differently cased suffix or a link whose target is absent.
                let pin = crate::git_dep::lock_path_for(declaration);
                if !parsed.sources.contains_key(&pin) && pin.is_symlink() {
                    files.push(pin);
                }
            }
            if matches!(operation, Operation::Remap { .. }) {
                // Protect an existing access path, including any links it
                // traverses. Never open the provider or require a checkout.
                if let SourceOrigin::Path { path, .. } = &dependency.source.origin {
                    let access = root.join(path);
                    if access.symlink_metadata().is_ok() {
                        files.push(access);
                    }
                }
                if selected.is_none_or(|names| names.contains(&dependency.name)) {
                    let snapshot = root
                        .join(crate::file_kind::ORIGINALS)
                        .join(&dependency.name);
                    path_comparison::check_output_entry(root, &snapshot, &mut listings)
                        .and_then(|()| path_comparison::check_destination_directory(&snapshot))
                        .map_err(|e| ownership_error(declaration, e.to_string()))?;
                    files.push(snapshot);
                }
                continue;
            }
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
            match path_comparison::lookup_normalized_entry(root, source_root)
                .map_err(|error| ownership_error(declaration, error.to_string()))?
            {
                EntryComparison::Same => {
                    if !matches!(operation, Operation::Clean { .. })
                        && outputs.contains_key(
                            &root.join(crate::file_kind::REMAPPED).join(&dependency.name),
                        )
                    {
                        return Err(ownership_error(
                            declaration,
                            format!(
                                "dependency `{}` refers to the package itself. Choose a different source package",
                                dependency.name,
                            ),
                        ));
                    }
                    // The consumer walk already protects its independent inputs.
                    // Do not count a previous copy as its own source during cleanup.
                    continue;
                }
                EntryComparison::Undetermined => {
                    return Err(ownership_error(
                        declaration,
                        format!(
                            "cannot distinguish dependency source `{}` from the package directory `{}`",
                            DisplayPath(source_root),
                            DisplayPath(root)
                        ),
                    ));
                }
                EntryComparison::Distinct => {}
            }
            if source_roots.insert(source_root.to_owned()) {
                // The ordinary walker respects an ancestor source's nested package boundary.
                files.extend(
                    super::package_input_paths_in(source_root, |_| true)
                        .map_err(|error| ownership_error(declaration, error.to_string()))?,
                );
            }
        }

        let mut inputs = BTreeMap::new();
        let mut access_links = BTreeMap::new();
        let mut ancestor_inputs = BTreeMap::new();
        for path in files {
            // Trace aliases all the way through their targets. A source may
            // require a link or directory absent from either endpoint.
            let (resolved, links) = match fs::canonicalize(&path) {
                Ok(resolved) if resolved == path => (resolved, LinkEntries::default()),
                _ => path_comparison::normalize_with_links(&path, PathUse::Input)
                    .map_err(|error| ownership_error(&path, error.to_string()))?,
            };
            for directory in resolved
                .is_dir()
                .then_some(resolved.as_path())
                .or_else(|| resolved.parent())
                .into_iter()
                .chain(links.required_directories())
            {
                for ancestor in directory.ancestors() {
                    if ancestor_inputs.contains_key(ancestor) {
                        break;
                    }
                    ancestor_inputs.insert(ancestor.to_owned(), path.clone());
                }
            }
            for link in links.through.into_iter().chain(links.terminal) {
                access_links.entry(link).or_insert_with(|| path.clone());
            }
            inputs.insert(path, resolved);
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
        for (output, declaration) in &outputs {
            // The two shared parent directories must be real even for
            // cleanup. Only the final, selected entry may itself be unlinked.
            let required_dir = if matches!(operation, Operation::Clean { .. }) {
                output
                    .parent()
                    .expect("a dependency has a storage directory")
            } else {
                output
            };
            path_comparison::check_output_entry(root, required_dir, &mut listings)
                .and_then(|()| path_comparison::check_destination_directory(required_dir))
                .map_err(|e| ownership_error(declaration, e.to_string()))?;
            guard.check_directory(output, declaration, operation)?;
            if matches!(operation, Operation::Clean { .. })
                && !output.is_symlink()
                && output.is_dir()
            {
                super::visit_dependency_files(output, &mut |_| Ok(()))
                    .map_err(|e| ownership_error(declaration, e.to_string()))?;
            }
        }
        Ok(guard)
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
        let under_output = |path: &Path| path.starts_with(output) || path.starts_with(&normalized);
        if let Some((input, _)) = self
            .inputs
            .iter()
            .find(|(access, resolved)| under_output(access) || under_output(resolved))
        {
            return Err(directory_conflict(declaration, output, input));
        }
        let key = path_comparison::portable_key(&normalized);
        for (link, input) in &self.access_links {
            if terminal_link
                && path_comparison::same_link_entry(output, link).map_err(|error| {
                    ownership_error(
                        declaration,
                        format!(
                            "cannot check access to dependency input `{}`: {error}",
                            DisplayPath(input)
                        ),
                    )
                })?
            {
                return Err(directory_conflict(declaration, output, input));
            }
            if path_comparison::portable_key(link) == key {
                self.portability.insert(portability_notice(output, input));
            }
        }

        let mut uncertain = Vec::new();
        for (ancestor, input) in &self.ancestor_inputs {
            let folded = path_comparison::portable_key(ancestor) == key;
            let relation = if terminal_link {
                // A symlink entry and a resolved directory are distinct.
                EntryComparison::Distinct
            } else {
                path_comparison::lookup_normalized_entry(&normalized, ancestor).map_err(|error| {
                    ownership_error(
                        declaration,
                        format!(
                            "cannot compare materialized directory `{}` with input `{}`: {error}",
                            DisplayPath(output),
                            DisplayPath(input),
                        ),
                    )
                })?
            };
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
            Operation::Preview
                | Operation::Remap { dry_run: true }
                | Operation::Clean { dry_run: true }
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

fn check_storage_parent(dir: &Path) -> io::Result<()> {
    if path_comparison::check_destination_directory(dir)? {
        super::dependency_entries(dir)?;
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
