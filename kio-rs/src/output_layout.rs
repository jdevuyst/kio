//! The package declares whole directory trees. Validate their ownership
//! before selecting outputs, then prove native separation before publication.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Operation {
    #[default]
    Build,
    Compare,
    Clean {
        dry_run: bool,
    },
}

pub(crate) mod doc_inputs;
mod generated;
pub(crate) use generated::{Owner, output_entry};

use crate::ast::{BlockFieldValue, BuildBlock, BuildBlockDocs};
use crate::config_fields::{HTML_OUT, MD_OUT};
use crate::path_comparison::{
    ClaimPlacement, DirectoryClaims, LinkEntries, PathUse, logical_path, logical_trees_overlap,
    normalize_with_links, same_link_entry, tree_contains, trees_overlap,
};
use crate::path_display::DisplayPath;
use crate::span::Span;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Publication and cleanup replace a terminal symlink itself. Its parent
/// determines which tree owns that entry. The referent still participates
/// in the ordinary alias checks, including probes for missing directories.
#[derive(Debug)]
struct Locations {
    resolved: PathBuf,
    links: LinkEntries,
}

impl Locations {
    fn physical(path: &Path, access: PathUse) -> io::Result<Self> {
        let (resolved, links) = normalize_with_links(path, access)?;
        Ok(Self { resolved, links })
    }

    fn paths(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.resolved.as_path()).chain(self.links.terminal.as_deref())
    }

    fn conflicts(&self, other: &Self, compare: fn(&Path, &Path) -> bool) -> bool {
        self.paths().any(|a| other.paths().any(|b| compare(a, b)))
    }

    /// Two siblings may use the same link. A writer must not replace that
    /// entry or remove a directory needed to resolve it.
    fn erases_access(&self, other: &Self) -> Result<bool, String> {
        if let Some(entry) = &self.links.terminal {
            for link in &other.links.through {
                if same_link_entry(entry, link)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        Ok(other
            .links
            .required_directories()
            .any(|dir| tree_contains(&self.resolved, dir)))
    }

    fn same_output(&self, other: &Self) -> Result<bool, String> {
        if self.resolved != other.resolved {
            return Ok(false);
        }
        match (&self.links.terminal, &other.links.terminal) {
            (Some(a), Some(b)) if a != b => same_link_entry(a, b),
            (a, b) => Ok(a == b),
        }
    }
}

#[derive(Debug)]
struct Tree {
    label: String,
    path: PathBuf,
    locations: Locations,
    access: PathUse,
    span: Span,
}

impl Tree {
    fn invalidates(&self, other: &Self) -> Result<bool, (Span, String)> {
        if self.access == PathUse::Input {
            return Ok(false);
        }
        self.locations
            .erases_access(&other.locations)
            .map_err(|message| (self.span, message))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    logical: bool,
    trees: Vec<Tree>,
    sources: BTreeMap<PathBuf, Locations>,
    roots: Vec<PathBuf>,
    input_dirs: BTreeMap<PathBuf, PathBuf>,
    protected: Vec<(&'static str, PathBuf, PathUse)>,
}

pub(crate) struct DocPaths {
    pub md_src: PathBuf,
    pub html_out: Option<PathBuf>,
    pub md_out: Option<PathBuf>,
}

impl DocPaths {
    pub fn new(root: &Path, docs: &BuildBlockDocs) -> Self {
        Self {
            md_src: root.join(&docs.md),
            html_out: HTML_OUT
                .resolve_path(docs.html.as_ref())
                .map(|dir| root.join(dir)),
            md_out: MD_OUT
                .resolve_path(docs.md_out.as_ref())
                .map(|dir| root.join(dir)),
        }
    }

    pub fn outputs(&self) -> impl Iterator<Item = (&'static str, &Path)> {
        [
            (HTML_OUT.name, self.html_out.as_deref()),
            (MD_OUT.name, self.md_out.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, path)| path.map(|path| (name, path)))
    }
}

impl Layout {
    fn add(
        &mut self,
        root: &Path,
        label: String,
        path: &Path,
        access: PathUse,
        span: Span,
    ) -> Result<(), (Span, String)> {
        let locations = if self.logical {
            Locations {
                resolved: logical_path(path),
                links: LinkEntries::default(),
            }
        } else {
            Locations::physical(path, access).map_err(|e| {
                (
                    span,
                    format!("cannot resolve {label} ({}): {e}", DisplayPath(path)),
                )
            })?
        };
        // A nested package cannot authorize a parent to build under its own src/.
        if access == PathUse::Output
            && let Some(source) = self.sources.get(root)
            && locations.conflicts(source, trees_overlap)
        {
            return Err((span, Self::source_conflict(&locations, &label, source)));
        }
        self.trees.push(Tree {
            label,
            path: path.to_owned(),
            locations,
            access,
            span,
        });
        Ok(())
    }

    fn collect_docs(
        &mut self,
        root: &Path,
        paths: &DocPaths,
        span: Span,
        declared: Option<&DocPaths>,
    ) -> Result<(), (Span, String)> {
        self.add(
            root,
            "`docs.md_src`".into(),
            &paths.md_src,
            PathUse::Input,
            span,
        )?;
        for (name, path) in paths.outputs() {
            // The direct renderer can select an already registered format.
            // Even when both resolve to the same entry, protect every
            // link that the selected spelling uses to get there.
            if let Some((_, original)) =
                declared.and_then(|docs| docs.outputs().find(|(field, _)| *field == name))
                && let Some(tree) = self
                    .trees
                    .iter_mut()
                    .find(|t| t.access == PathUse::Output && t.path == original)
            {
                let selected = Locations::physical(path, PathUse::Output).map_err(|e| {
                    (
                        span,
                        format!("cannot resolve {name} ({}): {e}", DisplayPath(path)),
                    )
                })?;
                if tree
                    .locations
                    .same_output(&selected)
                    .map_err(|message| (span, message))?
                {
                    tree.locations.links.through.extend(selected.links.through);
                    tree.locations
                        .links
                        .directories
                        .extend(selected.links.directories);
                    continue;
                }
            }
            self.add(root, format!("`{name}`"), path, PathUse::Output, span)?;
        }
        Ok(())
    }

    #[cfg(feature = "surface")]
    pub fn for_render(
        root: &Path,
        block: Option<&BuildBlock>,
        paths: &DocPaths,
    ) -> Result<Self, String> {
        let mut layout = Self::default();
        if let Some(block) = block {
            layout
                .collect(root, block)
                .map_err(|(_, message)| message)?;
        } else {
            layout
                .reserve_modules(root, Span::new(0, 0))
                .map_err(|(_, message)| message)?;
        }
        let docs = block.and_then(|block| block.docs.as_ref());
        let declared = docs.map(|docs| DocPaths::new(root, docs));
        layout
            .collect_docs(root, paths, Span::new(0, 0), declared.as_ref())
            .and_then(|()| layout.validate())
            .map_err(|(_, message)| message)?;
        layout.protect_package_inputs(root)?;
        for (_, path) in paths.outputs() {
            layout.protect_enclosing_package(path)?;
        }
        use doc_inputs::AssetWalk;
        if let Some((docs, declared)) = docs.zip(declared.as_ref()) {
            let same = declared.md_src == paths.md_src;
            let (source, mode) = if same && paths.html_out.is_some() {
                (paths, AssetWalk::Copy)
            } else {
                (declared, AssetWalk::Protect)
            };
            layout.protect_doc_sources(source, docs.support.iter().map(|p| root.join(p)), mode)?;
            if same {
                return Ok(layout);
            }
        }
        layout.protect_doc_sources(paths, [], AssetWalk::Copy)?;
        Ok(layout)
    }

    /// Inputs outside the declared documentation directories can still
    /// be reached through links or package references in the pages.
    pub(crate) fn documentation_inputs(
        root: &Path,
        docs: &BuildBlockDocs,
    ) -> Result<impl Iterator<Item = PathBuf>, String> {
        let mut layout = Self::default();
        layout.roots.push(root.to_owned());
        layout.protect_declared_docs(root, docs)?;
        Ok(layout.protected.into_iter().map(|(_, path, _)| path))
    }

    pub fn protect_declared_docs(
        &mut self,
        root: &Path,
        docs: &BuildBlockDocs,
    ) -> Result<(), String> {
        self.protect_doc_sources(
            &DocPaths::new(root, docs),
            docs.support.iter().map(|p| root.join(p)),
            doc_inputs::AssetWalk::Protect,
        )
    }

    fn module_trees(root: &Path) -> [(&'static str, PathBuf); 2] {
        [
            ("package sources", root.join(crate::file_kind::SRC)),
            ("dependencies", root.join("deps")),
        ]
    }

    fn reserve_modules(&mut self, root: &Path, span: Span) -> Result<(), (Span, String)> {
        let [(source_label, source), (deps_label, deps)] = Self::module_trees(root);
        if self.logical {
            self.add(root, source_label.into(), &source, PathUse::Input, span)?;
        } else {
            self.roots.push(root.to_owned());
            self.sources.insert(
                root.to_owned(),
                Locations::physical(&source, PathUse::Input).map_err(|e| {
                    (
                        span,
                        format!(
                            "cannot resolve {source_label} ({}): {e}",
                            DisplayPath(&source)
                        ),
                    )
                })?,
            );
            self.protected
                .push((deps_label, deps.clone(), PathUse::Input));
        }
        self.add(root, deps_label.into(), &deps, PathUse::Input, span)
    }

    fn source_conflict(output: &Locations, label: &str, source: &Locations) -> String {
        format!(
            "conflicting output directories: {label} ({}) and package sources ({}) overlap. Use separate directories.",
            DisplayPath(&output.resolved),
            DisplayPath(&source.resolved)
        )
    }

    /// Only source discovery stops at another package. Dependency storage
    /// and other reserved trees always have a single owner.
    fn check_sources(&self, output: &Locations, label: &str) -> Result<(), String> {
        for source in self.sources.values() {
            let conflict = || Self::source_conflict(output, label, source);
            if output.erases_access(source)? {
                return Err(conflict());
            }
            for path in output.paths() {
                if !source.paths().any(|src| trees_overlap(src, path)) {
                    continue;
                }
                if source.links.terminal.is_none()
                    && path.starts_with(&source.resolved)
                    && let Some(root) = source.resolved.parent()
                    && Self::in_nested_package(root, path)?
                {
                    continue;
                }
                return Err(conflict());
            }
        }
        Ok(())
    }

    /// Packages may share caches. Only compare a cache against the input
    /// trees it could write into, even when those trees do not exist yet.
    pub(crate) fn validate_cache(&self, root: &Path, cache: &Path) -> Result<(), String> {
        self.check_cache_owners(Some(root), cache, "package cache")
    }

    /// Shared downloads can be managed from anywhere. Check the package
    /// containing the store even if the command ran in another directory.
    pub(crate) fn validate_downloads(consumer: Option<&Path>, store: &Path) -> Result<(), String> {
        Self::default().check_cache_owners(consumer, store, "Git download cache")
    }

    fn check_cache_owners(
        &self,
        consumer: Option<&Path>,
        store: &Path,
        label: &str,
    ) -> Result<(), String> {
        if let Some(root) = consumer {
            self.separate_cache(root, store, label)?;
        }
        if self.logical {
            return Ok(());
        }
        let physical = crate::path_comparison::normalize(store).map_err(|e| e.to_string())?;
        // Shared stores need search permission on their parents, not
        // permission to list every directory up to the filesystem root.
        for tree in physical.ancestors() {
            let Some(root) = tree.parent() else { break };
            if Some(root) == consumer {
                continue;
            }
            let same =
                |candidate: &Path| tree_contains(candidate, tree) && tree_contains(tree, candidate);
            let [(_, source), (_, dependencies)] = Self::module_trees(root);
            let storage = same(&dependencies);
            if !storage && !same(&source) {
                continue;
            }
            match crate::package_collection::module_layout(root) {
                Ok(crate::file_kind::ModuleLayout::Package) => {
                    // Only src/ admits independent nested packages.
                    if !storage && Self::in_nested_package(root, &physical)? {
                        continue;
                    }
                    self.separate_cache(root, store, label)?;
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "cannot inspect package at {}: {error}",
                        DisplayPath(root)
                    ));
                }
            }
        }
        Ok(())
    }

    /// A nested manifest between this physical package root and a destination
    /// ends the outer source walk. A manifest in the destination itself does
    /// not give a writer permission to replace that package.
    fn in_nested_package(root: &Path, destination: &Path) -> Result<bool, String> {
        let Some(parent) = destination.parent() else {
            return Ok(false);
        };
        let nearest = crate::package_collection::enclosing_package(parent)
            .map_err(|e| format!("cannot inspect package around {}: {e}", DisplayPath(parent)))?;
        Ok(nearest.is_some_and(|dir| dir != root && dir.starts_with(root)))
    }

    fn separate_cache(&self, root: &Path, cache: &Path, owner: &str) -> Result<(), String> {
        for (label, path) in Self::module_trees(root) {
            let overlaps = if self.logical {
                logical_trees_overlap(&logical_path(cache), &logical_path(&path))
            } else {
                let input = |p: &Path| {
                    Locations::physical(p, PathUse::Input)
                        .map_err(|e| format!("cannot resolve `{}`: {e}", DisplayPath(p)))
                };
                input(cache)?.conflicts(&input(&path)?, trees_overlap)
            };
            if overlaps {
                return Err(format!(
                    "{owner} ({}) and {label} ({}) overlap. Use separate directories.",
                    DisplayPath(cache),
                    DisplayPath(&path)
                ));
            }
        }
        Ok(())
    }

    pub fn collect(&mut self, root: &Path, block: &BuildBlock) -> Result<(), (Span, String)> {
        self.reserve_modules(root, block.span)?;
        if let Some(crate::ast::BuildBlockCache::Path { path, span, .. }) = &block.cache {
            let cache = crate::cache::package_check::resolve_cache_root(root, path);
            self.validate_cache(root, &cache)
                .map_err(|message| (*span, message))?;
            if !self.logical {
                self.protected
                    .push(("package cache", cache, PathUse::Input));
            }
        }
        if let Some(docs) = &block.docs {
            // Dependency trees are inputs for a build, but clean dep can
            // remove them. An authored guide or support tree cannot live there.
            let storage = root.join("deps");
            for (label, name) in std::iter::once(("docs.md_src", &docs.md))
                .chain(docs.support.iter().map(|p| ("docs.support", p)))
            {
                let path = root.join(name);
                let inside = if self.logical {
                    logical_path(&path).starts_with(&storage)
                } else {
                    let input = Locations::physical(&path, PathUse::Input).map_err(|e| {
                        (docs.span, format!("cannot resolve {label} `{name}`: {e}"))
                    })?;
                    input
                        .paths()
                        .chain(input.links.required_directories())
                        .any(|p| tree_contains(&storage, p))
                };
                if inside {
                    return Err((
                        docs.span,
                        format!(
                            "`{label}` (`{name}`) is inside dependency storage. Put documentation inputs outside `deps/`."
                        ),
                    ));
                }
            }
            if !self.logical {
                self.protected.extend(
                    docs.support
                        .iter()
                        .map(|path| ("documentation support", root.join(path), PathUse::Input)),
                );
            }
            self.collect_docs(root, &DocPaths::new(root, docs), docs.span, None)?;
        }
        for target in &block.targets {
            for entry in &target.entries {
                if entry.key == "out"
                    && let BlockFieldValue::Str(value) = &entry.value
                {
                    self.add(
                        root,
                        format!("target `{}`", target.name().escape_debug()),
                        &root.join(value),
                        PathUse::Output,
                        entry.span,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), (Span, String)> {
        let overlap = if self.logical {
            logical_trees_overlap
        } else {
            trees_overlap
        };
        for (i, tree) in self.trees.iter().enumerate() {
            if tree.access == PathUse::Output {
                self.check_sources(&tree.locations, &tree.label)
                    .map_err(|message| (tree.span, message))?;
            }
            if tree.invalidates(tree)? {
                return Err((
                    tree.span,
                    format!(
                        "conflicting output directories: {} ({}) would break its own access path.",
                        tree.label,
                        DisplayPath(&tree.path)
                    ),
                ));
            }
            for peer in &self.trees[..i] {
                if tree.access == PathUse::Input && peer.access == PathUse::Input {
                    continue;
                }
                if tree.locations.conflicts(&peer.locations, overlap)
                    || tree.invalidates(peer)?
                    || peer.invalidates(tree)?
                {
                    return Err((
                        tree.span,
                        format!(
                            "conflicting output directories: {} ({}) and {} ({}) overlap. Use separate directories.",
                            peer.label,
                            DisplayPath(&peer.path),
                            tree.label,
                            DisplayPath(&tree.path)
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Only the relationships between a package's declarations matter
    /// in a complete source map. Its internal prefix is private.
    pub fn check_logical(block: &BuildBlock) -> Result<(), (Span, String)> {
        let mut layout = Self {
            logical: true,
            ..Self::default()
        };
        layout.collect(Path::new(""), block)?;
        layout.validate()
    }

    pub fn check(root: &Path, block: &BuildBlock) -> Result<(), (Span, String)> {
        let mut layout = Self::default();
        layout.collect(root, block)?;
        layout.validate()
    }
}

#[derive(Debug)]
pub(crate) struct Destination {
    label: String,
    locations: Locations,
}

impl Destination {
    pub fn new(label: String, path: &Path) -> Result<Self, String> {
        let locations = Locations::physical(path, PathUse::Output)
            .map_err(|e| format!("cannot resolve {label}: {e}"))?;
        Ok(Self { label, locations })
    }
}

impl std::fmt::Display for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Admission {
    pub failures: BTreeMap<usize, String>,
    created: CreatedDirectories,
}

impl Layout {
    /// Retain one witness per directory for both the read-only checks and
    /// the native claims made in selected outputs before publication.
    pub fn protect_input_parents(&mut self, path: &Path, reported: &Path) {
        for ancestor in path.ancestors().skip(1) {
            if self.input_dirs.contains_key(ancestor) {
                break;
            }
            self.input_dirs
                .insert(ancestor.to_owned(), reported.to_owned());
        }
    }

    pub fn protect_input_link(&mut self, path: &Path) {
        self.protected
            .push(("input", path.to_owned(), PathUse::Input));
    }

    /// A selected output can be inside a package outside the workspace.
    /// Inspect its parent, since a generated Kio′ tree can itself contain
    /// a manifest that belongs to the output.
    pub fn protect_enclosing_package(&mut self, output: &Path) -> Result<(), String> {
        let entry = output_entry(output)?;
        let Some(parent) = entry.parent() else {
            return Ok(());
        };
        let parent = crate::path_comparison::normalize(parent).map_err(|e| e.to_string())?;
        let Some(root) = crate::package_collection::enclosing_package(&parent)
            .map_err(|e| format!("cannot inspect package above {}: {e}", DisplayPath(output)))?
        else {
            return Ok(());
        };
        // Direct rendering may register a package through an alias. Keep that
        // access path protected, but do not reserve its own output twice.
        let identity = crate::path_comparison::file_identity(&root);
        if !self.roots.iter().any(|known| {
            known == &root
                || identity.as_ref().is_some_and(|id| {
                    crate::path_comparison::file_identity(known).as_ref() == Some(id)
                })
        }) {
            self.protect_package_inputs(&root)?;
            let (_, block) = crate::cmd::cache::load_build_block(&root).map_err(|_| {
                format!("cannot determine which paths belong to the package at {}. Check its package file before writing to {}", DisplayPath(&root), DisplayPath(output))
            })?;
            self.protect_package(&root, block.as_ref())?;
        }
        Ok(())
    }

    pub fn protect_package_inputs(&mut self, root: &Path) -> Result<(), String> {
        let files =
            crate::package_collection::package_input_paths_in(root, |_| true).map_err(|e| {
                format!(
                    "cannot inspect package inputs in {}: {e}",
                    DisplayPath(root)
                )
            })?;
        for file in files {
            if file.parent() == Some(root)
                || doc_inputs::is_module(&file)
                || file
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(crate::file_kind::is_package_file)
            {
                self.protect_input_parents(&file, &file);
                if file.is_symlink() {
                    self.protect_input_link(&file);
                }
            }
        }
        Ok(())
    }

    pub fn protect_package(
        &mut self,
        root: &Path,
        block: Option<&BuildBlock>,
    ) -> Result<(), String> {
        self.roots.push(root.to_owned());
        let mut other = Self::default();
        if let Some(block) = block {
            if let Some(docs) = &block.docs {
                self.protect_declared_docs(root, docs)?;
            }
            other.collect(root, block).map_err(|(_, message)| message)?;
        } else {
            other
                .reserve_modules(root, Span::new(0, 0))
                .map_err(|(_, message)| message)?;
        }
        self.sources.extend(other.sources);
        self.protected.extend(other.protected);
        self.protected.extend(
            other
                .trees
                .into_iter()
                .map(|t| ("unselected package", t.path, t.access)),
        );
        Ok(())
    }

    fn protect_destinations(&self, outputs: &[Destination]) -> Result<(), String> {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        for root in self.roots.iter().chain([&cwd]) {
            let paths = Locations::physical(root, PathUse::Input)
                .map_err(|e| format!("cannot resolve {}: {e}", DisplayPath(root)))?;
            for out in outputs {
                if out.locations.conflicts(&paths, tree_contains)
                    || out.locations.erases_access(&paths)?
                {
                    return Err(format!(
                        "output for {out} contains package or working directory `{}`",
                        DisplayPath(root)
                    ));
                }
            }
        }
        for out in outputs {
            for path in out.locations.paths() {
                if let Some(input) = self.input_dirs.get(path) {
                    return Err(format!(
                        "output for {out} contains input `{}`",
                        DisplayPath(input)
                    ));
                }
            }
            self.check_sources(&out.locations, &out.label)?;
        }
        let downloads = crate::git_dep::store::existing_root()
            .map(|dir| ("Git download cache", dir, PathUse::Input));
        for (kind, raw, access) in self.protected.iter().chain(&downloads) {
            let paths = Locations::physical(raw, *access)
                .map_err(|e| format!("cannot resolve {kind} `{}`: {e}", DisplayPath(raw)))?;
            for out in outputs {
                if out.locations.conflicts(&paths, trees_overlap)
                    || out.locations.erases_access(&paths)?
                {
                    return Err(format!(
                        "output for {out} overlaps {kind} `{}`",
                        DisplayPath(raw)
                    ));
                }
            }
        }
        Ok(())
    }

    /// Claims go only in directories that this command will populate. Never
    /// create an unselected output or a source just to compare its identity.
    pub fn admit(&self, outputs: &[Destination]) -> Result<Admission, String> {
        self.protect_destinations(outputs)?;
        let inputs = &self.input_dirs;
        let mut admission = Admission::default();
        let mut watched: BTreeSet<&Path> = inputs.keys().map(PathBuf::as_path).collect();
        for (id, output) in outputs.iter().enumerate() {
            match admission.created.ensure(&output.locations.resolved) {
                Ok(()) => watched.extend(output.locations.resolved.ancestors()),
                Err(error) => {
                    admission.failures.insert(
                        id,
                        format!("cannot prepare output directory for {output}: {error}"),
                    );
                }
            }
        }
        // A previously missing spelling can now have an identity, including
        // an alias of a declared but unselected output.
        self.validate().map_err(|(_, message)| message)?;
        self.protect_destinations(outputs)?;
        let mut claims = DirectoryClaims::new(&watched, outputs.len())?;
        let checked = (|| {
            for (id, output) in outputs.iter().enumerate() {
                if admission.failures.contains_key(&id) {
                    continue;
                }
                match claims
                    .place(&output.locations.resolved, id)
                    .map_err(|error| format!("{output}: {error}"))?
                {
                    ClaimPlacement::Placed => {}
                    ClaimPlacement::Occupied(peer) => {
                        return Err(format!(
                            "conflicting output directories: {output} and {} overlap. Use separate directories.",
                            outputs[peer]
                        ));
                    }
                    ClaimPlacement::Unavailable(error) => {
                        admission.failures.insert(
                            id,
                            format!("cannot create output claim for {output}: {error}"),
                        );
                    }
                }
            }
            for (dir, input) in inputs {
                if let Some(peer) = claims.owner(dir)? {
                    return Err(format!(
                        "output directory for {} contains input `{}`",
                        outputs[peer],
                        DisplayPath(input)
                    ));
                }
            }
            for (id, output) in outputs.iter().enumerate() {
                let failed = admission.failures.contains_key(&id);
                let mut dirs = output.locations.resolved.ancestors();
                if !failed {
                    // This target just placed its own claim at the root.
                    dirs.next();
                }
                for dir in dirs {
                    match claims.owner(dir) {
                        Ok(Some(peer)) if peer != id => {
                            return Err(format!(
                                "conflicting output directories: {output} and {} overlap. Use separate directories.",
                                outputs[peer]
                            ));
                        }
                        // A failed target reports its own I/O error at dispatch.
                        // A higher, accessible ancestor can still prove an overlap.
                        Err(error) if !failed => return Err(error),
                        _ => (),
                    }
                }
            }
            Ok(())
        })();
        claims
            .clear()
            .map_err(|error| format!("cannot remove temporary output claim: {error}"))?;
        checked?;
        Ok(admission)
    }
}

/// Keep freshly materialized entries in place through publication. Unbuilt
/// empty destinations are removed in child-first order when the build ends.
#[derive(Debug, Default)]
struct CreatedDirectories(Vec<PathBuf>);

impl CreatedDirectories {
    fn ensure(&mut self, path: &Path) -> io::Result<()> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => return Ok(()),
            Ok(_) => {
                return Err(io::Error::other(
                    "the destination exists and is not a directory",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        if let Some(parent) = path.parent() {
            self.ensure(parent)?;
        }
        match fs::create_dir(path) {
            Ok(()) => {
                self.0.push(path.to_owned());
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
            Err(error) => Err(error),
        }
    }
}

impl Drop for CreatedDirectories {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
}

#[test]
fn cache_roots_protect_neighbouring_packages() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    let other = tmp.path().join("other");
    fs::create_dir(&app).unwrap();
    fs::create_dir_all(other.join("src")).unwrap();
    fs::write(app.join("app.pkg.kio"), "pkg app;").unwrap();
    fs::write(other.join("other.pkg.kio"), "pkg other;").unwrap();
    let layout = Layout::default();
    let logical = Layout {
        logical: true,
        ..Layout::default()
    };
    for tree in ["src", "deps/orig/money"] {
        let cache = app.join("../other").join(tree).join("cache");
        logical.validate_cache(&app, &cache).unwrap();
        let error = layout.validate_cache(&app, &cache).unwrap_err();
        assert!(
            error.contains("package cache") && error.contains("other"),
            "{error}"
        );
        assert!(!cache.exists());
    }
    let alias = other.join("SRC/cache");
    assert_eq!(
        layout.validate_cache(&app, &alias).is_err(),
        other.join("SRC").is_dir()
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(other.join("src"), app.join("alias")).unwrap();
        assert!(
            layout
                .validate_cache(&app, &app.join("alias/cache"))
                .is_err()
        );
    }
    layout.validate_cache(&app, &other.join("cache")).unwrap();
}

#[test]
fn cache_roots_respect_nested_source_package_boundaries() {
    let tmp = tempfile::tempdir().unwrap();
    let outer = tmp.path();
    let nested = outer.join("src/vendor/lib");
    fs::create_dir_all(&nested).unwrap();
    fs::write(outer.join("outer.pkg.kio"), "pkg outer;").unwrap();
    let manifest = nested.join("lib.pkg.kio");
    fs::write(&manifest, "pkg lib;").unwrap();
    let cache = nested.join(".downloads/git-deps");
    Layout::validate_downloads(None, &cache).unwrap();
    Layout::validate_downloads(Some(&nested), &cache).unwrap();
    let layout = Layout::default();
    layout.validate_cache(&nested, &cache).unwrap();
    for tree in ["src", "deps"] {
        let reserved = nested.join(tree).join("cache");
        assert!(Layout::validate_downloads(None, &reserved).is_err());
        assert!(layout.validate_cache(&nested, &reserved).is_err());
    }
    fs::remove_file(manifest).unwrap();
    assert!(Layout::validate_downloads(None, &cache).is_err());
    assert!(!cache.exists());
}

#[cfg(all(test, unix))]
#[test]
fn a_link_comparison_error_preserves_the_filesystem_diagnostic() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let output = root.join("output");
    let via = root.join("via");
    fs::create_dir_all(root.join("outside/sub")).unwrap();
    symlink("outside/sub", &output).unwrap();
    symlink("outside/sub", &via).unwrap();
    let mut layout = Layout::default();
    let span = Span::new(0, 0);
    layout
        .add(root, "site".into(), &output, PathUse::Output, span)
        .unwrap();
    layout
        .add(
            root,
            "guide".into(),
            &via.join("../guide"),
            PathUse::Input,
            span,
        )
        .unwrap();
    layout.validate().unwrap();

    // Fail the lookup after collecting the paths, without a concurrent writer.
    fs::remove_file(&via).unwrap();
    let cause = fs::read_link(&via).unwrap_err().to_string();
    let (_, error) = layout.validate().unwrap_err();
    assert!(
        error.contains("cannot compare") && error.contains(&cause),
        "{error}"
    );
}
