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

mod generated;
pub(crate) use generated::{Owner, output_entry};

use crate::ast::{BlockFieldValue, BuildBlock, BuildBlockDocs};
use crate::config_fields::{HTML_OUT, MD_OUT};
use crate::path_comparison::{
    ClaimPlacement, DirectoryClaims, logical_path, logical_trees_overlap, normalize, trees_overlap,
};
use crate::path_display::DisplayPath;
use crate::span::Span;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io};

#[derive(Debug)]
struct Tree {
    label: String,
    path: PathBuf,
    input: bool,
    span: Span,
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    logical: bool,
    trees: Vec<Tree>,
    roots: Vec<PathBuf>,
    protected: Vec<(&'static str, PathBuf)>,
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
        label: String,
        path: &Path,
        input: bool,
        span: Span,
    ) -> Result<(), (Span, String)> {
        let path = if self.logical {
            logical_path(path)
        } else {
            normalize(path).map_err(|e| {
                (
                    span,
                    format!("cannot resolve {label} ({}): {e}", DisplayPath(path)),
                )
            })?
        };
        self.trees.push(Tree {
            label,
            path,
            input,
            span,
        });
        Ok(())
    }

    pub fn collect_docs(&mut self, paths: &DocPaths, span: Span) -> Result<(), (Span, String)> {
        self.add("`docs.md_src`".into(), &paths.md_src, true, span)?;
        for (name, path) in paths.outputs() {
            self.add(format!("`{name}`"), path, false, span)?;
        }
        Ok(())
    }

    pub fn collect(&mut self, root: &Path, block: &BuildBlock) -> Result<(), (Span, String)> {
        if !self.logical {
            self.roots.push(root.to_owned());
            if let Some(crate::ast::BuildBlockCache::Path { path, .. }) = &block.cache {
                self.protected.push((
                    "package cache",
                    crate::cache::package_check::resolve_cache_root(root, path),
                ));
            }
        }
        if let Some(docs) = &block.docs {
            if !self.logical {
                self.protected.extend(
                    docs.support
                        .iter()
                        .map(|path| ("documentation support", root.join(path))),
                );
            }
            self.collect_docs(&DocPaths::new(root, docs), docs.span)?;
        }
        for target in &block.targets {
            for entry in &target.entries {
                if entry.key == "out"
                    && let BlockFieldValue::Str(value) = &entry.value
                {
                    self.add(
                        format!("target `{}`", target.name().escape_debug()),
                        &root.join(value),
                        false,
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
            for peer in &self.trees[..i] {
                if !(tree.input && peer.input) && overlap(&tree.path, &peer.path) {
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
    pub label: String,
    pub path: PathBuf,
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
    pub fn protect_package(
        &mut self,
        root: &Path,
        block: Option<&BuildBlock>,
    ) -> Result<(), String> {
        self.roots.push(root.to_owned());
        if let Some(block) = block {
            let mut other = Self::default();
            other.collect(root, block).map_err(|(_, message)| message)?;
            self.protected.extend(other.protected);
            self.protected.extend(
                other
                    .trees
                    .into_iter()
                    .map(|t| ("unselected package", t.path)),
            );
        }
        Ok(())
    }

    fn protect_destinations(&self, outputs: &[Destination]) -> Result<(), String> {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        for root in self.roots.iter().chain([&cwd]) {
            let path = normalize(root)
                .map_err(|e| format!("cannot resolve {}: {e}", DisplayPath(root)))?;
            for out in outputs {
                if crate::path_comparison::tree_contains(&out.path, &path) {
                    return Err(format!(
                        "output for {out} contains package or working directory `{}`",
                        DisplayPath(root)
                    ));
                }
            }
        }
        for (kind, raw) in &self.protected {
            let path = normalize(raw)
                .map_err(|e| format!("cannot resolve {kind} `{}`: {e}", DisplayPath(raw)))?;
            for out in outputs {
                if trees_overlap(&out.path, &path) {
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
    pub fn admit(
        &self,
        outputs: &[Destination],
        inputs: &BTreeMap<PathBuf, PathBuf>,
    ) -> Result<Admission, String> {
        self.protect_destinations(outputs)?;
        let mut admission = Admission::default();
        let mut watched: BTreeSet<&Path> = inputs.keys().map(PathBuf::as_path).collect();
        for (id, output) in outputs.iter().enumerate() {
            match admission.created.ensure(&output.path) {
                Ok(()) => watched.extend(output.path.ancestors()),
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
                    .place(&output.path, id)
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
                let mut dirs = output.path.ancestors();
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
