//! Local package collection and package-boundary views.
//!
//! The package boundary is declared by `<name>.pkg.kio` and explicit
//! bridge blocks. Checking and building use only checked-in local
//! source.

#![allow(clippy::result_large_err)] // walker errors carry diagnostic context

#[cfg(feature = "cli")]
use crate::ast::TypeParam;
use crate::ast::{
    Item, Module, OpPart, OperatorDispatchKey, Phase, Prime, Surface, Type, VariadicSpec,
};
use crate::error::Error;
use crate::pass::resolve::{LocatedError, Package, PackageFileEntry};
use crate::path_display::DisplayPath;
use crate::span::Span;
#[cfg(all(feature = "cli", feature = "parallel"))]
use rayon::prelude::*;
#[cfg(feature = "cli")]
use std::collections::BTreeSet;
use std::collections::{BTreeMap, HashMap};
#[cfg(feature = "cli")]
use std::ffi::OsStr;
#[cfg(feature = "cli")]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(feature = "cli")]
pub(crate) mod dependency_ownership;
#[cfg(all(feature = "cli", feature = "surface"))]
mod retype_labels;

#[cfg(all(test, feature = "cli"))]
mod build_input_tests;

#[cfg(all(test, feature = "cli"))]
#[derive(Default)]
struct BuildInputWork {
    inventories: usize,
    manifest_parses: usize,
    reads: Vec<PathBuf>,
}

#[cfg(all(test, feature = "cli"))]
thread_local! {
    static BUILD_INPUT_WORK: std::cell::RefCell<Option<BuildInputWork>> = const { std::cell::RefCell::new(None) };
}

#[cfg(feature = "cli")]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceOverlay {
    files: BTreeMap<PathBuf, String>,
    complete_root: Option<PathBuf>,
    closed: bool,
}

#[cfg(all(test, feature = "cli"))]
thread_local! {
    static IMPORT_GRAMMAR_DENIED_READS: std::cell::RefCell<Option<(BTreeSet<PathBuf>, Vec<PathBuf>)>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, feature = "cli"))]
fn import_grammar_observe_source_read(path: &Path) -> io::Result<()> {
    IMPORT_GRAMMAR_DENIED_READS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some((denied, attempts)) = slot.as_mut()
            && denied.contains(path)
        {
            attempts.push(path.to_path_buf());
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "provider read denied",
            ));
        }
        Ok(())
    })
}

#[cfg(all(test, feature = "cli"))]
pub(crate) fn import_grammar_with_denied_reads<R>(
    paths: impl IntoIterator<Item = PathBuf>,
    f: impl FnOnce() -> R,
) -> (R, Vec<PathBuf>) {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            IMPORT_GRAMMAR_DENIED_READS.with(|slot| {
                slot.borrow_mut().take();
            });
        }
    }
    IMPORT_GRAMMAR_DENIED_READS.with(|slot| {
        assert!(slot.borrow().is_none(), "provider observers cannot nest");
        *slot.borrow_mut() = Some((paths.into_iter().collect(), Vec::new()));
    });
    let _clear = Clear;
    let result = f();
    let attempts = IMPORT_GRAMMAR_DENIED_READS
        .with(|slot| slot.borrow().as_ref().expect("observer active").1.clone());
    (result, attempts)
}

#[cfg(feature = "cli")]
impl SourceOverlay {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn complete(root: PathBuf, files: BTreeMap<PathBuf, String>) -> Self {
        Self {
            files,
            complete_root: Some(root),
            closed: false,
        }
    }

    #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
    pub(crate) fn closed(root: PathBuf, files: BTreeMap<PathBuf, String>) -> Self {
        Self {
            closed: true,
            ..Self::complete(root, files)
        }
    }

    pub fn insert(&mut self, canonical_path: PathBuf, text: String) {
        self.files.insert(canonical_path, text);
    }

    pub fn get(&self, path: &Path) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    pub fn read(&self, path: &Path) -> io::Result<String> {
        #[cfg(all(test, feature = "cli"))]
        BUILD_INPUT_WORK.with_borrow_mut(|work| {
            if let Some(work) = work {
                work.reads.push(path.to_path_buf());
            }
        });
        #[cfg(all(test, feature = "cli"))]
        import_grammar_observe_source_read(path)?;
        if let Some(s) = self.files.get(path) {
            Ok(s.clone())
        } else if self.closed || self.path_is_under_complete_root(path) {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("source overlay has no entry for {}", path.display()),
            ))
        } else {
            fs::read_to_string(path)
        }
    }

    pub fn complete_root_for(&self, cwd: &Path) -> Option<PathBuf> {
        self.is_complete_for(cwd).then(|| cwd.to_owned())
    }

    pub fn is_complete_for(&self, root: &Path) -> bool {
        self.complete_root
            .as_deref()
            .is_some_and(|base| base == root || (self.closed && root.starts_with(base)))
    }

    fn path_is_under_complete_root(&self, path: &Path) -> bool {
        self.complete_root
            .as_ref()
            .is_some_and(|root| path.starts_with(root))
    }

    /// All files in this tree, including entries in nested packages.
    #[cfg(feature = "repl-core")]
    pub(crate) fn paths_under(&self, root: &Path) -> impl Iterator<Item = &Path> {
        self.files
            .keys()
            .filter(move |path| path.starts_with(root))
            .map(PathBuf::as_path)
    }

    pub fn kio_files_under(&self, root: &Path) -> Vec<PathBuf> {
        // A closed workspace may contain several separate packages. Just
        // like the disk walker, select this package's paths without reading
        // bodies underneath another package's manifest.
        let mut roots = BTreeSet::new();
        let mut names = Vec::new();
        for path in self.files.keys() {
            let (Some(parent), Some(name)) =
                (path.parent(), path.file_name().and_then(|n| n.to_str()))
            else {
                continue;
            };
            if parent == root {
                names.push(name);
            } else if parent.starts_with(root) && crate::file_kind::is_package_file(name) {
                roots.insert(parent);
            }
        }
        let sources = crate::file_kind::PackageSources::from_root_files(names);
        let mut files: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|path| {
                path.strip_prefix(root)
                    .is_ok_and(|relative| sources.includes(relative))
                    && !path
                        .ancestors()
                        .skip(1)
                        .take_while(|parent| *parent != root)
                        .any(|parent| roots.contains(parent))
            })
            .cloned()
            .collect();
        files.sort();
        files
    }
}

/// Parser identity for one ordinary on-disk module file.
///
/// The selected lexical file path and its declared module path determine the
/// source root. Validation and cache identity do not depend on provider files.
#[cfg(feature = "cli")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModuleFileParserContext {
    source_path: PathBuf,
    source_root: PathBuf,
}

#[cfg(feature = "cli")]
impl ModuleFileParserContext {
    pub(crate) fn from_module(
        source_path: &Path,
        module: &crate::ast::Module<crate::ast::Surface>,
    ) -> Result<Self, Error> {
        Self::from_module_path(source_path, &module.path)
    }

    pub(crate) fn from_module_path(
        source_path: &Path,
        module_path: &crate::ast::ModulePath,
    ) -> Result<Self, Error> {
        if !source_path.is_absolute() {
            return Err(Error::parse(
                module_path.span,
                format!(
                    "selected module path `{}` is not absolute",
                    source_path.display()
                ),
            ));
        }
        let source_root = source_root_from_module_path(source_path, module_path)?;
        Ok(Self {
            source_path: source_path.to_path_buf(),
            source_root,
        })
    }
}

#[cfg(feature = "cli")]
pub(crate) fn source_root_from_module_path(
    source_path: &Path,
    module_path: &crate::ast::ModulePath,
) -> Result<PathBuf, Error> {
    let Some((last, parents)) = module_path.segments.split_last() else {
        return Err(Error::parse(
            module_path.span,
            "a module declaration must contain at least one path segment".to_owned(),
        ));
    };

    let stem_matches = source_path.extension() == Some(OsStr::new("kio"))
        && source_path.file_stem() == Some(OsStr::new(last.name.as_str()));
    let mut root = source_path.parent();
    let parents_match = parents.iter().rev().all(|segment| {
        let Some(current) = root else {
            return false;
        };
        if current.file_name() != Some(OsStr::new(segment.name.as_str())) {
            return false;
        }
        root = current.parent();
        true
    });
    if stem_matches && parents_match {
        return Ok(root.unwrap_or_else(|| Path::new("")).to_path_buf());
    }

    let declared = module_path
        .segments
        .iter()
        .map(|segment| segment.name.as_str())
        .collect::<Vec<_>>()
        .join("/");
    Err(Error::parse(
        module_path.span,
        format!(
            "module declaration `{declared}` does not match the selected file path `{}`; the path must end in `{declared}.kio`",
            source_path.display()
        ),
    ))
}

#[cfg(feature = "lsp")]
pub(crate) fn canonicalize_with_missing_suffix(path: &Path) -> Option<PathBuf> {
    let mut cursor = path;
    let mut missing = Vec::new();
    loop {
        if let Ok(mut canonical) = fs::canonicalize(cursor) {
            for component in missing.iter().rev() {
                canonical.push(component);
            }
            return Some(canonical);
        }
        let name = cursor.file_name()?.to_os_string();
        missing.push(name);
        cursor = cursor.parent()?;
    }
}

/// Parse one selected ordinary file after validating its lexical path against
/// its own declared module path.
#[cfg(feature = "cli")]
pub(crate) fn parse_module_file_with_file_context(
    source: &str,
    source_path: &Path,
) -> Result<crate::pass::parser::ModuleFile, Error> {
    let header = crate::pass::parser::parse_module_file_lazy(source)?;
    ModuleFileParserContext::from_module(source_path, &header.module)?;
    header.force_all()
}

#[cfg(all(feature = "surface", feature = "lsp", feature = "cli"))]
pub(crate) fn find_package_root(start: &Path) -> Option<PathBuf> {
    let directory = if start.is_dir() {
        start
    } else {
        start.parent()?
    };
    enclosing_package(directory).ok().flatten()
}

#[cfg(feature = "cli")]
pub(crate) fn module_layout(root: &Path) -> io::Result<crate::file_kind::ModuleLayout> {
    use crate::file_kind::ModuleLayout;
    match find_package_file(root) {
        Ok(_) | Err(PackageFileError::Multiple(_)) => Ok(ModuleLayout::Package),
        Err(PackageFileError::Missing) => Ok(ModuleLayout::Loose),
        Err(PackageFileError::Io(error)) => Err(error),
    }
}

/// Search physical directories, including the existing parents of a
/// planned output. Multiple manifests still establish a package boundary.
#[cfg(feature = "cli")]
pub(crate) fn enclosing_package(directory: &Path) -> io::Result<Option<PathBuf>> {
    for candidate in directory.ancestors() {
        match find_package_file(candidate) {
            Ok(_) | Err(PackageFileError::Multiple(_)) => return Ok(Some(candidate.to_owned())),
            Err(PackageFileError::Io(error)) if error.kind() != io::ErrorKind::NotFound => {
                return Err(error);
            }
            Err(PackageFileError::Missing | PackageFileError::Io(_)) => {}
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct PackageKey {
    pub canonical_dir: PathBuf,
    pub package_name: String,
}

impl PackageKey {
    pub fn label(&self) -> String {
        format!("{}:{}", DisplayPath(&self.canonical_dir), self.package_name)
    }
}

#[derive(Debug, Clone)]
pub struct PackageEntry<P: Phase = Surface> {
    pub root_dir: PathBuf,
    pub package: Package<P>,
}

#[derive(Debug, Clone)]
pub struct PackageCollection<P: Phase = Surface> {
    pub root: PackageKey,
    pub packages: BTreeMap<PackageKey, PackageEntry<P>>,
}

impl<P: Phase> PackageCollection<P> {
    pub fn root_entry(&self) -> &PackageEntry<P> {
        self.packages
            .get(&self.root)
            .expect("workspace always contains its root")
    }
}

#[derive(Clone)]
pub struct PubOpRecord {
    pub name: OperatorDispatchKey,
    pub body: PubOpRecordBody,
}

#[derive(Clone)]
pub enum PubOpRecordBody {
    Normal {
        kind: crate::ast::FixedOperatorKind,
        pattern: Vec<OpPart>,
        function: crate::ast::LexicalCallablePath,
    },
    VariadicOperator {
        open: Vec<String>,
        spec: Box<VariadicSpec>,
    },
}

pub fn collect_pub_ops(modules: &[(PathBuf, Module<Surface>)]) -> Vec<PubOpRecord> {
    let mut records = Vec::new();
    for (_, module) in modules {
        for item in &module.items {
            if let Item::Op(d, _) = item
                && d.vis.is_pub()
            {
                let crate::ast::OpBody::Normal {
                    kind,
                    pattern,
                    function,
                } = &d.body;
                records.push(PubOpRecord {
                    name: OperatorDispatchKey::from_pattern(pattern),
                    body: PubOpRecordBody::Normal {
                        kind: *kind,
                        pattern: pattern.clone(),
                        function: function.clone(),
                    },
                });
            } else if let Item::VariadicOperator(d, _) = item
                && d.vis.is_pub()
            {
                records.push(PubOpRecord {
                    name: OperatorDispatchKey::from_variadic(d),
                    body: PubOpRecordBody::VariadicOperator {
                        open: d.open.clone(),
                        spec: d.spec.clone(),
                    },
                });
            }
        }
    }
    records
}

#[derive(Debug)]
pub struct ParsedPackage {
    pub root_dir: PathBuf,
    pub modules: Vec<(PathBuf, Module<Surface>)>,
    pub lazy_modules: BTreeMap<PathBuf, crate::pass::parser::LazyModule>,
    pub package_file: Option<PackageFileEntry<Surface>>,
    /// Parsed `<local>.dep.kio` declarations found at this package's
    /// root. Like `<pkg>.sig.kio`, dependency files are not modules and
    /// are kept out of `modules`. Empty unless the package declares a
    /// dependency. The walk only *parses* these; nothing in resolution,
    /// typecheck, or codegen consumes them. The command-level
    /// [`materialize_dependencies`] step reads them before analysis,
    /// re-roots each dependency's modules, and writes the result to disk
    /// under the consumer's package root — after which the dependency's
    /// modules are ordinary `.kio` files the walk picks up like any
    /// hand-written module, so the compiler proper stays
    /// dependency-agnostic.
    pub dep_files: Vec<(PathBuf, crate::ast::DependencyFile<Surface>)>,
    pub sources: BTreeMap<PathBuf, String>,
}

#[derive(Debug)]
pub struct ParsedPackageCollection {
    pub root: PackageKey,
    pub packages: BTreeMap<PackageKey, ParsedPackage>,
}

/// Build preflight retains paths and the manifest, never ordinary source bodies.
#[cfg(feature = "cli")]
#[derive(Debug)]
pub(crate) struct PreparedBuildInputs {
    pub(crate) root: PathBuf,
    pub(crate) files: Vec<PathBuf>,
    /// Linked manifests delimit the walk without becoming compiler inputs.
    pub(crate) boundary_links: Vec<PathBuf>,
    pub(crate) manifest: PackageFileEntry<Surface>,
    manifest_source: String,
}

#[cfg(feature = "cli")]
pub(crate) fn prepare_build_inputs(
    cwd: &Path,
    manifest_path: &Path,
    known_paths: &mut Vec<PathBuf>,
) -> Result<PreparedBuildInputs, WalkError> {
    prepare_build_inputs_with_overlay(cwd, manifest_path, known_paths, &SourceOverlay::empty())
}

#[cfg(feature = "cli")]
pub(crate) fn prepare_build_inputs_with_overlay(
    cwd: &Path,
    manifest_path: &Path,
    known_paths: &mut Vec<PathBuf>,
    overlay: &SourceOverlay,
) -> Result<PreparedBuildInputs, WalkError> {
    let root = match overlay.complete_root_for(cwd) {
        Some(root) => root,
        None => canonicalize(cwd).map_err(|source| WalkError::CanonicalizeRoot {
            path: cwd.to_path_buf(),
            source,
        })?,
    };
    let manifest_path = root.join(
        manifest_path
            .file_name()
            .expect("package marker has a filename"),
    );
    known_paths.clear();
    known_paths.push(manifest_path.clone());
    let mut boundary_links = Vec::new();
    if overlay.is_complete_for(&root) {
        known_paths.extend(overlay.kio_files_under(&root));
    } else {
        collect_current_kio_files(
            &root,
            &root,
            known_paths,
            &BTreeSet::new(),
            |_| true,
            &mut boundary_links,
        )
        .inspect_err(|_| known_paths.append(&mut boundary_links))?;
    }
    known_paths.sort();
    known_paths.dedup();
    let (manifest, source) = overlay
        .read(&manifest_path)
        .map_err(|source| WalkError::ReadFile {
            path: manifest_path.clone(),
            source,
        })
        .and_then(|source| Ok((parse_package_manifest(&manifest_path, &source)?, source)))
        // Even a failed package retains its discovered inputs while the
        // other packages in this workspace prepare their output.
        .inspect_err(|_| known_paths.append(&mut boundary_links))?;
    Ok(PreparedBuildInputs {
        root,
        files: std::mem::take(known_paths),
        boundary_links,
        manifest,
        manifest_source: source,
    })
}

#[cfg(feature = "cli")]
pub(crate) fn walk_prepared_build(
    inputs: &PreparedBuildInputs,
) -> Result<ParsedPackageCollection, (WalkError, BTreeMap<PathBuf, String>)> {
    walk_prepared_build_with_overlay(inputs, &SourceOverlay::empty())
}

#[cfg(feature = "cli")]
pub(crate) fn walk_prepared_build_with_overlay(
    inputs: &PreparedBuildInputs,
    overlay: &SourceOverlay,
) -> Result<ParsedPackageCollection, (WalkError, BTreeMap<PathBuf, String>)> {
    parse_package_file_list(
        &inputs.root,
        overlay,
        &inputs.files,
        Some((&inputs.manifest, &inputs.manifest_source)),
    )
    .map(|parsed| parsed_collection(inputs.root.clone(), parsed))
    .map_err(|error| (error, BTreeMap::new()))
}

#[cfg(feature = "cli")]
pub fn walk(cwd: &Path) -> Result<ParsedPackageCollection, (WalkError, BTreeMap<PathBuf, String>)> {
    walk_with_overlay(cwd, &SourceOverlay::empty())
}

#[cfg(feature = "cli")]
pub fn walk_with_overlay(
    cwd: &Path,
    overlay: &SourceOverlay,
) -> Result<ParsedPackageCollection, (WalkError, BTreeMap<PathBuf, String>)> {
    walk_inputs(cwd, overlay, None)
}

#[cfg(feature = "cli")]
pub(crate) fn walk_inputs(
    cwd: &Path,
    overlay: &SourceOverlay,
    request: Option<&crate::cmd::linger::Request>,
) -> Result<ParsedPackageCollection, (WalkError, BTreeMap<PathBuf, String>)> {
    let root = match overlay.complete_root_for(cwd) {
        Some(root) => root,
        None => canonicalize(cwd).map_err(|source| {
            (
                WalkError::CanonicalizeRoot {
                    path: cwd.to_path_buf(),
                    source,
                },
                BTreeMap::new(),
            )
        })?,
    };
    let mut sources = BTreeMap::new();
    match parse_package_sources(&root, overlay, request, &mut sources) {
        Ok(parsed) => {
            if let Some(request) = request {
                request.parsed(&parsed);
            }
            Ok(parsed_collection(root, parsed))
        }
        Err(error) => Err((error, sources)),
    }
}

#[cfg(feature = "cli")]
fn parsed_collection(root: PathBuf, parsed: ParsedPackage) -> ParsedPackageCollection {
    let package_name = parsed
        .package_file
        .as_ref()
        .map(|entry| entry.package_name.clone())
        .or_else(|| {
            parsed
                .modules
                .first()
                .and_then(|(_, module)| module.path.segments.first().map(|s| s.name.clone()))
        })
        .unwrap_or_else(|| {
            root.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("pkg")
                .to_owned()
        });
    let key = PackageKey {
        canonical_dir: root,
        package_name,
    };
    let mut packages = BTreeMap::new();
    packages.insert(key.clone(), parsed);
    ParsedPackageCollection {
        root: key,
        packages,
    }
}

/// Report whether `cwd`'s source tree contains at least one `.kio`
/// file (including `*.pkg.kio` package files and root
/// modules). Used by `kio check` / `kio test` to distinguish a
/// truly-empty directory — which is a usage error when no positional
/// selector was given — from a directory that has source but no
/// modules or no equivs.
///
/// Returns `Err` if the directory scan itself fails (e.g. an I/O
/// error); the caller proceeds to [`walk`] in that case so the genuine
/// diagnostic surfaces rather than a misleading "no `.kio` files"
/// message.
#[cfg(feature = "cli")]
pub fn has_kio_files(cwd: &Path) -> Result<bool, WalkError> {
    let root = canonicalize(cwd).map_err(|source| WalkError::CanonicalizeRoot {
        path: cwd.to_path_buf(),
        source,
    })?;
    Ok(!package_source_paths(&root)?.is_empty())
}

/// The disk inventory shared by full analysis and whole-package editor edits.
/// The root has already been canonicalized. Each directory entry occurs once.
#[cfg(feature = "cli")]
pub(crate) fn package_source_paths(root: &Path) -> Result<Vec<PathBuf>, WalkError> {
    let mut files = Vec::new();
    collect_kio_files(root, root, &mut files)?;
    Ok(files)
}

#[cfg(feature = "cli")]
fn parse_package_files(root: &Path, overlay: &SourceOverlay) -> Result<ParsedPackage, WalkError> {
    parse_package_sources(root, overlay, None, &mut BTreeMap::new())
}

#[cfg(feature = "cli")]
fn parse_package_sources(
    root: &Path,
    overlay: &SourceOverlay,
    request: Option<&crate::cmd::linger::Request>,
    sources: &mut BTreeMap<PathBuf, String>,
) -> Result<ParsedPackage, WalkError> {
    let files = if overlay.is_complete_for(root) {
        overlay.kio_files_under(root)
    } else {
        let mut files = package_source_paths(root)?;
        files.sort();
        files
    };

    parse_package_file_list_with_parser(root, overlay, &files, None, sources, |_, source| {
        match request {
            Some(request) => request.parse(source),
            None => crate::pass::parser::parse_module_file_lazy(source),
        }
    })
}

#[cfg(feature = "cli")]
#[derive(Debug)]
pub(crate) enum PackageFileError {
    Missing,
    Multiple(Vec<PathBuf>),
    Io(std::io::Error),
}

/// A suffix identifies a candidate. A directory with that suffix cannot
/// be a source or a package boundary. A file link can serve as either.
#[cfg(feature = "cli")]
pub(crate) fn is_file_entry(entry: &fs::DirEntry) -> io::Result<bool> {
    let kind = entry.file_type()?;
    if !kind.is_symlink() {
        return Ok(kind.is_file());
    }
    match fs::metadata(entry.path()) {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(feature = "cli")]
pub(crate) fn is_package_entry(entry: &fs::DirEntry) -> io::Result<bool> {
    Ok(entry
        .file_name()
        .to_str()
        .is_some_and(crate::file_kind::is_package_file)
        && is_file_entry(entry)?)
}

/// Inspect just this root. A missing manifest may be allowed by a caller
/// that still needs to reject ambiguous or unreadable roots.
#[cfg(feature = "cli")]
pub(crate) fn find_package_file(cwd: &Path) -> Result<PathBuf, PackageFileError> {
    let mut hits = Vec::new();
    for entry in fs::read_dir(cwd).map_err(PackageFileError::Io)? {
        let entry = entry.map_err(PackageFileError::Io)?;
        if is_package_entry(&entry).map_err(PackageFileError::Io)? {
            hits.push(entry.path());
        }
    }
    match hits.len() {
        0 => Err(PackageFileError::Missing),
        1 => Ok(hits.into_iter().next().unwrap()),
        _ => {
            hits.sort();
            Err(PackageFileError::Multiple(hits))
        }
    }
}

#[cfg(feature = "cli")]
pub(crate) fn parse_package_manifest(
    path: &Path,
    source: &str,
) -> Result<PackageFileEntry<Surface>, WalkError> {
    #[cfg(test)]
    BUILD_INPUT_WORK.with_borrow_mut(|work| {
        if let Some(work) = work {
            work.manifest_parses += 1;
        }
    });
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let package_name = crate::file_kind::package_stem(filename)
        .unwrap_or(filename)
        .to_owned();
    let package_file = crate::pass::parser::parse_package_file(source, Some(&package_name))
        .map_err(|error| WalkError::Parse {
            path: path.to_path_buf(),
            source_text: source.to_owned(),
            error,
        })?;
    Ok(PackageFileEntry {
        file_path: path.to_path_buf(),
        package_name,
        package_file,
    })
}

#[cfg(feature = "cli")]
fn parse_package_file_list(
    root: &Path,
    overlay: &SourceOverlay,
    files: &[PathBuf],
    manifest: Option<(&PackageFileEntry<Surface>, &str)>,
) -> Result<ParsedPackage, WalkError> {
    parse_package_file_list_with_parser(
        root,
        overlay,
        files,
        manifest,
        &mut BTreeMap::new(),
        |_, source| crate::pass::parser::parse_module_file_lazy(source),
    )
}

#[cfg(feature = "cli")]
fn parse_package_file_list_with_parser(
    root: &Path,
    overlay: &SourceOverlay,
    files: &[PathBuf],
    manifest: Option<(&PackageFileEntry<Surface>, &str)>,
    sources: &mut BTreeMap<PathBuf, String>,
    parse_module: impl Fn(&Path, &str) -> Result<crate::pass::parser::ModuleFile, Error> + Sync,
) -> Result<ParsedPackage, WalkError> {
    let source_files: Vec<_> = files
        .iter()
        .map(|path| {
            let source = match manifest.filter(|(entry, _)| path == &entry.file_path) {
                Some((_, source)) => Ok(source.to_owned()),
                None => overlay.read(path).map_err(|source| WalkError::ReadFile {
                    path: path.clone(),
                    source,
                }),
            };
            (path, source)
        })
        .collect();
    // Keep read failures beside their file: an earlier parse error must still
    // win when the ordered results are consumed.
    let parsed_files: Vec<_> = crate::maybe_into_par_iter!(source_files)
        .map(|(path, source)| {
            let module = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| crate::file_kind::is_module_file(name))
                .and_then(|_| source.as_ref().ok())
                .map(|source| parse_module(path, source));
            (path, source, module)
        })
        .collect();
    let mut package_files = Vec::new();
    let mut modules = Vec::new();
    let mut lazy_modules = BTreeMap::new();
    let mut dep_files = Vec::new();

    // Use the same root metadata for all modules regardless of where
    // the declarations sort relative to src/. Report a conflict during
    // the walk so that editor refreshes can observe the exact prefix.
    let membership = crate::file_kind::PackageSources::from_paths(root, files);
    // Only retain the prefix actually visited. A later error must not
    // discard a checked manifest or make a skipped file look checked.
    for (path, source, parsed_module) in parsed_files {
        let source = source?;
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if crate::file_kind::is_package_file(filename) {
            if path.parent() == Some(root) {
                let entry = match manifest {
                    Some((entry, _)) if path == &entry.file_path => entry.clone(),
                    _ => parse_package_manifest(path, &source)?,
                };
                if let Some(block) = &entry.package_file.build {
                    use crate::output_layout::Layout;
                    let result = if overlay.is_complete_for(root) {
                        Layout::check_logical(block)
                    } else {
                        Layout::check(root, block)
                    };
                    result.map_err(|(span, message)| WalkError::Parse {
                        path: path.clone(),
                        source_text: source.clone(),
                        error: Error::parse(span, message),
                    })?;
                }
                package_files.push(entry);
            }
            sources.insert(path.clone(), source);
            continue;
        }
        sources.insert(path.clone(), source.clone());

        if crate::file_kind::is_dep_file(filename) {
            if path.parent() == Some(root) {
                let stem = crate::file_kind::dep_stem(filename).unwrap_or(filename);
                let dependency_file =
                    crate::pass::parser::parse_dependency_file(&source, Some(stem)).map_err(
                        |error| WalkError::Parse {
                            path: path.clone(),
                            source_text: source,
                            error,
                        },
                    )?;
                dep_files.push((path.clone(), dependency_file));
            }
            continue;
        }

        if crate::file_kind::is_module_file(filename) {
            let parsed = parsed_module
                .expect("a successfully read module file was parsed")
                .map_err(|error| WalkError::Parse {
                    path: path.clone(),
                    source_text: source,
                    error,
                })?;
            if membership.layout == crate::file_kind::ModuleLayout::Package
                && path.starts_with(root.join(crate::file_kind::SRC))
                && let Some(head) = parsed.module.path.segments.first()
                && membership.declares_dependency(&head.name)
            {
                return Err(WalkError::Parse {
                    path: path.clone(),
                    source_text: sources[path].clone(),
                    error: Error::dep(
                        head.span,
                        format!(
                            "dependency `{}` collides with the local module root `{}`. Rename the dependency or the local module",
                            head.name, head.name
                        ),
                    ),
                });
            }
            if let Some(lazy) = parsed.lazy {
                lazy_modules.insert(path.clone(), lazy);
            }
            modules.push((path.clone(), parsed.module));
        }
    }

    let package_file = match package_files.len() {
        0 => None,
        1 => package_files.pop(),
        _ => {
            return Err(WalkError::MultiplePackageFiles {
                root: root.to_path_buf(),
                paths: package_files
                    .into_iter()
                    .map(|entry| entry.file_path)
                    .collect(),
            });
        }
    };

    Ok(ParsedPackage {
        root_dir: root.to_path_buf(),
        modules,
        lazy_modules,
        package_file,
        dep_files,
        sources: std::mem::take(sources),
    })
}

/// Resolve every direct local `path` dependency declared at the package
/// rooted at `root`, re-root each one's module tree under the
/// dependency's **local name**, and **write the re-rooted module source
/// to disk** under the consumer's package root, so the ordinary package
/// walk consumes it like any hand-written module.
///
/// This is the whole of the compiler's dependency-awareness: it runs at
/// the command level (`kio dep fetch` / `kio dep update`), and the
/// resulting `<local>/…` subtree of canonical `.kio` modules is written
/// into the consumer's tree and committed there (the consumer ships its
/// dependency's materialized closure). `kio check` /
/// `kio build`, resolution,
/// typecheck, codegen, the LSP, the REPL, and `kio test` never touch a
/// dependency declaration — they walk files.
///
/// **Re-rooting.** A dependency is an ordinary Kio package. Each of its
/// module's declared paths gains the local name as a new leading
/// segment — `mod app;` becomes `mod <local>/app;` — and that
/// module's source is written to `<root>/<local>/app.kio`. The on-disk
/// path matches the re-rooted module path, so `Package::build`'s
/// FS-path-coherence check passes the materialized files exactly as it
/// passes hand-written ones (no skip, no special case). Re-rooting also
/// rewrites every *intra-dependency* module-path reference (an `import
/// <mod> { … }` / `import <mod> as …;` pointing at a sibling dependency module)
/// the same way, so a dependency whose modules import each other still
/// resolves; the `mod` declaration and these import clauses are the
/// only module-path sites a regular module carries. The dependency's
/// `pub` items become importable to the consumer via
/// `import <local>/<mod> { <kind> <item> }`.
///
/// **Materialization is fetch-to-disk.** The re-rooted module is
/// pretty-printed ([`crate::pretty::pretty_module`]) — so the written
/// file is canonical Kio — and written under `<root>/<local>/` in the
/// consumer's source tree, where it is committed. Writing is
/// content-addressed:
/// a file already holding the identical bytes is left untouched, so
/// re-materializing does not churn timestamps when nothing changed.
///
/// Scope of this slice — **direct, host-free dependencies, local `path`
/// or remote `git`**:
///
/// - Two source origins are admitted. A local
///   [`crate::ast::SourceOrigin::Path`] is relative to the consumer's
///   package root and names the dependency's `*.pkg.kio` file. A remote
///   [`crate::ast::SourceOrigin::Git`] is fetched into the per-user cache
///   and checked out at the commit its `ref` resolves to (pinned in a
///   committed `<local>.lock.kio`); the checked-out tree then feeds the
///   same re-root logic. The git half lives in [`crate::git_dep`].
/// - A dependency that itself declares `*.dep.kio` files must have those
///   dependencies already materialized in its tree (each package
///   materializes its own); they re-root along with it. An un-materialized
///   nested dependency surfaces as an ordinary unresolved-module error, and
///   a diamond's copies collapse only through an explicit `retype`.
/// - **No sealing.** Every `pub` item in every dependency module is
///   importable by the consumer; the dependency's bridge exports place no
///   restriction on the consumer-visible surface.
/// - **No `host`/env composition.** A host-bearing dependency's items are
///   materialized as-is (they become part of the package); an explicit
///   `rehost` statement is the only rebinding mechanism.
///
/// Open-world: a `*.dep.kio` only *adds* an importable `<local>/…` root,
/// it never changes the meaning of an existing module. The one hazard is
/// the local name colliding with an existing local root module, which is
/// rejected here so `import <local>/…` resolves unambiguously to the
/// dependency.
#[cfg(feature = "cli")]
pub fn materialize_dependencies(root: &Path) -> Result<(), LocatedError> {
    materialize_dependencies_filtered(root, None, false).map(|_| ())
}

/// Whether the selected dependency's module tree needed reconciliation.
#[cfg(feature = "cli")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterializeOutcome {
    /// The dependency's re-rooted tree on disk already matched the lock's
    /// intent exactly; nothing was written.
    UpToDate,
    /// The module tree differs, or update requested materialization.
    Fetched,
}

#[cfg(feature = "cli")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum MaterializationMode<'a> {
    Fetch(Option<&'a Path>),
    Preview,
    Remap { dry_run: bool, plan: &'a RemapPlan },
    Update,
}

#[cfg(feature = "cli")]
impl MaterializationMode<'_> {
    fn previews(self) -> bool {
        matches!(self, Self::Preview | Self::Remap { dry_run: true, .. })
    }

    fn remaps(self) -> bool {
        matches!(self, Self::Remap { .. })
    }
}

/// Materialize the selected dependencies. `force` is used by update to
/// run the writer even when the module tree already matches the source.
#[cfg(feature = "cli")]
pub fn materialize_dependencies_filtered(
    root: &Path,
    only: Option<&BTreeSet<String>>,
    force: bool,
) -> Result<BTreeMap<String, MaterializeOutcome>, LocatedError> {
    let mode = if force {
        MaterializationMode::Update
    } else {
        MaterializationMode::Fetch(None)
    };
    let result = prepare_materialization(root, only, mode)?.execute(mode)?;
    Ok(result
        .dependencies
        .into_iter()
        .map(|(name, report)| (name, report.outcome))
        .collect())
}

#[cfg(feature = "cli")]
pub(crate) struct DependencyMaterialization {
    pub(crate) outcome: MaterializeOutcome,
    pub(crate) writes: Vec<PathBuf>,
    pub(crate) removals: Vec<PathBuf>,
    pub(crate) source_modules: usize,
    pub(crate) git: Option<DependencyGitSource>,
}

#[cfg(feature = "cli")]
pub(crate) struct DependencyGitSource {
    pub(crate) commit: String,
    pub(crate) acquisition: crate::git_dep::GitAcquisition,
    pub(crate) lock_path: Option<PathBuf>,
}

#[cfg(feature = "cli")]
#[derive(Default, PartialEq, Eq)]
pub(crate) struct RemapPlan {
    modules: BTreeMap<String, SavedModules>,
}

#[cfg(feature = "cli")]
#[derive(PartialEq, Eq)]
struct SavedModules {
    files: Vec<PathBuf>,
    removals: Vec<PathBuf>,
}

#[cfg(feature = "cli")]
impl RemapPlan {
    pub(crate) fn removals(&self) -> impl Iterator<Item = &PathBuf> {
        self.modules.values().flat_map(|entry| &entry.removals)
    }
}

/// The declarations and authored inputs for a fetch, update or preview.
#[cfg(feature = "cli")]
pub(crate) struct PreparedFetch<'a> {
    root: PathBuf,
    parsed: ParsedPackage,
    only: Option<&'a BTreeSet<String>>,
    inputs: Vec<PathBuf>,
}

#[cfg(feature = "cli")]
impl<'a> PreparedFetch<'a> {
    pub(crate) fn new(
        root: &Path,
        only: Option<&'a BTreeSet<String>>,
    ) -> Result<Self, LocatedError> {
        prepare_materialization(root, only, MaterializationMode::Fetch(None))
    }

    pub(crate) fn for_update(
        root: &Path,
        only: Option<&'a BTreeSet<String>>,
    ) -> Result<Self, LocatedError> {
        prepare_materialization(root, only, MaterializationMode::Update)
    }

    pub(crate) fn declared_names(&self) -> impl Iterator<Item = &str> {
        self.parsed
            .dep_files
            .iter()
            .map(|(_, dependency)| dependency.name.as_str())
    }

    pub(crate) fn into_declarations(self) -> Vec<DeclaredDependency> {
        self.parsed
            .dep_files
            .into_iter()
            .map(|(dep_file_path, dependency)| DeclaredDependency {
                dep_file_path,
                dependency,
            })
            .collect()
    }

    pub(crate) fn check_ownership(
        &self,
        operation: dependency_ownership::Operation,
    ) -> Result<dependency_ownership::Ownership, LocatedError> {
        dependency_ownership::Ownership::check(&self.parsed, &self.inputs, self.only, operation)
    }

    pub(crate) fn apply(self, dry_run: bool) -> Result<FetchResult, LocatedError> {
        let mode = if dry_run {
            MaterializationMode::Preview
        } else {
            MaterializationMode::Fetch(None)
        };
        self.execute(mode)
    }

    /// Remapping preserves relative module paths. Compare those paths for
    /// the entire selection before publishing any one dependency.
    pub(crate) fn plan_remap(&self, dry_run: bool) -> Result<RemapPlan, LocatedError> {
        self.check_ownership(dependency_ownership::Operation::Remap { dry_run })?;
        let mut plan = RemapPlan::default();
        for (declaration, dep) in &self.parsed.dep_files {
            if self.only.is_some_and(|names| !names.contains(&dep.name)) {
                continue;
            }
            let originals = self.root.join(crate::file_kind::ORIGINALS).join(&dep.name);
            let output = self.root.join(crate::file_kind::REMAPPED).join(&dep.name);
            let failed = |error| LocatedError {
                file_path: declaration.clone(),
                error: Error::dep(
                    dep.meta.span,
                    format!("cannot compare saved modules for `{}`: {error}", dep.name),
                ),
            };
            let files = original_module_paths(&originals).map_err(failed)?;
            let expected: BTreeSet<_> = files
                .iter()
                .map(|path| output.join(path.strip_prefix(&originals).expect("saved module")))
                .collect();
            let mut removals = Vec::new();
            collect_stale_modules(&output, |path| expected.contains(path), &mut removals)
                .map_err(failed)?;
            removals.sort();
            plan.modules
                .insert(dep.name.clone(), SavedModules { files, removals });
        }
        Ok(plan)
    }

    pub(crate) fn remap(
        self,
        dry_run: bool,
        plan: &RemapPlan,
    ) -> Result<FetchResult, LocatedError> {
        self.execute(MaterializationMode::Remap { dry_run, plan })
    }

    pub(crate) fn update(self) -> Result<FetchResult, LocatedError> {
        self.execute(MaterializationMode::Update)
    }

    /// Fill a staged package without updating the user's dependency cache.
    pub(crate) fn fetch_in(self, cache_home: &Path) -> Result<FetchResult, LocatedError> {
        self.execute(MaterializationMode::Fetch(Some(cache_home)))
    }

    fn execute(self, mode: MaterializationMode<'_>) -> Result<FetchResult, LocatedError> {
        use dependency_ownership::Operation;
        let ownership = self.check_ownership(match mode {
            MaterializationMode::Preview => Operation::Preview,
            MaterializationMode::Remap { dry_run, .. } => Operation::Remap { dry_run },
            MaterializationMode::Fetch(_) => Operation::Fetch,
            MaterializationMode::Update => Operation::Update,
        })?;
        let mut selection_warnings = Vec::new();
        let dependencies = materialize_selected_dependencies(
            &self.root,
            &self.parsed,
            self.only,
            mode,
            &mut selection_warnings,
        )?;
        Ok(FetchResult {
            dependencies,
            ownership,
            selection_warnings,
        })
    }

    #[cfg(test)]
    pub(crate) fn materialize(
        self,
        dry_run: bool,
    ) -> Result<BTreeMap<String, DependencyMaterialization>, LocatedError> {
        self.apply(dry_run).map(|result| result.dependencies)
    }
}

#[cfg(feature = "cli")]
pub(crate) struct FetchResult {
    pub(crate) selection_warnings: Vec<String>,
    pub(crate) dependencies: BTreeMap<String, DependencyMaterialization>,
    pub(crate) ownership: dependency_ownership::Ownership,
}

#[cfg(feature = "cli")]
fn prepare_materialization<'a>(
    root: &Path,
    only: Option<&'a BTreeSet<String>>,
    mode: MaterializationMode<'_>,
) -> Result<PreparedFetch<'a>, LocatedError> {
    let root = canonicalize(root).map_err(|source| LocatedError {
        file_path: root.to_path_buf(),
        error: Error::internal(
            Span::new(0, 0),
            format!(
                "cannot resolve package root `{}`: {source}",
                DisplayPath(root)
            ),
        ),
    })?;
    match find_package_file(&root) {
        Ok(_) => {}
        Err(PackageFileError::Missing) => {
            return Err(LocatedError {
                file_path: root.clone(),
                error: Error::dep(
                    Span::new(0, 0),
                    "no .pkg.kio file found. Run this command at the package root".to_owned(),
                ),
            });
        }
        Err(PackageFileError::Multiple(paths)) => {
            return Err(WalkError::MultiplePackageFiles { root, paths }.into_located());
        }
        Err(PackageFileError::Io(source)) => {
            return Err(WalkError::Io { path: root, source }.into_located());
        }
    }
    let remapped = root.join(crate::file_kind::REMAPPED);
    let selected = |path: &Path| {
        path.parent() == Some(remapped.as_path())
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| only.is_none_or(|names| names.contains(name)))
    };
    let mut files = Vec::new();
    let mut boundary_links = Vec::new();
    // Update checks edited copies too. Fetch and clean must be able to
    // repair a selected copy without reading through any links inside it.
    let updating = mode == MaterializationMode::Update;
    collect_current_kio_files(
        &root,
        &root,
        &mut files,
        &BTreeSet::new(),
        |path| updating || !selected(path),
        &mut boundary_links,
    )
    .map_err(WalkError::into_located)?;
    files.sort();
    let parsed = parse_package_file_list(&root, &SourceOverlay::empty(), &files, None)
        .map_err(WalkError::into_located)?;
    files.extend(boundary_links);
    if updating {
        files.retain(|path| !path.ancestors().any(selected));
    }
    Ok(PreparedFetch {
        root,
        parsed,
        only,
        inputs: files,
    })
}

#[cfg(feature = "cli")]
fn materialize_selected_dependencies(
    root: &Path,
    parsed: &ParsedPackage,
    only: Option<&BTreeSet<String>>,
    mode: MaterializationMode<'_>,
    selection_warnings: &mut Vec<String>,
) -> Result<BTreeMap<String, DependencyMaterialization>, LocatedError> {
    if parsed.dep_files.is_empty() {
        return Ok(BTreeMap::new());
    }
    // Resolve module-wide selectors against the provider that will actually
    // be used. An ordinary alias in that module is not a selected newtype.
    // Only dependencies with retype rules need to be ready before the first
    // rewrite. Other sources are still read and released one at a time.
    let mut inputs = BTreeMap::new();
    let mut retype_graph = RetypeGraph::default();
    for (path, dep) in &parsed.dep_files {
        if dep.retype.is_empty() || only.is_some_and(|names| !names.contains(&dep.name)) {
            continue;
        }
        let input = read_dependency(root, path, dep, mode)?;
        if let Some(input) = &input {
            for check in &input.checks {
                retype_graph.insert(
                    &check.from,
                    &check.to,
                    check
                        .from_newtypes
                        .iter()
                        .map(|s| s.declaration.name.as_str()),
                );
            }
        }
        inputs.insert(&dep.name, input);
    }
    if let Some(names) = only
        && names.len() < parsed.dep_files.len()
        && !retype_graph.edges.is_empty()
    {
        retype_graph.add_installed_forwards(root, parsed, names);
        *selection_warnings = pending_retypes(parsed, names, &retype_graph);
    }

    let mut validation = DependencyValidationState {
        has_selected_rehost: parsed.dep_files.iter().any(|(_, dependency)| {
            only.is_none_or(|only| only.contains(&dependency.name)) && !dependency.rehost.is_empty()
        }),
        preview: mode.previews().then(MaterializationPreview::default),
        ..Default::default()
    };
    if parsed.dep_files.iter().any(|(_, dependency)| {
        only.is_none_or(|only| only.contains(&dependency.name))
            && (!dependency.retype.is_empty() || !dependency.rehost.is_empty())
    }) {
        validation.visibility_modules = Some(
            parsed
                .modules
                .iter()
                .map(|(path, module)| (path.clone(), dependency_type_projection(module.clone())))
                .collect(),
        );
    }
    let mut outcomes = BTreeMap::new();
    for (dep_file_path, dependency) in &parsed.dep_files {
        if let Some(only) = only
            && !only.contains(&dependency.name)
        {
            continue;
        }
        let input = match inputs.remove(&dependency.name) {
            Some(input) => input,
            None => read_dependency(root, dep_file_path, dependency, mode)?,
        };
        let outcome = match input {
            Some(input) => materialize_one_dependency(
                root,
                dep_file_path,
                dependency,
                input,
                &mut retype_graph,
                &mut validation,
                mode,
            )?,
            None => DependencyMaterialization {
                outcome: MaterializeOutcome::UpToDate,
                source_modules: 0,
                writes: Vec::new(),
                removals: Vec::new(),
                git: None,
            },
        };
        outcomes.insert(dependency.name.clone(), outcome);
    }

    if let Some(modules) = validation.visibility_modules.take() {
        validation.remap_imports.check_cycles(&modules)?;
        validate_rehost_roles(&validation.rehost_roles, &modules)?;
        let (retyped, role_checked): (Vec<_>, Vec<_>) = std::mem::take(&mut validation.pending)
            .into_iter()
            .partition(|pending| pending.gate == DependencyPublicationGate::RetypeInterface);
        validation.pending = retyped;
        for pending in role_checked {
            publish_materialized_dependency(pending, &mut validation.preview)?;
        }
        validate_retype_interface(&validation.retype_checks, &validation.imports, &modules)?;
    }
    validation.imports.clear();
    for pending in validation.pending.drain(..) {
        publish_materialized_dependency(pending, &mut validation.preview)?;
    }

    // Discharge each `retype`'s congruence obligation now that every
    // tree is available. The counterpart can come from another selected
    // dependency. Reparse the result, combining planned changes and
    // retained files for a preview, to check the source payloads against it.
    if !validation.retype_checks.is_empty() {
        let materialized = match &validation.preview {
            Some(preview) => preview.parse_package_files(root),
            None => parse_package_files(root, &SourceOverlay::empty()),
        }
        .map_err(WalkError::into_located)?
        .modules;
        let semantics = RetypeSemanticPackage::build(
            &validation.retype_checks,
            &validation.source_modules,
            &materialized,
        )?;
        for (check, pairs) in validation.retype_checks.iter().zip(&semantics.pairs) {
            validate_retype_congruence(check, pairs, &semantics.package)?;
        }
    }
    Ok(outcomes)
}

/// Discharge one `retype`'s congruence obligation against the fully
/// materialized consumer tree: the `to` module must declare a same-named,
/// structurally-congruent counterpart for each retyped newtype
/// (`from ⊆ to`). A missing or incongruent counterpart is a dependency
/// error — a clean materialize-time diagnostic instead of a downstream
/// typecheck failure.
#[cfg(feature = "cli")]
fn validate_retype_congruence(
    check: &DeferredRetypeCheck,
    pairs: &[CanonicalRetypePair],
    package: &Package<DependencySemanticPhase>,
) -> Result<(), LocatedError> {
    debug_assert_eq!(pairs.len(), check.from_newtypes.len());
    for (snapshot, pair) in check.from_newtypes.iter().zip(pairs) {
        let counterpart = &pair.counterpart;
        validate_retype_visibility_floor(
            check,
            snapshot,
            &counterpart.name,
            &counterpart.vis,
            &pair.counterpart_module,
        )?;
        // Binder shapes must agree: universal and existential lists retain
        // distinct roles, and each corresponding position fixes the kind
        // under which the payload is checked.
        if counterpart.type_params.len() != snapshot.declaration.type_params.len()
            || counterpart.existential_params.len() != snapshot.declaration.existential_params.len()
        {
            return Err(LocatedError {
                file_path: check.dep_file_path.clone(),
                error: Error::dep(
                    check.span,
                    format!(
                        "`retype` cannot map `{}`'s `nominal type {}` onto `{}`'s: their type-parameter \
                         arities differ ({} universal / {} existential vs {} universal / {} \
                         existential)",
                        module_path_surface(&check.from),
                        snapshot.declaration.name,
                        module_path_surface(&check.to),
                        snapshot.declaration.type_params.len(),
                        snapshot.declaration.existential_params.len(),
                        counterpart.type_params.len(),
                        counterpart.existential_params.len(),
                    ),
                ),
            });
        }
        let kind_mismatch = [
            (
                "universal",
                snapshot.declaration.type_params.as_slice(),
                counterpart.type_params.as_slice(),
            ),
            (
                "existential",
                snapshot.declaration.existential_params.as_slice(),
                counterpart.existential_params.as_slice(),
            ),
        ]
        .into_iter()
        .find_map(|(binder_class, source_params, target_params)| {
            source_params
                .iter()
                .zip(target_params)
                .enumerate()
                .find_map(|(index, (source, target))| {
                    let source_kind = source.effective_kind();
                    let target_kind = target.effective_kind();
                    (source_kind != target_kind).then_some((
                        binder_class,
                        index + 1,
                        source_kind,
                        target_kind,
                    ))
                })
        });
        if let Some((binder_class, index, source_kind, target_kind)) = kind_mismatch {
            return Err(LocatedError {
                file_path: check.dep_file_path.clone(),
                error: Error::dep(
                    check.span,
                    format!(
                        "`retype` cannot map `{}`'s `nominal type {}` onto `{}`'s: corresponding {} \
                         type-parameter kinds differ at binder {} ({} vs {})",
                        module_path_surface(&check.from),
                        snapshot.declaration.name,
                        module_path_surface(&check.to),
                        binder_class,
                        index,
                        source_kind,
                        target_kind,
                    ),
                ),
            });
        }
        if !canonical_retype_payloads_congruent(&pair.from, &pair.to, package) {
            return Err(LocatedError {
                file_path: check.dep_file_path.clone(),
                error: Error::dep(
                    check.span,
                    format!(
                        "`retype` cannot map `{}`'s `nominal type {}` onto `{}`'s: their payloads \
                         are not structurally congruent",
                        module_path_surface(&check.from),
                        snapshot.declaration.name,
                        module_path_surface(&check.to),
                    ),
                ),
            });
        }
    }
    Ok(())
}

#[cfg(feature = "cli")]
fn validate_retype_visibility_floor(
    check: &DeferredRetypeCheck,
    snapshot: &RetypedNewtypeSnapshot,
    name: &str,
    visibility: &crate::ast::Visibility,
    owner: &crate::ast::ModulePath,
) -> Result<(), LocatedError> {
    if crate::pass::resolve::visibility_covers(
        visibility,
        owner,
        &snapshot.declaration.vis,
        &check.from,
    ) {
        return Ok(());
    }
    Err(LocatedError {
        file_path: check.dep_file_path.clone(),
        error: Error::dep(
            check.span,
            format!(
                "`retype` target `{}.{name}` is not visible everywhere the source \
                 `{}.{}` is visible; the rebound type must preserve the source \
                 declaration's importable surface",
                module_path_surface(owner),
                module_path_surface(&check.from),
                snapshot.declaration.name,
            ),
        ),
    })
}

#[cfg(feature = "cli")]
fn validate_retype_member_interface(
    check: &DeferredRetypeCheck,
    snapshot: &RetypedNewtypeSnapshot,
    counterpart: &crate::ast::Newtype<Surface>,
    owner: &crate::ast::ModulePath,
) -> Result<(), LocatedError> {
    use crate::pass::resolve::{intersect_visibility, visibility_covers};
    let source = &snapshot.declaration;
    for (role, source_member, target_member) in [
        ("constructor", &source.constructor, &counterpart.constructor),
        ("projector", &source.projector, &counterpart.projector),
    ] {
        let source_visibility = intersect_visibility(&source.vis, &source_member.vis);
        if matches!(source_visibility, crate::ast::Visibility::Private) {
            continue;
        }
        let source_path = format!(
            "{}.{}.{}",
            module_path_surface(&check.from),
            source.name,
            source_member.name,
        );
        let target_path = format!("{}.{}", module_path_surface(owner), counterpart.name,);
        let message = if target_member.name != source_member.name {
            Some(format!(
                "`retype` target `{target_path}` has {role} `{}`, but source \
                 `{source_path}` requires {role} `{}`; the rebound type must \
                 preserve its public and scoped member names",
                target_member.name, source_member.name,
            ))
        } else if !visibility_covers(
            &intersect_visibility(&counterpart.vis, &target_member.vis),
            owner,
            &source_visibility,
            &check.from,
        ) {
            Some(format!(
                "`retype` target {role} `{target_path}.{}` is not visible \
                 everywhere source {role} `{source_path}` is visible; the \
                 rebound type must preserve its public and scoped member access",
                target_member.name,
            ))
        } else {
            None
        };
        if let Some(message) = message {
            return Err(LocatedError {
                file_path: check.dep_file_path.clone(),
                error: Error::dep(check.span, message),
            });
        }
    }
    Ok(())
}

/// Check the declaration-interface obligations created by retyping. The ordinary
/// type projection supplies declaration metadata without checking retained
/// value imports whose providers are outside that projection.
#[cfg(feature = "cli")]
fn validate_retype_interface(
    checks: &[DeferredRetypeCheck],
    imports: &[RetypeImport],
    modules: &[(PathBuf, Module<Surface>)],
) -> Result<(), LocatedError> {
    let roots = checks
        .iter()
        .flat_map(|check| [&check.from, &check.to])
        .chain(
            imports
                .iter()
                .flat_map(|import| [&import.importer, &import.to]),
        )
        .map(module_path_surface)
        .collect();
    let projected = dependency_semantic_projection(modules, &BTreeMap::new(), roots);
    let find_module = |path: &crate::ast::ModulePath| {
        projected
            .iter()
            .find(|(_, module)| module.path.segments == path.segments)
            .map(|(_, module)| module)
    };
    for check in checks {
        let Some(target) = find_module(&check.to) else {
            continue;
        };
        for snapshot in &check.from_newtypes {
            let name = &snapshot.declaration.name;
            let (counterpart, owner) = match resolve_retyped_counterpart(target, name, &projected) {
                Ok(pair) => pair,
                // The complete package check diagnoses missing and cyclic targets.
                Err(CounterpartError::Missing) => continue,
                Err(error) => return Err(error.diagnostic(check, name)),
            };
            let counterpart = counterpart.declaration();
            validate_retype_visibility_floor(
                check,
                snapshot,
                &counterpart.name,
                &counterpart.vis,
                &owner.path,
            )?;
            validate_retype_member_interface(check, snapshot, counterpart.as_ref(), &owner.path)?;
        }
    }
    for import in imports {
        let Some(target) = find_module(&import.to) else {
            continue;
        };
        let check = checks
            .iter()
            .find(|check| {
                check.from.segments == import.from.segments
                    && check.to.segments == import.to.segments
                    && check.span == import.span
            })
            .expect("each retype-created import has a retained source obligation");
        match resolve_retyped_counterpart(target, &import.name, &projected) {
            Ok(_) => {}
            Err(CounterpartError::Missing) => continue,
            Err(error) => return Err(error.diagnostic(check, &import.name)),
        }
        let snapshot = check
            .from_newtypes
            .iter()
            .find(|snapshot| snapshot.declaration.name == import.name)
            .expect("each retype-created import names a selected source newtype");
        let visibility = retype_head_visibility(target, &import.name);
        if !visibility.as_ref().is_some_and(|visibility| {
            crate::pass::resolve::is_visible(visibility, &import.importer)
        }) {
            return Err(LocatedError {
                file_path: check.dep_file_path.clone(),
                error: Error::dep(
                    check.span,
                    format!(
                        "`retype` target `{}.{}` is not importable from materialized module \
                         `{}`; the rebound type must be visible at its rewritten use",
                        module_path_surface(&import.to),
                        import.name,
                        module_path_surface(&import.importer),
                    ),
                ),
            });
        }
        validate_retype_visibility_floor(
            check,
            snapshot,
            &import.name,
            &visibility.expect("the importable head has declaration visibility"),
            &target.path,
        )?;
    }
    Ok(())
}

#[cfg(feature = "cli")]
fn retype_head_visibility(module: &Module<Surface>, name: &str) -> Option<crate::ast::Visibility> {
    if let Some(nominal) = declared_retype_nominals(module)
        .into_iter()
        .find(|nominal| nominal.name() == name)
    {
        return Some(nominal.visibility().clone());
    }
    let mut visibility = None;
    for item in &module.items {
        crate::pass::resolve::for_each_item_declaration(item, |declaration| {
            if visibility.is_none()
                && let Some(alias) = declaration.type_alias().filter(|alias| alias.name == name)
            {
                visibility = Some(alias.vis.clone());
            }
        });
    }
    visibility
}

#[cfg(feature = "cli")]
#[derive(Debug)]
enum CounterpartError {
    Missing,
    NotPositional,
}

#[cfg(feature = "cli")]
impl CounterpartError {
    fn diagnostic(self, check: &DeferredRetypeCheck, name: &str) -> LocatedError {
        let target = module_path_surface(&check.to);
        let message = match self {
            Self::Missing => format!(
                "`retype` target module `{target}` has no `nominal type {name}` to match \
                 `{}`'s — every retyped newtype needs a same-named counterpart",
                module_path_surface(&check.from),
            ),
            Self::NotPositional => format!(
                "`retype` cannot use `{target}.{name}` as a nominal type. Each alias must \
                 forward each type parameter once, in order, with its original kind",
            ),
        };
        LocatedError {
            file_path: check.dep_file_path.clone(),
            error: Error::dep(check.span, message),
        }
    }
}

/// Follow re-exports to the module where the payload is defined. An alias
/// must preserve the argument positions and kinds at each step. Missing or
/// cyclic targets remain distinct from a known loss of parameter identity.
#[cfg(feature = "cli")]
fn resolve_retyped_counterpart<'a>(
    to_module: &'a Module<Surface>,
    name: &str,
    all: &'a [(PathBuf, Module<Surface>)],
) -> Result<(DeclaredRetypeNominal<'a>, &'a Module<Surface>), CounterpartError> {
    let mut module = to_module;
    let mut selected = name.to_owned();
    let mut forwarded: Option<&[TypeParam]> = None;
    let same_shape = |left: &[TypeParam], right: &[TypeParam]| {
        left.iter()
            .map(TypeParam::effective_kind)
            .eq(right.iter().map(TypeParam::effective_kind))
    };
    let mut seen: Vec<Vec<String>> = Vec::new();
    loop {
        if let Some(nominal) = declared_retype_nominals(module)
            .into_iter()
            .find(|nominal| nominal.name() == selected)
        {
            if let Some(params) = forwarded
                && !same_shape(params, nominal.type_params())
            {
                return Err(CounterpartError::NotPositional);
            }
            return Ok((nominal, module));
        }
        let key: Vec<String> = module
            .path
            .segments
            .iter()
            .map(|s| s.name.clone())
            .collect();
        if seen.contains(&key) {
            return Err(CounterpartError::Missing);
        }
        seen.push(key);
        let selected_import = module.imports.iter().find_map(|import| {
            let crate::ast::ImportKind::Selective { items, from } = &import.kind else {
                return None;
            };
            let item = items
                .iter()
                .find(|item| item.as_local_name() == Some(selected.as_str()))?;
            Some((from, item.as_name()?))
        });
        let origin = if let Some((origin, source)) = selected_import {
            selected = source.to_owned();
            origin
        } else {
            let (origin, params) = identity_reexport_origin(module, &selected)?;
            if forwarded.is_some_and(|prior| !same_shape(prior, params)) {
                return Err(CounterpartError::NotPositional);
            }
            forwarded = Some(params);
            origin
        };
        module = all
            .iter()
            .find(|(_p, m)| m.path.segments == origin.segments)
            .map(|(_p, m)| m)
            .ok_or(CounterpartError::Missing)?;
    }
}

#[cfg(feature = "cli")]
fn identity_reexport_origin<'a>(
    module: &'a Module<Surface>,
    name: &str,
) -> Result<(&'a crate::ast::ModulePath, &'a [TypeParam]), CounterpartError> {
    let alias = module
        .items
        .iter()
        .find_map(|item| match item {
            Item::TypeAlias(alias) if alias.vis.is_pub() && alias.name == name => Some(alias),
            _ => None,
        })
        .ok_or(CounterpartError::Missing)?;
    let Type::Path { segments, .. } = alias.type_body() else {
        return Err(CounterpartError::Missing);
    };
    let [qualifier, target_name] = segments.as_slice() else {
        return Err(CounterpartError::Missing);
    };
    if target_name.as_str() != name {
        return Err(CounterpartError::Missing);
    }
    let path = module
        .imports
        .iter()
        .find_map(|import| match &import.kind {
            crate::ast::ImportKind::Qualified { path, alias: local }
                if local == qualifier.as_str() =>
            {
                Some(path)
            }
            _ => None,
        })
        .ok_or(CounterpartError::Missing)?;
    alias
        .positional_target()
        .ok_or(CounterpartError::NotPositional)?;
    Ok((path, &alias.type_params))
}

/// One declared dependency, surfaced for the `kio dep` command: its
/// `<local>.dep.kio` path and the parsed declaration (local name +
/// `source { … }` origin). This is the command-level read the `kio dep`
/// subcommand uses to enumerate, filter, and re-pin dependencies; the
/// analysis pipeline never consumes it (it walks materialized files).
#[cfg(feature = "cli")]
pub struct DeclaredDependency {
    pub dep_file_path: PathBuf,
    pub dependency: crate::ast::DependencyFile<Surface>,
}

/// Read and parse every `<local>.dep.kio` declared at the package rooted
/// at `root`, returning each one's file path and parsed declaration. The
/// canonicalized order is the file-name-sorted walk order. Empty when the
/// package declares no dependencies. Update uses the declaration's
/// `(url, ref)` to re-pin each selected Git dependency.
#[cfg(feature = "cli")]
pub fn read_dependency_files(root: &Path) -> Result<Vec<DeclaredDependency>, LocatedError> {
    Ok(PreparedFetch::for_update(root, None)?.into_declarations())
}

/// The local name of every `<local>.dep.kio` dependency declared at the
/// package rooted at `root`. Each name is the leading path segment under
/// which [`materialize_dependencies`] re-roots that dependency's modules,
/// so a module path whose first segment is one of these names belongs to
/// a dependency rather than to the consumer's own source.
///
/// This is a command-level read of the dependency declarations, the same
/// place [`materialize_dependencies`] reads them; the analysis pipeline
/// stays dependency-agnostic. `kio test` calls it to scope its equiv run
/// to the consumer's own modules (see [`specs/cli.md`](../../specs/cli.md)
/// § `kio test`). Returns an empty set when the package declares no
/// dependencies.
#[cfg(feature = "cli")]
pub fn dependency_local_names(
    root: &Path,
) -> Result<std::collections::BTreeSet<String>, LocatedError> {
    let root = canonicalize(root).map_err(|source| LocatedError {
        file_path: root.to_path_buf(),
        error: Error::internal(
            Span::new(0, 0),
            format!(
                "cannot resolve package root `{}`: {source}",
                DisplayPath(root)
            ),
        ),
    })?;
    let parsed = parse_package_files(&root, &SourceOverlay::empty())
        .map_err(|walk_err| walk_err.into_located())?;
    Ok(parsed
        .dep_files
        .iter()
        .map(|(_, dependency)| dependency.name.clone())
        .collect())
}

/// Every mutable visibility handle an item carries, for re-rooting each
/// `pub(P)` restriction when a dependency is materialized under the
/// consumer. An item may carry **more than one** visibility: a `newtype`'s
/// `constructor`/`projector` members and a `rec`-group's members each carry
/// their own, and each may legally be `pub(<module-path>)` (see
/// [`specs/language.md`](../../specs/language.md) § Visibility). Returning
/// them all — not just the item's own — is what keeps a member restriction
/// re-rooted alongside the module: a missed member `vis` would keep a bare
/// pre-materialization path that no longer prefixes the re-rooted module.
#[cfg(feature = "cli")]
fn item_visibilities_mut<P: Phase>(item: &mut Item<P>) -> Vec<&mut crate::ast::Visibility> {
    match item {
        Item::FnDef(d) => vec![&mut d.vis],
        Item::TypeAlias(a) => vec![&mut a.vis],
        Item::Newtype(d) => vec![&mut d.vis, &mut d.constructor.vis, &mut d.projector.vis],
        Item::Labels(d, _) => nominal_group_visibilities_mut(d),
        Item::Macro(s, _) => vec![&mut s.vis],
        Item::Op(d, _) => vec![&mut d.vis],
        Item::VariadicOperator(d, _) => vec![&mut d.vis],
        Item::LiteralAlias(l, _) => vec![&mut l.vis],
        Item::RecGroup(g, _) => g.members.iter_mut().map(|m| &mut m.vis).collect(),
        Item::TypeRecGroup(g) => g
            .members
            .iter_mut()
            .flat_map(|member| match member {
                crate::ast::TypeRecMember::TypeAlias(alias) => vec![&mut alias.vis],
                crate::ast::TypeRecMember::Newtype(newtype) => vec![
                    &mut newtype.vis,
                    &mut newtype.constructor.vis,
                    &mut newtype.projector.vis,
                ],
                crate::ast::TypeRecMember::Labels(labels, _) => {
                    nominal_group_visibilities_mut(labels)
                }
            })
            .collect(),
        Item::Equiv(_, _) | Item::HostType(_) | Item::HostFn(_) => Vec::new(),
    }
}

#[cfg(feature = "cli")]
fn nominal_group_visibilities_mut<P: Phase>(
    declaration: &mut crate::ast::Labels<P>,
) -> Vec<&mut crate::ast::Visibility> {
    let mut visibilities = vec![&mut declaration.vis];
    for entry in declaration.entries.iter_mut().chain(
        declaration
            .type_alias_arms
            .iter_mut()
            .flatten()
            .flat_map(|arm| &mut arm.entries),
    ) {
        if let Some(members) = &mut entry.members {
            visibilities.extend([&mut members.constructor.vis, &mut members.projector.vis]);
        }
    }
    visibilities
}

/// Prepend the dependency's local name as a new leading segment of a
/// module path, namespacing it under the dependency. Applied to a
/// dependency module's own declaration (`mod app;` → `<local>/app`)
/// and to each intra-dependency module-path reference (`import helper { … }`
/// → `import <local>/helper(…);`) so a re-rooted module's
/// references still resolve to its sibling modules.
#[cfg(feature = "cli")]
fn reroot_module_path(path: &mut crate::ast::ModulePath, local_name: &str) {
    path.segments.insert(
        0,
        crate::ast::PathSegment {
            name: local_name.to_owned(),
            span: path.span,
        },
    );
}

#[cfg(feature = "cli")]
fn reroot_visibility(visibility: &mut crate::ast::Visibility, local_name: &str) {
    if let crate::ast::Visibility::PublicIn(path) = visibility {
        reroot_module_path(path, local_name);
    }
}

#[cfg(feature = "cli")]
fn reroot_newtype_visibilities(newtype: &mut crate::ast::Newtype<Surface>, local_name: &str) {
    reroot_visibility(&mut newtype.vis, local_name);
    reroot_visibility(&mut newtype.constructor.vis, local_name);
    reroot_visibility(&mut newtype.projector.vis, local_name);
}

/// A resolved `rehost` target: the re-rooted dependency module `from`
/// and the consumer module `to` that provides replacements for its host
/// items. The rewrite is purely local — it rebinds `from`'s own host
/// declarations onto `to` (see [`apply_rehost`]) and touches no other
/// module — so it needs only the two paths, not a cross-module census of
/// the host names involved.
#[cfg(feature = "cli")]
struct RehostTarget {
    from: crate::ast::ModulePath,
    to: crate::ast::ModulePath,
    span: crate::span::Span,
}

#[cfg(feature = "cli")]
fn validate_rehost_selectors(declarations: &[crate::ast::RehostDecl]) -> Result<(), Error> {
    let mut first_selectors = BTreeMap::new();
    for declaration in declarations {
        let key = declaration
            .from
            .segments
            .iter()
            .map(|segment| segment.name.as_str())
            .collect::<Vec<_>>();
        if let Some(first_span) = first_selectors.insert(key, declaration.span) {
            let source = module_path_surface(&declaration.from);
            return Err(Error::dep(
                declaration.span,
                format!("`rehost` source module `{source}` is selected more than once"),
            )
            .with_secondary(first_span, format!("`{source}` was first selected here"))
            .with_help(
                "each dependency module may be selected by one `rehost` statement; remove the repeated selector or select disjoint modules",
            ));
        }
    }
    Ok(())
}

/// Apply a dependency's `rehost` statements to one re-rooted module.
///
/// The rewrite is **local**: it touches only the module named by a
/// `rehost <from> to <to>`'s `from`, and leaves every other module —
/// including ones that import this module's rebound items — untouched.
/// Each `host` declaration the `from` module makes is replaced by an
/// ordinary item that forwards to the consumer's provider `to`:
///
/// - a `host type T` becomes `pub type T = <p>.T` (a transparent alias to
///   the provider's type, where `<p>` is a fresh qualified import of `to`).
///   The provider type's `role(...)`, if any, is inherited by the alias at
///   typecheck time (see [`register_alias_inherited_roles`]), so a literal
///   the original host type received still resolves through the alias.
/// - a `host fn f(..) -> R` becomes `pub fn f(..) -> R { <p>.f(..) }` (a
///   one-layer forwarding wrapper).
///
/// Because the rewritten items are *exported declarations* (not imports),
/// a module that does `import <from>(T);` resolves the name through the
/// alias / wrapper with no redirect — which is why the importer-rewrite
/// the old drop-and-redirect form needed is gone. The `to` path is a
/// consumer module written as-is: this runs *after* re-rooting precisely
/// so the injected qualified import is not itself re-rooted under the
/// dependency.
#[cfg(feature = "cli")]
fn apply_rehost<'a>(
    module: &mut crate::ast::Module,
    targets: &'a [RehostTarget],
) -> Option<&'a RehostTarget> {
    use crate::ast::{Import, ImportKind, Item};

    // At most one `rehost` names this module as its `from`.
    let target = targets
        .iter()
        .find(|t| t.from.segments == module.path.segments)?;
    if !module
        .items
        .iter()
        .any(|item| matches!(item, Item::HostType(_) | Item::HostFn(_)))
    {
        return None;
    }

    let provider_alias = fresh_provider_alias(module, &target.to);
    for item in &mut module.items {
        match item {
            Item::HostType(h) => *item = Item::TypeAlias(host_type_to_alias(h, &provider_alias)),
            Item::HostFn(h) => *item = Item::FnDef(host_fn_to_wrapper(h, &provider_alias)),
            _ => {}
        }
    }
    module.imports.push(Import {
        trailing_trivia: Vec::new(),
        kind: ImportKind::Qualified {
            path: target.to.clone(),
            alias: provider_alias,
        },
        span: target.span,
        leading_trivia: Vec::new(),
    });
    Some(target)
}

/// A qualified-import alias for the provider module `to` that does not
/// collide with any name already bound in `module` — a top-level
/// declaration or another import alias. The base is the provider path's
/// exact path bytes encoded as a lowercase word; on a clash an `_nN`
/// freshness word is appended until the name is free, so the injected
/// `import <to> as <alias>;` resolves unambiguously regardless of what the
/// rehosted dependency module happens to name.
#[cfg(feature = "cli")]
fn fresh_provider_alias(module: &crate::ast::Module, to: &crate::ast::ModulePath) -> String {
    use crate::ast::{ImportKind, Item};

    let mut bound: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for item in &module.items {
        match item {
            Item::FnDef(d) => {
                bound.insert(d.name.as_str());
            }
            Item::RecGroup(group, _) => {
                for member in &group.members {
                    bound.insert(member.name.as_str());
                }
            }
            Item::TypeRecGroup(group) => {
                for member in &group.members {
                    match member {
                        crate::ast::TypeRecMember::TypeAlias(alias) => {
                            bound.insert(alias.name.as_str());
                        }
                        crate::ast::TypeRecMember::Newtype(newtype) => {
                            bound.insert(newtype.name.as_str());
                        }
                        crate::ast::TypeRecMember::Labels(labels, _) => {
                            if let Some(name) = &labels.type_alias_name {
                                bound.insert(name.as_str());
                            }
                        }
                    }
                }
            }
            Item::TypeAlias(a) => {
                bound.insert(a.name.as_str());
            }
            Item::LiteralAlias(a, _) => {
                bound.insert(a.name.as_str());
            }
            Item::Newtype(d) => {
                bound.insert(d.name.as_str());
            }
            Item::HostType(h) => {
                bound.insert(h.name.as_str());
            }
            Item::HostFn(h) => {
                bound.insert(h.name.as_str());
            }
            Item::Macro(s, _) => {
                bound.insert(s.name.as_str());
            }
            // These declarations introduce no ordinary value-shaped name.
            Item::Labels(_, _)
            | Item::Equiv(_, _)
            | Item::Op(_, _)
            | Item::VariadicOperator(_, _) => {}
        }
    }
    for u in &module.imports {
        match &u.kind {
            ImportKind::Selective { items, .. } => {
                for it in items {
                    if let Some(name) = it.as_local_name() {
                        bound.insert(name);
                    }
                }
            }
            ImportKind::Qualified { alias, .. } => {
                bound.insert(alias.as_str());
            }
            ImportKind::Intrinsics | ImportKind::Comptime => {}
        }
    }

    let path = to
        .segments
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join("/");
    let base = format!("_rehost_{}", crate::naming::encode_name_component(&path));
    if !bound.contains(base.as_str()) {
        return base;
    }
    let mut n = 2u32;
    loop {
        let candidate = crate::naming::indexed_name(&base, n);
        if !bound.contains(candidate.as_str()) {
            return candidate;
        }
        n += 1;
    }
}

/// Rewrite a `host type T[..]` into the transparent alias
/// `pub type T[..] = <provider>.T[..]`. The alias keeps the host type's
/// own type parameters and applies them to the provider's type so a
/// parametric host type (`host type Box[T]`) rebinds correctly
/// (`pub type Box[T] = <provider>.Box[T]`).
#[cfg(feature = "cli")]
fn host_type_to_alias(h: &crate::ast::HostType, provider_alias: &str) -> crate::ast::TypeAlias {
    reexport_type_alias(
        &h.name,
        &h.type_params,
        crate::ast::Visibility::Public,
        provider_alias,
        h.meta.span,
    )
}

/// A generated reference to each parameter must still denote its own
/// position even when a later group used the same spelling. Reserve
/// distinct written names before allocating names for repeated binders.
#[cfg(feature = "cli")]
fn forwarding_type_params(params: &[TypeParam]) -> Vec<TypeParam> {
    let mut occupied = params
        .iter()
        .map(|p| p.name.clone())
        .collect::<std::collections::HashSet<_>>();
    let mut seen = std::collections::HashSet::new();
    params
        .iter()
        .map(|param| {
            if seen.insert(&param.name) {
                return param.clone();
            }
            let name = crate::naming::fresh_name_with(&param.name, |n| occupied.contains(n));
            occupied.insert(name.clone());
            param.renamed(name)
        })
        .collect()
}

/// Forward each group to the provider in order. A later group can
/// shadow an earlier binder, but the call needs both arguments.
#[cfg(feature = "cli")]
fn host_fn_to_wrapper(h: &crate::ast::HostFn, provider_alias: &str) -> crate::ast::FnDef {
    use crate::ast::{
        Expr, FnDef, HostFnParam, Meta, Param, Purity, Signature, SignatureParam, Visibility,
    };

    let span = h.meta.span;
    let params = h
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| match p {
            HostFnParam::Type(tp) => SignatureParam::Type(tp.clone()),
            HostFnParam::Value(vp) => SignatureParam::Value(Param {
                name: vp.name.clone().unwrap_or_else(|| format!("p{i}")),
                ty: Some(vp.ty.clone()),
                pattern: None,
                meta: vp.meta.clone(),
            }),
        })
        .collect();
    let mut sig = Signature::from_parts(params, h.param_groups.clone());
    let mut ret = h.ret.clone();
    crate::pass::alpha_normalize::normalize_forwarding_signature(&mut sig, &mut ret, span);
    let callee = Expr::Path {
        occurrence: Default::default(),
        segments: vec![
            crate::ast::PathSegment::synth(provider_alias.to_owned(), span),
            crate::ast::PathSegment::synth(h.name.clone(), span),
        ],
        meta: Meta::new(span),
        ext: (),
    };
    let body = sig.forward_call(callee, span, || None);
    FnDef {
        vis: Visibility::Public,
        purity: Purity::Impure,
        name: h.name.clone(),
        sig,
        ret,
        ret_elided: false,
        body,
        meta: Meta::new(span),
        doc: None,
    }
}

/// Build the visibility-preserving re-export alias
/// `pub(<scope>) type <name>[..] = <counterpart_alias>.<name>[..]` a
/// `retype` injects so a remapped `newtype` remains importable from exactly
/// the source declaration's re-rooted scope. The alias is transparent (it
/// unfolds to the counterpart's type), so it preserves the counterpart's
/// identity-exact nominal — a consumer importing `<name>` from this module
/// gets the one shared type, not a fresh nominal. A parametric newtype
/// re-exports as `pub type Box[A] = <alias>.Box[A]`, applying its own
/// binders to the counterpart (mirroring [`host_type_to_alias`]); the
/// universal-binder arity matches the counterpart's by construction
/// ([`validate_retype_congruence`] rejects a mismatch).
#[cfg(feature = "cli")]
fn reexport_type_alias(
    name: &str,
    type_params: &[crate::ast::TypeParam],
    visibility: crate::ast::Visibility,
    counterpart_alias: &str,
    span: crate::span::Span,
) -> crate::ast::TypeAlias {
    let type_params = forwarding_type_params(type_params);
    let args = type_params
        .iter()
        .map(|tp| crate::ast::Type::synth_path(vec![tp.name.clone()], Vec::new(), span))
        .collect();
    let body = crate::ast::Type::synth_path(
        vec![counterpart_alias.to_owned(), name.to_owned()],
        args,
        span,
    );
    crate::ast::TypeAlias {
        vis: visibility,
        name: name.to_owned(),
        name_span: span,
        type_params,
        body,
        meta: crate::ast::Meta::new(span),
        editable_span: None,
        doc: None,
    }
}

/// The `/`-joined surface spelling of a module path, for diagnostics.
#[cfg(feature = "cli")]
fn module_path_surface(path: &crate::ast::ModulePath) -> String {
    path.segments
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

/// A resolved `retype` target: the re-rooted dependency module `from`, the
/// newtype names it declares that this statement remaps, and the consumer
/// module `to` that holds the same-named counterparts. Computed once per
/// dependency so the rewrite can both drop a module's matched newtype
/// declarations and redirect *other* modules' imports of those names to
/// the counterpart module.
#[cfg(feature = "cli")]
struct RetypeTarget {
    from: crate::ast::ModulePath,
    newtype_names: std::collections::BTreeSet<String>,
    to: crate::ast::ModulePath,
    span: crate::span::Span,
}

#[cfg(all(test, feature = "cli"))]
fn declared_newtypes(module: &crate::ast::Module<Surface>) -> Vec<&crate::ast::Newtype<Surface>> {
    let mut newtypes = Vec::new();
    for item in &module.items {
        crate::pass::resolve::for_each_item_declaration(item, |declaration| {
            if let Some(newtype) = declaration.newtype() {
                newtypes.push(newtype);
            }
        });
    }
    newtypes
}

#[cfg(all(test, feature = "cli"))]
fn declared_newtype<'a>(
    module: &'a crate::ast::Module<Surface>,
    name: &str,
) -> Option<&'a crate::ast::Newtype<Surface>> {
    declared_newtypes(module)
        .into_iter()
        .find(|newtype| newtype.name == name)
}

/// An ordinary nominal declaration or the explicit label entry that creates it.
#[cfg(feature = "cli")]
#[derive(Clone, Debug)]
enum DeclaredRetypeNominal<'a> {
    Newtype(&'a crate::ast::Newtype<Surface>),
    #[cfg(feature = "surface")]
    Label {
        owner: &'a crate::ast::Labels<Surface>,
        entry: &'a crate::ast::LabelEntry<Surface>,
        name: String,
    },
}

#[cfg(feature = "cli")]
impl DeclaredRetypeNominal<'_> {
    fn name(&self) -> &str {
        match self {
            Self::Newtype(newtype) => &newtype.name,
            #[cfg(feature = "surface")]
            Self::Label { name, .. } => name,
        }
    }

    fn visibility(&self) -> &crate::ast::Visibility {
        match self {
            Self::Newtype(newtype) => &newtype.vis,
            #[cfg(feature = "surface")]
            Self::Label { owner, .. } => &owner.vis,
        }
    }

    #[cfg(feature = "surface")]
    fn label(&self) -> Option<&str> {
        match self {
            Self::Newtype(_) => None,
            #[cfg(feature = "surface")]
            Self::Label { entry, .. } => Some(&entry.name),
        }
    }

    fn declaration(&self) -> std::borrow::Cow<'_, crate::ast::Newtype<Surface>> {
        match self {
            Self::Newtype(newtype) => std::borrow::Cow::Borrowed(newtype),
            #[cfg(feature = "surface")]
            Self::Label { owner, entry, name } => std::borrow::Cow::Owned(
                crate::pass::nominal_declarations::label_nominal_declaration(
                    owner,
                    entry,
                    name.clone(),
                    entry.payload.clone(),
                ),
            ),
        }
    }

    fn snapshot(&self) -> RetypedNewtypeSnapshot {
        RetypedNewtypeSnapshot {
            declaration: self.declaration().into_owned(),
        }
    }

    fn type_params(&self) -> &[TypeParam] {
        match self {
            Self::Newtype(newtype) => &newtype.type_params,
            #[cfg(feature = "surface")]
            Self::Label { entry, .. } => &entry.type_params,
        }
    }

    fn reexport(&self, counterpart_alias: &str) -> crate::ast::TypeAlias<Surface> {
        let (name_span, meta, doc) = match self {
            Self::Newtype(newtype) => (newtype.name_span, &newtype.meta, &newtype.doc),
            #[cfg(feature = "surface")]
            Self::Label { owner, entry, .. } => (entry.name_span, &entry.meta, &owner.doc),
        };
        let mut alias = reexport_type_alias(
            self.name(),
            self.type_params(),
            self.visibility().clone(),
            counterpart_alias,
            meta.span,
        );
        alias.name_span = name_span;
        alias.meta = meta.clone();
        alias.doc = doc.clone();
        alias
    }
}

#[cfg(feature = "cli")]
fn declared_retype_nominals(module: &Module<Surface>) -> Vec<DeclaredRetypeNominal<'_>> {
    let mut nominals = Vec::new();
    for item in &module.items {
        crate::pass::resolve::for_each_item_declaration(item, |declaration| {
            if let Some(newtype) = declaration.newtype() {
                nominals.push(DeclaredRetypeNominal::Newtype(newtype));
            }
            #[cfg(feature = "surface")]
            {
                use crate::pass::resolve::TopLevelDeclaration;
                let owner = match declaration {
                    TopLevelDeclaration::Item(Item::Labels(labels, _))
                    | TopLevelDeclaration::TypeRecMember(crate::ast::TypeRecMember::Labels(
                        labels,
                        _,
                    )) => labels,
                    _ => return,
                };
                for entry in owner.arms_in_source_order().flatten() {
                    nominals.push(DeclaredRetypeNominal::Label {
                        owner,
                        entry,
                        name: entry.name.clone(),
                    });
                }
            }
        });
    }
    nominals
}

/// One statement's written nominal occurrences, before output construction.
#[cfg(feature = "cli")]
#[derive(Debug)]
struct ResolvedRetypeSelection<'decl, 'module> {
    declaration: &'decl crate::ast::RetypeDecl,
    newtypes: Vec<DeclaredRetypeNominal<'module>>,
}

/// Resolve and validate this dependency file's `retype` selectors once.
///
/// The selector relation is a partial function from an exact re-rooted source
/// nominal: a module-form statement claims every newtype actually declared by
/// that module, while a per-type statement claims its one named newtype. Any
/// second claim is rejected at the later statement with the first statement as
/// secondary context, before the caller constructs or writes dependency output.
#[cfg(feature = "cli")]
fn resolve_retype_selections<'decl, 'module>(
    local_name: &str,
    declarations: &'decl [crate::ast::RetypeDecl],
    modules: &'module [(PathBuf, crate::ast::Module<Surface>)],
) -> Result<Vec<ResolvedRetypeSelection<'decl, 'module>>, Error> {
    let mut sources: BTreeMap<Vec<String>, BTreeMap<String, Vec<DeclaredRetypeNominal<'module>>>> =
        BTreeMap::new();
    for (_file_path, module) in modules {
        let key = std::iter::once(local_name.to_owned())
            .chain(
                module
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.name.clone()),
            )
            .collect();
        let mut newtypes: BTreeMap<String, Vec<DeclaredRetypeNominal<'module>>> = BTreeMap::new();
        for newtype in declared_retype_nominals(module) {
            newtypes
                .entry(newtype.name().to_owned())
                .or_default()
                .push(newtype);
        }
        sources.insert(key, newtypes);
    }

    let mut first_selectors: BTreeMap<(Vec<String>, String), crate::span::Span> = BTreeMap::new();
    let mut resolved = Vec::with_capacity(declarations.len());
    for declaration in declarations {
        let from_key = declaration
            .from
            .segments
            .iter()
            .map(|segment| segment.name.clone())
            .collect::<Vec<_>>();
        let Some(source_newtypes) = sources.get(&from_key) else {
            return Err(Error::dep(
                declaration.span,
                format!(
                    "`retype` source module `{}` is not a module of dependency `{local_name}`",
                    module_path_surface(&declaration.from)
                ),
            ));
        };

        let selected = match &declaration.type_name {
            Some(name) => {
                let Some(newtypes) = source_newtypes.get(name).cloned() else {
                    return Err(Error::dep(
                        declaration.span,
                        format!(
                            "`retype` source module `{}` declares no `nominal type {name}`",
                            module_path_surface(&declaration.from)
                        ),
                    ));
                };
                newtypes
            }
            None => source_newtypes.values().flatten().cloned().collect(),
        };

        // Selector overlap counts written retype statements, not repeated
        // declarations within one source. Those occurrences remain in the
        // snapshot and original-source legality check.
        for name in selected
            .iter()
            .map(DeclaredRetypeNominal::name)
            .collect::<BTreeSet<_>>()
        {
            let key = (from_key.clone(), name.to_owned());
            if let Some(first_span) = first_selectors.get(&key).copied() {
                let exact_name = format!("{}.{}", module_path_surface(&declaration.from), name);
                return Err(Error::dep(
                    declaration.span,
                    format!("`retype` source newtype `{exact_name}` is selected more than once"),
                )
                .with_secondary(
                    first_span,
                    format!("`{exact_name}` was first selected here"),
                )
                .with_help(
                    "each exact source newtype may be selected by one `retype` statement; remove \
                     one of the overlapping statements or use disjoint per-type selectors",
                ));
            }
            first_selectors.insert(key, declaration.span);
        }

        resolved.push(ResolvedRetypeSelection {
            declaration,
            newtypes: selected,
        });
    }
    Ok(resolved)
}

/// A cycle among dependency declarations is a reason to select them
/// together. It need not be an import cycle between their modules.
#[cfg(feature = "cli")]
impl PreparedFetch<'_> {
    pub(crate) fn partial_selection_warnings(&self, action: &str) -> Vec<String> {
        let Some(only) = self.only else {
            return Vec::new();
        };
        let parsed = &self.parsed;
        let declarations = &parsed.dep_files;
        let indices = declarations
            .iter()
            .enumerate()
            .map(|(i, (_, d))| (d.name.as_str(), i))
            .collect::<BTreeMap<_, _>>();
        let refs = declarations
            .iter()
            .map(|(_, d)| {
                d.retype
                    .iter()
                    .map(|r| &r.to)
                    .chain(d.rehost.iter().map(|r| &r.to))
                    .filter_map(|path| match path.segments.as_slice() {
                        [dep, _, ..] => indices.get(dep.name.as_str()).copied(),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut warnings = Vec::new();
        for group in crate::pass::resolve::strongly_connected_components(&refs, |_| true) {
            let names = group
                .iter()
                .map(|&i| declarations[i].1.name.as_str())
                .collect::<Vec<_>>();
            let selected = names
                .iter()
                .copied()
                .filter(|name| only.contains(*name))
                .collect::<Vec<_>>();
            if !selected.is_empty() && selected.len() != names.len() {
                warnings.push(format!(
                    "selecting only `{}` can leave related dependencies out of step. \
                     The rules for `{}` refer back to each other. \
                     To select the whole group, use `kio dep {action} {}`",
                    selected.join("`, `"),
                    names.join("`, `"),
                    names.join(" ")
                ));
            }
        }

        warnings
    }
}

// Report a skipped rule only when the selected rewrite uses the type
// that the installed module itself still declares.
#[cfg(feature = "cli")]
fn pending_retypes(
    parsed: &ParsedPackage,
    only: &BTreeSet<String>,
    graph: &RetypeGraph,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let declarations = &parsed.dep_files;
    let mut used = BTreeMap::<String, BTreeSet<&str>>::new();
    for ((_, name), target) in &graph.edges {
        used.entry(module_path_surface(target))
            .or_default()
            .insert(name);
    }
    let mut installed = BTreeMap::new();
    for (_, module) in &parsed.modules {
        let path = module_path_surface(&module.path);
        if let Some(names) = used.get(&path) {
            let present = declared_retype_nominals(module)
                .into_iter()
                .filter(|d| names.contains(d.name()))
                .map(|d| d.name().to_owned())
                .collect::<BTreeSet<_>>();
            installed.insert(path, present);
        }
    }
    for (_, dep) in declarations {
        if only.contains(&dep.name) {
            continue;
        }
        for rule in &dep.retype {
            let from = module_path_surface(&rule.from);
            let Some(names) = installed.get(&from) else {
                continue;
            };
            let name = match &rule.type_name {
                Some(name) => names.get(name),
                None => names.first(),
            };
            if let Some(name) = name {
                warnings.push(format!(
                    "the installed module still defines `{from}.{name}`. \
                     The rule in `{}.dep.kio` that maps it to `{}.{name}` only applies when you select `{}`",
                    dep.name, module_path_surface(&rule.to), dep.name,
                ));
            }
        }
    }
    warnings
}

/// Only a selected nominal or a confirmed installed forward is an edge.
/// A module selector cannot redirect another type that happens to share
/// the same module. Cache the result of each exact (module, name) walk.
#[cfg(feature = "cli")]
#[derive(Default)]
struct RetypeGraph {
    edges: BTreeMap<(String, String), crate::ast::ModulePath>,
    terminals: BTreeMap<(String, String), Option<crate::ast::ModulePath>>,
    #[cfg(test)]
    declaration_visits: usize,
    #[cfg(test)]
    edge_lookups: usize,
}

#[cfg(feature = "cli")]
impl RetypeGraph {
    fn insert<'a>(
        &mut self,
        from: &crate::ast::ModulePath,
        to: &crate::ast::ModulePath,
        names: impl IntoIterator<Item = &'a str>,
    ) {
        #[cfg(test)]
        {
            self.declaration_visits += 1;
        }
        let module = module_path_surface(from);
        for name in names {
            self.edges
                .insert((module.clone(), name.to_owned()), to.clone());
        }
    }

    /// A retained module can already forward directly to a shared type.
    /// The installed alias tells us where. Only use it as a shortcut if
    /// the saved declaration confirms that this was a nominal, rather
    /// than an ordinary re-export. Otherwise keep the written import.
    fn add_installed_forwards(
        &mut self,
        root: &Path,
        parsed: &ParsedPackage,
        selected: &BTreeSet<String>,
    ) {
        let remapped = root.join(crate::file_kind::REMAPPED);
        let originals = root.join(crate::file_kind::ORIGINALS);
        let retained = parsed
            .modules
            .iter()
            .filter_map(|(path, module)| {
                let relative = path.strip_prefix(&remapped).ok()?;
                (!selected.contains(&module.path.segments.first()?.name)).then(|| {
                    (
                        module_path_surface(&module.path),
                        (originals.join(relative), module),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        let mut pending = self
            .edges
            .iter()
            .map(|((_, name), target)| (module_path_surface(target), name.clone()))
            .collect::<Vec<_>>();
        let mut visited = BTreeSet::new();
        let mut listings = BTreeMap::new();
        let mut saved = BTreeMap::new();
        while let Some((path, name)) = pending.pop() {
            let Some((original, module)) = retained.get(&path) else {
                continue;
            };
            if !visited.insert((path.clone(), name.clone())) {
                continue;
            }
            let Ok((to, _)) = identity_reexport_origin(module, &name) else {
                continue;
            };
            let declared = saved.entry(path.clone()).or_insert_with(|| {
                Self::saved_nominal_names(root, original, module, &mut listings).unwrap_or_default()
            });
            if declared.contains(&name) {
                pending.push((module_path_surface(to), name.clone()));
                self.edges.insert((path, name), to.clone());
            }
        }
    }

    // An unselected original is optional evidence. Never follow links,
    // cross a nested package, or consult the upstream source to recover it.
    fn saved_nominal_names(
        root: &Path,
        path: &Path,
        installed: &Module<Surface>,
        listings: &mut BTreeMap<PathBuf, BTreeSet<std::ffi::OsString>>,
    ) -> Option<BTreeSet<String>> {
        crate::path_comparison::check_output_entry(root, path, listings).ok()?;
        if !fs::symlink_metadata(path).ok()?.is_file() {
            return None;
        }
        for parent in path.ancestors().skip(1).take_while(|p| *p != root) {
            for name in listings.get(parent)? {
                if name.to_str().is_some_and(crate::file_kind::is_package_file)
                    && !fs::symlink_metadata(parent.join(name)).ok()?.is_dir()
                {
                    return None;
                }
            }
        }
        let text = fs::read_to_string(path).ok()?;
        let header = crate::pass::parser::parse_module_file_lazy(&text).ok()?;
        if header.module.path.segments != installed.path.segments[1..] {
            return None;
        }
        Some(
            declared_retype_nominals(&header.module)
                .into_iter()
                .map(|item| item.name().to_owned())
                .collect(),
        )
    }

    /// Selector overlap was checked against the actual declarations.
    /// Keep a cyclic chain's written imports so the cycle check can
    /// identify the offending rule in the resulting module graph.
    fn resolve_terminal(
        &mut self,
        start: &crate::ast::ModulePath,
        name: &str,
    ) -> crate::ast::ModulePath {
        let mut current = start;
        let mut seen = BTreeSet::new();
        let terminal = loop {
            let key = (module_path_surface(current), name.to_owned());
            if let Some(cached) = self.terminals.get(&key) {
                break cached.clone();
            }
            #[cfg(test)]
            {
                self.edge_lookups += 1;
            }
            let next = self.edges.get(&key);
            if !seen.insert(key) {
                break None;
            }
            match next {
                Some(target) => current = target,
                None => break Some(current.clone()),
            }
        };
        for key in seen {
            self.terminals.insert(key, terminal.clone());
        }
        terminal.unwrap_or_else(|| start.clone())
    }

    #[cfg(test)]
    fn work(&self) -> (usize, usize) {
        (self.declaration_visits, self.edge_lookups)
    }
}

/// Partition a set of remapped newtype names by the terminal module reached
/// by each exact identity. A later per-type hop may peel one name away from a
/// module-form hop, so one source statement can legitimately produce several
/// materialization targets.
#[cfg(feature = "cli")]
fn retype_chain_targets(
    to: &crate::ast::ModulePath,
    names: &std::collections::BTreeSet<String>,
    graph: &mut RetypeGraph,
) -> Vec<(crate::ast::ModulePath, std::collections::BTreeSet<String>)> {
    let mut targets: BTreeMap<
        Vec<String>,
        (crate::ast::ModulePath, std::collections::BTreeSet<String>),
    > = BTreeMap::new();
    for name in names {
        let origin = graph.resolve_terminal(to, name);
        let key = origin
            .segments
            .iter()
            .map(|segment| segment.name.clone())
            .collect();
        targets
            .entry(key)
            .or_insert_with(|| (origin, std::collections::BTreeSet::new()))
            .1
            .insert(name.clone());
    }
    targets.into_values().collect()
}

/// One retyped `newtype`'s `from`-side shape, snapshotted before
/// `apply_retype` drops the declaration. The congruence obligation
/// compares this against the `to`-side counterpart: the universal and
/// existential binder lists must match in arity and effective kind, and
/// the payloads must be structurally congruent modulo module paths (the
/// two binder lists seed the `Forall` alpha-equivalence so a polymorphic
/// dictionary payload `[A] A -> A` is not span-rejected).
#[cfg(feature = "cli")]
#[derive(Clone)]
struct RetypedNewtypeSnapshot {
    declaration: crate::ast::Newtype<Surface>,
}

/// A `retype`'s congruence obligation, captured during materialization for
/// validation **after every dependency is materialized**. The `to`
/// counterpart may be another dependency's module (the diamond `retype
/// <b>/<d'> to <d>;`) that is materialized *later* in the same run, so the
/// `from`-side payloads are recorded here (before the rewrite drops them)
/// and checked once the whole tree is on disk — order-independently.
#[cfg(feature = "cli")]
struct DeferredRetypeCheck {
    dep_file_path: PathBuf,
    span: crate::span::Span,
    from: crate::ast::ModulePath,
    to: crate::ast::ModulePath,
    /// Each retyped newtype's `from`-side shape, snapshotted before
    /// `apply_retype` drops the declaration.
    from_newtypes: Vec<RetypedNewtypeSnapshot>,
}

/// Check only cycles containing an import produced by a selected rewrite.
/// Ordinary import errors elsewhere still belong to the package checker.
#[cfg(feature = "cli")]
#[derive(Default)]
struct RemapImports {
    origins: BTreeMap<(String, String), (PathBuf, Span)>,
}

#[cfg(feature = "cli")]
impl RemapImports {
    fn record(
        &mut self,
        from: &crate::ast::ModulePath,
        to: &crate::ast::ModulePath,
        file: &Path,
        span: Span,
    ) {
        self.origins
            .entry((module_path_surface(from), module_path_surface(to)))
            .or_insert_with(|| (file.to_owned(), span));
    }

    fn check_cycles(&self, modules: &[(PathBuf, Module<Surface>)]) -> Result<(), LocatedError> {
        if self.origins.is_empty() {
            return Ok(());
        }
        let index = modules
            .iter()
            .enumerate()
            .map(|(i, (_, module))| (module_path_surface(&module.path), i))
            .collect::<BTreeMap<_, _>>();
        let edges = modules
            .iter()
            .map(|(_, module)| {
                module
                    .imports
                    .iter()
                    .filter_map(crate::ast::Import::target_module)
                    .filter_map(|target| index.get(&target).copied())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut component = vec![0; edges.len()];
        for (id, members) in crate::pass::resolve::strongly_connected_components(&edges, |_| true)
            .into_iter()
            .enumerate()
        {
            for member in members {
                component[member] = id;
            }
        }

        for ((from, to), (file, span)) in &self.origins {
            let (Some(&a), Some(&b)) = (index.get(from), index.get(to)) else {
                continue;
            };
            if component[a] == component[b] && edges[a].contains(&b) {
                return Err(LocatedError {
                    file_path: file.clone(),
                    error: Error::dep(*span, format!(
                        "making `{from}` import `{to}` creates an import cycle"
                    )).with_help("choose a provider that does not depend on the importing module, or move the shared declaration to a module both can import"),
                });
            }
        }
        Ok(())
    }
}

/// Type-only validation uses the complete dependency overlay because a
/// replacement provider may be materialized later in the same operation.
#[cfg(feature = "cli")]
#[derive(Default)]
struct DependencyValidationState {
    remap_imports: RemapImports,
    retype_checks: Vec<DeferredRetypeCheck>,
    rehost_roles: Vec<RehostRoleCheck>,
    has_selected_rehost: bool,
    source_modules: BTreeMap<String, (PathBuf, Module<Surface>)>,
    visibility_modules: Option<Vec<(PathBuf, Module<Surface>)>>,
    imports: Vec<RetypeImport>,
    pending: Vec<PendingDependencyMaterialization>,
    preview: Option<MaterializationPreview>,
}

#[cfg(feature = "cli")]
struct RehostRoleCheck {
    dep_file_path: PathBuf,
    span: Span,
    from: crate::ast::ModulePath,
    name: String,
    role: crate::ast::Role,
}

#[cfg(feature = "cli")]
fn validate_rehost_roles(
    checks: &[RehostRoleCheck],
    modules: &[(PathBuf, Module<Surface>)],
) -> Result<(), LocatedError> {
    if checks.is_empty() {
        return Ok(());
    }
    let roots = checks
        .iter()
        .map(|check| module_path_surface(&check.from))
        .collect();
    let projected = dependency_semantic_projection(modules, &BTreeMap::new(), roots);
    let package = dependency_projection_package(lower_dependency_type_projection(projected)?)?;
    let mut by_module = BTreeMap::<String, Vec<&RehostRoleCheck>>::new();
    for check in checks {
        by_module
            .entry(module_path_surface(&check.from))
            .or_default()
            .push(check);
    }
    for (path, checks) in by_module {
        let entry = package.module(&path).expect("rehost source was projected");
        let env = crate::pass::typecheck_core::ModuleEnv::build(
            &entry.module,
            None,
            None,
            Some(&package),
        )
        .map_err(|error| LocatedError {
            file_path: entry.file_path.clone(),
            error,
        })?;
        for check in checks {
            let ty = Type::synth_path(vec![check.name.clone()], Vec::new(), check.span);
            let actual = env.role_type_identity(&ty, false).map(|(role, _)| role);
            if actual != Some(check.role) {
                let actual = actual.map_or_else(
                    || "no literal role".to_owned(),
                    |role| format!("role({})", role.as_str()),
                );
                return Err(LocatedError {
                    file_path: check.dep_file_path.clone(),
                    error: Error::dep(
                        check.span,
                        format!(
                            "`rehost` replacement for `{path}.{}` requires role({}), but the replacement has {actual}",
                            check.name,
                            check.role.as_str(),
                        ),
                    )
                    .with_help("provide a type with the role declared by the dependency's host type"),
                });
            }
        }
    }
    Ok(())
}

#[cfg(feature = "cli")]
/// An access check for a written target or a generated import. Only
/// actual imports contribute edges to the module graph.
#[derive(Debug)]
struct RetypeImport {
    from: crate::ast::ModulePath,
    importer: crate::ast::ModulePath,
    to: crate::ast::ModulePath,
    name: String,
    span: Span,
}

#[cfg(feature = "cli")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum DependencyPublicationGate {
    RehostRoles,
    RetypeInterface,
}

#[cfg(feature = "cli")]
struct PendingDependencyMaterialization {
    gate: DependencyPublicationGate,
    dep_dir: PathBuf,
    original_dir: PathBuf,
    local_name: String,
    source_span: Span,
    writes: BTreeMap<PathBuf, String>,
    removals: Vec<PathBuf>,
}

#[cfg(feature = "cli")]
#[derive(Debug, Default)]
struct RetypeRewrite {
    imports: Vec<RetypeImport>,
}

/// Apply a dependency's `retype` statements to one re-rooted module,
/// exactly as [`apply_rehost`] does for host items but for `newtype`s:
///
/// 1. If the module is itself a `retype` target, replace public/scoped
///    matched `newtype` declarations at their original slots with ordinary
///    identity aliases through a fresh qualified counterpart import. Private
///    heads are dropped and selectively imported, so the module's
///    own code (its constructors, projectors, and any payload reference)
///    binds to the one shared nominal type instead of its own re-rooted
///    copy. Re-partition each residual recursive group into its minimal
///    legal declarations. An alias-only residual cycle, or an atomic
///    `labels` owner that would have to be split across residual components,
///    is rejected as a dependency error.
/// 2. Redirect the module's imports of retyped newtypes to the
///    counterpart — an intra-dependency `import <retyped module>(<Name>)`
///    becomes `import <counterpart>(<Name>)`. Non-retyped names in the
///    same import keep their original provider.
///
/// `to` paths are consumer modules, written as-is — this runs *after*
/// re-rooting, so the injected / redirected imports are not themselves
/// re-rooted under the dependency.
#[cfg(feature = "cli")]
fn apply_retype(
    module: &mut crate::ast::Module,
    targets: &[RetypeTarget],
) -> Result<RetypeRewrite, Error> {
    use crate::ast::{Import, ImportItem, ImportKind, Item};

    let mut rewrite = RetypeRewrite::default();
    let source_targets = targets
        .iter()
        .filter(|target| {
            target.from.segments == module.path.segments && !target.newtype_names.is_empty()
        })
        .collect::<Vec<_>>();
    if !source_targets.is_empty() {
        let mut selected_names = std::collections::BTreeSet::new();
        let mut reexports = BTreeMap::new();
        #[cfg(feature = "surface")]
        let mut label_names = BTreeSet::new();
        for target in &source_targets {
            selected_names.extend(target.newtype_names.iter().cloned());
            let public_names = declared_retype_nominals(module)
                .into_iter()
                .filter(|nominal| {
                    nominal.visibility().is_pub() && target.newtype_names.contains(nominal.name())
                })
                .map(|nominal| nominal.name().to_owned())
                .collect::<std::collections::BTreeSet<_>>();
            #[cfg(feature = "surface")]
            for nominal in declared_retype_nominals(module)
                .into_iter()
                .filter(|nominal| target.newtype_names.contains(nominal.name()))
            {
                if let Some(label) = nominal.label() {
                    label_names.insert(label.to_owned());
                }
            }
            if !public_names.is_empty() {
                let counterpart_alias = fresh_provider_alias(module, &target.to);
                module.imports.push(Import {
                    trailing_trivia: Vec::new(),
                    kind: ImportKind::Qualified {
                        path: target.to.clone(),
                        alias: counterpart_alias.clone(),
                    },
                    span: module.path.span,
                    leading_trivia: Vec::new(),
                });
                for nominal in declared_retype_nominals(module)
                    .into_iter()
                    .filter(|nominal| public_names.contains(nominal.name()))
                {
                    // Repeated source declarations remain user errors in the
                    // retained original-source check, not selector collisions.
                    reexports
                        .entry(nominal.name().to_owned())
                        .or_insert_with(|| nominal.reexport(&counterpart_alias));
                }
            }

            // Private heads have no local re-export. Public/scoped heads
            // instead retain one ordinary alias at their original slot.
            let private_imports = target
                .newtype_names
                .difference(&public_names)
                .map(|name| ImportItem::Name {
                    kind: crate::ast::ImportNameKind::Type,
                    kind_span: None,
                    leading_trivia: Vec::new(),
                    name: name.clone(),
                    span: module.path.span,
                    alias: None,
                })
                .collect::<Vec<_>>();
            if !private_imports.is_empty() {
                module.imports.push(Import {
                    trailing_trivia: Vec::new(),
                    kind: ImportKind::Selective {
                        items: private_imports,
                        from: target.to.clone(),
                    },
                    span: module.path.span,
                    leading_trivia: Vec::new(),
                });
            }
            rewrite
                .imports
                .extend(target.newtype_names.iter().map(|name| RetypeImport {
                    from: target.from.clone(),
                    importer: module.path.clone(),
                    to: target.to.clone(),
                    name: name.clone(),
                    span: target.span,
                }));
        }

        #[cfg(feature = "surface")]
        let mut affected_labels = retype_labels::affected_owners(module, &label_names).into_iter();
        let mut retained = Vec::with_capacity(module.items.len());
        for item in std::mem::take(&mut module.items) {
            match item {
                Item::Newtype(newtype) if selected_names.contains(&newtype.name) => {
                    if let Some(alias) = reexports.remove(&newtype.name) {
                        retained.push(Item::TypeAlias(alias));
                    }
                }
                #[cfg(feature = "surface")]
                Item::Labels(labels, ()) => {
                    if affected_labels
                        .next()
                        .expect("one flag per written labels owner")
                    {
                        let meta = crate::ast::Meta::new(labels.meta.span);
                        let rec_span = labels.rec_span;
                        let decomposed =
                            retype_labels::decompose_owner(labels, &selected_names, &mut reexports);
                        if rec_span.is_some() && !decomposed.members.is_empty() {
                            retained.push(Item::TypeRecGroup(crate::ast::TypeRecGroup {
                                members: decomposed.members,
                                doc: None,
                                source_layout: None,
                                rec_span,
                                open_brace_span: None,
                                close_brace_span: None,
                                deferred_rec_labels_diagnostic: None,
                                meta,
                            }));
                        } else {
                            retained.extend(decomposed.members.into_iter().map(
                                |member| match member {
                                    crate::ast::TypeRecMember::TypeAlias(alias) => {
                                        Item::TypeAlias(alias)
                                    }
                                    crate::ast::TypeRecMember::Newtype(newtype) => {
                                        Item::Newtype(newtype)
                                    }
                                    crate::ast::TypeRecMember::Labels(labels, ()) => {
                                        Item::Labels(labels, ())
                                    }
                                },
                            ));
                        }
                    } else {
                        retained.push(Item::Labels(labels, ()));
                    }
                }
                Item::TypeRecGroup(mut group) => {
                    let mut members = Vec::with_capacity(group.members.len());
                    for member in group.members {
                        match member {
                            crate::ast::TypeRecMember::Newtype(newtype)
                                if selected_names.contains(&newtype.name) =>
                            {
                                if let Some(alias) = reexports.remove(&newtype.name) {
                                    members.push(crate::ast::TypeRecMember::TypeAlias(alias));
                                }
                            }
                            #[cfg(feature = "surface")]
                            crate::ast::TypeRecMember::Labels(labels, ()) => {
                                if affected_labels
                                    .next()
                                    .expect("one flag per written labels owner")
                                {
                                    let decomposed = retype_labels::decompose_owner(
                                        labels,
                                        &selected_names,
                                        &mut reexports,
                                    );
                                    members.extend(decomposed.members);
                                    group.source_layout = None;
                                } else {
                                    members.push(crate::ast::TypeRecMember::Labels(labels, ()));
                                }
                            }
                            member => members.push(member),
                        }
                    }
                    group.members = members;
                    if !group.members.is_empty() {
                        retained.push(Item::TypeRecGroup(group));
                    }
                }
                item => retained.push(item),
            }
        }
        #[cfg(feature = "surface")]
        debug_assert!(affected_labels.next().is_none());
        debug_assert!(
            reexports.is_empty(),
            "every re-export replaces its written newtype"
        );
        module.items = retained;

        let primary = source_targets[0];
        let analyses =
            crate::pass::resolve::projected_surface_type_rec_analyses(module).map_err(|error| {
                Error::dep(
                    primary.span,
                    format!(
                        "`retype` of `{}` cannot re-partition its retained recursive type \
                         declarations: {}",
                        module_path_surface(&primary.from),
                        error.diag().1,
                    ),
                )
            })?;
        let mut analyses = analyses.into_iter();
        let mut partitioned = Vec::with_capacity(module.items.len());
        let selected = selected_names
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        for item in std::mem::take(&mut module.items) {
            let Item::TypeRecGroup(group) = item else {
                partitioned.push(item);
                continue;
            };
            let (analyzed_span, analysis) = analyses
                .next()
                .expect("one retype partition analysis per recursive type group");
            debug_assert_eq!(analyzed_span, group.meta.span);
            let Some(analysis) = analysis else {
                return Err(Error::dep(
                    primary.span,
                    format!(
                        "`retype` of `{}` cannot remove grouped newtype(s) `{selected}`: a \
                         retained indivisible compact declaration spans multiple recursive \
                         components",
                        module_path_surface(&primary.from),
                    ),
                ));
            };
            if let Some(alias_cycle) = analysis.cyclic_components.iter().find(|component| {
                component.iter().all(|&index| {
                    matches!(
                        group.members[index],
                        crate::ast::TypeRecMember::TypeAlias(_)
                    )
                })
            }) {
                let aliases = alias_cycle
                    .iter()
                    .filter_map(|&index| match &group.members[index] {
                        crate::ast::TypeRecMember::TypeAlias(alias) => Some(alias.name.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(Error::dep(
                    primary.span,
                    format!(
                        "`retype` of `{}` cannot remove grouped newtype(s) `{selected}`: \
                         retained type aliases `{aliases}` would form a recursive cycle",
                        module_path_surface(&primary.from),
                    ),
                ));
            }
            partitioned.extend(crate::pass::resolve::emit_type_rec_partition(
                group, &analysis,
            ));
        }
        debug_assert!(analyses.next().is_none());
        module.items = partitioned;
    }

    let mut rewritten = Vec::with_capacity(module.imports.len());
    for import_clause in module.imports.drain(..) {
        let ImportKind::Selective { items, from } = &import_clause.kind else {
            rewritten.push(import_clause);
            continue;
        };
        let matching_targets = targets
            .iter()
            .filter(|target| target.from.segments == from.segments)
            .collect::<Vec<_>>();
        if matching_targets.is_empty() {
            rewritten.push(import_clause);
            continue;
        }

        let mut destinations = BTreeMap::new();
        for target in matching_targets {
            for name in &target.newtype_names {
                destinations.entry(name.as_str()).or_insert(target);
            }
        }
        let mut group_indices: BTreeMap<Vec<String>, usize> = BTreeMap::new();
        let mut redirected: Vec<(crate::ast::ModulePath, Vec<ImportItem>)> = Vec::new();
        let mut kept = Vec::new();
        for item in items.iter().cloned() {
            let Some(target) = item.as_name().and_then(|name| destinations.get(name)) else {
                kept.push(item);
                continue;
            };
            let destination = &target.to;
            rewrite.imports.push(RetypeImport {
                from: target.from.clone(),
                importer: module.path.clone(),
                to: destination.clone(),
                name: item
                    .as_name()
                    .expect("a redirected import is a name")
                    .to_owned(),
                span: target.span,
            });
            let key = destination
                .segments
                .iter()
                .map(|segment| segment.name.clone())
                .collect::<Vec<_>>();
            let index = *group_indices.entry(key).or_insert_with(|| {
                let index = redirected.len();
                redirected.push((destination.clone(), Vec::new()));
                index
            });
            redirected[index].1.push(item);
        }
        if redirected.is_empty() {
            rewritten.push(import_clause);
            continue;
        }

        for (index, (destination, redirected_items)) in redirected.into_iter().enumerate() {
            rewritten.push(Import {
                trailing_trivia: Vec::new(),
                kind: ImportKind::Selective {
                    items: redirected_items,
                    from: destination,
                },
                span: import_clause.span,
                leading_trivia: if index == 0 {
                    import_clause.leading_trivia.clone()
                } else {
                    Vec::new()
                },
            });
        }
        if !kept.is_empty() {
            rewritten.push(Import {
                trailing_trivia: Vec::new(),
                kind: ImportKind::Selective {
                    items: kept,
                    from: from.clone(),
                },
                span: import_clause.span,
                leading_trivia: Vec::new(),
            });
        }
        rewritten
            .last_mut()
            .expect("a redirected import produced at least one group")
            .trailing_trivia = import_clause.trailing_trivia;
    }
    module.imports = rewritten;
    Ok(rewrite)
}

#[cfg(all(feature = "cli", feature = "surface"))]
type DependencySemanticPhase = crate::ast::Lowered;
#[cfg(all(feature = "cli", not(feature = "surface")))]
type DependencySemanticPhase = Prime;

/// Canonical, alias-free payload schemes for one `retype` pair. Header
/// binders are represented as outer `forall`s, so the shared structural
/// comparison keeps alpha-equivalence and binder kinds intact.
#[cfg(feature = "cli")]
struct CanonicalRetypePair {
    from: Type<DependencySemanticPhase>,
    to: Type<DependencySemanticPhase>,
    counterpart: crate::ast::Newtype<Surface>,
    counterpart_module: crate::ast::ModulePath,
}

/// One transient semantic view for every deferred `retype` check in a
/// materialization run. The source tree is projected to type declarations,
/// lowered once, and indexed with the ordinary package/nominal machinery.
/// Payloads are then canonicalized as one batch through the same transparent
/// alias materializer used by the typer.
#[cfg(feature = "cli")]
struct RetypeSemanticPackage {
    package: Package<DependencySemanticPhase>,
    pairs: Vec<Vec<CanonicalRetypePair>>,
}

#[cfg(feature = "cli")]
struct RetypeProjectionPair {
    from_module: crate::ast::ModulePath,
    from_alias: String,
    from_params: Vec<TypeParam>,
    to_module: crate::ast::ModulePath,
    to_alias: String,
    to_params: Vec<TypeParam>,
    counterpart: crate::ast::Newtype<Surface>,
}

#[cfg(feature = "cli")]
impl RetypeSemanticPackage {
    fn build(
        checks: &[DeferredRetypeCheck],
        source_modules: &BTreeMap<String, (PathBuf, Module<Surface>)>,
        materialized: &[(PathBuf, Module<Surface>)],
    ) -> Result<Self, LocatedError> {
        validate_retype_source_semantics(source_modules, materialized)?;
        let roots = checks
            .iter()
            .flat_map(|check| [&check.from, &check.to])
            .map(module_path_surface)
            .collect();
        let mut projected = dependency_semantic_projection(materialized, &BTreeMap::new(), roots);
        let mut descriptors = Vec::new();

        for check in checks {
            let Some(from_module) = module_by_path(materialized, &check.from) else {
                return Err(LocatedError {
                    file_path: check.dep_file_path.clone(),
                    error: Error::dep(
                        check.span,
                        format!(
                            "`retype` source module `{}` was not materialized",
                            module_path_surface(&check.from)
                        ),
                    ),
                });
            };
            let Some(to_module) = module_by_path(materialized, &check.to) else {
                return Err(LocatedError {
                    file_path: check.dep_file_path.clone(),
                    error: Error::dep(
                        check.span,
                        format!(
                            "`retype` target module `{}` was not found; declare it or materialize the dependency that provides it",
                            module_path_surface(&check.to)
                        ),
                    ),
                });
            };

            for snapshot in &check.from_newtypes {
                let name = &snapshot.declaration.name;
                let (counterpart, counterpart_module) =
                    resolve_retyped_counterpart(to_module, name, materialized)
                        .map_err(|error| error.diagnostic(check, name))?;
                let counterpart = counterpart.declaration();
                let index = descriptors.len();
                let from_alias = format!("__Retype_source{index}__");
                let to_alias = format!("__Retype_target{index}__");
                let from_params = retype_payload_params(&snapshot.declaration);
                let to_params = retype_payload_params(counterpart.as_ref());
                push_retype_snapshot_alias(
                    &mut projected,
                    &from_module.path,
                    &from_alias,
                    &from_params,
                    snapshot.declaration.payload.clone(),
                    check.span,
                );
                push_retype_snapshot_alias(
                    &mut projected,
                    &counterpart_module.path,
                    &to_alias,
                    &to_params,
                    counterpart.payload.clone(),
                    check.span,
                );
                descriptors.push(RetypeProjectionPair {
                    from_module: from_module.path.clone(),
                    from_alias,
                    from_params,
                    to_module: counterpart_module.path.clone(),
                    to_alias,
                    to_params,
                    counterpart: counterpart.into_owned(),
                });
            }
        }

        let lowered = lower_dependency_type_projection(projected)?;
        let package = dependency_projection_package(lowered)?;
        let mut pairs = checks
            .iter()
            .map(|check| Vec::with_capacity(check.from_newtypes.len()))
            .collect::<Vec<_>>();
        if descriptors.is_empty() {
            return Ok(Self { package, pairs });
        }

        let mut schemes = Vec::with_capacity(descriptors.len() * 2);
        for descriptor in &descriptors {
            schemes.push(retype_alias_scheme(
                &descriptor.from_module,
                &descriptor.from_alias,
                &descriptor.from_params,
            ));
            schemes.push(retype_alias_scheme(
                &descriptor.to_module,
                &descriptor.to_alias,
                &descriptor.to_params,
            ));
        }
        let batch_len = schemes.len();
        let batch = pack_retype_schemes(schemes);
        let local = HashMap::new();
        let cross_module = HashMap::new();
        let ctx = crate::pass::typecheck_core::AliasCtx {
            local: &local,
            cross_module: &cross_module,
            type_interner: None,
            source_module: None,
            package: Some(&package),
            binder_locals: None,
        };
        let (canonical, proven) =
            crate::pass::typecheck_core::canonicalize_deep_for_comparison(&batch, &ctx, true);
        if !proven {
            let check = checks
                .first()
                .expect("one retype check exists when a payload batch exists");
            return Err(LocatedError {
                file_path: check.dep_file_path.clone(),
                error: Error::dep(
                    check.span,
                    "`retype` payload types could not be resolved completely in the materialized package",
                ),
            });
        }
        let canonical = unpack_retype_schemes(canonical, batch_len)
            .expect("the canonicalizer preserves the synthetic product batch spine");
        let mut canonical = canonical.into_iter();
        let mut descriptor = descriptors.into_iter();
        for (check, check_pairs) in checks.iter().zip(&mut pairs) {
            for _ in &check.from_newtypes {
                let descriptor = descriptor
                    .next()
                    .expect("one semantic descriptor per retyped newtype");
                check_pairs.push(CanonicalRetypePair {
                    from: canonical
                        .next()
                        .expect("source scheme follows each descriptor"),
                    to: canonical
                        .next()
                        .expect("target scheme follows each source scheme"),
                    counterpart: descriptor.counterpart,
                    counterpart_module: descriptor.to_module,
                });
            }
        }
        debug_assert!(descriptor.next().is_none());
        debug_assert!(canonical.next().is_none());
        Ok(Self { package, pairs })
    }
}

/// Validate the original type declarations of every module that contributes a
/// `retype` source. The rewritten materialized view deliberately removes those
/// newtypes, so it cannot prove that their payloads were legal where they were
/// written. The type-only package retains the complete provider graph while
/// the ordinary resolver and module signature checker remain the authorities
/// for source order, recursive scope, kinds, visibility, and positivity.
#[cfg(feature = "cli")]
fn validate_retype_source_semantics(
    source_modules: &BTreeMap<String, (PathBuf, Module<Surface>)>,
    materialized: &[(PathBuf, Module<Surface>)],
) -> Result<(), LocatedError> {
    if source_modules.is_empty() {
        return Ok(());
    }

    let materialized_paths = materialized
        .iter()
        .map(|(_path, module)| module_path_surface(&module.path))
        .collect::<BTreeSet<_>>();
    if let Some((missing, (file_path, _module))) = source_modules
        .iter()
        .find(|(path, _module)| !materialized_paths.contains(*path))
    {
        return Err(LocatedError {
            file_path: file_path.clone(),
            error: Error::internal(
                Span::new(0, 0),
                format!("retype source module `{missing}` was not materialized"),
            ),
        });
    }
    let roots = source_modules.keys().cloned().collect();
    let projected = dependency_semantic_projection(materialized, source_modules, roots);

    let lowered = lower_dependency_type_projection(projected)
        .map_err(|error| retype_source_error(source_modules, error))?;
    let package = dependency_projection_package(lowered)
        .map_err(|error| retype_source_error(source_modules, error))?;
    // Provider modules stay in the package as resolution context, but only
    // original source modules are checked. The projection contains no value
    // bodies, so this cannot claim an unrelated consumer or counterpart body
    // error for `dep fetch`.
    for (module_path, entry) in package.modules() {
        if !source_modules.contains_key(module_path) {
            continue;
        }
        crate::pass::resolve::Resolver::check_module(&entry.module)
            .map_err(|error| LocatedError {
                file_path: entry.file_path.clone(),
                error,
            })
            .map_err(|error| retype_source_error(source_modules, error))?;
        crate::pass::typecheck_core::check_module_signatures(&package, entry)
            .map_err(|error| retype_source_error(source_modules, error))?;
    }
    Ok(())
}

#[cfg(feature = "cli")]
fn retype_source_error(
    source_modules: &BTreeMap<String, (PathBuf, Module<Surface>)>,
    error: LocatedError,
) -> LocatedError {
    if !source_modules
        .values()
        .any(|(source_path, _module)| source_path == &error.file_path)
    {
        return error;
    }
    let mut diagnostic = error.error.diagnostic().clone();
    diagnostic.message = format!("in a `retype` source module: {}", diagnostic.message);
    LocatedError {
        file_path: error.file_path,
        error: Error::Dep(diagnostic),
    }
}

#[cfg(feature = "cli")]
fn module_by_path<'a, P: Phase>(
    modules: &'a [(PathBuf, Module<P>)],
    path: &crate::ast::ModulePath,
) -> Option<&'a Module<P>> {
    modules
        .iter()
        .find(|(_file, module)| module.path.segments == path.segments)
        .map(|(_file, module)| module)
}

#[cfg(feature = "cli")]
fn retype_payload_params(newtype: &crate::ast::Newtype<Surface>) -> Vec<TypeParam> {
    newtype
        .type_params
        .iter()
        .chain(&newtype.existential_params)
        .cloned()
        .collect()
}

#[cfg(feature = "cli")]
fn dependency_type_projection(mut module: Module<Surface>) -> Module<Surface> {
    module.items.retain(retype_type_item);
    module
}

#[cfg(feature = "cli")]
fn retype_type_item(item: &Item<Surface>) -> bool {
    matches!(
        item,
        Item::TypeRecGroup(_)
            | Item::TypeAlias(_)
            | Item::Newtype(_)
            | Item::Labels(..)
            | Item::HostType(_)
    )
}

/// Project the exact transitive import closure that can affect a `retype`
/// endpoint's type semantics. Kio module bodies cannot name a different
/// module without a selective or qualified import, so an ambient module
/// outside this closure cannot participate in resolution. Keeping it out of
/// the transient package also preserves open-world behavior: adding an
/// unrelated module cannot make an existing `retype` fail.
///
/// `overrides` supplies the retained pre-rewrite source modules to the source
/// legality pass. Every other selected module is reduced to its type surface.
#[cfg(feature = "cli")]
fn dependency_semantic_projection(
    materialized: &[(PathBuf, Module<Surface>)],
    overrides: &BTreeMap<String, (PathBuf, Module<Surface>)>,
    roots: BTreeSet<String>,
) -> Vec<(PathBuf, Module<Surface>)> {
    let by_path = materialized
        .iter()
        .enumerate()
        .map(|(index, (_path, module))| (module_path_surface(&module.path), index))
        .collect::<BTreeMap<_, _>>();
    let mut reachable = BTreeSet::new();
    let mut pending = roots.into_iter().collect::<Vec<_>>();

    while let Some(path) = pending.pop() {
        if !reachable.insert(path.clone()) {
            continue;
        }
        let Some(&index) = by_path.get(&path) else {
            continue;
        };
        let module = overrides
            .get(&path)
            .map(|(_file_path, module)| module)
            .unwrap_or(&materialized[index].1);
        for import_clause in &module.imports {
            let target = match &import_clause.kind {
                crate::ast::ImportKind::Selective { from, .. } => from,
                crate::ast::ImportKind::Qualified { path, .. } => path,
                crate::ast::ImportKind::Intrinsics | crate::ast::ImportKind::Comptime => continue,
            };
            let target = module_path_surface(target);
            if by_path.contains_key(&target) && !reachable.contains(&target) {
                pending.push(target);
            }
        }
    }

    materialized
        .iter()
        .filter_map(|(path, module)| {
            let key = module_path_surface(&module.path);
            reachable.contains(&key).then(|| {
                overrides.get(&key).map_or_else(
                    || (path.clone(), dependency_type_projection(module.clone())),
                    |(source_path, source_module)| (source_path.clone(), source_module.clone()),
                )
            })
        })
        .collect()
}

#[cfg(feature = "cli")]
fn push_retype_snapshot_alias(
    modules: &mut [(PathBuf, Module<Surface>)],
    module_path: &crate::ast::ModulePath,
    name: &str,
    params: &[TypeParam],
    body: Type<Surface>,
    span: Span,
) {
    let module = modules
        .iter_mut()
        .find(|(_file, module)| module.path.segments == module_path.segments)
        .map(|(_file, module)| module)
        .expect("a retype snapshot owner was copied into the type projection");
    module.items.push(Item::TypeAlias(crate::ast::TypeAlias {
        vis: crate::ast::Visibility::Private,
        name: name.to_owned(),
        name_span: span,
        type_params: params.to_vec(),
        body,
        meta: crate::ast::Meta::new(span),
        editable_span: None,
        doc: None,
    }));
}

#[cfg(all(feature = "cli", feature = "surface"))]
fn lower_dependency_type_projection(
    modules: Vec<(PathBuf, Module<Surface>)>,
) -> Result<Vec<(PathBuf, Module<DependencySemanticPhase>)>, LocatedError> {
    let desugared = crate::pass::desugar::desugar_package_with_imports(
        modules,
        &crate::pass::desugar::PackageLiteralAliases::default(),
    )?;
    crate::pass::label_elab::elaborate_package(desugared, None).map(|(modules, _)| modules)
}

#[cfg(all(feature = "cli", not(feature = "surface")))]
fn lower_dependency_type_projection(
    modules: Vec<(PathBuf, Module<Surface>)>,
) -> Result<Vec<(PathBuf, Module<DependencySemanticPhase>)>, LocatedError> {
    modules
        .into_iter()
        .map(|(file_path, module)| {
            crate::prime::lower::lower_module(module)
                .map(|module| (file_path.clone(), module))
                .map_err(|error| LocatedError { file_path, error })
        })
        .collect()
}

#[cfg(feature = "cli")]
fn dependency_projection_package(
    modules: Vec<(PathBuf, Module<DependencySemanticPhase>)>,
) -> Result<Package<DependencySemanticPhase>, LocatedError> {
    let mut entries = BTreeMap::new();
    for (file_path, module) in modules {
        let scope =
            crate::pass::resolve::TopLevelScope::build(&module).map_err(|error| LocatedError {
                file_path: file_path.clone(),
                error,
            })?;
        entries.insert(
            module_path_surface(&module.path),
            crate::pass::resolve::ModuleEntry {
                file_path,
                module,
                scope,
            },
        );
    }
    Ok(Package::from_parts(entries, None))
}

#[cfg(feature = "cli")]
fn retype_alias_scheme(
    module: &crate::ast::ModulePath,
    alias: &str,
    params: &[TypeParam],
) -> Type<DependencySemanticPhase> {
    let span = module.span;
    let params = forwarding_type_params(params);
    let args = params
        .iter()
        .map(|param| Type::synth_path(vec![param.name.clone()], Vec::new(), param.span))
        .collect();
    let mut segments = module
        .segments
        .iter()
        .map(|segment| segment.name.clone())
        .collect::<Vec<_>>();
    segments.push(alias.to_owned());
    let mut scheme = Type::synth_path(segments, args, span);
    for param in params.into_iter().rev() {
        scheme = Type::Forall {
            param,
            body: Box::new(scheme),
            meta: crate::ast::Meta::new(span),
        };
    }
    scheme
}

#[cfg(feature = "cli")]
fn pack_retype_schemes(
    mut schemes: Vec<Type<DependencySemanticPhase>>,
) -> Type<DependencySemanticPhase> {
    let mut packed = schemes.pop().expect("a non-empty retype scheme batch");
    while let Some(next) = schemes.pop() {
        let span = next.span();
        packed = Type::Product {
            left: Box::new(next),
            right: Box::new(packed),
            meta: crate::ast::Meta::new(span),
        };
    }
    packed
}

#[cfg(feature = "cli")]
fn unpack_retype_schemes(
    mut packed: Type<DependencySemanticPhase>,
    len: usize,
) -> Option<Vec<Type<DependencySemanticPhase>>> {
    let mut schemes = Vec::with_capacity(len);
    for _ in 1..len {
        let Type::Product { left, right, .. } = packed else {
            return None;
        };
        schemes.push(*left);
        packed = *right;
    }
    schemes.push(packed);
    Some(schemes)
}

/// Compare two alias-free, identity-qualified payload schemes. Ordinary
/// nominals compare by exact `(module, name)` path; host types are the one
/// `retype` exception and compare by their terminal host name. Header and
/// nested `forall` binders compare positionally with equal effective kinds.
#[cfg(feature = "cli")]
fn canonical_retype_payloads_congruent(
    from: &Type<DependencySemanticPhase>,
    to: &Type<DependencySemanticPhase>,
    package: &Package<DependencySemanticPhase>,
) -> bool {
    fn host_name<'a>(
        segments: &'a [crate::ast::PathSegment],
        package: &Package<DependencySemanticPhase>,
    ) -> Option<&'a str> {
        let (name, owner) = segments.split_last()?;
        if owner.is_empty() {
            return None;
        }
        let owner = owner
            .iter()
            .map(crate::ast::PathSegment::as_str)
            .collect::<Vec<_>>()
            .join("/");
        let entry = package.module(&owner)?;
        let declaration = crate::pass::resolve::declaration_by_id(
            &entry.module,
            entry.scope.lookup(name.as_str())?,
        )?;
        declaration.host_type().map(|_| name.as_str())
    }

    fn path_names_equal(
        left: &[crate::ast::PathSegment],
        right: &[crate::ast::PathSegment],
    ) -> bool {
        left.len() == right.len()
            && left
                .iter()
                .zip(right)
                .all(|(left, right)| left.name == right.name)
    }

    fn go(
        from: &Type<DependencySemanticPhase>,
        to: &Type<DependencySemanticPhase>,
        package: &Package<DependencySemanticPhase>,
        binders: &mut Vec<(String, String)>,
    ) -> bool {
        match (from, to) {
            (
                Type::Path {
                    segments: from_segments,
                    args: from_args,
                    ..
                },
                Type::Path {
                    segments: to_segments,
                    args: to_args,
                    ..
                },
            ) => {
                if from_args.len() != to_args.len()
                    || !from_args
                        .iter()
                        .zip(to_args)
                        .all(|(from, to)| go(from, to, package, binders))
                {
                    return false;
                }
                let from_binder = match from_segments.as_slice() {
                    [name] => binders.iter().rposition(|(from, _)| from == name.as_str()),
                    _ => None,
                };
                let to_binder = match to_segments.as_slice() {
                    [name] => binders.iter().rposition(|(_, to)| to == name.as_str()),
                    _ => None,
                };
                if from_binder.is_some() || to_binder.is_some() {
                    return from_binder == to_binder;
                }
                match (
                    host_name(from_segments, package),
                    host_name(to_segments, package),
                ) {
                    (Some(from), Some(to)) => from == to,
                    (Some(_), None) | (None, Some(_)) => false,
                    (None, None) => path_names_equal(from_segments, to_segments),
                }
            }
            (Type::Unit { .. }, Type::Unit { .. }) | (Type::Bottom { .. }, Type::Bottom { .. }) => {
                true
            }
            (
                Type::Function {
                    param: from_param,
                    ret: from_ret,
                    ..
                },
                Type::Function {
                    param: to_param,
                    ret: to_ret,
                    ..
                },
            ) => {
                go(from_param, to_param, package, binders) && go(from_ret, to_ret, package, binders)
            }
            (
                Type::Product {
                    left: from_left,
                    right: from_right,
                    ..
                },
                Type::Product {
                    left: to_left,
                    right: to_right,
                    ..
                },
            )
            | (
                Type::Sum {
                    left: from_left,
                    right: from_right,
                    ..
                },
                Type::Sum {
                    left: to_left,
                    right: to_right,
                    ..
                },
            ) => {
                go(from_left, to_left, package, binders)
                    && go(from_right, to_right, package, binders)
            }
            (
                Type::Forall {
                    param: from_param,
                    body: from_body,
                    ..
                },
                Type::Forall {
                    param: to_param,
                    body: to_body,
                    ..
                },
            ) => {
                if from_param.effective_kind() != to_param.effective_kind() {
                    return false;
                }
                binders.push((from_param.name.clone(), to_param.name.clone()));
                let congruent = go(from_body, to_body, package, binders);
                binders.pop();
                congruent
            }
            _ => false,
        }
    }

    go(from, to, package, &mut Vec::new())
}

#[cfg(feature = "cli")]
fn dependency_error_with_context(
    local_name: &str,
    file_path: PathBuf,
    error: Error,
) -> LocatedError {
    let mut diagnostic = error.diagnostic().clone();
    diagnostic.message = format!("in dependency `{local_name}`: {}", diagnostic.message);
    LocatedError {
        file_path,
        error: Error::Dep(diagnostic),
    }
}

/// A manifest here would hide every module below it. A dangling link
/// could become a manifest as soon as a write supplies its target.
#[cfg(feature = "cli")]
fn dependency_entries(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(crate::file_kind::is_package_file)
            && !entry.file_type()?.is_dir()
        {
            return Err(io::Error::other(format!(
                "package file or link `{}` inside dependency storage. Move it outside deps/ before retrying",
                DisplayPath(&entry.path())
            )));
        }
        entries.push(entry);
    }
    Ok(entries)
}

/// Inspect one stored dependency without following directory links.
#[cfg(feature = "cli")]
fn visit_dependency_files(
    directory: &Path,
    visit: &mut impl FnMut(fs::DirEntry) -> io::Result<()>,
) -> io::Result<()> {
    for entry in dependency_entries(directory)? {
        let kind = entry.file_type()?;
        if kind.is_dir() {
            visit_dependency_files(&entry.path(), visit)?;
        } else if (kind.is_file() || kind.is_symlink())
            && entry
                .file_name()
                .to_str()
                .is_some_and(crate::file_kind::is_module_file)
        {
            visit(entry)?;
        }
    }
    Ok(())
}

/// Read only the retained module closure, without treating the snapshot
/// as a project or following links out of it.
#[cfg(feature = "cli")]
fn original_module_paths(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    // An empty directory can disappear in a fresh checkout. Errors during
    // the walk must never turn unreadable inputs into proposed removals.
    if crate::path_comparison::check_destination_directory(root)? {
        visit_dependency_files(root, &mut |entry| {
            if !entry.file_type()?.is_file() {
                return Err(io::Error::other(format!(
                    "expected a regular module file at `{}`",
                    DisplayPath(&entry.path())
                )));
            }
            files.push(entry.path());
            Ok(())
        })?;
    }
    files.sort();
    Ok(files)
}

#[cfg(feature = "cli")]
struct DependencyInput {
    source_span: Span,
    dep_pkg: ParsedPackage,
    git: Option<DependencyGitSource>,
    initial_lock: Option<crate::git_dep::StagedLock>,
    checks: Vec<DeferredRetypeCheck>,
}

#[cfg(feature = "cli")]
fn read_dependency(
    consumer_root: &Path,
    dep_file_path: &Path,
    dependency: &crate::ast::DependencyFile<Surface>,
    mode: MaterializationMode<'_>,
) -> Result<Option<DependencyInput>, LocatedError> {
    validate_rehost_selectors(&dependency.rehost).map_err(|error| LocatedError {
        file_path: dep_file_path.to_path_buf(),
        error,
    })?;
    let local_name = dependency.name.clone();
    // The span every dependency-resolution diagnostic anchors to: the
    // origin's defining token (the `path` value, or the `git` URL value).
    let source_span = match &dependency.source.origin {
        crate::ast::SourceOrigin::Path { path_span, .. } => *path_span,
        crate::ast::SourceOrigin::Git(source) => source.url_span,
    };

    let original_dir = consumer_root
        .join(crate::file_kind::ORIGINALS)
        .join(&local_name);
    let (dep_pkg, git, initial_lock) = if let MaterializationMode::Remap { plan, .. } = mode {
        let saved = &plan.modules[&local_name];
        if saved.files.is_empty() && saved.removals.is_empty() {
            return Ok(None);
        }
        let files = &saved.files;
        let snapshot = parse_package_file_list(&original_dir, &SourceOverlay::empty(), files, None)
            .map_err(|error| {
                let located = error.into_located();
                dependency_error_with_context(&local_name, located.file_path, located.error)
            })?;
        (snapshot, None, None)
    } else {
        // Resolve the dependency's package-file location. The local `path`
        // origin names it directly; the remote `git` origin fetches a clone
        // into the per-user cache, checks out the locked / resolved commit,
        // and names the `*.pkg.kio` in the checked-out tree. Either way the
        // result is a `*.pkg.kio` on disk whose parent is the dependency
        // root the existing re-root logic consumes unchanged.
        let (pkg_file, git, initial_lock) = match &dependency.source.origin {
            crate::ast::SourceOrigin::Path {
                path, path_span, ..
            } => {
                // `path` is relative to the consumer package root and names
                // the dependency's `*.pkg.kio` file.
                let pkg_file = consumer_root.join(path);
                let pkg_file = canonicalize(&pkg_file).map_err(|source| LocatedError {
                file_path: dep_file_path.to_path_buf(),
                error: Error::dep(
                    *path_span,
                    format!(
                        "dependency `{local_name}` cannot be resolved: `{path}` (resolved against \
                         the package root) does not point at an existing package file: {source}"
                    ),
                ),
            })?;
                let is_pkg_file = pkg_file
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(crate::file_kind::is_package_file);
                if !is_pkg_file || !pkg_file.is_file() {
                    return Err(LocatedError {
                        file_path: dep_file_path.to_path_buf(),
                        error: Error::dep(
                            *path_span,
                            format!(
                                "dependency `{local_name}`: `{path}` must name the dependency's `*.pkg.kio` package file (resolved to `{}`)",
                                DisplayPath(&pkg_file)
                            ),
                        ),
                    });
                }
                (pkg_file, None, None)
            }
            crate::ast::SourceOrigin::Git(source) => {
                let resolved = match mode {
                    MaterializationMode::Fetch(Some(home)) => {
                        crate::git_dep::prepare_git_dependency_in(
                            consumer_root,
                            dep_file_path,
                            &local_name,
                            source,
                            home,
                        )
                    }
                    _ => crate::git_dep::prepare_git_dependency(
                        consumer_root,
                        dep_file_path,
                        &local_name,
                        source,
                    ),
                }?;
                (
                    resolved.package_file,
                    Some(DependencyGitSource {
                        commit: resolved.commit,
                        acquisition: resolved.acquisition,
                        lock_path: resolved
                            .lock
                            .as_ref()
                            .map(|lock| project_path(lock.path(), consumer_root)),
                    }),
                    resolved.lock,
                )
            }
        };
        let dep_root = pkg_file
            .parent()
            .expect("a canonical package file always has a parent directory")
            .to_path_buf();

        // The dependency is an ordinary package: parse it with the same
        // per-package walk the consumer used. A parse / collection failure
        // in the dependency keeps the failing file's own span and path (so
        // the diagnostic renders source context against the dependency
        // file), retagged into the dependency-error tier and prefixed with
        // the local name so it is clear the failure is in a dependency.
        // The preview overlays writes in the consumer. An independently
        // declared provider always contributes its own saved modules.
        let dep_pkg =
            parse_package_files(&dep_root, &SourceOverlay::empty()).map_err(|walk_err| {
                let located = walk_err.into_located();
                dependency_error_with_context(&local_name, located.file_path, located.error)
            })?;
        if dep_pkg.package_file.is_none() {
            return Err(LocatedError {
                file_path: dep_file_path.to_owned(),
                error: Error::dep(
                    source_span,
                    format!(
                        "dependency `{local_name}`: no .pkg.kio file found in `{}`",
                        DisplayPath(&dep_root)
                    ),
                ),
            });
        }
        (dep_pkg, git, initial_lock)
    };
    crate::pass::surface_registry::validate_sources(
        &dep_pkg.root_dir,
        &dep_pkg.modules,
        crate::file_kind::ModuleLayout::from_manifest(dep_pkg.package_file.is_some()),
    )
    .map_err(|located| {
        dependency_error_with_context(&local_name, located.file_path, located.error)
    })?;

    let mut checks = Vec::new();
    if !dependency.retype.is_empty() {
        let retype_selections =
            resolve_retype_selections(&local_name, &dependency.retype, &dep_pkg.modules).map_err(
                |error| LocatedError {
                    file_path: dep_file_path.to_path_buf(),
                    error,
                },
            )?;
        for selection in retype_selections {
            let decl = selection.declaration;
            let mut snapshot = Vec::new();
            for from_nt in selection.newtypes {
                let mut selected = from_nt.snapshot();
                reroot_newtype_visibilities(&mut selected.declaration, &local_name);
                snapshot.push(selected);
            }
            checks.push(DeferredRetypeCheck {
                dep_file_path: dep_file_path.to_path_buf(),
                span: decl.span,
                from: decl.from.clone(),
                to: decl.to.clone(),
                from_newtypes: snapshot,
            });
        }
    }
    Ok(Some(DependencyInput {
        source_span,
        dep_pkg,
        git,
        initial_lock,
        checks,
    }))
}

#[cfg(feature = "cli")]
fn materialize_one_dependency(
    consumer_root: &Path,
    dep_file_path: &Path,
    dependency: &crate::ast::DependencyFile<Surface>,
    input: DependencyInput,
    retype_graph: &mut RetypeGraph,
    validation: &mut DependencyValidationState,
    mode: MaterializationMode<'_>,
) -> Result<DependencyMaterialization, LocatedError> {
    let DependencyInput {
        source_span,
        dep_pkg,
        git,
        initial_lock,
        checks,
    } = input;
    let local_name = dependency.name.clone();
    let dep_dir = consumer_root
        .join(crate::file_kind::REMAPPED)
        .join(&local_name);
    let original_dir = consumer_root
        .join(crate::file_kind::ORIGINALS)
        .join(&local_name);
    // A dependency's own dependencies, if it declares any, are
    // materialized within its tree (each package materializes its own) and
    // re-root along with it as part of the self-contained tree below; an
    // un-materialized one simply fails the consumer's check.

    // Re-root every dependency module under the local name and write it,
    // fully materialized (lazy bodies forced) and pretty-printed, to
    // `<consumer_root>/<local>/<mod-path>.kio`. The written path matches
    // the re-rooted `mod` declaration, so the consumer's
    // FS-path-coherence check passes it like a hand-written module. Each
    // path written is collected so stale modules from a previous
    // materialization (a module removed upstream) can be pruned after.
    // Each `rehost` statement is just its `(from, to)` paths: the rewrite
    // is local to the `from` module (`apply_rehost`), so no up-front
    // census of the rehosted host names is needed.
    let rehost_targets: Vec<RehostTarget> = dependency
        .rehost
        .iter()
        .map(|decl| RehostTarget {
            from: decl.from.clone(),
            to: decl.to.clone(),
            span: decl.span,
        })
        .collect();

    let mut retype_targets = Vec::new();
    for check in checks {
        let names = check
            .from_newtypes
            .iter()
            .map(|snapshot| snapshot.declaration.name.clone())
            .collect();
        let targets = retype_chain_targets(&check.to, &names, retype_graph);
        // Check the written counterpart and the precise target used in
        // the generated alias when the chain takes another step.
        let by_name = targets
            .iter()
            .any(|(to, _)| to.segments != check.to.segments)
            .then(|| {
                check
                    .from_newtypes
                    .iter()
                    .map(|s| (&s.declaration.name, s))
                    .collect::<BTreeMap<_, _>>()
            });
        for (to, newtype_names) in targets {
            if to.segments != check.to.segments {
                let index = by_name.as_ref().expect("indexed indirect type targets");
                // Flattening changes the generated import. The written target
                // must still be accessible from the original declaration site.
                validation
                    .imports
                    .extend(newtype_names.iter().map(|name| RetypeImport {
                        from: check.from.clone(),
                        importer: check.from.clone(),
                        to: check.to.clone(),
                        name: name.clone(),
                        span: check.span,
                    }));
                validation.retype_checks.push(DeferredRetypeCheck {
                    dep_file_path: check.dep_file_path.clone(),
                    span: check.span,
                    from: check.from.clone(),
                    to: to.clone(),
                    from_newtypes: newtype_names
                        .iter()
                        .map(|name| index[name].clone())
                        .collect(),
                });
            }
            retype_targets.push(RetypeTarget {
                from: check.from.clone(),
                newtype_names,
                to,
                span: check.span,
            });
        }
        validation.retype_checks.push(check);
    }

    // Build the whole desired output up front — every re-rooted module
    // keyed by the `deps/remapped/<local>/<mod-path>.kio` path it writes
    // to — so the skip-if-already-materialized check (below) can compare it
    // against disk before any write, and so the prune knows which paths to
    // keep.
    let mut desired: BTreeMap<PathBuf, String> = BTreeMap::new();
    if let Some(modules) = &mut validation.visibility_modules {
        // Replace the selected dependency's complete old tree, including
        // removed modules. Unselected on-disk providers remain available.
        modules.retain(|(path, _)| !path.starts_with(&dep_dir));
    }
    for (file_path, module) in &dep_pkg.modules {
        // Snapshot the provider's actual module text before any rewrite,
        // including its already-remapped transitive modules. Its own orig/
        // trees, manifest and package configuration are not module inputs.
        if !mode.remaps() {
            let relative = file_path
                .strip_prefix(&dep_pkg.root_dir)
                .expect("provider module");
            let relative = crate::file_kind::ModuleLayout::Package
                .module_path(relative)
                .expect("declared provider module belongs to src or deps/remapped");
            desired.insert(
                original_dir.join(relative),
                dep_pkg.sources[file_path].clone(),
            );
        }
        let mut module = match dep_pkg.lazy_modules.get(file_path) {
            // Forcing a deferred body parses it for the first time, so a
            // body syntax error in the dependency surfaces here rather
            // than in the collection walk above — retag it the same way
            // (`specs/exit-codes.md` code 30: the resolved dependency
            // does not itself collect / parse), keeping the failing
            // file's own span and path for source context.
            Some(lazy) => lazy.force_all().map_err(|error| {
                dependency_error_with_context(&local_name, file_path.clone(), error)
            })?,
            None => module.clone(),
        };
        // Re-root the module's declared path *and* every intra-dependency
        // module-path reference it makes. A reference left un-rerooted —
        // an `import helper { fn h }` that still says `helper` after `helper`
        // became `<local>/helper` — would resolve to a non-existent root
        // module and fail the consumer's check. The dependency is
        // self-contained — any dependencies of its own are already
        // materialized within its tree — so every non-pseudo module-path
        // reference points at one of its own (now re-rooted) modules,
        // including those under a nested materialized dependency, and gets
        // the same prefix. A regular module's AST carries `ModulePath`
        // sites in three places — the `mod` declaration, the import
        // clauses, and every `pub(<module-path>)` restriction (item-level
        // *and* on a `newtype`'s constructor/projector members or a
        // `rec`-group's members) — all re-rooted below. Inline
        // alias-qualified references (`import M as m; m.item`) resolve
        // *through* the `Qualified.path` re-rooted here, since their
        // leading segment is the local alias, not a module name. The
        // `__intrinsics__` / `__comptime__` pseudo-modules are not
        // dependency modules and are left untouched.
        reroot_module_path(&mut module.path, &local_name);
        for import_clause in &mut module.imports {
            match &mut import_clause.kind {
                crate::ast::ImportKind::Selective { from, .. } => {
                    reroot_module_path(from, &local_name)
                }
                crate::ast::ImportKind::Qualified { path, .. } => {
                    reroot_module_path(path, &local_name)
                }
                crate::ast::ImportKind::Intrinsics | crate::ast::ImportKind::Comptime => {}
            }
        }
        // A `pub(P)` restriction names a module in the dependency's own
        // tree, so it re-roots under `<local>` exactly like the module
        // path and import clauses above — otherwise the restriction would
        // point at a path that no longer exists post-materialization. Every
        // visibility an item carries is re-rooted, including the member
        // visibilities a `newtype` constructor/projector or a `rec`-group
        // member may carry.
        for item in &mut module.items {
            for vis in item_visibilities_mut(item) {
                reroot_visibility(vis, &local_name);
            }
        }

        for target in rehost_targets
            .iter()
            .filter(|target| target.from.segments == module.path.segments)
        {
            for item in &module.items {
                if let Item::HostType(host) = item
                    && let Some(role) = &host.role
                {
                    validation.rehost_roles.push(RehostRoleCheck {
                        dep_file_path: dep_file_path.to_owned(),
                        span: target.span,
                        from: module.path.clone(),
                        name: host.name.clone(),
                        role: role.role,
                    });
                }
            }
        }

        // Apply this dependency's `rehost` statements: drop the module's
        // own host declarations (rebinding them to a provider import) and
        // redirect its imports of other modules' rehosted host items to
        // their providers. Done after re-rooting so the injected /
        // redirected imports' `from` (consumer modules) stay un-rerooted.
        if let Some(target) = apply_rehost(&mut module, &rehost_targets) {
            validation
                .remap_imports
                .record(&module.path, &target.to, dep_file_path, target.span);
        }

        // Preserve the exact pre-`retype` declaration order and recursive
        // group ownership for the shared resolver pass run after all
        // dependencies are materialized. One module may feed several retype
        // declarations; its path-keyed snapshot is stored only once.
        if retype_targets.iter().any(|target| {
            target.from.segments == module.path.segments && !target.newtype_names.is_empty()
        }) {
            validation
                .source_modules
                .entry(module_path_surface(&module.path))
                .or_insert_with(|| {
                    (
                        file_path.clone(),
                        dependency_type_projection(module.clone()),
                    )
                });
        }

        // Apply this dependency's `retype` statements the same way, for
        // `newtype`s: drop a retyped module's matched newtype declarations
        // (rebinding them to the counterpart's import) and redirect other
        // modules' imports of those newtypes to the counterpart. Same
        // post-re-rooting timing as `rehost`.
        let rewrite = apply_retype(&mut module, &retype_targets).map_err(|error| LocatedError {
            file_path: dep_file_path.to_path_buf(),
            error,
        })?;
        for import in &rewrite.imports {
            validation.remap_imports.record(
                &import.importer,
                &import.to,
                dep_file_path,
                import.span,
            );
        }
        validation.imports.extend(rewrite.imports);

        // The re-rooted module path is the file's location relative to the
        // consumer root: `<local>/<mod-segments>.kio`. Its leading segment
        // is `<local>` (just prepended), so the written tree is rooted at
        // `dep_dir` and coherence holds.
        let rel: PathBuf = module
            .path
            .segments
            .iter()
            .map(|s| s.name.as_str())
            .collect::<PathBuf>();
        let out_path = consumer_root
            .join(crate::file_kind::REMAPPED)
            .join(&rel)
            .with_extension("kio");
        let canonical_source = crate::pretty::pretty_module(&module);
        if let Some(modules) = &mut validation.visibility_modules {
            modules.push((out_path.clone(), dependency_type_projection(module)));
        }
        desired.insert(out_path, canonical_source);
    }

    let mut writes = BTreeMap::new();
    let mut listings = BTreeMap::new();
    let removals = if let MaterializationMode::Remap { plan, .. } = mode {
        plan.modules[&local_name].removals.clone()
    } else {
        let mut removals = Vec::new();
        for directory in [&dep_dir, &original_dir] {
            collect_stale_modules(directory, |path| desired.contains_key(path), &mut removals)
                .map_err(|source| {
                    materialization_prune_error(directory, &local_name, source_span, source)
                })?;
        }
        removals.sort();
        removals
    };
    for (path, contents) in desired {
        let directory = if path.starts_with(&dep_dir) {
            &dep_dir
        } else {
            &original_dir
        };
        let current = crate::path_comparison::check_output_entry(directory, &path, &mut listings)
            .and_then(|()| materialized_file_is_current(&path, &contents))
            .map_err(|source| {
                materialization_write_error(&path, &local_name, source_span, source)
            })?;
        if !current {
            writes.insert(path, contents);
        }
    }
    let updating = mode == MaterializationMode::Update;
    let outcome = if !updating && writes.is_empty() && removals.is_empty() {
        MaterializeOutcome::UpToDate
    } else {
        MaterializeOutcome::Fetched
    };
    let report = DependencyMaterialization {
        outcome,
        source_modules: dep_pkg.modules.len(),
        writes: writes
            .keys()
            .map(|path| project_path(path, consumer_root))
            .collect(),
        removals: removals
            .iter()
            .map(|path| project_path(path, consumer_root))
            .collect(),
        git,
    };
    if !mode.previews()
        && let Some(lock) = initial_lock
    {
        lock.commit()?;
    }
    if outcome == MaterializeOutcome::UpToDate {
        return Ok(report);
    }

    let retype_interface = retype_targets
        .iter()
        .any(|target| !target.newtype_names.is_empty());
    let pending = PendingDependencyMaterialization {
        gate: if retype_interface {
            DependencyPublicationGate::RetypeInterface
        } else {
            DependencyPublicationGate::RehostRoles
        },
        dep_dir,
        original_dir,
        local_name,
        source_span,
        writes,
        removals,
    };
    if retype_interface || validation.has_selected_rehost {
        validation.pending.push(pending);
    } else {
        publish_materialized_dependency(pending, &mut validation.preview)?;
    }
    Ok(report)
}

#[cfg(feature = "cli")]
fn project_path(path: &Path, root: &Path) -> PathBuf {
    path.strip_prefix(root).unwrap_or(path).to_owned()
}

#[cfg(feature = "cli")]
#[derive(Default)]
struct MaterializationPreview {
    writes: SourceOverlay,
    removals: BTreeSet<PathBuf>,
}

#[cfg(feature = "cli")]
impl MaterializationPreview {
    fn parse_package_files(&self, root: &Path) -> Result<ParsedPackage, WalkError> {
        let mut files = Vec::new();
        let replaced = self
            .removals
            .iter()
            .chain(self.writes.files.keys())
            .cloned()
            .collect();
        collect_current_kio_files(root, root, &mut files, &replaced, |_| true, &mut Vec::new())?;
        // Every planned write is in a checked, real directory of this
        // dependency. Stale manifests below it are in the removal plan.
        files.extend(self.writes.files.keys().cloned());
        files.sort();
        files.dedup();
        parse_package_file_list(root, &self.writes, &files, None)
    }
}

#[cfg(feature = "cli")]
fn publish_materialized_dependency(
    pending: PendingDependencyMaterialization,
    preview: &mut Option<MaterializationPreview>,
) -> Result<(), LocatedError> {
    let PendingDependencyMaterialization {
        dep_dir,
        original_dir,
        local_name,
        source_span,
        writes,
        removals,
        ..
    } = pending;
    if let Some(preview) = preview {
        preview.writes.files.extend(
            writes
                .into_iter()
                .filter(|(path, _)| path.starts_with(&dep_dir)),
        );
        preview.removals.extend(removals);
        return Ok(());
    }

    for (out_path, canonical_source) in &writes {
        write_materialized_file(out_path, canonical_source).map_err(|source| {
            materialization_write_error(out_path, &local_name, source_span, source)
        })?;
    }
    for stale in removals {
        fs::remove_file(&stale).map_err(|source| {
            materialization_prune_error(&dep_dir, &local_name, source_span, source)
        })?;
        // Only directories that lost a module can become empty. Stop at
        // the first retained sibling and never remove the dependency root.
        let base = if stale.starts_with(&dep_dir) {
            &dep_dir
        } else {
            &original_dir
        };
        for parent in stale.ancestors().skip(1).take_while(|dir| *dir != base) {
            if fs::remove_dir(parent).is_err() {
                break;
            }
        }
    }
    Ok(())
}

/// Replacing a link is a write even if its current target has the right
/// bytes. Pruning a stale module can break the path to that target.
#[cfg(feature = "cli")]
fn materialized_file_is_current(path: &Path, contents: &str) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => Ok(false),
        Ok(metadata) if metadata.is_file() => {
            Ok(fs::read(path).is_ok_and(|bytes| bytes == contents.as_bytes()))
        }
        Ok(_) => Err(io::Error::other("expected a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(feature = "cli")]
fn materialization_write_error(
    path: &Path,
    local_name: &str,
    source_span: Span,
    source: io::Error,
) -> LocatedError {
    LocatedError {
        file_path: path.to_path_buf(),
        error: Error::dep(
            source_span,
            format!(
                "dependency `{local_name}`: cannot write materialized module to `{}`: {source}",
                DisplayPath(path),
            ),
        ),
    }
}

#[cfg(feature = "cli")]
fn materialization_prune_error(
    dep_dir: &Path,
    local_name: &str,
    source_span: Span,
    source: io::Error,
) -> LocatedError {
    LocatedError {
        file_path: dep_dir.to_path_buf(),
        error: Error::dep(
            source_span,
            format!(
                "dependency `{local_name}`: cannot prune the materialization directory `{}`: {source}",
                DisplayPath(dep_dir),
            ),
        ),
    }
}

/// The same stale entries drive preview and publication. Leave directory
/// links alone, including links to another package's entire source tree.
#[cfg(feature = "cli")]
fn collect_stale_modules(
    directory: &Path,
    desired: impl Fn(&Path) -> bool,
    removals: &mut Vec<PathBuf>,
) -> io::Result<()> {
    if !crate::path_comparison::check_destination_directory(directory)? {
        return Ok(());
    }
    visit_dependency_files(directory, &mut |entry| {
        let path = entry.path();
        if desired(&path) {
            return Ok(());
        }
        let kind = entry.file_type()?;
        // A dangling .kio link can become a live module as soon as
        // another planned write supplies its target. List the link itself.
        if kind.is_symlink() {
            match fs::metadata(&path) {
                Ok(target) if !target.is_file() => return Ok(()),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        removals.push(path);
        Ok(())
    })
}

#[cfg(feature = "cli")]
fn write_materialized_file(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::cmd::atomic_write::write_atomic(path, contents.as_bytes())
}

#[cfg(feature = "cli")]
fn collect_kio_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), WalkError> {
    collect_current_kio_files(root, dir, out, &BTreeSet::new(), |_| true, &mut Vec::new())
}

/// Follow the compiler's package boundaries, pruning directories before
/// reading them when a tool only consumes a subset of the package.
/// Include linked boundary manifests so writers protect their targets.
#[cfg(feature = "cli")]
pub(crate) fn package_input_paths_in(
    root: &Path,
    descend: fn(&Path) -> bool,
) -> io::Result<Vec<PathBuf>> {
    let mut boundary_links = Vec::new();
    let mut files = selected_sources(root, descend, &mut boundary_links)?;
    files.extend(boundary_links);
    Ok(files)
}

#[cfg(feature = "cli")]
pub(crate) fn package_source_paths_in(root: &Path, selected: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = selected_sources(
        root,
        |dir| dir.starts_with(selected) || selected.starts_with(dir),
        &mut Vec::new(),
    )?;
    files.retain(|path| path.starts_with(selected));
    Ok(files)
}

#[cfg(feature = "cli")]
fn selected_sources(
    root: &Path,
    descend: impl Fn(&Path) -> bool + Copy,
    boundary_links: &mut Vec<PathBuf>,
) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_current_kio_files(
        root,
        root,
        &mut files,
        &BTreeSet::new(),
        descend,
        boundary_links,
    )
    .map_err(|error| match error {
        WalkError::Io { source, .. } => source,
        _ => unreachable!("file discovery performs only directory and metadata reads"),
    })?;
    Ok(files)
}

#[cfg(feature = "cli")]
fn collect_current_kio_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<PathBuf>,
    removed: &BTreeSet<PathBuf>,
    descend: impl Fn(&Path) -> bool + Copy,
    boundary_links: &mut Vec<PathBuf>,
) -> Result<(), WalkError> {
    #[cfg(test)]
    if dir == root {
        BUILD_INPUT_WORK.with_borrow_mut(|work| {
            if let Some(work) = work {
                work.inventories += 1;
            }
        });
    }
    visit(root, dir, out, removed, descend, boundary_links, None)
}

#[cfg(feature = "cli")]
fn visit(
    root: &Path,
    dir: &Path,
    out: &mut Vec<PathBuf>,
    removed: &BTreeSet<PathBuf>,
    descend: impl Fn(&Path) -> bool + Copy,
    boundary_links: &mut Vec<PathBuf>,
    sources: Option<&crate::file_kind::PackageSources>,
) -> Result<(), WalkError> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| WalkError::Io {
            path: dir.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| WalkError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.path());

    let root_sources;
    let sources = if let Some(sources) = sources {
        for entry in &entries {
            if !removed.contains(&entry.path())
                && is_package_entry(entry).map_err(|source| WalkError::Io {
                    path: entry.path(),
                    source,
                })?
            {
                if entry.path().is_symlink() {
                    boundary_links.push(entry.path());
                }
                return Ok(());
            }
        }
        sources
    } else {
        // Only metadata at this root defines the selection. In particular a
        // stale remapped tree cannot provide modules after its declaration goes.
        let mut names = Vec::new();
        for entry in &entries {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if (crate::file_kind::is_package_file(name) || crate::file_kind::is_dep_file(name))
                && !removed.contains(&entry.path())
                && is_file_entry(entry).map_err(|source| WalkError::Io {
                    path: entry.path(),
                    source,
                })?
            {
                names.push(name.to_owned());
            }
        }
        root_sources =
            crate::file_kind::PackageSources::from_root_files(names.iter().map(String::as_str));
        &root_sources
    };

    for entry in entries {
        let path = entry.path();
        if removed.contains(&path) {
            continue;
        }
        let file_type = entry.file_type().map_err(|source| WalkError::Io {
            path: path.clone(),
            source,
        })?;
        let relative = path
            .strip_prefix(root)
            .expect("a listed entry is below its root");
        if file_type.is_dir() {
            if sources.visits(relative) && descend(&path) {
                visit(
                    root,
                    &path,
                    out,
                    removed,
                    descend,
                    boundary_links,
                    Some(sources),
                )?;
            }
        } else if sources.includes(relative)
            && is_file_entry(&entry).map_err(|source| WalkError::Io {
                path: path.clone(),
                source,
            })?
        {
            out.push(path);
        }
    }
    Ok(())
}

/// One discovered package root: the directory holding its
/// `<name>.pkg.kio` file, plus the package name (the file stem).
#[cfg(feature = "cli")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPackageRoot {
    /// The directory the package file lives in — the root each
    /// package's source walk is rooted at.
    pub dir: PathBuf,
    /// The absolute path to the `<name>.pkg.kio` file.
    pub package_file: PathBuf,
    /// The package name (the `.pkg.kio` stem).
    pub name: String,
}

/// The marker file `kio build` drops into every directory it creates for
/// generated output or on-disk caches (`prepare_target_dir`, the cache
/// `open` paths). Package discovery prunes any directory containing this
/// marker, so a package nested under a *custom* (non-`out`, non-hidden)
/// `cache "<path>";` or emit-output path is neither re-discovered (and
/// re-built into ever-deeper trees) nor shadows a real package. The
/// `out` / `target` / `.*` name heuristic stays as a fast-path that
/// avoids a `read_dir` probe for the common layout.
#[cfg(feature = "cli")]
pub const DISCOVERY_SKIP_MARKER: &str = ".kio-generated";

/// Drop the [`DISCOVERY_SKIP_MARKER`] into `dir` so package discovery
/// prunes it. Best-effort: a failure to write the marker is not fatal to
/// the build (discovery still has the name heuristic), so the error is
/// swallowed.
#[cfg(feature = "cli")]
pub fn mark_generated_dir(dir: &Path) {
    let _ = fs::write(dir.join(DISCOVERY_SKIP_MARKER), b"");
}

/// Whether `dir` carries the [`DISCOVERY_SKIP_MARKER`] (a generated /
/// cache directory discovery must not descend into).
#[cfg(feature = "cli")]
fn is_generated_dir(dir: &Path) -> bool {
    dir.join(DISCOVERY_SKIP_MARKER).exists()
}

/// Whether a `kio sig` positional has package-path selector syntax.
/// Validation depends on spelling, independently of cwd filesystem state.
pub fn is_package_selector_arg(arg: &str) -> bool {
    arg.contains('/')
        || arg.contains(std::path::MAIN_SEPARATOR)
        || crate::file_kind::is_package_file(arg)
}

/// Discover every package root in `cwd`'s subtree.
///
/// A directory containing one or more `<name>.pkg.kio` files is a
/// package root. Discovery continues below each root so that a nested
/// package is surfaced as its own entry; the package module walk later
/// prunes nested roots, keeping the two module trees disjoint. A
/// directory holding more than one `*.pkg.kio` is ambiguous (two
/// packages claiming one module tree) and surfaced as
/// [`WalkError::MultiplePackageFiles`], mirroring [`walk`].
///
/// Roots are returned sorted by directory then name, so the fan-out
/// order over discovered packages is deterministic. The fan-out
/// consumers (`kio build`, `kio doc build`, `kio sig`) root one
/// independent package compile at each entry.
#[cfg(feature = "cli")]
pub fn discover_package_roots(cwd: &Path) -> Result<Vec<DiscoveredPackageRoot>, WalkError> {
    let root = canonicalize(cwd).map_err(|source| WalkError::CanonicalizeRoot {
        path: cwd.to_path_buf(),
        source,
    })?;
    let mut out = Vec::new();
    collect_package_roots(&root, &mut out)?;
    out.sort_by(|a, b| a.dir.cmp(&b.dir).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

#[cfg(feature = "cli")]
fn collect_package_roots(
    dir: &Path,
    out: &mut Vec<DiscoveredPackageRoot>,
) -> Result<(), WalkError> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| WalkError::Io {
            path: dir.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| WalkError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.path());

    let mut package_files: Vec<PathBuf> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| WalkError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            // Skip build-artifact (`out`, `target`) and hidden (`.*`)
            // directories — mirrors `kio fmt`'s walker. Without this the
            // discovery descends into a package's own emitted output
            // (`out/kio-prime/<pkg>.pkg.kio`, the artifact-cache `tree/`
            // copies) and re-builds them as separate packages, which on
            // a Kio'-roundtrip build recurses into ever-deeper `out/`
            // trees.
            //
            // The name list is a fast-path; the authoritative prune is
            // the generated-dir marker (`DISCOVERY_SKIP_MARKER`), which
            // `kio build` drops into every output / cache dir it creates.
            // It catches a package nested under a *custom* (non-`out`,
            // non-hidden) `cache "<path>";` or emit path, which the name
            // heuristic alone would miss — leaving that package invisible
            // or re-discovered.
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name == "out" || name == "target" || name.starts_with('.') {
                continue;
            }
            if is_generated_dir(&path) {
                continue;
            }
            subdirs.push(path);
        } else if is_package_entry(&entry).map_err(|source| WalkError::Io {
            path: path.clone(),
            source,
        })? {
            package_files.push(path);
        }
    }

    match package_files.len() {
        0 => {}
        1 => {
            subdirs.retain(|path| path.file_name().is_none_or(|name| name != "deps"));
            let package_file = package_files.into_iter().next().unwrap();
            let name = package_file
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(crate::file_kind::package_stem)
                .unwrap_or("pkg")
                .to_owned();
            out.push(DiscoveredPackageRoot {
                dir: dir.to_path_buf(),
                package_file,
                name,
            });
        }
        _ => {
            return Err(WalkError::MultiplePackageFiles {
                root: dir.to_path_buf(),
                paths: package_files,
            });
        }
    }
    // Always descend: a package nested inside another package's source
    // tree is a separate package built by its own rooted walk. The
    // enclosing package's walk (rooted at its directory) prunes the
    // nested root, so the two trees don't overlap — each module belongs
    // to exactly one package.
    for subdir in subdirs {
        collect_package_roots(&subdir, out)?;
    }
    Ok(())
}

#[cfg(feature = "cli")]
fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path)
}

#[derive(Debug)]
pub enum WalkError {
    CanonicalizeRoot {
        path: PathBuf,
        source: io::Error,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
    ReadFile {
        path: PathBuf,
        source: io::Error,
    },
    MultiplePackageFiles {
        root: PathBuf,
        paths: Vec<PathBuf>,
    },
    Parse {
        path: PathBuf,
        source_text: String,
        error: Error,
    },
}

impl WalkError {
    pub fn into_located(self) -> LocatedError {
        match self {
            WalkError::CanonicalizeRoot { path, source } => LocatedError {
                file_path: path.clone(),
                error: Error::internal(
                    Span::new(0, 0),
                    format!(
                        "cannot resolve package root `{}`: {source}",
                        DisplayPath(&path)
                    ),
                ),
            },
            WalkError::Io { path, source } | WalkError::ReadFile { path, source } => LocatedError {
                file_path: path.clone(),
                error: Error::internal(
                    Span::new(0, 0),
                    format!("cannot read `{}`: {source}", DisplayPath(&path)),
                ),
            },
            WalkError::MultiplePackageFiles { root, paths } => {
                let rendered = paths
                    .iter()
                    .map(|path| format!("`{}`", DisplayPath(path)))
                    .collect::<Vec<_>>()
                    .join(", ");
                LocatedError {
                    file_path: root.clone(),
                    error: Error::import(
                        Span::new(0, 0),
                        format!(
                            "multiple package files at package root `{}`: {rendered}",
                            DisplayPath(&root)
                        ),
                    ),
                }
            }
            WalkError::Parse { path, error, .. } => LocatedError {
                file_path: path,
                error,
            },
        }
    }
}

pub fn collect_sources(parsed: &ParsedPackageCollection) -> BTreeMap<PathBuf, String> {
    let mut sources = BTreeMap::new();
    for pkg in parsed.packages.values() {
        for (k, v) in &pkg.sources {
            sources.insert(k.clone(), v.clone());
        }
    }
    sources
}

pub type TypedPackageCollection = PackageCollection<Prime>;

pub fn find_package_entry<'a, P: Phase>(
    workspace: &'a PackageCollection<P>,
    canonical_dir: &Path,
    package_name: &str,
) -> Option<&'a PackageEntry<P>> {
    workspace.packages.get(&PackageKey {
        canonical_dir: canonical_dir.to_path_buf(),
        package_name: package_name.to_owned(),
    })
}

pub fn substitute_type<P>(ty: &Type<P>, subst: &HashMap<String, Type<P>>) -> Type<P>
where
    P: Phase + Clone,
{
    crate::pass::typecheck_core::subst_type(ty, subst)
}

#[cfg(all(test, feature = "cli"))]
mod tests {

    #[cfg(feature = "cli")]
    #[test]
    fn import_grammar_provider_read_observer_calibration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("syntax.kio");
        fs::write(&path, "mod syntax;").unwrap();
        let mut overlay = SourceOverlay::empty();
        overlay.insert(path.clone(), "mod syntax;".to_owned());
        let (read, attempts) =
            import_grammar_with_denied_reads([path.clone()], || overlay.read(&path));
        assert_eq!(read.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(attempts, vec![path]);
    }

    #[test]
    fn import_grammar_provider_denied_entrypoints() {
        use crate::pass::parser::{self, IMPORT_GRAMMAR_CONSUMER, import_grammar_assert_consumer};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("syntax.kio");
        let consumer_path = dir.path().join("app/main.kio");
        for present in [false, true] {
            if present {
                fs::write(&path, "provider bytes must not be read").unwrap();
            }
            let (_, attempts) = import_grammar_with_denied_reads([path.clone()], || {
                import_grammar_assert_consumer(&parser::parse(IMPORT_GRAMMAR_CONSUMER).unwrap());
                import_grammar_assert_consumer(
                    &parser::parse_lazy(IMPORT_GRAMMAR_CONSUMER)
                        .unwrap()
                        .force_all()
                        .unwrap(),
                );
                import_grammar_assert_consumer(
                    &parser::parse_module_file(IMPORT_GRAMMAR_CONSUMER)
                        .unwrap()
                        .module,
                );
                import_grammar_assert_consumer(
                    &parser::parse_module_file_lazy(IMPORT_GRAMMAR_CONSUMER)
                        .unwrap()
                        .force_all()
                        .unwrap()
                        .module,
                );
                import_grammar_assert_consumer(
                    &parse_module_file_with_file_context(IMPORT_GRAMMAR_CONSUMER, &consumer_path)
                        .unwrap()
                        .module,
                );
                let (recovered, errors) =
                    parser::parse_recover_imports(IMPORT_GRAMMAR_CONSUMER).unwrap();
                assert!(errors.is_empty());
                import_grammar_assert_consumer(&recovered);
            });
            assert!(attempts.is_empty(), "{attempts:?}");
        }
        eprintln!("provider denial: source_states=2 entrypoints=6 attempts=0");
    }
    use super::*;

    fn lazy_module(source: &str) -> crate::ast::Module<crate::ast::Surface> {
        crate::pass::parser::parse_module_file_lazy(source)
            .expect("lazy module")
            .module
    }

    fn parsed_module(source: &str) -> crate::ast::Module<crate::ast::Surface> {
        crate::pass::parser::parse(source).expect("module")
    }

    fn retype_decl(from: &str, to: &str, type_name: Option<&str>) -> crate::ast::RetypeDecl {
        let suffix = type_name.map_or_else(String::new, |name| format!(".{name}"));
        let source = format!(
            "dep fixture; source {{ path \"../fixture/fixture.pkg.kio\"; }} retype {from}{suffix} to {to}{suffix};"
        );
        crate::pass::parser::parse_dependency_file(&source, None)
            .expect("dependency fixture")
            .retype
            .into_iter()
            .next()
            .expect("one retype declaration")
    }

    fn retype_dependency(statements: &str) -> crate::ast::DependencyFile<Surface> {
        crate::pass::parser::parse_dependency_file(
            &format!("dep widget; source {{ path \"../widget/widget.pkg.kio\"; }} {statements}"),
            None,
        )
        .expect("dependency fixture")
    }

    fn retype_source_modules() -> Vec<(PathBuf, Module<Surface>)> {
        vec![
            (
                PathBuf::from("store.kio"),
                parsed_module(
                    "mod store; pub type { A: . { pub mk; pub get; }; }; pub type { B: . { pub mk; pub get; }; };",
                ),
            ),
            (
                PathBuf::from("next/one.kio"),
                parsed_module("mod next/one; pub type { A: . { pub mk; pub get; }; };"),
            ),
            (
                PathBuf::from("next/two.kio"),
                parsed_module("mod next/two; pub type { A: . { pub mk; pub get; }; };"),
            ),
        ]
    }

    fn module_path(path: &str) -> crate::ast::ModulePath {
        parsed_module(&format!("mod {path};")).path
    }

    fn target_names<'a>(
        targets: &'a [(crate::ast::ModulePath, std::collections::BTreeSet<String>)],
        path: &str,
    ) -> Vec<&'a str> {
        targets
            .iter()
            .find(|(target, _)| module_path_surface(target) == path)
            .map(|(_, names)| names.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    fn selective_import_names(module: &Module<Surface>, path: &str) -> Vec<String> {
        module
            .imports
            .iter()
            .find_map(|import_| match &import_.kind {
                crate::ast::ImportKind::Selective { items, from }
                    if module_path_surface(from) == path =>
                {
                    Some(
                        items
                            .iter()
                            .filter_map(crate::ast::ImportItem::as_name)
                            .map(str::to_owned)
                            .collect(),
                    )
                }
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn rehost_rejects_repeated_source_paths_regardless_of_target_or_order() {
        for (first, second) in [("one", "one"), ("one", "two"), ("two", "one")] {
            let dependency = retype_dependency(&format!(
                "rehost widget/api to {first}; rehost widget/api to {second};"
            ));
            let error = validate_rehost_selectors(&dependency.rehost)
                .expect_err("each repeated source selector is invalid");
            assert!(matches!(error, Error::Dep(_)));
            let diagnostic = error.diagnostic();
            assert_eq!(diagnostic.span, dependency.rehost[1].span);
            assert_eq!(diagnostic.secondary().len(), 1);
            assert_eq!(diagnostic.secondary()[0].span, dependency.rehost[0].span);
            assert_eq!(
                diagnostic.message,
                "`rehost` source module `widget/api` is selected more than once"
            );
        }
    }

    #[test]
    fn rehost_accepts_disjoint_source_paths_with_shared_targets() {
        let dependency = retype_dependency(
            "rehost widget/one/api to provider; rehost widget/two/api to provider; \
             rehost widget/api to provider;",
        );
        validate_rehost_selectors(&dependency.rehost).expect("full paths distinguish selectors");
        validate_rehost_selectors(&[]).expect("no rehost selectors");
    }

    fn assert_duplicate_rehost_preserves_tree(force: bool, existing: bool) {
        let dir = tempfile::tempdir().expect("rehost fixture");
        let write = |path: &str, source: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        };
        write("consumer/app.pkg.kio", "pkg app;");
        write(
            "consumer/src/provider.kio",
            "mod provider; pub fn ping() -> . { () }",
        );
        write("library/widget.pkg.kio", "pkg widget; bridge { api; }");
        write("library/src/api.kio", "mod api; host fn ping() -> .;");
        let source = "dep widget; source { path \"../library/widget.pkg.kio\"; } ";
        write(
            "consumer/widget.dep.kio",
            &format!("{source} rehost widget/api to provider;"),
        );
        let root = dir.path().join("consumer");
        let mut before = BTreeMap::new();
        if existing {
            write("library/src/old.kio", "mod old;");
            materialize_dependencies_filtered(&root, None, false).expect("valid first fetch");
            for name in ["api.kio", "old.kio"] {
                before.insert(
                    name,
                    fs::read(root.join("deps/remapped/widget").join(name)).unwrap(),
                );
            }
            fs::remove_file(dir.path().join("library/src/old.kio")).unwrap();
        }
        write(
            "library/src/api.kio",
            "mod api; host fn ping() -> .; pub fn added() -> . { () }",
        );
        write("library/src/added.kio", "mod added;");
        write(
            "consumer/widget.dep.kio",
            &format!("{source} rehost widget/api to provider; rehost widget/api to provider;"),
        );
        let result = materialize_dependencies_filtered(&root, None, force);
        let observed = ["api.kio", "old.kio", "added.kio"].map(|name| {
            (
                name,
                fs::read(root.join("deps/remapped/widget").join(name)).ok(),
            )
        });
        let expected =
            ["api.kio", "old.kio", "added.kio"].map(|name| (name, before.get(name).cloned()));
        assert_eq!(
            observed, expected,
            "duplicate rehost must not create, replace or prune output"
        );
        if !existing {
            assert!(!root.join("deps/remapped/widget").exists());
        }
        let error = result.expect_err("duplicate selector is rejected before publication");
        let canonical_root = root.canonicalize().expect("canonical fixture root");
        assert_eq!(error.file_path, canonical_root.join("widget.dep.kio"));
        assert!(error.error.diag().1.contains("selected more than once"));
    }

    #[test]
    fn rehost_duplicate_preserves_absent_tree() {
        assert_duplicate_rehost_preserves_tree(false, false);
    }

    #[test]
    fn rehost_duplicate_preserves_absent_tree_during_update() {
        assert_duplicate_rehost_preserves_tree(true, false);
    }

    #[test]
    fn rehost_duplicate_preserves_existing_tree() {
        assert_duplicate_rehost_preserves_tree(false, true);
    }

    #[test]
    fn rehost_duplicate_preserves_existing_tree_during_update() {
        assert_duplicate_rehost_preserves_tree(true, true);
    }

    fn rehost_role_fixture(provider: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, source) in [
            ("consumer/app.pkg.kio", "pkg app;"),
            ("consumer/src/provider.kio", provider),
            ("library/widget.pkg.kio", "pkg widget;"),
            (
                "library/src/api.kio",
                "mod api; host type Value role(bool);",
            ),
            (
                "consumer/widget.dep.kio",
                "dep widget; source { path \"../library/widget.pkg.kio\"; } rehost widget/api to provider;",
            ),
        ] {
            write_retype_fixture(dir.path(), path, source);
        }
        dir
    }

    #[test]
    fn rehost_role_follows_aliases_and_rechecks_unchanged_dependencies() {
        let dir = rehost_role_fixture(
            "mod provider; pub host type Flag role(bool); pub type Value = Flag;",
        );
        let root = dir.path().join("consumer");
        for (force, expected) in [
            (false, MaterializeOutcome::Fetched),
            (false, MaterializeOutcome::UpToDate),
            (true, MaterializeOutcome::Fetched),
        ] {
            let outcomes = materialize_dependencies_filtered(&root, None, force).unwrap();
            assert_eq!(outcomes["widget"], expected);
        }
        let before = fs::read(root.join("deps/remapped/widget/api.kio")).unwrap();
        for replacement in [
            "mod provider; pub host type Value;",
            "mod provider; pub host type Value role(str);",
            "mod provider; pub type Value = .;",
        ] {
            write_retype_fixture(dir.path(), "consumer/src/provider.kio", replacement);
            for force in [false, true] {
                let error = materialize_dependencies_filtered(&root, None, force).unwrap_err();
                assert!(error.error.diag().1.contains("requires role(bool)"));
                assert_eq!(
                    error.file_path,
                    root.canonicalize().unwrap().join("widget.dep.kio")
                );
                assert_eq!(
                    fs::read(root.join("deps/remapped/widget/api.kio")).unwrap(),
                    before
                );
            }
        }
    }

    #[test]
    fn rehost_role_rejects_before_creating_or_replacing_the_dependency() {
        for existing in [false, true] {
            let dir = rehost_role_fixture("mod provider; pub host type Value role(bool);");
            let root = dir.path().join("consumer");
            let before = if existing {
                materialize_dependencies_filtered(&root, None, false).unwrap();
                Some(fs::read(root.join("deps/remapped/widget/api.kio")).unwrap())
            } else {
                None
            };
            write_retype_fixture(
                dir.path(),
                "consumer/src/provider.kio",
                "mod provider; pub host type Value role(i32);",
            );
            write_retype_fixture(dir.path(), "library/src/added.kio", "mod added;");
            for force in [false, true] {
                let error = materialize_dependencies_filtered(&root, None, force).unwrap_err();
                assert!(error.error.diag().1.contains("replacement has role(i32)"));
                assert_eq!(
                    fs::read(root.join("deps/remapped/widget/api.kio")).ok(),
                    before
                );
                assert!(!root.join("deps/remapped/widget/added.kio").exists());
                if !existing {
                    assert!(!root.join("deps/remapped/widget").exists());
                }
            }
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn rehost_role_rejects_compiler_carrier_through_an_alias() {
        let dir = rehost_role_fixture(
            "mod provider; import __comptime__; type Flag = Comptime_bool; pub type Value = Flag;",
        );
        let root = dir.path().join("consumer");
        let error = materialize_dependencies_filtered(&root, None, false).unwrap_err();
        assert!(error.error.diag().1.contains("requires role(bool)"));
        assert!(
            error
                .error
                .diag()
                .1
                .contains("replacement has no literal role")
        );
        assert!(!root.join("deps/remapped/widget").exists());
    }

    #[test]
    fn rehost_role_resolves_later_selected_and_unselected_providers() {
        let dir = rehost_role_fixture(
            "mod provider; import zeta/api as flags; pub type Value = flags.Flag;",
        );
        for (path, source) in [
            ("flags/flags.pkg.kio", "pkg flags;"),
            (
                "flags/src/api.kio",
                "mod api; pub host type Flag role(bool);",
            ),
            (
                "consumer/zeta.dep.kio",
                "dep zeta; source { path \"../flags/flags.pkg.kio\"; }",
            ),
        ] {
            write_retype_fixture(dir.path(), path, source);
        }
        let root = dir.path().join("consumer");
        materialize_dependencies_filtered(&root, None, false).unwrap();
        let only = BTreeSet::from(["widget".to_owned()]);
        let outcomes = materialize_dependencies_filtered(&root, Some(&only), false).unwrap();
        assert_eq!(outcomes["widget"], MaterializeOutcome::UpToDate);
        let widget_before = fs::read(root.join("deps/remapped/widget/api.kio")).unwrap();
        let zeta_before = fs::read(root.join("deps/remapped/zeta/api.kio")).unwrap();
        write_retype_fixture(
            dir.path(),
            "flags/src/api.kio",
            "mod api; pub host type Flag role(str);",
        );
        assert!(materialize_dependencies_filtered(&root, None, true).is_err());
        assert_eq!(
            fs::read(root.join("deps/remapped/widget/api.kio")).unwrap(),
            widget_before
        );
        assert_eq!(
            fs::read(root.join("deps/remapped/zeta/api.kio")).unwrap(),
            zeta_before
        );
        fs::remove_dir_all(root.join("deps/remapped/widget")).unwrap();
        fs::remove_dir_all(root.join("deps/remapped/zeta")).unwrap();
        assert!(materialize_dependencies_filtered(&root, None, false).is_err());
        assert!(!root.join("deps/remapped/widget").exists());
        assert!(!root.join("deps/remapped/zeta").exists());
    }

    #[test]
    fn retype_rejects_every_second_selector_for_one_exact_source_nominal() {
        let cases = [
            // Exact per-type repetition is invalid even when the target is
            // byte-identical.
            "retype widget/store.A to core/one.A; \
             retype widget/store.A to core/one.A;",
            // Distinct and potentially convergent target paths do not make
            // two selectors for the source nominal unambiguous.
            "retype widget/store.A to widget/next/one.A; \
             retype widget/store.A to widget/next/two.A; \
             retype widget/next/one.A to core/final.A; \
             retype widget/next/two.A to core/final.A;",
            "retype widget/store to core/one; \
             retype widget/store to core/one;",
            "retype widget/store to core/all; \
             retype widget/store.A to core/one.A;",
            "retype widget/store.A to core/one.A; \
             retype widget/store to core/all;",
        ];
        let modules = retype_source_modules();
        for statements in cases {
            let dependency = retype_dependency(statements);
            let error = resolve_retype_selections("widget", &dependency.retype, &modules)
                .expect_err("overlapping selector must be rejected");
            assert!(
                matches!(error, Error::Dep(_)),
                "selector failure must remain a dependency error: {error:?}"
            );
            assert_eq!(
                error.diagnostic().span,
                dependency.retype[1].span,
                "the later selector must be primary for {statements}"
            );
            assert_eq!(
                error.diagnostic().secondary().len(),
                1,
                "the first selector must be retained for {statements}"
            );
            assert_eq!(
                error.diagnostic().secondary()[0].span,
                dependency.retype[0].span,
                "the first selector must be secondary for {statements}"
            );
            assert!(
                error
                    .diagnostic()
                    .message
                    .contains("source newtype `widget/store.A` is selected more than once"),
                "got: {error:?}"
            );
        }
    }

    #[test]
    fn retype_accepts_disjoint_exact_source_selectors() {
        let dependency = retype_dependency(
            "retype widget/store.A to core/one.A; \
             retype widget/store.B to core/two.B;",
        );
        let modules = retype_source_modules();
        let selections = resolve_retype_selections("widget", &dependency.retype, &modules)
            .expect("disjoint selectors");
        assert_eq!(selections.len(), 2);
        assert_eq!(selections[0].newtypes[0].name(), "A");
        assert_eq!(selections[1].newtypes[0].name(), "B");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_inventory_distinguishes_nominal_entries_from_aliases() {
        let module = parsed_module(
            "mod store; type { Plain: . { mk; get; }; } pub type { Box[*F][A]<X>: F[A] & X; } type Later[*G][B] = Box[G][B] & { Flag: .; }; type Forwarded[*F][A] = Box[F][A]; rec { type { Node: Edge { mk; get; }; }; type { Edge: Node; }; }",
        );
        let nominals = declared_retype_nominals(&module);
        assert_eq!(
            nominals
                .iter()
                .map(DeclaredRetypeNominal::name)
                .collect::<Vec<_>>(),
            ["Plain", "Box", "Flag", "Node", "Edge"],
        );
        let snapshots = nominals
            .iter()
            .map(DeclaredRetypeNominal::snapshot)
            .collect::<Vec<_>>();
        assert_eq!(snapshots[1].declaration.type_params.len(), 2);
        assert_eq!(snapshots[1].declaration.existential_params.len(), 1);
        assert_eq!(snapshots[1].declaration.existential_params[0].name, "X");
        assert!(snapshots[1].declaration.vis.is_pub());
        assert!(retype_head_visibility(&module, "Box").unwrap().is_pub());
        assert!(!nominals.iter().any(|nominal| nominal.name() == "Forwarded"));
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_selection_retains_duplicate_source_declaration_occurrences() {
        let module = parsed_module("mod store; type { Foo: .; } type { Foo: .; }");
        let modules = vec![(PathBuf::from("store.kio"), module)];
        let dependency = retype_dependency("retype widget/store.Foo to core/one.Foo;");
        let selections = resolve_retype_selections("widget", &dependency.retype, &modules)
            .expect("one selector preserves both occurrences for source legality checking");
        assert_eq!(selections.len(), 1);
        assert_eq!(selections[0].newtypes.len(), 2);
        let first = selections[0].newtypes[0].snapshot();
        let second = selections[0].newtypes[1].snapshot();
        assert_ne!(first.declaration.name_span, second.declaration.name_span);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn provider_alias_allocation_avoids_existing_ordinary_bindings() {
        let source = "mod source; type { Foo: .; } type Core_store = Foo;";
        let provider = module_path("core/store");
        assert_eq!(
            fresh_provider_alias(&parsed_module(source), &provider),
            "_rehost_gdgphcgfcphdhegphcgf"
        );
        let with_value = parsed_module(&format!(
            "{source} fn _rehost_gdgphcgfcphdhegphcgf() -> . {{ () }}"
        ));
        assert_eq!(
            fresh_provider_alias(&with_value, &provider),
            "_rehost_gdgphcgfcphdhegphcgf_n2"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_duplicate_nominals_reach_original_source_validation() {
        let original = parsed_module("mod widget/store; pub type { Foo: .; } pub type { Foo: .; }");
        let source_path = PathBuf::from("widget/store.kio");
        let source_modules = BTreeMap::from([(
            module_path_surface(&original.path),
            (
                source_path.clone(),
                dependency_type_projection(original.clone()),
            ),
        )]);
        let mut source = original;
        let target = RetypeTarget {
            from: source.path.clone(),
            newtype_names: ["Foo".to_owned()].into_iter().collect(),
            to: module_path("core/store"),
            span: Span::new(1, 2),
        };
        apply_retype(&mut source, &[target])
            .expect("duplicate written declarations remain in original-source validation");
        let mut materialized = vec![(
            PathBuf::from("core/store.kio"),
            parsed_module("mod core/store; pub type { Foo: .; }"),
        )];
        materialized.push((source_path.clone(), source));
        let error = validate_retype_source_semantics(&source_modules, &materialized).expect_err(
            "the ordinary original-source validation rejects the duplicate declarations",
        );
        assert_eq!(error.file_path, source_path);
        assert!(matches!(error.error, Error::Dep(_)));
        assert!(error.error.diag().1.contains("Foo"));
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_counterparts_follow_aliases_across_compact_and_explicit_nominals() {
        let source = parsed_module("mod source; pub type { Foo: .; }");
        let origin = parsed_module("mod origin; pub type { Foo: .; }");
        let relay = parsed_module("mod relay; import origin as o; pub type Foo = o.Foo;");
        let forward = parsed_module("mod forward; import origin as o; pub type Other = o.Foo;");
        let ordinary = parsed_module("mod ordinary; pub type { Foo: . { pub mk; pub get; }; }");
        let modules = [origin, relay.clone(), forward.clone(), ordinary.clone()]
            .into_iter()
            .map(|module| {
                (
                    PathBuf::from(format!("{}.kio", module_path_surface(&module.path))),
                    module,
                )
            })
            .collect::<Vec<_>>();
        let (counterpart, owner) = resolve_retyped_counterpart(&relay, "Foo", &modules)
            .expect("ordinary identity alias reaches the selected nominal");
        assert_eq!(module_path_surface(&owner.path), "origin");
        assert_eq!(counterpart.label(), Some("Foo"));
        assert!(matches!(
            counterpart.declaration(),
            std::borrow::Cow::Owned(_)
        ));
        assert!(resolve_retyped_counterpart(&forward, "Foo", &modules).is_err());
        let (counterpart, _) = resolve_retyped_counterpart(&ordinary, "Foo", &modules)
            .expect("an explicit singleton has the same nominal counterpart shape");
        assert_eq!(counterpart.name(), "Foo");
        assert_eq!(
            counterpart.declaration().type_params.len(),
            declared_retype_nominals(&source)[0]
                .declaration()
                .type_params
                .len(),
        );
        for target in [&relay, &ordinary] {
            let check = DeferredRetypeCheck {
                dep_file_path: PathBuf::from("widget.dep.kio"),
                span: source.meta.span,
                from: source.path.clone(),
                to: target.path.clone(),
                from_newtypes: vec![declared_retype_nominals(&source)[0].snapshot()],
            };
            validate_retype_interface(&[check], &[], &modules)
                .expect("counterpart interface checks ignore compact versus explicit spelling");
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_decomposition_preserves_later_owners_and_exact_alias_edges() {
        let mut source = parsed_module(
            "mod widget/store; pub type { Foo: .; } pub type Later[A] = Foo & { Box[A]: A; }; pub type Still[A] = Box[A]; type Untouched = Foo; pub fn keep(value: Foo) -> Foo { value }",
        );
        let still = source.items[2].clone();
        let untouched = source.items[3].clone();
        let body = source.items[4].clone();
        let origin = parsed_module("mod core/origin; pub type { Foo: .; }");
        let relay = parsed_module(
            "mod core/relay; import core/origin as origin; pub type Foo = origin.Foo;",
        );
        let target = RetypeTarget {
            from: source.path.clone(),
            newtype_names: ["Foo".to_owned()].into_iter().collect(),
            to: relay.path.clone(),
            span: Span::new(1, 2),
        };
        let rewrite = apply_retype(&mut source, &[target]).expect("source-local decomposition");
        assert_eq!(rewrite.imports.len(), 1);
        assert_eq!(module_path_surface(&rewrite.imports[0].to), "core/relay");
        assert!(source.items.iter().any(|item| item == &still));
        assert!(source.items.iter().any(|item| item == &untouched));
        assert!(source.items.iter().any(|item| item == &body));
        let all = vec![
            (PathBuf::from("origin.kio"), origin),
            (PathBuf::from("relay.kio"), relay),
        ];
        assert!(
            source
                .items
                .iter()
                .any(|item| { matches!(item, Item::TypeAlias(alias) if alias.name == "Foo") })
        );
        let fresh = parsed_module(&crate::pretty::pretty_module(&source));
        let mut modules = all;
        modules.push((PathBuf::from("store.kio"), fresh));
        let lowered =
            lower_dependency_type_projection(modules).expect("fresh ordinary nominal aliases");
        let package = dependency_projection_package(lowered).expect("ordinary nominal scopes");
        package.resolve_imports().expect("fresh exact imports");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_nominal_aliases_survive_recursive_owner_partitioning() {
        let mut source = parsed_module(
            "mod widget/store; pub rec type Later = { Foo: .; } | { Bar: Later; }; type Untouched = Foo; pub fn keep(value: Later) -> Later { value }",
        );
        let original_forward = source.items[1].clone();
        let original_body = source.items[2].clone();
        let target = RetypeTarget {
            from: source.path.clone(),
            newtype_names: ["Foo".to_owned()].into_iter().collect(),
            to: module_path("core/store"),
            span: Span::new(1, 2),
        };
        apply_retype(&mut source, &[target]).expect("residual Later/Bar recursion");
        let all = vec![(
            PathBuf::from("core.kio"),
            parsed_module("mod core/store; pub type { Foo: .; }"),
        )];
        let generated = source
            .items
            .iter()
            .position(|item| matches!(item, Item::TypeAlias(alias) if alias.name == "Foo"))
            .unwrap();
        let group = source
            .items
            .iter()
            .position(|item| matches!(item, Item::TypeRecGroup(_)))
            .unwrap();
        let untouched = source
            .items
            .iter()
            .position(|item| item == &original_forward)
            .unwrap();
        assert!(generated < group && group < untouched);
        assert_eq!(source.items.last(), Some(&original_body));
        let Item::TypeRecGroup(group) = &source.items[group] else {
            unreachable!()
        };
        assert_eq!(group.members.len(), 2);
        assert!(group.members.iter().any(|member| {
            matches!(member, crate::ast::TypeRecMember::Labels(labels, ()) if labels.entries[0].name == "Bar")
        }));
        assert!(group.members.iter().any(|member| {
            matches!(member, crate::ast::TypeRecMember::TypeAlias(alias) if alias.name == "Later")
        }));
        let fresh = parsed_module(&crate::pretty::pretty_module(&source));
        let mut all = all;
        all.push((PathBuf::from("store.kio"), fresh));
        lower_dependency_type_projection(all)
            .expect("fresh source retains the ordinary residual SCC");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_nominal_aliases_follow_resized_explicit_recursive_groups() {
        let mut source = parsed_module(
            "mod widget/store; rec { pub type { Foo: Bar; }; pub type { Bar: Foo | Link { pub mk; pub get; }; }; pub type { Link: Bar { pub mk; pub get; }; }; } type Untouched = Foo; pub fn keep(value: Bar) -> Bar { value }",
        );
        let original_forward = source.items[1].clone();
        let original_body = source.items[2].clone();
        let Item::TypeRecGroup(original_group) = &source.items[0] else {
            panic!("the selected label starts inside an explicit recursive group");
        };
        assert_eq!(original_group.members.len(), 3);
        assert!(matches!(
            original_group.members[0],
            crate::ast::TypeRecMember::Labels(_, ())
        ));
        let target = RetypeTarget {
            from: source.path.clone(),
            newtype_names: ["Foo".to_owned()].into_iter().collect(),
            to: module_path("core/store"),
            span: Span::new(1, 2),
        };
        apply_retype(&mut source, &[target])
            .expect("the external Foo alias separates from the retained Bar/Link SCC");
        assert_eq!(
            source.items.len(),
            4,
            "one group becomes an alias and a smaller group"
        );
        let all = vec![(
            PathBuf::from("core/store.kio"),
            parsed_module("mod core/store; pub type { Foo: .; }"),
        )];
        assert!(matches!(&source.items[0], Item::TypeAlias(alias) if alias.name == "Foo"));
        let Item::TypeRecGroup(group) = &source.items[1] else {
            panic!("the residual recursive group follows the acyclic alias");
        };
        assert_eq!(group.members.len(), 2);
        assert!(
            matches!(&group.members[0], crate::ast::TypeRecMember::Newtype(newtype) if newtype.name == "Bar")
        );
        assert!(
            matches!(&group.members[1], crate::ast::TypeRecMember::Newtype(newtype) if newtype.name == "Link")
        );
        assert_eq!(source.items[2], original_forward);
        assert_eq!(source.items[3], original_body);
        let fresh = parsed_module(&crate::pretty::pretty_module(&source));
        let mut all = all;
        all.push((PathBuf::from("store.kio"), fresh));
        lower_dependency_type_projection(all)
            .expect("the residual group reparses without label edges");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_private_nominal_uses_only_an_ordinary_import() {
        let mut source = parsed_module(
            "mod widget/store; type { Foo: .; } fn keep(value: Foo) -> Foo { value }",
        );
        let body = source.items[1].clone();
        let target = RetypeTarget {
            from: source.path.clone(),
            newtype_names: ["Foo".to_owned()].into_iter().collect(),
            to: module_path("core/store"),
            span: Span::new(1, 2),
        };
        apply_retype(&mut source, &[target]).unwrap();
        assert_eq!(source.items.as_slice(), std::slice::from_ref(&body));
        assert_eq!(selective_import_names(&source, "core/store"), ["Foo"]);
        assert_eq!(source.items[0], body);
        assert!(
            !source
                .items
                .iter()
                .any(|item| matches!(item, Item::TypeAlias(alias) if alias.name == "Foo"))
        );
    }

    fn test_retype_graph(
        declarations: &[crate::ast::RetypeDecl],
        names: &BTreeSet<String>,
    ) -> RetypeGraph {
        let mut graph = RetypeGraph::default();
        for decl in declarations {
            let selected = names.iter().map(String::as_str).filter(|name| {
                decl.type_name
                    .as_deref()
                    .is_none_or(|wanted| wanted == *name)
            });
            graph.insert(&decl.from, &decl.to, selected);
        }
        graph
    }

    #[test]
    fn retype_chain_preserves_each_newtypes_terminal_module() {
        let names = ["A".to_owned(), "B".to_owned()].into_iter().collect();
        let later = retype_decl("w2/store", "core/store", Some("A"));
        let mut graph = test_retype_graph(&[later], &names);
        let targets = retype_chain_targets(&module_path("w2/store"), &names, &mut graph);

        assert_eq!(target_names(&targets, "core/store"), ["A"]);
        assert_eq!(target_names(&targets, "w2/store"), ["B"]);
    }

    #[test]
    fn retype_chain_is_name_exact_across_order_module_hops_and_cycles() {
        let names = ["A".to_owned(), "B".to_owned()].into_iter().collect();
        let per_type = [
            retype_decl("w2/store", "core/b", Some("B")),
            retype_decl("w2/store", "core/a", Some("A")),
        ];
        let mut graph = test_retype_graph(&per_type, &names);
        let targets = retype_chain_targets(&module_path("w2/store"), &names, &mut graph);
        assert_eq!(target_names(&targets, "core/a"), ["A"]);
        assert_eq!(target_names(&targets, "core/b"), ["B"]);
        let mut reversed = per_type.to_vec();
        reversed.reverse();
        let mut graph = test_retype_graph(&reversed, &names);
        let reversed_targets = retype_chain_targets(&module_path("w2/store"), &names, &mut graph);
        assert_eq!(target_names(&reversed_targets, "core/a"), ["A"]);
        assert_eq!(target_names(&reversed_targets, "core/b"), ["B"]);

        let module_chain = [
            retype_decl("w2/store", "core/store", None),
            retype_decl("core/store", "origin/store", None),
        ];
        let mut graph = test_retype_graph(&module_chain, &names);
        let targets = retype_chain_targets(&module_path("w2/store"), &names, &mut graph);
        assert_eq!(target_names(&targets, "origin/store"), ["A", "B"]);

        let cycle = [
            retype_decl("w2/store", "w3/store", None),
            retype_decl("w3/store", "w2/store", None),
        ];
        let mut graph = test_retype_graph(&cycle, &names);
        let targets = retype_chain_targets(&module_path("w2/store"), &names, &mut graph);
        assert_eq!(target_names(&targets, "w2/store"), ["A", "B"]);
    }

    #[test]
    fn retype_chain_graph_visits_each_expanded_edge_once_and_memoizes_suffixes() {
        const CHAIN_LEN: usize = 128;
        const NAME_COUNT: usize = 128;
        let declarations = (0..CHAIN_LEN)
            .map(|index| {
                retype_decl(
                    &format!("dep/m{index}"),
                    &format!("dep/m{}", index + 1),
                    None,
                )
            })
            .collect::<Vec<_>>();
        let names = (0..NAME_COUNT)
            .map(|index| format!("T{index}"))
            .collect::<BTreeSet<_>>();
        let mut graph = test_retype_graph(&declarations, &names);
        assert_eq!(graph.work(), (CHAIN_LEN, 0));

        let targets = retype_chain_targets(&module_path("dep/m0"), &names, &mut graph);
        assert_eq!(target_names(&targets, "dep/m128").len(), NAME_COUNT);
        let first_work = graph.work();
        assert_eq!(
            first_work,
            (CHAIN_LEN, NAME_COUNT * (CHAIN_LEN + 1)),
            "one indexed lookup per reachable exact (module, name) node"
        );
        let former_linear_candidate_visits =
            NAME_COUNT * (CHAIN_LEN * (CHAIN_LEN + 1) / 2 + CHAIN_LEN);
        assert_eq!(former_linear_candidate_visits, 1_073_152);
        assert!(
            former_linear_candidate_visits > first_work.1 * 64,
            "the indexed graph must retain the measured declaration-choice reduction"
        );

        let repeated = retype_chain_targets(&module_path("dep/m0"), &names, &mut graph);
        assert_eq!(target_names(&repeated, "dep/m128").len(), NAME_COUNT);
        assert_eq!(
            graph.work(),
            first_work,
            "completed exact identities must reuse their terminal cache"
        );
    }

    #[test]
    fn retype_split_imports_preserve_item_and_closing_comments() {
        let targets = ["A", "B"]
            .into_iter()
            .map(|name| RetypeTarget {
                from: module_path("widget/store"),
                newtype_names: [name.to_owned()].into_iter().collect(),
                to: module_path(if name == "A" { "core/a" } else { "core/b" }),
                span: Span::new(0, 0),
            })
            .collect::<Vec<_>>();
        for keep in [false, true] {
            let retained = if keep {
                "; // selection C\n type C\n"
            } else {
                ""
            };
            let source = format!(
                "mod widget/relay;
// statement
import widget/store {{

                 // selection A
; type A
// selection B
; type B

                 {retained}// closing boundary
}}
"
            );
            let mut module = parsed_module(&source);
            apply_retype(&mut module, &targets).expect("split retype import");
            assert_eq!(module.imports.len(), if keep { 3 } else { 2 });
            for (index, import) in module.imports.iter().enumerate() {
                assert_eq!(!import.leading_trivia.is_empty(), index == 0);
                assert_eq!(
                    !import.trailing_trivia.is_empty(),
                    index + 1 == module.imports.len()
                );
            }
            let formatted = crate::pretty::pretty_module(&module);
            for comment in [
                "statement",
                "selection A",
                "selection B",
                "closing boundary",
            ] {
                assert_eq!(formatted.matches(comment).count(), 1, "{formatted}");
            }
            assert_eq!(formatted.matches("selection C").count(), usize::from(keep));
            assert!(
                formatted.contains("// selection A\n  type A"),
                "{formatted}"
            );
            assert!(
                formatted.contains("// selection B\n  type B"),
                "{formatted}"
            );
            assert!(
                formatted.contains("\n  // closing boundary\n}"),
                "{formatted}"
            );
            assert_eq!(
                crate::pretty::pretty_module(&parsed_module(&formatted)),
                formatted,
            );
        }
    }

    #[test]
    fn retype_redirects_each_imported_name_to_its_own_target() {
        let source = module_path("widget/store");
        for order in [["A", "B"], ["B", "A"]] {
            let targets = order
                .into_iter()
                .map(|name| RetypeTarget {
                    from: source.clone(),
                    newtype_names: [name.to_owned()].into_iter().collect(),
                    to: module_path(if name == "A" { "core/a" } else { "core/b" }),
                    span: Span::new(0, 0),
                })
                .collect::<Vec<_>>();
            let mut module =
                parsed_module("mod widget/relay; import widget/store {type A; type B; type C}");
            apply_retype(&mut module, &targets).expect("per-type redirects");

            assert_eq!(selective_import_names(&module, "core/a"), ["A"]);
            assert_eq!(selective_import_names(&module, "core/b"), ["B"]);
            assert_eq!(selective_import_names(&module, "widget/store"), ["C"]);
        }

        let mut module =
            parsed_module("mod widget/relay; import widget/store {type A; type B; type C}");
        let module_target = RetypeTarget {
            from: module_path("widget/store"),
            newtype_names: ["A".to_owned(), "B".to_owned()].into_iter().collect(),
            to: module_path("core/store"),
            span: Span::new(0, 0),
        };
        apply_retype(&mut module, &[module_target]).expect("module-form redirect");
        assert_eq!(selective_import_names(&module, "core/store"), ["A", "B"]);
        assert_eq!(selective_import_names(&module, "widget/store"), ["C"]);
    }

    #[test]
    fn module_retype_removes_and_reexports_grouped_newtypes() {
        let mut module = parsed_module(
            "mod dep/store; rec { pub type Link = Odd; pub type { Even: . | Link { pub mk; pub get; }; }; pub type { Odd: . | Even { pub mk; pub get; }; }; }",
        );
        let target_module = parsed_module("mod core/store;");
        let target = RetypeTarget {
            from: module.path.clone(),
            newtype_names: ["Even".to_owned(), "Odd".to_owned()].into_iter().collect(),
            to: target_module.path.clone(),
            span: Span::new(0, 0),
        };

        apply_retype(&mut module, &[target]).expect("grouped retype");

        assert!(
            module
                .items
                .iter()
                .all(|item| !matches!(item, Item::TypeRecGroup(_))),
            "the residual acyclic alias must be emitted as an ordinary declaration"
        );
        for expected in ["Link", "Even", "Odd"] {
            assert!(
                module
                    .items
                    .iter()
                    .any(|item| matches!(item, Item::TypeAlias(alias) if alias.name == expected)),
                "missing retained or re-exported alias {expected}"
            );
        }
        assert!(selective_import_names(&module, "core/store").is_empty());
        let alias_position = |name: &str| {
            module
                .items
                .iter()
                .position(|item| matches!(item, Item::TypeAlias(alias) if alias.name == name))
                .unwrap()
        };
        assert!(alias_position("Odd") < alias_position("Link"));
    }

    #[test]
    fn retype_public_alias_keeps_its_slot_and_private_heads_remain_import_only() {
        let mut module = parsed_module(
            "mod dep/store; fn _rehost_gdgphcgfcphdhegphcgf() -> . { () } pub type { Box[A] <X>: A & X { pub mk; pub get; }; }; pub fn keep[A](value: Box[A]) -> Box[A] { value } type { Hidden: . { mk; get; }; }; fn keep_hidden(value: Hidden) -> Hidden { value }",
        );
        let original = declared_newtype(&module, "Box").unwrap();
        let span = original.name_span;
        let parameters = original.type_params.clone();
        let counterpart = parsed_module(
            "mod core/store; pub type { Box[A] <Y>: A & Y { pub mk; pub get; }; }; pub type { Hidden: . { pub mk; pub get; }; };",
        );
        let target = RetypeTarget {
            from: module.path.clone(),
            newtype_names: ["Box".to_owned(), "Hidden".to_owned()]
                .into_iter()
                .collect(),
            to: counterpart.path.clone(),
            span: Span::new(0, 0),
        };
        let imports =
            apply_retype(&mut module, &[target]).expect("ordinary retype materialization");
        assert_eq!(
            imports.imports.len(),
            2,
            "both target-head visibility edges remain explicit"
        );
        assert_eq!(selective_import_names(&module, "core/store"), ["Hidden"]);
        let Item::TypeAlias(alias) = &module.items[1] else {
            panic!("public head keeps its slot");
        };
        assert_eq!(alias.name, "Box");
        assert_eq!(alias.name_span, span);
        assert_eq!(alias.type_params, parameters);
        let Type::Path { segments, args, .. } = &alias.body else {
            panic!("ordinary identity alias");
        };
        assert_eq!(segments, &["_rehost_gdgphcgfcphdhegphcgf_n2", "Box"]);
        assert_eq!(
            args.len(),
            1,
            "existentials belong to the target members, not alias binders"
        );
        assert!(matches!(&module.items[2], Item::FnDef(function) if function.name == "keep"));
        assert!(
            matches!(&module.items[3], Item::FnDef(function) if function.name == "keep_hidden")
        );
        assert_eq!(module.items.len(), 4);
        let reparsed = parsed_module(&crate::pretty::pretty_module(&module));
        #[cfg(feature = "prime")]
        {
            let modules = [("dep/store.kio", reparsed), ("core/store.kio", counterpart)]
                .into_iter()
                .map(|(file, module)| {
                    (
                        PathBuf::from(file),
                        crate::prime::lower::lower_module(module).unwrap(),
                    )
                })
                .collect();
            let package =
                Package::build(Path::new(""), modules, None).expect("fresh Prime package");
            package
                .resolve_imports()
                .expect("ordinary provider imports");
            package
                .check_in_body_resolution()
                .expect("users see the replacement at the original slot");
        }
        #[cfg(not(feature = "prime"))]
        let _ = (reparsed, counterpart);
    }

    #[test]
    fn retype_reroots_and_preserves_scoped_newtype_visibility() {
        let upstream = parsed_module(
            "mod store; pub(store) type { Token: . { pub(store) mk; pub(store) get; }; };",
        );
        let mut snapshot = declared_newtype(&upstream, "Token")
            .expect("upstream newtype")
            .clone();
        reroot_newtype_visibilities(&mut snapshot, "widget");
        for visibility in [
            &snapshot.vis,
            &snapshot.constructor.vis,
            &snapshot.projector.vis,
        ] {
            let crate::ast::Visibility::PublicIn(path) = visibility else {
                panic!("scoped visibility remains scoped");
            };
            assert_eq!(module_path_surface(path), "widget/store");
        }

        let mut materialized =
            parsed_module("mod widget/store; pub(widget/store) type { Token: . { mk; get; }; };");
        let target = parsed_module("mod core/store;");
        let materialized_path = materialized.path.clone();
        apply_retype(
            &mut materialized,
            &[RetypeTarget {
                from: materialized_path,
                newtype_names: ["Token".to_owned()].into_iter().collect(),
                to: target.path,
                span: Span::new(0, 0),
            }],
        )
        .expect("scoped retype");
        let alias = materialized
            .items
            .iter()
            .find_map(|item| match item {
                Item::TypeAlias(alias) => Some(alias),
                _ => None,
            })
            .expect("reexport alias");
        let crate::ast::Visibility::PublicIn(path) = &alias.vis else {
            panic!("reexport retains scoped visibility");
        };
        assert_eq!(module_path_surface(path), "widget/store");
    }

    #[test]
    fn grouped_newtype_is_a_retype_counterpart() {
        let module = parsed_module(
            "mod core/store; rec { type { Even: . | Odd { mk; get; }; }; type { Odd: . | Even { mk; get; }; }; }",
        );
        let all = vec![(PathBuf::from("store.kio"), module.clone())];
        let (counterpart, owner) = resolve_retyped_counterpart(&module, "Even", &all)
            .expect("recursive-group members are declarations of their module");
        assert_eq!(counterpart.name(), "Even");
        assert!(matches!(&counterpart, DeclaredRetypeNominal::Newtype(_)));
        let std::borrow::Cow::Borrowed(declaration) = counterpart.declaration() else {
            panic!("ordinary counterparts borrow the original declaration");
        };
        assert!(std::ptr::eq(
            declaration,
            declared_newtype(&module, "Even").unwrap()
        ));
        assert_eq!(owner.path.segments, module.path.segments);
    }

    fn canonical_retype_fixture(
        from: Module<Surface>,
        to: Module<Surface>,
        names: &[&str],
    ) -> (DeferredRetypeCheck, RetypeSemanticPackage) {
        let (check, semantics) = canonical_retype_fixture_result(from, to, names);
        (check, semantics.expect("fixture semantic projection"))
    }

    fn canonical_retype_fixture_result(
        mut from: Module<Surface>,
        to: Module<Surface>,
        names: &[&str],
    ) -> (
        DeferredRetypeCheck,
        Result<RetypeSemanticPackage, LocatedError>,
    ) {
        let source_module = from.clone();
        let snapshots = names
            .iter()
            .map(|name| RetypedNewtypeSnapshot {
                declaration: declared_newtype(&from, name)
                    .unwrap_or_else(|| panic!("missing source newtype {name}"))
                    .clone(),
            })
            .collect::<Vec<_>>();
        let target = RetypeTarget {
            from: from.path.clone(),
            newtype_names: names.iter().map(|name| (*name).to_owned()).collect(),
            to: to.path.clone(),
            span: Span::new(0, 0),
        };
        let check = DeferredRetypeCheck {
            dep_file_path: PathBuf::from("fixture.dep.kio"),
            span: target.span,
            from: target.from.clone(),
            to: target.to.clone(),
            from_newtypes: snapshots,
        };
        apply_retype(&mut from, &[target]).expect("fixture retype rewrite");
        let materialized = vec![
            (PathBuf::from("dep/store.kio"), from),
            (PathBuf::from("core/store.kio"), to),
        ];
        let source_modules = BTreeMap::from([(
            module_path_surface(&source_module.path),
            (
                PathBuf::from("dep/store.kio"),
                dependency_type_projection(source_module),
            ),
        )]);
        let semantics = RetypeSemanticPackage::build(
            std::slice::from_ref(&check),
            &source_modules,
            &materialized,
        );
        (check, semantics)
    }

    #[test]
    fn retype_source_semantics_preserve_order_and_recursive_scope() {
        let invalid = parsed_module(
            "mod dep/store; pub type { Node: Later { pub mk; pub get; }; }; pub type { Later: . { pub mk; pub get; }; };",
        );
        let target = parsed_module(
            "mod core/store; pub type { Later: . { pub mk; pub get; }; }; pub type { Node: Later { pub mk; pub get; }; };",
        );
        let (_, result) =
            canonical_retype_fixture_result(invalid, target.clone(), &["Node", "Later"]);
        let error = match result {
            Ok(_) => panic!("retype must not erase an illegal source forward reference"),
            Err(error) => error,
        };
        assert_eq!(error.file_path, PathBuf::from("dep/store.kio"));
        assert!(matches!(&error.error, Error::Dep(_)));
        assert!(
            error
                .error
                .diagnostic()
                .message
                .contains("`Later` is declared later and is not visible here")
        );

        let ordered = parsed_module(
            "mod dep/store; pub type { Later: . { pub mk; pub get; }; }; pub type { Node: Later { pub mk; pub get; }; };",
        );
        let (_, result) = canonical_retype_fixture_result(ordered, target, &["Node", "Later"]);
        result.expect("an earlier source declaration remains visible to retype validation");

        let grouped = parsed_module(
            "mod dep/store; rec { pub type Payload = . | Node; pub type { Node: Payload { pub mk; pub get; }; }; }",
        );
        let grouped_target = parsed_module(
            "mod core/store; rec { pub type Payload = . | Node; pub type { Node: Payload { pub mk; pub get; }; }; }",
        );
        let (_, result) = canonical_retype_fixture_result(grouped, grouped_target, &["Node"]);
        result.expect("an explicit rec group keeps selected and retained peers in scope");

        let importing_source = parsed_module(
            "mod dep/consumer; import dep/provider {type Peer} pub type { Holder: Peer { pub mk; pub get; }; };",
        );
        let provider_source =
            parsed_module("mod dep/provider; pub type { Peer: . { pub mk; pub get; }; };");
        let second_source =
            parsed_module("mod dep/second; pub type { Other: . { pub mk; pub get; }; };");
        let unrelated_invalid =
            parsed_module("mod app/broken; type Duplicate = .; type Duplicate = .;");
        let source_modules = BTreeMap::from([
            (
                module_path_surface(&importing_source.path),
                (
                    PathBuf::from("dep/consumer.kio"),
                    dependency_type_projection(importing_source.clone()),
                ),
            ),
            (
                module_path_surface(&second_source.path),
                (
                    PathBuf::from("dep/second.kio"),
                    dependency_type_projection(second_source.clone()),
                ),
            ),
        ]);
        let materialized = vec![
            (PathBuf::from("dep/consumer.kio"), importing_source),
            (PathBuf::from("dep/provider.kio"), provider_source),
            (PathBuf::from("dep/second.kio"), second_source),
            (PathBuf::from("app/broken.kio"), unrelated_invalid),
        ];
        validate_retype_source_semantics(&source_modules, &materialized).expect(
            "multiple source modules retain imports from context-only providers without claiming unrelated body errors",
        );
    }

    #[test]
    fn lone_member_retype_does_not_conflate_grouped_peer_identities() {
        let from = parsed_module(
            "mod dep/store; rec { type { Even: . | Odd { mk; get; }; }; type { Odd: . | Even { mk; get; }; }; }",
        );
        let to = parsed_module(
            "mod core/store; rec { type { Even: . | Odd { mk; get; }; }; type { Odd: . | Even { mk; get; }; }; }",
        );
        let (_, semantics) = canonical_retype_fixture(from.clone(), to.clone(), &["Even"]);
        let pair = &semantics.pairs[0][0];
        assert!(
            !canonical_retype_payloads_congruent(&pair.from, &pair.to, &semantics.package),
            "unselected grouped peers have distinct nominal identities"
        );

        let (_, semantics) = canonical_retype_fixture(from, to, &["Even", "Odd"]);
        assert!(semantics.pairs[0].iter().all(|pair| {
            canonical_retype_payloads_congruent(&pair.from, &pair.to, &semantics.package)
        }));
    }

    #[test]
    fn retype_congruence_expands_recursive_structural_aliases() {
        let source = parsed_module(
            "mod dep/store; rec { pub type Payload = . | Node; pub type { Node: Payload { pub mk; pub get; }; }; }",
        );
        let target = parsed_module(
            "mod core/store; rec { pub type Payload = . | Node; pub type { Node: Payload { pub mk; pub get; }; }; }",
        );
        let (check, semantics) = canonical_retype_fixture(source, target, &["Node"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("transparent structural aliases are expanded before comparison");
    }

    #[test]
    fn retype_congruence_rejects_header_binder_kind_mismatch() {
        let source = parsed_module(
            "mod dep/store; pub type { Token[*F]: [*G] G[.] -> G[.] { pub mk; pub get; }; };",
        );

        let header_mismatch = parsed_module(
            "mod core/store; pub type { Token[A]: [*H] H[.] -> H[.] { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, header_mismatch, &["Token"]);
        let error = validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("a header binder's effective kind is part of congruence");
        assert!(error.error.diag().1.contains(
            "corresponding universal type-parameter kinds differ at binder 1 (a type constructor taking one ordinary type vs an ordinary type)"
        ));
    }

    #[test]
    fn retype_congruence_rejects_nested_forall_kind_mismatch_with_identical_bodies() {
        let source = parsed_module(
            "mod dep/store; pub type { Token[*F]: [*G] . -> . { pub mk; pub get; }; };",
        );

        let nested_mismatch = parsed_module(
            "mod core/store; pub type { Token[*A]: [B] . -> . { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, nested_mismatch, &["Token"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("a payload binder's effective kind is part of congruence");
    }

    #[test]
    fn retype_congruence_matches_same_kind_binders_alpha_equivalently() {
        let source = parsed_module(
            "mod dep/store; pub type { Token[*F]: [*G] G[.] -> G[.] { pub mk; pub get; }; };",
        );

        let alpha_renamed = parsed_module(
            "mod core/store; pub type { Token[*A]: [*H] H[.] -> H[.] { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, alpha_renamed, &["Token"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("equal-kind binders compare alpha-equivalently");
    }

    #[test]
    fn retype_congruence_rejects_universal_existential_classification_mismatch() {
        let source = parsed_module(
            "mod dep/store; pub type { Pack <Hidden>: Hidden { pub mk; pub get; }; };",
        );
        let target = parsed_module(
            "mod core/store; pub type { Pack[Visible]: Visible { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, target, &["Pack"]);
        let error = validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("universal and existential binder counts have distinct roles");
        assert!(error.error.diag().1.contains(
            "type-parameter arities differ (0 universal / 1 existential vs 1 universal / 0 existential)"
        ));
    }

    #[test]
    fn retype_congruence_accepts_matching_star_and_existential_binders() {
        let star_source =
            parsed_module("mod dep/store; pub type { Box[A]: A { pub mk; pub get; }; };");
        let star_target =
            parsed_module("mod core/store; pub type { Box[B]: B { pub mk; pub get; }; };");
        let (check, semantics) = canonical_retype_fixture(star_source, star_target, &["Box"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("nonzero all-Star universal binders compare alpha-equivalently");

        let existential_source = parsed_module(
            "mod dep/store; pub type { Pack <Hidden>: Hidden { pub mk; pub get; }; };",
        );
        let existential_target = parsed_module(
            "mod core/store; pub type { Pack <Secret>: Secret { pub mk; pub get; }; };",
        );
        let (check, semantics) =
            canonical_retype_fixture(existential_source, existential_target, &["Pack"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("matching existential binders compare alpha-equivalently");
    }

    #[test]
    fn retype_counterpart_visibility_covers_the_rebound_surface() {
        let public_source =
            parsed_module("mod dep/store; pub type { Token: . { pub mk; pub get; }; };");
        let private_target =
            parsed_module("mod core/store; type { Token: . { pub mk; pub get; }; };");
        let (check, semantics) =
            canonical_retype_fixture(public_source.clone(), private_target, &["Token"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("a private counterpart cannot preserve a public source type");

        let scoped_source = parsed_module("mod core/client; type { Token: . { mk; get; }; };");
        let scoped_target = parsed_module(
            "mod core/store; pub(core) type { Token: . { pub(core) mk; pub(core) get; }; };",
        );
        let (check, semantics) =
            canonical_retype_fixture(scoped_source, scoped_target.clone(), &["Token"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("a private source may bind to a counterpart visible in its module");

        let public_scoped_source =
            parsed_module("mod core/client; pub type { Token: . { mk; get; }; };");
        let (check, semantics) =
            canonical_retype_fixture(public_scoped_source, scoped_target, &["Token"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("a scoped counterpart cannot preserve a globally public source type");

        let public_target =
            parsed_module("mod core/store; pub type { Token: . { pub mk; pub get; }; };");
        let (check, semantics) = canonical_retype_fixture(public_source, public_target, &["Token"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("a public counterpart preserves a public source type");
    }

    fn retype_interface_fixture(source: &str, target: &str) -> Result<(), LocatedError> {
        let source = parsed_module(source);
        let target = parsed_module(target);
        let check = DeferredRetypeCheck {
            dep_file_path: PathBuf::from("widget.dep.kio"),
            span: Span::new(0, 1),
            from: source.path.clone(),
            to: target.path.clone(),
            from_newtypes: vec![RetypedNewtypeSnapshot {
                declaration: declared_newtype(&source, "Token").unwrap().clone(),
            }],
        };
        validate_retype_interface(
            &[check],
            &[],
            &[
                (PathBuf::from("source.kio"), source),
                (PathBuf::from("target.kio"), target),
            ],
        )
    }

    #[test]
    fn retype_member_interface_checks_corresponding_role_access() {
        for (role, member, other_member) in
            [("constructor", "mk", "get"), ("projector", "get", "mk")]
        {
            for visibility in ["pub", "pub(widget/feature)"] {
                let source = format!(
                    "mod widget/feature/store; pub type {{ Token: . {{ {visibility} {member}; {other_member}; }}; }};",
                );
                for exposed_member in [member, other_member] {
                    let other = if exposed_member == member {
                        other_member
                    } else {
                        member
                    };
                    let result = retype_interface_fixture(
                        &source,
                        &format!(
                            "mod widget/feature/target; pub type {{ Token: . {{ pub {exposed_member}; {other}; }}; }};"
                        ),
                    );
                    if exposed_member != member {
                        let error =
                            result.expect_err("the opposite role cannot supply member access");
                        assert!(matches!(error.error, Error::Dep(_)));
                        assert!(error.error.diag().1.contains(&format!("target {role}")));
                        assert!(error.error.diag().1.contains("is not visible everywhere"));
                    } else {
                        result.expect("the corresponding role preserves exposed access");
                    }
                }
                let error = retype_interface_fixture(
                    &source,
                    &format!(
                        "mod widget/feature/target; pub type {{ Token: . {{ pub(widget/feature/target) {member}; {other_member}; }}; }};",
                    ),
                )
                .expect_err("a narrower target role loses source access");
                assert!(error.error.diag().1.contains("is not visible everywhere"));
                assert!(error.error.diag().1.contains(&format!("target {role}")));
            }
        }
    }

    #[test]
    fn retype_member_interface_uses_effective_visibility() {
        for (source_outer, source_member, target_outer, target_member) in [
            ("pub", "", "pub", ""),
            ("", "pub", "pub", ""),
            ("pub(widget/feature)", "pub", "pub", "pub(widget/feature)"),
            (
                "pub(widget/feature)",
                "pub(widget)",
                "pub(widget)",
                "pub(widget/feature)",
            ),
            ("pub", "pub(widget/feature)", "pub", "pub(widget)"),
        ] {
            retype_interface_fixture(
                &format!(
                    "mod widget/feature/store; {source_outer} type {{ Token: . {{ {source_member} mk; get; }}; }};"
                ),
                &format!(
                    "mod widget/feature/target; {target_outer} type {{ Token: . {{ {target_member} mk; get; }}; }};"
                ),
            )
            .expect("only the effective exposed source interface is required");
        }
    }

    #[test]
    fn retype_member_interface_uses_the_exact_terminal_counterpart() {
        let source = parsed_module("mod widget/store; pub type { Token: . { pub mk; get; }; };");
        let target = parsed_module(
            "mod core/route; import core/store {type Token} import core/store as origin; pub type Token = origin.Token;",
        );
        let terminal = parsed_module("mod core/store; pub type { Token: . { mk; get; }; };");
        let unrelated =
            parsed_module("mod unrelated; pub type { Token: . { pub mk; pub get; }; };");
        let check = DeferredRetypeCheck {
            dep_file_path: PathBuf::from("widget.dep.kio"),
            span: Span::new(0, 1),
            from: source.path.clone(),
            to: target.path.clone(),
            from_newtypes: vec![RetypedNewtypeSnapshot {
                declaration: declared_newtype(&source, "Token").unwrap().clone(),
            }],
        };
        let error = validate_retype_interface(
            &[check],
            &[],
            &[source, target, terminal, unrelated]
                .into_iter()
                .enumerate()
                .map(|(index, module)| (PathBuf::from(format!("{index}.kio")), module))
                .collect::<Vec<_>>(),
        )
        .expect_err("an unrelated compatible member cannot replace the exact terminal role");
        assert!(
            error
                .error
                .diag()
                .1
                .contains("target constructor `core/store.Token.mk`")
        );
        assert!(error.error.diag().1.contains("is not visible everywhere"));
    }

    fn write_retype_fixture(root: &Path, path: &str, source: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("fixture parent")).expect("fixture directory");
        fs::write(path, source).expect("fixture source");
    }

    fn retype_materialization_fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("retype fixture");
        for (path, source) in [
            ("consumer/app.pkg.kio", "pkg app;"),
            ("library/widget.pkg.kio", "pkg widget;"),
            (
                "library/src/store.kio",
                "mod store; pub type { Token: . { pub mk; pub get; }; };",
            ),
            (
                "consumer/src/core/store.kio",
                "mod core/store; pub type { Token: . { pub mk; pub get; }; };",
            ),
            (
                "consumer/widget.dep.kio",
                "dep widget; source { path \"../library/widget.pkg.kio\"; } retype widget/store.Token to core/store.Token;",
            ),
        ] {
            write_retype_fixture(dir.path(), path, source);
        }
        dir
    }

    #[cfg(feature = "surface")]
    fn assert_retyped_nominal_alias(source: &str, expected_provider: &str) {
        let module = crate::pass::parser::parse(source).expect("ordinary materialized source");
        let alias = module
            .items
            .iter()
            .find_map(|item| match item {
                Item::TypeAlias(alias) if alias.name == "Token" => Some(alias),
                _ => None,
            })
            .expect("the source nominal becomes an ordinary identity alias");
        assert!(matches!(alias.vis, crate::ast::Visibility::Public));
        let Type::Path { segments, args, .. } = &alias.body else {
            panic!("the alias retains one exact counterpart path");
        };
        assert!(args.is_empty());
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1].name, "Token");
        let provider = module
            .imports
            .iter()
            .find_map(|import| match &import.kind {
                crate::ast::ImportKind::Qualified { path, alias } if alias == &segments[0].name => {
                    Some(path)
                }
                _ => None,
            })
            .expect("the counterpart is selected through its written qualified import");
        assert_eq!(provider.segments.join("/"), expected_provider);
    }

    #[cfg(feature = "surface")]
    fn compact_nominal_retype_materialization_fixture() -> tempfile::TempDir {
        let dir = retype_materialization_fixture();
        for (path, source) in [
            (
                "library/src/store.kio",
                "mod store; pub type { Token: .; }; pub type Later = Token;",
            ),
            (
                "consumer/src/core/store.kio",
                "mod core/store; pub type { Token: .; };",
            ),
            (
                "consumer/src/core/relay.kio",
                "mod core/relay; import core/store as origin; pub type Token = origin.Token;",
            ),
            (
                "consumer/widget.dep.kio",
                "dep widget; source { path \"../library/widget.pkg.kio\"; } retype widget/store.Token to core/relay.Token;",
            ),
        ] {
            write_retype_fixture(dir.path(), path, source);
        }
        dir
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_compact_nominals_finalize_before_fetch_comparison_and_update() {
        let dir = compact_nominal_retype_materialization_fixture();
        let root = dir.path().join("consumer");
        let mut first = None;
        for (force, expected) in [
            (false, MaterializeOutcome::Fetched),
            (false, MaterializeOutcome::UpToDate),
            (true, MaterializeOutcome::Fetched),
            (false, MaterializeOutcome::UpToDate),
        ] {
            let outcomes = materialize_dependencies_filtered(&root, None, force)
                .expect("compact nominal fetch");
            assert_eq!(outcomes["widget"], expected);
            let source = fs::read_to_string(root.join("deps/remapped/widget/store.kio")).unwrap();
            assert_retyped_nominal_alias(&source, "core/relay");
            if let Some(first) = &first {
                assert_eq!(&source, first);
            } else {
                first = Some(source);
            }
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_compact_nominals_finalize_after_both_earlier_and_later_provider_overlays() {
        for provider in ["acore", "zcore"] {
            let dir = compact_nominal_retype_materialization_fixture();
            let root = dir.path().join("consumer");
            write_retype_fixture(dir.path(), "target/target.pkg.kio", "pkg target;");
            write_retype_fixture(
                dir.path(),
                "target/src/store.kio",
                "mod store; pub type { Token: .; };",
            );
            write_retype_fixture(
                dir.path(),
                "target/src/relay.kio",
                "mod relay; import store as origin; pub type Token = origin.Token;",
            );
            write_retype_fixture(
                dir.path(),
                &format!("consumer/{provider}.dep.kio"),
                &format!("dep {provider}; source {{ path \"../target/target.pkg.kio\"; }}"),
            );
            write_retype_fixture(
                dir.path(),
                "consumer/widget.dep.kio",
                &format!(
                    "dep widget; source {{ path \"../library/widget.pkg.kio\"; }} retype widget/store.Token to {provider}/relay.Token;"
                ),
            );
            let outcomes = materialize_dependencies_filtered(&root, None, false)
                .expect("complete provider overlay");
            assert_eq!(outcomes["widget"], MaterializeOutcome::Fetched);
            let source = fs::read_to_string(root.join("deps/remapped/widget/store.kio")).unwrap();
            assert_retyped_nominal_alias(&source, &format!("{provider}/relay"));
            assert_eq!(
                materialize_dependencies_filtered(&root, None, false).unwrap()["widget"],
                MaterializeOutcome::UpToDate
            );
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn fetch_preview_checks_retype_congruence_using_unwritten_provider_modules() {
        let dir = compact_nominal_retype_materialization_fixture();
        let root = dir.path().join("consumer");
        for (path, source) in [
            ("target/target.pkg.kio", "pkg target;"),
            ("target/src/store.kio", "mod store; pub type { Token: .; };"),
            (
                "consumer/zcore.dep.kio",
                "dep zcore; source { path \"../target/target.pkg.kio\"; }",
            ),
            (
                "consumer/widget.dep.kio",
                "dep widget; source { path \"../library/widget.pkg.kio\"; } retype widget/store.Token to zcore/store.Token;",
            ),
        ] {
            write_retype_fixture(dir.path(), path, source);
        }
        let preview = PreparedFetch::new(&root, None)
            .unwrap()
            .materialize(true)
            .expect("compatible planned provider");
        assert_eq!(
            preview["widget"].writes,
            [
                PathBuf::from("deps/orig/widget/store.kio"),
                PathBuf::from("deps/remapped/widget/store.kio")
            ]
        );
        assert_eq!(
            preview["zcore"].writes,
            [
                PathBuf::from("deps/orig/zcore/store.kio"),
                PathBuf::from("deps/remapped/zcore/store.kio")
            ]
        );
        assert!(
            !root.join("deps/remapped/widget").exists()
                && !root.join("deps/remapped/zcore").exists()
        );

        write_retype_fixture(
            dir.path(),
            "target/src/store.kio",
            "mod store; pub type { Token: . -> .; };",
        );
        let preview = PreparedFetch::new(&root, None)
            .unwrap()
            .materialize(true)
            .err()
            .expect("incompatible planned provider");
        assert!(
            preview
                .error
                .diag()
                .1
                .contains("not structurally congruent")
        );
        assert!(
            !root.join("deps/remapped/widget").exists()
                && !root.join("deps/remapped/zcore").exists()
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_compact_nominals_preserve_missing_and_cyclic_counterpart_publication_timing() {
        for target in [
            "mod core/relay;",
            "mod core/relay; import core/cycle as other; pub type Token = other.Token;",
        ] {
            let dir = compact_nominal_retype_materialization_fixture();
            let root = dir.path().join("consumer");
            write_retype_fixture(dir.path(), "consumer/src/core/relay.kio", target);
            write_retype_fixture(
                dir.path(),
                "consumer/src/core/cycle.kio",
                "mod core/cycle; import core/relay as other; pub type Token = other.Token;",
            );
            assert!(materialize_dependencies_filtered(&root, None, false).is_err());
            let source = fs::read_to_string(root.join("deps/remapped/widget/store.kio"))
                .expect("missing/cyclic counterpart failure remains after publication");
            assert_retyped_nominal_alias(&source, "core/relay");
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_compact_nominals_keep_original_alias_head_access_before_publication() {
        let dir = compact_nominal_retype_materialization_fixture();
        let root = dir.path().join("consumer");
        materialize_dependencies_filtered(&root, None, false).expect("compatible first fetch");
        let before = fs::read(root.join("deps/remapped/widget/store.kio")).unwrap();
        write_retype_fixture(
            dir.path(),
            "library/src/store.kio",
            "mod store; pub type { Token: .; }; pub fn added() -> . { () }",
        );
        write_retype_fixture(
            dir.path(),
            "consumer/src/core/relay.kio",
            "mod core/relay; import core/store as origin; pub(core) type Token = origin.Token;",
        );
        for force in [false, true] {
            let error = materialize_dependencies_filtered(&root, None, force).unwrap_err();
            assert!(error.error.diag().1.contains("not importable"));
            assert_eq!(
                fs::read(root.join("deps/remapped/widget/store.kio")).unwrap(),
                before
            );
        }
    }

    fn assert_retype_member_access_preserves_tree(force: bool, existing: bool) {
        let dir = retype_materialization_fixture();
        let root = dir.path().join("consumer");
        let mut before = BTreeMap::new();
        if existing {
            write_retype_fixture(dir.path(), "library/src/old.kio", "mod old;");
            materialize_dependencies_filtered(&root, None, false).expect("compatible first fetch");
            for name in ["store.kio", "old.kio"] {
                before.insert(
                    name,
                    fs::read(root.join("deps/remapped/widget").join(name)).unwrap(),
                );
            }
            fs::remove_file(dir.path().join("library/src/old.kio")).unwrap();
        }
        write_retype_fixture(
            dir.path(),
            "library/src/store.kio",
            "mod store; pub type { Token: . { pub mk; pub get; }; }; pub fn added() -> . { () }",
        );
        write_retype_fixture(dir.path(), "library/src/added.kio", "mod added;");
        write_retype_fixture(
            dir.path(),
            "consumer/src/core/store.kio",
            "mod core/store; pub type { Token: . { mk; pub get; }; };",
        );
        let result = materialize_dependencies_filtered(&root, None, force);
        let observed = ["store.kio", "old.kio", "added.kio"].map(|name| {
            (
                name,
                fs::read(root.join("deps/remapped/widget").join(name)).ok(),
            )
        });
        let expected =
            ["store.kio", "old.kio", "added.kio"].map(|name| (name, before.get(name).cloned()));
        assert_eq!(
            observed, expected,
            "member incompatibility must not publish; force={force}"
        );
        let error = result.expect_err("incompatible exposed constructor");
        assert!(matches!(error.error, Error::Dep(_)));
        assert!(error.error.diag().1.contains(
            "target constructor `core/store.Token.mk` is not visible everywhere source \
             constructor `widget/store.Token.mk` is visible"
        ));
        assert_eq!(root.join("deps/remapped/widget").exists(), existing);
    }

    #[test]
    fn retype_member_access_preserves_existing_tree() {
        assert_retype_member_access_preserves_tree(false, true);
    }

    #[test]
    fn retype_member_access_preserves_existing_tree_during_update() {
        assert_retype_member_access_preserves_tree(true, true);
    }

    #[test]
    fn retype_member_access_preserves_absent_tree() {
        assert_retype_member_access_preserves_tree(false, false);
    }

    #[test]
    fn retype_member_access_preserves_absent_tree_during_update() {
        assert_retype_member_access_preserves_tree(true, false);
    }

    #[test]
    fn retype_member_interface_checks_unchanged_fetch_and_update() {
        let dir = retype_materialization_fixture();
        let root = dir.path().join("consumer");
        for (force, expected) in [
            (false, MaterializeOutcome::Fetched),
            (false, MaterializeOutcome::UpToDate),
            (true, MaterializeOutcome::Fetched),
        ] {
            let outcomes = materialize_dependencies_filtered(&root, None, force).unwrap();
            assert_eq!(outcomes["widget"], expected);
        }
        let before = fs::read(root.join("deps/remapped/widget/store.kio")).unwrap();
        write_retype_fixture(
            dir.path(),
            "consumer/src/core/store.kio",
            "mod core/store; pub type { Token: . { pub mk; get; }; };",
        );
        for force in [false, true] {
            let error = materialize_dependencies_filtered(&root, None, force).unwrap_err();
            assert!(error.error.diag().1.contains("target projector"));
            assert_eq!(
                fs::read(root.join("deps/remapped/widget/store.kio")).unwrap(),
                before
            );
        }
    }

    fn assert_retype_visibility_preserves_tree(force: bool, existing: bool) {
        let dir = retype_materialization_fixture();
        let root = dir.path().join("consumer");
        let mut before = BTreeMap::new();
        if existing {
            write_retype_fixture(dir.path(), "library/src/old.kio", "mod old;");
            materialize_dependencies_filtered(&root, None, false).expect("valid first fetch");
            for name in ["store.kio", "old.kio"] {
                before.insert(
                    name,
                    fs::read(root.join("deps/remapped/widget").join(name)).unwrap(),
                );
            }
            fs::remove_file(dir.path().join("library/src/old.kio")).unwrap();
        }
        write_retype_fixture(
            dir.path(),
            "library/src/store.kio",
            "mod store; pub type { Token: . { pub mk; pub get; }; }; pub fn added() -> . { () }",
        );
        write_retype_fixture(dir.path(), "library/src/added.kio", "mod added;");
        write_retype_fixture(
            dir.path(),
            "consumer/src/core/store.kio",
            "mod core/store; type { Token: . { pub mk; pub get; }; };",
        );
        let error =
            materialize_dependencies_filtered(&root, None, force).expect_err("invisible target");
        assert!(matches!(error.error, Error::Dep(_)));
        assert!(error.error.diag().1.contains("is not visible everywhere"));
        let observed = ["store.kio", "old.kio", "added.kio"].map(|name| {
            (
                name,
                fs::read(root.join("deps/remapped/widget").join(name)).ok(),
            )
        });
        let expected =
            ["store.kio", "old.kio", "added.kio"].map(|name| (name, before.get(name).cloned()));
        assert_eq!(
            observed, expected,
            "visibility failure must neither replace, create, nor prune modules; force={force}",
        );
        if existing {
            assert!(root.join("deps/remapped/widget").is_dir());
        } else {
            assert!(
                !root.join("deps/remapped/widget").exists(),
                "no first materialization on error"
            );
        }
    }

    #[test]
    fn retype_visibility_preserves_existing_tree() {
        assert_retype_visibility_preserves_tree(false, true);
    }

    #[test]
    fn retype_visibility_preserves_existing_tree_during_update() {
        assert_retype_visibility_preserves_tree(true, true);
    }

    #[test]
    fn retype_visibility_preserves_absent_tree() {
        assert_retype_visibility_preserves_tree(false, false);
    }

    #[test]
    fn retype_visibility_preserves_absent_tree_during_update() {
        assert_retype_visibility_preserves_tree(true, false);
    }

    #[test]
    fn retype_visibility_checks_unchanged_fetch_and_update() {
        let dir = retype_materialization_fixture();
        let root = dir.path().join("consumer");
        for (force, expected) in [
            (false, MaterializeOutcome::Fetched),
            (false, MaterializeOutcome::UpToDate),
            (true, MaterializeOutcome::Fetched),
        ] {
            let outcomes = materialize_dependencies_filtered(&root, None, force).unwrap();
            assert_eq!(outcomes["widget"], expected);
        }
        write_retype_fixture(
            dir.path(),
            "consumer/src/core/store.kio",
            "mod core/store; type { Token: . { pub mk; pub get; }; };",
        );
        for force in [false, true] {
            let error = materialize_dependencies_filtered(&root, None, force).unwrap_err();
            assert!(error.error.diag().1.contains("is not visible everywhere"));
        }
    }

    #[test]
    fn retype_visibility_checks_the_actual_import_head() {
        for (head, importable) in [
            ("", false),
            ("type Token = origin.Token;", false),
            ("pub(core) type Token = origin.Token;", false),
            ("pub type Token = origin.Token;", true),
        ] {
            let dir = retype_materialization_fixture();
            let root = dir.path().join("consumer");
            write_retype_fixture(
                dir.path(),
                "consumer/src/core/route.kio",
                &format!(
                    "mod core/route; import core/store {{type Token}} import core/store as origin; {head}"
                ),
            );
            write_retype_fixture(
                dir.path(),
                "consumer/widget.dep.kio",
                "dep widget; source { path \"../library/widget.pkg.kio\"; } retype widget/store.Token to core/route.Token;",
            );
            let result = materialize_dependencies_filtered(&root, None, false);
            if importable {
                result.expect("public target alias preserves importability");
                assert!(root.join("deps/remapped/widget/store.kio").is_file());
                continue;
            }
            let error = result.unwrap_err();
            assert!(matches!(error.error, Error::Dep(_)));
            assert!(
                error.error.diag().1.contains("is not importable"),
                "{}",
                error.error.diag().1
            );
            assert!(!root.join("deps/remapped/widget").exists());
        }
    }

    #[test]
    fn retype_visibility_uses_later_selected_and_unselected_providers() {
        for with_rehost in [false, true] {
            let dir = retype_materialization_fixture();
            let root = dir.path().join("consumer");
            write_retype_fixture(dir.path(), "target/target.pkg.kio", "pkg target;");
            write_retype_fixture(
                dir.path(),
                "target/src/store.kio",
                "mod store; pub type { Token: . { pub mk; pub get; }; };",
            );
            write_retype_fixture(
                dir.path(),
                "consumer/zcore.dep.kio",
                "dep zcore; source { path \"../target/target.pkg.kio\"; }",
            );
            write_retype_fixture(
                dir.path(),
                "consumer/widget.dep.kio",
                "dep widget; source { path \"../library/widget.pkg.kio\"; } retype widget/store.Token to zcore/store.Token;",
            );
            if with_rehost {
                write_retype_fixture(
                    dir.path(),
                    "library/src/strings.kio",
                    "mod strings; host type Str role(str);",
                );
                write_retype_fixture(
                    dir.path(),
                    "consumer/src/provider.kio",
                    "mod provider; host type Str role(str);",
                );
                let path = root.join("widget.dep.kio");
                let mut source = fs::read_to_string(&path).unwrap();
                source.push_str(" rehost widget/strings to provider;");
                fs::write(path, source).unwrap();
            }
            materialize_dependencies_filtered(&root, None, false)
                .expect("later selected counterpart");
            let only = BTreeSet::from(["widget".to_owned()]);
            materialize_dependencies_filtered(&root, Some(&only), true)
                .expect("unselected on-disk counterpart");

            let previous_widget =
                fs::read_to_string(root.join("deps/remapped/widget/store.kio")).unwrap();
            write_retype_fixture(
                dir.path(),
                "library/src/store.kio",
                "mod store; pub type { Token: . { pub mk; pub get; }; }; pub fn added() { () }",
            );
            write_retype_fixture(
                dir.path(),
                "target/src/store.kio",
                "mod store; type { Token: . { pub mk; pub get; }; };",
            );
            let error = materialize_dependencies_filtered(&root, None, false).unwrap_err();
            assert!(error.error.diag().1.contains("is not visible everywhere"));
            assert_eq!(
                fs::read_to_string(root.join("deps/remapped/widget/store.kio")).unwrap(),
                previous_widget,
            );
            // Rejection of a retyped interface does not roll back its provider.
            let published = parsed_module(
                &fs::read_to_string(root.join("deps/remapped/zcore/store.kio")).unwrap(),
            );
            let nominal =
                declared_newtype(&published, "Token").expect("the target nominal is published");
            assert!(matches!(nominal.vis, crate::ast::Visibility::Private));
            assert!(nominal.constructor.vis.is_pub());
            assert!(nominal.projector.vis.is_pub());
        }
    }

    #[test]
    fn retype_non_visibility_errors_keep_their_post_publication_timing() {
        let dir = retype_materialization_fixture();
        let root = dir.path().join("consumer");
        write_retype_fixture(
            dir.path(),
            "consumer/src/core/store.kio",
            "mod core/store; pub type { Token: . -> . { pub mk; pub get; }; };",
        );
        let error = materialize_dependencies_filtered(&root, None, false).unwrap_err();
        assert!(error.error.diag().1.contains("not structurally congruent"));
        assert!(root.join("deps/remapped/widget/store.kio").is_file());
    }

    #[test]
    fn retype_visibility_drops_stale_selected_provider_modules() {
        let dir = retype_materialization_fixture();
        let root = dir.path().join("consumer");
        write_retype_fixture(dir.path(), "target/target.pkg.kio", "pkg target;");
        write_retype_fixture(
            dir.path(),
            "consumer/zcore.dep.kio",
            "dep zcore; source { path \"../target/target.pkg.kio\"; }",
        );
        write_retype_fixture(
            dir.path(),
            "consumer/deps/remapped/zcore/store.kio",
            "mod zcore/store; type { Token: . { pub mk; pub get; }; };",
        );
        write_retype_fixture(
            dir.path(),
            "consumer/widget.dep.kio",
            "dep widget; source { path \"../library/widget.pkg.kio\"; } retype widget/store.Token to zcore/store.Token;",
        );
        let error = materialize_dependencies_filtered(&root, None, false).unwrap_err();
        assert!(matches!(error.error, Error::Dep(_)));
        assert!(!error.error.diag().1.contains("visible"));
        assert!(!error.error.diag().1.contains("importable"));
        // An absent counterpart keeps its existing post-publication error.
        // The removed private declaration cannot invent a visibility failure.
        assert!(root.join("deps/remapped/widget/store.kio").is_file());
        assert!(!root.join("deps/remapped/zcore/store.kio").exists());
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_congruence_preserves_unselected_compact_nominal_identities() {
        let source = parsed_module(
            "mod dep/store; rec { type { Odd: Even; }; type { Even: . | Odd { mk; get; }; }; }",
        );
        let target = parsed_module(
            "mod core/store; rec { type { Odd: Even; }; type { Even: . | Odd { mk; get; }; }; }",
        );
        let (_, semantics) = canonical_retype_fixture(source, target, &["Even"]);
        let pair = &semantics.pairs[0][0];
        assert!(
            !canonical_retype_payloads_congruent(&pair.from, &pair.to, &semantics.package),
            "unselected compact nominals have distinct declaring-module identities"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_congruence_expands_named_compact_nominal_aliases() {
        let source = parsed_module(
            "mod dep/store; pub type Packet = { First: .; Second: .; }; pub type { Holder: Packet { pub mk; pub get; }; };",
        );
        let target = parsed_module(
            "mod core/store; import dep/store as original; pub type { Holder: original.First & original.Second { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, target, &["Holder"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("a named compact alias expands to its exact nominal components");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_congruence_preserves_referenced_nominal_identity() {
        let source = parsed_module(
            "mod dep/store; pub type Reply = { Item: .; } | Item; pub type { Holder: Reply { pub mk; pub get; }; };",
        );
        let same_identity = parsed_module(
            "mod core/store; import dep/store as original; pub type { Holder: original.Item | original.Item { pub mk; pub get; }; };",
        );
        let (check, semantics) =
            canonical_retype_fixture(source.clone(), same_identity, &["Holder"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("an ordinary RHS reference denotes the same nominal in both sum arms");

        let distinct_identity = parsed_module(
            "mod core/store; pub type Reply = { Item: .; } | Item; pub type { Holder: Reply { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, distinct_identity, &["Holder"]);
        let error = validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("a different provider's referenced nominal is still a different nominal");
        assert!(
            error
                .error
                .diag()
                .1
                .contains("payloads are not structurally congruent")
        );
    }

    #[test]
    fn retype_congruence_expands_applied_aliases_without_capturing_binders() {
        let source = parsed_module(
            "mod dep/store; pub type Payload[A] = [B] A -> B -> A; pub type { Holder[B]: Payload[B] { pub mk; pub get; }; };",
        );
        let alpha_renamed = parsed_module(
            "mod core/store; pub type { Holder[C]: [D] C -> D -> C { pub mk; pub get; }; };",
        );
        let (check, semantics) =
            canonical_retype_fixture(source.clone(), alpha_renamed, &["Holder"]);
        validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect("the alias's inner B binder cannot capture the applied outer B argument");

        let captured_shape = parsed_module(
            "mod core/store; pub type { Holder[C]: [D] D -> D -> C { pub mk; pub get; }; };",
        );
        let (check, semantics) = canonical_retype_fixture(source, captured_shape, &["Holder"]);
        let error = validate_retype_congruence(&check, &semantics.pairs[0], &semantics.package)
            .expect_err("an outer binder occurrence is not interchangeable with an inner one");
        assert!(
            error
                .error
                .diag()
                .1
                .contains("payloads are not structurally congruent")
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retype_rejects_an_indivisible_compact_owner_crossing_residual_components() {
        let mut module = parsed_module(
            "mod dep/store; rec { type { A: B & X; C: D & X; }; type { B: A; D: C; }; type { X: A & C { mk; get; }; }; }",
        );
        let target_module = parsed_module("mod core/store;");
        let target = RetypeTarget {
            from: module.path.clone(),
            newtype_names: ["X".to_owned()].into_iter().collect(),
            to: target_module.path,
            span: Span::new(1, 2),
        };

        let error = apply_retype(&mut module, &[target])
            .expect_err("one compact declaration cannot be split across residual SCCs");
        assert!(matches!(error, Error::Dep(_)));
        assert!(error.diag().1.contains(
            "retained indivisible compact declaration spans multiple recursive components"
        ));
    }

    #[test]
    fn retype_rejects_a_residual_alias_only_cycle() {
        let mut module = parsed_module(
            "mod dep/store; rec { type A = B; type B = A | X; type { X: A { mk; get; }; }; }",
        );
        let target_module = parsed_module("mod core/store;");
        let target = RetypeTarget {
            from: module.path.clone(),
            newtype_names: ["X".to_owned()].into_iter().collect(),
            to: target_module.path,
            span: Span::new(1, 2),
        };

        let error = apply_retype(&mut module, &[target])
            .expect_err("removing the nominal anchor must not emit an alias-only cycle");
        assert!(matches!(error, Error::Dep(_)));
        assert!(
            error
                .diag()
                .1
                .contains("retained type aliases `A, B` would form a recursive cycle")
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn member_retype_preserves_a_residual_compact_declaration() {
        let mut module = parsed_module(
            "mod dep/store; rec { pub type { A: X; }; pub type { X: A { pub mk; pub get; }; }; }",
        );
        let target_module = parsed_module("mod core/store;");
        let target = RetypeTarget {
            from: module.path.clone(),
            newtype_names: ["X".to_owned()].into_iter().collect(),
            to: target_module.path,
            span: Span::new(1, 2),
        };

        apply_retype(&mut module, &[target]).expect("compact owner remains one legal component");

        assert!(
            module
                .items
                .iter()
                .all(|item| !matches!(item, Item::TypeRecGroup(_)))
        );
        assert!(
            module.items.iter().any(|item| {
                matches!(item, Item::Labels(labels, _) if labels.rec_span.is_none())
            })
        );
        assert!(
            module
                .items
                .iter()
                .any(|item| matches!(item, Item::TypeAlias(alias) if alias.name == "X"))
        );
    }

    #[test]
    fn file_header_forcing_preserves_operator_source_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source_path = dir.path().join("consumer.kio");
        let prefix = "mod consumer;
import syntax {op _ * _}
fn combine(a: ., b: .) -> . { a }
";
        let operator = "op _ + _ { impl combine; };\n";
        let body = "fn subject() -> . { (() * ()) + () }\n";
        let valid = format!("{prefix}{operator}{body}");
        let invalid = format!("{prefix}{body}{operator}");
        for source in [&valid, &invalid, &valid, &invalid] {
            let header = crate::pass::parser::parse_module_file_lazy(source)
                .expect("headers do not force expression bodies");
            let result = header.force_all();
            if source == &invalid {
                let error = result.expect_err("cached header cannot expose later local operators");
                assert_eq!(error.diag().0.start as usize, source.find('+').unwrap());
            } else {
                let parsed = result.expect("preceding and imported grammars remain available");
                let formatted = crate::pretty::pretty_module(&parsed.module);
                parse_module_file_with_file_context(&formatted, &source_path)
                    .expect("formatted source reparses with the same source-local scope");
            }
        }
    }

    #[test]
    fn file_parser_context_derives_root_from_the_complete_module_suffix() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source_root = dir.path().join("src");
        let module = lazy_module("mod a/b/c;");
        let source_path = source_root.join("a/b/c.kio");
        let context = ModuleFileParserContext::from_module(&source_path, &module)
            .expect("matching file/module suffix");
        assert_eq!(context.source_path, source_path);
        assert_eq!(context.source_root, source_root);

        let single = lazy_module("mod main;");
        let context =
            ModuleFileParserContext::from_module(&dir.path().join("src/main.kio"), &single)
                .expect("single-segment suffix");
        assert_eq!(context.source_root, dir.path().join("src"));

        let lexical = lazy_module("mod a/b/c;");
        let lexical_root = dir.path().join("other/../src");
        let context =
            ModuleFileParserContext::from_module(&lexical_root.join("a/b/c.kio"), &lexical)
                .expect("lexical dot-dot prefix");
        assert_eq!(context.source_root, lexical_root);
    }

    #[test]
    fn file_parser_context_rejects_partial_or_wrong_suffixes() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("root.pkg.kio"), "pkg root;")
            .expect("package marker must not become a fallback root");
        let module = lazy_module("mod a/b/c;");
        for path in [
            dir.path().join("src/x/a/b/copy.kio"),
            dir.path().join("src/x/b/c.kio"),
            dir.path().join("src/a/x/c.kio"),
        ] {
            let error = ModuleFileParserContext::from_module(&path, &module)
                .expect_err("the full declared suffix is mandatory");
            assert!(matches!(error, Error::Parse(_)));
            assert!(
                error
                    .diag()
                    .1
                    .contains("does not match the selected file path")
            );
        }

        let error = ModuleFileParserContext::from_module(Path::new("a/b/c.kio"), &module)
            .expect_err("callers must resolve relative selections against their cwd");
        assert!(matches!(error, Error::Parse(_)));
        assert!(error.diag().1.contains("is not absolute"));
    }

    #[cfg(windows)]
    #[test]
    fn file_parser_context_preserves_drive_and_unc_roots() {
        let module = lazy_module("mod a/b/c;");
        for (source, expected_root) in [
            (r"C:\workspace\src\a\b\c.kio", r"C:\workspace\src"),
            (r"\\server\share\src\a\b\c.kio", r"\\server\share\src"),
        ] {
            let context = ModuleFileParserContext::from_module(Path::new(source), &module)
                .expect("Windows absolute source path");
            assert_eq!(context.source_root, Path::new(expected_root));
        }
    }

    #[test]
    fn selected_file_ignores_a_nearer_package_marker_for_lexical_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        let consumer = dir.path().join("a/b/c.kio");
        let provider = dir.path().join("a/d/e.kio");
        std::fs::create_dir_all(consumer.parent().expect("consumer parent"))
            .expect("consumer dirs");
        std::fs::create_dir_all(provider.parent().expect("provider parent"))
            .expect("provider dirs");
        std::fs::write(dir.path().join("root.pkg.kio"), "pkg root;")
            .expect("matching package marker");
        std::fs::write(dir.path().join("a/near.pkg.kio"), "pkg near;")
            .expect("misleading package marker");
        std::fs::write(&provider, "mod a/d/e; pub op _ + _ { impl combine; };").expect("provider");
        let source = "mod a/b/c; import a/d/e {op _ + _} fn combine(x: A, y: A) -> A { x } fn f(x: A, y: A) -> A { x + y }";
        let parsed = parse_module_file_with_file_context(source, &consumer)
            .expect("file identity follows the complete module suffix");
        assert_eq!(parsed.module.path.segments.len(), 3);
        let context =
            ModuleFileParserContext::from_module(&consumer, &parsed.module).expect("file context");
        assert_eq!(context.source_root, dir.path());
    }

    #[cfg(unix)]
    #[test]
    fn selected_symlink_identity_remains_lexical_for_syntax() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        let real_root = dir.path().join("real");
        let lexical_root = dir.path().join("link");
        std::fs::create_dir_all(real_root.join("a/b")).expect("real source dirs");
        symlink(&real_root, &lexical_root).expect("root symlink");

        let target = dir.path().join("unrelated.kio");
        std::fs::write(&target, "mod unrelated;").expect("different disk text");
        symlink(&target, real_root.join("a/b/c.kio")).expect("selected file symlink");
        let consumer = lexical_root.join("a/b/c.kio");
        let source = "mod a/b/c; import a/d/e {op _ + _} fn f(x: A, y: A) -> A { x + y }";
        let parsed = parse_module_file_with_file_context(source, &consumer)
            .expect("selected text and lexical file identity determine syntax");
        let context = ModuleFileParserContext::from_module(&consumer, &parsed.module).unwrap();
        assert_eq!(context.source_path, consumer);
        assert_eq!(context.source_root, lexical_root);
        assert_eq!(parsed.module, crate::pass::parser::parse(source).unwrap());
    }

    #[test]
    fn manifest_named_directories_neither_select_nor_hide_a_package() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let manifest = root.join("app.pkg.kio");
        fs::write(&manifest, "pkg app;").unwrap();
        fs::create_dir(root.join("other.pkg.kio")).unwrap();
        let nested = root.join("src/nested");
        fs::create_dir_all(nested.join("decoy.pkg.kio")).unwrap();
        let module = nested.join("entry.kio");
        fs::write(&module, "mod nested/entry;").unwrap();
        assert_eq!(find_package_file(root).unwrap(), manifest);
        assert!(package_source_paths(root).unwrap().contains(&module));
        assert_eq!(discover_package_roots(root).unwrap().len(), 1);
        #[cfg(all(feature = "surface", feature = "lsp"))]
        assert_eq!(find_package_root(&module).as_deref(), Some(root));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("../../app.pkg.kio", nested.join("valid.pkg.kio")).unwrap();
            assert!(!package_source_paths(root).unwrap().contains(&module));
            assert_eq!(discover_package_roots(root).unwrap().len(), 2);
        }
    }

    #[cfg(unix)]
    #[test]
    fn failed_manifest_preserves_discovered_package_boundaries() {
        let temp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(temp.path()).unwrap();
        let manifest = root.join("bad.pkg.kio");
        std::fs::write(&manifest, "pkg bad; build {").unwrap();
        std::fs::create_dir_all(root.join("src/sub")).unwrap();
        std::fs::write(root.join("body"), "pkg sub;").unwrap();
        let boundary = root.join("src/sub/sub.pkg.kio");
        std::os::unix::fs::symlink("../../body", &boundary).unwrap();
        let mut known = Vec::new();
        assert!(super::prepare_build_inputs(&root, &manifest, &mut known).is_err());
        assert!(known.contains(&manifest));
        assert!(known.contains(&boundary));
    }

    #[test]
    fn walk_rejects_multiple_root_package_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write app");
        std::fs::write(dir.path().join("other.pkg.kio"), "pkg other;\n").expect("write other");
        std::fs::write(dir.path().join("app.kio"), "mod app;\n").expect("write module");

        let (error, _) = walk(dir.path()).expect_err("multiple package files should fail");
        match &error {
            WalkError::MultiplePackageFiles { paths, .. } => {
                assert_eq!(paths.len(), 2);
            }
            other => panic!("expected MultiplePackageFiles, got {other:?}"),
        }
        let located = error.into_located();
        match located.error {
            Error::Import(diagnostic) => {
                assert!(
                    diagnostic.message.contains("multiple package files"),
                    "got: {}",
                    diagnostic.message
                );
            }
            other => panic!("expected use error, got {other:?}"),
        }
    }

    #[test]
    fn walk_keeps_consumer_grammar_for_deferred_bodies() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write package");
        std::fs::write(
            dir.path().join("src/syntax.kio"),
            "mod syntax;\npub op ? _ : _ { impl choose; };\n",
        )
        .expect("write provider");
        std::fs::write(
            dir.path().join("src/main.kio"),
            "mod main;\nimport syntax {op ? _ : _}\nfn choose(a: A, b: A) -> A { ? a : b }\n",
        )
        .expect("write consumer");

        let parsed = walk(dir.path()).expect("walk package");
        let package = parsed.packages.get(&parsed.root).expect("root package");
        let module = package
            .lazy_modules
            .get(&package.root_dir.join("src/main.kio"))
            .expect("consumer lazy module")
            .force_all()
            .expect("force consumer-declared body");
        let Item::FnDef(definition) = &module.items[0] else {
            panic!("expected consumer function");
        };
        let crate::ast::Expr::OpChain {
            kind: crate::ast::OpChainKind::Normal { pattern, slots, .. },
            ..
        } = &definition.body
        else {
            panic!("expected imported operator chain");
        };
        assert_eq!(pattern.len(), 4);
        assert_eq!(slots.len(), 2);
    }

    #[test]
    fn walk_keeps_variadic_declaration_complete_in_lazy_summary() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write package");
        let source = "mod syntax;
pub op_var [% %] {
foldl push empty;
};
";
        std::fs::write(dir.path().join("src/syntax.kio"), source).expect("write provider");

        let parsed = walk(dir.path()).expect("walk package");
        let package = parsed.packages.get(&parsed.root).expect("root package");
        let (_, summary) = package
            .modules
            .iter()
            .find(|(_, module)| module.path.segments == vec!["syntax"])
            .expect("provider summary");
        let eager = crate::pass::parser::parse(source).expect("eager provider parse");

        assert_eq!(summary, &eager);
        let forced = package
            .lazy_modules
            .get(&package.root_dir.join("src/syntax.kio"))
            .expect("variadic provider lazy module")
            .force_all()
            .expect("force deferred function bodies");
        assert_eq!(forced, eager);
    }

    #[test]
    fn discover_finds_every_package_in_subtree() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        // A root package, plus two sibling packages in subdirectories,
        // plus a docs-only subdir with no package file.
        std::fs::write(root.join("app.pkg.kio"), "pkg app;\n").expect("write app");
        std::fs::write(root.join("main.kio"), "mod main;\n").expect("write main");

        std::fs::create_dir_all(root.join("libs/alpha")).expect("mk alpha");
        std::fs::write(root.join("libs/alpha/alpha.pkg.kio"), "pkg alpha;\n").expect("write alpha");

        std::fs::create_dir_all(root.join("libs/beta")).expect("mk beta");
        std::fs::write(root.join("libs/beta/beta.pkg.kio"), "pkg beta;\n").expect("write beta");

        std::fs::create_dir_all(root.join("docs.md")).expect("mk docs");
        std::fs::write(root.join("docs.md/index.md"), "# hi\n").expect("write doc");

        let roots = discover_package_roots(root).expect("discover");
        let names: Vec<&str> = roots.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["app", "alpha", "beta"]);
        // Each discovered root's directory holds exactly its own file.
        assert_eq!(roots[0].dir, canonicalize(root).expect("canonicalize root"));
    }

    #[test]
    fn discover_rejects_two_package_files_in_one_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.pkg.kio"), "pkg a;\n").expect("write a");
        std::fs::write(dir.path().join("b.pkg.kio"), "pkg b;\n").expect("write b");
        let err = discover_package_roots(dir.path())
            .expect_err("two package files in one dir is ambiguous");
        match err {
            WalkError::MultiplePackageFiles { paths, .. } => assert_eq!(paths.len(), 2),
            other => panic!("expected MultiplePackageFiles, got {other:?}"),
        }
    }

    #[test]
    fn discover_empty_tree_is_no_packages() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("loose.kio"), "mod loose;\n").expect("write loose");
        let roots = discover_package_roots(dir.path()).expect("discover");
        assert!(roots.is_empty());
    }

    #[test]
    fn discover_skips_build_output_and_hidden_dirs() {
        // A package whose emitted output (`out/`) and Cargo build tree
        // (`target/`) contain re-emitted `*.pkg.kio` files must not have
        // those copies discovered as separate packages — otherwise a
        // Kio'-roundtrip build recurses into ever-deeper `out/` trees.
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::write(root.join("app.pkg.kio"), "pkg app;\n").expect("write app");

        // Emitted Kio' output under out/kio-prime/ — its own pkg file.
        std::fs::create_dir_all(root.join("out/kio-prime")).expect("mk out");
        std::fs::write(root.join("out/kio-prime/app.pkg.kio"), "pkg app;\n")
            .expect("write emitted");
        // A Cargo target tree, and a hidden cache tree.
        std::fs::create_dir_all(root.join("out/rust/target")).expect("mk target");
        std::fs::write(root.join("out/rust/target/app.pkg.kio"), "pkg app;\n")
            .expect("write target pkg");
        std::fs::create_dir_all(root.join(".kio-cache/x")).expect("mk hidden");
        std::fs::write(root.join(".kio-cache/x/app.pkg.kio"), "pkg app;\n")
            .expect("write hidden pkg");

        let roots = discover_package_roots(root).expect("discover");
        assert_eq!(
            roots.len(),
            1,
            "only the root package, not output copies: {roots:?}"
        );
        assert_eq!(roots[0].dir, canonicalize(root).expect("canon"));
    }

    #[test]
    fn package_selector_arg_keys_on_shape_not_cwd() {
        // Bare identifiers do not have signature package-path syntax.
        assert!(!is_package_selector_arg("rust"));
        assert!(!is_package_selector_arg("js"));
        assert!(!is_package_selector_arg("kio-prime"));
        // A path-shaped arg or a `*.pkg.kio` suffix is a selector.
        assert!(is_package_selector_arg("./pkg"));
        assert!(is_package_selector_arg("libs/alpha"));
        assert!(is_package_selector_arg("app.pkg.kio"));
        assert!(is_package_selector_arg("dir/app.pkg.kio"));

        // A matching directory does not alter the syntax classification.
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("rust")).expect("mk rust dir");
        let prev = std::env::current_dir().ok();
        if std::env::set_current_dir(dir.path()).is_ok() {
            assert!(
                !is_package_selector_arg("rust"),
                "a cwd-sibling dir named `rust` must not make `rust` a package selector"
            );
            if let Some(p) = prev {
                let _ = std::env::set_current_dir(p);
            }
        }
    }

    #[test]
    fn discover_skips_package_under_custom_cache_path() {
        // A package whose emitted output lives under a *custom*
        // (non-`out`, non-hidden) cache directory must be found exactly
        // once — the generated-dir marker prunes the copy under the
        // custom path, which the `out`/`target`/`.*` name heuristic
        // alone would miss.
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::write(root.join("app.pkg.kio"), "pkg app;\n").expect("write app");

        // A custom cache dir name that the name heuristic does not skip.
        let cache_dir = root.join("build-cache");
        std::fs::create_dir_all(cache_dir.join("tree")).expect("mk cache");
        // The build would drop the marker into the cache root.
        mark_generated_dir(&cache_dir);
        // A re-emitted package copy lives under the cache tree.
        std::fs::write(cache_dir.join("tree/app.pkg.kio"), "pkg app;\n").expect("write cache copy");

        let roots = discover_package_roots(root).expect("discover");
        assert_eq!(
            roots.len(),
            1,
            "the custom-cache copy must be pruned by the marker: {roots:?}"
        );
        assert_eq!(roots[0].dir, canonicalize(root).expect("canon"));
    }
}
