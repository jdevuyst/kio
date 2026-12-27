//! Source diagnostics and edits for unused declarations and bindings.

mod doc_links;
mod reachability;
pub use doc_links::DocumentationLink;
pub(crate) use reachability::ModuleWarningFacts;
#[cfg(feature = "lsp")]
use reachability::finish_package_warnings;
use reachability::{ModuleWarnings, finish_package_warning_facts};

use crate::ast::{Import, ImportItem, ImportKind, Item, Module};
use crate::cmd::compilation_warnings::WarningPolicy;
use crate::codes::ProblemCode;
use crate::error::{Fix, FixEdit};
use crate::pass::lexer::{Token, TokenKind, Trivia};
use crate::span::Span;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum SourceWarningKind {
    LocalBinding,
    UnusedImport,
    UnusedPrivateDeclaration,
    UnusedScopedDeclaration,
}

impl SourceWarningKind {
    pub(crate) fn code(self) -> ProblemCode {
        match self {
            Self::LocalBinding => ProblemCode::UnusedBinding,
            Self::UnusedImport => ProblemCode::UnusedImport,
            Self::UnusedPrivateDeclaration => ProblemCode::UnusedPrivateDeclaration,
            Self::UnusedScopedDeclaration => ProblemCode::UnusedScopedDeclaration,
        }
    }
}

/// The source diagnostics a consumer needs from this analysis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SourceWarningSelection {
    kinds: u8,
    pub(crate) keep_fixes: bool,
}

impl SourceWarningSelection {
    pub(crate) const NONE: Self = Self {
        kinds: 0,
        keep_fixes: false,
    };
    pub(crate) const ALL: Self = Self {
        kinds: 0b1111,
        keep_fixes: false,
    };
    #[cfg(any(feature = "lsp", all(feature = "surface", not(target_arch = "wasm32"))))]
    pub(crate) const WITH_FIXES: Self = Self {
        keep_fixes: true,
        ..Self::ALL
    };

    pub(crate) fn partial_selections() -> impl Iterator<Item = Self> {
        (0..Self::ALL.bits()).map(|kinds| Self {
            kinds,
            ..Self::NONE
        })
    }

    pub(crate) fn for_policy(policy: &WarningPolicy) -> Self {
        let mut selection = Self::NONE;
        for kind in [
            SourceWarningKind::LocalBinding,
            SourceWarningKind::UnusedImport,
            SourceWarningKind::UnusedPrivateDeclaration,
            SourceWarningKind::UnusedScopedDeclaration,
        ] {
            if policy.visible(kind.code()) {
                selection.kinds |= 1 << kind as u8;
            }
        }
        selection
    }

    pub(crate) fn contains(self, kind: SourceWarningKind) -> bool {
        self.kinds & (1 << kind as u8) != 0
    }

    pub(crate) fn declarations(self) -> bool {
        self.contains(SourceWarningKind::UnusedPrivateDeclaration)
            || self.contains(SourceWarningKind::UnusedScopedDeclaration)
    }

    pub(crate) fn operators(self) -> bool {
        self.declarations() || self.contains(SourceWarningKind::UnusedImport)
    }

    pub(crate) fn bits(self) -> u8 {
        self.kinds
    }
}

#[derive(Debug, Clone)]
pub struct SourceWarning {
    pub documentation_link: Option<DocumentationLink>,
    pub kind: SourceWarningKind,
    /// A compact nominal can declare its type, constructor and projector at one span.
    pub declaration: Option<String>,
    pub file_path: PathBuf,
    pub span: crate::span::Span,
    pub message: String,
    pub fixes: Vec<Fix>,
}

/// A diagnostic from a successful package check. Paths are relative to the
/// checked package so cached diagnostics remain usable in another checkout.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PackageWarning {
    pub documentation_link: Option<DocumentationLink>,
    pub kind: SourceWarningKind,
    pub declaration: Option<String>,
    #[serde(with = "crate::native_path")]
    pub path: PathBuf,
    pub span: Span,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub hint: Option<String>,
    #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
    #[serde(skip)]
    pub(crate) fixes: Vec<Fix>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ModuleWarning {
    // Links are resolved across the package after module facts are loaded.
    #[serde(skip)]
    documentation_link: Option<DocumentationLink>,
    kind: SourceWarningKind,
    declaration: Option<String>,
    span: Span,
    message: String,
    hint: Option<String>,
    #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
    #[serde(skip)]
    fixes: Vec<Fix>,
}

impl ModuleWarning {
    fn from_source(warning: SourceWarning, _keep_fixes: bool) -> Self {
        Self {
            documentation_link: warning.documentation_link,
            kind: warning.kind,
            declaration: warning.declaration,
            span: warning.span,
            message: warning.message,
            hint: warning
                .fixes
                .iter()
                .find(|fix| fix.applicability == crate::error::Applicability::MachineApplicable)
                .map(|fix| fix.title.clone()),
            #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
            fixes: if _keep_fixes {
                warning.fixes
            } else {
                Vec::new()
            },
        }
    }
}

pub(crate) fn package_warnings<P: crate::ast::Phase>(
    facts: Vec<(PathBuf, ModuleWarningFacts)>,
    selection: SourceWarningSelection,
    parsed: &crate::package_collection::ParsedPackage,
    package: &crate::pass::resolve::Package<P>,
) -> Vec<PackageWarning> {
    finish_package_warning_facts(facts, selection, || {
        crate::pass::resolve::IdentityAliasNewtypeIndex::build_for_package(package)
    })
    .into_iter()
    .filter(|(_, warnings)| !warnings.is_empty())
    .flat_map(|(file, warnings)| {
        let path = file
            .strip_prefix(&parsed.root_dir)
            .expect("warning source belongs to the checked package root")
            .to_owned();
        // The reachability pass sorts each file's warnings by starting span.
        let mut locations = crate::diagnostic::LineColumnCursor::new(&parsed.sources[&file]);
        warnings.into_iter().map(move |warning| {
            let (line, column) = locations.advance(warning.span.start);
            PackageWarning {
                documentation_link: warning.documentation_link.map(|mut link| {
                    link.path = link
                        .path
                        .strip_prefix(&parsed.root_dir)
                        .expect("warning documentation belongs to the package")
                        .to_owned();
                    link
                }),
                kind: warning.kind,
                declaration: warning.declaration,
                path: path.clone(),
                span: warning.span,
                line,
                column,
                message: warning.message,
                hint: warning.hint.map(|title| match warning.kind {
                    SourceWarningKind::UnusedImport => {
                        "If you remove this import, update any documentation that uses it"
                            .to_owned()
                    }
                    SourceWarningKind::UnusedPrivateDeclaration
                    | SourceWarningKind::UnusedScopedDeclaration => {
                        "If you remove this declaration, update any documentation that uses it"
                            .to_owned()
                    }
                    SourceWarningKind::LocalBinding => title,
                }),
                #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
                fixes: warning.fixes,
            }
        })
    })
    .collect()
}

pub(crate) fn write_source_warnings(
    warnings: &[PackageWarning],
    output: &mut String,
    policy: &WarningPolicy,
) {
    use std::fmt::Write as _;
    for warning in warnings {
        let code = warning.kind.code();
        if !policy.visible(code) {
            continue;
        }
        writeln!(
            output,
            "{}:{}:{}: warning[{}]: {}",
            crate::path_display::DisplayPath(&warning.path),
            warning.line,
            warning.column,
            code.keyword(),
            warning.message
        )
        .expect("writing to a String succeeds");
        if let Some(link) = &warning.documentation_link {
            writeln!(
                output,
                "  note: documentation links here at {}:{}:{}",
                crate::path_display::DisplayPath(&link.path),
                link.line,
                link.column
            )
            .expect("writing to a String succeeds");
        }
        if let Some(hint) = &warning.hint {
            writeln!(output, "  help: {hint}").expect("writing to a String succeeds");
        }
    }
}

fn unused_local_warning(
    file: &std::path::Path,
    source: &str,
    local: &crate::tokens::SourceLocal,
    occupied: &mut HashSet<String>,
) -> SourceWarning {
    let name = &source[local.name_span.start as usize..local.name_span.end as usize];
    let mut replacement = format!("_{name}");
    while occupied.contains(&replacement) {
        replacement.push('_');
    }
    let title = if replacement.len() == name.len() + 1 {
        format!("Prefix `{name}` with `_`")
    } else {
        format!("Rename `{name}` to `{replacement}`")
    };
    occupied.insert(replacement.clone());
    let mut fixes = vec![Fix::machine_applicable(
        title,
        vec![FixEdit::new(local.name_span, replacement)],
    )];
    if let Some((whole, body)) = local.let_body
        && let Some(prefix) = source.get(whole.start as usize..body.start as usize)
        && !prefix.contains("//")
        && let Some(body) = source.get(body.start as usize..body.end as usize)
    {
        fixes.push(Fix::maybe_incorrect(
            format!("Remove unused `let {name}`"),
            vec![FixEdit::new(whole, body.to_owned())],
        ));
    }
    SourceWarning {
        documentation_link: None,
        kind: SourceWarningKind::LocalBinding,
        declaration: None,
        file_path: file.to_owned(),
        span: local.name_span,
        message: format!("unused binding `{name}`"),
        fixes,
    }
}

#[cfg(feature = "lsp")]
pub(crate) fn source_warnings(
    modules: &[(PathBuf, Module)],
    sources: &std::collections::HashMap<PathBuf, String>,
    operator_uses: &[crate::scope_walk::ResolvedOperatorUse],
    is_cancelled: impl Fn() -> bool,
) -> Option<Vec<SourceWarning>> {
    let mut by_module: HashMap<&str, Vec<_>> = HashMap::new();
    for usage in operator_uses {
        by_module
            .entry(&usage.source_module)
            .or_default()
            .push(usage);
    }
    let mut warnings = Vec::new();
    for (path, module) in modules {
        if is_cancelled() {
            return None;
        }
        let name = module.path.segments.join("/");
        let uses = by_module.get(name.as_str()).into_iter().flatten().copied();
        warnings.push(module_warnings(
            path,
            module,
            &sources[path],
            uses,
            SourceWarningSelection::WITH_FIXES,
            &is_cancelled,
        )?);
    }
    Some(finish_package_warnings(warnings, || {
        crate::pass::resolve::IdentityAliasNewtypeIndex::build_for_surface_modules(
            modules.iter().map(|(_, m)| m),
        )
    }))
}

#[cfg(all(test, feature = "surface"))]
thread_local! {
    pub(crate) static MODULE_WARNING_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn module_warnings<'a>(
    file_path: &std::path::Path,
    module: &Module,
    source: &str,
    operator_uses: impl Iterator<Item = &'a crate::scope_walk::ResolvedOperatorUse>,
    selection: SourceWarningSelection,
    is_cancelled: impl Fn() -> bool,
) -> Option<ModuleWarnings> {
    use crate::scope_walk::{CandidateOrigin, ResolvedOperatorOrigin, SourceBindingIndex};

    #[cfg(all(test, feature = "surface"))]
    MODULE_WARNING_WALKS.set(MODULE_WARNING_WALKS.get() + 1);
    let mut warnings = Vec::new();
    let tokens = crate::pass::lexer::lex(source).expect("checked source lexes successfully");
    let declarations = selection.declarations();
    let imports = selection.contains(SourceWarningKind::UnusedImport);
    let locals = selection.contains(SourceWarningKind::LocalBinding);
    let source_uses = crate::tokens::source_uses(&tokens, module);
    let mut used_locals = HashSet::new();
    let bindings = SourceBindingIndex::new(module, &source_uses.members);
    let mut facts = ModuleWarnings::new(file_path, module, &tokens, source, selection);
    let mut used_imports = HashSet::new();
    let mut mark_origin = |reference: &crate::tokens::SourceReference, origin| {
        let member = || source_uses.members.get(&reference.span).map(String::as_str);
        match origin {
            CandidateOrigin::Declaration(_) => {
                if declarations {
                    facts.reference(reference.span, None, &reference.path, member());
                }
            }
            CandidateOrigin::Import {
                provider,
                source,
                span,
            } => {
                if imports {
                    used_imports.insert(span);
                }
                if declarations {
                    facts.reference(reference.span, Some(&provider), &source, member());
                }
            }
            CandidateOrigin::QualifiedImport(import_span) => {
                if imports {
                    used_imports.insert(import_span);
                }
                if declarations
                    && let Some((_, name)) = reference.path.split_once('.')
                    && let Some(Import {
                        kind: ImportKind::Qualified { path, .. },
                        ..
                    }) = module.imports.iter().find(|i| i.span == import_span)
                {
                    facts.reference(
                        reference.span,
                        Some(&path.segments.join("/")),
                        name,
                        member(),
                    );
                }
            }
            CandidateOrigin::Builtin(name) if imports => {
                // Repeated compiler-block imports form one idempotent set.
                // Their resolver has no distinguished enabling occurrence.
                for import in &module.imports {
                    if matches!(
                        (&import.kind, name),
                        (ImportKind::Intrinsics, "__intrinsics__")
                            | (ImportKind::Comptime, "__comptime__")
                    ) {
                        used_imports.insert(import.span);
                    }
                }
            }
            CandidateOrigin::Local(binding) if locals => {
                used_locals.insert(binding);
            }
            CandidateOrigin::Builtin(_)
            | CandidateOrigin::Local(_)
            | CandidateOrigin::Placeholder(_)
            | CandidateOrigin::NumberedBinding(_) => {}
        }
    };
    for reference in source_uses.references {
        if is_cancelled() {
            return None;
        }
        if reference.declaration {
            continue;
        }
        if let Some(origin) = bindings.origin(&reference) {
            mark_origin(&reference, origin);
        }
    }
    if declarations {
        for member in source_uses.recursive_members {
            facts.recursive_calls(member);
        }
    }
    let mut reported = HashSet::new();
    let mut names_by_item = HashMap::new();
    if locals {
        for local in source_uses.locals {
            if !used_locals.contains(&local.binding_span) && reported.insert(local.name_span) {
                let item_index = module
                    .items
                    .partition_point(|item| item.span().end < local.name_span.start);
                let occupied = names_by_item.entry(item_index).or_insert_with(|| {
                    let item = module.items[item_index].span();
                    let start = tokens.partition_point(|t| t.span.start < item.start);
                    tokens[start..]
                        .iter()
                        .take_while(|t| t.span.start < item.end)
                        .filter_map(|t| match &t.kind {
                            TokenKind::Ident(name) if name.starts_with('_') => Some(name.clone()),
                            _ => None,
                        })
                        .collect()
                });
                warnings.push(unused_local_warning(file_path, source, &local, occupied));
            }
        }
    }
    for usage in operator_uses {
        match usage.origin {
            ResolvedOperatorOrigin::Local { declaration_span } => {
                if declarations {
                    facts.local_operator(usage.use_span, declaration_span);
                }
            }
            ResolvedOperatorOrigin::Import { import_span } => {
                if imports {
                    used_imports.insert(import_span);
                }
                if !declarations {
                    continue;
                }
                for import in &module.imports {
                    if let ImportKind::Selective { from, items } = &import.kind {
                        for item in items {
                            if let ImportItem::OperatorPattern {
                                grammar,
                                span,
                                alias,
                                ..
                            } = item
                                && (*span == import_span
                                    || alias.as_ref().is_some_and(|a| a.span == import_span))
                            {
                                facts.reference(
                                    usage.use_span,
                                    Some(&from.segments.join("/")),
                                    &grammar.render(),
                                    None,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    if !imports {
        facts.warnings = warnings;
        return Some(facts);
    }
    for import in &module.imports {
        let items: Vec<_> = match &import.kind {
            ImportKind::Selective { items, .. } => items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    (
                        Some(index),
                        import_item_syntax(&tokens, item).expect("checked import owns its syntax"),
                        match item {
                            ImportItem::Name { .. } => {
                                item.as_local_name_with_span()
                                    .expect("named import has a local name")
                                    .1
                            }

                            ImportItem::OperatorPattern { span, alias, .. } => {
                                alias.as_ref().map_or(*span, |alias| alias.span)
                            }
                        },
                    )
                })
                .collect(),
            _ => vec![(None, import.span, import.span)],
        };
        for (selection, span, identity) in items {
            if used_imports.contains(&identity) {
                continue;
            }
            let fixes = import_removal(source, &tokens, import, selection)
                .map(|edits| vec![Fix::machine_applicable("Remove unused import", edits)])
                .unwrap_or_default();
            warnings.push(SourceWarning {
                documentation_link: None,
                kind: SourceWarningKind::UnusedImport,
                declaration: None,
                file_path: file_path.to_owned(),
                span,
                message: "unused import".to_owned(),
                fixes,
            });
        }
    }
    facts.warnings = warnings;
    Some(facts)
}

pub(crate) struct DeclarationGraph {
    dependencies: Vec<Vec<usize>>,
    roots: Vec<usize>,
    has_surviving_reference: Vec<bool>,
}

impl DeclarationGraph {
    pub(crate) fn new(declarations: usize) -> Self {
        Self {
            dependencies: vec![Vec::new(); declarations],
            roots: Vec::new(),
            has_surviving_reference: vec![false; declarations],
        }
    }

    pub(crate) fn add_root(&mut self, declaration: usize) {
        assert!(declaration < self.dependencies.len());
        self.roots.push(declaration);
    }

    pub(crate) fn add_dependency(&mut self, owner: usize, target: usize) {
        assert!(target < self.dependencies.len());
        self.dependencies[owner].push(target);
        if owner != target {
            self.has_surviving_reference[target] = true;
        }
    }

    pub(crate) fn reachable(&self) -> Vec<bool> {
        let mut live = vec![false; self.dependencies.len()];
        let mut pending = self.roots.clone();
        while let Some(declaration) = pending.pop() {
            if std::mem::replace(&mut live[declaration], true) {
                continue;
            }
            pending.extend(self.dependencies[declaration].iter().copied());
        }
        live
    }

    pub(crate) fn has_surviving_reference(&self, declaration: usize) -> bool {
        self.has_surviving_reference[declaration]
    }
}

pub(crate) struct PrivateDeclaration<'a> {
    pub(crate) name: &'a str,
    pub(crate) name_span: Span,
    pub(crate) kind: &'static str,
    pub(crate) removals: Vec<FixEdit>,
}

pub(crate) fn private_declaration<'a>(
    source: &str,
    tokens: &[Token],
    item: &'a Item,
) -> Option<PrivateDeclaration<'a>> {
    let (name, name_span, kind, mut owned, doc) = match item {
        Item::FnDef(def) if !def.vis.is_pub() && !def.name.starts_with('_') => {
            let head = tokens.partition_point(|token| token.span.start < def.meta.span.start);
            let keyword = tokens.get(head)?;
            if !matches!(&keyword.kind, TokenKind::Ident(word) if word == "fn") {
                return None;
            }
            let name = tokens.get(head + 1)?;
            if !matches!(&name.kind, TokenKind::Ident(word) if word == &def.name) {
                return None;
            }
            let start = if def.purity.is_pure() {
                let modifier = tokens.get(head.checked_sub(1)?)?;
                if !matches!(&modifier.kind, TokenKind::Ident(word) if word == "pure") {
                    return None;
                }
                modifier.span.start
            } else {
                def.meta.span.start
            };
            (
                def.name.as_str(),
                name.span,
                "function",
                Span::new(start, def.meta.span.end),
                def.doc.as_ref(),
            )
        }
        Item::TypeAlias(def) if !def.vis.is_pub() && !def.name.starts_with('_') => (
            def.name.as_str(),
            def.name_span,
            "type",
            def.meta.span,
            def.doc.as_ref(),
        ),
        _ => return None,
    };
    if let Some(doc) = doc {
        owned.start = doc.span.start.min(owned.start);
    }
    let mut separator = None;
    let mut changes_doc_attachment = false;
    if matches!(item, Item::FnDef(_)) {
        let next = tokens.partition_point(|token| token.span.start < owned.end);
        if let Some(token) = tokens
            .get(next)
            .filter(|token| token.kind == TokenKind::Semicolon)
        {
            changes_doc_attachment = token
                .leading_trivia
                .iter()
                .any(|trivia| matches!(trivia, Trivia::DocCommentLine { .. }));
            if source
                .get(owned.end as usize..token.span.start as usize)?
                .chars()
                .all(char::is_whitespace)
            {
                owned.end = token.span.end;
            } else {
                separator = Some(FixEdit::new(token.span, ""));
            }
        }
    }
    let mut removals = vec![whole_declaration_removal(source, owned)?];
    removals.extend(separator);
    if changes_doc_attachment {
        removals.clear();
    }
    Some(PrivateDeclaration {
        name,
        name_span,
        kind,
        removals,
    })
}

pub(crate) fn import_removal(
    source: &str,
    tokens: &[Token],
    import: &Import,
    selection: Option<usize>,
) -> Option<Vec<FixEdit>> {
    let ImportKind::Selective { items, .. } = &import.kind else {
        return selection
            .is_none()
            .then(|| whole_declaration_removal(source, import.span))
            .flatten()
            .map(|edit| vec![edit]);
    };
    let selected = selection?;
    let item = items.get(selected)?;
    if items.len() == 1 {
        return Some(vec![whole_declaration_removal(source, import.span)?]);
    }
    let syntax = import_item_syntax(tokens, item)?;
    let item_source = source.get(syntax.start as usize..syntax.end as usize)?;
    if item_source.contains("//") || item_source.contains("/*") {
        return None;
    }
    let (first, after) = (
        tokens.partition_point(|token| token.span.start < syntax.start),
        tokens.partition_point(|token| token.span.start < syntax.end),
    );
    let separator = if selected + 1 < items.len() {
        tokens.get(after)?
    } else {
        tokens.get(first.checked_sub(1)?)?
    };
    if separator.kind != TokenKind::Semicolon {
        return None;
    }
    let (left, right) = if separator.span.start < syntax.start {
        (separator.span, syntax)
    } else {
        (syntax, separator.span)
    };
    // A comment between the item and its separator has its own source ownership.
    // Two token-range edits preserve it without moving a neighbouring comment.
    if source
        .get(left.end as usize..right.start as usize)?
        .chars()
        .all(char::is_whitespace)
    {
        Some(vec![FixEdit::new(Span::new(left.start, right.end), "")])
    } else {
        Some(vec![FixEdit::new(left, ""), FixEdit::new(right, "")])
    }
}

fn import_item_syntax(tokens: &[Token], item: &ImportItem) -> Option<Span> {
    match item {
        ImportItem::Name {
            span, alias, kind, ..
        } => {
            let index = tokens.partition_point(|token| token.span.start < span.start);
            let tag = tokens.get(index.checked_sub(1)?)?;
            let expected = match kind {
                crate::ast::ImportNameKind::Function => "fn",
                crate::ast::ImportNameKind::Type => "type",
                crate::ast::ImportNameKind::Literal => "lit",
                crate::ast::ImportNameKind::Macro => "macro",
            };
            if !matches!(&tag.kind, TokenKind::Ident(name) if name == expected) {
                return None;
            }
            Some(Span::new(
                tag.span.start,
                alias.as_ref().map_or(span.end, |alias| alias.span.end),
            ))
        }
        ImportItem::OperatorPattern { span, alias, .. } => {
            let end = alias.as_ref().map_or(span.end, |alias| alias.span.end);
            let after = tokens.partition_point(|token| token.span.start < end);
            let last = tokens.get(after.checked_sub(1)?)?;
            Some(Span::new(span.start, last.span.end))
        }
    }
}

fn whole_declaration_removal(source: &str, owned: Span) -> Option<FixEdit> {
    source.get(owned.start as usize..owned.end as usize)?;
    let line_start = source[..owned.start as usize]
        .rfind(['\r', '\n'])
        .map_or(0, |offset| offset + 1);
    let horizontal = |text: &str| text.bytes().all(|byte| matches!(byte, b' ' | b'\t'));
    if horizontal(&source[line_start..owned.start as usize]) {
        let tail = &source[owned.end as usize..];
        let tail_space = tail
            .bytes()
            .take_while(|byte| matches!(*byte, b' ' | b'\t'))
            .count();
        let after_space = &tail[tail_space..];
        let newline = if after_space.starts_with("\r\n") {
            2
        } else if after_space.starts_with(['\r', '\n']) {
            1
        } else {
            0
        };
        if newline > 0 || after_space.is_empty() {
            return Some(FixEdit::new(
                Span::new(line_start as u32, owned.end + (tail_space + newline) as u32),
                "",
            ));
        }
    }
    Some(FixEdit::new(owned, ""))
}

#[cfg(all(test, feature = "lsp"))]
mod tests {
    use super::*;
    use crate::pass::{lexer, parser};

    fn apply(source: &str, mut edits: Vec<FixEdit>) -> String {
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.start));
        let mut result = source.to_owned();
        for edit in edits {
            result.replace_range(
                edit.span.start as usize..edit.span.end as usize,
                &edit.replacement,
            );
        }
        result
    }

    fn remove_import_item(source: &str, selected: usize) -> String {
        let module = parser::parse(source).expect("valid source");
        let tokens = lexer::lex(source).expect("valid tokens");
        let edits = import_removal(source, &tokens, &module.imports[0], Some(selected))
            .expect("owned import removal");
        let result = apply(source, edits);
        parser::parse(&result).expect("removal preserves source grammar");
        result
    }

    #[test]
    fn dead_cycles_do_not_become_live_from_their_own_references() {
        let mut graph = DeclarationGraph::new(6);
        graph.add_root(0);
        graph.add_dependency(0, 1);
        graph.add_dependency(1, 2);
        graph.add_dependency(2, 1);
        graph.add_dependency(3, 4);
        graph.add_dependency(4, 3);
        graph.add_dependency(4, 5);
        assert_eq!(graph.reachable(), [true, true, true, false, false, false]);
        assert!(graph.has_surviving_reference(5));
        assert!(graph.has_surviving_reference(3));
        assert!(!graph.has_surviving_reference(0));
    }

    #[test]
    fn reachability_is_iterative_across_a_deep_dependency_chain() {
        let mut graph = DeclarationGraph::new(50_000);
        graph.add_root(0);
        for owner in 0..49_999 {
            graph.add_dependency(owner, owner + 1);
        }
        assert!(graph.reachable().into_iter().all(|live| live));
    }

    #[test]
    fn externally_visible_items_and_equiv_are_roots_but_scoped_items_need_a_use() {
        let source = "mod main; fn dead() { () } type Dead = .; pub fn exported() { () } pub(main) type Scoped = .; host type Host; host fn host_value() -> .; equiv witness { (); (); }";
        let module = parser::parse(source).unwrap();
        let facts = module_warnings(
            std::path::Path::new("main.kio"),
            &module,
            source,
            std::iter::empty(),
            SourceWarningSelection::WITH_FIXES,
            || false,
        )
        .unwrap();
        let messages: Vec<_> = finish_package_warnings(vec![facts], Default::default)
            .into_iter()
            .map(|w| w.message)
            .collect();
        assert_eq!(
            messages,
            [
                "private function `dead` is unused by package code",
                "private type `Dead` is unused by package code",
                "scoped-public type `Scoped` is unused by package code"
            ]
        );
    }

    #[test]
    fn nominal_import_removal_preserves_neighbour_comments() {
        let source =
            "mod main;\nimport lib {fn kept; // neighbour\n type Dead; // next\n fn other}\n";
        let result = remove_import_item(source, 1);
        assert_eq!(
            result,
            "mod main;\nimport lib {fn kept; // neighbour\n  // next\n fn other}\n"
        );
    }

    #[test]
    fn comments_between_selection_and_separator_are_preserved() {
        let source = "mod main;\nimport lib {fn dead // keep comment\n ; fn other}\n";
        assert_eq!(
            remove_import_item(source, 0),
            "mod main;\nimport lib { // keep comment\n  fn other}\n"
        );
    }

    #[test]
    fn selection_removal_withholds_fix_for_comment_inside_kind_and_name() {
        let source = "mod main; import lib {fn // keep\n dead; fn other}";
        let module = parser::parse(source).expect("valid source");
        let tokens = lexer::lex(source).expect("valid tokens");
        assert!(import_removal(source, &tokens, &module.imports[0], Some(0)).is_none());
    }

    #[test]
    fn first_last_and_nested_operator_selections_remove_only_their_syntax() {
        for (source, selected, expected) in [
            (
                "mod main; import lib {fn dead; fn kept}",
                0,
                "mod main; import lib { fn kept}",
            ),
            (
                "mod main; import lib {fn kept; fn dead}",
                1,
                "mod main; import lib {fn kept}",
            ),
            (
                "mod main; import lib {op ___ (=) _; fn kept}",
                0,
                "mod main; import lib { fn kept}",
            ),
            (
                "mod main; import lib {fn kept; op _ (=) ___}",
                1,
                "mod main; import lib {fn kept}",
            ),
            (
                "mod main; import lib {op_var []; fn kept}",
                0,
                "mod main; import lib { fn kept}",
            ),
            (
                "mod main; import lib {fn kept; op_var [**]}",
                1,
                "mod main; import lib {fn kept}",
            ),
        ] {
            assert_eq!(remove_import_item(source, selected), expected);
        }
    }

    #[test]
    fn only_selection_removes_the_statement_without_its_leading_comment() {
        let source = "mod main;\r\n// keep é\r\n\timport lib {type Dead}\r\nfn kept() { () }\r\n";
        assert_eq!(
            remove_import_item(source, 0),
            "mod main;\r\n// keep é\r\nfn kept() { () }\r\n"
        );
    }

    #[test]
    fn declaration_removal_keeps_unattached_comments_and_removes_pure_and_docs() {
        let source = "mod main;\n// keep\n\n/// owned\npure fn dead() { () }\nfn kept() { () }\n";
        let module = parser::parse(source).expect("valid source");
        let tokens = lexer::lex(source).expect("valid tokens");
        let declaration =
            private_declaration(source, &tokens, &module.items[0]).expect("private function");
        assert_eq!(declaration.name, "dead");
        assert_eq!(declaration.kind, "function");
        assert_eq!(
            &source[declaration.name_span.start as usize..declaration.name_span.end as usize],
            "dead"
        );
        let result = apply(source, declaration.removals);
        assert_eq!(result, "mod main;\n// keep\n\nfn kept() { () }\n");
        parser::parse(&result).expect("complete function removed");
    }

    #[test]
    fn suppressed_and_public_items_are_not_removal_candidates() {
        let source = "mod main; type _Ignored = .; fn _ignored() { () } pub type Visible = .; pub(main) fn scoped() { () } host type Host; host fn host_value() -> .;";
        let module = parser::parse(source).expect("valid source");
        let tokens = lexer::lex(source).expect("valid tokens");
        assert!(
            module
                .items
                .iter()
                .all(|item| private_declaration(source, &tokens, item).is_none())
        );
    }
    fn analyze_sources(sources: &[(&str, &str)]) -> crate::cmd::check::LspAnalysis {
        let dir = tempfile::tempdir().expect("temporary package");
        let mut bridge = String::from("pkg lint; bridge { ");
        for (name, source) in sources {
            let path = dir.path().join(format!("src/{name}.kio"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).expect("module");
            bridge.push_str(name);
            bridge.push_str("; ");
        }
        bridge.push('}');
        std::fs::write(dir.path().join("lint.pkg.kio"), bridge).expect("package");
        crate::cmd::check::analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &crate::package_collection::SourceOverlay::empty(),
        )
        .expect("clean full analysis")
    }

    fn new_warnings(analysis: &crate::cmd::check::LspAnalysis) -> Vec<(&str, &SourceWarning)> {
        analysis
            .warnings
            .iter()
            .filter(|warning| warning.kind != SourceWarningKind::LocalBinding)
            .map(|warning| {
                let source = &analysis.sources[&warning.file_path];
                (
                    &source[warning.span.start as usize..warning.span.end as usize],
                    warning,
                )
            })
            .collect()
    }

    #[test]
    fn removing_a_single_unused_binding_keeps_the_body_and_respects_comments() {
        for (binder, removable) in [
            ("unused", true),
            (".(unused)", true),
            (".(unused // keep this\n)", false),
        ] {
            let source = format!("mod main; pub fn run() {{ let {binder} = (); () }}");
            let analysis = analyze_sources(&[("main", &source)]);
            let [warning] = analysis.warnings.as_slice() else {
                panic!("expected one warning for {source}");
            };
            assert_eq!(warning.kind, SourceWarningKind::LocalBinding);
            assert_eq!(
                apply(&source, warning.fixes[0].edits.clone()),
                source.replace("unused", "_unused")
            );
            assert_eq!(
                warning.fixes.len(),
                if removable { 2 } else { 1 },
                "{source}"
            );
            if removable {
                let fixed = apply(&source, warning.fixes[1].edits.clone());
                assert_eq!(fixed, "mod main; pub fn run() { () }");
                assert!(analyze_sources(&[("main", &fixed)]).warnings.is_empty());
            }
        }
    }

    #[test]
    fn source_warning_graph_keeps_live_body_and_signature_dependencies() {
        let analysis = analyze_sources(&[
            (
                "provider",
                "mod provider; pub fn used() -> . { () } pub fn unused() -> . { () }",
            ),
            (
                "main",
                "mod main; import provider {fn used; fn unused} type Dead = .; type Live = .; type _Ignored = .; fn helper(_value: Live) -> . { used() } fn dead() -> . { () } fn _ignored() -> . { () } pub fn run() -> . { helper(()) }",
            ),
        ]);
        let mut names: Vec<_> = new_warnings(&analysis)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["Dead", "dead", "fn unused"]);
    }

    #[test]
    fn source_warning_graph_distinguishes_qualified_and_selective_type_bindings() {
        let analysis = analyze_sources(&[
            ("provider", "mod provider; pub type Foo = .;"),
            (
                "main",
                "mod main; import provider {type Foo} import provider as q; pub fn qualified(_value: q.Foo) -> . { () } pub fn parameter[Foo](_value: Foo) -> . { () }",
            ),
        ]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 1, "{:?}", analysis.warnings);
        assert_eq!(warnings[0].0, "type Foo");
        assert_eq!(warnings[0].1.kind, SourceWarningKind::UnusedImport);
    }

    #[test]
    fn source_warning_graph_withholds_removal_of_a_surviving_dead_dependency() {
        let source = "mod main; fn leaf() -> . { () } fn dead() -> . { leaf() }";
        let analysis = analyze_sources(&[("main", source)]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 2);
        let leaf = warnings.iter().find(|(name, _)| *name == "leaf").unwrap().1;
        let dead = warnings.iter().find(|(name, _)| *name == "dead").unwrap().1;
        assert!(
            leaf.fixes.is_empty(),
            "a surviving declaration still references leaf"
        );
        let repaired = apply(source, dead.fixes[0].edits.clone());
        let rechecked = analyze_sources(&[("main", &repaired)]);
        let remaining = new_warnings(&rechecked);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].0, "leaf");
        assert_eq!(remaining[0].1.fixes.len(), 1);
    }

    #[test]
    fn source_warning_graph_counts_written_type_alias_uses_only() {
        for (body, expected_dead) in [
            ("pub fn run() -> . { let _value = 1[Fallback]; () }", false),
            ("pub fn run() -> r.Number { 1 }", true),
            ("pub fn run() -> r.Number { 1[r.Number] }", true),
        ] {
            let main = format!("mod main; import roles as r; type Fallback = r.Number; {body}");
            let analysis = analyze_sources(&[
                ("roles", "mod roles; pub host type Number role(i32);"),
                ("main", &main),
            ]);
            let warnings = new_warnings(&analysis);
            assert_eq!(
                warnings.len(),
                usize::from(expected_dead),
                "{:?}",
                analysis.warnings
            );
            if expected_dead {
                assert_eq!(warnings[0].0, "Fallback");
            }
        }
    }

    #[test]
    fn source_warning_graph_tracks_operator_and_fold_callable_edges() {
        let analysis = analyze_sources(&[
            (
                "syntax",
                "mod syntax; pub fn combine(left: ., _right: .) -> . { left } pub op _ + _ { impl combine; }; pub op _ - _ { impl combine; };",
            ),
            (
                "main",
                "mod main; import syntax {op _ + _; op _ - _} \
                fn combine(left: ., _right: .) -> . { left } fn empty() -> . { () } \
                op _ * _ { impl combine; }; op_var [% %] { foldl combine empty; }; \
                pub fn fixed() -> . { (() + ()) * () } \
                pub fn folded() -> . { [% (), () %] }",
            ),
        ]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 1, "{:?}", analysis.warnings);
        assert_eq!(warnings[0].0, "op _ - _");
    }

    #[test]
    fn source_warning_graph_tracks_nominal_aliases_and_generated_members() {
        let analysis = analyze_sources(&[
            ("types", "mod types; pub type { Tag: .; Unused: .; };"),
            (
                "main",
                "mod main; import types {type Tag; type Unused} type Payload = .; type { Local: Payload; }; type Forwarded = Tag; pub fn run() -> . { let _ = Forwarded.mk(()); let _ = Local.mk(()); () }",
            ),
        ]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 1, "{:?}", analysis.warnings);
        assert_eq!(warnings[0].0, "type Unused");
    }

    #[test]
    fn type_parameters_hide_type_imports_but_leave_member_owners_visible() {
        let analysis = analyze_sources(&[
            (
                "types",
                "mod types; pub type { Apple: . { pub mk; pub get; }; Other: .; };",
            ),
            (
                "main",
                "mod main; import types {type Apple as Fruit; type Other}
                pub fn consume[Fruit]() { Fruit.get(Fruit.mk(())) }
                pub fn control[Other](x: Other) -> Other { x }",
            ),
        ]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 1, "{:?}", analysis.warnings);
        assert_eq!(warnings[0].0, "type Other");
    }

    #[test]
    fn scoped_syntax_and_macro_declarations_each_need_a_reachable_use() {
        let analysis = analyze_sources(&[("app", "
            mod app;
            import __comptime__;
            pub pure fn build(ct: __Comptime__, _input: __Checked_term__) -> __Checked_term__ { __term_unit__(ct) }
            pub(app) macro construct : . -> . { impl build; };
            pub fn combine(left: ., _right: .) -> . { left }
            pub fn empty() -> . { () }
            pub(app) op _ + _ { impl combine; };
            pub(app) op_var [% %] { foldl combine empty; };
            pub(app) lit marker = 1;
            pub fn use_fixed() -> . { () + () }
        ")]);
        let messages: Vec<_> = analysis
            .warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "scoped-public macro `construct` is unused by package code",
                "scoped-public operator `op_var [% %]` is unused by package code",
                "scoped-public lit `marker` is unused by package code",
            ]
        );
        assert_eq!(new_warnings(&analysis)[1].0, "op_var");
    }

    #[test]
    fn scoped_members_follow_aliases_and_independent_member_visibility() {
        let analysis = analyze_sources(&[
            (
                "app/detail",
                "mod app/detail; pub(app) type { Token: .; }; pub(app) type Name = Token; pub type { Other: . { pub get; pub(app) mk; }; };",
            ),
            (
                "app",
                "mod app; import app/detail as detail; pub fn run() -> . { let _ = detail.Name.mk(()); () }",
            ),
        ]);
        let messages: Vec<_> = analysis
            .warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "scoped-public projector `Token.get` is unused by package code",
                "scoped-public constructor `Other.mk` is unused by package code"
            ]
        );
    }

    #[test]
    fn source_warning_graph_tracks_recursive_groups_and_loop_drivers() {
        let analysis = analyze_sources(&[(
            "main",
            "mod main; host fn loop[S][R](step: S -> (S | R), state: S) -> R; fn driver[S][R](step: S -> (S | R), state: S) -> R { loop(step, state) } type Payload = .; rec { type { A: Payload & B { mk; get; }; }; type { B: A { mk; get; }; }; } rec(driver) fn repeat(value: A) -> A { recur repeat(value) } pub fn run() -> . { let _ = repeat; () }",
        )]);
        assert!(
            new_warnings(&analysis).is_empty(),
            "{:?}",
            analysis.warnings
        );
    }

    #[test]
    fn recursive_call_uses_the_group_member_even_when_a_parameter_has_its_name() {
        let source = "mod main;
host fn loop[S][R](step: S -> (S | R), initial: S) -> R;
fn finish() { () }
rec(loop) {
    pub fn start(next: .) { recur next() };
    fn next() { finish() }
}";
        let analysis = analyze_sources(&[("main", source)]);
        let [warning] = analysis.warnings.as_slice() else {
            panic!(
                "expected only the unused parameter: {:?}",
                analysis.warnings
            );
        };
        assert_eq!(warning.kind, SourceWarningKind::LocalBinding);
        assert_eq!(warning.span.start as usize, source.find("next:").unwrap());
    }

    #[test]
    fn source_warning_graph_tracks_macro_implementation_and_captures() {
        let analysis = analyze_sources(&[(
            "main",
            "mod main; import __comptime__; type Hidden = .; pure fn helper() -> . { () } pure fn build(ct: __Comptime__, _helper: __Checked_term__, _hidden: __Type__, _unit: __Checked_term__) -> __Checked_term__ { __term_unit__(ct) } macro expand : . -> . { captures (helper, Hidden); impl build; }; pub fn run() -> . { expand(()) }",
        )]);
        assert!(
            new_warnings(&analysis).is_empty(),
            "{:?}",
            analysis.warnings
        );
    }

    #[test]
    fn source_warning_graph_tracks_erased_literals_without_shadowed_import_uses() {
        for (body, unused) in [
            ("pub fn run() -> r.Number { marker[r.Number] }", false),
            ("pub fn run(marker: r.Number) -> r.Number { marker }", true),
        ] {
            let source =
                format!("mod main; import literals {{lit marker}} import roles as r; {body}");
            let analysis = analyze_sources(&[
                ("roles", "mod roles; pub host type Number role(i32);"),
                ("literals", "mod literals; pub lit marker = 1;"),
                ("main", &source),
            ]);
            let warnings = new_warnings(&analysis);
            assert_eq!(
                warnings.len(),
                usize::from(unused),
                "{:?}",
                analysis.warnings
            );
            if unused {
                assert_eq!(warnings[0].0, "lit marker");
            }
        }
    }

    #[test]
    fn source_warning_graph_treats_builtin_imports_as_exact_enablement_sets() {
        for (body, expected) in [
            (
                "pub fn run() -> . { () }",
                vec![
                    "import __intrinsics__;",
                    "import __intrinsics__;",
                    "import __comptime__;",
                ],
            ),
            (
                "pub fn run() -> . & . { __pair__[.][.]((), ()) }",
                vec!["import __comptime__;"],
            ),
            (
                "pub pure fn reflect(ct: __Comptime__) -> __Checked_term__ { __term_unit__(ct) }",
                vec!["import __intrinsics__;", "import __intrinsics__;"],
            ),
        ] {
            let source = format!(
                "mod main; import __intrinsics__; import __intrinsics__; import __comptime__; {body}"
            );
            let analysis = analyze_sources(&[("main", &source)]);
            let actual: Vec<_> = new_warnings(&analysis)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(actual, expected, "{:?}", analysis.warnings);
        }
    }

    #[test]
    fn source_warning_graph_keeps_equiv_host_and_scoped_public_dependencies_live() {
        let analysis = analyze_sources(&[(
            "main",
            "mod main; pub type Contract = .; host fn capability(value: Contract) -> Contract; pure fn law_helper() -> . { () } equiv law { law_helper(); (); } fn scoped_helper() -> . { () } pub(main) fn visible() -> . { scoped_helper() } pub fn caller() -> . { visible() } type Dead = .; type _Ignored = .;",
        )]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 1, "{:?}", analysis.warnings);
        assert_eq!(warnings[0].0, "Dead");
        assert_eq!(warnings[0].1.fixes.len(), 1);
    }

    #[test]
    fn docs_in_a_sibling_leave_unused_imports_and_scoped_declarations_visible() {
        let analysis = analyze_sources(&[
            ("app/detail", "mod app/detail; pub(app) fn helper() { () }"),
            (
                "app/main",
                "mod app/main; import app/detail {fn helper}\n/// See [`helper`].\npub fn run() { () }",
            ),
        ]);
        let kinds: Vec<_> = new_warnings(&analysis)
            .into_iter()
            .map(|(_, warning)| warning.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                SourceWarningKind::UnusedScopedDeclaration,
                SourceWarningKind::UnusedImport,
            ]
        );
    }

    #[test]
    fn private_removal_does_not_reattach_unowned_executable_documentation() {
        let source = "mod main; fn dead() -> . { () }\n/// ```kio {@}\n/// dead(); ()\n/// ```\n; pub fn live() -> . { () }";
        let parsed = parser::parse(source).unwrap();
        let live_doc = |module: &Module| {
            crate::doc_entry::documented_items_module(module)
                .iter()
                .find(|entry| entry.name() == "live")
                .unwrap()
                .doc()
                .is_some()
        };
        assert!(!live_doc(&parsed));
        let unsafe_edit = source
            .replace("fn dead() -> . { () }", "")
            .replace("; pub fn", " pub fn");
        assert!(live_doc(&parser::parse(&unsafe_edit).unwrap()));
        let analysis = analyze_sources(&[("main", source)]);
        let warnings = new_warnings(&analysis);
        assert_eq!(warnings.len(), 1, "{:?}", analysis.warnings);
        assert_eq!(warnings[0].0, "dead");
        assert!(
            warnings[0].1.fixes.is_empty(),
            "removal must not activate an unowned snippet"
        );
    }

    #[test]
    fn import_documentation_cannot_supply_a_clean_unused_warning_snapshot() {
        let source = "mod main;\n/// ```kio {@}\n/// unused(); ()\n/// ```\nimport provider {fn unused}\npub fn live() -> . { () }";
        let error = parser::parse(source).expect_err("documentation cannot attach to an import");
        assert!(
            error
                .diag()
                .1
                .contains("import` clauses are not documented")
        );
    }
}
