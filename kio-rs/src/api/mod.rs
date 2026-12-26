//! Embed the Kio compiler in a native Rust application.
//!
//! This module is the supported application interface. See the crate's
//! [API stability policy](crate#api-stability).

mod diagnostic;

pub use diagnostic::{Diagnostic, Edit, Error, Fix, Location, Severity};

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::cmd::check::{AnalysisFailure, TypedPackageCollection};
use crate::package_collection::{self, SourceOverlay};
use crate::pass::full::FullPipeline;
use crate::pass::resolve::LocatedError;

/// A Kio project's source inputs.
#[derive(Debug)]
pub struct Sources {
    root: PathBuf,
    overlay: SourceOverlay,
}

impl Sources {
    /// Use the supplied files as the complete project. Names are relative to
    /// its logical root. Duplicate normalized paths and escapes are errors.
    pub fn from_files<P, S>(files: impl IntoIterator<Item = (P, S)>) -> Result<Self, Error>
    where
        P: AsRef<Path>,
        S: Into<String>,
    {
        let root = PathBuf::from("pkg");
        let mut map = BTreeMap::new();
        for (path, text) in files {
            let path = logical_relative(path.as_ref())?;
            if map.insert(root.join(&path), text.into()).is_some() {
                return Err(Error::message(
                    Some(path),
                    "duplicate source path".to_owned(),
                ));
            }
        }
        Ok(Self {
            overlay: SourceOverlay::closed(root.clone(), map),
            root,
        })
    }

    /// Use a directory as the project root. Opening it does not enumerate its
    /// files. Each check or compile reads the files it needs for that call.
    pub fn from_dir(root: impl AsRef<Path>) -> Result<Self, Error> {
        let path = root.as_ref();
        let root = path.canonicalize().map_err(|error| {
            Error::message(
                Some(path.to_owned()),
                format!("cannot open source directory: {error}"),
            )
        })?;
        if !root.is_dir() {
            return Err(Error::message(
                Some(path.to_owned()),
                "expected a source directory".to_owned(),
            ));
        }
        Ok(Self {
            root,
            overlay: SourceOverlay::empty(),
        })
    }
}

fn logical_relative(path: &Path) -> Result<PathBuf, Error> {
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => relative.push(name),
            Component::CurDir => (),
            _ => {
                return Err(Error::message(
                    Some(path.to_owned()),
                    "expected a relative path inside the project".to_owned(),
                ));
            }
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(Error::message(
            Some(path.to_owned()),
            "expected a relative file path".to_owned(),
        ));
    }
    Ok(relative)
}

/// Warnings produced by a successful typecheck.
#[derive(Debug)]
pub struct CheckReport {
    warnings: Vec<Diagnostic>,
}

impl CheckReport {
    /// Compiler warnings for the checked project.
    pub fn warnings(&self) -> &[Diagnostic] {
        &self.warnings
    }
}

/// Check the package or manifestless source tree rooted at `sources`.
/// Materialized dependencies are ordinary source files in that tree.
pub fn typecheck(sources: &Sources) -> Result<CheckReport, Error> {
    run_on_worker(|| {
        let parsed = package_collection::walk_with_overlay(&sources.root, &sources.overlay)
            .map_err(|(error, partial)| {
                analysis_error(
                    &sources.root,
                    AnalysisFailure::from_walk_error(error, partial),
                )
            })?;
        if parsed.packages[&parsed.root].sources.is_empty() {
            return Err(Error::message(
                None,
                "no Kio files in the source root".to_owned(),
            ));
        }
        let checked = analyze(&sources.root, &parsed)?;
        Ok(CheckReport {
            warnings: source_warnings(&sources.root, &parsed, &checked),
        })
    })
}

/// An emitted file. Its path is relative to the generated package directory.
#[derive(Debug)]
pub struct Artifact {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Artifact {
    /// A target-relative output path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The complete file contents.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// The files and warnings from compiling one declared target.
#[derive(Debug)]
pub struct CompileReport {
    files: Vec<Artifact>,
    warnings: Vec<Diagnostic>,
}

impl CompileReport {
    /// All emitted files, ordered by relative path.
    pub fn files(&self) -> &[Artifact] {
        &self.files
    }

    /// Compiler warnings from this invocation.
    pub fn warnings(&self) -> &[Diagnostic] {
        &self.warnings
    }
}

/// Compile one named target declared by `manifest`, a relative `.pkg.kio` path.
/// The result contains every file of the generated package. The manifest's
/// `out` does not choose a filesystem destination for this operation.
pub fn compile(sources: &Sources, manifest: &Path, target: &str) -> Result<CompileReport, Error> {
    let manifest = logical_relative(manifest)?;
    if !manifest
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(crate::file_kind::is_package_file)
    {
        return Err(Error::message(
            Some(manifest),
            "expected a .pkg.kio package file".to_owned(),
        ));
    }
    let input = sources.root.join(&manifest);
    let package_root = input.parent().expect("validated manifest has a parent");
    run_on_worker(|| {
        let inputs = package_collection::prepare_build_inputs_with_overlay(
            package_root,
            &input,
            &mut Vec::new(),
            &sources.overlay,
        )
        .map_err(|error| {
            analysis_error(
                &sources.root,
                AnalysisFailure::from_walk_error(error, BTreeMap::new()),
            )
        })?;
        let selected = crate::cmd::build::target_for_collection(&inputs, target)
            .map_err(|message| Error::message(Some(manifest.clone()), message))?;
        let parsed =
            package_collection::walk_prepared_build_with_overlay(&inputs, &sources.overlay)
                .map_err(|(error, partial)| {
                    analysis_error(
                        &sources.root,
                        AnalysisFailure::from_walk_error(error, partial),
                    )
                })?;
        let mut checked = analyze(&sources.root, &parsed)?;
        let signature = signature_input(&parsed).map(|(_, text)| text);
        let files =
            crate::cmd::build::collect_target(&inputs.root, selected, &mut checked, signature)
                .map_err(|message| Error::message(Some(manifest.clone()), message))?
                .into_iter()
                .map(|(path, bytes)| Artifact { path, bytes })
                .collect();
        let mut warnings = source_warnings(&sources.root, &parsed, &checked);
        warnings.extend(
            crate::cmd::build::target_naming_advisories(selected)
                .into_iter()
                .map(|(warning, message)| {
                    Diagnostic::notice(
                        Severity::Warning,
                        Some(warning.issue.code()),
                        Some(manifest.clone()),
                        None,
                        message,
                    )
                }),
        );
        Ok(CompileReport { files, warnings })
    })
}

fn signature_input(
    parsed: &package_collection::ParsedPackageCollection,
) -> Option<(PathBuf, &str)> {
    let package = &parsed.packages[&parsed.root];
    let manifest = package.package_file.as_ref()?;
    let signature = package
        .root_dir
        .join(format!("{}.sig.kio", manifest.package_name));
    let text = package.sources.get(&signature)?;
    Some((signature, text))
}

fn analyze(
    root: &Path,
    parsed: &package_collection::ParsedPackageCollection,
) -> Result<TypedPackageCollection, Error> {
    crate::cmd::check::analyze_parsed_workspace_with::<FullPipeline>(
        parsed,
        false,
        Duration::ZERO,
        false,
        crate::unused_code::SourceWarningSelection::WITH_FIXES,
        None,
    )
    .map_err(|failure| analysis_error(root, failure))
}

fn source_warnings(
    root: &Path,
    parsed: &package_collection::ParsedPackageCollection,
    checked: &TypedPackageCollection,
) -> Vec<Diagnostic> {
    let parsed_package = &parsed.packages[&parsed.root];
    let mut checked_docs = HashMap::new();
    let mut warnings = checked
        .warnings
        .iter()
        .map(|warning| {
            let mut payload = crate::error::Diagnostic::new(warning.span, warning.message.clone());
            let file = checked.root_key.canonical_dir.join(&warning.path);
            if warning.hint.is_some()
                || !warning.fixes.is_empty()
                || warning.documentation_link.is_some()
            {
                let mut extra = crate::error::DiagExtra::default();
                extra.help = warning.hint.clone();
                extra.fixes = warning.fixes.clone();
                if let Some(link) = &warning.documentation_link {
                    extra.secondary.push(crate::error::SecondaryLabel::in_file(
                        checked.root_key.canonical_dir.join(&link.path),
                        link.span,
                        "Referenced by this documentation link",
                    ));
                }
                // API clients receive the edit before an editor has checked
                // surviving documentation against the revised source.
                if !extra.fixes.is_empty()
                    && warning.kind != crate::unused_code::SourceWarningKind::LocalBinding
                    && (warning.documentation_link.is_some()
                        || *checked_docs.entry(&warning.path).or_insert_with(|| {
                            crate::kiodoc::doc_comments::may_have_checked_docs(
                                &parsed_package.sources[&file],
                            )
                        }))
                {
                    for fix in &mut extra.fixes {
                        fix.applicability = crate::error::Applicability::MaybeIncorrect;
                    }
                }
                payload.extra = Some(Box::new(extra));
            }
            Diagnostic::from_payload(
                Severity::Warning,
                warning.kind.code(),
                &payload,
                Some(&file),
                |path| logical_file(root, path),
                |path| {
                    path.and_then(|path| parsed_package.sources.get(path))
                        .map(String::as_str)
                },
            )
        })
        .collect::<Vec<_>>();
    if let Some(package) = checked.root_package.as_ref()
        && let Some(manifest) = package.package_file()
        && let Some((signature, text)) = signature_input(parsed)
        && let Ok(existing) =
            crate::pass::parser::parse_signature_file(text, Some(&manifest.entry().package_name))
        && let Some(lines) =
            crate::cmd::sig::unrecorded_breaking_for_existing(package.package(), &existing, None)
    {
        warnings.push(Diagnostic::notice(
            Severity::Warning,
            Some(crate::codes::ProblemCode::UnrecordedSignatureBreak),
            Some(logical_file(root, &signature)),
            None,
            lines.join("\n"),
        ));
    }
    warnings
}

fn logical_file(root: &Path, file: &Path) -> PathBuf {
    match file.strip_prefix(root) {
        Ok(relative) if relative.as_os_str().is_empty() => PathBuf::from("."),
        Ok(relative) => relative.to_owned(),
        Err(_) => file.to_owned(),
    }
}

fn analysis_error(root: &Path, failure: AnalysisFailure) -> Error {
    fn diagnostic(
        root: &Path,
        error: &LocatedError,
        sources: &HashMap<PathBuf, String>,
    ) -> Diagnostic {
        Diagnostic::from_error(
            &error.error,
            Some(&error.file_path),
            |path| logical_file(root, path),
            |path| path.and_then(|path| sources.get(path)).map(String::as_str),
        )
    }
    Error::from_diagnostics(
        failure
            .errors
            .iter()
            .map(|error| diagnostic(root, error, &failure.sources))
            .collect(),
    )
}

/// Format one Kio source buffer. The filename selects the Kio file kind.
pub fn format(filename: &str, source: &str) -> Result<String, Error> {
    run_on_worker(|| {
        crate::cmd::fmt::format_source(filename, source).map_err(|error| {
            Error::from_diagnostics(vec![Diagnostic::from_error(
                &error,
                (!filename.is_empty()).then(|| Path::new(filename)),
                Path::to_owned,
                |_| Some(source),
            )])
        })
    })
}

/// One lexical or syntactic highlight in a source buffer.
#[derive(Clone, Debug)]
pub struct Token(crate::tokens::ClassifiedToken);

impl Token {
    /// The half-open UTF-8 byte range of this token.
    pub fn byte_range(&self) -> Range<usize> {
        diagnostic::byte_range(self.0.span)
    }

    /// An open token-class name. Consumers can style unfamiliar classes as plain text.
    pub fn class(&self) -> &'static str {
        self.0.kind.as_str()
    }
}

/// Classify a source buffer for highlighting, independently of any project.
pub fn highlight(source: &str) -> Result<Vec<Token>, Error> {
    run_on_worker(|| {
        let tokens = crate::tokens::dump(source).map_err(|error| {
            Error::from_diagnostics(vec![Diagnostic::from_error(
                &error,
                None,
                Path::to_owned,
                |_| Some(source),
            )])
        })?;
        Ok(tokens.into_iter().map(Token).collect())
    })
}

fn run_on_worker<T: Send>(operation: impl FnOnce() -> Result<T, Error> + Send) -> Result<T, Error> {
    #[cfg(feature = "parallel")]
    {
        static POOL: std::sync::OnceLock<Result<rayon::ThreadPool, String>> =
            std::sync::OnceLock::new();
        let pool = POOL
            .get_or_init(|| {
                rayon::ThreadPoolBuilder::new()
                    .thread_name(|index| format!("kio-api-{index}"))
                    .stack_size(crate::DEFAULT_WORKER_STACK_BYTES)
                    .build()
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(|error| Error::message(None, format!("cannot start Kio workers: {error}")))?;
        pool.install(operation)
    }
    #[cfg(not(feature = "parallel"))]
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("kio-api".to_owned())
            .stack_size(crate::DEFAULT_WORKER_STACK_BYTES)
            .spawn_scoped(scope, operation)
            .map_err(|error| Error::message(None, format!("cannot start Kio worker: {error}")))?;
        match worker.join() {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })
}
