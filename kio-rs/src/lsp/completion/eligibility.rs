//! A suggestion can be excluded only by a known mismatch at the selected
//! public type. Holes and unavailable declarations leave the choice open.

mod inference;
mod operator;
pub(super) mod sequence;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::ast::{
    CallArg, Expr, ImportItem, ImportKind, ImportNameKind, Kind, Module, ParamPattern,
    ParamPatternElem, SignatureParam, Type,
};
use crate::doc_entry::{DocEntry, documented_items_module};
use crate::pass::parser::{ScopeSyntax, ToolingProbe};
use crate::scope_walk::{Candidate, CandidateOrigin};
use crate::span::Span;

#[cfg(feature = "repl")]
pub(in crate::lsp) fn known_non_product(
    probe: &ToolingProbe<'_>,
    module: &Module,
    value: &Expr,
    load: &dyn Fn(&str) -> Option<Module>,
    bindings: &super::PromptValueTypes,
) -> bool {
    let types = CompletionTypes::for_prompt(probe, module, &[], load, bindings);
    matches!(
        types.expression(value),
        TypeEvidence::Unit
            | TypeEvidence::Nominal(..)
            | TypeEvidence::Function(..)
            | TypeEvidence::Sum(..)
    )
}

/// Each additional written operand needs one more known product node
/// down the right side of the current function's domain.
#[cfg(feature = "repl")]
pub(in crate::lsp) fn known_input_width(
    probe: &ToolingProbe<'_>,
    module: &Module,
    callee: &Expr,
    width: usize,
    load: &dyn Fn(&str) -> Option<Module>,
    bindings: &super::PromptValueTypes,
) -> bool {
    let types = CompletionTypes::for_prompt(probe, module, &[], load, bindings);
    let domain = types.expression(callee).domain();
    let mut tail = &domain;
    for _ in 1..width {
        let TypeEvidence::Product(_, rest) = tail else {
            return false;
        };
        tail = rest;
    }
    true
}

/// Apply the editor's UFCS decision after lexical shadowing. An ineligible
/// local still hides its namesake in the module.
#[cfg(feature = "repl-core")]
pub(crate) fn prompt_ufcs_rejections(
    probe: &ToolingProbe<'_>,
    module: Option<&Module>,
    load: &dyn Fn(&str) -> Option<Module>,
    bindings: &super::PromptValueTypes,
    locals: &[Candidate],
    providers: &[&Module],
    qualified: &[crate::scope_walk::QualifiedCandidate],
) -> HashSet<String> {
    let mut rejected = HashSet::new();
    let Some(cursor) = &probe.facts.cursor else {
        return rejected;
    };
    if cursor.ufcs.is_none()
        || probe.facts.suppression.is_some()
        || cursor.slot != crate::pass::parser::CursorSlot::Value
    {
        return rejected;
    }
    // A fresh prompt has a lexical scope even before entering a module.
    let empty = Module {
        path: crate::ast::ModulePath {
            segments: Vec::new(),
            span: Span::new(0, 0),
        },
        items: Vec::new(),
        imports: Vec::new(),
        meta: crate::ast::Meta::new(Span::new(0, 0)),
        doc: None,
    };
    let module = module.unwrap_or(&empty);
    let types = CompletionTypes::for_prompt(probe, module, providers, load, bindings);
    let Some(accepts) = types.ufcs() else {
        return rejected;
    };
    if cursor.path.is_some() {
        for candidate in qualified {
            let owner = providers
                .iter()
                .copied()
                .find(|provider| provider.path.segments.join("/") == candidate.owner)
                .unwrap_or(module);
            let ty = types.qualified_type(owner, candidate);
            if !accepts(ty.as_ref()) {
                rejected.insert(candidate.label.clone());
            }
        }
    } else {
        // Only local binders use spans from this fragment. A declaration
        // in progress still hides an outer name, even without type evidence.
        let shadowed: HashSet<_> = locals.iter().map(|c| c.label.as_str()).collect();
        let local = locals
            .iter()
            .filter(|c| matches!(c.origin, CandidateOrigin::Local(_)));
        let outer = types
            .outer
            .values()
            .filter(|c| !shadowed.contains(c.label.as_str()));
        for entry in local.chain(outer) {
            if let Some(value) = types.candidate_type(entry)
                && !accepts(Some(&value.ty))
            {
                rejected.insert(entry.label.clone());
            }
        }
    }
    rejected
}

#[cfg(all(test, feature = "repl-core"))]
#[test]
fn unknown_ufcs_receiver_keeps_the_lexical_list_without_loading_candidates() {
    let module = crate::pass::parser::parse("mod app; import lib {fn consume}").unwrap();
    let input = "missing.>";
    let probe = crate::pass::parser::probe_prompt(input, Some(input.len() as u32), None);
    assert!(probe.facts.cursor.as_ref().unwrap().ufcs.is_some());
    let rejected = prompt_ufcs_rejections(
        &probe,
        Some(&module),
        &|name| panic!("no candidate type is needed from {name}"),
        &Default::default(),
        &[],
        &[],
        &[],
    );
    assert!(rejected.is_empty());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TypeEvidence {
    Unknown,
    /// A binder in the selected declaration, used only while matching its scheme.
    SchemeVariable(String),
    Unit,
    Bottom,
    Nominal(Vec<String>, Vec<Self>),
    Function(Box<Self>, Box<Self>),
    Product(Box<Self>, Box<Self>),
    Sum(Box<Self>, Box<Self>),
    Forall(Box<Self>),
}

impl TypeEvidence {
    pub(super) fn may_match(&self, expected: &Self) -> bool {
        match (self, expected) {
            (Self::Unknown | Self::SchemeVariable(_), _)
            | (_, Self::Unknown | Self::SchemeVariable(_)) => true,
            (Self::Unit, Self::Unit) | (Self::Bottom, Self::Bottom) => true,
            (Self::Nominal(a, args), Self::Nominal(b, other)) => {
                a == b
                    && args.len() == other.len()
                    && args.iter().zip(other).all(|(a, b)| a.may_match(b))
            }
            (Self::Function(a, b), Self::Function(x, y))
            | (Self::Product(a, b), Self::Product(x, y))
            | (Self::Sum(a, b), Self::Sum(x, y)) => a.may_match(x) && b.may_match(y),
            (Self::Forall(a), Self::Forall(b)) => a.may_match(b),
            _ => false,
        }
    }

    fn applied_head(&self) -> &Self {
        let mut head = self;
        while let Self::Forall(body) = head {
            head = body;
        }
        head
    }

    pub(super) fn domain(&self) -> Self {
        match self.applied_head() {
            Self::Function(input, _) => input.as_ref().clone(),
            _ => Self::Unknown,
        }
    }

    pub(super) fn result(&self) -> Self {
        match self.applied_head() {
            Self::Function(_, output) => output.as_ref().clone(),
            _ => Self::Unknown,
        }
    }

    pub(super) fn allows_brackets(&self, count: usize) -> bool {
        let mut head = self;
        for _ in 0..count {
            match head {
                Self::Forall(body) => head = body,
                Self::Unknown => return true,
                _ => return false,
            }
        }
        true
    }

    pub(super) fn accepts_receiver(
        &self,
        receiver: &Self,
        flavor: crate::ast::UfcsFlavor,
        packet: Option<&Self>,
    ) -> bool {
        if matches!(receiver, Self::Unknown) {
            return true;
        }
        let Self::Function(input, _) = self.applied_head() else {
            return matches!(self.applied_head(), Self::Unknown);
        };
        if let Some(packet) = packet {
            return input.may_match(packet);
        }
        // A bare callee can still acquire a written argument group. A final
        // receiver can itself be a product occupying the whole remaining tail.
        if input.may_match(receiver) {
            return true;
        }
        let mut tail = input.as_ref();
        while let Self::Product(first, rest) = tail {
            if flavor.inserts_first() {
                return first.may_match(receiver);
            }
            if rest.may_match(receiver) {
                return true;
            }
            tail = rest;
        }
        false
    }
}

#[derive(Clone)]
pub(super) struct ValueType {
    pub(super) ty: Type,
    pub(super) macro_blocks: Option<Vec<Option<String>>>,
    import_kind: Option<ImportNameKind>,
}

pub(super) type ImportKinds = HashMap<Span, ImportNameKind>;

// Candidates carry the local token, including the destination of an alias.
// Its selector constrains both the offered item and any expression that
// would use its type to filter other candidates.
pub(super) fn named_imports(module: &Module) -> ImportKinds {
    module
        .imports
        .iter()
        .filter_map(|import| match &import.kind {
            ImportKind::Selective { items, .. } => Some(items),
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item {
            ImportItem::Name { kind, .. } => Some((item.as_local_name_with_span()?.1, *kind)),
            ImportItem::OperatorPattern { .. } => None,
        })
        .collect()
}

pub(super) fn declaration_kind(entry: &DocEntry<'_>) -> Option<ImportNameKind> {
    Some(match entry {
        DocEntry::Fn(_) | DocEntry::RecFn(_) | DocEntry::HostFn(_) => ImportNameKind::Function,
        DocEntry::Macro(_) => ImportNameKind::Macro,
        DocEntry::LiteralAlias(_) => ImportNameKind::Literal,
        DocEntry::TypeAlias(..)
        | DocEntry::Newtype(..)
        | DocEntry::HostType(_)
        | DocEntry::Labels(..)
        | DocEntry::LabelNominal { .. } => ImportNameKind::Type,
        DocEntry::Op(..) | DocEntry::VariadicOperator(..) => return None,
    })
}

struct ModuleTypes {
    imports: HashSet<String>,
    declarations: HashMap<String, Option<(Span, ValueType)>>,
    nominals: HashMap<String, Option<usize>>,
    aliases: HashMap<String, Type>,
}

fn signature_type(sig: &crate::ast::Signature, ret: Type, span: Span) -> Type {
    if !sig
        .params
        .iter()
        .any(|param| matches!(param, SignatureParam::Value(value) if value.ty.is_none()))
    {
        return sig.signature_ty(ret, span);
    }
    // Surface parameters can carry their type in the pattern. Lambdas
    // can also leave an entire slot for the enclosing context.
    let mut sig = sig.clone();
    for param in &mut sig.params {
        if let SignatureParam::Value(value) = param
            && value.ty.is_none()
        {
            value.ty = Some(value.pattern.as_ref().map_or_else(
                || Type::Infer {
                    meta: crate::ast::Meta::new(value.meta.span),
                    ext: (),
                },
                ParamPattern::outer_type,
            ));
        }
    }
    sig.signature_ty(ret, span)
}

impl ModuleTypes {
    fn new(module: &Module, consumer: &Module) -> Self {
        let mut facts = Self {
            imports: module
                .imports
                .iter()
                .filter_map(|i| match &i.kind {
                    crate::ast::ImportKind::Selective { from: path, .. }
                    | crate::ast::ImportKind::Qualified { path, .. } => {
                        Some(path.segments.join("/"))
                    }
                    _ => None,
                })
                .collect(),
            declarations: HashMap::new(),
            nominals: HashMap::new(),
            aliases: HashMap::new(),
        };
        let qualify = |ty: &Type| {
            crate::pass::resolve::qualify_contract_type_in_module(ty, module, &HashMap::new())
        };
        for entry in documented_items_module(module) {
            let name = entry.name().to_owned();
            let import_kind = declaration_kind(&entry);
            let mut macro_blocks = None;
            let nominal_params = match &entry {
                DocEntry::HostType(t) => Some(&t.type_params),
                DocEntry::Newtype(t, _) => Some(&t.type_params),
                DocEntry::LabelNominal { entry, .. } => Some(&entry.type_params),
                _ => None,
            };
            if let Some(params) = nominal_params {
                let arity = params
                    .iter()
                    .all(|p| p.effective_kind() == Kind::Star)
                    .then_some(params.len());
                facts.nominals.insert(name, arity);
                continue;
            }
            let (span, ty) = match entry {
                DocEntry::TypeAlias(alias, _) => {
                    let mut body = alias.body.clone();
                    for param in alias.type_params.iter().rev() {
                        body = Type::Forall {
                            param: param.clone(),
                            body: Box::new(body),
                            meta: alias.meta.clone(),
                        };
                    }
                    facts.aliases.insert(name, qualify(&body));
                    continue;
                }
                _ if module.path != consumer.path
                    && !crate::pass::resolve::is_visible(entry.visibility(), &consumer.path) =>
                {
                    continue;
                }
                DocEntry::Fn(f) => (
                    f.meta.span,
                    signature_type(&f.sig, f.ret.clone(), f.meta.span),
                ),
                DocEntry::RecFn(f) => (
                    f.meta.span,
                    signature_type(&f.sig, f.ret.clone(), f.meta.span),
                ),
                DocEntry::HostFn(f) => {
                    let scheme = crate::pass::typecheck_core::synth_env_fn_def(f, f.meta.span);
                    (f.meta.span, scheme.ty.as_type().clone())
                }
                DocEntry::Macro(m) => {
                    macro_blocks = Some(
                        m.trailing_blocks
                            .iter()
                            .map(|b| b.label.as_ref().map(|l| l.name.clone()))
                            .collect(),
                    );
                    (m.meta.span, m.call_ty.clone())
                }
                _ => continue,
            };
            facts
                .declarations
                .entry(name)
                .and_modify(|ambiguous| *ambiguous = None)
                .or_insert_with(|| {
                    Some((
                        span,
                        ValueType {
                            ty: qualify(&ty),
                            macro_blocks,
                            import_kind,
                        },
                    ))
                });
        }
        facts
    }
}

/// A selected qualified callee can occur even when the candidate itself is
/// unqualified. Its provider is read through the same current overlay catalog.
pub(super) struct CompletionTypes<'a, 's> {
    probe: &'a ToolingProbe<'s>,
    module: &'a Module,
    owner: String,
    modules: RefCell<HashMap<String, Option<ModuleTypes>>>,
    import_kinds: ImportKinds,
    load: &'a dyn Fn(&str) -> Option<Module>,
    locals: HashMap<Span, Type>,
    binders: HashMap<String, Kind>,
    outer: HashMap<String, Candidate>,
    prompt_values: Option<&'a super::PromptValueTypes>,
}

impl<'a, 's> CompletionTypes<'a, 's> {
    #[cfg(feature = "repl-core")]
    fn for_prompt(
        probe: &'a ToolingProbe<'s>,
        module: &'a Module,
        providers: &[&Module],
        load: &'a dyn Fn(&str) -> Option<Module>,
        bindings: &'a super::PromptValueTypes,
    ) -> Self {
        Self::new(
            probe,
            module,
            providers,
            load,
            named_imports(module),
            Some(bindings),
        )
    }

    pub(super) fn new(
        probe: &'a ToolingProbe<'s>,
        module: &'a Module,
        providers: &[&Module],
        load: &'a dyn Fn(&str) -> Option<Module>,
        import_kinds: ImportKinds,
        prompt_values: Option<&'a super::PromptValueTypes>,
    ) -> Self {
        let modules = std::iter::once(module)
            .chain(providers.iter().copied())
            .map(|owner| {
                (
                    owner.path.segments.join("/"),
                    Some(ModuleTypes::new(owner, module)),
                )
            })
            .collect();
        let mut types = Self {
            probe,
            module,
            owner: module.path.segments.join("/"),
            load,
            modules: RefCell::new(modules),
            import_kinds,
            locals: HashMap::new(),
            binders: HashMap::new(),
            // Prompt offsets refer only to the edited fragment. Its outer
            // scope starts after the last declaration of the entered module.
            outer: prompt_values
                .map(|_| {
                    crate::scope_walk::in_scope_candidates(module, u32::MAX)
                        .into_iter()
                        .map(|entry| (entry.label.clone(), entry))
                        .collect()
                })
                .unwrap_or_default(),
            prompt_values,
        };
        for prefix in &probe.facts.scope_prefix {
            match &prefix.syntax {
                ScopeSyntax::Signature(sig) => {
                    for p in &sig.params {
                        if let SignatureParam::Type(t) = p {
                            types.binders.insert(t.name.clone(), t.effective_kind());
                        }
                    }
                }
                ScopeSyntax::TypeParameters(params)
                | ScopeSyntax::Binding {
                    type_params: params,
                    ..
                } => {
                    for t in params {
                        types.binders.insert(t.name.clone(), t.effective_kind());
                    }
                }
                _ => {}
            }
        }
        for prefix in &probe.facts.scope_prefix {
            match &prefix.syntax {
                ScopeSyntax::Signature(sig) => {
                    for p in &sig.params {
                        if let SignatureParam::Value(p) = p {
                            if let Some(ty) = &p.ty {
                                types.locals.insert(p.meta.span, types.source_type(ty));
                            }
                            if let Some(pattern) = &p.pattern {
                                if p.binding_name().is_some() {
                                    types.locals.insert(
                                        p.meta.span,
                                        types.source_type(&pattern.outer_type()),
                                    );
                                }
                                types.add_pattern(pattern);
                            }
                        }
                    }
                }
                ScopeSyntax::Binding {
                    name,
                    annotation,
                    initializer,
                    pattern,
                    ..
                } => {
                    if let Some((_, span)) = name {
                        let ty =
                            annotation
                                .as_ref()
                                .map(|ty| types.source_type(ty))
                                .or_else(|| {
                                    initializer
                                        .as_ref()
                                        .and_then(|expr| types.expression_type(expr, 0))
                                });
                        if let Some(ty) = ty {
                            types.locals.insert(*span, ty);
                        }
                    }
                    if let Some(p) = pattern {
                        types.add_pattern(p);
                    }
                }
                _ => {}
            }
        }
        types
    }

    /// Select the adjacent written call layer once per cursor. A missing
    /// receiver type cannot rule out a lexical candidate.
    pub(super) fn ufcs(&self) -> Option<impl Fn(Option<&Type>) -> bool + '_> {
        let call = self.probe.facts.cursor.as_ref()?.ufcs.as_ref()?;
        let receiver = self.expression(&call.receiver);
        if matches!(receiver, TypeEvidence::Unknown) {
            return None;
        }
        let packet = call.arguments.as_ref().map(|args| {
            let mut written: Vec<_> = args
                .iter()
                .map(|arg| match arg {
                    CallArg::Value(value) => self.expression(value),
                    CallArg::Type(_) => TypeEvidence::Unknown,
                })
                .collect();
            call.flavor.insert_receiver(&mut written, receiver.clone());
            TypeEvidence::packet(written.into_iter())
        });
        let arguments = call.type_arguments.iter().collect::<Vec<_>>();
        Some(move |ty: Option<&Type>| {
            let applied = self.applied(ty, &arguments);
            (arguments.is_empty() || self.applied(ty, &[]).allows_brackets(arguments.len()))
                && applied.accepts_receiver(&receiver, call.flavor, packet.as_ref())
                && (!matches!(applied, TypeEvidence::Forall(_))
                    || packet.as_ref().is_none_or(|packet| {
                        self.allows_generic_call(ty, &arguments, packet, &TypeEvidence::Unknown)
                    }))
        })
    }

    /// A checked declaration can resolve holes inside a partial annotation
    /// as well as a missing leaf. Use the same binding as the item detail.
    pub(super) fn refine_local_types(
        &mut self,
        metadata: &super::CompletionMetadata<'_>,
        candidates: &[Candidate],
    ) {
        for candidate in candidates {
            if let CandidateOrigin::Local(span) = candidate.origin
                && self
                    .locals
                    .get(&span)
                    .is_none_or(crate::pass::typecheck_core::type_contains_infer)
                && let Some(declaration) = metadata.declaration_type(candidate)
            {
                self.locals
                    .insert(span, crate::ast::convert_type(declaration.ty));
            }
        }
    }

    fn add_pattern(&mut self, pattern: &ParamPattern) {
        for element in &pattern.elems {
            match element {
                ParamPatternElem::Bind { name_span, ty, .. } => {
                    self.locals.insert(*name_span, self.source_type(ty));
                }
                ParamPatternElem::Tuple(inner) => self.add_pattern(inner),
                ParamPatternElem::BindTuple {
                    name_span, inner, ..
                } => {
                    self.locals
                        .insert(*name_span, self.source_type(&inner.outer_type()));
                    self.add_pattern(inner);
                }
            }
        }
    }

    fn source_type(&self, ty: &Type) -> Type {
        crate::pass::resolve::qualify_contract_type_in_module(ty, self.module, &self.binders)
    }

    pub(super) fn annotation(&self, ty: &Type) -> TypeEvidence {
        self.project(&self.source_type(ty))
    }

    fn apply_type(scheme: &Type, argument: Type) -> Option<Type> {
        let Type::Forall { param, body, .. } = scheme else {
            return None;
        };
        // This is a request on unvalidated source. A succession of aliases
        // duplicating their parameter must not build exponentially large trees.
        fn safe_argument(ty: &Type, budget: &mut usize, cannot_apply: Option<&str>) -> Option<()> {
            *budget = budget.checked_sub(1)?;
            match ty {
                Type::Function {
                    param: a, ret: b, ..
                }
                | Type::Product {
                    left: a, right: b, ..
                }
                | Type::Sum {
                    left: a, right: b, ..
                } => {
                    safe_argument(a, budget, cannot_apply)?;
                    safe_argument(b, budget, cannot_apply)?;
                }
                Type::Forall { param, body, .. } => {
                    safe_argument(
                        body,
                        budget,
                        cannot_apply.filter(|name| *name != param.name),
                    )?;
                }
                Type::Path { segments, args, .. } => {
                    if let [head] = segments.as_slice()
                        && !args.is_empty()
                        && cannot_apply == Some(head.as_str())
                    {
                        return None;
                    }
                    for a in args {
                        safe_argument(a, budget, cannot_apply)?;
                    }
                }
                _ => {}
            }
            Some(())
        }
        let mut available = 256;
        // Only path-valued substitutions can acquire further type arguments.
        // Invalid live edits must not violate the typechecker's precondition.
        let cannot_apply = (!matches!(argument, Type::Path { .. })).then_some(param.name.as_str());
        safe_argument(body, &mut available, cannot_apply)?;
        safe_argument(&argument, &mut available, None)?;
        Some(crate::pass::typecheck_core::subst_type(
            body,
            &HashMap::from([(param.name.clone(), argument)]),
        ))
    }

    fn load_owner(&self, owner: &str) {
        if owner.is_empty() {
            return;
        }
        let modules = self.modules.borrow();
        if modules.contains_key(owner)
            || !modules
                .values()
                .flatten()
                .any(|m| m.imports.contains(owner))
        {
            return;
        }
        drop(modules);
        let facts = (self.load)(owner).map(|module| ModuleTypes::new(&module, self.module));
        self.modules.borrow_mut().insert(owner.to_owned(), facts);
    }

    fn expand_alias(&self, ty: &Type) -> Option<Type> {
        let Type::Path { segments, args, .. } = ty else {
            return None;
        };
        let (name, owner) = segments.split_last()?;
        let owner = owner.join("/");
        self.load_owner(&owner);
        let modules = self.modules.borrow();
        let mut body = modules
            .get(&owner)?
            .as_ref()?
            .aliases
            .get(name.as_str())?
            .clone();
        for argument in args {
            body = Self::apply_type(&body, argument.clone())?;
        }
        Some(body)
    }

    fn project(&self, ty: &Type) -> TypeEvidence {
        // Cursor requests also run on unchecked overlays. Bound alias expansion
        // independently of the number of eligible names, including cyclic edits.
        self.project_inner(ty, &HashSet::new(), &mut 256)
    }

    fn project_inner(&self, ty: &Type, scheme: &HashSet<String>, fuel: &mut usize) -> TypeEvidence {
        use TypeEvidence as E;
        if *fuel == 0 {
            return E::Unknown;
        }
        *fuel -= 1;
        if let Some(body) = self.expand_alias(ty) {
            return self.project_inner(&body, scheme, fuel);
        }
        let mut child = |ty| Box::new(self.project_inner(ty, scheme, fuel));
        match ty {
            Type::Unit { .. } => E::Unit,
            Type::Bottom { .. } => E::Bottom,
            Type::Function { param, ret, .. } => E::Function(child(param), child(ret)),
            Type::Product { left, right, .. } => E::Product(child(left), child(right)),
            Type::Sum { left, right, .. } => E::Sum(child(left), child(right)),
            Type::Forall { body, .. } => E::Forall(child(body)),
            Type::Path { segments, args, .. } => {
                if let [binder] = segments.as_slice()
                    && args.is_empty()
                    && scheme.contains(binder.as_str())
                {
                    return E::SchemeVariable(binder.name.clone());
                }
                let name: Vec<_> = segments.iter().map(|s| s.name.clone()).collect();
                if segments.split_last().is_some_and(|(leaf, owner)| {
                    self.modules
                        .borrow()
                        .get(&owner.join("/"))
                        .and_then(Option::as_ref)
                        .is_some_and(|m| m.nominals.contains_key(leaf.as_str()))
                }) {
                    E::Nominal(
                        name,
                        args.iter()
                            .map(|t| self.project_inner(t, scheme, fuel))
                            .collect(),
                    )
                } else {
                    E::Unknown
                }
            }
            Type::Infer { .. } => E::Unknown,
            Type::Goal { ext, .. } => match *ext {},
        }
    }

    fn declaration(&self, owner: &str, label: &str, span: Option<Span>) -> Option<ValueType> {
        if self.prompt_values.is_some() {
            self.load_owner(owner);
        }
        let modules = self.modules.borrow();
        modules
            .get(owner)?
            .as_ref()?
            .declarations
            .get(label)
            .and_then(Option::as_ref)
            .filter(|(declaration, _)| span.is_none_or(|selected| selected == *declaration))
            .map(|(_, ty)| {
                let mut value = ty.clone();
                if let Some(binding) = self
                    .prompt_values
                    .and_then(|values| values.get(owner))
                    .and_then(|values| values.get(label))
                {
                    value.ty = binding.clone();
                }
                value
            })
    }

    pub(super) fn qualified_type(
        &self,
        owner: &Module,
        candidate: &crate::scope_walk::QualifiedCandidate,
    ) -> Option<Type> {
        if let Some(ty) = &candidate.member_type {
            Some(crate::pass::resolve::qualify_contract_type_in_module(
                ty,
                owner,
                &HashMap::new(),
            ))
        } else {
            self.declaration(&candidate.owner, &candidate.label, None)
                .map(|value| value.ty)
        }
    }

    pub(super) fn candidate_type(&self, candidate: &Candidate) -> Option<ValueType> {
        match &candidate.origin {
            CandidateOrigin::Local(span) => self.locals.get(span).cloned().map(|ty| ValueType {
                ty,
                macro_blocks: None,
                import_kind: None,
            }),
            CandidateOrigin::Declaration(span) => {
                self.declaration(&self.owner, &candidate.label, Some(*span))
            }
            CandidateOrigin::Import {
                provider,
                source,
                span,
            } => {
                let written = *self.import_kinds.get(span)?;
                self.declaration(provider, source, None)
                    .filter(|value| value.import_kind == Some(written))
            }
            _ => None,
        }
    }

    pub(super) fn applied(&self, candidate: Option<&Type>, arguments: &[&Type]) -> TypeEvidence {
        let Some(ty) = candidate else {
            return TypeEvidence::Unknown;
        };
        if arguments.is_empty() {
            return self.project(ty);
        }
        self.explicit_scheme(ty, arguments)
            .map_or(TypeEvidence::Unknown, |ty| self.project(&ty))
    }

    fn explicit_scheme(&self, ty: &Type, arguments: &[&Type]) -> Option<Type> {
        arguments.iter().try_fold(ty.clone(), |scheme, arg| {
            Self::apply_type(&scheme, self.source_type(arg))
        })
    }

    pub(super) fn block_header(
        &self,
        name: &str,
        offset: u32,
    ) -> Option<crate::scope_walk::BlockHeader> {
        crate::scope_walk::selected_block_header(self.module, name, offset, self.load)
    }

    pub(super) fn expression(&self, expr: &Expr) -> TypeEvidence {
        self.expression_at(expr, 0)
    }

    /// The repaired parse contains one extra ASCII byte before this whole
    /// expression. Resolve every value in the original buffer's lexical scope.
    pub(super) fn expression_after_insert(&self, expr: &Expr) -> TypeEvidence {
        self.expression_at(expr, 1)
    }

    fn expression_at(&self, expr: &Expr, inserted_bytes: u32) -> TypeEvidence {
        self.expression_type(expr, inserted_bytes)
            .map_or(TypeEvidence::Unknown, |ty| self.project(&ty))
    }

    fn path_type(&self, segments: &[crate::ast::PathSegment], inserted_bytes: u32) -> Option<Type> {
        let head = segments.first()?;
        let candidates = crate::scope_walk::tooling_value_candidates(
            self.probe,
            head.span.start.checked_sub(inserted_bytes)?,
        );
        let binding = if let Some(found) = candidates.iter().find(|c| c.label == head.name) {
            // A prompt declaration or import span cannot select an item
            // at the same byte offset in the saved module.
            if self.prompt_values.is_some() && !matches!(found.origin, CandidateOrigin::Local(_)) {
                return None;
            }
            found
        } else {
            self.outer.get(head.as_str())?
        };
        match segments {
            [_] => self.candidate_type(binding).map(|value| value.ty),
            [_, member] => {
                let CandidateOrigin::QualifiedImport(span) = binding.origin else {
                    return None;
                };
                let import = self.module.imports.iter().find(|i| i.span == span)?;
                let crate::ast::ImportKind::Qualified { path, .. } = &import.kind else {
                    return None;
                };
                let owner = path.segments.join("/");
                self.load_owner(&owner);
                self.declaration(&owner, &member.name, None)
                    .map(|value| value.ty)
            }
            _ => None,
        }
    }

    fn expression_type(&self, expr: &Expr, inserted_bytes: u32) -> Option<Type> {
        match expr {
            Expr::Unit { meta, .. } => Some(Type::Unit { meta: meta.clone() }),
            Expr::FnExpr {
                sig, ret_ty, meta, ..
            } => {
                let ret = ret_ty.clone().unwrap_or_else(|| Type::Infer {
                    meta: crate::ast::Meta::new(meta.span),
                    ext: (),
                });
                Some(self.source_type(&signature_type(sig, ret, meta.span)))
            }
            Expr::Path { segments, .. } => self.path_type(segments, inserted_bytes),
            Expr::Call { callee, args, .. } if matches!(args.as_slice(), [CallArg::Type(_)]) => {
                let [CallArg::Type(ty)] = args.as_slice() else {
                    unreachable!()
                };
                Self::apply_type(
                    &self.expression_type(callee, inserted_bytes)?,
                    self.source_type(ty),
                )
            }
            Expr::Call { callee, args, .. } => self.call_result(callee, args, None, inserted_bytes),
            Expr::Ufcs {
                callee,
                args,
                receiver,
                flavor,
                ..
            } => self.call_result(callee, args, Some((receiver, *flavor)), inserted_bytes),
            Expr::Tuple { items, .. } => {
                let types = items
                    .iter()
                    .map(|item| self.expression_type(item, inserted_bytes))
                    .collect::<Option<_>>()?;
                Some(crate::ast::build_product_right_fold(types, expr.span()))
            }
            Expr::StrLit {
                annotation: Some(ty),
                ..
            }
            | Expr::IntLit {
                annotation: Some(ty),
                ..
            }
            | Expr::FloatLit {
                annotation: Some(ty),
                ..
            }
            | Expr::BoolLit {
                annotation: Some(ty),
                ..
            } => Some(self.source_type(ty)),
            _ => None,
        }
    }
}
