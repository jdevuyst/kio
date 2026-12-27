//! Terminal-free REPL completion core.
//!
//! The command parser, session model, and completion candidate set the
//! `kio repl` terminal front end and the browser wasm wrapper both draw
//! on live here so the two surfaces offer the same candidates. The
//! reedline line-editor glue (the [`Completer`](reedline::Completer) /
//! [`Hinter`](reedline::Hinter) / [`Validator`](reedline::Validator)
//! trait objects, the popup menu, ghost-text prediction) stays in
//! [`crate::repl::completion`], a thin adapter over the single
//! [`complete`] entry point.
//!
//! ## What completes — context-aware routing
//!
//! [`complete`] draws on two candidate sources:
//!
//! 1. **Command / argument candidates**, from the [`NameSet`] built off
//!    the session. At the **start of a line** the set is every `:command`
//!    spelling. In a command's **argument position** it depends on which
//!    command's argument is being completed — [`complete`] folds the
//!    command word through
//!    [`canonical_name`](crate::repl_core::commands::canonical_name) and
//!    looks the
//!    [`CompletionShape`](crate::repl_core::commands::CompletionShape) up:
//!    module paths for `:enter`, item names / FQNs (plus operators /
//!    builtins for the wider shapes) for the name commands.
//! 2. **In-scope identifier candidates**, at an expression position — a
//!    bare (non-`:`) prompt line or an expression argument to a query. These come
//!    through the [`ScopeProvider`] seam so the feature is written against
//!    an interface, not a concrete source. [`AstScopeProvider`] uses
//!    parser-owned expression context and the current module's exact
//!    import scope through [`crate::scope_walk`], so locals bound in the
//!    input line itself complete too. Other loaded modules remain available
//!    to command browsing but do not add ambient expression bindings.
//!
//! ## Fuzzy completion match
//!
//! Within whatever slice the router selects, candidates are matched and
//! ranked by [`fuzzy_match`] rather than a strict prefix test, so `fac`
//! finds `factorial`, `i32` finds every `*_i32` function, and `MAIN`
//! finds `demo/main` case-insensitively. The scorer tiers matches —
//! exact prefix, case-insensitive prefix, substring, subsequence — so an
//! exact-prefix hit always ranks above a looser one; [`rank`] sorts the
//! slice best-match-first. Each [`Candidate`] carries the matched char
//! positions in `match_indices`, so the popup menu underlines exactly
//! the characters the query landed on.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

use crate::lsp::signature_help::RenderedSignature;
use crate::pass::parser::{ExpressionParseContext, expression_parse_context};
use crate::repl_core::commands::{
    CommandMode, CompletionShape, all_command_spellings, canonical_name, command_mode,
    command_summary, completion_shape,
};
use crate::repl_core::expr_query::may_be_bare_name;
use crate::repl_core::session::Session;

#[cfg(test)]
mod context_tests;

/// A ranked completion candidate. `label` is the text an accept inserts
/// (the replaced span comes from the enclosing [`Completion`]); `kind`
/// classifies it for the popup menu / browser dropdown; `description`
/// is the de-emphasised menu detail column; `match_indices` are the
/// char positions in `label` the query matched, for the menu's
/// highlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The text an accept inserts.
    pub label: String,
    /// What sort of thing this candidate names.
    pub kind: CandidateKind,
    /// The de-emphasised menu detail column, when the candidate carries
    /// metadata worth surfacing.
    pub description: Option<String>,
    /// The char positions in `label` the query matched — the menu's
    /// highlight. Empty for an empty query (nothing to highlight).
    pub match_indices: Vec<usize>,
}

/// What sort of thing a [`Candidate`] names — the seam the popup menu
/// and the browser dropdown key their icon / kind badge on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    /// A `:command` spelling.
    Command,
    /// A module path (`:enter` / `:leave` / `:ls`).
    Module,
    /// A declared item, by its declaration kind.
    Item(ItemKind),
    /// A declaration name without a unique kind or provider to display.
    Declaration,
    /// An operator token binding a function.
    Operator,
    /// A compiler-provided builtin name.
    Builtin,
    /// A command flag such as `-v` or `-r`.
    Flag,
    /// An in-scope identifier at an expression position, by its scope
    /// kind.
    Identifier(ScopeKind),
    /// A named choice admitted by the current language grammar.
    Keyword,
}

impl CandidateKind {
    /// A short, stable machine tag for the kind — the browser dropdown's
    /// kind badge and the terminal's kind hint read it.
    pub fn tag(self) -> &'static str {
        match self {
            CandidateKind::Command => "command",
            CandidateKind::Module => "module",
            CandidateKind::Item(kind) => kind.tag(),
            CandidateKind::Declaration => "declaration",
            CandidateKind::Operator => "op",
            CandidateKind::Builtin => "builtin",
            CandidateKind::Flag => "flag",
            CandidateKind::Identifier(kind) => kind.tag(),
            CandidateKind::Keyword => "keyword",
        }
    }
}

/// The result of a completion request: the candidates (best match
/// first) and the byte range in the input line an accepted candidate
/// replaces. Every candidate replaces the same span — the word / token
/// under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// The byte range in the input line an accepted candidate replaces.
    pub replace: Range<usize>,
    /// The ranked candidates, best match first.
    pub candidates: Vec<Candidate>,
}

impl Completion {
    /// An exact match can still carry useful information for a lookup.
    /// A menu containing just that match would consume Enter for no edit.
    pub fn for_menu(mut self, line: &str) -> Self {
        if let [only] = self.candidates.as_slice()
            && line.get(self.replace.clone()) == Some(only.label.as_str())
        {
            self.candidates.clear();
        }
        self
    }

    /// Only predict a shared continuation of literal prefixes. The popup
    /// can also offer fuzzy matches and replace text after the cursor.
    /// An empty suffix still advertises Tab. No hint means that the
    /// menu would have nothing to add at this position.
    pub fn inline_suffix(&self, line: &str, pos: usize) -> Option<&str> {
        inline_suffix(
            line,
            pos,
            self.replace.clone(),
            self.candidates.iter().map(|item| item.label.as_str()),
        )
    }
}

pub(crate) fn inline_suffix<'a>(
    line: &str,
    pos: usize,
    replace: Range<usize>,
    labels: impl Iterator<Item = &'a str> + Clone,
) -> Option<&'a str> {
    if pos != line.len() || replace.end != pos || replace.is_empty() {
        return None;
    }
    let word = line.get(replace.clone())?;
    if labels.clone().all(|label| label == word) {
        return None;
    }
    let selector = line.trim_start().starts_with(':')
        && is_declaration_selector(completion_shape(canonical_name(first_token(line))));
    if !selector && !super::expr_query::input_is_complete(line) {
        return None;
    }
    let mut matches = labels.filter_map(|label| label.strip_prefix(word));
    let mut suffix = matches.next().unwrap_or_default();
    for (index, other) in matches.enumerate() {
        // With more than five choices a prediction is usually noise.
        if index >= 4 || suffix.is_empty() {
            return Some("");
        }
        let common = suffix
            .chars()
            .zip(other.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        suffix = &suffix[..common];
    }
    Some(suffix)
}

/// The kind of an in-scope identifier. Mirrors the shared scope-walk's
/// [`crate::scope_walk::CandidateKind`] exactly, so [`AstScopeProvider`]
/// maps walk candidates 1:1 onto [`ScopeCandidate`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    /// A top-level or inner `fn`.
    Function,
    /// A local `let`-binding or `fn` value parameter.
    Variable,
    /// A literal-alias constant.
    Constant,
    /// A type alias, newtype, imported type, or other nominal type name.
    Type,
    /// A type parameter in a signature or alias / newtype header.
    TypeParameter,
    /// A qualified-import alias (`import m/mod as alias`).
    Module,
}

impl ScopeKind {
    /// A short, stable machine tag for the scope kind.
    fn tag(self) -> &'static str {
        match self {
            ScopeKind::Function => "fn",
            ScopeKind::Variable => "let",
            ScopeKind::Constant => "const",
            ScopeKind::Type => "type",
            ScopeKind::TypeParameter => "type-param",
            ScopeKind::Module => "module",
        }
    }

    /// The de-emphasised menu detail column for an in-scope identifier.
    fn description(self) -> &'static str {
        match self {
            ScopeKind::Function => "in scope — fn",
            ScopeKind::Variable => "in scope — let",
            ScopeKind::Constant => "in scope — literal",
            ScopeKind::Type => "in scope — type",
            ScopeKind::TypeParameter => "in scope — type parameter",
            ScopeKind::Module => "in scope — module",
        }
    }
}

/// A plain in-scope identifier candidate — `{ label, kind }`, matching
/// the shared scope-walk's [`crate::scope_walk::Candidate`] shape so the
/// coarse provider here and the walk-backed [`AstScopeProvider`] agree
/// on what they hand back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeCandidate {
    /// The identifier to complete.
    pub label: String,
    /// What kind of binder it names.
    pub kind: ScopeKind,
    /// Declaration signature, when the source owner is known.
    pub detail: Option<String>,
}

/// Keep a callable's label and ranges together through lexical shadowing.
/// Only the public scope and menu projections need plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SignatureDetail {
    Text(String),
    Callable(Arc<RenderedSignature>),
}

impl SignatureDetail {
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Callable(signature) => &signature.label,
        }
    }

    fn into_label(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Callable(signature) => signature.label.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScopedBinding {
    label: String,
    kind: ScopeKind,
    detail: Option<SignatureDetail>,
}

impl ScopedBinding {
    fn into_candidate(self) -> ScopeCandidate {
        ScopeCandidate {
            label: self.label,
            kind: self.kind,
            detail: self.detail.map(SignatureDetail::into_label),
        }
    }
}

/// The source of in-scope identifier candidates for an expression-shaped
/// completion position — the completion feature draws source (2), the
/// identifiers in scope, through this seam, never against a concrete
/// implementation. [`AstScopeProvider`] walks the current module and input.
pub trait ScopeProvider {
    /// The identifiers in scope for `expr` with the cursor at byte
    /// `cursor` within it. `expr` is the isolated expression text (a bare
    /// prompt line, or a `:normalize` argument), `cursor` its offset
    /// within that text.
    fn in_scope(&self, expr: &str, cursor: usize) -> Vec<ScopeCandidate>;

    /// Complete one expression, retaining its parser-owned replacement range.
    fn completion(&self, expr: &str, cursor: usize) -> Completion {
        scope_completion(self, expr, cursor)
    }

    /// A bare prompt can also introduce declarations or a binding.
    fn prompt_completion(&self, input: &str, cursor: usize) -> Completion {
        self.completion(input, cursor)
    }
}

/// A catalog-backed fixture for testing the router independently of parsing.
#[cfg(test)]
pub struct CatalogFixture<'a> {
    names: &'a NameSet,
}

#[cfg(test)]
impl<'a> CatalogFixture<'a> {
    /// A provider over the top-level names in `names`.
    pub fn new(names: &'a NameSet) -> Self {
        Self { names }
    }
}

#[cfg(test)]
impl ScopeProvider for CatalogFixture<'_> {
    fn in_scope(&self, _expr: &str, _cursor: usize) -> Vec<ScopeCandidate> {
        let mut out: Vec<ScopeCandidate> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for it in &self.names.items {
            let Some(kind) = scope_kind_of_item(it.kind) else {
                continue;
            };
            if seen.insert(it.short_name.as_str()) {
                out.push(ScopeCandidate {
                    label: it.short_name.clone(),
                    kind,
                    detail: None,
                });
            }
        }
        for builtin in &self.names.builtins {
            if seen.insert(builtin.name.as_str()) {
                out.push(ScopeCandidate {
                    label: builtin.name.clone(),
                    kind: ScopeKind::Function,
                    detail: None,
                });
            }
        }
        out
    }
}

/// The parser-owned expression provider projects the exact binders and
/// named grammar choices visible at the cursor. Incomplete input retains
/// the grammar's consumed scope facts. The current module's imports determine its outer scope;
/// the session-wide command catalog does not contribute expression names.
pub struct AstScopeProvider<'a> {
    names: &'a NameSet,
}

/// Session scope uses the current module and the same lexical input walk.
pub type SessionScopeProvider<'a> = AstScopeProvider<'a>;

/// A signature hint looks up an existing callee even if its temporary
/// argument placeholder would rule it out as an insertion candidate.
enum ScopeQuery {
    Lookup,
    Completion,
}

impl<'a> AstScopeProvider<'a> {
    /// A provider over `names`, walking against its
    /// [`NameSet::current_module_src`] when a module is loaded.
    pub fn new(names: &'a NameSet) -> Self {
        Self { names }
    }
}

impl ScopeProvider for AstScopeProvider<'_> {
    fn in_scope(&self, expr: &str, cursor: usize) -> Vec<ScopeCandidate> {
        self.context_scope(expr, cursor, false, ScopeQuery::Lookup)
            .1
            .into_iter()
            .map(ScopedBinding::into_candidate)
            .collect()
    }

    fn completion(&self, expr: &str, cursor: usize) -> Completion {
        self.complete_fragment(expr, cursor, false)
    }

    fn prompt_completion(&self, input: &str, cursor: usize) -> Completion {
        self.complete_fragment(input, cursor, true)
    }
}

impl AstScopeProvider<'_> {
    #[cfg(feature = "repl")]
    fn prompt_scope(&self, input: &str, cursor: usize) -> Vec<ScopedBinding> {
        self.context_scope(input, cursor, true, ScopeQuery::Lookup)
            .1
    }

    #[cfg(feature = "repl")]
    pub(crate) fn call_signature(
        &self,
        input: &str,
        head: &crate::ast::PathSegment,
        prompt: bool,
    ) -> Option<Arc<RenderedSignature>> {
        let cursor = head.span.end as usize;
        let scope = if prompt {
            self.prompt_scope(input, cursor)
        } else {
            self.context_scope(input, cursor, false, ScopeQuery::Lookup)
                .1
        };
        let callee = scope.into_iter().find(|item| item.label == head.name)?;
        match (callee.kind, callee.detail) {
            (ScopeKind::Function, Some(SignatureDetail::Callable(signature))) => Some(signature),
            _ => None,
        }
    }

    fn complete_fragment(&self, expr: &str, cursor: usize, prompt: bool) -> Completion {
        let (probe, candidates, block_label, comptime_literals) =
            self.context_scope(expr, cursor, prompt, ScopeQuery::Completion);
        let Some(context) = probe
            .facts
            .cursor
            .as_ref()
            .filter(|_| probe.facts.suppression.is_none())
        else {
            return Completion {
                replace: cursor..cursor,
                candidates: Vec::new(),
            };
        };
        let prefix = &expr[context.atom.prefix.start as usize..context.atom.prefix.end as usize];
        let mut scored = Vec::new();
        if let Some(label) = block_label
            && let Some(matched) = language_match(prefix, &label)
        {
            scored.push(ScoredCandidate {
                score: matched.score,
                candidate: Candidate {
                    label,
                    kind: CandidateKind::Keyword,
                    description: Some("trailing block label".to_owned()),
                    match_indices: matched.indices,
                },
            });
        }
        for candidate in candidates {
            let Some(fm) = language_match(prefix, &candidate.label) else {
                continue;
            };
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label: candidate.label,
                    kind: CandidateKind::Identifier(candidate.kind),
                    description: Some(
                        candidate
                            .detail
                            .map(SignatureDetail::into_label)
                            .unwrap_or_else(|| candidate.kind.description().to_owned()),
                    ),
                    match_indices: fm.indices,
                },
            });
        }
        for label in comptime_literals {
            let Some(fm) = language_match(prefix, label) else {
                continue;
            };
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label: (*label).to_owned(),
                    kind: CandidateKind::Builtin,
                    description: Some("compile-time literal".to_owned()),
                    match_indices: fm.indices,
                },
            });
        }
        for keyword in crate::scope_walk::tooling_keywords(&probe) {
            let Some(fm) = language_match(prefix, keyword) else {
                continue;
            };
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label: keyword.to_owned(),
                    kind: CandidateKind::Keyword,
                    description: crate::scope_walk::tooling_keyword_description(&probe, keyword),
                    match_indices: fm.indices,
                },
            });
        }
        if let Some(field) = crate::scope_walk::tooling_config_value_field(&probe) {
            for choice in field.value_choices() {
                let Some(fm) = language_match(prefix, &choice) else {
                    continue;
                };
                scored.push(ScoredCandidate {
                    score: fm.score,
                    candidate: Candidate {
                        label: choice,
                        kind: CandidateKind::Keyword,
                        description: Some(field.value_description()),
                        match_indices: fm.indices,
                    },
                });
            }
        }
        let fallback_operators;
        let operators = if let Some(operators) = &self.names.expression_operators {
            operators.as_ref()
        } else {
            fallback_operators = self
                .names
                .current_module_src
                .as_deref()
                .and_then(|source| crate::pass::parser::parse_module_file_lazy(source).ok())
                .map(|module| crate::scope_walk::expression_operators(&module.module, u32::MAX))
                .unwrap_or_default();
            &fallback_operators
        };
        for (label, grammar) in crate::scope_walk::tooling_operators(&probe, operators) {
            let Some(fm) = fuzzy_match(prefix, &label) else {
                continue;
            };
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label,
                    kind: CandidateKind::Operator,
                    description: Some(grammar),
                    match_indices: fm.indices,
                },
            });
        }
        Completion {
            replace: context.atom.replacement.start as usize..context.atom.replacement.end as usize,
            candidates: rank(scored),
        }
    }
}

impl AstScopeProvider<'_> {
    fn context_scope<'a>(
        &self,
        expr: &'a str,
        cursor: usize,
        prompt: bool,
        query: ScopeQuery,
    ) -> (
        crate::pass::parser::ToolingProbe<'a>,
        Vec<ScopedBinding>,
        Option<String>,
        &'static [&'static str],
    ) {
        use crate::pass::parser::{CursorSlot, probe_tooling};
        // Interactive imports are in the current snapshot, even when
        // the saved file contains no imports at all.
        let parsed;
        let module = if let Some(module) = self.names.expression_module.as_deref() {
            Some(module)
        } else {
            parsed = self
                .names
                .current_module_src
                .as_deref()
                .and_then(|source| crate::pass::parser::parse_module_file_lazy(source).ok());
            parsed.as_ref().map(|file| &file.module)
        };
        let fallback_context = self
            .names
            .expression_parse_context
            .is_none()
            .then(|| module.and_then(|module| expression_parse_context(module).ok()))
            .flatten();
        let context = self
            .names
            .expression_parse_context
            .as_deref()
            .or(fallback_context.as_ref());
        let probe = if prompt {
            crate::pass::parser::probe_prompt(expr, Some(cursor as u32), context)
        } else {
            probe_tooling(expr, None, Some(cursor as u32), context)
        };
        let entries = crate::scope_walk::tooling_candidates(&probe);
        let rejected =
            |providers: &[&crate::ast::Module],
             qualified: &[crate::scope_walk::QualifiedCandidate]| {
                if matches!(query, ScopeQuery::Lookup) {
                    return std::collections::HashSet::new();
                }
                crate::lsp::completion::prompt_ufcs_rejections(
                    &probe,
                    module,
                    &|name| self.names.expression_provider(name),
                    &self.names.expression_values,
                    &entries,
                    providers,
                    qualified,
                )
            };
        let mut candidates = Vec::new();
        if let Some(context) = &probe.facts.cursor
            && let Some(path) = &context.path
            && probe.facts.suppression.is_none()
            && let Some(module) = module
            && crate::scope_walk::tooling_path_allowed(&probe, Some(module))
        {
            let (providers, _) = crate::scope_walk::qualified_providers(
                module,
                &path.prefix,
                context.slot,
                |name| Some(((), self.names.expression_provider(name)?)),
            );
            let modules: Vec<_> = providers.values().map(|(_, module)| module).collect();
            let qualified = crate::scope_walk::qualified_candidates(
                module,
                &path.prefix,
                context.slot,
                &modules,
            );
            let rejected = rejected(&modules, &qualified);
            candidates.extend(
                qualified
                    .into_iter()
                    .filter(|candidate| !rejected.contains(&candidate.label))
                    .map(|candidate| {
                        let detail = candidate
                            .declaration_name()
                            .and_then(|name| {
                                let owner = if self.names.scratch_owner.as_ref()
                                    == Some(&candidate.owner)
                                {
                                    "__scratch__"
                                } else {
                                    &candidate.owner
                                };
                                self.names
                                    .signatures
                                    .get(&(owner.to_owned(), name.to_owned()))
                                    .and_then(Clone::clone)
                            })
                            .or_else(|| candidate.detail.map(SignatureDetail::Text));
                        ScopedBinding {
                            label: candidate.label,
                            kind: scope_kind_from_walk(candidate.kind),
                            detail,
                        }
                    }),
            );
        } else {
            let rejected = rejected(&[], &[]);
            candidates.extend(entries.into_iter().map(scope_candidate_from_walk));
            if let Some(context) = &probe.facts.cursor
                && probe.facts.suppression.is_none()
                && context.path.is_none()
                && matches!(
                    context.slot,
                    CursorSlot::Value | CursorSlot::Type | CursorSlot::Capture
                )
            {
                let fallback_bindings;
                let bindings = if let Some(bindings) = &self.names.expression_bindings {
                    bindings.as_ref()
                } else {
                    fallback_bindings = module
                        .map(|module| {
                            let mut bindings =
                                crate::scope_walk::in_scope_candidates(module, u32::MAX);
                            bindings.extend(crate::scope_walk::type_candidates(module, u32::MAX));
                            bindings
                                .into_iter()
                                .map(scope_candidate_from_walk)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    &fallback_bindings
                };
                candidates.extend(
                    bindings
                        .iter()
                        .filter(|candidate| match context.slot {
                            CursorSlot::Value => !matches!(
                                candidate.kind,
                                ScopeKind::Type | ScopeKind::TypeParameter
                            ),
                            CursorSlot::Type => matches!(
                                candidate.kind,
                                ScopeKind::Type | ScopeKind::TypeParameter | ScopeKind::Module
                            ),
                            CursorSlot::Capture => true,
                            _ => unreachable!("only identifier contexts have outer bindings"),
                        })
                        .cloned(),
                );
            }
            candidates.retain(|candidate| !rejected.contains(&candidate.label));
        }
        let mut seen = std::collections::HashSet::new();
        candidates.retain(|candidate| seen.insert(candidate.label.clone()));
        let block_label = (|| {
            if probe.facts.suppression.is_some()
                || probe.facts.cursor.as_ref()?.slot != CursorSlot::BlockLabel
            {
                return None;
            }
            let fact = probe.facts.block_cursor.as_ref()?;
            let crate::pass::parser::BlockCursorRegion::Label(index) = fact.region else {
                return None;
            };
            let module = module?;
            let header = crate::scope_walk::selected_block_header(
                module,
                fact.head.as_str(),
                u32::MAX,
                |name| self.names.expression_provider(name),
            )?;
            if !header.matches_prefix(&fact.labels) {
                return None;
            }
            header.blocks.get(index)?.1.clone()
        })();
        let comptime_literals = crate::scope_walk::tooling_comptime_literals(&probe, module);
        (probe, candidates, block_label, comptime_literals)
    }
}

fn language_match(query: &str, target: &str) -> Option<FuzzyMatch> {
    if !query.is_empty()
        && query != "_"
        && crate::naming::starts_like_type_name(query)
            != crate::naming::is_type_reference_name(target)
    {
        return None;
    }
    fuzzy_match(query, target)
}

/// Keep the scope walk's lexical order while attaching declaration detail.
/// The kinds correspond 1:1.
fn scope_candidate_from_walk(candidate: crate::scope_walk::Candidate) -> ScopedBinding {
    ScopedBinding {
        label: candidate.label,
        kind: scope_kind_from_walk(candidate.kind),
        detail: None,
    }
}

fn scope_kind_from_walk(kind: crate::scope_walk::CandidateKind) -> ScopeKind {
    use crate::scope_walk::CandidateKind as WalkKind;
    match kind {
        WalkKind::Function => ScopeKind::Function,
        WalkKind::Variable => ScopeKind::Variable,
        WalkKind::Constant => ScopeKind::Constant,
        WalkKind::Type => ScopeKind::Type,
        WalkKind::TypeParameter => ScopeKind::TypeParameter,
        WalkKind::Module => ScopeKind::Module,
    }
}

/// The [`ScopeKind`] a declared item of `kind` presents as at an
/// expression position.
#[cfg(test)]
fn scope_kind_of_item(kind: ItemKind) -> Option<ScopeKind> {
    match kind {
        ItemKind::Fn
        | ItemKind::PureFn
        | ItemKind::HostFn
        | ItemKind::Macro
        | ItemKind::Op
        | ItemKind::Equiv => Some(ScopeKind::Function),
        ItemKind::Newtype | ItemKind::HostType | ItemKind::TypeAlias => Some(ScopeKind::Type),
        ItemKind::Binding => Some(ScopeKind::Variable),
        ItemKind::Literal => Some(ScopeKind::Constant),
    }
}

/// What kind of declaration an [`ItemEntry`] names. Mirrors the surface
/// [`crate::ast::Item`] variants the REPL surfaces as completion
/// candidates; the popup menu renders the [`kind_label`]-derived label
/// in its description column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Binding,
    Fn,
    PureFn,
    HostFn,
    Macro,
    HostType,
    Newtype,
    TypeAlias,
    Literal,
    Op,
    Equiv,
}

impl ItemKind {
    /// A short, stable machine tag for the item kind.
    fn tag(self) -> &'static str {
        match self {
            ItemKind::Binding => "let",
            ItemKind::Fn => "fn",
            ItemKind::PureFn => "pure fn",
            ItemKind::HostFn => "host fn",
            ItemKind::Macro => "macro",
            ItemKind::HostType => "host type",
            ItemKind::Newtype => "newtype",
            ItemKind::TypeAlias => "type",
            ItemKind::Literal => "literal",
            ItemKind::Op => "op",
            ItemKind::Equiv => "equiv",
        }
    }
}

/// The description-column label for an item of `kind` declared with the
/// given visibility. `pub fn` and `fn` differ on visibility (the detail
/// a reader scanning the menu most wants); the type-level and operator
/// kinds carry no visibility distinction in the label.
///
/// [`ItemKind::Op`] never reaches an [`ItemEntry`] — an `op` declaration
/// becomes an [`OperatorEntry`] instead — but the arm is spelled out so
/// the match stays exhaustive over [`ItemKind`].
fn kind_label(kind: ItemKind, vis_pub: bool) -> &'static str {
    match kind {
        ItemKind::Binding => "let",
        ItemKind::Fn if vis_pub => "pub fn",
        ItemKind::Fn => "fn",
        ItemKind::PureFn if vis_pub => "pub pure fn",
        ItemKind::PureFn => "pure fn",
        ItemKind::HostFn => "host fn",
        ItemKind::Macro => "macro",
        ItemKind::HostType => "host type",
        ItemKind::Newtype => "nominal type",
        ItemKind::TypeAlias => "type",
        ItemKind::Literal => "literal",
        ItemKind::Op => "op",
        ItemKind::Equiv => "equiv",
    }
}

/// One module the package defines — a [`CompletionShape::ModulePath`]
/// candidate. Carries summary metadata (item / import counts, loaded
/// status) the popup will render alongside the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleEntry {
    /// Slash module path (`pkg/main`).
    pub path: String,
    /// Number of top-level items the module declares (0 when the module
    /// isn't loaded, so its AST isn't in hand).
    pub item_count: usize,
    /// Number of `import` clauses the module carries (0 when not loaded).
    pub import_count: usize,
    /// Whether the module is currently loaded in the session.
    pub is_loaded: bool,
}

/// One declared item. Its local spelling depends on the current imports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEntry {
    /// The item's short (un-qualified) name.
    pub short_name: String,
    /// The `module.name` fully-qualified name.
    pub fqn: String,
    /// What kind of declaration this is.
    pub kind: ItemKind,
    /// Slash path of the module that declares the item.
    pub source_module: String,
    /// Whether the declaration is `pub`-exported.
    pub vis_pub: bool,
}

/// One operator declaration, identified by its complete tagged grammar and
/// provider. Declaration-query shapes offer it; value-query shapes do not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorEntry {
    /// The complete tagged grammar inserted by an operator query completion.
    pub grammar: String,
    /// The declaration signature, including its ordinary callable targets.
    pub signature: String,
    /// Slash path of the module that declares the operator.
    pub source_module: String,
}

/// One compiler-provided builtin imported by a loaded module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinEntry {
    pub name: String,
    pub module: crate::builtin_docs::BuiltinModule,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SelectorScope {
    current: Option<String>,
    loaded_modules: BTreeSet<String>,
    /// Provider, source selector and the local spellings introduced for it.
    imports: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    /// Expression aliases by declaration, after exact FQNs have taken priority.
    value_aliases: BTreeMap<String, Vec<String>>,
    definitions: BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameLookup {
    Declaration,
    Value,
    AllProviders,
}

/// The completion name set: the structured catalogue of everything the
/// REPL can offer in a command-argument position, split by what each
/// command shape consumes. The terminal refreshes it when a command
/// changes the session. The browser builds it on demand and reuses it
/// until a command replaces the session snapshot.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NameSet {
    /// Every module the package defines, loaded or not — the
    /// [`CompletionShape::ModulePath`] candidate pool.
    pub modules: Vec<ModuleEntry>,
    /// Every loaded module's declared items — the Name/FQN candidate
    /// pool.
    pub items: Vec<ItemEntry>,
    /// Every loaded module's operator bindings.
    pub operators: Vec<OperatorEntry>,
    /// Declaration selectors accept aliases unless an exact module path wins.
    pub(crate) aliases: std::collections::BTreeMap<String, String>,
    /// `None` is an unscoped standalone catalogue.
    pub(crate) selector_scope: Option<SelectorScope>,
    /// Compiler-provided names brought in by builtin module imports.
    pub builtins: Vec<BuiltinEntry>,
    /// The current module's source text, when the session has one — the
    /// module providing the prompt's outer lexical scope.
    /// `None` leaves only bindings introduced in the prompt itself.
    pub current_module_src: Option<String>,
    /// The same module snapshot as the input parser context, retained for
    /// source-local classification without reparsing its function bodies.
    pub(crate) expression_module: Option<Arc<crate::ast::Module<crate::ast::Surface>>>,
    /// Exact consumer-declared operator grammar for parsing live expressions in the
    /// current module. This is an opaque parser artifact, not a reconstruction
    /// from the completion-only [`OperatorEntry`] list.
    pub(crate) expression_parse_context: Option<Arc<ExpressionParseContext>>,
    /// Current lexical module bindings with import kind and visibility resolved
    /// against the session's exact loaded providers.
    pub(crate) expression_bindings: Option<Arc<[ScopedBinding]>>,
    /// Prompt values keep their checked type when a module-level function
    /// holds the initializer on their behalf.
    pub(crate) expression_values: crate::lsp::completion::PromptValueTypes,
    pub(crate) signatures: std::collections::BTreeMap<(String, String), Option<SignatureDetail>>,
    /// Internal owner of the prompt's public scratch label.
    pub(crate) scratch_owner: Option<String>,
    /// Exact loaded source snapshots reachable through current-module imports.
    pub(crate) expression_provider_sources: std::collections::BTreeMap<String, Arc<str>>,
    pub(crate) expression_operators: Option<Arc<[crate::ast::OperatorGrammar]>>,
}

impl NameSet {
    pub(crate) fn expression_provider(&self, name: &str) -> Option<crate::ast::Module> {
        let source = self.expression_provider_sources.get(name)?;
        let parsed = crate::pass::parser::parse_module_file_lazy(source).ok()?;
        (parsed.module.path.segments.join("/") == name).then_some(parsed.module)
    }

    /// The completion name set for `session`: every package-defined
    /// module (loaded or not, with counts + loaded status) plus each
    /// loaded module's items, operator bindings, the builtin names its
    /// builtin-module imports bring in, and the current module's source
    /// text for the AST scope-walk.
    pub fn from_session(session: &Session) -> NameSet {
        let loaded_paths: std::collections::BTreeSet<&str> = session.loaded_paths().collect();

        // The editor sees the file and the user's declarations together.
        // Keep the private imports and functions generated to check prompt
        // bindings out of suggestions, signature hints and highlighting.
        let extended = session.helpers().and_then(|local| {
            let mut active = session.module(session.current()?)?.clone();
            let declarations = local
                .original_scratch
                .as_ref()
                .unwrap_or(&local.module(local.current()?)?.module);
            active
                .module
                .items
                .extend(declarations.items.iter().cloned());
            Some(active)
        });
        let lookup = |path: &str| {
            extended
                .as_ref()
                .filter(|m| m.path == path)
                .or_else(|| session.module(path))
        };
        let binding = |path: &str, name: &str| {
            session.binding(path, name).or_else(|| {
                let local = session.helpers()?;
                if Some(path) == session.current() {
                    local.binding(local.current()?, name)
                } else {
                    None
                }
            })
        };

        let modules: Vec<ModuleEntry> = session
            .package_module_paths()
            .into_iter()
            .filter(|path| !session.is_scratch(path))
            .map(|path| {
                let is_loaded = loaded_paths.contains(path.as_str());
                let (item_count, import_count) = match lookup(&path) {
                    Some(m) => (m.module.items.len(), m.module.imports.len()),
                    None => (0, 0),
                };
                ModuleEntry {
                    path,
                    item_count,
                    import_count,
                    is_loaded,
                }
            })
            .collect();

        let mut items: Vec<ItemEntry> = Vec::new();
        let mut operators: Vec<OperatorEntry> = Vec::new();
        let mut signatures = std::collections::BTreeMap::new();
        let mut imports_intrinsics = false;
        let mut imports_comptime = false;
        for m in session.modules_in_load_order() {
            let m = lookup(&m.path).expect("loaded module");
            for entry in crate::doc_entry::documented_items_module(&m.module) {
                let Some(signature) = binding(&m.path, entry.name())
                    .map(|v| SignatureDetail::Text(v.signature.clone()))
                    .or_else(|| inspection_signature(&entry))
                else {
                    continue;
                };
                let key = (
                    session.module_label(&m.path).to_owned(),
                    entry.name().to_owned(),
                );
                signatures
                    .entry(key)
                    .and_modify(|value| *value = None)
                    .or_insert(Some(signature));
            }
            for item in &m.module.items {
                if let crate::ast::Item::FnDef(f) = item
                    && binding(&m.path, &f.name).is_some()
                {
                    items.push(ItemEntry {
                        short_name: f.name.clone(),
                        fqn: format!("{}.{}", session.module_label(&m.path), f.name),
                        kind: ItemKind::Binding,
                        source_module: session.module_label(&m.path).to_owned(),
                        vis_pub: false,
                    });
                } else {
                    collect_item(
                        session.module_label(&m.path),
                        item,
                        &mut items,
                        &mut operators,
                    );
                }
            }
            imports_intrinsics |= m
                .module
                .imports
                .iter()
                .any(|u| matches!(u.kind, crate::ast::ImportKind::Intrinsics));
            imports_comptime |= m
                .module
                .imports
                .iter()
                .any(|u| matches!(u.kind, crate::ast::ImportKind::Comptime));
        }
        let mut builtins = Vec::new();
        if imports_intrinsics {
            builtins.extend(
                crate::builtin_docs::docs_for_module(
                    crate::builtin_docs::BuiltinModule::Intrinsics,
                )
                .into_iter()
                .map(|doc| BuiltinEntry {
                    name: doc.name.to_owned(),
                    module: doc.module,
                }),
            );
        }
        if imports_comptime {
            builtins.extend(
                crate::builtin_docs::docs_for_module(crate::builtin_docs::BuiltinModule::Comptime)
                    .into_iter()
                    .map(|doc| BuiltinEntry {
                        name: doc.name.to_owned(),
                        module: doc.module,
                    }),
            );
        }

        let current_module_src = session.current().and_then(|current| {
            let entry = lookup(current)?;
            if extended.is_some() {
                return Some(crate::pretty::pretty_module(&entry.module));
            }
            if session.is_scratch(current)
                && let Some(original) = &session.original_scratch
            {
                return Some(crate::pretty::pretty_module(original));
            }
            session.source_of(&entry.file_path).map(str::to_owned)
        });
        let expression_parse_context = session.current().and_then(|current| {
            let module = &lookup(current)?.module;
            expression_parse_context(module).ok().map(Arc::new)
        });
        let expression_module = session
            .current()
            .and_then(|current| Some(Arc::new(lookup(current)?.module.clone())));
        let expression_operators = session.current().and_then(|current| {
            let module = &lookup(current)?.module;
            Some(Arc::from(crate::scope_walk::expression_operators(
                module,
                u32::MAX,
            )))
        });
        let expression_bindings = session.current().and_then(|current| {
            let module = &lookup(current)?.module;
            let mut bindings = crate::scope_walk::in_scope_candidates(module, u32::MAX);
            bindings.extend(crate::scope_walk::type_candidates(module, u32::MAX));
            let bindings: Vec<_> = bindings
                .into_iter()
                .filter_map(|mut candidate| {
                    if let crate::scope_walk::CandidateOrigin::Import {
                        provider, source, ..
                    } = &candidate.origin
                    {
                        let provider = &lookup(provider)?.module;
                        let mut entries = crate::doc_entry::documented_items_module(provider)
                            .into_iter()
                            .filter(|entry| entry.name() == source);
                        let entry = entries.next()?;
                        if entries.next().is_some()
                            || !crate::pass::resolve::is_visible(entry.visibility(), &module.path)
                        {
                            return None;
                        }
                        if let crate::doc_entry::DocEntry::LiteralAlias(_) = entry {
                            candidate.kind = crate::scope_walk::CandidateKind::Constant;
                        }
                    }
                    if matches!(
                        candidate.origin,
                        crate::scope_walk::CandidateOrigin::Declaration(_)
                    ) && binding(current, &candidate.label).is_some()
                    {
                        candidate.kind = crate::scope_walk::CandidateKind::Variable;
                    }
                    let detail = match &candidate.origin {
                        crate::scope_walk::CandidateOrigin::Import {
                            provider, source, ..
                        } => signatures
                            .get(&(provider.clone(), source.clone()))
                            .and_then(Clone::clone),
                        crate::scope_walk::CandidateOrigin::Declaration(_) => signatures
                            .get(&(
                                session.module_label(current).to_owned(),
                                candidate.label.clone(),
                            ))
                            .and_then(Clone::clone),
                        _ => None,
                    };
                    let mut projected = scope_candidate_from_walk(candidate);
                    projected.detail = detail;
                    Some(projected)
                })
                .collect();
            Some(Arc::from(bindings))
        });
        let mut expression_values = crate::lsp::completion::PromptValueTypes::new();
        let mut record_values = |scope: &Session, owner: &str| {
            let Some(key) = scope.scratch_key() else {
                return;
            };
            let Some(loaded) = scope.module(key) else {
                return;
            };
            for item in &loaded.module.items {
                if let crate::ast::Item::FnDef(f) = item
                    && scope.binding(key, &f.name).is_some()
                {
                    let ty = crate::pass::resolve::qualify_contract_type_in_module(
                        &f.ret,
                        &loaded.module,
                        &Default::default(),
                    );
                    expression_values
                        .entry(owner.to_owned())
                        .or_default()
                        .insert(f.name.clone(), ty);
                }
            }
        };
        if let Some(key) = session.scratch_key() {
            record_values(session, key);
        }
        if let Some(local) = session.helpers()
            && let Some(current) = session.current()
        {
            record_values(local, current);
        }
        let mut expression_provider_sources = std::collections::BTreeMap::new();
        let mut pending = session
            .current()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut visited = std::collections::HashSet::new();
        while let Some(path) = pending.pop() {
            if !visited.insert(path.clone()) {
                continue;
            }
            let Some(loaded) = lookup(&path) else {
                continue;
            };
            for import in &loaded.module.imports {
                match &import.kind {
                    crate::ast::ImportKind::Selective { from, .. } => {
                        pending.push(from.segments.join("/"))
                    }
                    crate::ast::ImportKind::Qualified { path, .. } => {
                        pending.push(path.segments.join("/"))
                    }
                    _ => {}
                }
            }
            // The checked inspection snapshot makes private scratch
            // declarations visible through the temporary import, without
            // exposing generated initializers.
            let provider = if session.is_scratch(&path) {
                session.expression_scope()
            } else {
                session
            };
            if session.current() != Some(path.as_str())
                && let Some(source) = provider.source_of(&loaded.file_path)
            {
                expression_provider_sources.insert(path, Arc::from(source));
            }
        }

        let mut aliases = std::collections::BTreeMap::new();
        let mut selector_scope = SelectorScope {
            loaded_modules: loaded_paths
                .iter()
                .map(|path| session.module_label(path).to_owned())
                .collect(),
            ..SelectorScope::default()
        };
        if let Some(current) = session.current().and_then(lookup) {
            selector_scope.current = Some(session.module_label(&current.path).to_owned());
            let prompt = session
                .helpers()
                .or_else(|| session.is_scratch(&current.path).then_some(session));
            if let Some(local) = prompt.and_then(|s| s.module(s.current()?)) {
                selector_scope.definitions.extend(
                    local
                        .module
                        .items
                        .iter()
                        .flat_map(super::scratch::declared_names)
                        .filter(|name| !name.contains(char::is_whitespace)),
                );
            }
            let exact: BTreeSet<_> = items.iter().map(|it| it.fqn.as_str()).collect();
            for import in &current.module.imports {
                match &import.kind {
                    crate::ast::ImportKind::Qualified { path, alias, .. } => {
                        let key = path.segments.join("/");
                        let owner = session.module_label(&key);
                        if !selector_scope.loaded_modules.contains(alias) {
                            aliases.insert(alias.clone(), owner.to_owned());
                        }
                        // Unlike declaration queries, :t and :pure fall back to
                        // the ordinary expression scope when no exact item exists.
                        let Some(provider) = session
                            .expression_scope()
                            .module(&key)
                            .or_else(|| lookup(&key))
                        else {
                            continue;
                        };
                        for value in crate::scope_walk::qualified_candidates(
                            &current.module,
                            &[crate::ast::PathSegment::new(alias.clone(), import.span)],
                            crate::pass::parser::CursorSlot::Value,
                            &[&provider.module],
                        ) {
                            let label = format!("{alias}.{}", value.label);
                            if !exact.contains(label.as_str()) {
                                selector_scope
                                    .value_aliases
                                    .entry(format!("{owner}.{}", value.label))
                                    .or_default()
                                    .push(label);
                            }
                        }
                    }
                    crate::ast::ImportKind::Selective { from, items } => {
                        let provider = session.module_label(&from.segments.join("/")).to_owned();
                        let selectors = selector_scope.imports.entry(provider).or_default();
                        for item in items {
                            let local = match item {
                                crate::ast::ImportItem::Name { .. } => {
                                    item.as_local_name().unwrap().to_owned()
                                }
                                crate::ast::ImportItem::OperatorPattern {
                                    grammar, alias, ..
                                } => alias
                                    .as_ref()
                                    .map_or(grammar, |alias| &alias.local)
                                    .render(),
                            };
                            selectors
                                .entry(super::commands::selector_name(item))
                                .or_default()
                                .insert(local);
                        }
                    }
                    _ => {}
                }
            }
        }
        NameSet {
            modules,
            items,
            operators,
            aliases,
            selector_scope: Some(selector_scope),
            builtins,
            current_module_src,
            expression_module,
            expression_parse_context,
            expression_bindings,
            expression_values,
            signatures,
            scratch_owner: session.scratch_key().map(str::to_owned),
            expression_provider_sources,
            expression_operators,
        }
    }

    /// Module-path candidates fuzzy-matching `query`, sorted best match
    /// first. The description column shows the loaded module's item /
    /// import counts, or that an unloaded module is available to load.
    fn module_candidates(&self, query: &str) -> Vec<Candidate> {
        let mut scored: Vec<ScoredCandidate> = Vec::new();
        for m in &self.modules {
            let Some(fm) = fuzzy_match(query, &m.path) else {
                continue;
            };
            let desc = if m.is_loaded {
                format!(
                    "module ({} items, {} imports)",
                    m.item_count, m.import_count
                )
            } else {
                "module (available to load)".to_owned()
            };
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label: m.path.clone(),
                    kind: CandidateKind::Module,
                    description: Some(desc),
                    match_indices: fm.indices,
                },
            });
        }
        rank(scored)
    }

    /// `:which` searches declarations by their original spelling. The
    /// other views resolve a short name in the current module.
    fn short_selectors<'a>(
        &'a self,
        owner: &str,
        source: &'a str,
        global: bool,
    ) -> impl Iterator<Item = &'a str> {
        let scope = self.selector_scope.as_ref().filter(|_| !global);
        let declared = scope.is_none_or(|scope| scope.current.as_deref() == Some(owner));
        let imported = scope.and_then(|scope| scope.imports.get(owner)?.get(source));
        declared
            .then_some(source)
            .into_iter()
            .chain(imported.into_iter().flatten().map(String::as_str))
    }

    /// Name / FQN candidates fuzzy-matching `query`, sorted best match
    /// first — the `:t` / `:pure` pool. Operators are **not**
    /// included.
    fn name_candidates(&self, query: &str) -> Vec<Candidate> {
        rank(self.name_scored(query, NameLookup::Value))
    }

    /// The scored (unsorted) name / FQN candidates — shared with the
    /// operator- and builtin-aware pools, which append their extra
    /// candidates before the single final sort so the kinds interleave
    /// by score rather than trailing as separate blocks.
    fn name_scored(&self, query: &str, lookup: NameLookup) -> Vec<ScoredCandidate> {
        let mut scored: Vec<ScoredCandidate> = Vec::new();
        for it in &self.items {
            let desc = self
                .signatures
                .get(&(it.source_module.clone(), it.short_name.clone()))
                .and_then(|value| value.as_ref())
                .map_or_else(
                    || kind_label(it.kind, it.vis_pub).to_owned(),
                    |signature| signature.label().to_owned(),
                );
            let desc = format!("{desc} — {}", it.source_module);
            let values = self
                .selector_scope
                .as_ref()
                .filter(|_| lookup == NameLookup::Value);
            for label in self
                .short_selectors(
                    &it.source_module,
                    &it.short_name,
                    lookup == NameLookup::AllProviders,
                )
                .map(str::to_owned)
                .chain(std::iter::once(it.fqn.clone()))
                .chain(
                    self.aliases
                        .iter()
                        .filter(|(_, provider)| values.is_none() && *provider == &it.source_module)
                        .map(|(alias, _)| format!("{alias}.{}", it.short_name)),
                )
                .chain(
                    values
                        .and_then(|scope| scope.value_aliases.get(&it.fqn))
                        .into_iter()
                        .flatten()
                        .cloned(),
                )
            {
                if let Some(fm) = fuzzy_match(query, &label) {
                    scored.push(ScoredCandidate {
                        score: fm.score,
                        candidate: Candidate {
                            label,
                            kind: CandidateKind::Item(it.kind),
                            description: Some(desc.clone()),
                            match_indices: fm.indices,
                        },
                    });
                }
            }
        }
        scored
    }

    /// Name / FQN / operator candidates for `:signature` / `:source`,
    /// sorted best match first.
    fn name_fqn_op_candidates(&self, query: &str) -> Vec<Candidate> {
        let mut scored = self.name_scored(query, NameLookup::Declaration);
        scored.extend(self.operator_scored(query, false));
        rank(scored)
    }

    /// Name / FQN / operator / builtin candidates for `:doc`.
    fn name_fqn_op_builtin_candidates(&self, query: &str, global: bool) -> Vec<Candidate> {
        let mut scored = self.name_scored(
            query,
            if global {
                NameLookup::AllProviders
            } else {
                NameLookup::Declaration
            },
        );
        scored.extend(self.operator_scored(query, global));
        scored.extend(self.builtin_scored(query));
        if global {
            // A single insertion searches every declaring module. Showing
            // any one signature would attribute the selection to that owner.
            let mut seen = BTreeMap::new();
            let mut unique: Vec<ScoredCandidate> = Vec::new();
            for item in scored {
                match seen.entry(item.candidate.label.clone()) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(unique.len());
                        unique.push(item);
                    }
                    std::collections::btree_map::Entry::Occupied(entry) => {
                        let candidate = &mut unique[*entry.get()].candidate;
                        candidate.kind = CandidateKind::Declaration;
                        candidate.description = Some("declared by several modules".to_owned());
                    }
                }
            }
            return rank(unique);
        }
        // :doc resolves a loaded module or its alias before a declaration.
        if let Some(scope) = &self.selector_scope {
            for item in &mut scored {
                let label = &item.candidate.label;
                if scope.loaded_modules.contains(label) || self.aliases.contains_key(label) {
                    item.candidate.kind = CandidateKind::Module;
                    item.candidate.description = Some(format!(
                        "module {}",
                        self.aliases.get(label).unwrap_or(label)
                    ));
                }
            }
        }
        rank(scored)
    }

    fn operator_scored(&self, query: &str, global: bool) -> Vec<ScoredCandidate> {
        let mut scored = Vec::new();
        for op in &self.operators {
            let mut labels = vec![super::commands::qualified_selector(
                &op.source_module,
                &op.grammar,
            )];
            labels.extend(
                self.aliases
                    .iter()
                    .filter(|(_, provider)| *provider == &op.source_module)
                    .map(|(alias, _)| super::commands::qualified_selector(alias, &op.grammar)),
            );
            labels.extend(
                self.short_selectors(&op.source_module, &op.grammar, global)
                    .map(str::to_owned),
            );
            for label in labels {
                if let Some(fm) = fuzzy_match(query, &label) {
                    let desc = op.signature.clone();
                    scored.push(ScoredCandidate {
                        score: fm.score,
                        candidate: Candidate {
                            label,
                            kind: CandidateKind::Operator,
                            description: Some(desc),
                            match_indices: fm.indices,
                        },
                    });
                }
            }
        }
        scored
    }

    fn prompt_definitions(&self, word: &str, before: &str, after: &str) -> Vec<Candidate> {
        if before.is_empty() && word.starts_with('-') && "-r".starts_with(word) {
            return vec![Candidate {
                label: "-r".to_owned(),
                kind: CandidateKind::Flag,
                description: Some("also remove dependent definitions".to_owned()),
                match_indices: Vec::new(),
            }];
        }
        let Some(scope) = &self.selector_scope else {
            return Vec::new();
        };
        if !matches!(before, "" | "-r") || !after.is_empty() {
            return Vec::new();
        }
        rank(
            scope
                .definitions
                .iter()
                .filter_map(|name| {
                    let matched = fuzzy_match(word, name)?;
                    Some(ScoredCandidate {
                        score: matched.score,
                        candidate: Candidate {
                            label: name.clone(),
                            kind: CandidateKind::Declaration,
                            description: Some("prompt definition".to_owned()),
                            match_indices: matched.indices,
                        },
                    })
                })
                .collect(),
        )
    }

    fn builtin_scored(&self, query: &str) -> Vec<ScoredCandidate> {
        let mut scored = Vec::new();
        for builtin in &self.builtins {
            let Some(fm) = fuzzy_match(query, &builtin.name) else {
                continue;
            };
            let desc = format!(
                "{} — {}",
                builtin_completion_label(builtin.module),
                builtin.module.name()
            );
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label: builtin.name.clone(),
                    kind: CandidateKind::Builtin,
                    description: Some(desc),
                    match_indices: fm.indices,
                },
            });
        }
        scored
    }
}

fn builtin_completion_label(module: crate::builtin_docs::BuiltinModule) -> &'static str {
    match module {
        crate::builtin_docs::BuiltinModule::Intrinsics => "intrinsic",
        crate::builtin_docs::BuiltinModule::Comptime => "compile-time helper",
    }
}

fn inspection_signature(entry: &crate::doc_entry::DocEntry<'_>) -> Option<SignatureDetail> {
    use crate::doc_entry::DocEntry;
    use crate::lsp::signature_help::{source_function_label, source_host_label};
    use SignatureDetail::{Callable, Text};

    Some(match entry {
        DocEntry::Fn(def) => Callable(Arc::new(source_function_label(def))),
        DocEntry::RecFn(def) => Callable(Arc::new(source_function_label(def))),
        DocEntry::HostFn(def) => Callable(Arc::new(source_host_label(def))),
        DocEntry::Macro(def) => Text(format!(
            "macro {}: {}",
            def.name,
            crate::pretty::pretty_type(&def.call_ty)
        )),
        DocEntry::TypeAlias(_, Some(_))
        | DocEntry::Newtype(_, Some(_))
        | DocEntry::Labels(..)
        | DocEntry::LabelNominal { .. } => return None,
        _ => Text(entry.signature()),
    })
}

/// Classify one Surface item into the structured completion entries it
/// contributes.
///
/// Fixed and variadic operators use their complete tagged grammar and shared
/// documentation signature. Other named declarations produce item entries.
fn collect_item(
    module_path: &str,
    item: &crate::ast::Item<crate::ast::Surface>,
    items: &mut Vec<ItemEntry>,
    operators: &mut Vec<OperatorEntry>,
) {
    use crate::ast::Item;

    if matches!(item, Item::Op(_, _) | Item::VariadicOperator(_, _)) {
        for entry in crate::doc_entry::documented_entries_for_item(item) {
            operators.push(OperatorEntry {
                grammar: entry.name().to_owned(),
                signature: entry.signature(),
                source_module: module_path.to_owned(),
            });
        }
        return;
    }

    let (name, kind, vis_pub) = match item {
        Item::FnDef(d) => (
            d.name.as_str(),
            if d.purity == crate::ast::Purity::Pure {
                ItemKind::PureFn
            } else {
                ItemKind::Fn
            },
            d.vis.is_pub(),
        ),
        Item::RecGroup(g, _) => {
            for d in &g.members {
                items.push(ItemEntry {
                    short_name: d.name.clone(),
                    fqn: format!("{module_path}.{}", d.name),
                    kind: ItemKind::Fn,
                    source_module: module_path.to_owned(),
                    vis_pub: d.vis.is_pub(),
                });
            }
            return;
        }
        Item::TypeRecGroup(group) => {
            for member in &group.members {
                let (name, kind, vis_pub) = match member {
                    crate::ast::TypeRecMember::TypeAlias(alias) => {
                        (alias.name.as_str(), ItemKind::TypeAlias, alias.vis.is_pub())
                    }
                    crate::ast::TypeRecMember::Newtype(newtype) => (
                        newtype.name.as_str(),
                        ItemKind::Newtype,
                        newtype.vis.is_pub(),
                    ),
                    crate::ast::TypeRecMember::Labels(labels, _) => {
                        collect_nominal_entries(module_path, labels, items);
                        let Some(name) = labels.type_alias_name.as_deref() else {
                            continue;
                        };
                        (name, ItemKind::TypeAlias, labels.vis.is_pub())
                    }
                };
                items.push(ItemEntry {
                    short_name: name.to_owned(),
                    fqn: format!("{module_path}.{name}"),
                    kind,
                    source_module: module_path.to_owned(),
                    vis_pub,
                });
            }
            return;
        }
        Item::Newtype(n) => (n.name.as_str(), ItemKind::Newtype, n.vis.is_pub()),
        Item::TypeAlias(a) => (a.name.as_str(), ItemKind::TypeAlias, a.vis.is_pub()),
        Item::LiteralAlias(l, _) => (l.name.as_str(), ItemKind::Literal, l.vis.is_pub()),
        Item::Equiv(e, _) => (e.name.as_str(), ItemKind::Equiv, false),
        Item::Macro(s, _) => (s.name.as_str(), ItemKind::Macro, s.vis.is_pub()),
        Item::HostType(h) => (h.name.as_str(), ItemKind::HostType, true),
        Item::HostFn(h) => (h.name.as_str(), ItemKind::HostFn, true),
        Item::Labels(t, _) => {
            collect_nominal_entries(module_path, t, items);
            match &t.type_alias_name {
                Some(n) => (n.as_str(), ItemKind::TypeAlias, t.vis.is_pub()),
                None => return,
            }
        }
        Item::Op(_, _) => return,
        Item::VariadicOperator(_, _) => return,
    };
    items.push(ItemEntry {
        short_name: name.to_owned(),
        fqn: format!("{module_path}.{name}"),
        kind,
        source_module: module_path.to_owned(),
        vis_pub,
    });
}

fn collect_nominal_entries(module: &str, labels: &crate::ast::Labels, items: &mut Vec<ItemEntry>) {
    for entry in labels.entries.iter() {
        let name = entry.name.clone();
        items.push(ItemEntry {
            fqn: format!("{module}.{name}"),
            short_name: name,
            kind: ItemKind::Newtype,
            source_module: module.to_owned(),
            vis_pub: labels.vis.is_pub(),
        });
    }
}

/// A [`Candidate`] paired with its fuzzy-match score, the intermediate
/// the candidate builders collect before [`rank`] sorts them.
struct ScoredCandidate {
    score: i64,
    candidate: Candidate,
}

/// A fuzzy match of a query against a candidate: the ranking `score`
/// (higher is better) and the `indices` — the **char positions** in the
/// candidate the query matched, for the menu's highlighting.
struct FuzzyMatch {
    score: i64,
    indices: Vec<usize>,
}

/// The score-only form of [`fuzzy_match`] — the tier and ranking
/// assertions read more clearly against a bare score than against the
/// score-plus-indices struct.
#[cfg(test)]
fn fuzzy_score(query: &str, target: &str) -> Option<i64> {
    fuzzy_match(query, target).map(|m| m.score)
}

/// The base score of each match tier. The 20-point gaps leave room for a
/// within-tier bonus that can never push a candidate into the next tier.
const PREFIX_BASE: i64 = 100;
const CI_PREFIX_BASE: i64 = 80;
const SUBSTRING_BASE: i64 = 60;
const SUBSEQUENCE_BASE: i64 = 40;

/// The largest within-tier bonus. Bounded one below the 20-point gap
/// between adjacent tiers, so a bonus can never push a candidate up into
/// the next tier.
const MAX_TIER_BONUS: i64 = 19;

/// Score `target` against `query` and record the matched char positions,
/// returning [`None`] when `query` does not match at all. The tiers,
/// strongest first:
///
/// - **Exact prefix** (`fac` in `factorial`) — `PREFIX_BASE + len`.
/// - **Case-insensitive prefix** (`Fac` in `factorial`) —
///   `CI_PREFIX_BASE + len`.
/// - **Substring**, case-insensitive (`i32` in `add_i32`) —
///   `SUBSTRING_BASE + position-bonus`, earlier occurrences scoring
///   higher.
/// - **Subsequence**, case-insensitive (`ai3` in `add_i32`) —
///   `SUBSEQUENCE_BASE + adjacency-bonus`, tighter runs scoring higher.
///
/// `len` is the query's char count, so a longer exact prefix outranks a
/// shorter one. Every bonus is bounded by [`MAX_TIER_BONUS`] below the
/// gap to the next tier, so the tiers never cross. An empty query
/// matches everything at a flat baseline, with no matched indices.
fn fuzzy_match(query: &str, target: &str) -> Option<FuzzyMatch> {
    if query.is_empty() {
        return Some(FuzzyMatch {
            score: SUBSEQUENCE_BASE,
            indices: Vec::new(),
        });
    }

    let query_len = query.chars().count() as i64;
    let target_lower = target.to_lowercase();
    let query_lower = query.to_lowercase();

    if target.starts_with(query) {
        return Some(FuzzyMatch {
            score: PREFIX_BASE + query_len,
            indices: (0..query.chars().count()).collect(),
        });
    }
    if target_lower.starts_with(&query_lower) {
        return Some(FuzzyMatch {
            score: CI_PREFIX_BASE + query_len,
            indices: (0..query.chars().count()).collect(),
        });
    }

    if let Some(byte_pos) = target_lower.find(&query_lower) {
        let char_pos = target_lower[..byte_pos].chars().count();
        let position_bonus = (MAX_TIER_BONUS - char_pos as i64).max(1);
        let indices = (char_pos..char_pos + query.chars().count()).collect();
        return Some(FuzzyMatch {
            score: SUBSTRING_BASE + position_bonus,
            indices,
        });
    }

    subsequence_match(&query_lower, target)
}

/// Match `query_lower` (already lower-cased) as a subsequence of
/// `target`, case-insensitively: each query char must appear in `target`
/// in order. Returns the matched char positions and a score of
/// `SUBSEQUENCE_BASE` plus an adjacency bonus — the count of matched
/// chars that immediately follow the previous match. The bonus is
/// bounded below the subsequence → substring gap.
fn subsequence_match(query_lower: &str, target: &str) -> Option<FuzzyMatch> {
    let mut indices: Vec<usize> = Vec::new();
    let mut adjacency: i64 = 0;
    let mut query_chars = query_lower.chars().peekable();
    let mut next = query_chars.next();
    let mut last_matched: Option<usize> = None;

    for (char_pos, ch) in target.chars().enumerate() {
        let Some(q) = next else {
            break;
        };
        if ch.to_lowercase().eq(q.to_lowercase()) {
            if last_matched == Some(char_pos.wrapping_sub(1)) {
                adjacency += 1;
            }
            indices.push(char_pos);
            last_matched = Some(char_pos);
            next = query_chars.next();
        }
    }

    if next.is_none() {
        let bonus = adjacency.min(MAX_TIER_BONUS);
        Some(FuzzyMatch {
            score: SUBSEQUENCE_BASE + bonus,
            indices,
        })
    } else {
        None
    }
}

/// Sort scored candidates best match first (higher score earlier) and
/// drop the scores. The sort is **stable**, so equal-score candidates
/// keep their insertion order — items before their FQNs, declaration
/// order within a module — the tie-break a reader scanning the menu
/// expects.
fn rank(mut scored: Vec<ScoredCandidate>) -> Vec<Candidate> {
    scored.sort_by_key(|s| std::cmp::Reverse(s.score));
    scored.into_iter().map(|s| s.candidate).collect()
}

/// The byte offset at which the whitespace-delimited word under the
/// cursor starts: one past the last whitespace before `pos`, or 0 when
/// the cursor's word is the first on the line.
pub(crate) fn word_start(line: &str, pos: usize) -> usize {
    line[..pos]
        .rsplit_once(char::is_whitespace)
        .map_or(0, |(_, word)| pos - word.len())
}

/// The first whitespace-delimited token on `line`, with any leading `:`
/// stripped. Used to recover the command word for the shape lookup.
pub(crate) fn first_token(line: &str) -> &str {
    let trimmed = line.trim_start();
    let tok = trimmed
        .split_once(char::is_whitespace)
        .map(|(w, _)| w)
        .unwrap_or(trimmed);
    tok.strip_prefix(':').unwrap_or(tok)
}

/// The `:command` candidates fuzzy-matching `word`, sorted best match
/// first. Each candidate's description is the command's one-line `:help`
/// summary, looked up by the canonical name the spelling folds onto (so
/// a short synonym shows the same summary as its long form).
fn command_candidates_ranked(word: &str) -> Vec<Candidate> {
    let mut scored: Vec<ScoredCandidate> = Vec::new();
    for c in all_command_spellings() {
        let Some(fm) = fuzzy_match(word, &c) else {
            continue;
        };
        let canonical = canonical_name(c.strip_prefix(':').unwrap_or(&c));
        let desc = command_summary(canonical).map(str::to_owned);
        scored.push(ScoredCandidate {
            score: fm.score,
            candidate: Candidate {
                label: c,
                kind: CandidateKind::Command,
                description: desc,
                match_indices: fm.indices,
            },
        });
    }
    rank(scored)
}

fn is_declaration_selector(shape: CompletionShape) -> bool {
    matches!(
        shape,
        CompletionShape::NameFqnOrOp | CompletionShape::NameFqnOpOrBuiltin
    )
}

/// Return the argument kind and the furthest byte a replacement can
/// touch. Even without intervening spaces, a comment ends the name.
fn argument_completion(line: &str, pos: usize) -> (CompletionShape, usize) {
    let shape = completion_shape(canonical_name(first_token(line)));
    if shape != CompletionShape::NameOrFqn {
        return (shape, line.len());
    }
    let start = expression_start(line);
    let Ok((tokens, trailing)) = crate::pass::lexer::lex_with_trailing(&line[start..]) else {
        return (CompletionShape::Expression, line.len());
    };
    if !may_be_bare_name(&tokens) {
        return (CompletionShape::Expression, line.len());
    }
    let cursor = pos.saturating_sub(start) as u32;
    if crate::pass::parser::lexical_suppression(&tokens, &trailing, cursor).is_some() {
        return (CompletionShape::None, pos);
    }
    let mut end = cursor;
    for token in tokens.iter().skip_while(|t| t.span.end <= cursor) {
        if token.span.start > end {
            break;
        }
        end = token.span.end;
    }
    (shape, start + end as usize)
}

/// Whether `canonical_command` accepts the `-v` (verbose-signature)
/// flag — `:ls` and `:scope`.
fn command_takes_verbose_flag(canonical_command: &str) -> bool {
    matches!(canonical_command, "ls" | "scope")
}

/// The `-v` flag candidate, offered when the user opens a flag word at a
/// `:ls` / `:scope` argument position.
fn verbose_flag_candidates(word: &str) -> Vec<Candidate> {
    if "-v".starts_with(word) {
        vec![Candidate {
            label: "-v".to_owned(),
            kind: CandidateKind::Flag,
            description: Some("show full signatures".to_owned()),
            match_indices: Vec::new(),
        }]
    } else {
        Vec::new()
    }
}

/// The candidates and replacement span for the cursor at byte `pos` in
/// `line`. Command / argument completion draws on `names`; the
/// no-candidate shapes and unrecognized commands yield nothing.
pub fn complete(names: &NameSet, scope: &dyn ScopeProvider, line: &str, pos: usize) -> Completion {
    // reedline's `only_buffer_difference` menu can call back with an
    // empty `line` paired with the full cursor offset on a no-change
    // repaint, so `pos > line.len()` is within contract. Clamp first.
    let pos = line.floor_char_boundary(pos.min(line.len()));
    let trimmed = line.trim_start();

    // An empty prompt offers the `:command` table for discovery; any
    // other bare (non-`:`) line is a bare-input query whose cursor
    // completes to the identifiers in scope (no Kio expression begins
    // with `:`).
    if trimmed.is_empty() {
        return Completion {
            replace: pos..pos,
            candidates: command_candidates_ranked(""),
        };
    }
    if !trimmed.starts_with(':') {
        return identifier_completion(scope, line, pos);
    }
    let command_start = line.len() - trimmed.len();
    let command_end = command_start + trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    if pos <= command_end {
        let start = command_start.min(pos);
        return Completion {
            replace: start..command_end,
            candidates: command_candidates_ranked(&line[start..pos]),
        };
    }

    let mut word_start = word_start(line, pos);
    let (shape, limit) = argument_completion(line, pos);
    let declaration = is_declaration_selector(shape);
    if declaration && pos > command_end {
        word_start =
            command_end + line[command_end..].len() - line[command_end..].trim_start().len();
        word_start = word_start.min(pos);
    }
    let word = &line[word_start..pos];
    let replace = word_start..if declaration && word_start > 0 {
        line.trim_end().len().max(pos)
    } else {
        line[pos..limit]
            .find(char::is_whitespace)
            .map_or(limit, |end| pos + end)
    };

    // The `-v` flag of `:ls` / `:scope`.
    if word.starts_with('-') && command_takes_verbose_flag(canonical_name(first_token(line))) {
        return Completion {
            replace,
            candidates: verbose_flag_candidates(word),
        };
    }

    let candidates = match shape {
        // `:normalize <expr>` completes its argument to in-scope
        // identifiers, exactly as a bare expression line does.
        CompletionShape::Expression => return identifier_completion(scope, line, pos),
        CompletionShape::None => Vec::new(),
        CompletionShape::ModulePath => names.module_candidates(word),
        CompletionShape::PromptDefinition => names.prompt_definitions(
            word,
            line[command_end..word_start].trim(),
            line[replace.end..].trim(),
        ),
        CompletionShape::NameOrFqn => names.name_candidates(word),
        CompletionShape::NameFqnOrOp => names.name_fqn_op_candidates(word),
        CompletionShape::NameFqnOpOrBuiltin => {
            names.name_fqn_op_builtin_candidates(word, canonical_name(first_token(line)) == "which")
        }
    };
    Completion {
        replace,
        candidates,
    }
}

/// The in-scope identifier candidates for the cursor at byte `pos` in an
/// expression position (a bare prompt line, or a `:normalize` argument),
/// fuzzy-ranked against the identifier under the cursor. Draws the scope
/// through the [`ScopeProvider`] seam.
fn identifier_completion(scope: &dyn ScopeProvider, line: &str, pos: usize) -> Completion {
    let (expr_start, rel_cursor, _) = expression_target(line, pos);
    let expr = &line[expr_start..];
    let mut completion = if expr_start == 0 {
        scope.prompt_completion(expr, rel_cursor)
    } else {
        scope.completion(expr, rel_cursor)
    };
    completion.replace = completion.replace.start + expr_start..completion.replace.end + expr_start;
    completion
}

fn scope_completion(
    scope: &(impl ScopeProvider + ?Sized),
    expr: &str,
    cursor: usize,
) -> Completion {
    let start = ident_start(expr, cursor);
    let prefix = &expr[start..cursor];
    let mut scored: Vec<ScoredCandidate> = Vec::new();
    for candidate in scope.in_scope(expr, cursor) {
        if let Some(fm) = fuzzy_match(prefix, &candidate.label) {
            scored.push(ScoredCandidate {
                score: fm.score,
                candidate: Candidate {
                    label: candidate.label,
                    kind: CandidateKind::Identifier(candidate.kind),
                    description: Some(
                        candidate
                            .detail
                            .unwrap_or_else(|| candidate.kind.description().to_owned()),
                    ),
                    match_indices: fm.indices,
                },
            });
        }
    }
    Completion {
        replace: start..cursor,
        candidates: rank(scored),
    }
}

/// Resolve an expression-position cursor into `(expr_start, rel_cursor,
/// replace)`: the byte where the expression begins in `line`, the
/// cursor's offset within that expression, and the byte range in `line`
/// the identifier under the cursor occupies (what an accepted candidate
/// replaces). The ghost-text hinter reuses it to build its strict-prefix
/// pool.
pub(crate) fn expression_target(line: &str, pos: usize) -> (usize, usize, Range<usize>) {
    let expr_start = expression_start(line).min(pos);
    let expr = &line[expr_start..];
    let rel_cursor = pos - expr_start;
    let rel_ident_start = ident_start(expr, rel_cursor);
    let replace = (expr_start + rel_ident_start)..pos;
    (expr_start, rel_cursor, replace)
}

/// The start of the expression the REPL will parse: the whole bare input, or
/// an argument of a command that accepts expressions. Entity/path-only commands
/// do not gain expression parsing merely because their argument resembles Kio
/// syntax.
pub(crate) fn expression_input_start(line: &str) -> Option<usize> {
    let lead = line.len() - line.trim_start().len();
    let rest = &line[lead..];
    if !rest.starts_with(':') {
        return Some(0);
    }
    let command_end = rest.find(char::is_whitespace)?;
    let spelling = &rest[1..command_end];
    if !command_mode(canonical_name(spelling)).is_some_and(CommandMode::accepts_expression) {
        return None;
    }
    let (start, _, _) = expression_target(line, line.len());
    (start < line.len()).then_some(start)
}

/// The byte where the expression begins in `line`: 0 for a bare prompt
/// line (the whole line is the expression), or one past the command word
/// and the whitespace after it for a `:command <expr>` line.
fn expression_start(line: &str) -> usize {
    let lead = line.len() - line.trim_start().len();
    let rest = &line[lead..];
    if !rest.starts_with(':') {
        return 0;
    }
    match rest.find(char::is_whitespace) {
        None => line.len(),
        Some(rel_ws) => {
            let after_word = lead + rel_ws;
            match line[after_word..].find(|c: char| !c.is_whitespace()) {
                Some(off) => after_word + off,
                None => line.len(),
            }
        }
    }
}

/// The byte offset where the run of identifier characters ending at byte
/// `pos` in `s` begins — the identifier the cursor sits at the end of, or
/// `pos` itself when the char before the cursor is not an identifier
/// character.
fn ident_start(s: &str, pos: usize) -> usize {
    let mut start = pos;
    for (i, c) in s[..pos].char_indices().rev() {
        if is_ident_char(c) {
            start = i;
        } else {
            break;
        }
    }
    start
}

pub(crate) fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_name_matching_preserves_reserved_reference_roles() {
        for (query, target) in [
            ("__Ty", "__Type__"),
            ("___Ty", "___Type_name__"),
            ("_It", "_Item_type__"),
            ("item1_value2", "item1_value2"),
            ("__it", "__item_value"),
        ] {
            assert!(language_match(query, target).is_some(), "{query}: {target}");
        }
        for (query, target) in [
            ("__ty", "__Type__"),
            ("__Ty", "__type__"),
            ("_it", "_Item_type__"),
            ("_It", "_item_type__"),
        ] {
            assert!(language_match(query, target).is_none(), "{query}: {target}");
        }
    }

    /// Build a small `NameSet`: one loaded module `pkg/a` declaring a
    /// `fn foo` and a `fn bar`, an unloaded module `pkg/b`, and one
    /// operator `+` binding `add`.
    fn sample_set() -> NameSet {
        NameSet {
            modules: vec![
                ModuleEntry {
                    path: "pkg/a".to_owned(),
                    item_count: 2,
                    import_count: 1,
                    is_loaded: true,
                },
                ModuleEntry {
                    path: "pkg/b".to_owned(),
                    item_count: 0,
                    import_count: 0,
                    is_loaded: false,
                },
            ],
            items: vec![
                ItemEntry {
                    short_name: "foo".to_owned(),
                    fqn: "pkg/a.foo".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "pkg/a".to_owned(),
                    vis_pub: true,
                },
                ItemEntry {
                    short_name: "bar".to_owned(),
                    fqn: "pkg/a.bar".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "pkg/a".to_owned(),
                    vis_pub: false,
                },
            ],
            operators: vec![OperatorEntry {
                grammar: "op _ + __".to_owned(),
                signature: "op _ + __ { impl add }".to_owned(),
                source_module: "pkg/a".to_owned(),
            }],
            ..NameSet::default()
        }
    }

    /// `complete` over `names`, using the coarse [`CatalogFixture`]
    /// for the in-scope identifier source.
    fn run(names: &NameSet, line: &str, pos: usize) -> Completion {
        let provider = CatalogFixture::new(names);
        complete(names, &provider, line, pos)
    }

    /// The replacement values `complete` offers for `line` with the
    /// cursor at its end.
    fn values(names: &NameSet, line: &str) -> Vec<String> {
        run(names, line, line.len())
            .candidates
            .into_iter()
            .map(|c| c.label)
            .collect()
    }

    /// The description offered for the first candidate whose label
    /// equals `value` when completing `line`.
    fn description_for(names: &NameSet, line: &str, value: &str) -> Option<String> {
        run(names, line, line.len())
            .candidates
            .into_iter()
            .find(|c| c.label == value)
            .unwrap_or_else(|| panic!("no candidate with value {value:?} for {line:?}"))
            .description
    }

    #[test]
    fn first_token_strips_colon_and_leading_whitespace() {
        assert_eq!(first_token(":enter pkg/a"), "enter");
        assert_eq!(first_token("   :t foo"), "t");
        assert_eq!(first_token(":mods"), "mods");
        assert_eq!(first_token("foo bar"), "foo");
    }

    #[test]
    fn expression_input_start_uses_command_mode_not_argument_shape() {
        assert_eq!(expression_input_start("value"), Some(0));
        assert_eq!(expression_input_start("  value"), Some(0));
        assert_eq!(expression_input_start(":t .[A"), Some(3));
        assert_eq!(expression_input_start(":type .[A"), Some(6));
        assert_eq!(expression_input_start(":pure .[A"), Some(6));
        assert_eq!(expression_input_start(":normalize .[A"), Some(11));
        assert_eq!(expression_input_start(":norm .[A"), Some(6));
        assert_eq!(expression_input_start(":enter .[A"), None);
        assert_eq!(expression_input_start(":source .[A"), None);
        assert_eq!(expression_input_start(":t"), None);
    }

    #[test]
    fn kind_label_covers_every_item_kind() {
        assert_eq!(kind_label(ItemKind::Fn, true), "pub fn");
        assert_eq!(kind_label(ItemKind::Fn, false), "fn");
        assert_eq!(kind_label(ItemKind::PureFn, true), "pub pure fn");
        assert_eq!(kind_label(ItemKind::HostFn, true), "host fn");
        assert_eq!(kind_label(ItemKind::Macro, false), "macro");
        assert_eq!(kind_label(ItemKind::HostType, true), "host type");
        assert_eq!(kind_label(ItemKind::Newtype, true), "nominal type");
        assert_eq!(kind_label(ItemKind::TypeAlias, false), "type");
        assert_eq!(kind_label(ItemKind::Literal, true), "literal");
        assert_eq!(kind_label(ItemKind::Op, false), "op");
        assert_eq!(kind_label(ItemKind::Equiv, false), "equiv");
    }

    #[test]
    fn name_set_separates_modules_items_operators() {
        let set = sample_set();
        assert_eq!(set.modules.len(), 2);
        let a = set.modules.iter().find(|m| m.path == "pkg/a").unwrap();
        assert!(a.is_loaded);
        assert_eq!(a.item_count, 2);
        assert_eq!(a.import_count, 1);
        let b = set.modules.iter().find(|m| m.path == "pkg/b").unwrap();
        assert!(!b.is_loaded);
        assert_eq!(set.items.len(), 2);
        assert!(set.items.iter().any(|i| i.short_name == "foo" && i.vis_pub));
        assert!(
            set.items
                .iter()
                .any(|i| i.short_name == "bar" && !i.vis_pub)
        );
        assert_eq!(set.operators.len(), 1);
        assert_eq!(set.operators[0].grammar, "op _ + __");
        assert_eq!(set.operators[0].signature, "op _ + __ { impl add }");
    }

    #[test]
    fn inline_suffix_uses_the_shared_prefix_and_respects_unicode() {
        let predict = |word: &str, labels: &[&str]| {
            Completion {
                replace: 0..word.len(),
                candidates: labels
                    .iter()
                    .map(|label| Candidate {
                        label: (*label).to_owned(),
                        kind: CandidateKind::Command,
                        description: None,
                        match_indices: Vec::new(),
                    })
                    .collect(),
            }
            .inline_suffix(word, word.len())
            .unwrap_or_default()
            .to_owned()
        };
        let input = "doc (fo";
        assert_eq!(
            inline_suffix(input, input.len(), 5..7, ["foo"].into_iter()),
            None
        );
        assert_eq!(predict("fac", &[]), "");
        assert_eq!(predict("fac", &["factorial", "fancy"]), "torial");
        assert_eq!(predict("add_", &["add_i32", "add_f32"]), "");
        assert_eq!(predict("fo", &["fold_left", "fold_right"]), "ld_");
        assert_eq!(predict("f", &["fé", "fê"]), "");
    }

    #[test]
    fn complete_command_at_line_start() {
        let completion = run(&NameSet::default(), ":en", 3);
        assert_eq!(completion.replace, 0..3);
        assert!(completion.candidates.iter().any(|c| c.label == ":enter"));
    }

    #[test]
    fn command_edits_replace_the_whole_word_without_eating_other_arguments() {
        for (line, cursor, label, expected) in [
            (":entex pkg/a", 3, ":enter", ":enter pkg/a"),
            (":ls pkg/c -v", 8, "pkg/a", ":ls pkg/a -v"),
            (":ls　pkg/c -v", 10, "pkg/a", ":ls　pkg/a -v"),
            (":ls -verbose pkg/a", 5, "-v", ":ls -v pkg/a"),
        ] {
            let result = run(&sample_set(), line, cursor);
            assert!(
                result.candidates.iter().any(|item| item.label == label),
                "{line}: {result:?}"
            );
            let mut edited = line.to_owned();
            edited.replace_range(result.replace, label);
            assert_eq!(edited, expected);
        }
    }

    #[test]
    fn complete_tolerates_pos_past_line_end() {
        let set = sample_set();
        let _ = run(&set, "", 3);
        let _ = run(&set, "ab", 5);
        let _ = run(&set, ":enter p", 20);
    }

    #[test]
    fn complete_synonyms_are_offered() {
        let vals = values(&NameSet::default(), ":");
        assert!(vals.iter().any(|v| v == ":leave"));
        assert!(vals.iter().any(|v| v == ":references"));
    }

    #[test]
    fn complete_load_argument_offers_only_modules() {
        let set = sample_set();
        assert_eq!(
            run(&set, ":enter ", ":enter ".len()).replace.start,
            ":enter ".len()
        );
        let vals = values(&set, ":enter ");
        assert!(vals.iter().any(|v| v == "pkg/a"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "pkg/b"), "got: {vals:?}");
        assert!(!vals.iter().any(|v| v == "foo"), "got: {vals:?}");
        assert!(!vals.iter().any(|v| v == "pkg/a.foo"), "got: {vals:?}");
    }

    #[test]
    fn complete_load_argument_prefix_filters() {
        let vals = values(&sample_set(), ":enter pkg/a");
        assert_eq!(vals, vec!["pkg/a".to_owned()], "got: {vals:?}");
    }

    #[test]
    fn complete_t_argument_offers_names_and_fqns() {
        let set = sample_set();
        assert_eq!(run(&set, ":t ", ":t ".len()).replace.start, ":t ".len());
        let vals = values(&set, ":t ");
        assert!(vals.iter().any(|v| v == "foo"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "bar"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "pkg/a.foo"), "got: {vals:?}");
        assert!(!vals.iter().any(|v| v == "pkg/b"), "got: {vals:?}");
    }

    #[test]
    fn name_or_expression_completion_respects_comment_boundaries() {
        let set = sample_set();
        for line in [":t fo// note", ":pure fo/// note", ":type pkg/a.fo// note"] {
            let at = line.find("fo").unwrap() + 1;
            let result = run(&set, line, at);
            assert!(
                result.candidates.iter().any(|c| c.label.ends_with("foo")),
                "{line}"
            );
            assert_eq!(result.replace.end, at + 1, "{line}");
        }
        for line in [":t foo // fo", ":pure // fo", ":type // fo\nfoo"] {
            let at = line.find("// fo").unwrap() + 5;
            assert!(run(&set, line, at).candidates.is_empty(), "{line}");
        }
        for line in [":t // note\nfo", ":pure pkg/a.fo", ":type fo // note"] {
            let at = line.rfind("fo").unwrap() + 2;
            let result = run(&set, line, at);
            assert!(
                result.candidates.iter().any(|c| c.label.ends_with("foo")),
                "{line}"
            );
        }
    }

    #[test]
    fn complete_pure_argument_offers_names_and_fqns() {
        let set = sample_set();
        let completion = run(&set, ":pure ", ":pure ".len());
        assert_eq!(completion.replace.start, ":pure ".len());
        let vals: Vec<String> = completion
            .candidates
            .into_iter()
            .map(|candidate| candidate.label)
            .collect();
        assert!(vals.iter().any(|value| value == "foo"), "got: {vals:?}");
        assert!(
            vals.iter().any(|value| value == "pkg/a.foo"),
            "got: {vals:?}"
        );
        assert!(
            !vals.iter().any(|value| value == "op _ + __"),
            "got: {vals:?}"
        );
        assert!(!vals.iter().any(|value| value == "pkg/b"), "got: {vals:?}");
    }

    #[test]
    fn complete_t_argument_synonym_folds() {
        assert!(values(&sample_set(), ":type ").iter().any(|v| v == "foo"));
    }

    #[test]
    fn complete_name_or_fqn_skips_operators() {
        assert!(values(&sample_set(), ":t +").is_empty());
    }

    #[test]
    fn complete_source_argument_offers_operators() {
        let vals = values(&sample_set(), ":source ");
        assert!(vals.iter().any(|v| v == "foo"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "pkg/a.foo"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "op _ + __"), "got: {vals:?}");
    }

    #[test]
    fn complete_doc_and_signature_offer_operators() {
        let set = sample_set();
        assert!(values(&set, ":doc ").iter().any(|v| v == "op _ + __"));
        assert!(values(&set, ":signature ").iter().any(|v| v == "op _ + __"));
    }

    #[test]
    fn complete_doc_and_which_offer_builtins_when_in_scope() {
        let set = NameSet {
            builtins: vec![
                BuiltinEntry {
                    name: "__left__".to_owned(),
                    module: crate::builtin_docs::BuiltinModule::Intrinsics,
                },
                BuiltinEntry {
                    name: "__reflect_type__".to_owned(),
                    module: crate::builtin_docs::BuiltinModule::Comptime,
                },
            ],
            ..NameSet::default()
        };
        assert!(
            values(&set, ":doc __ref")
                .iter()
                .any(|v| v == "__reflect_type__")
        );
        assert!(values(&set, ":which __le").iter().any(|v| v == "__left__"));
        assert!(
            values(&set, ":t __le").is_empty(),
            "`:t` should not offer builtin docs"
        );
        assert_eq!(
            description_for(&set, ":doc __ref", "__reflect_type__"),
            Some("compile-time helper — __comptime__".to_owned())
        );
    }

    #[test]
    fn module_candidate_carries_item_and_import_counts() {
        let set = NameSet {
            modules: vec![
                ModuleEntry {
                    path: "pkg/loaded".to_owned(),
                    item_count: 3,
                    import_count: 5,
                    is_loaded: true,
                },
                ModuleEntry {
                    path: "pkg/cold".to_owned(),
                    item_count: 0,
                    import_count: 0,
                    is_loaded: false,
                },
            ],
            ..NameSet::default()
        };
        assert_eq!(
            description_for(&set, ":enter ", "pkg/loaded"),
            Some("module (3 items, 5 imports)".to_owned())
        );
        assert_eq!(
            description_for(&set, ":enter ", "pkg/cold"),
            Some("module (available to load)".to_owned())
        );
    }

    #[test]
    fn name_candidate_carries_kind_and_source() {
        let set = NameSet {
            items: vec![
                ItemEntry {
                    short_name: "factorial".to_owned(),
                    fqn: "exec_factorial/main.factorial".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "exec_factorial/main".to_owned(),
                    vis_pub: true,
                },
                ItemEntry {
                    short_name: "helper".to_owned(),
                    fqn: "exec_factorial/main.helper".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "exec_factorial/main".to_owned(),
                    vis_pub: false,
                },
                ItemEntry {
                    short_name: "Token".to_owned(),
                    fqn: "demo/lex.Token".to_owned(),
                    kind: ItemKind::Newtype,
                    source_module: "demo/lex".to_owned(),
                    vis_pub: true,
                },
            ],
            ..NameSet::default()
        };
        assert_eq!(
            description_for(&set, ":t fac", "factorial"),
            Some("pub fn — exec_factorial/main".to_owned())
        );
        assert_eq!(
            description_for(&set, ":t help", "helper"),
            Some("fn — exec_factorial/main".to_owned())
        );
        assert_eq!(
            description_for(&set, ":t Tok", "Token"),
            Some("nominal type — demo/lex".to_owned())
        );
        assert_eq!(
            description_for(&set, ":t demo/lex.Tok", "demo/lex.Token"),
            Some("nominal type — demo/lex".to_owned())
        );
    }

    #[test]
    fn operator_candidate_carries_complete_signature() {
        let set = NameSet {
            operators: vec![OperatorEntry {
                grammar: "op _ + __".to_owned(),
                signature: "op _ + __ { impl add_i32 }".to_owned(),
                source_module: "demo/main".to_owned(),
            }],
            ..NameSet::default()
        };
        assert_eq!(
            description_for(&set, ":source ", "op _ + __"),
            Some("op _ + __ { impl add_i32 }".to_owned())
        );
    }

    #[test]
    fn command_candidate_carries_summary() {
        let set = NameSet::default();
        assert_eq!(
            description_for(&set, ":", ":enter"),
            Some("work in a module with its private names in scope".to_owned())
        );
        assert_eq!(
            description_for(&set, ":", ":leave"),
            Some("return to the scratch module".to_owned())
        );
    }

    #[test]
    fn complete_mods_argument_offers_nothing() {
        assert!(values(&sample_set(), ":mods ").is_empty());
    }

    #[test]
    fn complete_ls_scope_offer_the_verbose_flag() {
        let set = sample_set();
        assert!(values(&set, ":ls -").contains(&"-v".to_owned()));
        assert!(values(&set, ":list -").contains(&"-v".to_owned()));
        assert!(values(&set, ":scope -").contains(&"-v".to_owned()));
        assert!(!values(&set, ":enter -").contains(&"-v".to_owned()));
        assert!(values(&set, ":ls -v pkg").contains(&"pkg/a".to_owned()));
    }

    #[test]
    fn complete_normalize_offers_in_scope_identifiers() {
        // `:normalize <expr>` completes its argument to in-scope
        // identifiers — the loaded module's top-level names — not module
        // paths or FQNs.
        let set = sample_set();
        let vals = values(&set, ":normalize fo");
        assert!(vals.iter().any(|v| v == "foo"), "got: {vals:?}");
        assert!(!vals.iter().any(|v| v == "pkg/a.foo"), "got: {vals:?}");
        assert!(!vals.iter().any(|v| v == "pkg/a"), "got: {vals:?}");
        // An empty name set offers nothing.
        assert!(values(&NameSet::default(), ":normalize fo").is_empty());
    }

    #[test]
    fn complete_normalize_replace_span_is_the_identifier() {
        // The replaced span covers only the identifier under the cursor,
        // not the whole argument — `:normalize foo(ba|` replaces `ba`.
        let set = fn_set(&["bar"]);
        let line = ":normalize foo(ba";
        let completion = run(&set, line, line.len());
        assert_eq!(completion.replace, (line.len() - 2)..line.len());
        assert!(completion.candidates.iter().any(|c| c.label == "bar"));
    }

    #[test]
    fn complete_bare_expression_offers_in_scope_identifiers() {
        // A bare (non-`:`) prompt line is a bare-input query, so it
        // completes to the identifiers in scope, keyed on the identifier
        // under the cursor rather than the whole line.
        let set = fn_set(&["factorial", "factory"]);
        let vals = values(&set, "1 + fac");
        assert!(vals.iter().any(|v| v == "factorial"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "factory"), "got: {vals:?}");
        // The replaced span covers just `fac`.
        let line = "1 + fac";
        assert_eq!(run(&set, line, line.len()).replace, 4..7);
    }

    #[test]
    fn complete_bare_identifier_carries_scope_kind() {
        let set = NameSet {
            items: vec![
                ItemEntry {
                    short_name: "run".to_owned(),
                    fqn: "demo/main.run".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "demo/main".to_owned(),
                    vis_pub: true,
                },
                ItemEntry {
                    short_name: "Rope".to_owned(),
                    fqn: "demo/main.Rope".to_owned(),
                    kind: ItemKind::Newtype,
                    source_module: "demo/main".to_owned(),
                    vis_pub: true,
                },
            ],
            ..NameSet::default()
        };
        let candidates = run(&set, "r", 1).candidates;
        let run_kind = candidates.iter().find(|c| c.label == "run").unwrap().kind;
        assert_eq!(run_kind, CandidateKind::Identifier(ScopeKind::Function));
        let rope_kind = candidates.iter().find(|c| c.label == "Rope").unwrap().kind;
        assert_eq!(rope_kind, CandidateKind::Identifier(ScopeKind::Type));
    }

    #[test]
    fn complete_empty_line_offers_command_discovery() {
        // An empty prompt still offers the `:command` table (the bare
        // expression path only fires once the user has typed something).
        let vals = values(&sample_set(), "");
        assert!(vals.iter().any(|v| v == ":enter"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == ":normalize"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == ":pure"), "got: {vals:?}");
    }

    #[test]
    fn complete_unknown_command_offers_nothing() {
        assert!(values(&sample_set(), ":frobnicate ").is_empty());
    }

    #[test]
    fn session_scope_provider_dedups_and_maps_kinds() {
        // The coarse provider offers each distinct top-level name once,
        // plus builtins, mapping item kinds onto scope kinds — it ignores
        // the expr / cursor because module-level names are always in
        // scope.
        let set = NameSet {
            items: vec![
                ItemEntry {
                    short_name: "id".to_owned(),
                    fqn: "a.id".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "a".to_owned(),
                    vis_pub: true,
                },
                ItemEntry {
                    short_name: "id".to_owned(),
                    fqn: "b.id".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "b".to_owned(),
                    vis_pub: true,
                },
            ],
            builtins: vec![BuiltinEntry {
                name: "__left__".to_owned(),
                module: crate::builtin_docs::BuiltinModule::Intrinsics,
            }],
            ..NameSet::default()
        };
        let provider = CatalogFixture::new(&set);
        let scope = provider.in_scope("id", 2);
        assert_eq!(scope.iter().filter(|c| c.label == "id").count(), 1);
        assert!(scope.iter().any(|c| c.label == "__left__"));
    }

    /// Current-module source plus an independently populated command catalog.
    fn walk_set() -> NameSet {
        let src = "mod demo/main;
pub fn factorial(n: .) -> . { n }
fn add(x: ., y: .) -> . { x }
op _ + __ { impl add }
";
        NameSet {
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "demo/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            builtins: vec![BuiltinEntry {
                name: "__left__".to_owned(),
                module: crate::builtin_docs::BuiltinModule::Intrinsics,
            }],
            current_module_src: Some(src.to_owned()),
            ..NameSet::default()
        }
    }

    #[test]
    fn exact_scope_expression_excludes_ambient_session_names() {
        let mut set = walk_set();
        set.items.push(ItemEntry {
            short_name: "foreign_private".to_owned(),
            fqn: "other/module.foreign_private".to_owned(),
            kind: ItemKind::Fn,
            source_module: "other/module".to_owned(),
            vis_pub: false,
        });
        let provider = AstScopeProvider::new(&set);
        let scope = provider.in_scope("factorial", 9);
        assert!(scope.iter().any(|c| c.label == "factorial"));
        assert!(
            !scope
                .iter()
                .any(|c| c.label == "foreign_private" || c.label == "__left__")
        );
        let command = complete(&set, &provider, ":source foreign", 15);
        assert!(
            command
                .candidates
                .iter()
                .any(|c| c.label.contains("foreign_private"))
        );
    }

    #[test]
    fn ast_scope_provider_offers_input_locals_via_recovery() {
        // The prompt input binds `abc` in a lambda the user is still
        // typing — the walk over the recovered wrap offers it, with the
        // module's own fns alongside.
        let set = walk_set();
        let provider = AstScopeProvider::new(&set);
        let input = ".(abc: .) { ab";
        let scope = provider.in_scope(input, input.len());
        let abc = scope
            .iter()
            .find(|c| c.label == "abc")
            .expect("input-bound lambda param offered");
        assert_eq!(abc.kind, ScopeKind::Variable);
        let factorial = scope
            .iter()
            .find(|c| c.label == "factorial")
            .expect("module-level fn offered");
        assert_eq!(factorial.kind, ScopeKind::Function);
    }

    #[test]
    fn ast_scope_provider_uses_only_current_module_imports() {
        let set = walk_set();
        let provider = AstScopeProvider::new(&set);
        let scope = provider.in_scope("1 + fac", 7);
        assert_eq!(
            scope.iter().filter(|c| c.label == "factorial").count(),
            1,
            "one candidate per lexical binding"
        );
        assert!(!scope.iter().any(|c| c.label == "__left__"));
    }

    #[test]
    fn comptime_literal_completion_uses_current_module_import() {
        let mut set = walk_set();
        set.current_module_src = Some("mod demo/main; import __comptime__;".to_owned());
        let provider = AstScopeProvider::new(&set);
        let completion = complete(&set, &provider, "__", 2);
        assert_eq!(completion.replace, 0..2);
        for label in ["__.t__", "__.f__", "__\"\"__"] {
            assert!(
                completion
                    .candidates
                    .iter()
                    .any(|candidate| candidate.label == label),
                "{label}: {completion:?}"
            );
        }
        assert!(
            provider
                .completion("value.__", 8)
                .candidates
                .iter()
                .all(|candidate| candidate.label != "__.t__")
        );
        set.current_module_src = Some("mod demo/main;".to_owned());
        assert!(
            AstScopeProvider::new(&set)
                .completion("__", 2)
                .candidates
                .iter()
                .all(|candidate| candidate.label != "__.t__")
        );
    }

    #[test]
    fn ast_scope_provider_without_module_has_no_ambient_names() {
        let set = NameSet {
            current_module_src: None,
            ..walk_set()
        };
        let fine = AstScopeProvider::new(&set).in_scope("1 + fac", 7);
        assert!(fine.is_empty());
    }

    #[test]
    fn block_call_completion_keeps_prompt_locals_without_a_recursive_owner() {
        let set = walk_set();
        let provider = AstScopeProvider::new(&set);
        for input in [
            "do(bind) { let local <- (); ",
            "do(bind) { (); let local = (); ",
            "do(bind) { let local = (); ",
            "scope { let local = (); ",
        ] {
            let result = complete(&set, &provider, input, input.len());
            assert!(
                result
                    .candidates
                    .iter()
                    .any(|candidate| candidate.label == "local"),
                "{input}: {result:?}"
            );
            assert!(
                result
                    .candidates
                    .iter()
                    .all(|candidate| candidate.label != "recur"),
                "{input}: {result:?}"
            );
        }
    }

    #[test]
    fn recursive_annotations_have_no_owner_in_expression_prompts() {
        let set = walk_set();
        let provider = AstScopeProvider::new(&set);
        for input in [
            "recur(",
            "recur(cont, ",
            ".() { recur(",
            "do(bind) { let value <- (); recur(",
        ] {
            let result = complete(&set, &provider, input, input.len());
            assert!(result.candidates.is_empty(), "{input}: {result:?}");
        }
    }

    #[test]
    fn complete_bare_expression_offers_input_locals_through_the_walk() {
        // End to end through `complete`: the identifier under the cursor
        // fuzzy-filters the walk's candidates, so a local bound earlier
        // in the input line is offered by prefix.
        let set = walk_set();
        let provider = AstScopeProvider::new(&set);
        let line = ".(local_x: .) { 1 + loc";
        let completion = complete(&set, &provider, line, line.len());
        assert!(
            completion.candidates.iter().any(|c| c.label == "local_x"),
            "got: {:?}",
            completion
                .candidates
                .iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(completion.replace, (line.len() - 3)..line.len());
    }

    #[test]
    fn candidate_carries_match_indices() {
        let set = fn_set(&["add_i32"]);
        let prefix_indices = run(&set, ":t add", ":t add".len())
            .candidates
            .into_iter()
            .find(|c| c.label == "add_i32")
            .expect("prefix candidate present")
            .match_indices;
        assert_eq!(prefix_indices, vec![0, 1, 2]);
        let substring_indices = run(&set, ":t i32", ":t i32".len())
            .candidates
            .into_iter()
            .find(|c| c.label == "add_i32")
            .expect("substring candidate present")
            .match_indices;
        assert_eq!(substring_indices, vec![4, 5, 6]);
    }

    /// A name set of bare `fn`s named `names`, all in `demo/main`, for
    /// the fuzzy-ranking tests. Each item's FQN is `demo/main.<name>`.
    fn fn_set(names: &[&str]) -> NameSet {
        NameSet {
            items: names
                .iter()
                .map(|n| ItemEntry {
                    short_name: (*n).to_owned(),
                    fqn: format!("demo/main.{n}"),
                    kind: ItemKind::Fn,
                    source_module: "demo/main".to_owned(),
                    vis_pub: true,
                })
                .collect(),
            ..NameSet::default()
        }
    }

    #[test]
    fn fuzzy_score_tiers_are_ordered() {
        let exact = fuzzy_score("fac", "factorial").expect("prefix matches");
        let ci_prefix = fuzzy_score("FAC", "factorial").expect("ci-prefix matches");
        let substring = fuzzy_score("act", "factorial").expect("substring matches");
        let subsequence = fuzzy_score("ftl", "factorial").expect("subsequence matches");
        assert!(exact > ci_prefix);
        assert!(ci_prefix > substring);
        assert!(substring > subsequence);
        let longer = fuzzy_score("fact", "factorial").expect("longer prefix matches");
        assert!(longer > exact);
        assert_eq!(fuzzy_score("xyz", "factorial"), None);
    }

    #[test]
    fn fuzzy_match_finds_substring() {
        let set = fn_set(&["add_i32", "sub_i32"]);
        let vals = values(&set, ":t i32");
        assert!(vals.iter().any(|v| v == "add_i32"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "sub_i32"), "got: {vals:?}");
    }

    #[test]
    fn fuzzy_match_prefers_prefix() {
        let set = fn_set(&["manufacturer", "factor"]);
        let vals = values(&set, ":t fac");
        let factor = vals.iter().position(|v| v == "factor");
        let manufacturer = vals.iter().position(|v| v == "manufacturer");
        assert!(factor < manufacturer, "got: {vals:?}");
    }

    #[test]
    fn fuzzy_match_case_insensitive() {
        let set = NameSet {
            modules: vec![ModuleEntry {
                path: "demo/main".to_owned(),
                item_count: 0,
                import_count: 0,
                is_loaded: false,
            }],
            ..NameSet::default()
        };
        assert!(values(&set, ":enter MAIN").iter().any(|v| v == "demo/main"));
    }

    #[test]
    fn fuzzy_match_subsequence_ranks_below_substring() {
        let set = fn_set(&["a_d_i_x", "radish"]);
        let vals = values(&set, ":t adi");
        let radish = vals
            .iter()
            .position(|v| v == "radish")
            .expect("substring present");
        let scattered = vals
            .iter()
            .position(|v| v == "a_d_i_x")
            .expect("subsequence present");
        assert!(radish < scattered, "got: {vals:?}");
    }

    #[test]
    fn fuzzy_match_subsequence_adjacency_breaks_ties() {
        assert!(
            fuzzy_score("abc", "abXc").expect("tight subsequence")
                > fuzzy_score("abc", "aXbXc").expect("loose subsequence")
        );
    }

    #[test]
    fn fuzzy_match_empty_query_offers_everything() {
        let set = fn_set(&["foo", "bar"]);
        let vals = values(&set, ":t ");
        assert!(vals.iter().any(|v| v == "foo"), "got: {vals:?}");
        assert!(vals.iter().any(|v| v == "bar"), "got: {vals:?}");
    }

    #[test]
    fn fuzzy_command_menu_matches_loosely() {
        let vals = values(&NameSet::default(), ":srce");
        assert!(vals.iter().any(|v| v == ":source"), "got: {vals:?}");
    }

    /// Stage `modules` into a loaded session (no disk / analysis) —
    /// enough for [`NameSet::from_session`], which reads the parsed ASTs.
    fn session_with(modules: &[(&str, &str)]) -> Session {
        use crate::repl_core::session::StagedModule;
        let mut s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        for (path, src) in modules {
            let module = crate::pass::parser::parse(src).expect("test module parses");
            let staged = StagedModule {
                path: (*path).to_owned(),
                file_path: std::path::PathBuf::from(format!("/tmp/{path}.kio")),
                module,
            };
            s.commit_load(path, &[staged]);
        }
        s
    }

    #[test]
    fn compact_nominals_use_ordinary_type_selectors_and_kinds() {
        let source = "mod pkg/api; pub type Color = { Red: .; Green: .; }; rec { type { Node: Tail; }; type Tail = Node; } type { Box: . { mk; get; }; }";
        let session = session_with(&[("pkg/api", source)]);
        let mut names = NameSet::from_session(&session);
        names.current_module_src = Some(source.to_owned());
        for name in ["Red", "Green", "Node", "Box"] {
            let item = names
                .items
                .iter()
                .find(|item| item.short_name == name)
                .unwrap();
            assert_eq!(item.kind, ItemKind::Newtype, "{name}");
            assert_eq!(item.kind.tag(), "newtype", "stable semantic tag");
            assert_eq!(item.fqn, format!("pkg/api.{name}"));
        }
        for name in ["Color", "Tail"] {
            let item = names
                .items
                .iter()
                .find(|item| item.short_name == name)
                .unwrap();
            assert_eq!(item.kind, ItemKind::TypeAlias, "{name}");
        }
        assert!(
            names
                .items
                .iter()
                .all(|item| !item.short_name.contains('{'))
        );
        for command in [
            "doc",
            "signature",
            "source",
            "refs",
            "which",
            "type",
            "pure",
        ] {
            for (prefix, expected) in [("Re", "Red"), ("pkg/api.Re", "pkg/api.Red")] {
                let line = format!(":{command} {prefix}");
                let completion = run(&names, &line, line.len());
                let candidate = completion
                    .candidates
                    .iter()
                    .find(|candidate| candidate.label == expected)
                    .unwrap_or_else(|| panic!("{line}: {:?}", completion.candidates));
                assert_eq!(candidate.kind, CandidateKind::Item(ItemKind::Newtype));
                let mut accepted = line.clone();
                accepted.replace_range(completion.replace, &candidate.label);
                assert_eq!(accepted, format!(":{command} {expected}"));
            }
        }
    }

    #[test]
    fn alias_completion_uses_ordinary_type_names() {
        let source = concat!(
            "mod pkg/api; fn field() -> . { () } ",
            "pub type { Original: .; } pub type Field = Original;",
        );
        let session = session_with(&[("pkg/api", source)]);
        let mut names = NameSet::from_session(&session);
        names.current_module_src = Some(source.to_owned());
        let alias = names
            .items
            .iter()
            .find(|item| item.short_name == "Field")
            .unwrap();
        assert_eq!(alias.fqn, "pkg/api.Field");
        assert_eq!(alias.kind, ItemKind::TypeAlias);
        assert_eq!(alias.kind.tag(), "type");
        assert!(
            names
                .items
                .iter()
                .all(|item| !item.short_name.contains('{'))
        );
        for command in ["doc", "signature", "source", "refs", "which"] {
            let line = format!(":{command} Fi");
            let completion = run(&names, &line, line.len());
            let candidate = completion
                .candidates
                .iter()
                .find(|candidate| candidate.label == "Field")
                .unwrap();
            assert_eq!(candidate.kind, CandidateKind::Item(ItemKind::TypeAlias));
            let mut accepted = line.clone();
            accepted.replace_range(completion.replace, &candidate.label);
            assert_eq!(accepted, format!(":{command} Field"));
        }
        for (line, includes_alias) in [
            ("fi", false),
            (":normalize fi", false),
            (":t fi", true),
            (":type fi", true),
            (":pure fi", true),
        ] {
            let completion = complete(&names, &AstScopeProvider::new(&names), line, line.len());
            assert!(
                completion
                    .candidates
                    .iter()
                    .any(|candidate| candidate.label == "field")
            );
            assert!(
                completion
                    .candidates
                    .iter()
                    .all(|candidate| !candidate.label.contains('{'))
            );
            assert_eq!(
                completion
                    .candidates
                    .iter()
                    .any(|candidate| candidate.label == "Field"),
                includes_alias,
                "{line}"
            );
        }
        let ast = AstScopeProvider::new(&names);
        let candidates = ast.in_scope("fi", 2);
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.label != "Field")
        );
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate.label == "field")
        );
        assert!(
            candidates
                .iter()
                .all(|candidate| !candidate.label.contains('{'))
        );
    }

    #[test]
    fn complete_end_to_end_over_a_loaded_session() {
        let root = std::path::PathBuf::from("/kio-repl-tests/completion-exact");
        let files = std::collections::BTreeMap::from([
            (
                root.join("demo.pkg.kio"),
                "pkg demo; bridge { demo/**; }".to_owned(),
            ),
            (
                root.join("src/demo/main.kio"),
                "mod demo/main; import demo/other { fn foreign as alias } import demo/other as other; pub pure fn factorial(n: .) -> . { n } pub fn factory(n: .) -> . { n }"
                    .to_owned(),
            ),
            (
                root.join("src/demo/other.kio"),
                "mod demo/other; import __intrinsics__; pub pure fn foreign(n: .) -> . { n } fn foreign_private() -> . { () }"
                    .to_owned(),
            ),
        ]);
        let mut session = Session::new_in_memory(root, files);
        for path in ["demo/other", "demo/main"] {
            let loaded = crate::repl_core::commands::Command::Enter(path.to_owned()).run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                crate::repl_core::highlight::Palette::plain(),
            );
            assert!(
                loaded.output.contains(&format!("entered {path}")),
                "{}",
                loaded.output
            );
        }
        let names = NameSet::from_session(&session);
        let provider = AstScopeProvider::new(&names);

        // Bare expression → in-scope identifiers.
        let bare = complete(&names, &provider, "fac", "fac".len());
        let bare_labels: Vec<&str> = bare.candidates.iter().map(|c| c.label.as_str()).collect();
        assert!(bare_labels.contains(&"factorial"), "got: {bare_labels:?}");
        assert!(bare_labels.contains(&"factory"), "got: {bare_labels:?}");
        assert!(
            bare.candidates
                .iter()
                .all(|c| matches!(c.kind, CandidateKind::Identifier(_))),
            "bare expression candidates are identifiers"
        );

        let factorial = bare
            .candidates
            .iter()
            .find(|c| c.label == "factorial")
            .unwrap();
        assert!(
            factorial
                .description
                .as_deref()
                .unwrap()
                .contains("pure fn factorial")
        );
        let alias = complete(&names, &provider, "ali", 3);
        assert!(
            alias
                .candidates
                .iter()
                .find(|c| c.label == "alias")
                .unwrap()
                .description
                .as_deref()
                .unwrap()
                .contains("pure fn foreign")
        );
        let qualified = complete(&names, &provider, "other.for", 9);
        assert!(
            qualified
                .candidates
                .iter()
                .find(|c| c.label == "foreign")
                .unwrap()
                .description
                .as_deref()
                .unwrap()
                .contains("pure fn foreign")
        );
        let shadowed = ".(factorial: . -> .) { fact";
        let completion = complete(&names, &provider, shadowed, shadowed.len());
        let local = completion
            .candidates
            .iter()
            .find(|c| c.label == "factorial")
            .unwrap();
        assert!(!local.description.as_deref().unwrap().contains("pure fn"));

        // `:t` argument → item name / FQN candidates.
        let typed = complete(&names, &provider, ":t fac", ":t fac".len());
        let typed_labels: Vec<&str> = typed.candidates.iter().map(|c| c.label.as_str()).collect();
        assert!(typed_labels.contains(&"factorial"), "got: {typed_labels:?}");
        assert!(
            typed_labels.contains(&"demo/main.factorial"),
            "got: {typed_labels:?}"
        );
        let command_item = typed
            .candidates
            .iter()
            .find(|c| c.label == "factorial")
            .unwrap();
        assert!(
            command_item
                .description
                .as_deref()
                .unwrap()
                .contains("pure fn factorial")
        );
        let scoped = provider.in_scope("foreign", 7);
        assert!(
            !scoped
                .iter()
                .any(|candidate| candidate.label == "foreign_private"
                    || candidate.label == "__pair__")
        );
        let browsed = complete(&names, &provider, ":source foreign", 15);
        assert!(
            browsed
                .candidates
                .iter()
                .any(|candidate| candidate.label == "demo/other.foreign_private")
        );
    }

    #[test]
    fn ast_scope_provider_uses_imported_operator_parse_context() {
        let root = std::path::PathBuf::from("/kio-repl-tests/completion");
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            root.join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  app/**;\n}\n".to_owned(),
        );
        files.insert(
            root.join("src/app/syntax.kio"),
            "mod app/syntax;\npub fn choose(left: ., right: .) -> . { left }\npub op ? _ : _ { impl choose }\n"
                .to_owned(),
        );
        files.insert(
            root.join("src/app/main.kio"),
            "mod app/main;\nimport app/syntax {op ? _ : _}\npub fn factorial(value: .) -> . { value }\nfn run() -> . { ? () : () }\n"
                .to_owned(),
        );
        let mut session = Session::new_in_memory(root, files);
        let loaded = crate::repl_core::commands::Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            crate::repl_core::highlight::Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );
        let names = NameSet::from_session(&session);
        let provider = AstScopeProvider::new(&names);

        let input = ".(local: .) { ? () : loc";
        let scope = provider.in_scope(input, input.len());
        assert!(
            scope.iter().any(|candidate| candidate.label == "local"),
            "got: {scope:?}"
        );
    }

    #[test]
    fn collect_item_builds_operator_entry_not_item_entry() {
        // An `op _ + __ { impl add }` produces an OperatorEntry keyed on the
        // token spelling and binding `add` — never an ItemEntry.
        let module = crate::pass::parser::parse(
            "mod pkg/m;\nfn add(x: ., y: .) -> . { x }\nop _ + __ { impl add }\n",
        )
        .expect("mod parses");
        let mut items = Vec::new();
        let mut operators = Vec::new();
        for item in &module.items {
            collect_item("pkg/m", item, &mut items, &mut operators);
        }
        assert!(items.iter().any(|i| i.short_name == "add"));
        assert!(!items.iter().any(|i| i.short_name == "+"));
        assert_eq!(operators.len(), 1);
        assert_eq!(operators[0].grammar, "op _ + __");
        assert_eq!(operators[0].signature, "op _ + __ { impl add }");
        assert_eq!(operators[0].source_module, "pkg/m");
    }

    #[test]
    fn collect_item_indexes_every_rec_member() {
        let module = crate::pass::parser::parse(
            "mod pkg/m; rec(loop) { fn local(value: .) -> . { recur exported(value) }; pub fn exported(value: .) -> . { recur local(value) } }",
        )
        .expect("mod parses");
        let mut items = Vec::new();
        let mut operators = Vec::new();
        collect_item("pkg/m", &module.items[0], &mut items, &mut operators);

        assert!(items.iter().any(|item| item.short_name == "local"));
        assert!(items.iter().any(|item| item.short_name == "exported"));
        assert!(operators.is_empty());
    }
}
