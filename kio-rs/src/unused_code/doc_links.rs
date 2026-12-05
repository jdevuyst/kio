//! Located documentation references supplement warnings after source reachability is known.

use crate::ast::{ImportItem, ImportKind, Module, OperatorGrammar};
use crate::doc_entry::{attached_comments, documented_items_module};
use crate::doc_markup::{parse, refs, source::DocSource};
use crate::pass::lexer::Token;
use crate::span::Span;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Paths in the package-check cache are relative to the package root.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DocumentationLink {
    #[serde(with = "crate::native_path")]
    pub path: PathBuf,
    pub span: Span,
    pub line: usize,
    pub column: usize,
}

/// The consumer's import and the provider's declaration can both have warnings.
/// Keep this evidence separate from edges that make package code reachable.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct LinkUse {
    pub import: Option<Span>,
    pub declaration: Option<(String, String)>,
    pub span: Span,
    pub line: usize,
    pub column: usize,
}

impl LinkUse {
    pub(super) fn location(&self, path: &Path) -> DocumentationLink {
        DocumentationLink {
            path: path.to_owned(),
            span: self.span,
            line: self.line,
            column: self.column,
        }
    }
}

pub(super) fn links(
    module: &Module,
    source: &str,
    tokens: &[Token],
    selection: super::SourceWarningSelection,
) -> Vec<LinkUse> {
    if !source.contains("[`") {
        return Vec::new();
    }
    let owners: HashMap<_, _> = attached_comments(module)
        .into_iter()
        .filter(|(_, doc)| doc.lines.iter().any(|line| line.contains("[`")))
        .map(|(owner, doc)| (doc.span.start, owner))
        .collect();
    if owners.is_empty() {
        return Vec::new();
    }
    let scope = refs::module_scope_from_surface(module);
    let module_name = module.path.segments.join("/");
    let entries = OnceCell::new();
    let mut locations = crate::diagnostic::LineColumnCursor::new(source);
    let mut links = Vec::new();
    for doc in DocSource::from_tokens(source, tokens, &[]) {
        let start = doc.raw_lines().next().expect("doc run has a line").start;
        let Some(&owner) = owners.get(&start) else {
            continue;
        };
        let overrides = refs::collect_ref_overrides(&doc.text);
        for link in refs::scan_refs(&parse::blank_fences(&doc.text)) {
            if overrides.contains(&link.name) {
                continue;
            }
            let target = refs::module_ref_target(&link.name, &scope);
            let targets = match target {
                Some(refs::ModuleRefTarget::Declaration) if selection.declarations() => {
                    let entries = entries.get_or_init(|| documented_items_module(module));
                    let mut matches = entries.iter().filter(|entry| {
                        refs::documented_entry_matches_reference(entry, &link.name)
                    });
                    let name = match matches.next() {
                        Some(entry)
                            if matches.next().is_none()
                                && entry.doc().is_none_or(|doc| doc.span.start != start) =>
                        {
                            entry.name()
                        }
                        Some(_) => continue,
                        None if owner != link.name => &link.name,
                        None => continue,
                    };
                    vec![(None, Some((module_name.clone(), name.to_owned())))]
                }
                Some(
                    kind @ (refs::ModuleRefTarget::Import
                    | refs::ModuleRefTarget::AliasRoot
                    | refs::ModuleRefTarget::Intrinsic),
                ) => import_targets(module, tokens, &link.name, kind, selection)
                    .into_iter()
                    .map(|(span, decl)| (Some(span), decl))
                    .collect(),
                _ => continue,
            };
            if targets.is_empty() {
                continue;
            }
            // An intra-doc link is one line, beginning with a bracket and backtick.
            let logical = link.offset as usize + 2;
            let source_start = doc
                .logical_to_source(logical)
                .expect("parsed doc link has a source position");
            let span = Span::new(source_start as u32, (source_start + link.name.len()) as u32);
            let (line, column) = locations.advance(span.start);
            links.extend(targets.into_iter().map(|(import, declaration)| LinkUse {
                import,
                declaration,
                span,
                line,
                column,
            }));
        }
    }
    links
}

type ImportedTarget = (Span, Option<(String, String)>);

fn import_targets(
    module: &Module,
    tokens: &[Token],
    term: &str,
    kind: refs::ModuleRefTarget,
    selection: super::SourceWarningSelection,
) -> Vec<ImportedTarget> {
    let builtin = match kind {
        refs::ModuleRefTarget::Intrinsic => Some(ImportKind::Intrinsics),
        refs::ModuleRefTarget::Import if crate::comptime::PUBLIC_COMPTIME_NAMES.contains(&term) => {
            Some(ImportKind::Comptime)
        }
        _ => None,
    };
    if let Some(builtin) = builtin {
        return module
            .imports
            .iter()
            .filter(|import| import.kind == builtin)
            .map(|import| (import.span, None))
            .collect();
    }
    let mut candidates = Vec::new();
    for import in &module.imports {
        match &import.kind {
            ImportKind::Qualified { path, alias } => {
                if term == alias {
                    candidates.push((import.span, None));
                } else if let Some((prefix, member)) = term.split_once('.')
                    && prefix == alias
                {
                    candidates.push((
                        import.span,
                        selection
                            .declarations()
                            .then(|| (path.segments.join("/"), member.to_owned())),
                    ));
                } else if term
                    .split_once('/')
                    .is_some_and(|(prefix, _)| prefix == alias)
                {
                    candidates.push((import.span, None));
                }
            }
            ImportKind::Selective { from, items } => {
                for item in items {
                    let source_name = match item {
                        ImportItem::Name { name, .. } if item.as_local_name() == Some(term) => {
                            name.clone()
                        }
                        ImportItem::OperatorPattern { grammar, alias, .. } => {
                            let local = alias.as_ref().map_or(grammar, |a| &a.local);
                            if local.render() != term
                                && !matches!(local, OperatorGrammar::Fixed { pattern, .. }
                                if refs::operator_pattern_token_name(pattern).as_deref() == Some(term))
                            {
                                continue;
                            }
                            grammar.render()
                        }
                        _ => continue,
                    };
                    if let Some(span) = super::import_item_syntax(tokens, item) {
                        candidates.push((
                            span,
                            selection
                                .declarations()
                                .then(|| (from.segments.join("/"), source_name)),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    // Shorthand operator tokens need not distinguish multiple full patterns.
    if candidates.len() > 1 {
        candidates.clear();
    }
    candidates
}
