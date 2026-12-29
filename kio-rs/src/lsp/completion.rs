//! LSP `textDocument/completion` handler.
//!
//! Given a (URI, position) pair from the client, returns the set of
//! identifiers in lexical scope or full operator grammars from the explicitly
//! selected import provider in each declaration's selection namespace.  Each
//! `CompletionItem` carries:
//!
//! - `label` — the identifier or full tagged operator grammar.
//! - `kind` — `Function`, `Variable`, `Module`, or type-shaped item
//!   mapped from the binder class.
//! - `detail` — the binder's synthesized type or builtin signature,
//!   when available.
//! - `documentation` — rendered Kiodoc or builtin Markdown when
//!   available.
//!
//! ## Scope walk
//!
//! The position index records binders at *use* sites.  For completion
//! we need the inverse — "what names are in scope here?" — which the
//! position index alone does not answer. The ordinary parser supplies the
//! cursor and scope facts, including retained headers for incomplete input.
//! Shared [`crate::scope_walk`] projects them innermost-first, using the same
//! declaration identities and shadowing rules as REPL completion.
//!
//! ## Scope
//!
//! - Regular-module completion covers identifiers reachable from the
//!   cursor's lexical scope and imports.
//! - Package-file completion covers declarations valid in the current
//!   package-file context.
//! - Type-position completion combines syntactic context with the
//!   latest lexical scope.
//! - Import-list completion uses the selected provider's current declaration
//!   snapshot. Missing semantic data yields an incomplete list, while consumer
//!   syntax remains independent of provider state.
//! - Complete lists let the editor narrow the reachable set as the user types.

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionList, CompletionTextEdit, Documentation,
    Position, TextEdit, Uri,
};

use crate::ast::{Item, Module, Surface};
use crate::cmd::check::LspAnalysis;
use crate::lsp::docs::{builtin_completion, doc_comment_documentation};
use crate::lsp::positions::{LineIndex, LspPosition};
use crate::lsp::util::filename_from_uri;
use crate::pass::typecheck_core::write_type;
use crate::scope_walk::{
    Candidate as CompletionEntry, CandidateKind as EntryKind, CandidateOrigin,
};

mod block_calls;
mod doc_comments;
mod eligibility;
mod expected;
pub(crate) use block_calls::handle_signature_request as handle_block_signature_request;
#[cfg(feature = "repl-core")]
pub(crate) use eligibility::prompt_ufcs_rejections;
#[cfg(feature = "repl")]
pub(super) use eligibility::{known_input_width, known_non_product};

/// Types of checked prompt bindings keyed by their defining module and name.
pub(crate) type PromptValueTypes =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, crate::ast::Type>>;
#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod provider_tests;

/// Handle completion against explicitly supplied current source and analysis.
#[cfg(test)]
pub fn handle_completion(
    uri: &Uri,
    position: &Position,
    overlay_text: Option<&str>,
    analysis: Option<&LspAnalysis>,
) -> Option<CompletionList> {
    let source = overlay_text.or_else(|| {
        let path = crate::lsp::util::uri_to_canonical(uri)?;
        analysis?.sources.get(&path).map(String::as_str)
    })?;
    complete_source(
        uri,
        position,
        &LineIndex::new(source),
        CompletionSources {
            local: analysis,
            catalog: analysis,
            declarations: None,
            state: None,
        },
    )
    .map(|response| response.list)
}

pub(crate) struct CompletionResult {
    pub(crate) list: CompletionList,
    pub(crate) needs_local_metadata: bool,
}

impl CompletionResult {
    fn syntax(list: CompletionList) -> Self {
        Self {
            list,
            needs_local_metadata: false,
        }
    }
}

/// One request authenticates local typed facts separately from the current
/// declaration snapshots of explicitly selected providers.
pub(crate) fn handle_completion_request(
    uri: &Uri,
    position: &Position,
    workspace_root: Option<&std::path::Path>,
    state: &crate::lsp::state::ServerState,
    local: Option<&LspAnalysis>,
) -> Option<CompletionResult> {
    if matches!(
        crate::lsp::util::file_uri_path(uri),
        crate::lsp::util::FileUriPath::InvalidFile
    ) {
        return None;
    }
    let line_index = if let Some(document) = state.document(uri) {
        LineIndex::new(document.text())
    } else {
        match crate::lsp::util::file_uri_path(uri) {
            crate::lsp::util::FileUriPath::Path(path) => {
                LineIndex::new(&std::fs::read_to_string(path).ok()?)
            }
            crate::lsp::util::FileUriPath::InvalidFile => return None,
            crate::lsp::util::FileUriPath::NonFile => return None,
        }
    };
    let path = state.request_path(uri);
    let catalog = path
        .as_deref()
        .and_then(|path| state.analysis_for_file(path))
        .or_else(|| workspace_root.and_then(|root| state.analysis_for_package_root(root)));
    let mut result = complete_source(
        uri,
        position,
        &line_index,
        CompletionSources {
            local,
            catalog,
            declarations: state.declarations_for_file(path.as_deref(), workspace_root),
            state: Some(state),
        },
    )?;
    if !state.completion_snippets {
        for item in &mut result.list.items {
            if item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET) {
                item.insert_text = None;
                item.insert_text_format = None;
                if let Some(CompletionTextEdit::Edit(edit)) = &mut item.text_edit {
                    edit.new_text.clone_from(&item.label);
                }
            }
        }
    }
    Some(result)
}

struct CompletionSources<'a> {
    local: Option<&'a LspAnalysis>,
    catalog: Option<&'a LspAnalysis>,
    declarations: Option<&'a std::collections::BTreeMap<std::path::PathBuf, String>>,
    state: Option<&'a crate::lsp::state::ServerState>,
}

pub(super) fn current_provider_module(
    state: &crate::lsp::state::ServerState,
    file_path: &std::path::Path,
    workspace_root: Option<&std::path::Path>,
    name: &str,
) -> Option<Module<Surface>> {
    CompletionSources {
        local: None,
        catalog: None,
        declarations: state.declarations_for_file(Some(file_path), workspace_root),
        state: Some(state),
    }
    .provider_syntax(name)
}

#[cfg(test)]
thread_local! {
    static COMPLETION_PROVIDER_READS: std::cell::RefCell<Vec<String>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

impl<'a> CompletionSources<'a> {
    fn live_providers(&self) -> Option<&'a crate::lsp::state::ServerState> {
        self.state.filter(|state| !state.snapshot_providers)
    }

    fn provider(&self, name: &str) -> Option<(std::borrow::Cow<'a, str>, Module<Surface>)> {
        let path = self.provider_path(name)?;
        self.provider_at(path, name)
    }

    fn provider_at(
        &self,
        path: &std::path::Path,
        name: &str,
    ) -> Option<(std::borrow::Cow<'a, str>, Module<Surface>)> {
        let (source, original) = self.current_provider_source(path, name)?;
        let module = Self::parse_provider(path, name, &source)?;
        if let Some(original_path) = original {
            crate::package_collection::ModuleFileParserContext::from_module(
                &original_path,
                &module,
            )
            .ok()?;
        }
        Some((source, module))
    }

    fn provider_syntax(&self, name: &str) -> Option<Module<Surface>> {
        self.provider(name).map(|(_, module)| module)
    }

    fn provider_catalog(
        &self,
    ) -> Option<&'a std::collections::BTreeMap<std::path::PathBuf, String>> {
        if self.live_providers().is_some() {
            self.declarations
        } else {
            self.catalog.map(|catalog| &catalog.file_to_module)
        }
    }

    fn provider_path(&self, name: &str) -> Option<&'a std::path::Path> {
        #[cfg(test)]
        COMPLETION_PROVIDER_READS.with(|reads| reads.borrow_mut().push(name.to_owned()));
        let catalog = self.provider_catalog()?;
        let mut paths = catalog.iter().filter(|(_, module)| module.as_str() == name);
        let (path, _) = paths.next()?;
        if paths.next().is_some() {
            return None;
        }
        Some(path)
    }

    fn parse_provider(path: &std::path::Path, name: &str, source: &str) -> Option<Module<Surface>> {
        let parsed = crate::pass::parser::parse_module_file_lazy(source).ok()?;
        if parsed.module.path.segments.join("/") != name {
            return None;
        }
        crate::package_collection::ModuleFileParserContext::from_module(path, &parsed.module)
            .ok()?;
        // An invalid declaration namespace has no unique source owner for
        // presentation metadata, even when one of the duplicates is private.
        let entries = crate::doc_entry::documented_items_module(&parsed.module);
        let mut names = std::collections::HashSet::new();
        for entry in &entries {
            if !names.insert(entry.name().to_owned()) {
                return None;
            }
        }
        Some(parsed.module)
    }

    fn current_provider_source(
        &self,
        path: &std::path::Path,
        name: &str,
    ) -> Option<(std::borrow::Cow<'a, str>, Option<std::path::PathBuf>)> {
        if let Some(state) = self.live_providers() {
            let target = crate::package_collection::canonicalize_with_missing_suffix(path)?;
            let mut overlays = state
                .open_documents()
                .filter(|uri| crate::lsp::util::uri_to_canonical(uri).as_ref() == Some(&target));
            if let Some(uri) = overlays.next() {
                // A different package name for the same target is not
                // evidence for this module, nor can we prefer disk to it.
                if overlays.next().is_some() || state.request_path(uri).as_deref() != Some(path) {
                    return None;
                }
                let original = crate::lsp::util::uri_to_path(uri)?;
                return Some((
                    std::borrow::Cow::Borrowed(state.document(uri)?.text()),
                    Some(original),
                ));
            }
            return Some((
                std::borrow::Cow::Owned(std::fs::read_to_string(path).ok()?),
                None,
            ));
        }
        let analysis = self.catalog?;
        if analysis.file_to_module.get(path).map(String::as_str) != Some(name) {
            return None;
        }
        analysis
            .sources
            .get(path)
            .map(|source| (std::borrow::Cow::Borrowed(source.as_str()), None))
    }

    fn provider_names(&self) -> Option<(Vec<&'a str>, bool)> {
        let catalog = self.provider_catalog()?;
        let mut counts = std::collections::HashMap::new();
        for name in catalog.values() {
            *counts.entry(name.as_str()).or_insert(0usize) += 1;
        }
        let mut names = Vec::new();
        let mut incomplete = false;
        for (path, name) in catalog {
            if counts[name.as_str()] == 1 && self.provider_at(path, name).is_some() {
                names.push(name.as_str());
            } else {
                incomplete = true;
            }
        }
        Some((names, incomplete))
    }
}

fn complete_source(
    uri: &Uri,
    position: &Position,
    line_index: &LineIndex,
    sources: CompletionSources<'_>,
) -> Option<CompletionResult> {
    use crate::ast::KioFileKind;
    use crate::pass::parser::probe_tooling;
    let source = line_index.source();
    let byte_offset = line_index.position_to_offset(LspPosition {
        line: position.line,
        character: position.character,
    });
    let filename = filename_from_uri(uri);
    let kind = if crate::file_kind::is_package_file(&filename) {
        KioFileKind::Package
    } else if crate::file_kind::is_dep_file(&filename) {
        KioFileKind::Dependency
    } else if crate::file_kind::is_lock_file(&filename) {
        KioFileKind::Lock
    } else if crate::file_kind::is_sig_file(&filename) {
        KioFileKind::Signature
    } else {
        KioFileKind::Module
    };
    let probe = probe_tooling(source, Some(kind), Some(byte_offset), None);
    if let crate::lsp::util::FileUriPath::Path(path) = crate::lsp::util::file_uri_path(uri)
        && !probe.file_identity_matches(&path)
    {
        return None;
    }
    if let Some(suppression) = &probe.facts.suppression
        && source[suppression.span.start as usize..].starts_with("///")
    {
        return Some(doc_comments::complete(
            uri,
            line_index,
            byte_offset,
            kind,
            &probe,
            &sources,
        ));
    }
    let mut result = CompletionList {
        is_incomplete: probe.facts.cursor.is_none()
            && probe.facts.suppression.is_none()
            && (probe.lexical_error.is_some() || probe.parse_error.is_some()),
        items: Vec::new(),
    };
    if probe.facts.suppression.is_some() {
        return Some(CompletionResult::syntax(result));
    }
    let Some(cursor) = &probe.facts.cursor else {
        return Some(CompletionResult::syntax(result));
    };
    if matches!(
        cursor.slot,
        crate::pass::parser::CursorSlot::ImportProvider
            | crate::pass::parser::CursorSlot::ModulePath
    ) {
        let prefix = cursor
            .path
            .as_ref()
            .map(|path| {
                path.prefix
                    .iter()
                    .map(|part| part.as_str())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Some((names, incomplete)) = sources.provider_names() {
            result.is_incomplete |= incomplete;
            for name in names {
                let parts: Vec<_> = name.split('/').collect();
                if parts.len() > prefix.len() && parts[..prefix.len()] == prefix {
                    let label = parts[prefix.len()..].join("/");
                    result.items.push(CompletionItem {
                        label,
                        kind: Some(CompletionItemKind::MODULE),
                        ..Default::default()
                    });
                }
            }
        } else {
            result.is_incomplete = true;
        }
        if cursor.slot == crate::pass::parser::CursorSlot::ImportProvider && prefix.is_empty() {
            for module in [
                crate::builtin_docs::BuiltinModule::Intrinsics,
                crate::builtin_docs::BuiltinModule::Comptime,
            ] {
                result.items.push(CompletionItem {
                    label: module.name().to_owned(),
                    kind: Some(CompletionItemKind::MODULE),
                    ..Default::default()
                });
            }
        }
    }
    let scope_module = crate::scope_walk::tooling_module(&probe);
    let module = scope_module.as_deref();
    if cursor.import.is_some()
        && let Some(importer) = module
    {
        return Some(CompletionResult::syntax(import_list_candidates(
            line_index, cursor, importer, &sources,
        )));
    }
    if cursor.slot == crate::pass::parser::CursorSlot::BlockLabel {
        return Some(CompletionResult::syntax(block_calls::complete_labels(
            &probe, module, &sources, line_index,
        )));
    }
    let entries = crate::scope_walk::tooling_candidates(&probe);
    let needs_local_metadata = entries.iter().any(|entry| {
        matches!(
            entry.origin,
            CandidateOrigin::Local(_) | CandidateOrigin::Declaration(_)
        )
    });
    let mut metadata = CompletionMetadata::empty();
    let mut imported_modules = Vec::new();
    let import_kinds = module.map(eligibility::named_imports).unwrap_or_default();
    if let Some(module) = module {
        if let Some(local) = sources.local
            && let Some(typed) = CompletionMetadata::new(uri, source, &module.path, local)
        {
            metadata = typed;
        }
        imported_modules = metadata.add_imports(
            module,
            &entries,
            &import_kinds,
            &sources,
            &mut result.is_incomplete,
        );
    }
    let (qualified, incomplete) = if let Some(path) = &cursor.path
        && let Some(module) = module
        && crate::scope_walk::tooling_path_allowed(&probe, None)
    {
        crate::scope_walk::qualified_providers(module, &path.prefix, cursor.slot, |name| {
            sources.provider(name)
        })
    } else {
        Default::default()
    };
    result.is_incomplete |= incomplete;
    let mut modules: Vec<_> = qualified.values().map(|(_, m)| m).collect();
    modules.extend(
        imported_modules
            .iter()
            .filter(|m| !qualified.contains_key(&m.path.segments.join("/"))),
    );
    let load = |name: &str| sources.provider_syntax(name);
    let types = module
        .filter(|_| cursor.slot == crate::pass::parser::CursorSlot::Value)
        .map(|module| {
            let mut types = eligibility::CompletionTypes::new(
                &probe,
                module,
                &modules,
                &load,
                import_kinds,
                None,
            );
            types.refine_local_types(&metadata, &entries);
            types
        });
    let receiver = types.as_ref().and_then(eligibility::CompletionTypes::ufcs);
    let expectation = types
        .as_ref()
        .zip(module)
        .filter(|_| cursor.ufcs.is_none())
        .and_then(|(types, module)| expected::at_cursor(&probe, module, types));
    let eligible = |types: &eligibility::CompletionTypes,
                    ty: Option<&crate::ast::Type>,
                    slot: Option<&eligibility::TypeEvidence>| {
        if let Some(accepts) = &receiver {
            accepts(ty)
        } else {
            expectation
                .as_ref()
                .is_none_or(|goal| goal.accepts(types, ty, slot))
        }
    };
    if let Some(path) = &cursor.path
        && let Some(module) = module
        && crate::scope_walk::tooling_path_allowed(&probe, None)
    {
        result.items.extend(
            crate::scope_walk::qualified_candidates(module, &path.prefix, cursor.slot, &modules)
                .into_iter()
                .filter(|candidate| {
                    types.as_ref().is_none_or(|types| {
                        let owner = qualified.get(&candidate.owner).map_or(module, |(_, m)| m);
                        let ty = types.qualified_type(owner, candidate);
                        eligible(types, ty.as_ref(), None)
                    })
                })
                .map(|candidate| CompletionItem {
                    label: candidate.label,
                    kind: Some(to_lsp_kind(candidate.kind)),
                    detail: candidate.detail,
                    documentation: qualified
                        .get(&candidate.owner)
                        .map(|(source, _)| source.as_ref())
                        .or_else(|| {
                            (candidate.owner == module.path.segments.join("/")).then_some(source)
                        })
                        .and_then(|source| {
                            doc_comment_documentation(source, candidate.doc.as_ref())
                        }),
                    ..Default::default()
                }),
        );
    }
    let snippets = sources.state.is_none_or(|state| state.completion_snippets);
    result.items.extend(entries.into_iter().filter_map(|entry| {
        let value = types
            .as_ref()
            .and_then(|types| types.candidate_type(&entry));
        let ty = value.as_ref().map(|v| &v.ty);
        let macro_blocks = value.as_ref().and_then(|v| v.macro_blocks.as_deref());
        if let Some(written) = expectation
            .as_ref()
            .and_then(expected::ExpectedValue::written_block_labels)
            && value.is_some()
            && macro_blocks != Some(written)
        {
            return None;
        }
        let slot = expectation
            .as_ref()
            .and_then(|goal| goal.numbered_type(&entry));
        let is_macro = macro_blocks.is_some();
        let mut item = if let CandidateOrigin::Import { source, span, .. } = &entry.origin
            && let Some(item) = metadata.imports.get(span)
        {
            imported_completion(item.as_ref()?, source, &entry.label)
        } else {
            entry_to_lsp(entry, Some(source), module, Some(&metadata))
        };
        if is_macro
            && item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET)
            && (expectation
                .as_ref()
                .is_some_and(expected::ExpectedValue::has_application)
                || cursor.ufcs.as_ref().is_some_and(|call| {
                    call.arguments.is_some() || !call.type_arguments.is_empty()
                }))
        {
            item.insert_text = None;
            item.insert_text_format = None;
        }
        if let Some(types) = &types {
            let allowed = if is_macro && let Some(goal) = &expectation {
                if snippets && item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET)
                {
                    goal.accepts_block_snippet(&types.applied(ty, &[]))
                } else {
                    goal.has_application() && goal.accepts(types, ty, None)
                }
            } else {
                eligible(types, ty, slot)
            };
            if !allowed {
                return None;
            }
        }
        Some(item)
    }));
    result.items.extend(
        crate::scope_walk::tooling_comptime_literals(&probe, module)
            .iter()
            .map(|label| CompletionItem {
                label: (*label).to_owned(),
                kind: Some(CompletionItemKind::CONSTANT),
                detail: Some("compile-time literal".to_owned()),
                insert_text: Some(
                    match *label {
                        "__.t__" => "__.t__(${1:proof})",
                        "__.f__" => "__.f__(${1:proof})",
                        _ => "__\"${1}\"__(${2:proof})",
                    }
                    .to_owned(),
                ),
                insert_text_format: Some(lsp_types::InsertTextFormat::SNIPPET),
                ..Default::default()
            }),
    );
    result.items.extend(
        crate::scope_walk::tooling_keywords(&probe)
            .into_iter()
            .map(|keyword| CompletionItem {
                label: keyword.to_owned(),
                kind: Some(CompletionItemKind::KEYWORD),
                detail: crate::scope_walk::tooling_keyword_description(&probe, keyword),
                documentation: crate::scope_walk::tooling_keyword_field(&probe, keyword)
                    .and_then(|field| field.default_description())
                    .map(|default| Documentation::String(format!("Default: {default}"))),
                ..Default::default()
            }),
    );
    if let Some(field) = crate::scope_walk::tooling_config_value_field(&probe) {
        result
            .items
            .extend(field.value_choices().into_iter().map(|choice| {
                CompletionItem {
                    label: choice.clone(),
                    kind: Some(if field.named_choices.contains(&choice.as_str()) {
                        CompletionItemKind::ENUM_MEMBER
                    } else {
                        CompletionItemKind::VALUE
                    }),
                    detail: Some(field.value_description()),
                    documentation: field
                        .default_description()
                        .map(|default| Documentation::String(format!("Default: {default}"))),
                    ..Default::default()
                }
            }));
    }
    if let Some(module) = module {
        let grammars = crate::scope_walk::expression_operators(module, byte_offset);
        result.items.extend(
            crate::scope_walk::tooling_operators(&probe, &grammars)
                .into_iter()
                .map(|(label, grammar)| CompletionItem {
                    label,
                    kind: Some(CompletionItemKind::OPERATOR),
                    detail: Some(grammar),
                    ..Default::default()
                }),
        );
    }
    for item in &mut result.items {
        let (replacement, keyword_text, additional) =
            cursor.keyword_edit(probe.source, &item.label);
        if replacement.start < cursor.atom.replacement.start {
            item.filter_text = Some(format!(
                "{}{}",
                &probe.source[replacement.start as usize..cursor.atom.replacement.start as usize],
                item.label,
            ));
        }
        let range = line_index.to_range(replacement);
        item.text_edit = Some(CompletionTextEdit::Edit(TextEdit {
            range: lsp_types::Range::new(
                Position::new(range.start.line, range.start.character),
                Position::new(range.end.line, range.end.character),
            ),
            new_text: item.insert_text.clone().unwrap_or(keyword_text),
        }));
        if !additional.is_empty() {
            item.additional_text_edits
                .get_or_insert_with(Vec::new)
                .extend(additional.into_iter().map(|span| {
                    let range = line_index.to_range(span);
                    TextEdit {
                        range: lsp_types::Range::new(
                            Position::new(range.start.line, range.start.character),
                            Position::new(range.end.line, range.end.character),
                        ),
                        new_text: String::new(),
                    }
                }));
        }
    }
    result.items.sort_by(|a, b| a.label.cmp(&b.label));
    result.items.dedup_by(|a, b| a.label == b.label);
    Some(CompletionResult {
        list: result,
        needs_local_metadata,
    })
}

/// Occupied *local* destinations for one selector edit. Even a later sibling
/// or declaration in the same module can conflict. Expression scope and a
/// provider's other exports cannot change this set.
#[derive(Default)]
struct ImportBindings<'a> {
    names: std::collections::HashSet<String>,
    operators: std::collections::HashSet<crate::ast::OperatorDispatchKey>,
    name_alias: Option<&'a str>,
    operator_alias: Option<&'a crate::ast::OperatorGrammar>,
}

impl<'a> ImportBindings<'a> {
    fn new(module: &'a Module, cursor: &'a crate::pass::parser::CursorContext) -> Self {
        use crate::ast::ImportKind;
        let mut bindings = Self::default();
        let context = cursor.import.as_ref().expect("import cursor");
        bindings.operator_alias = context.rejected_rename.as_ref();
        let edited = cursor.atom.replacement;
        let mut selections = context.selected.as_slice();
        for import in &module.imports {
            match &import.kind {
                ImportKind::Qualified { alias, .. } => {
                    bindings.names.insert(alias.clone());
                }
                ImportKind::Selective { from, items } => {
                    if from.span == context.provider.span {
                        selections = items;
                    } else {
                        bindings.record(items, edited);
                    }
                }
                ImportKind::Intrinsics => bindings.names.extend(
                    crate::pass::resolve::PRIME_INTRINSICS
                        .iter()
                        .copied()
                        .map(String::from),
                ),
                ImportKind::Comptime => bindings.names.extend(
                    crate::comptime::PUBLIC_COMPTIME_NAMES
                        .iter()
                        .copied()
                        .map(String::from),
                ),
            }
        }
        // An unfinished import can leave just its completed prefix in the cursor.
        bindings.record(selections, edited);
        for entry in crate::doc_entry::documented_items_module(module) {
            if let Some(grammar) = Self::operator(&entry) {
                bindings.operators.insert(grammar.dispatch_key());
            } else {
                bindings.names.insert(entry.name().to_owned());
            }
        }
        bindings
    }

    fn record(&mut self, selections: &'a [crate::ast::ImportItem], edit: crate::span::Span) {
        use crate::ast::ImportItem;
        for item in selections {
            match item {
                ImportItem::Name { span, alias, .. } => {
                    if span.start < edit.end && edit.start < span.end {
                        self.name_alias = alias
                            .as_ref()
                            .filter(|a| edit.end <= a.span.start)
                            .map(|a| a.local.as_str());
                    } else {
                        self.names
                            .insert(item.as_local_name().expect("named import").to_owned());
                    }
                }
                ImportItem::OperatorPattern {
                    span,
                    grammar,
                    alias,
                    ..
                } => {
                    if span.start < edit.end && edit.start < span.end {
                        self.operator_alias = alias
                            .as_ref()
                            .filter(|a| edit.end <= a.span.start)
                            .map(|a| &a.local);
                    } else {
                        self.operators
                            .insert(alias.as_ref().map_or(grammar, |a| &a.local).dispatch_key());
                    }
                }
            }
        }
    }

    fn operator(entry: &crate::doc_entry::DocEntry<'_>) -> Option<crate::ast::OperatorGrammar> {
        use crate::ast::{OpBody, OperatorGrammar};
        use crate::doc_entry::DocEntry;
        match entry {
            DocEntry::Op(op, _) => {
                let OpBody::Normal { kind, pattern, .. } = &op.body;
                Some(OperatorGrammar::fixed(*kind, pattern))
            }
            DocEntry::VariadicOperator(op, _) => {
                Some(OperatorGrammar::variadic(&op.open, &op.spec))
            }
            _ => None,
        }
    }

    fn alias_taken(&self) -> bool {
        self.name_alias
            .is_some_and(|name| self.names.contains(name))
            || self
                .operator_alias
                .is_some_and(|alias| self.operators.contains(&alias.dispatch_key()))
    }

    fn accepts(&self, entry: &crate::doc_entry::DocEntry<'_>) -> bool {
        let Some(grammar) = Self::operator(entry) else {
            return self.name_alias.is_some() || !self.names.contains(entry.name());
        };
        match self.operator_alias {
            Some(alias) => grammar.validate_rename(alias).is_ok(),
            None => !self.operators.contains(&grammar.dispatch_key()),
        }
    }
}

fn import_list_candidates(
    line_index: &LineIndex,
    cursor: &crate::pass::parser::CursorContext,
    importer: &Module,
    sources: &CompletionSources<'_>,
) -> CompletionList {
    use crate::pass::parser::ImportSelectionKind;
    let context = cursor.import.as_ref().expect("import cursor");
    let mut result = CompletionList {
        is_incomplete: false,
        items: Vec::new(),
    };
    let range = line_index.to_range(cursor.atom.replacement);
    result
        .items
        .extend(cursor.keywords.iter().map(|keyword| CompletionItem {
            label: (*keyword).to_owned(),
            kind: Some(CompletionItemKind::KEYWORD),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range: lsp_types::Range::new(
                    Position::new(range.start.line, range.start.character),
                    Position::new(range.end.line, range.end.character),
                ),
                new_text: (*keyword).to_owned(),
            })),
            ..Default::default()
        }));
    let name = context.provider.segments.join("/");
    let Some((provider_source, provider)) = sources.provider(&name) else {
        result.is_incomplete = true;
        return result;
    };
    let bindings = ImportBindings::new(importer, cursor);
    if bindings.alias_taken() {
        return result;
    }
    let mut push = |entry: &crate::doc_entry::DocEntry<'_>, label: String, kind, selection| {
        let admitted = match context.kind {
            ImportSelectionKind::Any | ImportSelectionKind::Name => true,
            requested => requested == selection,
        };
        if !admitted || !bindings.accepts(entry) {
            return;
        }
        let tag = match selection {
            ImportSelectionKind::Function => "fn",
            ImportSelectionKind::Type => "type",
            ImportSelectionKind::Literal => "lit",
            ImportSelectionKind::Macro => "macro",
            ImportSelectionKind::FixedOperator => "op",
            ImportSelectionKind::MacroOperator => "op_macro",
            ImportSelectionKind::VariadicOperator => "op_var",
            _ => return,
        };
        let operator = matches!(
            selection,
            ImportSelectionKind::FixedOperator
                | ImportSelectionKind::MacroOperator
                | ImportSelectionKind::VariadicOperator
        );
        let label = if matches!(
            context.kind,
            ImportSelectionKind::Any | ImportSelectionKind::Name
        ) {
            if operator {
                label
            } else {
                format!("{tag} {label}")
            }
        } else if operator {
            label
                .strip_prefix(tag)
                .unwrap_or(&label)
                .trim_start()
                .to_owned()
        } else {
            label
        };
        result.items.push(CompletionItem {
            label: label.clone(),
            kind: Some(kind),
            detail: Some(entry.signature()),
            documentation: doc_comment_documentation(&provider_source, entry.doc()),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range: lsp_types::Range::new(
                    Position::new(range.start.line, range.start.character),
                    Position::new(range.end.line, range.end.character),
                ),
                new_text: label,
            })),
            ..Default::default()
        });
    };
    for entry in crate::doc_entry::documented_items_module(&provider) {
        use crate::doc_entry::DocEntry;
        if !crate::pass::resolve::is_visible(entry.visibility(), &importer.path) {
            continue;
        }
        let (kind, selection) = match &entry {
            DocEntry::Fn(_) | DocEntry::RecFn(_) | DocEntry::HostFn(_) => {
                (CompletionItemKind::FUNCTION, ImportSelectionKind::Function)
            }
            DocEntry::Macro(_) => (CompletionItemKind::FUNCTION, ImportSelectionKind::Macro),
            DocEntry::TypeAlias(..)
            | DocEntry::Newtype(..)
            | DocEntry::HostType(_)
            | DocEntry::Labels(..)
            | DocEntry::LabelNominal { .. } => {
                (CompletionItemKind::STRUCT, ImportSelectionKind::Type)
            }
            DocEntry::LiteralAlias(_) => {
                (CompletionItemKind::CONSTANT, ImportSelectionKind::Literal)
            }
            DocEntry::Op(op, _) => {
                let crate::ast::OpBody::Normal { kind, .. } = &op.body;
                (
                    CompletionItemKind::OPERATOR,
                    if *kind == crate::ast::FixedOperatorKind::Macro {
                        ImportSelectionKind::MacroOperator
                    } else {
                        ImportSelectionKind::FixedOperator
                    },
                )
            }
            DocEntry::VariadicOperator(..) => (
                CompletionItemKind::OPERATOR,
                ImportSelectionKind::VariadicOperator,
            ),
        };
        push(&entry, entry.name().to_owned(), kind, selection);
    }
    result.items.sort_by(|a, b| a.label.cmp(&b.label));
    result.items.dedup_by(|a, b| a.label == b.label);
    result
}

/// The LSP `CompletionItemKind` a scope-walk candidate kind renders as.
fn to_lsp_kind(kind: EntryKind) -> CompletionItemKind {
    match kind {
        EntryKind::Function => CompletionItemKind::FUNCTION,
        EntryKind::Variable => CompletionItemKind::VARIABLE,
        EntryKind::Constant => CompletionItemKind::CONSTANT,
        EntryKind::Type => CompletionItemKind::STRUCT,
        EntryKind::TypeParameter => CompletionItemKind::TYPE_PARAMETER,
        EntryKind::Module => CompletionItemKind::MODULE,
    }
}

/// Convert an intermediate `CompletionEntry` into an LSP
/// `CompletionItem`.  Looks up the type in the position index and
/// formats it as `detail`.
fn imported_completion(item: &CompletionItem, source: &str, local: &str) -> CompletionItem {
    let mut item = item.clone();
    if let Some(suffix) = item.label.strip_prefix(source) {
        item.label = format!("{local}{suffix}");
    }
    if let Some(text) = &item.insert_text
        && let Some(suffix) = text.strip_prefix(source)
    {
        item.insert_text = Some(format!("{local}{suffix}"));
    }
    item
}

fn entry_to_lsp(
    entry: CompletionEntry,
    source: Option<&str>,
    module: Option<&Module<Surface>>,
    metadata: Option<&CompletionMetadata<'_>>,
) -> CompletionItem {
    let mut detail = metadata.and_then(|metadata| metadata.type_detail(&entry));
    let mut documentation = module
        .zip(source)
        .and_then(|(module, source)| item_documentation(module, source, &entry));

    if matches!(entry.origin, CandidateOrigin::Builtin(_))
        && let Some((builtin_detail, builtin_doc)) = builtin_completion(&entry.label)
    {
        if detail.is_none() {
            detail = builtin_detail;
        }
        if documentation.is_none() {
            documentation = Some(builtin_doc);
        }
    }

    let mut item = CompletionItem {
        label: entry.label,
        kind: Some(to_lsp_kind(entry.kind)),
        detail,
        documentation,
        ..Default::default()
    };
    if let CandidateOrigin::Declaration(span) = entry.origin
        && let Some(module) = module
        && let Some(declaration) = module
            .items
            .iter()
            .find_map(|source_item| match source_item {
                Item::Macro(declaration, _)
                    if declaration.meta.span.start <= span.start
                        && span.end <= declaration.meta.span.end
                        && declaration.name == item.label =>
                {
                    Some(declaration)
                }
                _ => None,
            })
    {
        item.detail = Some(format!(
            "macro: {}",
            crate::pretty::pretty_type(&declaration.call_ty)
        ));
        block_calls::enrich(&mut item, declaration);
    }
    item
}

fn item_documentation(
    module: &Module<Surface>,
    source: &str,
    candidate: &CompletionEntry,
) -> Option<Documentation> {
    let CandidateOrigin::Declaration(span) = candidate.origin else {
        return None;
    };
    let label = candidate.label.as_str();
    for item in &module.items {
        if !(item.span().start <= span.start && span.end <= item.span().end) {
            continue;
        }
        match item {
            Item::FnDef(d) if d.name == label => {
                return doc_comment_documentation(source, d.doc.as_ref());
            }
            Item::RecGroup(group, _) => {
                if let Some(member) = group.members.iter().find(|member| member.name == label) {
                    return doc_comment_documentation(source, member.doc.as_ref());
                }
            }
            Item::TypeAlias(a) if a.name == label => {
                return doc_comment_documentation(source, a.doc.as_ref());
            }
            Item::LiteralAlias(l, _) if l.name == label => {
                return doc_comment_documentation(source, l.doc.as_ref());
            }
            Item::Newtype(n) if n.name == label => {
                return doc_comment_documentation(source, n.doc.as_ref());
            }
            Item::TypeRecGroup(_)
            | Item::Labels(_, _)
            | Item::Op(_, _)
            | Item::VariadicOperator(_, _) => {
                if let Some(entry) = crate::doc_entry::doc_entry_for_name(item, label) {
                    return doc_comment_documentation(source, entry.doc());
                }
            }
            Item::Macro(e, _) if e.name == label => {
                return doc_comment_documentation(source, e.doc.as_ref());
            }
            _ => {}
        }
    }
    None
}

struct DeclarationType<'a> {
    span: crate::span::Span,
    local: bool,
    ty: &'a crate::ast::Type<crate::ast::Lowered>,
    kind: Option<&'static str>,
}

/// The dispatcher authenticates the dependency snapshot before supplying
/// analysis. URI/source identity and declaration indexing are request-owned,
/// so candidate count never multiplies filesystem checks or occurrence scans.
struct CompletionMetadata<'a> {
    positions: Option<(&'a crate::pass::typecheck_full::PositionIndex, &'a str)>,
    declarations: std::collections::HashMap<&'a str, Vec<DeclarationType<'a>>>,
    // An unavailable provider leaves its lexical selection unconfirmed.
    // A present key with no item means a current provider ruled it out.
    imports: std::collections::HashMap<crate::span::Span, Option<CompletionItem>>,
}

impl<'a> CompletionMetadata<'a> {
    fn empty() -> Self {
        Self {
            positions: None,
            declarations: Default::default(),
            imports: Default::default(),
        }
    }

    fn new(
        uri: &Uri,
        source: &str,
        importer: &crate::ast::ModulePath,
        analysis: &'a LspAnalysis,
    ) -> Option<Self> {
        use crate::pass::typecheck_full::ResolvedBinder;
        let canonical = crate::lsp::util::analysis_path(uri, analysis)?;
        if analysis.sources.get(&canonical).map(String::as_str) != Some(source) {
            return None;
        }
        let module_path = analysis.file_to_module.get(&canonical)?;
        if importer.segments.join("/") != *module_path {
            return None;
        }
        let mut result = Self {
            positions: Some((&analysis.position_index, module_path)),
            declarations: Default::default(),
            imports: Default::default(),
        };
        let local_functions: std::collections::HashMap<_, _> = analysis
            .root_package_lowered
            .module(module_path)
            .into_iter()
            .flat_map(|entry| &entry.module.items)
            .filter_map(|item| match item {
                Item::FnDef(def) => Some((
                    def.name.as_str(),
                    if def.purity == crate::ast::Purity::Pure {
                        "pure fn"
                    } else {
                        "fn"
                    },
                )),
                _ => None,
            })
            .collect();
        for ((mp, span), binder) in analysis.position_index.declaration_binders_iter() {
            if mp != module_path {
                continue;
            }
            let Some(label) = binder_label(binder) else {
                continue;
            };
            let local = match binder {
                ResolvedBinder::Local { decl_span, .. }
                | ResolvedBinder::TypeParam { decl_span, .. } => {
                    if *decl_span != Some(*span) {
                        continue;
                    }
                    true
                }
                _ => false,
            };
            let Some(ty) = analysis.position_index.type_at(mp, *span) else {
                continue;
            };
            result
                .declarations
                .entry(label)
                .or_default()
                .push(DeclarationType {
                    span: *span,
                    local,
                    ty,
                    kind: match binder {
                        ResolvedBinder::Fn {
                            module_path: owner,
                            name,
                        } if owner == module_path => local_functions.get(name.as_str()).copied(),
                        ResolvedBinder::Fn { .. } => None,
                        _ => crate::lsp::hover::declaration_kind(analysis, binder),
                    },
                });
        }
        Some(result)
    }

    fn add_imports(
        &mut self,
        importer: &Module,
        candidates: &[CompletionEntry],
        written: &eligibility::ImportKinds,
        sources: &CompletionSources<'_>,
        incomplete: &mut bool,
    ) -> Vec<Module> {
        use crate::ast::ImportNameKind;
        use crate::doc_entry::DocEntry;
        let mut modules = Vec::new();
        let mut providers = std::collections::HashMap::<_, Vec<_>>::new();
        for candidate in candidates {
            if let CandidateOrigin::Import {
                provider,
                source,
                span,
            } = &candidate.origin
                && let Some(kind) = written.get(span)
            {
                providers
                    .entry(provider)
                    .or_default()
                    .push((*span, source, *kind));
            }
        }
        for (provider_name, requested) in providers {
            let Some((provider_source, provider)) = sources.provider(provider_name) else {
                *incomplete = true;
                continue;
            };
            let entries = crate::doc_entry::documented_items_module(&provider);
            let by_name: std::collections::HashMap<_, _> =
                entries.iter().map(|entry| (entry.name(), entry)).collect();
            for (span, name, written) in requested {
                let slot = self.imports.entry(span).or_default();
                let Some(&entry) = by_name.get(name.as_str()) else {
                    continue;
                };
                if !crate::pass::resolve::is_visible(entry.visibility(), &importer.path) {
                    continue;
                }
                if eligibility::declaration_kind(entry) != Some(written) {
                    continue;
                }
                let kind = match written {
                    ImportNameKind::Function | ImportNameKind::Macro => {
                        CompletionItemKind::FUNCTION
                    }
                    ImportNameKind::Literal => CompletionItemKind::CONSTANT,
                    ImportNameKind::Type => CompletionItemKind::STRUCT,
                };
                let mut item = CompletionItem {
                    label: entry.name().to_owned(),
                    kind: Some(kind),
                    detail: match entry {
                        DocEntry::Fn(def) => Some(crate::pretty::pretty_fn_signature(def)),
                        DocEntry::RecFn(def) => Some(crate::pretty::pretty_rec_fn_signature(def)),
                        DocEntry::TypeAlias(_, Some(_))
                        | DocEntry::Newtype(_, Some(_))
                        | DocEntry::Labels(..)
                        | DocEntry::LabelNominal { .. } => None,
                        DocEntry::Macro(declaration) => Some(format!(
                            "macro: {}",
                            crate::pretty::pretty_type(&declaration.call_ty)
                        )),
                        _ => Some(entry.signature()),
                    },
                    documentation: doc_comment_documentation(&provider_source, entry.doc()),
                    ..Default::default()
                };
                if let DocEntry::Macro(declaration) = entry {
                    block_calls::enrich(&mut item, declaration);
                }
                *slot = Some(item);
            }
            modules.push(provider);
        }
        modules
    }

    fn declaration_type(&self, candidate: &CompletionEntry) -> Option<&DeclarationType<'a>> {
        let (origin_span, local) = match candidate.origin {
            CandidateOrigin::Local(span) => (span, true),
            CandidateOrigin::Declaration(span) => (span, false),
            _ => return None,
        };
        let mut declarations = self
            .declarations
            .get(candidate.label.as_str())?
            .iter()
            .filter(|entry| {
                entry.local == local
                    && origin_span.start <= entry.span.start
                    && entry.span.end <= origin_span.end
            });
        let declaration = declarations.next()?;
        declarations.next().is_none().then_some(declaration)
    }

    fn type_detail(&self, candidate: &CompletionEntry) -> Option<String> {
        let declaration = self.declaration_type(candidate)?;
        let mut detail = String::new();
        let (index, module) = self.positions?;
        let ty = index.display_position_type(module, declaration.span, declaration.ty);
        write_type(&ty, &mut detail);
        Some(match declaration.kind {
            Some(kind) => format!("{kind}: {detail}"),
            None => detail,
        })
    }
}

#[cfg(test)]
fn type_detail_for(
    candidate: &CompletionEntry,
    uri: &Uri,
    source: &str,
    analysis: &LspAnalysis,
) -> Option<String> {
    let module = parse_module(source)?;
    CompletionMetadata::new(uri, source, &module.path, analysis)?.type_detail(candidate)
}

/// Extract the user-visible name from a `ResolvedBinder`, if any.
fn binder_label(binder: &crate::pass::typecheck_full::ResolvedBinder) -> Option<&str> {
    use crate::pass::typecheck_full::ResolvedBinder;
    match binder {
        ResolvedBinder::Local { name, .. } => Some(name),
        ResolvedBinder::Fn { name, .. } => Some(name),
        ResolvedBinder::HostEnvFn { name, .. } => Some(name),
        ResolvedBinder::TypeAlias { name, .. } | ResolvedBinder::HostType { name, .. } => {
            Some(name)
        }
        ResolvedBinder::Newtype { name, .. } => Some(name),
        ResolvedBinder::TypeParam { name, .. } => Some(name),
        ResolvedBinder::Intrinsic { name } => Some(name),
        // Qualified aliases, member paths — no single short name.
        ResolvedBinder::QualifiedImport { alias } => Some(alias),
        ResolvedBinder::NewtypeMember { .. }
        | ResolvedBinder::BlockLabel { .. }
        | ResolvedBinder::QualifiedImportMember { .. } => None,
    }
}

#[cfg(test)]
fn parse_module(source: &str) -> Option<Module<Surface>> {
    crate::pass::parser::parse_module_file(source)
        .map(|module_file| module_file.module)
        .ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn ufcs_filters_the_selected_public_domain_in_current_incomplete_source() {
        let headers = "mod m; host type A; host type B; type Alias = A; host fn take_a(x: Alias) -> B; host fn take_b(x: B) -> A; host fn first(x: A, y: B) -> A; host fn last(x: B, y: A) -> A; fn identity[T](x: T) -> T { x } host fn on_a(f: A -> A) -> A; host fn on_b(f: B -> B) -> B; fn same[T](left: T, right: T) -> T { left } ";
        let cases: &[(&str, &str, &[&str], &[&str])] = &[
            (
                "x.>",
                "x.>",
                &["take_a", "first", "identity", "callback", "alias"],
                &["take_b", "last", "x", "other"],
            ),
            (
                "x.>>",
                "x.>>",
                &["take_a", "last", "identity", "callback"],
                &["take_b", "first", "x"],
            ),
            (
                "x.>fizz(other)",
                "x.>fi",
                &["first"],
                &["last", "take_a", "take_b"],
            ),
            (
                "x.>>lazz(other)",
                "x.>>la",
                &["last"],
                &["first", "take_a", "take_b"],
            ),
            (
                "x.>take_a.>",
                "take_a.>",
                &["take_b", "last"],
                &["take_a", "first"],
            ),
            ("identity(x).>", "identity(x).>", &["take_a"], &["take_b"]),
            ("x.>identity.>", "x.>identity.>", &["take_a"], &["take_b"]),
            ("via_identity.>", "via_identity.>", &["take_a"], &["take_b"]),
            (
                ".(p) { p }.>",
                ".(p) { p }.>",
                &["on_a", "on_b"],
                &["take_a", "take_b"],
            ),
            (".(p: A) { p }.>", ".(p: A) { p }.>", &["on_a"], &["on_b"]),
            ("x.>sazz(other)", "x.>sa", &[], &["same"]),
            ("x.>sazz(x)", "x.>sa", &["same"], &[]),
            ("x.>idzz[B]", "x.>id", &[], &["identity", "take_a"]),
            ("x.>fizz(x)", "x.>fi", &[], &["first"]),
            (
                "prepared.>",
                "prepared.>",
                &["take_b", "last"],
                &["take_a", "first"],
            ),
            (
                "mystery.>",
                "mystery.>",
                &["take_a", "take_b", "x", "other"],
                &[],
            ),
        ];
        for (body, marker, accepted, rejected) in cases {
            let source = format!(
                "{headers}fn demo(x: A, other: B, callback: A -> B) {{ let alias = callback; let prepared = take_a(x); let via_identity = identity(x); let _ = {body}; () }}"
            );
            let items = complete_at_marker(&source, marker);
            for &name in *accepted {
                assert!(
                    items.iter().any(|i| i.label == name),
                    "{body} missing {name}"
                );
            }
            for &name in *rejected {
                assert!(
                    !items.iter().any(|i| i.label == name),
                    "{body} wrongly offered {name}"
                );
            }
        }
    }

    #[test]
    fn block_snippet_uses_an_editable_prefix_region_and_ordered_descriptors() {
        let source = "mod app; macro choose : (. & (. -> .)) -> . { block product; block thunk fallback; impl implementation } fn run() { cho }";
        let items = complete_at_marker(source, "{ cho");
        let item = items.iter().find(|item| item.label == "choose").unwrap();
        assert_eq!(
            item.insert_text_format,
            Some(lsp_types::InsertTextFormat::SNIPPET)
        );
        assert_eq!(
            item.insert_text.as_deref(),
            Some("choose${1} { ${2} } fallback { ${3} }$0")
        );
        let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
            panic!("edit");
        };
        assert_eq!(Some(edit.new_text.as_str()), item.insert_text.as_deref());
        assert!(
            item.detail
                .as_ref()
                .unwrap()
                .contains("block thunk fallback")
        );
        let shadowed = source.replace("fn run()", "fn run(choose: .)");
        let items = complete_at_marker(&shadowed, "{ cho");
        let local = items.iter().find(|item| item.label == "choose").unwrap();
        assert!(local.insert_text_format.is_none());
        assert!(
            !local
                .detail
                .as_deref()
                .is_some_and(|detail| detail.contains("block "))
        );
        assert!(!items.iter().any(|item| item.label == "choose"
            && item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET)));
    }

    #[test]
    fn block_snippet_defaults_to_no_prefix_and_edits_a_whole_argument_list() {
        let source = "mod app; macro record : . -> . { block product; impl implementation } fn run() { rec }";
        let items = complete_at_marker(source, "{ rec");
        let snippet = items
            .iter()
            .find(|item| item.label == "record")
            .unwrap()
            .insert_text
            .as_ref()
            .unwrap();
        for (prefix_list, stages, values) in [("", 0, 0), ("()", 1, 0), ("(left, right)", 1, 2)] {
            let insertion = snippet
                .replace("${1}", prefix_list)
                .replace("${2}", "()")
                .replace("$0", "");
            let applied = source.replace("{ rec }", &format!("{{ {insertion} }}"));
            let parsed = crate::pass::parser::parse(&applied).unwrap();
            let Item::FnDef(function) = parsed.items.last().unwrap() else {
                panic!("function");
            };
            let crate::ast::Expr::BlockCall { prefix, .. } = &function.body else {
                panic!("block call: {insertion}");
            };
            assert_eq!(prefix.len(), stages, "{insertion}");
            assert_eq!(
                prefix.iter().map(|stage| stage.args.len()).sum::<usize>(),
                values,
                "{insertion}"
            );
        }
    }

    fn import_list_completions(
        source: &str,
        byte_offset: u32,
        _module: Option<&Module<Surface>>,
        analysis: Option<&LspAnalysis>,
    ) -> Option<CompletionList> {
        let probe = crate::pass::parser::probe_tooling(
            source,
            Some(crate::ast::KioFileKind::Module),
            Some(byte_offset),
            None,
        );
        let cursor = probe.facts.cursor.as_ref()?;
        cursor.import.as_ref()?;
        Some(import_list_candidates(
            &LineIndex::new(source),
            cursor,
            crate::scope_walk::tooling_module(&probe)?.as_ref(),
            &CompletionSources {
                local: analysis,
                catalog: analysis,
                declarations: None,
                state: None,
            },
        ))
    }

    fn import_list_context(
        source: &str,
        offset: u32,
        _module: Option<&Module<Surface>>,
    ) -> Option<crate::pass::parser::CursorContext> {
        let probe = crate::pass::parser::probe_tooling(
            source,
            Some(crate::ast::KioFileKind::Module),
            Some(offset),
            None,
        );
        let cursor = probe.facts.cursor?;
        cursor.import.as_ref()?;
        Some(cursor)
    }

    use super::*;
    use crate::lsp::util::{test_file_path, test_file_uri};
    use std::str::FromStr;

    fn make_pos(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    fn labels(items: &[CompletionItem]) -> Vec<&str> {
        let mut v: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        v.sort();
        v
    }

    // Helper: collect entries from a source string at a given position,
    // without analysis (no type detail).
    fn complete_at(source: &str, line: u32, character: u32) -> Vec<CompletionItem> {
        let uri = lsp_types::Uri::from_str("untitled:///test.kio").unwrap();
        complete_at_uri(&uri, source, line, character)
    }

    fn complete_at_uri(uri: &Uri, source: &str, line: u32, character: u32) -> Vec<CompletionItem> {
        let pos = make_pos(line, character);
        let list = handle_completion(uri, &pos, Some(source), None);
        list.map(|l| l.items).unwrap_or_default()
    }

    fn complete_at_marker(source: &str, marker: &str) -> Vec<CompletionItem> {
        let offset = source.find(marker).expect("marker in source") + marker.len();
        let pos = LineIndex::new(source).to_position(offset as u32);
        complete_at(source, pos.line, pos.character)
    }

    #[test]
    fn comptime_literal_completion_tracks_current_import_and_expression_context() {
        let with_import = "mod m; import __comptime__; fn f(ct: T) { __ }";
        let items = complete_at_marker(with_import, "{ __");
        for (label, insertion) in [
            ("__.t__", "__.t__(${1:proof})"),
            ("__.f__", "__.f__(${1:proof})"),
            ("__\"\"__", "__\"${1}\"__(${2:proof})"),
        ] {
            let item = items
                .iter()
                .find(|item| item.label == label)
                .unwrap_or_else(|| panic!("missing {label}: {items:?}"));
            assert_eq!(
                item.insert_text_format,
                Some(lsp_types::InsertTextFormat::SNIPPET)
            );
            let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
                panic!("completion edit")
            };
            assert_eq!(edit.new_text, insertion);
            assert_eq!(edit.range.start.character + 2, edit.range.end.character);
        }
        let uri = lsp_types::Uri::from_str("untitled:///test.kio").unwrap();
        let mut state = crate::lsp::state::ServerState::new();
        state.completion_snippets = false;
        state.open(uri.clone(), with_import.to_owned(), 1);
        let offset = with_import.find("{ __").unwrap() + "{ __".len();
        let position = LineIndex::new(with_import).to_position(offset as u32);
        let plain = handle_completion_request(
            &uri,
            &make_pos(position.line, position.character),
            None,
            &state,
            None,
        )
        .unwrap();
        let item = plain
            .list
            .items
            .iter()
            .find(|item| item.label == "__.t__")
            .unwrap();
        assert!(item.insert_text_format.is_none());
        let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
            panic!("plain completion edit")
        };
        assert_eq!(edit.new_text, "__.t__");
        let argument = "mod m; import __comptime__; fn f(ct: T) { target(__) }";
        assert!(
            complete_at_marker(argument, "target(__")
                .iter()
                .any(|item| item.label == "__.t__")
        );
        for source in [
            "mod m; fn f(ct: T) { __ }",
            "mod m; import __comptime__; fn f(ct: __) { () }",
            "mod m; import __comptime__; fn f(ct: T) { value.__ }",
            "mod m; import __comptime__; fn f(ct: T) { // __\n () }",
        ] {
            let items = complete_at_marker(
                source,
                if source.contains("value.__") {
                    "value.__"
                } else if source.contains("// __") {
                    "// __"
                } else if source.contains("ct: __") {
                    "ct: __"
                } else {
                    "{ __"
                },
            );
            assert!(
                items.iter().all(|item| item.label != "__.t__"),
                "{source}: {items:?}"
            );
        }
    }

    #[test]
    fn exact_scope_shadowing_does_not_borrow_declaration_documentation() {
        let source = "mod pkg/main;\n/// Outer documentation.\nfn value() -> . { () }\nfn consumer(value: .) -> . { value }";
        let items = complete_at_marker(source, "{ value");
        let local = items.iter().find(|item| item.label == "value").unwrap();
        assert_eq!(local.kind, Some(CompletionItemKind::VARIABLE));
        assert!(local.documentation.is_none(), "{local:?}");
    }

    #[test]
    fn completion_metadata_preserves_selected_provider_kinds() {
        let source = "mod pkg/main; import provider {macro expand; lit answer} fn f() -> . { () }";
        let provider = "mod provider; /// Expansion docs.\npub macro expand : . -> . { impl expand_body } pub lit answer = 1;";
        let uri = test_file_uri("/pkg/main.kio");
        let path = crate::lsp::util::uri_to_canonical(&uri).unwrap();
        let provider_path = test_file_path("/provider.kio");
        let mut analysis = operator_catalog(source);
        analysis.file_to_module = std::collections::BTreeMap::from([
            (path.clone(), "pkg/main".into()),
            (provider_path.clone(), "provider".into()),
        ]);
        analysis.sources = std::collections::HashMap::from([
            (path, source.into()),
            (provider_path, provider.into()),
        ]);
        let pos = LineIndex::new(source).to_position((source.find("{ ()").unwrap() + 2) as u32);
        let result = handle_completion(
            &uri,
            &Position {
                line: pos.line,
                character: pos.character,
            },
            Some(source),
            Some(&analysis),
        )
        .unwrap();
        let macro_def = result
            .items
            .iter()
            .find(|item| item.label == "expand")
            .expect("selected provider macro insertion");
        assert_eq!(macro_def.kind, Some(CompletionItemKind::FUNCTION));
        assert!(format!("{:?}", macro_def.documentation).contains("Expansion docs."));
        assert_eq!(
            result
                .items
                .iter()
                .find(|item| item.label == "answer")
                .unwrap()
                .kind,
            Some(CompletionItemKind::CONSTANT)
        );
    }

    #[test]
    fn completion_metadata_does_not_substitute_a_use_site_type() {
        use crate::ast::{Lowered, Meta, Type};
        use crate::pass::typecheck_full::ResolvedBinder;
        use crate::span::Span;
        let source = "mod pkg/main; fn f(value: .) -> . { value }";
        let module = crate::pass::parser::parse(source).unwrap();
        let candidate = crate::scope_walk::in_scope_candidates(&module, (source.len() - 2) as u32)
            .into_iter()
            .find(|candidate| candidate.label == "value")
            .unwrap();
        let CandidateOrigin::Local(decl_span) = candidate.origin else {
            panic!("local")
        };
        let uri = test_file_uri("/completion-use-site.kio");
        let path = crate::lsp::util::uri_to_canonical(&uri).unwrap();
        let mut analysis = operator_catalog(source);
        analysis.file_to_module =
            std::collections::BTreeMap::from([(path.clone(), "pkg/main".into())]);
        analysis.sources = std::collections::HashMap::from([(path, source.into())]);
        let start = source.rfind("value").unwrap() as u32;
        let occurrence = Span::new(start, start + 5);
        analysis
            .position_index
            .record_local_decl("pkg/main", "value", decl_span);
        analysis.position_index.record_binder(
            "pkg/main",
            occurrence,
            ResolvedBinder::Local {
                name: "value".into(),
                decl_span: Some(decl_span),
            },
        );
        analysis.position_index.record_type(
            "pkg/main",
            occurrence,
            Type::<Lowered>::Unit {
                meta: Meta::new(occurrence),
            },
        );
        assert!(
            type_detail_for(&candidate, &uri, source, &analysis).is_none(),
            "an adapted use is not the bound declaration type"
        );
    }

    #[test]
    fn exact_scope_details_require_current_exact_declaration() {
        use crate::ast::{Lowered, Meta, Type};
        use crate::span::Span;
        let source =
            "mod pkg/main; fn before(value: .) -> . { value } fn after(value: .) -> . { value }";
        let module = crate::pass::parser::parse(source).unwrap();
        let candidate = crate::scope_walk::in_scope_candidates(&module, (source.len() - 2) as u32)
            .into_iter()
            .find(|candidate| candidate.label == "value")
            .unwrap();
        let CandidateOrigin::Local(local_span) = candidate.origin else {
            panic!("local origin")
        };
        let uri = test_file_uri("/completion-identity.kio");
        let path = crate::lsp::util::uri_to_canonical(&uri).unwrap();
        let mut analysis = operator_catalog(source);
        analysis.file_to_module =
            std::collections::BTreeMap::from([(path.clone(), "pkg/main".to_owned())]);
        analysis.sources = std::collections::HashMap::from([(path.clone(), source.to_owned())]);
        let other_start = source.find("value").unwrap() as u32;
        let other_span = Span::new(other_start, other_start + 5);
        let ty = Type::<Lowered>::Unit {
            meta: Meta::new(Span::new(0, 0)),
        };
        analysis
            .position_index
            .record_local_decl("pkg/main", "value", other_span);
        analysis
            .position_index
            .record_type("pkg/main", other_span, ty.clone());
        assert!(type_detail_for(&candidate, &uri, source, &analysis).is_none());
        analysis
            .position_index
            .record_local_decl("pkg/main", "value", local_span);
        analysis
            .position_index
            .record_type("pkg/main", local_span, ty);
        assert_eq!(
            type_detail_for(&candidate, &uri, source, &analysis).as_deref(),
            Some(".")
        );
        analysis.sources.insert(path, format!("{source} "));
        assert!(type_detail_for(&candidate, &uri, source, &analysis).is_none());
    }

    fn operator_catalog(source: &str) -> LspAnalysis {
        let path = test_file_path("/workspace/syntax.kio");
        let sources = std::collections::HashMap::from([(path.clone(), source.to_owned())]);
        LspAnalysis {
            position_index: crate::pass::typecheck_full::PositionIndex::new(),
            file_to_module: std::collections::BTreeMap::from([(path, "syntax".to_owned())]),
            import_aliases: Default::default(),
            sources,
            root_package_lowered: crate::pass::resolve::Package::from_parts(
                std::collections::BTreeMap::new(),
                None,
            ),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn qualified_provider_members_are_visibility_and_namespace_exact() {
        let analysis = operator_catalog(
            "mod syntax; pub fn visible() { () } fn hidden() { () } pub type Item = .; pub type { Box: . { pub mk; get }; }",
        );
        for (fragment, expected) in [
            ("selected.", vec!["visible"]),
            ("selected.Box.", vec!["mk"]),
        ] {
            let source =
                format!("mod app; import syntax as selected; fn run() {{ let _ = {fragment}");
            let uri: Uri = test_file_uri("/app.kio");
            let position = LineIndex::new(&source).to_position(source.len() as u32);
            let result = handle_completion(
                &uri,
                &Position::new(position.line, position.character),
                Some(&source),
                Some(&analysis),
            )
            .unwrap();
            assert_eq!(labels(&result.items), expected, "{fragment}");
        }
        let source = "mod app; import syntax as selected; fn run(selected: .) { let _ = selected.";
        let uri: Uri = test_file_uri("/app.kio");
        let position = LineIndex::new(source).to_position(source.len() as u32);
        assert!(
            handle_completion(
                &uri,
                &Position::new(position.line, position.character),
                Some(source),
                Some(&analysis)
            )
            .unwrap()
            .items
            .is_empty()
        );
    }

    #[test]
    fn qualified_completion_reads_only_selected_identity_edges() {
        let mut analysis = operator_catalog(
            "mod syntax; import terminal as owner; import absent as unrelated; pub type Forward = owner.Box; pub fn visible() { () }",
        );
        let terminal = test_file_path("/workspace/terminal.kio");
        analysis
            .file_to_module
            .insert(terminal.clone(), "terminal".to_owned());
        analysis.sources.insert(
            terminal,
            "mod terminal; pub type { Box: . { pub mk; pub get }; }".to_owned(),
        );
        let mut failures = Vec::new();
        for (fragment, expected_reads, expected_labels) in [
            ("Box.", vec![], vec!["get", "mk"]),
            ("selected.", vec!["syntax"], vec!["visible"]),
            ("Alias.", vec!["syntax", "terminal"], vec!["get", "mk"]),
        ] {
            let source = format!(
                "mod app; import syntax as selected; import missing as unused; type Alias = selected.Forward; type {{ Box: . {{ mk; get; }}; }}; fn run() {{ let _ = {fragment}"
            );
            let uri: Uri = test_file_uri("/app.kio");
            let position = LineIndex::new(&source).to_position(source.len() as u32);
            COMPLETION_PROVIDER_READS.with(|reads| reads.borrow_mut().clear());
            let started = std::time::Instant::now();
            let result = handle_completion(
                &uri,
                &Position::new(position.line, position.character),
                Some(&source),
                Some(&analysis),
            )
            .unwrap();
            let elapsed = started.elapsed();
            let reads =
                COMPLETION_PROVIDER_READS.with(|reads| std::mem::take(&mut *reads.borrow_mut()));
            eprintln!("qualified route {fragment}: provider_reads={reads:?}, elapsed={elapsed:?}");
            if reads != expected_reads
                || labels(&result.items) != expected_labels
                || result.is_incomplete
            {
                failures.push(format!(
                    "{fragment}: reads={reads:?}, labels={:?}, incomplete={}",
                    labels(&result.items),
                    result.is_incomplete
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    const OPERATOR_PROVIDER: &str = "mod syntax;
        fn pair(a: ., b: .) -> . { a }
        fn zero() -> . { () }
        /// Adds two values.
        pub op _ + _ { impl pair }
        pub(app) op _ ? __ { impl pair }
        op _ - _ { impl pair }
        /// Collects values.
        pub op_var [%?:+- -+:?%] { foldl pair zero }";

    #[test]
    fn operator_import_completion_uses_full_grammar_and_visibility() {
        let analysis = operator_catalog(OPERATOR_PROVIDER);
        for (importer, expected) in [("app/main", 3), ("outside/main", 2)] {
            let source = format!("mod {importer}; import syntax {{");
            let list = import_list_completions(&source, source.len() as u32, None, Some(&analysis))
                .expect("operator selection");
            let operators: Vec<_> = list
                .items
                .iter()
                .filter(|item| item.kind == Some(CompletionItemKind::OPERATOR))
                .collect();
            assert_eq!(operators.len(), expected, "{source}");
            assert!(!operators.iter().any(|item| item.label == "op _ - _"));
            for item in operators {
                let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
                    panic!("operator edit")
                };
                assert!(
                    item.detail
                        .as_deref()
                        .is_some_and(|text| text.contains("impl") || text.contains("foldl"))
                );
                let inserted = format!("{source}{}}}", edit.new_text);
                let module = crate::pass::parser::parse(&inserted).expect("inserted import");
                let crate::ast::ImportKind::Selective { items, .. } = &module.imports[0].kind
                else {
                    panic!("selective import")
                };
                let crate::ast::ImportItem::OperatorPattern { grammar, .. } = &items[0] else {
                    panic!("operator import")
                };
                assert_eq!(grammar.render(), item.label);
            }
        }
    }

    #[test]
    fn macro_import_completion_selects_only_macro_declarations_and_keeps_one_tag() {
        let analysis = operator_catalog(
            "mod syntax; pub macro build : . -> . { impl implementation; }; pub fn ordinary() { () } pub fn macro() { () }",
        );
        for tail in ["macro ", "macro bu", "macro // keep\n bu"] {
            let source = format!("mod app; import syntax {{{tail}");
            let list = import_list_completions(&source, source.len() as u32, None, Some(&analysis))
                .unwrap();
            assert_eq!(labels(&list.items), ["build"], "{source}");
            let Some(CompletionTextEdit::Edit(edit)) = &list.items[0].text_edit else {
                panic!("macro source edit");
            };
            let index = LineIndex::new(&source);
            let start = index.position_to_offset(LspPosition {
                line: edit.range.start.line,
                character: edit.range.start.character,
            }) as usize;
            let applied = format!("{}{}{}", &source[..start], edit.new_text, "}");
            let module = crate::pass::parser::parse(&applied).unwrap();
            let crate::ast::ImportKind::Selective { items, .. } = &module.imports[0].kind else {
                panic!("selective import");
            };
            assert!(matches!(
                &items[0],
                crate::ast::ImportItem::Name {
                    kind: crate::ast::ImportNameKind::Macro,
                    ..
                }
            ));
            assert_eq!(applied.matches("macro ").count(), 1, "{applied}");
            assert_eq!(applied.contains("// keep"), source.contains("// keep"));
        }
        let source = "mod app; import syntax {";
        let list =
            import_list_completions(source, source.len() as u32, None, Some(&analysis)).unwrap();
        assert!(labels(&list.items).contains(&"macro build"));
        assert!(labels(&list.items).contains(&"macro"));
        assert!(!labels(&list.items).contains(&"build"));
    }

    #[test]
    fn ordinary_default_import_completion_preserves_the_value_namespace() {
        let provider = concat!(
            "mod syntax; host type Int role(i64); pub type Alias = Int;\n",
            "pub fn default() -> . { () } pub lit answer = 42;\n",
        );
        let analysis = operator_catalog(provider);
        let source = "mod app; import syntax {";
        let list = import_list_completions(source, source.len() as u32, None, Some(&analysis))
            .expect("ordinary selection slot");
        assert!(labels(&list.items).contains(&"fn default"));
        assert!(labels(&list.items).contains(&"lit answer"));
        assert!(labels(&list.items).contains(&"type Int"));
        let item = list
            .items
            .iter()
            .find(|item| item.label == "fn default")
            .unwrap();
        assert_eq!(item.kind, Some(CompletionItemKind::FUNCTION));
        let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
            panic!("ordinary import completion needs a source edit");
        };
        assert_eq!(edit.new_text, "fn default");
        let parsed = crate::pass::parser::parse(&format!("{source}{}}}", edit.new_text)).unwrap();
        let crate::ast::ImportKind::Selective { items, .. } = &parsed.imports[0].kind else {
            panic!("selective import");
        };
        assert_eq!(items[0].as_name(), Some("default"));
    }

    #[test]
    fn import_list_completion_preserves_every_export_namespace() {
        let source = "mod syntax;
            host type Host;
            host fn host_value() -> .;
            pub fn visible() -> . { () }
            pub fn op() -> . { () }
            fn hidden() -> . { () }
            pub(app) fn scoped() -> . { () }
            pub type Value = .;
            pub type { Wrapped: . { pub mk; pub get }; }
            pub lit answer = 1;
            pub type Packet = { Alpha: .; Beta: .; };
            pub type { Gamma: .; };
            pub(app) type { Local: .; };
            /// The alias's own documentation.
            pub type Forward = Gamma;
            pub(app) type Local_forward = Local;
            type Hidden_forward = Gamma;
            pure fn expand_value(value: .) -> . { value }
            pub macro expand : . -> . { impl expand_value }
            pub op _ + _ { impl visible }
            pub op_var [* *] { foldr visible visible }";
        let analysis = operator_catalog(source);
        let ordinary = [
            "type Alpha",
            "type Beta",
            "type Gamma",
            "type Forward",
            "type Host",
            "type Packet",
            "type Value",
            "type Wrapped",
            "lit answer",
            "macro expand",
            "fn host_value",
            "fn op",
            "fn visible",
        ];
        for importer in ["app/main", "outside/main"] {
            let text = format!("mod {importer}; import syntax {{");
            let list =
                import_list_completions(&text, text.len() as u32, None, Some(&analysis)).unwrap();
            let names = labels(&list.items);
            assert!(!list.is_incomplete);
            for name in ordinary {
                assert!(names.contains(&name), "{importer}: {names:?}");
            }
            for name in ["op _ + _", "op_var [* *]"] {
                assert!(names.contains(&name), "{importer}: {names:?}");
            }
            for name in [
                "fn hidden",
                "fn expand_value",
                "fn make",
                "fn get",
                "type Hidden_forward",
            ] {
                assert!(!names.contains(&name));
            }
            assert_eq!(names.contains(&"fn scoped"), importer == "app/main");
            assert_eq!(names.contains(&"type Local"), importer == "app/main");
            assert_eq!(
                names.contains(&"type Local_forward"),
                importer == "app/main"
            );
            let forward = list
                .items
                .iter()
                .find(|item| item.label == "type Forward")
                .expect("alias completion");
            assert_eq!(forward.kind, Some(CompletionItemKind::STRUCT));
            let Some(Documentation::MarkupContent(doc)) = &forward.documentation else {
                panic!("alias documentation")
            };
            assert!(doc.value.contains("alias's own documentation"));
            for item in list
                .items
                .iter()
                .filter(|item| item.kind != Some(CompletionItemKind::KEYWORD))
            {
                let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
                    panic!("selection edit")
                };
                assert_eq!(edit.new_text, item.label);
                crate::pass::parser::parse(&format!("{text}{}}}", edit.new_text))
                    .expect("namespace-correct selection");
            }
        }
    }

    #[test]
    fn operator_import_completion_keeps_selection_and_token_boundaries() {
        for prefix in [
            "mod app/main; import syntax {",
            "mod app/main; import syntax {\n  ; ",
            "mod app/main; import syntax {\n ; // Leading trivia\n ; ",
            "mod app/main; import syntax {fn foo; op",
            "mod app/main; import syntax {op_var [* *]; op",
            "mod app/main; import syntax {op_var []; op",
            "mod app/main; import syntax {op_var [**]; op",
            "mod app/main; import syntax {op _ ? ___; op",
            "mod app/main; import syntax {op (_ ? ___); op",
            "mod app/main; import syntax {op_var [%",
            "mod app/main; import syntax // Provider\n {fn foo; // Item\n op",
        ] {
            let context = import_list_context(prefix, prefix.len() as u32, None).expect(prefix);
            assert_eq!(
                context.import.as_ref().unwrap().provider.segments,
                ["syntax"]
            );
            let selected = &prefix[context.atom.replacement.start as usize..];
            assert!(
                selected.is_empty() || selected.starts_with("op") || selected.starts_with('['),
                "{selected}"
            );
        }
        for source in [
            "mod app/main; import syntax as alias",
            "mod app/main; import syntax {op _ + _}",
            "mod app/main; fn import() -> . { () }",
        ] {
            assert!(
                import_list_context(source, source.len() as u32, None).is_none(),
                "{source}"
            );
        }
    }

    #[test]
    fn unfinished_import_keeps_the_completed_sibling() {
        let analysis = operator_catalog("mod syntax; pub fn foo() { () } pub fn bar() { () }");
        for (marked, expected) in [
            ("mod app; import syntax {fn bar; fn |fo", vec!["foo"]),
            (
                "mod app; import syntax {fn bar; fn |foo as mine",
                vec!["bar", "foo"],
            ),
            ("mod app; import syntax {fn bar; fn |foo as bar", vec![]),
            ("mod app; import syntax {fn |foo; fn bar", vec!["foo"]),
        ] {
            let offset = marked.find('|').unwrap() as u32;
            let source = marked.replace('|', "");
            let list = import_list_completions(&source, offset, None, Some(&analysis)).unwrap();
            assert_eq!(labels(&list.items), expected, "{marked}");
        }
    }

    #[test]
    fn import_repair_keeps_the_operator_rename_shape() {
        let analysis = operator_catalog(
            "mod syntax; pub fn bar(x: ., _y: .) -> . { x }
             pub op _ + _ { impl bar } pub op _ % __ { impl bar }",
        );
        let source = "mod app; import syntax {op _ % __ as _ ~ _; op _ + _}";
        let offset = source.find("_ %").unwrap() as u32;
        let list = import_list_completions(source, offset, None, Some(&analysis)).unwrap();
        assert_eq!(labels(&list.items), ["_ + _"]);

        let tag = source.find("op ").unwrap() as u32;
        let list = import_list_completions(source, tag + 1, None, Some(&analysis)).unwrap();
        let item = list
            .items
            .iter()
            .find(|item| item.label == "op _ % __")
            .unwrap_or_else(|| panic!("missing complete selector in {:?}", labels(&list.items)));
        let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
            panic!("expected a whole-selector edit")
        };
        assert_eq!(edit.range.start.character, tag);
        assert_eq!(
            edit.range.end.character,
            source.find("; op").unwrap() as u32
        );
    }

    #[test]
    fn malformed_import_recovery_keeps_ordinary_completion_candidates() {
        let analysis =
            operator_catalog("mod syntax; pub type { Field: .; }; pub fn field() -> . { () }");
        for prefix in ["", "f", "ty"] {
            let source = format!("mod app; import syntax {{{prefix}");
            let list = import_list_completions(&source, source.len() as u32, None, Some(&analysis))
                .expect("import recovery context");
            let names = labels(&list.items);
            assert!(names.contains(&"type Field"), "{source}: {names:?}");
            assert!(names.contains(&"fn field"), "{source}: {names:?}");
            for item in list.items {
                let Some(CompletionTextEdit::Edit(edit)) = item.text_edit else {
                    panic!("selection edit")
                };
                assert_eq!(edit.new_text, item.label);
            }
        }
    }

    #[test]
    fn import_list_completion_preserves_comments_around_replaced_selections() {
        let analysis = operator_catalog(
            "mod syntax; pub type { Field: .; }; pub fn foo() -> . { () }
             pub op _ + _ { impl foo }",
        );
        for (selection, prefix, requested) in [
            ("fn foo", "fn f", "foo"),
            ("type Field", "type F", "Field"),
            ("op _ + _", "op _", "_ + _"),
        ] {
            let source =
                format!("mod app/main; import syntax {{{selection} // Beside the delimiter\n}}");
            let parsed = crate::pass::parser::parse(&source).unwrap();
            let start = source.find(selection).unwrap();
            let cursor = (start + prefix.len()) as u32;
            let list =
                import_list_completions(&source, cursor, Some(&parsed), Some(&analysis)).unwrap();
            let item = list
                .items
                .into_iter()
                .find(|item| item.label == requested)
                .unwrap();
            let Some(CompletionTextEdit::Edit(edit)) = item.text_edit else {
                panic!("edit")
            };
            let index = LineIndex::new(&source);
            let start = index.position_to_offset(LspPosition {
                line: edit.range.start.line,
                character: edit.range.start.character,
            }) as usize;
            let end = index.position_to_offset(LspPosition {
                line: edit.range.end.line,
                character: edit.range.end.character,
            }) as usize;
            assert_eq!(&source[start..end], selection.split_once(' ').unwrap().1);
            let result = format!("{}{}{}", &source[..start], edit.new_text, &source[end..]);
            assert!(result.contains("// Beside the delimiter"));
            crate::pass::parser::parse(&result).expect("completed selection preserves delimiters");
        }
    }

    #[test]
    fn operator_import_completion_replaces_the_whole_existing_projection() {
        let source = "mod app/main; import syntax {op _ + _} fn run() -> . { () }";
        let module = crate::pass::parser::parse(source).unwrap();
        let offset = (source.find("op _").unwrap() + 2) as u32;
        let analysis = operator_catalog(OPERATOR_PROVIDER);
        let list = import_list_completions(source, offset, Some(&module), Some(&analysis)).unwrap();
        let selected = list
            .items
            .into_iter()
            .find(|item| {
                item.kind == Some(CompletionItemKind::OPERATOR) && item.label.starts_with("op_var")
            })
            .unwrap();
        let Some(CompletionTextEdit::Edit(edit)) = selected.text_edit else {
            panic!("edit")
        };
        let index = LineIndex::new(source);
        let start = index.position_to_offset(LspPosition {
            line: edit.range.start.line,
            character: edit.range.start.character,
        }) as usize;
        let end = index.position_to_offset(LspPosition {
            line: edit.range.end.line,
            character: edit.range.end.character,
        }) as usize;
        assert_eq!(&source[start..end], "op _ + _");
        let rewritten = format!("{}{}{}", &source[..start], edit.new_text, &source[end..]);
        crate::pass::parser::parse(&rewritten).expect("whole selection replacement");
        assert!(import_list_context(source, source.len() as u32 - 2, Some(&module)).is_none());
    }

    #[test]
    fn module_level_fn_names_visible() {
        let source = "mod pkg/main;\npub fn run() -> . { () }\nfn helper() -> . { () }\n";
        // Position on line 1 inside `run`'s body (character 22 = after `{`)
        let items = complete_at(source, 1, 22);
        let lbls = labels(&items);
        assert!(
            !lbls.contains(&"run"),
            "ordinary fn cannot refer to itself; got {lbls:?}"
        );
        assert!(
            !lbls.contains(&"helper"),
            "later fn is not in scope; got {lbls:?}"
        );
    }

    #[test]
    fn rec_member_completion_excludes_rec_only_callees_but_keeps_params() {
        let source = "mod pkg/main;
rec(loop) {
fn first(x: .) -> . { recur second(x) };
fn second(y: .) -> . { recur first(y) }
}
";
        let items = complete_at_marker(source, "recur first(");
        let names = labels(&items);
        assert!(
            names.contains(&"y"),
            "missing member parameter; got {names:?}"
        );
        assert!(!names.contains(&"first"), "got {names:?}");
        assert!(!names.contains(&"second"), "got {names:?}");
    }

    #[test]
    fn fn_params_visible_inside_body() {
        let source = "mod pkg/main;\nfn f(x: .) -> . { x }\n";
        let items = complete_at_marker(source, "{ x");
        let lbls = labels(&items);
        assert!(
            lbls.contains(&"x"),
            "fn param `x` should be visible in body; got {lbls:?}"
        );
    }

    #[test]
    fn let_binding_visible_in_body_but_not_before() {
        // `let y = …` — `y` is in scope in the body (after the `;`)
        let source = "mod pkg/main;\nfn f(x: .) -> . {\n    let y = x;\n    y\n}\n";
        // Position inside the `y` on the last expr line: line 3, char 4
        let items = complete_at(source, 3, 4);
        let lbls = labels(&items);
        assert!(
            lbls.contains(&"y"),
            "let-bound `y` should be in scope after the `;`; got {lbls:?}"
        );
    }

    #[test]
    fn shadowed_binding_only_inner_visible() {
        // `fn f(x: .) -> . { let x = (); x }` — the let `x` shadows
        // the parameter `x`.  Only one `x` should appear.
        let source = "mod pkg/main;\nfn f(x: .) -> . { let x = (); x }\n";
        // cursor on the trailing `x` — inside the let body
        let items = complete_at(source, 1, 31);
        let lbls = labels(&items);
        // `x` appears exactly once (the dedup keeps innermost = let-bound).
        let x_count = items.iter().filter(|i| i.label == "x").count();
        assert_eq!(
            x_count, 1,
            "shadowed `x` must appear exactly once in completions; got {lbls:?}"
        );
    }

    #[test]
    fn imported_names_visible() {
        // `import pkg/helper {fn h}` brings `h` into scope.
        let source = "mod pkg/main;\nimport pkg/helper {fn h}\nfn f() -> . { () }\n";
        // cursor inside f's body
        let items = complete_at_marker(source, "{ ");
        let lbls = labels(&items);
        assert!(
            lbls.contains(&"h"),
            "`h` imported via `import` should be in completion list; got {lbls:?}"
        );
    }

    #[test]
    fn selective_nominal_imports_stay_in_the_type_completion_scope() {
        let source = "mod pkg/main;\nimport pkg/types {fn item; type Item; type Field}\nfn f() -> . { () }\n";
        let items = complete_at_marker(source, "{ ");
        let labels = labels(&items);
        assert!(labels.contains(&"item"));
        assert!(!labels.contains(&"Item"));
        assert!(!labels.contains(&"Field"));
    }

    #[test]
    fn ordinary_nominal_completion_keeps_owner_prose() {
        let source = "mod pkg/main;\n/// The field type.\ntype { Field: .; }\nfn f(value: Field) -> . { () }\n";
        let items = complete_at_marker(source, "value: ");
        let item = items
            .iter()
            .find(|item| item.label == "Field")
            .expect("nominal completion");
        let Some(Documentation::MarkupContent(markup)) = &item.documentation else {
            panic!("expected documentation: {item:?}");
        };
        assert!(markup.value.contains("The field type."));
        assert!(!markup.value.contains("```"));
        let value_items = complete_at_marker(source, "-> . { ");
        assert!(!labels(&value_items).contains(&"Field"));
    }

    #[test]
    fn literal_decl_completion_is_constant_with_docs() {
        let source = "mod pkg/main;
/// Shared greeting text.
lit greeting = \"hi\";
fn f() -> . { () }
";
        let items = complete_at_marker(source, "f() -> . { ");
        let item = items
            .iter()
            .find(|item| item.label == "greeting")
            .unwrap_or_else(|| {
                panic!("literal alias completion missing; got {:?}", labels(&items))
            });
        assert_eq!(item.kind, Some(CompletionItemKind::CONSTANT));
        let Some(Documentation::MarkupContent(markup)) = &item.documentation else {
            panic!("expected Markdown documentation for literal completion");
        };
        assert!(markup.value.contains("Shared greeting text."));
    }

    #[test]
    fn recursive_type_group_completion_keeps_member_docs() {
        let source = "mod pkg/main;
rec {
  /// Transparent recursive chain.
  pub type Chain = Node;
  /// Nominal recursive node.
  pub type { Node: Chain { pub mk; pub get }; }
}
fn use_site(value: Node) -> . { () }
";
        let items = complete_at_marker(source, "value: ");
        let node = items
            .iter()
            .find(|item| item.label == "Node")
            .unwrap_or_else(|| {
                panic!(
                    "recursive group member completion missing: {:?}",
                    labels(&items)
                )
            });
        let Some(Documentation::MarkupContent(markup)) = &node.documentation else {
            panic!("expected recursive group member documentation")
        };
        assert!(markup.value.contains("Nominal recursive node."));
    }

    #[test]
    fn type_position_after_macro_colon_filters_to_type_names() {
        let source = "\
mod pkg/main;
import pkg/types {type Imported; type _Imported}
import pkg/values {fn value_fn}
type Pair = .;
type _Pair = .;
type { Box: . { pub mk; pub get }; }
type { _Box: . { pub mk; pub get }; }
fn helper(x: .) -> . { x }
pub macro foo : [Source] Source -> [Target] Target { impl helper }
";
        let items = complete_at_marker(source, "foo : ");
        let lbls = labels(&items);

        for label in ["Box", "Imported", "Pair", "_Box", "_Imported", "_Pair"] {
            assert!(
                lbls.contains(&label),
                "type-position completion should include `{label}`; got {lbls:?}"
            );
        }
        for label in ["helper", "value_fn"] {
            assert!(
                !lbls.contains(&label),
                "type-position completion must not include value `{label}`; got {lbls:?}"
            );
        }
        for label in ["Pair", "_Pair"] {
            let pair = items.iter().find(|item| item.label == label).unwrap();
            assert_eq!(pair.kind, Some(CompletionItemKind::STRUCT));
        }
    }

    #[test]
    fn type_position_in_fn_body_includes_type_params_not_values() {
        let source = "mod pkg/main;
type Pair = .;
fn f[A](x: A) -> A { x }
";
        let items = complete_at_marker(source, "x: ");
        let lbls = labels(&items);

        assert!(
            lbls.contains(&"A"),
            "type param should be visible: {lbls:?}"
        );
        assert!(
            lbls.contains(&"Pair"),
            "mod type alias should be visible: {lbls:?}"
        );
        for label in ["f", "x"] {
            assert!(
                !lbls.contains(&label),
                "type-position completion must not include value `{label}`; got {lbls:?}"
            );
        }
        let type_param = items.iter().find(|item| item.label == "A").unwrap();
        assert_eq!(type_param.kind, Some(CompletionItemKind::TYPE_PARAMETER));
    }

    #[test]
    fn imported_macro_completion_uses_local_name_and_docs() {
        let source = "mod pkg/macros;
/// Builds the identity term.
pub macro identity : [A] A -> A { impl identity_impl }
fn identity_impl() -> . { () }
fn use_site() -> . { () }
";
        let items = complete_at_marker(source, "use_site() -> . { ");
        let lbls = labels(&items);
        let item = items
            .iter()
            .find(|item| item.label == "identity")
            .unwrap_or_else(|| panic!("imported macro completion; got {lbls:?}"));
        assert_eq!(item.kind, Some(CompletionItemKind::FUNCTION));
        let Some(Documentation::MarkupContent(markup)) = &item.documentation else {
            panic!("expected Markdown documentation for macro completion");
        };
        assert!(markup.value.contains("Builds the identity term."));
    }

    #[test]
    fn qualified_import_alias_visible() {
        let source = "mod pkg/main;\nimport pkg/helper as h;\nfn f() -> . { () }\n";
        let items = complete_at_marker(source, "{ ");
        let lbls = labels(&items);
        assert!(
            lbls.contains(&"h"),
            "qualified-import alias `h` should be in completion list; got {lbls:?}"
        );
    }

    #[test]
    fn top_level_position_no_fn_locals() {
        // At the top-level (module header line), fn-local binders
        // must not appear.
        let source = "mod pkg/main;\nfn f(x: .) -> . { x }\n";
        // cursor on the module header line (line 0)
        let items = complete_at(source, 0, 5);
        let lbls = labels(&items);
        assert!(
            !lbls.contains(&"x"),
            "fn-local `x` must not appear at module-level cursor; got {lbls:?}"
        );
    }

    #[test]
    fn package_build_block_keywords_visible_without_module_parse() {
        let uri = test_file_uri("/pkg.pkg.kio");
        let source = "pkg pkg;\n\nbuild {\n  \n}\n";
        let items = complete_at_uri(&uri, source, 3, 2);
        let lbls = labels(&items);
        for label in ["cache", "docs", "target"] {
            assert!(
                lbls.contains(&label),
                "pkg build block should complete `{label}`; got {lbls:?}"
            );
        }
    }

    #[test]
    fn package_target_block_keys_visible_without_module_parse() {
        let uri = test_file_uri("/pkg.pkg.kio");
        let source = "pkg pkg;\n\nbuild {\n  target rust {\n    \n  }\n}\n";
        let items = complete_at_uri(&uri, source, 4, 4);
        let lbls = labels(&items);
        for label in ["out", "naming", "output", "baseline", "thread_safety"] {
            assert!(
                lbls.contains(&label),
                "pkg target block should complete `{label}`; got {lbls:?}"
            );
        }
    }

    #[test]
    fn configuration_details_follow_every_shared_field_descriptor() {
        use crate::config_fields::ConfigFieldOwner;
        let mut cases = [
            (
                ConfigFieldOwner::Build,
                "file:///pkg.pkg.kio",
                "pkg pkg; build { ",
            ),
            (
                ConfigFieldOwner::Docs,
                "file:///pkg.pkg.kio",
                "pkg pkg; build { docs { ",
            ),
            (
                ConfigFieldOwner::Source,
                "file:///pkg.dep.kio",
                "dep pkg; source { ",
            ),
            (
                ConfigFieldOwner::Resolved,
                "file:///pkg.lock.kio",
                "lock pkg; resolved { ",
            ),
        ]
        .into_iter()
        .map(|(owner, uri, source)| (uri, source.to_owned(), owner.fields()))
        .collect::<Vec<_>>();
        cases.extend(crate::build_target::BuildTarget::ALL.iter().map(|target| {
            (
                "file:///pkg.pkg.kio",
                format!("pkg pkg; build {{ target {} {{ ", target.id()),
                target.fields(),
            )
        }));
        for (uri, source, fields) in cases {
            let uri = Uri::from_str(uri).unwrap();
            let items = complete_at_uri(&uri, &source, 0, source.len() as u32);
            for field in fields {
                let item = items
                    .iter()
                    .find(|item| item.label == field.name)
                    .expect(field.name);
                assert_eq!(
                    item.detail.as_deref(),
                    Some(field.value_description().as_str()),
                    "{source}: {item:?}"
                );
            }
        }
    }

    #[test]
    fn non_module_variant_files_complete_their_own_header() {
        let cases = [
            ("file:///pkg.sig.kio", "sig pkg v(1);\n"),
            ("file:///mathlib.dep.kio", "dep mathlib;\n\nsource {\n}\n"),
            (
                "file:///mathlib.lock.kio",
                "lock mathlib;\n\nresolved {\n}\n",
            ),
        ];

        for (uri, source) in cases {
            let uri = Uri::from_str(uri).unwrap();
            let pos = make_pos(0, 0);
            let list = handle_completion(&uri, &pos, Some(source), None);
            assert_eq!(
                labels(&list.expect("file-kind completion").items),
                [source.split_whitespace().next().unwrap()]
            );
        }
    }
}
