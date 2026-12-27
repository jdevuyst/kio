//! Snippet validation checks assembled packages or parses individual
//! file variants. A file-backed harness retains the paths declared in
//! the document. An implicit package moves leading `build` and `bridge`
//! sections into its manifest and derives the module path from `mod`,
//! defaulting to `mod kiodoc/main;`.
//!
//! A cached exit code that matches the expected status suffices. If
//! the status differs from the expectation, project the fresh compiler
//! diagnostic through this assembly's source locations before rendering.

mod locations;
pub(super) use locations::Origin;

use crate::path_display::DisplayPath;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::Path;

use crate::exit_code::ExitCode;
use crate::span::Span;

use super::cache::{CachedResult, DocCache};
use super::document::{Document, DocumentFileHeader, Harness, Snippet, SnippetPlaceholder};
use super::scratch::create_scratch_dir;
use crate::ast::KioFileKind;

/// Validation-level error. Carries enough information for an
/// author-facing diagnostic; print via [`Self::eprint`].
#[derive(Debug)]
pub struct ValidationError {
    pub span: Span,
    pub message: String,
    /// The assembled source the validator handed to `kio check`,
    /// printed alongside the diagnostic so authors can see what was
    /// actually compiled. `None` when the validation failed before
    /// reaching the typechecker.
    pub assembled: Option<AssembledProgram>,
    /// What `kio check` reported, captured rather than printed so a
    /// snippet whose exit code matches its declared `check_exit_code`
    /// stays silent — an expected failure is a validation *success*.
    /// `None` when the typechecker never ran (cache hit, or a failure
    /// before it was reached) or when it accepted the snippet.
    pub diagnostic: Option<String>,
}

#[derive(Debug)]
pub struct AssembledProgram {
    pub files: Vec<AssembledFile>,
}

#[derive(Debug, Clone)]
pub struct AssembledFile {
    pub(super) origin: Origin,
    pub path: String,
    pub body: String,
}

impl AssembledFile {
    /// Kiodoc identifies a module by its logical path. Real and in-memory
    /// checks use the same package directory for each assembled file.
    pub(crate) fn package_path(&self, root: &Path) -> std::path::PathBuf {
        if crate::file_kind::is_module_file(&self.path) {
            root.join(crate::file_kind::SRC).join(&self.path)
        } else {
            root.join(&self.path)
        }
    }
}

impl ValidationError {
    /// Print the diagnostic and the assembled source.
    pub fn eprint(&self, path: &Path, source: &str) {
        eprint!("{}", self.render(path, source));
    }

    /// As [`Self::eprint`], but returns the rendered diagnostic (with a
    /// trailing newline) so the multi-package fan-out can buffer it.
    pub fn render(&self, path: &Path, _source: &str) -> String {
        use std::fmt::Write as _;
        let mut out = format!("{}: {}\n", DisplayPath(&path), self.message);
        if let Some(diag) = &self.diagnostic {
            let _ = writeln!(out, "--- kio check diagnostic ---");
            let _ = writeln!(out, "{}", diag.trim_end_matches('\n'));
        }
        if let Some(asm) = &self.assembled {
            for file in &asm.files {
                let _ = writeln!(out, "--- assembled file ({}) ---", file.path);
                let _ = writeln!(out, "{}", file.body.trim_end_matches('\n'));
            }
        }
        out
    }
}

/// Validate one snippet against `kio check`. The validator
/// substitutes the snippet body into its harness (or takes the
/// standalone form as-is), synthesizes a minimal Kio package on
/// disk, invokes `kio check`, and compares the exit code against
/// the snippet's declared `check_exit_code`.
///
/// A cached package verdict can discharge the expected outcome. An
/// unexpected rejection needs the compiler's diagnostic for this snippet.
pub fn validate_snippet(
    md_path: &Path,
    md_source: &str,
    document: &Document,
    snippet: &Snippet,
    support_files: &[AssembledFile],
    cache: &DocCache,
) -> Result<(), ValidationError> {
    // Non-module variants are checked in isolation via the parser
    // for that file kind. They do not engage the harness
    // mechanism (the document layer rejects `@NAME` paired with
    // `variant=`).
    if snippet.variant != KioFileKind::Module {
        return validate_variant_snippet(snippet, cache);
    }
    let assembled = match assemble(document, snippet) {
        Ok(a) => a,
        Err(msg) => {
            return Err(ValidationError {
                span: snippet.span,
                message: msg,
                assembled: None,
                diagnostic: None,
            });
        }
    };

    let support_files = select_package_support_files(&assembled, support_files, snippet.span)?;
    let assembled = assembled_with_support_bridges(assembled, &support_files);
    let result = check_snippet_package(
        cache,
        md_path,
        md_source,
        snippet.span,
        snippet.open_line,
        snippet.check_exit_code,
        support_files.iter().chain(&assembled.files),
    );
    let (actual_i32, diagnostic) = match result {
        Ok(outcome) => outcome,
        Err(e) => {
            return Err(ValidationError {
                span: snippet.span,
                message: format!("could not prepare snippet scratch package: {e}"),
                assembled: Some(assembled),
                diagnostic: None,
            });
        }
    };

    let expected = snippet.check_exit_code;
    if actual_i32 == expected {
        Ok(())
    } else {
        Err(ValidationError {
            span: snippet.span,
            message: format!(
                "snippet at line {}: `kio check` exited {} but {} was expected \
                 (via {})",
                snippet.open_line,
                actual_i32,
                expected,
                if expected == 0 {
                    "default `check_exit_code=0`".to_owned()
                } else {
                    format!("`check_exit_code={expected}`")
                }
            ),
            assembled: Some(assembled),
            diagnostic: diagnostic.filter(|d| !d.trim().is_empty()),
        })
    }
}

/// Validate one accumulating harness's aggregate program. The
/// runner concatenates the bodies of every member snippet (in
/// document order) and substitutes the concatenation into the
/// harness once. The result is fed to `kio check` as a single
/// program.
///
/// A harness with no members is a no-op (validates as success);
/// see [`specs/kiodoc.md`](../../../specs/kiodoc.md)
/// § Accumulating harnesses.
pub fn validate_aggregate(
    md_path: &Path,
    md_source: &str,
    harness: &Harness,
    members: &[Snippet],
    support_files: &[AssembledFile],
    cache: &DocCache,
) -> Result<(), ValidationError> {
    if members.is_empty() {
        // No members → no aggregate to validate. The spec calls this
        // out explicitly so authors can declare a harness ahead of
        // its first use without tripping a "missing member" error.
        return Ok(());
    }
    let (body, mut origin) = aggregate_member_bodies(members);
    let program = substitute_into_harness(harness, &body, &mut origin);
    let assembled = assemble_implicit(&program, origin);
    let support_files = select_package_support_files(&assembled, support_files, harness.span)?;
    let assembled = assembled_with_support_bridges(assembled, &support_files);

    let result = check_snippet_package(
        cache,
        md_path,
        md_source,
        harness.span,
        harness.fence_index,
        0,
        support_files.iter().chain(&assembled.files),
    );
    let (actual_i32, diagnostic) = match result {
        Ok(outcome) => outcome,
        Err(e) => {
            return Err(ValidationError {
                span: harness.span,
                message: format!(
                    "could not prepare scratch package for accumulating harness `{}`: {e}",
                    harness.name
                ),
                assembled: Some(assembled),
                diagnostic: None,
            });
        }
    };
    if actual_i32 == 0 {
        Ok(())
    } else {
        Err(ValidationError {
            span: harness.span,
            message: format!(
                "accumulating harness `{}`: `kio check` exited {} validating the \
                 aggregate of {} member{}",
                harness.name,
                actual_i32,
                members.len(),
                if members.len() == 1 { "" } else { "s" }
            ),
            assembled: Some(assembled),
            diagnostic: diagnostic.filter(|d| !d.trim().is_empty()),
        })
    }
}

/// Validate one non-`Module` variant snippet by routing the body
/// through the parser for that file kind. The snippet is
/// standalone: no harness wrapping, no module-body split, no
/// package-file siphon.
fn validate_variant_snippet(snippet: &Snippet, cache: &DocCache) -> Result<(), ValidationError> {
    let body = validation_body(snippet);
    let key = cache.validation_key("parse", [snippet.variant.variant_name(), &body]);
    let actual_i32 = match key.as_ref().and_then(|key| cache.lookup(key)) {
        Some(cached) => cached.check_exit_code,
        None => {
            let parse_result: Result<(), crate::error::Error> = match snippet.variant {
                KioFileKind::Module => {
                    unreachable!("variant=module routes through assemble path")
                }
                KioFileKind::Package => {
                    crate::pass::parser::parse_package_file(&body, None).map(|_| ())
                }
                KioFileKind::Signature => {
                    crate::pass::parser::parse_signature_file(&body, None).map(|_| ())
                }
                KioFileKind::Dependency => {
                    crate::pass::parser::parse_dependency_file(&body, None).map(|_| ())
                }
                KioFileKind::Lock => crate::pass::parser::parse_lock_file(&body, None).map(|_| ()),
            };
            let exit = match parse_result {
                Ok(()) => ExitCode::Success,
                Err(err) => err.exit_code(),
            };
            let exit_i32 = exit.as_i32();
            if let Some(key) = key {
                cache.store(
                    &key,
                    &CachedResult {
                        check_exit_code: exit_i32,
                    },
                );
            }
            exit_i32
        }
    };
    let expected = snippet.check_exit_code;
    if actual_i32 == expected {
        Ok(())
    } else {
        Err(ValidationError {
            span: snippet.span,
            message: format!(
                "variant snippet at line {}: parser exited {} but {} was expected \
                 (via {})",
                snippet.open_line,
                actual_i32,
                expected,
                if expected == 0 {
                    "default `check_exit_code=0`".to_owned()
                } else {
                    format!("`check_exit_code={expected}`")
                }
            ),
            assembled: None,
            diagnostic: None,
        })
    }
}

/// Concatenate the bodies of every accumulating harness's members
/// in document order, separated by `\n` so each member starts on
/// its own line.
fn aggregate_member_bodies(members: &[Snippet]) -> (String, Origin) {
    let mut out = String::new();
    let mut origin = Origin::default();
    for (i, s) in members.iter().enumerate() {
        if i > 0 && !out.ends_with('\n') {
            out.push('\n');
        }
        append_body(
            &mut out,
            &s.body,
            &s.placeholders,
            s.body_offset as usize,
            &mut origin,
        );
    }
    (out, origin)
}

fn select_package_support_files(
    assembled: &AssembledProgram,
    support_files: &[AssembledFile],
    span: Span,
) -> Result<Vec<AssembledFile>, ValidationError> {
    // Keep both physical owners until we know which modules the snippet
    // imports. An unrelated namespace or a document's own file can shadow them.
    let mut support_by_module = BTreeMap::new();
    for file in support_files {
        if let Some(module) = module_file_identity(&file.path) {
            support_by_module
                .entry(module)
                .and_modify(|(_, other)| *other = Some(file))
                .or_insert((file, None));
        }
    }
    if support_by_module.is_empty() {
        return Ok(Vec::new());
    }
    let assembled_roots: BTreeSet<&str> = assembled
        .files
        .iter()
        .filter_map(|file| module_file_root(&file.path))
        .collect();
    let mut enqueued = BTreeSet::new();
    let mut queue = VecDeque::new();
    for file in &assembled.files {
        enqueue_module_imports(&mut queue, &mut enqueued, &file.body);
    }
    let mut selected = BTreeSet::new();
    while let Some(module) = queue.pop_front() {
        if assembled_roots.contains(module.split('/').next().expect("mod path")) {
            continue;
        }
        let Some((file, other)) = support_by_module.get(module.as_str()) else {
            continue;
        };
        if let Some(other) = other {
            return Err(ValidationError {
                span,
                message: format!(
                    "module `{module}` has two support files: {} and {}",
                    DisplayPath(file.origin.path().unwrap_or_else(|| Path::new(&file.path))),
                    DisplayPath(
                        other
                            .origin
                            .path()
                            .unwrap_or_else(|| Path::new(&other.path))
                    ),
                ),
                assembled: None,
                diagnostic: None,
            });
        }
        selected.insert(module);
        enqueue_module_imports(&mut queue, &mut enqueued, &file.body);
    }
    Ok(support_files
        .iter()
        .filter(|file| {
            module_file_identity(&file.path).is_some_and(|module| selected.contains(module))
        })
        .cloned()
        .collect())
}

fn assembled_with_support_bridges(
    mut assembled: AssembledProgram,
    support_files: &[AssembledFile],
) -> AssembledProgram {
    let modules: BTreeSet<String> = support_files
        .iter()
        .chain(&assembled.files)
        .filter_map(|file| module_file_identity(&file.path).map(str::to_owned))
        .collect();
    for file in &mut assembled.files {
        if !crate::file_kind::is_package_file(&file.path) {
            continue;
        }
        let Ok(package) = crate::pass::parser::parse_package_file(&file.body, None) else {
            continue;
        };
        for module in &modules {
            let covered = package.bridge.as_ref().is_some_and(|bridge| {
                bridge
                    .globs
                    .iter()
                    .any(|glob| crate::pass::resolve::glob_matches(&glob.segments, module))
            });
            if !covered {
                file.body = package_file_with_inserted_glob(&file.body, module, &mut file.origin);
            }
        }
    }
    assembled
}

/// True when the package body's `bridge { … }` block already lists a
/// glob whose leading literal segment is `root` (a `root;` or
/// `root/**;` entry).
fn package_file_has_bridge_glob(package_file: &str, root: &str) -> bool {
    package_file.lines().map(str::trim_start).any(|line| {
        let line = line.trim_end_matches(';').trim_end();
        line == root
            || line
                .strip_prefix(root)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Insert a glob entry `<glob>;` into the package body's `bridge { … }`
/// block, synthesizing the block when absent.
fn package_file_with_inserted_glob(package_file: &str, glob: &str, origin: &mut Origin) -> String {
    let glob_line = format!("  {glob};");
    if let Some((close_at, separator_at)) = bridge_block_insertion_offsets(package_file) {
        let mut before = package_file[..close_at].trim_end().to_owned();
        origin.edit(before.len()..close_at, glob_line.len() + 2);
        if let Some(separator_at) = separator_at {
            origin.edit(separator_at..separator_at, 1);
            before.insert(separator_at, ';');
        }
        let after = &package_file[close_at..];
        format!("{before}\n{glob_line}\n{after}")
    } else {
        let suffix = format!("\n\nbridge {{\n{glob_line}\n}}\n");
        origin.edit(
            package_file.trim_end().len()..package_file.len(),
            suffix.len(),
        );
        format!("{}{suffix}", package_file.trim_end())
    }
}

/// Closing-brace offset and any missing final-entry separator for the
/// first top-level bridge block. Token spans keep comments outside the edit.
fn bridge_block_insertion_offsets(package_file: &str) -> Option<(usize, Option<usize>)> {
    use crate::pass::lexer::{TokenKind, lex};

    let tokens = lex(package_file).ok()?;
    let mut depth = 0usize;
    let mut in_bridge = false;
    for (index, token) in tokens.iter().enumerate() {
        match &token.kind {
            TokenKind::LBrace => {
                if depth == 0 {
                    in_bridge = index > 0
                        && matches!(&tokens[index - 1].kind, TokenKind::Ident(name) if name == "bridge");
                }
                depth += 1;
            }
            TokenKind::RBrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 && in_bridge {
                    let previous = &tokens[index - 1];
                    let separator_at =
                        (!matches!(previous.kind, TokenKind::LBrace | TokenKind::Semicolon))
                            .then_some(previous.span.end as usize);
                    return Some((token.span.start as usize, separator_at));
                }
            }
            _ => {}
        }
    }
    None
}

fn enqueue_module_imports(
    queue: &mut VecDeque<String>,
    enqueued: &mut BTreeSet<String>,
    source: &str,
) {
    for module in module_import_paths(source) {
        if enqueued.insert(module.clone()) {
            queue.push_back(module);
        }
    }
}

fn module_file_identity(path: &str) -> Option<&str> {
    if !crate::file_kind::is_module_file(path) {
        return None;
    }
    path.strip_suffix(crate::file_kind::KIO_SUFFIX)
        .filter(|path| !path.is_empty())
}

fn module_file_root(path: &str) -> Option<&str> {
    module_file_identity(path)?
        .split('/')
        .next()
        .filter(|root| !root.is_empty())
}

fn module_import_paths(source: &str) -> BTreeSet<String> {
    let Ok(file) = crate::pass::parser::parse_module_file_lazy(source) else {
        return BTreeSet::new();
    };
    file.module
        .imports
        .iter()
        .filter_map(|import| match &import.kind {
            crate::ast::ImportKind::Selective { from: path, .. }
            | crate::ast::ImportKind::Qualified { path, .. } => Some(path.segments.join("/")),
            crate::ast::ImportKind::Intrinsics | crate::ast::ImportKind::Comptime => None,
        })
        .collect()
}

fn is_ident_char(ch: char) -> bool {
    ch == '_' || ch.is_ascii_alphanumeric()
}

/// Substitute the snippet body into its harness (if any) and split
/// the assembled program into a package file and a module file.
fn assemble(document: &Document, snippet: &Snippet) -> Result<AssembledProgram, String> {
    let (body, origin) = aggregate_member_bodies(std::slice::from_ref(snippet));
    assemble_mapped(document, snippet, &body, origin)
}

pub(super) fn assemble_with_snippet_body(
    document: &Document,
    snippet: &Snippet,
    snippet_body: &str,
) -> Result<AssembledProgram, String> {
    assemble_mapped(document, snippet, snippet_body, Origin::default())
}

fn assemble_mapped(
    document: &Document,
    snippet: &Snippet,
    body: &str,
    mut origin: Origin,
) -> Result<AssembledProgram, String> {
    let Some(name) = &snippet.harness_ref else {
        return Ok(assemble_implicit(body, origin));
    };
    let harness = document
        .harnesses
        .get(name)
        .ok_or_else(|| format!("internal: harness `{name}` not found"))?;
    let program = substitute_into_harness(harness, body, &mut origin);
    if harness.file.is_some() {
        assemble_file_backed(document, harness, program, origin)
    } else {
        Ok(assemble_implicit(&program, origin))
    }
}

fn assemble_file_backed(
    document: &Document,
    harness: &Harness,
    substituted: String,
    mut origin: Origin,
) -> Result<AssembledProgram, String> {
    let header = harness
        .file
        .as_ref()
        .ok_or_else(|| format!("internal: harness `{}` is not file-backed", harness.name))?;
    let mut files: BTreeMap<String, String> = document
        .files
        .iter()
        .map(|(path, file)| (path.clone(), file.body.clone()))
        .collect();
    if files.insert(header.path.clone(), substituted).is_some() {
        return Err(format!(
            "internal: file-backed harness `{}` collides with document file `{}`",
            harness.name, header.path
        ));
    }
    synthesize_missing_package_files(document, Some(header), &mut files);
    Ok(AssembledProgram {
        files: files
            .into_iter()
            .map(|(path, body)| {
                let mut file_origin = Origin::default();
                if path == header.path {
                    file_origin = std::mem::take(&mut origin);
                } else if let Some(file) = document.files.get(&path) {
                    file_origin.copy(0, file.body_offset as usize, body.len());
                }
                AssembledFile {
                    path,
                    body,
                    origin: file_origin,
                }
            })
            .collect(),
    })
}

fn assemble_implicit(program: &str, mut origin: Origin) -> AssembledProgram {
    let package_name = SCRATCH_PKG_NAME;
    let (package_body, module_body) = split_package_and_module(program);
    let mut package_origin = if package_body.is_empty() {
        Origin::default()
    } else {
        origin.clone()
    };
    let module_len = module_body.len();
    let module_file = if body_declares_module(&module_body) {
        module_body
    } else {
        format!("mod {package_name}/main;\n\n{module_body}")
    };
    origin.edit(0..package_body.len(), module_file.len() - module_len);
    let package_file = synthesize_package_file(package_name, &package_body, &mut package_origin);
    // Even a malformed header belongs to a module. Preserve the source
    // so the compiler can diagnose it instead of switching file kinds.
    let module_path = declared_module_file_path(&module_file)
        .unwrap_or_else(|| format!("{package_name}/main.kio"));
    let root_path = format!("{package_name}.kio");
    let mut files = vec![AssembledFile {
        path: format!("{package_name}.pkg.kio"),
        body: package_file,
        origin: package_origin,
    }];
    if module_path != root_path {
        files.push(AssembledFile {
            path: root_path,
            body: format!("mod {package_name};\n"),
            origin: Origin::default(),
        });
    }
    files.push(AssembledFile {
        path: module_path,
        body: module_file,
        origin,
    });
    AssembledProgram { files }
}

pub(super) fn declared_module_file_path(module_file: &str) -> Option<String> {
    super::document::infer_document_file_header(module_file, Span::new(0, 0))
        .ok()
        .filter(|header| header.kind == KioFileKind::Module)
        .map(|header| header.path)
}

fn synthesize_missing_package_files(
    document: &Document,
    harness_file: Option<&DocumentFileHeader>,
    files: &mut BTreeMap<String, String>,
) {
    let headers = document
        .files
        .values()
        .map(|file| &file.header)
        .chain(harness_file);
    let mut packages: Vec<&str> = headers
        .clone()
        .filter(|header| header.kind == KioFileKind::Package)
        .filter_map(|header| header.package_name.as_deref())
        .collect();
    if packages.is_empty() {
        // A signature names its package; module prefixes are only fallback
        // names for the one scratch package, not separate package boundaries.
        let package = headers
            .filter(|header| header.kind == KioFileKind::Signature)
            .find_map(|header| header.package_name.as_deref())
            .or_else(|| harness_file.and_then(|header| header.package_name.as_deref()))
            .or_else(|| {
                document.files.values().find_map(|file| {
                    file.header
                        .package_name
                        .as_deref()
                        .filter(|name| !files.contains_key(&format!("{name}.kio")))
                })
            })
            .unwrap_or(SCRATCH_PKG_NAME);
        files.insert(
            format!("{package}.pkg.kio"),
            synthesize_package_file(package, "", &mut Origin::default()),
        );
        packages.push(package);
    }
    for package in packages {
        let root_path = format!("{package}.kio");
        files
            .entry(root_path)
            .or_insert_with(|| format!("mod {package};\n"));
    }
}

pub(super) fn validation_body(snippet: &Snippet) -> String {
    if snippet.placeholders.is_empty() {
        return snippet.body.clone();
    }
    apply_placeholders(&snippet.body, &snippet.placeholders)
}

pub(super) fn apply_placeholders(source: &str, placeholders: &[SnippetPlaceholder]) -> String {
    let mut out = String::with_capacity(source.len());
    append_body(&mut out, source, placeholders, 0, &mut Origin::default());
    out
}

fn append_body(
    out: &mut String,
    source: &str,
    placeholders: &[SnippetPlaceholder],
    offset: usize,
    origin: &mut Origin,
) {
    let mut start = 0;
    if !placeholders.is_empty() {
        for (idx, _) in source.char_indices() {
            if idx < start {
                continue;
            }
            if let Some(p) = placeholders
                .iter()
                .find(|p| source[idx..].starts_with(&p.from))
            {
                origin.copy(out.len(), offset + start, idx - start);
                out.push_str(&source[start..idx]);
                start = idx + p.from.len();
                origin.placeholder(
                    out.len()..out.len() + p.to.len(),
                    offset + idx..offset + start,
                );
                out.push_str(&p.to);
            }
        }
    }
    origin.copy(out.len(), offset + start, source.len() - start);
    out.push_str(&source[start..]);
}

/// Substitute `snippet_body` into `harness_body` at the literal
/// position of `placeholder`. The snippet's own leading whitespace is
/// preserved verbatim.
fn substitute_into_harness(harness: &Harness, snippet_body: &str, origin: &mut Origin) -> String {
    let (before, after) = harness
        .body
        .split_once(&harness.placeholder)
        .expect("the document builder requires a harness marker");
    let offset = harness.body_offset as usize;
    origin.wrap(before.len());
    origin.copy(0, offset, before.len());
    origin.copy(
        before.len() + snippet_body.len(),
        offset + before.len() + harness.placeholder.len(),
        after.len(),
    );
    format!("{before}{snippet_body}{after}")
}

/// Split a program text into (package-file content, module-file body).
///
/// Convention: any leading `build { ... }` or `bridge { ... }`
/// package section moves to the package file. Everything from the
/// first non-package-section line onward becomes the module file.
fn split_package_and_module(program: &str) -> (String, String) {
    let mut package_chunks: Vec<&str> = Vec::new();
    let mut module_start_byte: usize = 0;
    let mut idx = 0usize;
    while idx < program.len() {
        let rest = &program[idx..];
        let line_len = rest.find('\n').map(|n| n + 1).unwrap_or(rest.len());
        let line = &rest[..line_len];
        let trimmed = line.trim();
        let is_passthrough = trimmed.is_empty() || trimmed.starts_with("//");
        let is_module_line = trimmed.starts_with("mod ");
        if is_module_line {
            module_start_byte = idx;
            break;
        }
        if is_package_section_start(trimmed) {
            let section_len = package_section_len(rest);
            package_chunks.push(&rest[..section_len]);
            idx += section_len;
            continue;
        }
        if is_passthrough && package_chunks.is_empty() {
            // Leading blank/comment prologue before any package section —
            // leave it in the module file so module-level comments
            // survive.
            module_start_byte = idx;
            break;
        }
        if is_passthrough {
            // Blank/comment line *between* package sections — keep with
            // the package file to preserve formatting.
            package_chunks.push(line);
            idx += line_len;
            continue;
        }
        // First non-package-section line that isn't a module header.
        module_start_byte = idx;
        break;
    }
    if module_start_byte == 0 && package_chunks.is_empty() {
        return (String::new(), program.to_owned());
    }
    if module_start_byte == 0 {
        module_start_byte = program.len();
    }
    let package_file: String = package_chunks.into_iter().collect();
    let module_body = program[module_start_byte..].to_owned();
    (package_file, module_body)
}

fn package_body_with_root_bridge(
    package_name: &str,
    package_body: &str,
    origin: &mut Origin,
) -> String {
    if package_file_has_bridge_glob(package_body, package_name) {
        return package_body.to_owned();
    }
    if package_body.trim().is_empty() {
        return format!("bridge {{\n  {package_name};\n}}\n");
    }
    package_file_with_inserted_glob(package_body, package_name, origin)
}

/// True if `source` begins with a `mod` header line once leading
/// blank lines and `//` line comments are skipped. A `variant=module`
/// snippet that opens with a `// filename.kio` provenance comment still
/// carries its own header — the same way the token-based `{file}` path
/// (which lexes comments away before reading the header keyword) treats
/// it. Without skipping the comment, such a snippet gets a synthetic
/// `mod …/main;` prepended and fails with a duplicate-`mod` error.
pub(super) fn body_declares_module(source: &str) -> bool {
    source
        .lines()
        .map(str::trim_start)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .is_some_and(|line| starts_keyword(line, "mod"))
}

fn synthesize_package_file(package_name: &str, package_body: &str, origin: &mut Origin) -> String {
    let body = package_body_with_root_bridge(package_name, package_body, origin);
    if body.trim().is_empty() {
        return format!("pkg {package_name};\n");
    }
    let header = format!("pkg {package_name};\n\n");
    origin.edit(0..0, header.len());
    format!("{header}{body}")
}

fn is_package_section_start(trimmed: &str) -> bool {
    starts_keyword(trimmed, "build") || starts_keyword(trimmed, "bridge")
}

fn starts_keyword(source: &str, keyword: &str) -> bool {
    let Some(rest) = source.strip_prefix(keyword) else {
        return false;
    };
    rest.chars().next().is_none_or(|ch| !is_ident_char(ch))
}

fn package_section_len(source: &str) -> usize {
    let mut depth = 0usize;
    let mut saw_open = false;
    let mut in_line_comment = false;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in source.char_indices() {
        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
                if saw_open && depth == 0 {
                    return idx + ch.len_utf8();
                }
            }
            continue;
        }
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            continue;
        }
        if ch == '/' && source[idx + ch.len_utf8()..].starts_with('/') {
            in_line_comment = true;
            continue;
        }
        match ch {
            '{' => {
                saw_open = true;
                depth += 1;
            }
            '}' if saw_open => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let rest = &source[idx + ch.len_utf8()..];
                    let newline_len = rest.find('\n').map(|n| n + 1).unwrap_or(rest.len());
                    return idx + ch.len_utf8() + newline_len;
                }
            }
            _ => {}
        }
    }
    source.len()
}

/// Package name the validator uses inside each per-snippet scratch
/// directory. Constant across snippets so authors can write
/// predictable package-local paths in their harnesses;
/// scratch-dir isolation prevents collisions across snippets.
const SCRATCH_PKG_NAME: &str = "kiodoc";

/// `Layout::collect` resolves target and documentation paths on disk. A
/// relative path can depend on the scratch directory's parent, even with
/// identical assembled files. A malformed manifest fails before this check.
fn requires_layout_check(file: &AssembledFile) -> bool {
    crate::file_kind::is_package_file(&file.path)
        && crate::package_collection::parse_package_manifest(Path::new(&file.path), &file.body)
            .is_ok_and(|manifest| {
                manifest
                    .package_file
                    .build
                    .is_some_and(|build| build.docs.is_some() || !build.targets.is_empty())
            })
}

/// Diagnostics use the current document even when a cached rejection
/// has to be reproduced.
pub(super) fn check_snippet_package<'a>(
    cache: &DocCache,
    source: &Path,
    text: &str,
    fence: Span,
    line: usize,
    expected: i32,
    files: impl Iterator<Item = &'a AssembledFile> + Clone,
) -> std::io::Result<(i32, Option<String>)> {
    // Either a success or an expected rejection can depend on that layout.
    let disabled = DocCache::disabled();
    let cache = if cache.is_enabled() && files.clone().any(requires_layout_check) {
        &disabled
    } else {
        cache
    };
    let key = cache.validation_key(
        "check-package",
        files
            .clone()
            .flat_map(|file| [file.path.as_str(), file.body.as_str()]),
    );
    if key
        .as_ref()
        .and_then(|key| cache.lookup(key))
        .is_some_and(|hit| hit.check_exit_code == expected)
    {
        return Ok((expected, None));
    }

    let scratch = create_scratch_dir(source, line)?;
    let checked: std::io::Result<_> = (|| {
        for file in files.clone() {
            write_assembled_file(&scratch, file)?;
        }
        let mut diagnostic = String::new();
        let exit = match crate::cmd::check::analyze_workspace_in_mode(
            &scratch,
            false,
            true,
            crate::unused_code::SourceWarningSelection::ALL,
        ) {
            Ok(typed) => {
                typed
                    .operational_warnings
                    .write_cache_diagnostics(&mut diagnostic, &Default::default());
                ExitCode::Success
            }
            Err(failure) => {
                let code = failure.primary_error().error.exit_code();
                if code.as_i32() != expected {
                    locations::render(
                        failure,
                        &scratch,
                        files,
                        source,
                        text,
                        fence,
                        &mut diagnostic,
                    );
                }
                code
            }
        };
        Ok((exit, diagnostic))
    })();
    let _ = fs::remove_dir_all(&scratch);
    let (exit, diagnostic) = checked?;
    let code = exit.as_i32();
    if let Some(key) = key
        && exit != ExitCode::Internal
    {
        cache.store(
            &key,
            &CachedResult {
                check_exit_code: code,
            },
        );
    }
    Ok((code, Some(diagnostic)))
}

fn write_assembled_file(scratch: &Path, file: &AssembledFile) -> std::io::Result<()> {
    let path = file.package_path(scratch);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = fs::File::create(path)?;
    f.write_all(file.body.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_backed_assembly_keeps_one_package_across_module_namespaces() {
        for (support, harness_header, expected_packages, expected_roots) in [
            (
                "mod utils/list_ops;",
                "mod app/main;",
                &["app"][..],
                &["app"][..],
            ),
            (
                "mod utils;",
                "mod consumer;",
                &["kiodoc"],
                &["kiodoc", "utils", "consumer"],
            ),
            (
                "mod utils/list_ops;",
                "mod consumer;",
                &["utils"],
                &["utils", "consumer"],
            ),
            ("sig app;", "mod consumer;", &["app"], &["app", "consumer"]),
            ("sig app;", "mod other/main;", &["app"], &["app"]),
            (
                "pkg app; bridge { app; }",
                "mod app/main;",
                &["app"],
                &["app"],
            ),
            ("pkg example;", "mod app/main;", &["example"], &["example"]),
            (
                "mod utils/list_ops;",
                "pkg example;",
                &["example"],
                &["example"],
            ),
            (
                "pkg first;",
                "pkg second;",
                &["first", "second"],
                &["first", "second"],
            ),
        ] {
            let source = format!(
                "<!--kio {{file}}\n{support}\n-->\n\n\
                 <!--kio {{harness=test file placeholder=\"__SNIPPET__\"}}\n\
                 {harness_header}\n__SNIPPET__\n-->\n"
            );
            let document = Document::build(
                Path::new("example.md"),
                &source,
                super::super::parse::scan(&source),
            )
            .unwrap();
            let harness = &document.harnesses["test"];
            let mut origin = Origin::default();
            let body = substitute_into_harness(harness, "", &mut origin);
            let assembled = assemble_file_backed(&document, harness, body, origin).unwrap();
            let packages: BTreeSet<_> = assembled
                .files
                .iter()
                .filter_map(|file| file.path.strip_suffix(".pkg.kio"))
                .collect();
            assert_eq!(
                packages,
                expected_packages.iter().copied().collect(),
                "{source}"
            );
            let roots: BTreeSet<_> = assembled
                .files
                .iter()
                .filter_map(|file| file.path.strip_suffix(".kio"))
                .filter(|path| !path.contains(['/', '.']))
                .collect();
            assert_eq!(roots, expected_roots.iter().copied().collect(), "{source}");
            if support.starts_with("pkg ") {
                let header = &document.files.values().next().unwrap().header;
                assert_eq!(
                    assembled
                        .files
                        .iter()
                        .find(|file| file.path == header.path)
                        .unwrap()
                        .body
                        .trim(),
                    support
                );
            }
        }
    }

    #[test]
    fn split_no_package_sections() {
        let (e, m) = split_package_and_module("mod x/main;\nlet x = 1;\n");
        assert!(e.is_empty());
        assert!(m.contains("mod x/main"));
    }

    #[test]
    fn split_package_sections_extracted() {
        // A leading `bridge { … }` package section moves to the package
        // file; the module body starts at the first `mod` line. (Host
        // items live in modules now, so `env` is no longer a package
        // section — see `is_package_section_start`.)
        let prog = "bridge {\n  x/main;\n}\n\nmod x/main;\nlet x = 1;\n";
        let (e, m) = split_package_and_module(prog);
        assert!(e.contains("bridge {"));
        assert!(e.contains("x/main;"));
        assert!(m.starts_with("mod x/main"));
        assert!(!m.contains("bridge {"));
    }

    #[test]
    fn substitute_into_harness_inserts_at_marker() {
        let source = "<!--kio {harness=demo placeholder=\"__INSERT_CODE_HERE__\"}\npkg x\n__INSERT_CODE_HERE__\nend\n-->\n";
        let document = Document::build(
            Path::new("example.md"),
            source,
            super::super::parse::scan(source),
        )
        .unwrap();
        let out = substitute_into_harness(
            &document.harnesses["demo"],
            "let x = 1",
            &mut Origin::default(),
        );
        assert!(out.contains("let x = 1"));
        assert!(out.contains("pkg x"));
        assert!(out.contains("end"));
    }

    #[test]
    fn aggregate_member_bodies_concatenates_in_order() {
        use crate::kiodoc::document::Snippet;
        let mk = |body: &str| Snippet {
            harness_ref: Some("m".to_owned()),
            ignored: false,
            check_exit_code: 0,
            expects_stdout: false,
            expects_stderr: false,
            run_exit_code: None,
            placeholders: Vec::new(),
            body: body.to_owned(),
            span: Span::new(0, 0),
            open_line: 1,
            body_offset: 0,
            stdout_fence: None,
            stderr_fence: None,
            variant: KioFileKind::Module,
        };
        let members = vec![mk("fn a() -> . { () }"), mk("fn b() -> . { () }")];
        let (out, _) = aggregate_member_bodies(&members);
        assert!(out.contains("fn a"));
        assert!(out.contains("fn b"));
        // Members joined with at least one newline so concatenated
        // top-level forms don't run together.
        let a_idx = out.find("fn a").unwrap();
        let b_idx = out.find("fn b").unwrap();
        assert!(a_idx < b_idx);
        assert!(out[a_idx..b_idx].contains('\n'));
    }

    #[test]
    fn aggregate_member_bodies_inserts_newline_when_missing() {
        use crate::kiodoc::document::Snippet;
        let mk = |body: &str| Snippet {
            harness_ref: Some("m".to_owned()),
            ignored: false,
            check_exit_code: 0,
            expects_stdout: false,
            expects_stderr: false,
            run_exit_code: None,
            placeholders: Vec::new(),
            body: body.to_owned(),
            span: Span::new(0, 0),
            open_line: 1,
            body_offset: 0,
            stdout_fence: None,
            stderr_fence: None,
            variant: KioFileKind::Module,
        };
        // Body does not end in a newline — aggregator must insert one
        // before the next member.
        let members = vec![mk("fn a() -> . { () }"), mk("fn b() -> . { () }")];
        let (out, _) = aggregate_member_bodies(&members);
        // The boundary between `fn a` and `fn b` must include a newline.
        let boundary = out.find("fn b").expect("second member should be present");
        let before = &out[..boundary];
        assert!(before.ends_with('\n'));
    }

    #[test]
    fn module_import_paths_use_complete_grammar_and_defer_bodies() {
        let source = "mod c; import helpers/a {op _ (=) _} import helpers/b {op_var [% %]} import helpers/c as c; import __intrinsics__; fn broken() -> . { let x = ; () }";
        crate::pass::parser::parse_module_file_lazy(source)
            .expect("valid complete import headers with a deferred function body");
        let body_error = crate::pass::parser::parse_module_file(source)
            .expect_err("the eager parser must reject the malformed function body");
        assert!(body_error.diagnostic().span.start as usize >= source.find("fn broken").unwrap());
        assert_eq!(
            module_import_paths(source),
            BTreeSet::from([
                "helpers/a".to_owned(),
                "helpers/b".to_owned(),
                "helpers/c".to_owned()
            ])
        );
    }

    #[test]
    fn inserted_bridge_glob_preserves_separators_and_comments() {
        for (body, expected) in [
            ("bridge {\n  pkg\n}\n", "bridge {\n  pkg;\n  support;\n}\n"),
            ("bridge {\n  pkg;\n}\n", "bridge {\n  pkg;\n  support;\n}\n"),
            (
                "bridge { pkg; pkg/nested }\n",
                "bridge { pkg; pkg/nested;\n  support;\n}\n",
            ),
            (
                "bridge { pkg // final glob }\n}\n",
                "bridge { pkg; // final glob }\n  support;\n}\n",
            ),
            (
                "bridge { pkg; // final glob }\n} // after block }\n",
                "bridge { pkg; // final glob }\n  support;\n} // after block }\n",
            ),
            (
                "bridge { // empty block }\n}\n",
                "bridge { // empty block }\n  support;\n}\n",
            ),
            ("bridge {}\n", "bridge {\n  support;\n}\n"),
            ("bridge {; pkg }\n", "bridge {; pkg;\n  support;\n}\n"),
            ("", "\n\nbridge {\n  support;\n}\n"),
        ] {
            for prefix in ["", "pkg pkg; ", "pkg pkg;\n"] {
                let source = format!("{prefix}{body}");
                let original =
                    crate::pass::parser::parse_package_file(&format!("pkg pkg;\n{body}"), None)
                        .unwrap();
                let output =
                    package_file_with_inserted_glob(&source, "support", &mut Origin::default());
                let expected = if body.is_empty() {
                    format!("{}{}", prefix.trim_end(), expected)
                } else {
                    format!("{prefix}{expected}")
                };
                assert_eq!(output, expected, "source: {source:?}");
                let parsed_source = if prefix.is_empty() {
                    format!("pkg pkg;\n{output}")
                } else {
                    output
                };
                let parsed = crate::pass::parser::parse_package_file(&parsed_source, None)
                    .unwrap_or_else(|error| panic!("{parsed_source:?}: {error:?}"));
                let mut expected_globs: Vec<_> = original
                    .bridge
                    .into_iter()
                    .flat_map(|bridge| bridge.globs.into_iter().map(|glob| glob.segments))
                    .collect();
                expected_globs.push(vec![crate::ast::BridgeGlobSegment::Literal(
                    "support".to_owned(),
                )]);
                let actual_globs: Vec<_> = parsed
                    .bridge
                    .unwrap()
                    .globs
                    .into_iter()
                    .map(|glob| glob.segments)
                    .collect();
                assert_eq!(actual_globs, expected_globs);
            }
        }
    }

    #[test]
    fn support_files_add_bridge_globs_to_package_files() {
        let assembled = AssembledProgram {
            files: vec![AssembledFile {
                origin: Origin::default(),
                path: "kiodoc.pkg.kio".to_owned(),
                body: "pkg kiodoc;\n\nbridge {\n  kiodoc;\n}\n".to_owned(),
            }],
        };
        let support_files = vec![AssembledFile {
            origin: Origin::default(),
            path: "show.kio".to_owned(),
            body: "mod show;\nhost type String role(str);\nhost fn print(s: String) -> .;\n"
                .to_owned(),
        }];

        let assembled = assembled_with_support_bridges(assembled, &support_files);
        let package_file = &assembled.files[0].body;
        assert!(package_file.contains("show;"), "got:\n{package_file}");
        assert!(
            crate::pass::parser::parse_package_file(package_file, None).is_ok(),
            "synthesized package file did not parse:\n{package_file}"
        );
    }

    #[test]
    fn support_files_add_empty_glob_bridge() {
        let assembled = AssembledProgram {
            files: vec![AssembledFile {
                origin: Origin::default(),
                path: "kiodoc.pkg.kio".to_owned(),
                body: "pkg kiodoc;\n\nbridge {\n  kiodoc;\n}\n".to_owned(),
            }],
        };
        let support_files = vec![AssembledFile {
            origin: Origin::default(),
            path: "match.kio".to_owned(),
            body: "mod match;\nfn id[A](x: A) -> A { x }\n".to_owned(),
        }];

        let assembled = assembled_with_support_bridges(assembled, &support_files);
        assert!(assembled.files[0].body.contains("match;"));
    }

    #[test]
    fn document_root_files_add_glob_bridges_to_package_files() {
        let assembled = AssembledProgram {
            files: vec![
                AssembledFile {
                    origin: Origin::default(),
                    path: "pkg.pkg.kio".to_owned(),
                    body: "pkg pkg;\n\nbridge {\n  pkg;\n}\n".to_owned(),
                },
                AssembledFile {
                    origin: Origin::default(),
                    path: "utils.kio".to_owned(),
                    body: "mod utils;
pub fn id[A](x: A) -> A { x }
"
                    .to_owned(),
                },
            ],
        };

        let assembled = assembled_with_support_bridges(assembled, &[]);
        assert!(assembled.files[0].body.contains("utils;"));
    }

    #[test]
    fn selects_transitive_package_support_files() {
        let assembled = AssembledProgram {
            files: vec![AssembledFile {
                origin: Origin::default(),
                path: "kiodoc/main.kio".to_owned(),
                body: "mod kiodoc/main;\nimport match {fn match}\n".to_owned(),
            }],
        };
        let support_files = vec![
            AssembledFile {
                origin: Origin::default(),
                path: "match.kio".to_owned(),
                body: "mod match;\nimport spine {fn fit}\n".to_owned(),
            },
            AssembledFile {
                origin: Origin::default(),
                path: "show.kio".to_owned(),
                body: "mod show;\n".to_owned(),
            },
            AssembledFile {
                origin: Origin::default(),
                path: "spine.kio".to_owned(),
                body: "mod spine;\n".to_owned(),
            },
        ];
        let selected =
            select_package_support_files(&assembled, &support_files, Span::new(0, 0)).unwrap();
        let paths: Vec<_> = selected.into_iter().map(|file| file.path).collect();
        assert_eq!(paths, vec!["match.kio".to_owned(), "spine.kio".to_owned()]);
    }

    #[test]
    fn assembled_root_files_shadow_package_support_files() {
        let assembled = AssembledProgram {
            files: vec![
                AssembledFile {
                    origin: Origin::default(),
                    path: "kiodoc/main.kio".to_owned(),
                    body: "mod kiodoc/main;\nimport utils/list_ops {fn fold}\n".to_owned(),
                },
                AssembledFile {
                    origin: Origin::default(),
                    path: "utils.kio".to_owned(),
                    body: "mod utils;\nimport helper {fn helper}\n".to_owned(),
                },
            ],
        };
        let support_files = vec![
            AssembledFile {
                origin: Origin::default(),
                path: "helper.kio".to_owned(),
                body: "mod helper;\n".to_owned(),
            },
            AssembledFile {
                origin: Origin::default(),
                path: "utils.kio".to_owned(),
                body: "mod utils;\nimport stale {fn stale}\n".to_owned(),
            },
            AssembledFile {
                origin: Origin::default(),
                path: "stale.kio".to_owned(),
                body: "mod stale;\n".to_owned(),
            },
        ];
        let selected =
            select_package_support_files(&assembled, &support_files, Span::new(0, 0)).unwrap();
        let paths: Vec<_> = selected.into_iter().map(|file| file.path).collect();
        assert_eq!(paths, vec!["helper.kio".to_owned()]);
    }

    #[test]
    fn selected_nested_modules_follow_each_exact_import_closure() {
        let assembled = AssembledProgram {
            files: vec![AssembledFile {
                origin: Origin::default(),
                path: "guide/main.kio".to_owned(),
                body: "mod guide/main; import helpers/a as a; import helpers/b as b;".to_owned(),
            }],
        };
        let support_files = [
            ("helpers/a.kio", "mod helpers/a; import left/item as item;"),
            ("helpers/b.kio", "mod helpers/b; import right/item as item;"),
            ("left/item.kio", "mod left/item;"),
            ("right/item.kio", "mod right/item;"),
            ("helpers/unselected.kio", "not a valid module"),
            ("unrelated.kio", "not a valid module"),
        ]
        .into_iter()
        .map(|(path, body)| AssembledFile {
            origin: Origin::default(),
            path: path.to_owned(),
            body: body.to_owned(),
        })
        .collect::<Vec<_>>();
        let selected =
            select_package_support_files(&assembled, &support_files, Span::new(0, 0)).unwrap();
        let paths: Vec<_> = selected.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "helpers/a.kio",
                "helpers/b.kio",
                "left/item.kio",
                "right/item.kio"
            ]
        );
    }

    #[test]
    fn nested_support_bridges_match_modules_not_path_prefixes() {
        for (existing, needs_exact) in [("helpers/a/b", true), ("helpers/**", false)] {
            let assembled = AssembledProgram {
                files: vec![AssembledFile {
                    origin: Origin::default(),
                    path: "pkg.pkg.kio".to_owned(),
                    body: format!("pkg pkg;\nbridge {{\n  {existing};\n}}\n"),
                }],
            };
            let support_files = vec![AssembledFile {
                origin: Origin::default(),
                path: "helpers/a.kio".to_owned(),
                body: "mod helpers/a;".to_owned(),
            }];
            let result = assembled_with_support_bridges(assembled, &support_files);
            let body = &result.files[0].body;
            assert_eq!(body.contains("  helpers/a;"), needs_exact, "{body}");
            assert!(!body.contains("  helpers;"), "{body}");
            let package = crate::pass::parser::parse_package_file(body, None).unwrap();
            assert!(
                package.bridge.unwrap().globs.iter().any(|glob| {
                    crate::pass::resolve::glob_matches(&glob.segments, "helpers/a")
                })
            );
        }
    }

    #[test]
    fn validation_body_applies_placeholders_without_cascading() {
        use crate::kiodoc::document::{Snippet, SnippetPlaceholder};
        let snippet = Snippet {
            harness_ref: None,
            ignored: false,
            check_exit_code: 0,
            expects_stdout: false,
            expects_stderr: false,
            run_exit_code: None,
            placeholders: vec![
                SnippetPlaceholder {
                    from: "...".to_owned(),
                    to: "???".to_owned(),
                },
                SnippetPlaceholder {
                    from: "???".to_owned(),
                    to: "fallback()".to_owned(),
                },
            ],
            body: "fn f() -> String { ... }\nfn g() -> String { ??? }\n".to_owned(),
            span: Span::new(0, 0),
            open_line: 1,
            body_offset: 0,
            stdout_fence: None,
            stderr_fence: None,
            variant: KioFileKind::Module,
        };
        let out = validation_body(&snippet);
        assert!(out.contains("fn f() -> String { ??? }"));
        assert!(out.contains("fn g() -> String { fallback() }"));
    }
}
