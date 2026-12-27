//! Source-ordered lexical scope over the Surface AST.
//!
//! LSP and REPL expression completion share this syntactic walk. Candidates
//! retain the declaration they denote; optional semantic detail must enrich
//! that exact declaration, never another occurrence with the same spelling.
//! Inner binders precede outer binders, and namespaces are collected separately.

use crate::ast::{
    CallArg, Expr, FnDef, HostFnParam, ImportKind, Item, Labels, Module, OpChainKind, ParamPattern,
    ParamPatternElem, Signature, SignatureParam, Surface, Type, TypeParam, TypeRecMember,
};
use crate::span::Span;

#[cfg(any(test, feature = "lsp"))]
mod tooling;
#[cfg(feature = "lsp")]
pub(crate) use tooling::{
    expression_operators, tooling_comptime_literals, tooling_config_value_field,
    tooling_keyword_description, tooling_keyword_field, tooling_module, tooling_operators,
    tooling_path_allowed,
};
#[cfg(any(test, feature = "lsp"))]
pub(crate) use tooling::{tooling_candidates, tooling_keywords};
#[cfg(feature = "lsp")]
mod blocks;
#[cfg(feature = "lsp")]
mod qualified;
#[cfg(feature = "lsp")]
pub(crate) use blocks::{BlockHeader, selected_block_header};
#[cfg(feature = "lsp")]
pub(crate) use qualified::{QualifiedCandidate, qualified_candidates, qualified_providers};
mod macro_scope;
mod macros;
mod source_references;
pub(crate) use macro_scope::{MacroScope, MacroScopeMark};
pub use macros::{MacroCalls, macro_calls, macro_calls_for_expression, macro_calls_for_items};
#[cfg(feature = "cli")]
pub(crate) use source_references::SourceBindingIndex;
pub use source_references::{SourceBinding, source_binding};

/// The source binding selected by an actual operator expression, before
/// callable routing and folding erase that lexical edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "cli")]
pub enum ResolvedOperatorOrigin {
    Local { declaration_span: Span },
    Import { import_span: Span },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(feature = "cli")]
pub struct ResolvedOperatorUse {
    pub source_module: String,
    pub use_span: Span,
    pub origin: ResolvedOperatorOrigin,
}

/// One lexically reachable name and its exact syntactic origin.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub label: String,
    pub kind: CandidateKind,
    pub origin: CandidateOrigin,
}

/// Source identity retained independently of optional typechecking data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandidateOrigin {
    /// A local binder's written token or parameter range.
    Local(Span),
    /// Numbered members of the nearest source placeholder family.
    Placeholder(Span),
    /// A numbered local binding's stem, without introducing a lambda barrier.
    NumberedBinding(Span),
    /// The written declaration head or owning declaration range.
    Declaration(Span),
    /// An explicit selection from this exact provider.
    Import {
        provider: String,
        source: String,
        span: Span,
    },
    /// A qualified module import, not an ordinary selected declaration.
    QualifiedImport(Span),
    /// A name admitted by a written builtin-module import.
    Builtin(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    Function,
    Variable,
    Constant,
    Type,
    TypeParameter,
    Module,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Namespace {
    Value,
    Type,
}

/// Value names at the cursor, innermost first and shadow-deduplicated.
pub fn in_scope_candidates(module: &Module<Surface>, byte_offset: u32) -> Vec<Candidate> {
    candidates(module, byte_offset, Namespace::Value)
}

/// Type names at the cursor, innermost first and shadow-deduplicated.
pub fn type_candidates(module: &Module<Surface>, byte_offset: u32) -> Vec<Candidate> {
    candidates(module, byte_offset, Namespace::Type)
}

/// Rename checks numbered families even if locals hide all their current
/// slots. Adding a reference with a higher index could still change arity.
#[cfg(feature = "lsp")]
pub(crate) fn lexical_bindings_for_rename(
    module: &Module<Surface>,
    offset: u32,
    new_name: &str,
) -> Vec<Candidate> {
    let mut bindings = Vec::new();
    if let Some(item) = module
        .items
        .iter()
        .find(|item| contains(item.span(), offset))
    {
        let ns = if crate::naming::is_type_name(new_name) {
            Namespace::Type
        } else {
            Namespace::Value
        };
        item_scope(item, offset, ns, &mut bindings);
    }
    bindings
}

/// Resolve a value occurrence against the same current scope as completion.
#[cfg(feature = "lsp")]
pub(crate) fn tooling_value_candidates(
    probe: &crate::pass::parser::ToolingProbe<'_>,
    offset: u32,
) -> Vec<Candidate> {
    tooling::namespace_candidates(probe, offset, Namespace::Value)
}

/// Type scope from the same parser facts used by interactive completion.
#[cfg(test)]
fn lexical_type_candidates(source: &str, byte_offset: u32) -> Vec<Candidate> {
    let probe = crate::pass::parser::probe_tooling_source(source, Some(byte_offset));
    tooling::namespace_candidates(&probe, byte_offset, Namespace::Type)
}

fn contains(span: Span, offset: u32) -> bool {
    span.start <= offset && offset <= span.end
}

trait CandidateSink {
    fn push(&mut self, name: &str, kind: CandidateKind, origin: CandidateOrigin);
    fn has_placeholder(&self) -> bool;

    fn complete(&self) -> bool {
        false
    }
}

impl CandidateSink for Vec<Candidate> {
    fn push(&mut self, name: &str, kind: CandidateKind, origin: CandidateOrigin) {
        self.push(Candidate {
            label: name.to_owned(),
            kind,
            origin,
        });
    }

    fn has_placeholder(&self) -> bool {
        self.iter()
            .any(|candidate| matches!(candidate.origin, CandidateOrigin::Placeholder(_)))
    }
}

struct NamedOrigin<'a> {
    name: &'a str,
    origin: Option<CandidateOrigin>,
    has_placeholder: bool,
}

impl CandidateSink for NamedOrigin<'_> {
    fn push(&mut self, name: &str, _kind: CandidateKind, origin: CandidateOrigin) {
        self.has_placeholder |= matches!(&origin, CandidateOrigin::Placeholder(_));
        if self.origin.is_none() && name == self.name {
            self.origin = Some(origin);
        }
    }

    fn has_placeholder(&self) -> bool {
        self.has_placeholder
    }

    fn complete(&self) -> bool {
        self.origin.is_some()
    }
}

fn in_scope_origin(module: &Module<Surface>, offset: u32, name: &str) -> Option<CandidateOrigin> {
    named_origin(module, offset, name, Namespace::Value)
}

/// Imports bind at module scope, including names declared after a use.
/// At the end of the module no function-local binder is active.
#[cfg(feature = "lsp")]
pub(crate) fn module_binds(module: &Module, name: &str) -> bool {
    let ns = if crate::naming::is_type_name(name) {
        Namespace::Type
    } else {
        Namespace::Value
    };
    named_origin(module, u32::MAX, name, ns).is_some()
}

#[cfg(feature = "lsp")]
pub(crate) fn type_parameter_at(module: &Module, offset: u32, name: &str) -> Option<Span> {
    match named_origin(module, offset, name, Namespace::Type)? {
        CandidateOrigin::Local(span) => Some(span),
        _ => None,
    }
}

fn named_origin(
    module: &Module<Surface>,
    offset: u32,
    name: &str,
    ns: Namespace,
) -> Option<CandidateOrigin> {
    let mut out = NamedOrigin {
        name,
        origin: None,
        has_placeholder: false,
    };
    collect_candidates(module, offset, ns, &mut out);
    out.origin
}

fn push(out: &mut impl CandidateSink, name: &str, kind: CandidateKind, origin: CandidateOrigin) {
    out.push(name, kind, origin);
}

fn local(out: &mut impl CandidateSink, name: &str, span: Span, kind: CandidateKind) {
    if name != "_" && !crate::naming::is_compiler_reserved_name(name) {
        push(out, name, kind, CandidateOrigin::Local(span));
    }
}

fn declaration(out: &mut impl CandidateSink, name: &str, span: Span, kind: CandidateKind) {
    push(out, name, kind, CandidateOrigin::Declaration(span));
}

fn candidates(module: &Module<Surface>, offset: u32, ns: Namespace) -> Vec<Candidate> {
    let mut out = Vec::new();
    collect_candidates(module, offset, ns, &mut out);
    deduplicate(out)
}

fn collect_candidates(
    module: &Module<Surface>,
    offset: u32,
    ns: Namespace,
    out: &mut impl CandidateSink,
) {
    let active = module
        .items
        .iter()
        .position(|item| contains(item.span(), offset));
    if let Some(index) = active {
        item_scope(&module.items[index], offset, ns, out);
    }
    preceding_items_scope(&module.items, offset, active, ns, out);
    imports_scope(&module.imports, offset, ns, out);
}

fn preceding_items_scope(
    items: &[Item<Surface>],
    offset: u32,
    active: Option<usize>,
    ns: Namespace,
    out: &mut impl CandidateSink,
) {
    for (index, item) in items.iter().enumerate() {
        if out.complete() {
            return;
        }
        if active.map_or(item.span().end <= offset, |active| index < active) {
            item_names(item, ns, out);
        }
    }
}

fn deduplicate(out: Vec<Candidate>) -> Vec<Candidate> {
    let mut seen = std::collections::HashSet::new();
    let mut families = std::collections::HashMap::new();
    out.into_iter()
        .filter(|candidate| {
            if let CandidateOrigin::NumberedBinding(span) | CandidateOrigin::Placeholder(span) =
                candidate.origin
            {
                let stem = candidate
                    .label
                    .trim_end_matches(|ch: char| ch.is_ascii_digit());
                if *families.entry(stem.to_owned()).or_insert(span) != span {
                    return false;
                }
            }
            seen.insert(candidate.label.clone())
        })
        .collect()
}

fn imports_scope(
    imports: &[crate::ast::Import],
    offset: u32,
    ns: Namespace,
    out: &mut impl CandidateSink,
) {
    for import in imports.iter().filter(|import| import.span.end <= offset) {
        if out.complete() {
            return;
        }
        match &import.kind {
            ImportKind::Selective { items, from } => {
                for item in items {
                    let Some((name, span)) = item.as_local_name_with_span() else {
                        continue;
                    };
                    if crate::naming::is_type_name(name) == (ns == Namespace::Type) {
                        push(
                            out,
                            name,
                            if ns == Namespace::Type {
                                CandidateKind::Type
                            } else {
                                CandidateKind::Function
                            },
                            CandidateOrigin::Import {
                                source: item
                                    .as_name()
                                    .expect("named import has a source name")
                                    .to_owned(),
                                provider: from
                                    .segments
                                    .iter()
                                    .map(|s| s.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join("/"),
                                span,
                            },
                        );
                    }
                }
            }
            ImportKind::Qualified { alias, .. } if ns == Namespace::Value => {
                push(
                    out,
                    alias,
                    CandidateKind::Module,
                    CandidateOrigin::QualifiedImport(import.span),
                );
            }
            ImportKind::Intrinsics if ns == Namespace::Value => {
                for name in crate::pass::resolve::PRIME_INTRINSICS {
                    push(
                        out,
                        name,
                        CandidateKind::Function,
                        CandidateOrigin::Builtin("__intrinsics__"),
                    );
                }
            }
            ImportKind::Comptime => {
                for name in crate::comptime::PUBLIC_COMPTIME_NAMES {
                    let Some(builtin) = crate::comptime::ComptimeBuiltin::from_public_name(name)
                    else {
                        continue;
                    };
                    if builtin.is_type_name() == (ns == Namespace::Type) {
                        push(
                            out,
                            name,
                            if ns == Namespace::Type {
                                CandidateKind::Type
                            } else {
                                CandidateKind::Function
                            },
                            CandidateOrigin::Builtin("__comptime__"),
                        );
                    }
                }
            }
            ImportKind::Intrinsics | ImportKind::Qualified { .. } => {}
        }
    }
}

fn item_scope(item: &Item<Surface>, offset: u32, ns: Namespace, out: &mut impl CandidateSink) {
    match item {
        Item::FnDef(f) => fn_scope(f, offset, ns, out),
        Item::RecGroup(group, _) => {
            if let Some(f) = group.members.iter().find(|f| contains(f.meta.span, offset)) {
                fn_scope(f, offset, ns, out);
            }
            // Current group members are rec callees, not ordinary values.
        }
        Item::Equiv(equiv, _) => {
            for term in &equiv.terms {
                expr_scope(&term.body, offset, ns, out);
            }
            signature_scope(
                &equiv.sig,
                equiv
                    .terms
                    .iter()
                    .any(|term| contains(term.body.span(), offset)),
                offset,
                ns,
                out,
            );
        }
        Item::TypeAlias(alias) if ns == Namespace::Type => {
            type_scope(&alias.body, offset, out);
            type_params(&alias.type_params, offset, out);
        }
        Item::Newtype(newtype) if ns == Namespace::Type => {
            type_scope(&newtype.payload, offset, out);
            type_params(&newtype.existential_params, offset, out);
            type_params(&newtype.type_params, offset, out);
            if newtype.rec_span.is_some() {
                declaration(out, &newtype.name, newtype.name_span, CandidateKind::Type);
            }
        }
        Item::Labels(labels, _) if ns == Namespace::Type => {
            labels_scope(labels, offset, out);
            if labels.rec_span.is_some() {
                labels_names(labels, out);
            } else {
                for entry in &labels.entries {
                    if entry.meta.span.end < offset {
                        declaration(out, &entry.name, entry.name_span, CandidateKind::Type);
                    }
                }
            }
        }
        Item::TypeRecGroup(group) if ns == Namespace::Type => {
            for member in &group.members {
                if contains(member.meta().span, offset) {
                    type_member_scope(member, offset, out);
                }
            }
            for member in &group.members {
                type_member_names(member, out);
            }
        }
        Item::HostType(host) if ns == Namespace::Type => {
            type_params(&host.type_params, offset, out)
        }
        Item::HostFn(host) if ns == Namespace::Type => {
            type_scope(&host.ret, offset, out);
            for param in host.params.iter().rev() {
                match param {
                    HostFnParam::Type(param) => {
                        type_params(std::slice::from_ref(param), offset, out)
                    }
                    HostFnParam::Value(param) => type_scope(&param.ty, offset, out),
                }
            }
        }
        Item::Macro(macro_def, _) if ns == Namespace::Type => {
            type_scope(&macro_def.call_ty, offset, out)
        }
        _ => {}
    }
}

fn item_names(item: &Item<Surface>, ns: Namespace, out: &mut impl CandidateSink) {
    match item {
        Item::FnDef(f) if ns == Namespace::Value => {
            declaration(out, &f.name, f.meta.span, CandidateKind::Function)
        }
        Item::RecGroup(group, _) if ns == Namespace::Value => {
            for f in &group.members {
                declaration(out, &f.name, f.meta.span, CandidateKind::Function);
            }
        }
        Item::HostFn(host) if ns == Namespace::Value => {
            declaration(out, &host.name, host.meta.span, CandidateKind::Function)
        }
        Item::LiteralAlias(alias, _) if ns == Namespace::Value => {
            declaration(out, &alias.name, alias.meta.span, CandidateKind::Constant)
        }
        Item::Macro(macro_def, _) if ns == Namespace::Value => declaration(
            out,
            &macro_def.name,
            macro_def.meta.span,
            CandidateKind::Function,
        ),
        Item::TypeAlias(alias) if ns == Namespace::Type => {
            declaration(out, &alias.name, alias.name_span, CandidateKind::Type)
        }
        Item::Newtype(newtype) if ns == Namespace::Type => {
            declaration(out, &newtype.name, newtype.name_span, CandidateKind::Type)
        }
        Item::HostType(host) if ns == Namespace::Type => {
            declaration(out, &host.name, host.meta.span, CandidateKind::Type)
        }
        Item::Labels(labels, _) if ns == Namespace::Type => labels_names(labels, out),
        Item::TypeRecGroup(group) if ns == Namespace::Type => {
            for member in &group.members {
                type_member_names(member, out);
            }
        }
        _ => {}
    }
}

fn labels_names(labels: &Labels<Surface>, out: &mut impl CandidateSink) {
    if let Some(name) = &labels.type_alias_name {
        declaration(
            out,
            name,
            labels.type_alias_span.unwrap_or(labels.meta.span),
            CandidateKind::Type,
        );
    }
    for entry in &labels.entries {
        declaration(out, &entry.name, entry.name_span, CandidateKind::Type);
    }
}

fn labels_scope(labels: &Labels<Surface>, offset: u32, out: &mut impl CandidateSink) {
    if let Some(entry) = labels
        .entries
        .iter()
        .find(|entry| contains(entry.meta.span, offset))
    {
        type_scope(&entry.payload, offset, out);
        type_params(&entry.existential_params, offset, out);
        type_params(&entry.type_params, offset, out);
    } else {
        if let Some(rhs) = &labels.type_alias_rhs {
            rhs.visit_types(&mut |ty| type_scope(ty, offset, out));
        }
        type_params(&labels.type_alias_params, offset, out);
    }
}

fn type_member_names(member: &TypeRecMember<Surface>, out: &mut impl CandidateSink) {
    match member {
        TypeRecMember::TypeAlias(alias) => {
            declaration(out, &alias.name, alias.name_span, CandidateKind::Type)
        }
        TypeRecMember::Newtype(newtype) => {
            declaration(out, &newtype.name, newtype.name_span, CandidateKind::Type)
        }
        TypeRecMember::Labels(labels, _) => labels_names(labels, out),
    }
}

fn type_member_scope(member: &TypeRecMember<Surface>, offset: u32, out: &mut impl CandidateSink) {
    match member {
        TypeRecMember::TypeAlias(alias) => {
            type_scope(&alias.body, offset, out);
            type_params(&alias.type_params, offset, out);
        }
        TypeRecMember::Newtype(newtype) => {
            type_scope(&newtype.payload, offset, out);
            type_params(&newtype.existential_params, offset, out);
            type_params(&newtype.type_params, offset, out);
        }
        TypeRecMember::Labels(labels, _) => labels_scope(labels, offset, out),
    }
}

fn type_params(params: &[TypeParam], offset: u32, out: &mut impl CandidateSink) {
    for param in params.iter().rev().filter(|p| p.span.end <= offset) {
        local(out, &param.name, param.span, CandidateKind::TypeParameter);
    }
}

fn type_scope(ty: &Type<Surface>, offset: u32, out: &mut impl CandidateSink) {
    if !contains(ty.span(), offset) {
        return;
    }
    match ty {
        Type::Forall { param, body, .. } => {
            if contains(body.span(), offset) {
                type_scope(body, offset, out);
                type_params(std::slice::from_ref(param), offset, out);
            }
        }
        Type::Path { args, .. } => {
            for arg in args {
                type_scope(arg, offset, out);
            }
        }
        Type::Function {
            param: left,
            ret: right,
            ..
        }
        | Type::Product { left, right, .. }
        | Type::Sum { left, right, .. } => {
            type_scope(left, offset, out);
            type_scope(right, offset, out);
        }
        Type::Unit { .. } | Type::Bottom { .. } | Type::Infer { .. } => {}
        Type::Goal { ext, .. } => match *ext {},
    }
}

fn pattern_scope(
    pattern: &ParamPattern,
    offset: u32,
    ns: Namespace,
    bind: bool,
    out: &mut impl CandidateSink,
) {
    if let Some(numbered) = &pattern.numbered {
        if bind && ns == Namespace::Value && !out.has_placeholder() {
            for slot in 1..=pattern.elems.len().max(1) {
                push(
                    out,
                    &format!("{}{slot}", numbered.stem.name),
                    CandidateKind::Variable,
                    CandidateOrigin::NumberedBinding(numbered.stem.span),
                );
            }
        }
        return;
    }
    for elem in pattern.elems.iter().rev() {
        match elem {
            ParamPatternElem::Bind {
                name,
                name_span,
                ty,
            } => {
                if ns == Namespace::Type {
                    type_scope(ty, offset, out);
                } else if bind {
                    local(out, name, *name_span, CandidateKind::Variable);
                }
            }
            ParamPatternElem::Tuple(inner) => pattern_scope(inner, offset, ns, bind, out),
            ParamPatternElem::BindTuple {
                name,
                name_span,
                inner,
            } => {
                pattern_scope(inner, offset, ns, bind, out);
                if bind && ns == Namespace::Value {
                    local(out, name, *name_span, CandidateKind::Variable);
                }
            }
        }
    }
}

/// The prompt needs exactly the names an ordinary let introduces in its body.
#[cfg(feature = "repl-core")]
pub(crate) fn let_names(
    name: &str,
    span: Span,
    pattern: Option<&ParamPattern>,
) -> Vec<(String, Span)> {
    let mut candidates = Vec::new();
    binding_scope(name, span, pattern, &mut candidates);
    let mut names = candidates
        .into_iter()
        .filter_map(|candidate| match candidate.origin {
            CandidateOrigin::Local(span) => Some((candidate.label, span)),
            _ => None,
        })
        .collect::<Vec<_>>();
    names.sort_by_key(|(_, span)| span.start);
    names
}

fn binding_scope(
    name: &str,
    span: Span,
    pattern: Option<&ParamPattern>,
    out: &mut impl CandidateSink,
) {
    if let Some(pattern) = pattern {
        pattern_scope(pattern, 0, Namespace::Value, true, out);
    }
    local(out, name, span, CandidateKind::Variable);
}

fn signature_scope(
    sig: &Signature<Surface>,
    in_body: bool,
    offset: u32,
    ns: Namespace,
    out: &mut impl CandidateSink,
) {
    for param in sig.params.iter().rev() {
        match param {
            SignatureParam::Type(param) if ns == Namespace::Type => {
                type_params(std::slice::from_ref(param), offset, out);
            }
            SignatureParam::Value(param) => {
                if ns == Namespace::Value && in_body {
                    binding_scope(&param.name, param.meta.span, param.pattern.as_ref(), out);
                } else if ns == Namespace::Type {
                    if let Some(ty) = &param.ty {
                        type_scope(ty, offset, out);
                    }
                    if let Some(pattern) = &param.pattern {
                        pattern_scope(pattern, offset, ns, false, out);
                    }
                }
            }
            SignatureParam::Type(_) => {}
        }
    }
}

fn fn_scope<PurityField>(
    f: &FnDef<Surface, PurityField>,
    offset: u32,
    ns: Namespace,
    out: &mut impl CandidateSink,
) {
    expr_scope(&f.body, offset, ns, out);
    if ns == Namespace::Type {
        type_scope(&f.ret, offset, out);
    }
    signature_scope(&f.sig, contains(f.body.span(), offset), offset, ns, out);
}

fn args_scope(args: &[CallArg<Surface>], offset: u32, ns: Namespace, out: &mut impl CandidateSink) {
    for arg in args {
        match arg {
            CallArg::Value(expr) => expr_scope(expr, offset, ns, out),
            CallArg::Type(ty) if ns == Namespace::Type => type_scope(ty, offset, out),
            CallArg::Type(_) => {}
        }
    }
}

fn placeholder_scope(
    stem: &crate::ast::PathSegment,
    slot_count: usize,
    out: &mut impl CandidateSink,
) {
    for slot in 1..=slot_count {
        push(
            out,
            &format!("{}{slot}", stem.name),
            CandidateKind::Variable,
            CandidateOrigin::Placeholder(stem.span),
        );
    }
}

#[cfg(test)]
thread_local! {
    static EXPR_SCOPE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn expr_scope(expr: &Expr<Surface>, offset: u32, ns: Namespace, out: &mut impl CandidateSink) {
    #[cfg(test)]
    EXPR_SCOPE_VISITS.with(|count| count.set(count.get() + 1));
    if !contains(expr.span(), offset) {
        return;
    }
    match expr {
        Expr::ComptimeLiteral { proof, .. } => expr_scope(proof, offset, ns, out),
        Expr::BlockCall { prefix, blocks, .. } => {
            for stage in prefix {
                args_scope(&stage.args, offset, ns, out);
            }
            for block in blocks {
                if !contains(Span::new(block.open.end, block.close.end), offset) {
                    continue;
                }
                for item in block.items.iter().rev() {
                    let in_tail = item.span().end <= offset;
                    expr_scope(item.value(), offset, ns, out);
                    match item {
                        crate::ast::NeutralItem::Binding {
                            name,
                            name_span,
                            pattern,
                            ty,
                            ..
                        } => {
                            if in_tail && ns == Namespace::Value {
                                binding_scope(name, *name_span, pattern.as_ref(), out);
                            } else if !in_tail && ns == Namespace::Type {
                                if let Some(ty) = ty {
                                    type_scope(ty, offset, out);
                                }
                                if let Some(pattern) = pattern {
                                    pattern_scope(pattern, offset, ns, false, out);
                                }
                            }
                        }
                        crate::ast::NeutralItem::ExistentialBinding {
                            name,
                            name_span,
                            pattern,
                            type_params: params,
                            ..
                        } if in_tail => {
                            if ns == Namespace::Value {
                                binding_scope(name, *name_span, pattern.as_ref(), out);
                            } else {
                                type_params(params, offset, out);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Expr::Let {
            name,
            name_span,
            pattern,
            ty,
            value,
            body,
            ..
        } => {
            if contains(body.span(), offset) {
                expr_scope(body, offset, ns, out);
                if ns == Namespace::Value {
                    binding_scope(name, *name_span, pattern.as_ref(), out);
                }
            } else {
                expr_scope(value, offset, ns, out);
                if ns == Namespace::Type {
                    if let Some(ty) = ty {
                        type_scope(ty, offset, out);
                    }
                    if let Some(pattern) = pattern {
                        pattern_scope(pattern, offset, ns, false, out);
                    }
                }
            }
        }
        Expr::Seq { value, body, .. } => {
            if contains(body.span(), offset) {
                expr_scope(body, offset, ns, out);
            } else {
                expr_scope(value, offset, ns, out);
            }
        }
        Expr::FnExpr {
            sig, ret_ty, body, ..
        } => {
            expr_scope(body, offset, ns, out);
            if ns == Namespace::Type
                && let Some(ty) = ret_ty
            {
                type_scope(ty, offset, out);
            }
            signature_scope(sig, contains(body.span(), offset), offset, ns, out);
        }
        Expr::Call { callee, args, .. } => {
            // Existential-open syntax gives its synthetic continuation an
            // enclosing span. Its binders must not leak back into the RHS.
            if contains(callee.span(), offset) {
                expr_scope(callee, offset, ns, out);
            } else {
                args_scope(args, offset, ns, out);
            }
        }
        Expr::RecCall { stages, .. } | Expr::UserMacro { stages, .. } => {
            for stage in stages {
                args_scope(&stage.args, offset, ns, out);
            }
        }
        Expr::Tuple { items, .. } => {
            for child in items {
                expr_scope(child, offset, ns, out);
            }
        }
        Expr::FnPlaceholder {
            stem, state, body, ..
        } => {
            expr_scope(body, offset, ns, out);
            if ns == Namespace::Value && contains(body.span(), offset) && !out.has_placeholder() {
                let (crate::ast::PlaceholderState::Source { slot_count }
                | crate::ast::PlaceholderState::Classified { slot_count }) = state;
                placeholder_scope(stem, *slot_count, out);
            }
        }
        Expr::Ufcs {
            receiver,
            callee,
            args,
            ..
        } => {
            expr_scope(receiver, offset, ns, out);
            expr_scope(callee, offset, ns, out);
            args_scope(args, offset, ns, out);
        }
        Expr::OpChain { kind, .. } => match kind {
            OpChainKind::Normal { slots, .. } => {
                for child in slots {
                    expr_scope(child, offset, ns, out);
                }
            }
            OpChainKind::Variadic { elements, .. } => {
                for child in elements {
                    expr_scope(child, offset, ns, out);
                }
            }
        },
        Expr::StrLit { annotation, .. }
        | Expr::IntLit { annotation, .. }
        | Expr::FloatLit { annotation, .. }
        | Expr::BoolLit { annotation, .. } => {
            if ns == Namespace::Type
                && let Some(ty) = annotation
            {
                type_scope(ty, offset, out);
            }
        }
        Expr::Path { .. } | Expr::Unit { .. } => {}
        Expr::RecOrder { ext, .. }
        | Expr::RecQuote { ext, .. }
        | Expr::EnrichedTuple { ext, .. }
        | Expr::EnrichedProject { ext, .. }
        | Expr::EnrichedInject { ext, .. }
        | Expr::EnrichedMatch { ext, .. }
        | Expr::EnrichedConditional { ext, .. }
        | Expr::EnrichedFieldGet { ext, .. }
        | Expr::LowHostCall { ext, .. }
        | Expr::LowModuleCall { ext, .. }
        | Expr::LowQualifiedModuleCall { ext, .. }
        | Expr::LowQualifiedNewtypeMember { ext, .. }
        | Expr::LowNewtypeCtor { ext, .. }
        | Expr::LowNewtypeProj { ext, .. }
        | Expr::LowClosureCall { ext, .. }
        | Expr::LowIndirectCall { ext, .. }
        | Expr::LowTypeApplication { ext, .. }
        | Expr::LowAbsurdCall { ext, .. }
        | Expr::LowCpsProjectorApply { ext, .. }
        | Expr::LowBoundRef { ext, .. }
        | Expr::LowHostFnValueRef { ext, .. }
        | Expr::LowModuleFnValueRef { ext, .. } => match *ext {},
    }
}

#[cfg(test)]
mod tooling_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Module<Surface> {
        crate::pass::parser::parse(src).expect("test module parses")
    }

    /// Byte offset one past `marker`'s first occurrence in `src`.
    fn offset_after(src: &str, marker: &str) -> u32 {
        (src.find(marker).expect("marker in source") + marker.len()) as u32
    }

    fn labels(candidates: &[Candidate]) -> Vec<&str> {
        candidates.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn exact_scope_excludes_self_later_and_other_namespace() {
        let src = "mod pkg/main; import other/api {type Value; fn earlier}\nfn before() -> . { () }\nfn here(arg: .) -> . { arg }\nfn later() -> . { () }";
        let candidates = in_scope_candidates(&parse(src), offset_after(src, "{ arg"));
        let names = labels(&candidates);
        assert!(names.contains(&"arg") && names.contains(&"before") && names.contains(&"earlier"));
        assert!(
            !names.contains(&"here") && !names.contains(&"later") && !names.contains(&"Value"),
            "{names:?}"
        );
    }

    #[test]
    fn exact_scope_traverses_tuple_and_pattern_binders() {
        let src = "mod pkg/main; fn f((left: ., right: .)) -> . { ((), .(inner: .) { let .(one: ., two: .) = (left, right); inner }) }";
        let candidates = in_scope_candidates(&parse(src), offset_after(src, "; inner"));
        let names = labels(&candidates);
        for name in ["left", "right", "inner", "one", "two"] {
            assert!(names.contains(&name), "missing {name}: {names:?}");
        }
        assert!(
            names.iter().all(|name| !name.starts_with("__")),
            "{names:?}"
        );
    }

    #[test]
    fn expression_containers_preserve_nested_binding_scope() {
        for container in [
            "((), INNER)",
            "build(INNER)",
            "recur loop(INNER)",
            "scope { INNER }",
            ".x. { let _ = x1; INNER }",
            "Field.mk(INNER)",
            "Field.get(INNER)",
            "Pair.mk(((), INNER))",
            "().>apply(INNER)",
            "INNER + ()",
            "[* INNER, *]",
            "if () { INNER } else { () }",
        ] {
            let source = format!(
                "mod pkg/main; fn pair(a: ., b: .) -> . {{ a }} fn zero() -> . {{ () }} op _ + _ {{ impl pair; }}; op_var [* *] {{ foldl pair zero; }}; fn outer(parent: .) -> . {{ {} }}",
                container.replace("INNER", ".[A](nested: A) { nested }")
            );
            let offset = offset_after(&source, "{ nested");
            let module = parse(&source);
            let values = in_scope_candidates(&module, offset);
            assert!(
                labels(&values).contains(&"nested"),
                "{container}: {values:?}"
            );
            assert!(
                labels(&values).contains(&"parent"),
                "{container}: {values:?}"
            );
            let types = type_candidates(&module, offset);
            assert!(labels(&types).contains(&"A"), "{container}: {types:?}");
        }
    }

    #[test]
    fn neutral_bindings_are_sequential_and_do_not_escape() {
        let source = "mod pkg/main; fn f(parent: .) -> . { (do (bind) { let .(first: ., second: .) <- parent; let third = first; third }, parent) }";
        let module = parse(source);
        let rhs = in_scope_candidates(&module, offset_after(source, "<- parent"));
        assert!(!labels(&rhs).contains(&"first"));
        let later_rhs = in_scope_candidates(&module, offset_after(source, "= first"));
        assert!(labels(&later_rhs).contains(&"first"));
        assert!(!labels(&later_rhs).contains(&"third"));
        let tail = in_scope_candidates(&module, offset_after(source, "; third"));
        for name in ["first", "second", "third", "parent"] {
            assert!(labels(&tail).contains(&name), "{tail:?}");
        }
        let outside = in_scope_candidates(&module, offset_after(source, "}, parent"));
        assert_eq!(labels(&outside), vec!["parent"]);
    }

    #[test]
    fn structural_forall_scope_and_signature_order_are_exact() {
        let source = "mod pkg/main; type A = .; fn f[B](value: [A] A)[C] -> B { value }";
        let module = parse(source);
        let inside = type_candidates(&module, offset_after(source, "[A] A"));
        assert!(labels(&inside).contains(&"B"));
        assert!(!labels(&inside).contains(&"C"));
        assert_eq!(
            inside.iter().find(|c| c.label == "A").unwrap().kind,
            CandidateKind::TypeParameter
        );
        let after = type_candidates(&module, offset_after(source, "-> B"));
        assert!(labels(&after).contains(&"C"));
        assert_eq!(
            after.iter().find(|c| c.label == "A").unwrap().kind,
            CandidateKind::Type
        );
    }

    #[test]
    fn builtin_imports_are_explicit_and_namespace_separated() {
        let source = "mod pkg/main; import __intrinsics__; import __comptime__; fn f() -> . { () }";
        let module = parse(source);
        assert!(in_scope_candidates(&module, offset_after(source, "mod pkg/main;")).is_empty());
        let offset = offset_after(source, "{ ()");
        let values = in_scope_candidates(&module, offset);
        assert!(labels(&values).contains(&"__pair__"));
        assert!(!labels(&values).contains(&"__Type__"));
        let types = type_candidates(&module, offset);
        assert!(labels(&types).contains(&"__Type__"));
        assert!(!labels(&types).contains(&"__pair__"));
    }

    #[test]
    fn existential_open_binders_do_not_leak_into_the_rhs() {
        let source = "mod pkg/main; fn f(input: .) -> . { let .(<U> payload) = input; payload }";
        let module = parse(source);
        let rhs = offset_after(source, "= input");
        assert!(!labels(&type_candidates(&module, rhs)).contains(&"U"));
        assert!(!labels(&in_scope_candidates(&module, rhs)).contains(&"payload"));
        let body = offset_after(source, "; payload");
        assert!(labels(&type_candidates(&module, body)).contains(&"U"));
        assert!(labels(&in_scope_candidates(&module, body)).contains(&"payload"));
    }

    #[test]
    fn module_level_fns_follow_source_order() {
        let src = "mod pkg/main;\npub fn run() -> . { () }\nfn helper() -> . { () }\n";
        let inside_run = in_scope_candidates(&parse(src), offset_after(src, "run() -> . { "));
        assert!(!labels(&inside_run).contains(&"run"));
        assert!(!labels(&inside_run).contains(&"helper"));
        let inside_helper = in_scope_candidates(&parse(src), offset_after(src, "helper() -> . { "));
        assert!(labels(&inside_helper).contains(&"run"));
        assert!(!labels(&inside_helper).contains(&"helper"));
    }

    #[test]
    fn current_rec_members_are_not_ordinary_values_in_member_bodies() {
        let src = "mod pkg/main;
rec(loop) {
fn first(x: .) -> . { recur second(x) };
fn second(y: .) -> . { recur first(y) }
}
";
        let candidates = in_scope_candidates(&parse(src), offset_after(src, "recur first("));
        let names = labels(&candidates);
        assert!(!names.contains(&"first"), "got: {names:?}");
        assert!(!names.contains(&"second"), "got: {names:?}");
        assert!(names.contains(&"y"), "got: {names:?}");
    }

    #[test]
    fn rec_members_are_ordinary_module_values_outside_their_group() {
        let src = "mod pkg/main;
rec(loop) {
fn first(x: .) -> . { recur first(x) }
}
fn caller(value: .) -> . { first(value) }
";
        let candidates = in_scope_candidates(&parse(src), offset_after(src, "first(value"));
        assert!(labels(&candidates).contains(&"first"));
    }

    #[test]
    fn fn_params_and_let_locals_visible_only_inside_their_spans() {
        let src = "mod pkg/main;\nfn f(x: .) -> . {\n    let y = x;\n    y\n}\n";
        let module = parse(src);
        // Inside the let body both the param and the binding are in scope.
        let in_body = in_scope_candidates(&module, offset_after(src, "    y"));
        assert!(labels(&in_body).contains(&"x"));
        assert!(labels(&in_body).contains(&"y"));
        // In the let value only the param is in scope.
        let in_value = in_scope_candidates(&module, offset_after(src, "let y = "));
        assert!(labels(&in_value).contains(&"x"));
        assert!(!labels(&in_value).contains(&"y"));
        // At module level neither is.
        let at_header = in_scope_candidates(&module, offset_after(src, "mod"));
        assert!(!labels(&at_header).contains(&"x"));
        assert!(!labels(&at_header).contains(&"y"));
    }

    #[test]
    fn shadowing_keeps_only_the_innermost_binding() {
        let src = "mod pkg/main;\nfn f(x: .) -> . { let x = (); x }\n";
        let candidates = in_scope_candidates(&parse(src), offset_after(src, "let x = (); "));
        let xs: Vec<&Candidate> = candidates.iter().filter(|c| c.label == "x").collect();
        assert_eq!(xs.len(), 1, "shadowed `x` must appear exactly once");
        assert_eq!(xs[0].kind, CandidateKind::Variable);
    }

    #[test]
    fn type_candidates_offer_type_params_and_type_names_not_values() {
        let src = "mod pkg/main;\ntype Pair = .;\ntype _Pair = .;\nfn f[A][_A](x: A) -> A { x }\n";
        let candidates = type_candidates(&parse(src), offset_after(src, "x: "));
        let lbls = labels(&candidates);
        assert!(lbls.contains(&"A"));
        assert!(lbls.contains(&"Pair"));
        assert!(lbls.contains(&"_A"));
        assert!(lbls.contains(&"_Pair"));
        assert!(!lbls.contains(&"f"));
        assert!(!lbls.contains(&"x"));
        for label in ["A", "_A"] {
            let parameter = candidates.iter().find(|c| c.label == label).unwrap();
            assert_eq!(parameter.kind, CandidateKind::TypeParameter);
        }
    }

    #[test]
    fn lexical_type_candidates_recover_underscored_type_declarations_once() {
        let source = "type Pair = .; type _Pair = .; type Box = .; type _Box = .; \
                      fn f(x: Pair) -> Box { _value(_FooBar, _1Foo, FooBar, __Foo) }";
        let candidates = lexical_type_candidates(source, source.len() as u32);
        assert_eq!(labels(&candidates), vec!["Pair", "_Pair", "Box", "_Box"]);
    }

    #[test]
    fn type_candidates_follow_source_order_outside_recursive_scopes() {
        let src = "mod pkg/main;
type Earlier = .;
type { Current: Later { mk; get; }; };
type Later = .;
";
        let candidates = type_candidates(&parse(src), offset_after(src, "Current: "));
        let names = labels(&candidates);
        assert!(names.contains(&"Earlier"), "got: {names:?}");
        assert!(!names.contains(&"Current"), "got: {names:?}");
        assert!(!names.contains(&"Later"), "got: {names:?}");
    }

    #[test]
    fn type_candidates_include_only_explicit_recursive_singleton_scope() {
        let src = "mod pkg/main;
rec type { Tree[A]: A & Tree[A] { mk; get; }; };
";
        let candidates = type_candidates(&parse(src), offset_after(src, "Tree[A]: "));
        let names = labels(&candidates);
        assert!(names.contains(&"Tree"), "got: {names:?}");
        assert!(names.contains(&"A"), "got: {names:?}");
    }

    #[test]
    fn type_candidates_include_every_mutual_group_head_and_respect_binder_shadowing() {
        let src = "mod pkg/main;
rec {
type A = B;
type { B[A]: A & A { mk; get; }; };
}
";
        let candidates = type_candidates(&parse(src), offset_after(src, "B[A]: "));
        let names = labels(&candidates);
        assert!(names.contains(&"A"), "got: {names:?}");
        assert!(names.contains(&"B"), "got: {names:?}");
        let a = candidates
            .iter()
            .find(|candidate| candidate.label == "A")
            .unwrap();
        assert_eq!(a.kind, CandidateKind::TypeParameter);
    }

    #[test]
    fn type_candidates_include_recursive_label_alias_and_generated_heads() {
        let src = "mod pkg/main;
rec type Tree[A] = { Leaf[A]: A; } | { Branch[A]: Tree[A] & Tree[A]; };
";
        let candidates = type_candidates(&parse(src), offset_after(src, "Branch[A]: "));
        let names = labels(&candidates);
        for expected in ["A", "Tree", "Leaf", "Branch"] {
            assert!(
                names.contains(&expected),
                "missing {expected}; got: {names:?}"
            );
        }
    }

    #[test]
    fn compact_entry_scope_keeps_owner_binders_in_ordinary_rhs_leaves() {
        let src = "mod pkg/main; type Pair[Owner] = ([Leaf] Leaf -> Leaf) & { Entry[Own]<Hidden>: Own & Hidden; };";
        let module = parse(src);
        let leaf = type_candidates(&module, offset_after(src, "Leaf -> "));
        let leaf_names = labels(&leaf);
        assert!(leaf_names.contains(&"Leaf"));
        assert!(leaf_names.contains(&"Owner"));
        assert!(!leaf_names.contains(&"Own"));
        let entry = type_candidates(&module, offset_after(src, "Own & "));
        let entry_names = labels(&entry);
        assert!(entry_names.contains(&"Own"));
        assert!(entry_names.contains(&"Hidden"));
        assert!(!entry_names.contains(&"Owner"));
        assert!(!entry_names.contains(&"Leaf"));
    }

    #[test]
    fn type_candidates_include_only_earlier_unmarked_nominal_heads_inside_the_declaration() {
        let src = "mod pkg/main;
type Tree = { Leaf: .; } | { Branch: Leaf & Tree; };
type After = Leaf;
";
        let inside = type_candidates(&parse(src), offset_after(src, "Branch: "));
        let inside_names = labels(&inside);
        assert!(
            inside_names.contains(&"Leaf"),
            "missing prior nominal head; got: {inside_names:?}"
        );
        for excluded in ["Tree", "Branch", "After"] {
            assert!(
                !inside_names.contains(&excluded),
                "unexpected {excluded}; got: {inside_names:?}"
            );
        }
        let after = type_candidates(&parse(src), offset_after(src, "After = "));
        let after_names = labels(&after);
        for expected in ["Tree", "Leaf", "Branch"] {
            assert!(
                after_names.contains(&expected),
                "missing {expected}; got: {after_names:?}"
            );
        }
    }

    #[test]
    fn lexical_type_candidates_use_declarations_not_arbitrary_capitalized_words() {
        let source = "mod pkg/main; type Earlier = .; fn f(x: Pair) -> Box { \"StringLeak\" } // CommentLeak\n";
        let candidates = lexical_type_candidates(source, source.len() as u32);
        assert_eq!(labels(&candidates), vec!["Earlier"]);
    }

    #[test]
    fn lexical_type_candidates_recover_explicit_recursive_scope() {
        let source = "mod pkg/main; rec { type A = B; type { B: A { mk; get; }; };";
        let cursor = source.find("A = ").unwrap() as u32 + 4;
        let candidates = lexical_type_candidates(source, cursor);
        assert_eq!(labels(&candidates), vec!["A", "B"]);
    }

    #[test]
    fn lexical_type_candidates_recover_recursive_nominal_scope_without_payload_leaks() {
        for (source, expected, excluded) in [
            (
                "mod pkg/main; import pkg/dep {type Imported} rec type { List[A] <U> : Pair[A][bogus[B]: ",
                vec!["A", "U", "List", "Imported"],
                vec!["B", "Bogus"],
            ),
            (
                "mod pkg/main; import pkg/dep {type Imported} import pkg/other as other; rec type Tree[A] = { List[B] <U> : Pair[B][bogus[C]: ",
                vec!["B", "U", "Tree", "List", "Imported"],
                vec!["A", "C", "Bogus", "other"],
            ),
            (
                "mod pkg/main; rec type { List[*F][A][B]: ",
                vec!["F", "A", "B", "List"],
                vec![],
            ),
            (
                "mod pkg/main; rec type { First[A]: [X, bogus[B]: ",
                vec!["A", "First"],
                vec!["X", "B", "Bogus"],
            ),
        ] {
            let candidates = lexical_type_candidates(source, source.len() as u32);
            let names = labels(&candidates);
            for expected in expected {
                assert!(
                    names.contains(&expected),
                    "missing {expected} for {source:?}; got: {names:?}"
                );
            }
            for excluded in excluded {
                assert!(
                    !names.contains(&excluded),
                    "payload text {excluded} leaked; got: {names:?}"
                );
            }
        }

        let malformed = "mod pkg/main; rec type { Malformed[A B]: ";
        assert!(lexical_type_candidates(malformed, malformed.len() as u32).is_empty());
    }

    #[test]
    fn lexical_type_candidates_partition_nominal_entries_across_broken_payloads() {
        for (source, marker, expected, excluded) in [
            (
                "mod pkg/main; rec type { First[A]: 123; Second[B]: .; };",
                "First[A]: ",
                vec!["A", "First", "Second"],
                vec!["B"],
            ),
            (
                "mod pkg/main; rec type { First[A]: .; Second[B]: 123; };",
                "Second[B]: ",
                vec!["B", "First", "Second"],
                vec!["A"],
            ),
            (
                "mod pkg/main; type { First[A]: .; Second[B]: 123; };",
                "Second[B]: ",
                vec!["B", "First"],
                vec!["A", "Second"],
            ),
        ] {
            let byte_offset = (source.find(marker).expect("marker") + marker.len()) as u32;
            let candidates = lexical_type_candidates(source, byte_offset);
            let names = labels(&candidates);
            for expected in expected {
                assert!(
                    names.contains(&expected),
                    "missing {expected}; got: {names:?}"
                );
            }
            for excluded in excluded {
                assert!(
                    !names.contains(&excluded),
                    "out-of-scope {excluded} leaked for {source:?}; got: {names:?}"
                );
            }
        }
    }

    #[test]
    fn lexical_type_candidates_do_not_invent_rhs_reference_declarations() {
        for (source, expected, excluded) in [
            (
                "mod pkg/main; type Row = First & { Second[A]: ",
                vec!["A"],
                vec!["First", "Second", "Row"],
            ),
            (
                "mod pkg/main; rec type Row = First & { Second[A]: ",
                vec!["A", "Second", "Row"],
                vec!["First"],
            ),
        ] {
            let candidates = lexical_type_candidates(source, source.len() as u32);
            let names = labels(&candidates);
            for expected in expected {
                assert!(names.contains(&expected), "missing {expected}: {names:?}");
            }
            for excluded in excluded {
                assert!(!names.contains(&excluded), "leaked {excluded}: {names:?}");
            }
        }

        let shadowed = "mod pkg/main; rec type Tree[A] = { List[A]: ";
        let candidates = lexical_type_candidates(shadowed, shadowed.len() as u32);
        assert_eq!(
            candidates
                .iter()
                .filter(|candidate| candidate.label == "A")
                .count(),
            1,
            "only the independently bound entry parameter is active"
        );

        let active_reference = "mod pkg/main; rec type Row = First";
        let candidates = lexical_type_candidates(active_reference, active_reference.len() as u32);
        let names = labels(&candidates);
        assert!(
            !names.contains(&"First"),
            "an ordinary RHS reference became a declaration: {names:?}"
        );
    }

    #[test]
    fn lexical_type_candidates_ignore_an_unrelated_later_malformed_item() {
        for (source, marker, expected) in [
            (
                concat!(
                    "mod pkg/main; type Earlier = .; ",
                    "rec type { Box[A]: 123 { mk; get; }; }; ",
                    "type Broken = 123;",
                ),
                "Box[A]: ",
                vec!["A", "Box", "Earlier"],
            ),
            (
                concat!(
                    "mod pkg/main; type Earlier = .; rec { ",
                    "type A[X] = 123; ",
                    "type { B: A(.) { mk; get; }; }; ",
                    "} type Broken = 123;",
                ),
                "A[X] = ",
                vec!["X", "A", "B", "Earlier"],
            ),
        ] {
            let cursor = offset_after(source, marker);
            let candidates = lexical_type_candidates(source, cursor);
            let names = labels(&candidates);
            for expected in expected {
                assert!(names.contains(&expected), "missing {expected}: {names:?}");
            }
            assert!(
                !names.contains(&"Broken"),
                "later malformed declaration leaked: {names:?}"
            );
        }
    }

    #[test]
    fn lexical_type_candidates_remove_item_shaped_broken_group_payload_text() {
        let source = concat!(
            "mod pkg/main; rec { ",
            "type { A[X]: type Fake = .; }; ",
            "type { B: . { mk; get; }; }; ",
            "}",
        );
        let cursor = offset_after(source, "A[X]: ");
        let candidates = lexical_type_candidates(source, cursor);
        let names = labels(&candidates);
        for expected in ["X", "A", "B"] {
            assert!(names.contains(&expected), "missing {expected}: {names:?}");
        }
        assert!(
            !names.contains(&"Fake"),
            "broken payload text became a recursive member: {names:?}"
        );
    }

    #[test]
    fn lexical_type_candidates_preserve_unmarked_source_order_and_active_binders() {
        for (source, expected, excluded) in [
            (
                "mod pkg/main; import pkg/dep {type Imported} type Earlier = .; type { Box[A] <E> : ",
                vec!["A", "E", "Earlier", "Imported"],
                vec!["Box"],
            ),
            (
                "mod pkg/main; import pkg/dep {type Imported} type Tree[A] = { First[X]: .; List[B] <E> : ",
                vec!["B", "E", "First", "Imported"],
                vec!["A", "Tree", "List", "X"],
            ),
            (
                "mod pkg/main; type Earlier = .; type { Box[A]<E>:",
                vec!["A", "E", "Earlier"],
                vec!["Box"],
            ),
            (
                "mod pkg/main; type Earlier = .; type Box[A]=",
                vec!["A", "Earlier"],
                vec!["Box"],
            ),
            (
                "mod pkg/main; type Earlier = .; rec type { Box[A]<E>:",
                vec!["A", "E", "Box", "Earlier"],
                vec![],
            ),
            (
                "mod pkg/main; type Earlier = .; type Tree[A]={First[X]: .;List[B]<E>:",
                vec!["B", "E", "First", "Earlier"],
                vec!["A", "Tree", "List", "X"],
            ),
        ] {
            let candidates = lexical_type_candidates(source, source.len() as u32);
            let names = labels(&candidates);
            for expected in expected {
                assert!(
                    names.contains(&expected),
                    "missing {expected} for {source:?}; got: {names:?}"
                );
            }
            for excluded in excluded {
                assert!(
                    !names.contains(&excluded),
                    "out-of-scope {excluded} leaked for {source:?}; got: {names:?}"
                );
            }
        }
    }

    #[test]
    fn lexical_type_candidates_repair_payload_before_an_unclosed_newtype_body() {
        let source = concat!(
            "mod pkg/main; type Earlier = .; ",
            "type { Box[A]: Pair { mk; get",
        );
        let cursor = offset_after(source, "Box[A]: ");
        let candidates = lexical_type_candidates(source, cursor);
        let names = labels(&candidates);
        for expected in ["A", "Earlier"] {
            assert!(names.contains(&expected), "missing {expected}: {names:?}");
        }
        assert!(!names.contains(&"Box"), "unfinished head leaked: {names:?}");
    }

    #[test]
    fn lexical_type_candidates_recover_comptime_imports_and_group_member_binders() {
        let source = "mod pkg/main; import __comptime__; type Earlier = .; rec { type A = B; type { B[X] <E> : ";
        let candidates = lexical_type_candidates(source, source.len() as u32);
        let names = labels(&candidates);
        for expected in ["X", "E", "A", "B", "Earlier", "Comptime_bool"] {
            assert!(
                names.contains(&expected),
                "missing {expected}; got: {names:?}"
            );
        }
    }
}
