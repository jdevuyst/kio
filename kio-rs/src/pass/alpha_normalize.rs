//! Capture-avoiding lexical binder names at the shared checker boundary.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::ast::{Expr, Module, Phase, Type, TypeParam};
use crate::pass::binder_presentation::BinderPresentation;
use crate::pass::resolve::Package;
use crate::pass::visit_mut::{TypecheckVisitMut, TypecheckVisitPhase, walk_type};
use crate::span::Span;

/// Proof that lexical type binders in `package` have been alpha-normalized.
#[derive(Debug, Clone)]
pub(crate) struct AlphaNormalizedPackage<P: TypecheckVisitPhase> {
    package: Box<Package<P>>,
    presentation: Arc<BinderPresentation>,
}

/// Proof that lexical type binders in one auxiliary module were normalized.
#[cfg(any(feature = "surface", feature = "prime"))]
pub(crate) struct AlphaNormalizedModule<P: TypecheckVisitPhase> {
    module: Module<P>,
    presentation: BinderPresentation,
}

#[cfg(any(feature = "surface", feature = "prime"))]
impl<P: TypecheckVisitPhase> AlphaNormalizedModule<P> {
    pub(crate) fn module(&self) -> &Module<P> {
        &self.module
    }

    pub(crate) fn presentation(&self) -> &BinderPresentation {
        &self.presentation
    }
}

impl<P: TypecheckVisitPhase> AlphaNormalizedPackage<P> {
    pub(crate) fn package(&self) -> &Package<P> {
        &self.package
    }

    #[cfg(any(feature = "surface", feature = "prime"))]
    pub(crate) fn presentation(&self) -> &BinderPresentation {
        &self.presentation
    }

    pub(crate) fn presentation_arc(&self) -> Arc<BinderPresentation> {
        self.presentation.clone()
    }

    #[cfg(any(feature = "surface", feature = "cli", all(test, feature = "prime")))]
    pub(crate) fn renormalize_after<Q, F>(self, transform: F) -> AlphaNormalizedPackage<Q>
    where
        Q: TypecheckVisitPhase + Phase<FnBody = Expr<Q>>,
        F: FnOnce(Package<P>) -> Package<Q>,
    {
        renormalize_package(transform(*self.package), self.presentation)
    }

    pub(crate) fn into_parts(self) -> (Package<P>, BinderPresentation) {
        let presentation = Arc::unwrap_or_clone(self.presentation);
        (*self.package, presentation)
    }
}

impl<P: TypecheckVisitPhase> std::ops::Deref for AlphaNormalizedPackage<P> {
    type Target = Package<P>;

    fn deref(&self) -> &Self::Target {
        &self.package
    }
}

pub(crate) fn normalize_package<P>(package: &Package<P>) -> AlphaNormalizedPackage<P>
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    alpha_normalize_owned_package(package.clone())
}

pub(crate) fn alpha_normalize_owned_package<P>(package: Package<P>) -> AlphaNormalizedPackage<P>
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    let (package, presentation) = normalize_owned_package(package, true, OccurrencePolicy::Refresh);
    AlphaNormalizedPackage {
        package,
        presentation: Arc::new(presentation),
    }
}

#[cfg(feature = "surface")]
pub(crate) fn normalize_transformed_package<P>(package: &Package<P>) -> AlphaNormalizedPackage<P>
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    let (package, presentation) =
        normalize_owned_package(package.clone(), false, OccurrencePolicy::Refresh);
    AlphaNormalizedPackage {
        package,
        presentation: Arc::new(presentation),
    }
}

#[cfg(any(feature = "surface", feature = "cli", all(test, feature = "prime")))]
pub(crate) fn renormalize_package<P>(
    package: Package<P>,
    presentation: Arc<BinderPresentation>,
) -> AlphaNormalizedPackage<P>
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    let (package, _) = normalize_owned_package(package, false, OccurrencePolicy::Refresh);
    AlphaNormalizedPackage {
        package,
        presentation,
    }
}

/// Reestablish binder normalization after filtering one checked derivation.
/// Retained bodies remain paired with that derivation's elaboration tables.
#[cfg(feature = "surface")]
pub(crate) fn renormalize_checked_package<P>(
    package: Package<P>,
    presentation: Arc<BinderPresentation>,
) -> AlphaNormalizedPackage<P>
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    let (package, _) = normalize_owned_package(package, false, OccurrencePolicy::Preserve);
    AlphaNormalizedPackage {
        package,
        presentation,
    }
}

fn normalize_owned_package<P>(
    mut package: Package<P>,
    protect_synthesized_call_heads: bool,
    occurrences: OccurrencePolicy,
) -> (Box<Package<P>>, BinderPresentation)
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    let mut normalizer = PackageNormalizer {
        presentation: BinderPresentation::default(),
        protect_synthesized_call_heads,
        occurrences,
    };
    normalizer.visit_package(&mut package);
    (Box::new(package), normalizer.presentation)
}

#[cfg(any(feature = "surface", feature = "prime"))]
pub(crate) fn normalize_module<P>(module: &Module<P>) -> AlphaNormalizedModule<P>
where
    P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>,
{
    let mut module = module.clone();
    let mut presentation = BinderPresentation::default();
    normalize_module_in_place(
        &mut module,
        &mut presentation,
        true,
        OccurrencePolicy::Refresh,
    );
    AlphaNormalizedModule {
        module,
        presentation,
    }
}

struct PackageNormalizer {
    presentation: BinderPresentation,
    protect_synthesized_call_heads: bool,
    occurrences: OccurrencePolicy,
}

#[derive(Clone, Copy)]
enum OccurrencePolicy {
    Refresh,
    #[cfg(feature = "surface")]
    Preserve,
}

pub(crate) fn erase_package_occurrences<P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>>(
    package: &mut Package<P>,
) {
    OccurrenceEraser.visit_package(package);
}

#[cfg(any(feature = "surface", feature = "prime"))]
pub(crate) fn erase_module_occurrences<P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>>(
    module: &mut Module<P>,
) {
    OccurrenceEraser.visit_module(module);
}

struct OccurrenceEraser;

impl<P: TypecheckVisitPhase> TypecheckVisitMut<P> for OccurrenceEraser {
    fn enter_type_binder(&mut self, param: &mut TypeParam, _scope: Span) {
        param.presentation = Default::default();
    }

    fn visit_expr(&mut self, expr: &mut crate::ast::Expr<P>) {
        *expr.occurrence_mut() = Default::default();
        if let crate::ast::Expr::UserMacro { stages, .. }
        | crate::ast::Expr::RecCall { stages, .. }
        | crate::ast::Expr::BlockCall { prefix: stages, .. } = expr
        {
            for stage in stages {
                stage.occurrence = Default::default();
            }
        }
        crate::pass::visit_mut::walk_expr(self, expr);
    }
}

impl<P: TypecheckVisitPhase> TypecheckVisitMut<P> for PackageNormalizer {
    fn visit_module(&mut self, module: &mut Module<P>)
    where
        P: Phase<FnBody = Expr<P>>,
    {
        normalize_module_in_place(
            module,
            &mut self.presentation,
            self.protect_synthesized_call_heads,
            self.occurrences,
        );
    }
}

fn normalize_module_in_place<P: TypecheckVisitPhase + Phase<FnBody = Expr<P>>>(
    module: &mut Module<P>,
    presentation: &mut BinderPresentation,
    protect_synthesized_call_heads: bool,
    occurrences: OccurrencePolicy,
) {
    let module_path = module
        .path
        .segments
        .iter()
        .map(|segment| segment.name.as_str())
        .collect::<Vec<_>>()
        .join("/");
    let captures = if protect_synthesized_call_heads {
        local_value_captures(module)
    } else {
        HashMap::new()
    };
    for item in &mut module.items {
        let mut names = CollectedNames::default();
        NameCollector {
            names: &mut names,
            captures: &captures,
        }
        .visit_item(item);
        if !protect_synthesized_call_heads {
            names.protected_value_names.clear();
            names.protected_value_paths.clear();
        }
        BinderNormalizer::new(&module_path, presentation, names, occurrences).visit_item(item);
    }
}

/// Give every slot a distinct name before generating a call that needs
/// all of them in scope at once. Only the signature can affect these names.
#[cfg(any(feature = "surface", feature = "cli"))]
pub(crate) fn normalize_forwarding_signature<P: Phase>(
    sig: &mut crate::ast::Signature<P>,
    ret: &mut Type<P>,
    span: Span,
) {
    use super::visit_mut::{enter_signature, exit_signature};
    let mut names = CollectedNames::default();
    let mut collect = NameCollector {
        names: &mut names,
        captures: &HashMap::new(),
    };
    enter_signature(&mut collect, sig, span);
    collect.visit_type(ret);
    exit_signature(&mut collect, sig, span);

    let mut unused = BinderPresentation::default();
    let mut rename = BinderNormalizer::new("", &mut unused, names, OccurrencePolicy::Refresh);
    enter_signature(&mut rename, sig, span);
    rename.visit_type(ret);
    exit_signature(&mut rename, sig, span);
}

/// A capture from this module replays as an unqualified reference. A
/// selective import replays with a module qualifier, even if the macro
/// used a single name. Neither it nor a macro the item never invokes
/// should rename an unrelated parameter in a public signature.
fn local_value_captures<P: Phase>(module: &Module<P>) -> HashMap<String, Vec<String>> {
    use crate::ast::Item;
    let local = std::cell::LazyCell::new(|| {
        module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::FnDef(f) => Some(f.name.as_str()),
                Item::HostFn(h) => Some(h.name.as_str()),
                _ => None,
            })
            .collect::<HashSet<_>>()
    });
    let mut captures: HashMap<String, Vec<String>> = HashMap::new();
    for item in &module.items {
        if let Item::Macro(def, _) = item {
            for capture in &def.captures {
                if let [name] = capture.segments.as_slice()
                    && local.contains(name.as_str())
                {
                    captures
                        .entry(def.name.clone())
                        .or_default()
                        .push(name.name.clone());
                }
            }
        }
    }
    captures
}

/// A later parameter hides the written name of this input. Until alpha
/// normalization its projections need a private key. The separator cannot
/// occur in an identifier. Preserve the spelling for the same allocation
/// and source presentation as an ordinary shadowed parameter.
#[cfg(feature = "surface")]
pub(super) fn shadowed_pattern_input(id: crate::ast::NodeId, written: &str) -> String {
    format!("__pat_param_n{}__:{written}", id.0)
}

pub(super) fn projected_input_spelling(key: &str) -> Option<&str> {
    let (id, written) = key.strip_prefix("__pat_param_n")?.split_once("__:")?;
    id.parse::<u64>().ok()?;
    Some(written)
}

fn binding_keys(key: &str) -> impl Iterator<Item = &str> {
    std::iter::once(key).chain(projected_input_spelling(key))
}

#[derive(Default)]
struct CollectedNames {
    occupied: HashSet<String>,
    protected_value_names: HashSet<String>,
    protected_value_paths: HashSet<(Span, String)>,
}

struct NameCollector<'a> {
    names: &'a mut CollectedNames,
    captures: &'a HashMap<String, Vec<String>>,
}

impl<P: Phase> TypecheckVisitMut<P> for NameCollector<'_> {
    fn enter_type_binder(&mut self, param: &mut TypeParam, _scope: Span) {
        self.names.occupied.insert(param.name.clone());
    }

    fn enter_value_binder(&mut self, name: &mut String, _span: Span, _scope: Span) {
        self.names
            .occupied
            .extend(binding_keys(name).map(str::to_owned));
    }

    fn visit_type(&mut self, ty: &mut Type<P>) {
        if let Type::Path { segments, .. } = ty
            && let [segment] = segments.as_slice()
        {
            self.names.occupied.insert(segment.name.clone());
        }
        walk_type(self, ty);
    }

    fn visit_expr(&mut self, expr: &mut crate::ast::Expr<P>)
    where
        P: crate::pass::visit_mut::ExpressionVisitPhase,
    {
        let selected = match &*expr {
            Expr::UserMacro { name, .. } => Some(name.as_str()),
            Expr::Ufcs {
                callee,
                macro_call: Some(_),
                ..
            } => match callee.as_ref() {
                Expr::Path { segments, .. } if segments.len() == 1 => Some(segments[0].as_str()),
                _ => None,
            },
            _ => None,
        };
        if let Some(captures) = selected.and_then(|name| self.captures.get(name)) {
            for capture in captures {
                // Protect against both an authored binder and a fresh name
                // allocated for some other binder in this item.
                self.names.occupied.insert(capture.clone());
                self.names.protected_value_names.insert(capture.clone());
            }
        }
        if let crate::ast::Expr::Path { segments, .. } = expr
            && let [segment] = segments.as_slice()
        {
            self.names.occupied.insert(segment.name.clone());
        }
        if let crate::ast::Expr::Call { callee, meta, .. } = expr
            && let crate::ast::Expr::Path {
                segments,
                meta: callee_meta,
                ..
            } = callee.as_ref()
            && callee_meta.span == meta.span
            && let [segment] = segments.as_slice()
        {
            self.names
                .protected_value_names
                .insert(segment.name.clone());
            self.names
                .protected_value_paths
                .insert((segment.span, segment.name.clone()));
        }
        crate::pass::visit_mut::walk_expr(self, expr);
    }
}

struct BinderNormalizer<'a> {
    module_path: &'a str,
    occurrences: OccurrencePolicy,
    presentation: &'a mut BinderPresentation,
    occupied: HashSet<String>,
    type_bindings: HashMap<String, Vec<String>>,
    type_stack: Vec<String>,
    protected_value_names: HashSet<String>,
    protected_value_paths: HashSet<(Span, String)>,
    value_bindings: HashMap<String, Vec<String>>,
    value_stack: Vec<String>,
}

impl<'a> BinderNormalizer<'a> {
    fn new(
        module_path: &'a str,
        presentation: &'a mut BinderPresentation,
        names: CollectedNames,
        occurrences: OccurrencePolicy,
    ) -> Self {
        Self {
            module_path,
            occurrences,
            presentation,
            occupied: names.occupied,
            type_bindings: HashMap::new(),
            type_stack: Vec::new(),
            protected_value_names: names.protected_value_names,
            protected_value_paths: names.protected_value_paths,
            value_bindings: HashMap::new(),
            value_stack: Vec::new(),
        }
    }

    fn fresh_shadow(&mut self, source: &str) -> String {
        for suffix in 2usize.. {
            let candidate = crate::naming::indexed_name(source, suffix);
            if self.occupied.insert(candidate.clone()) {
                return candidate;
            }
        }
        unreachable!("unbounded lexical-binder suffix search must find a fresh name")
    }
}

/// The typed dependency key also needs to know when a binder's
/// spelling depends on the other names in its defining item.
pub(crate) fn type_binder_needs_fresh_name(name: &str, already_bound: bool) -> bool {
    already_bound
        || crate::comptime::ComptimeBuiltin::from_public_name(name)
            .is_some_and(crate::comptime::ComptimeBuiltin::is_type_name)
}

impl<P: Phase> TypecheckVisitMut<P> for BinderNormalizer<'_> {
    fn enter_type_binder(&mut self, param: &mut TypeParam, _scope: Span) {
        let source = param.name.clone();
        let already_bound = self.type_bindings.contains_key(&source);
        let normalized = if type_binder_needs_fresh_name(&source, already_bound) {
            self.fresh_shadow(&source)
        } else {
            source.clone()
        };
        self.presentation.record_name(
            self.module_path,
            param.span,
            &normalized,
            param.written_name().unwrap_or(&source),
        );
        param.rename(normalized.clone());
        self.type_bindings
            .entry(source.clone())
            .or_default()
            .push(normalized);
        self.type_stack.push(source);
    }

    fn exit_type_binder(&mut self, _param: &mut TypeParam, _scope: Span) {
        let source = self
            .type_stack
            .pop()
            .expect("alpha-normalizer exits a live type binder");
        let normalized = self
            .type_bindings
            .get_mut(&source)
            .expect("alpha-normalizer retains every entered type binder");
        normalized.pop();
        if normalized.is_empty() {
            self.type_bindings.remove(&source);
        }
    }

    fn visit_type(&mut self, ty: &mut Type<P>) {
        if let Type::Path { segments, .. } = ty
            && let [segment] = segments.as_mut_slice()
            && let Some(normalized) = self
                .type_bindings
                .get(segment.name.as_str())
                .and_then(|entries| entries.last())
                .cloned()
        {
            let source = segment.name.clone();
            self.presentation
                .record_name(self.module_path, segment.span, &normalized, &source);
            segment.name = normalized;
        }
        walk_type(self, ty);
    }

    fn enter_value_binder(&mut self, name: &mut String, span: Span, _scope: Span) {
        let source = name.clone();
        if source == "_" {
            self.value_stack.push(source);
            return;
        }
        let written = projected_input_spelling(&source).unwrap_or(&source);
        let normalized = if self.protected_value_names.contains(written)
            || self.value_bindings.contains_key(written)
        {
            self.fresh_shadow(written)
        } else {
            written.to_owned()
        };
        self.presentation
            .record_name(self.module_path, span, &normalized, written);
        *name = normalized;
        for key in binding_keys(&source) {
            self.value_bindings
                .entry(key.to_owned())
                .or_default()
                .push(name.clone());
        }
        self.value_stack.push(source);
    }

    fn exit_value_binder(&mut self, _name: &mut String, _span: Span, _scope: Span) {
        let source = self
            .value_stack
            .pop()
            .expect("alpha-normalizer exits a live value binder");
        if source == "_" {
            return;
        }
        for key in binding_keys(&source) {
            let bindings = self
                .value_bindings
                .get_mut(key)
                .expect("alpha-normalizer retains every entered value binder");
            bindings.pop();
            if bindings.is_empty() {
                self.value_bindings.remove(key);
            }
        }
    }

    fn visit_expr(&mut self, expr: &mut crate::ast::Expr<P>)
    where
        P: crate::pass::visit_mut::ExpressionVisitPhase,
    {
        if matches!(self.occurrences, OccurrencePolicy::Refresh) {
            *expr.occurrence_mut() = crate::ast::ExpressionOccurrenceCarrier::fresh();
            if let crate::ast::Expr::UserMacro { stages, .. }
            | crate::ast::Expr::RecCall { stages, .. }
            | crate::ast::Expr::BlockCall { prefix: stages, .. } = expr
            {
                for stage in stages {
                    stage.occurrence = crate::ast::ExpressionOccurrenceCarrier::fresh();
                }
            }
        }
        if let crate::ast::Expr::Path { segments, .. } = expr
            && let [segment] = segments.as_mut_slice()
            && let Some(normalized) = self
                .type_bindings
                .get(segment.name.as_str())
                .and_then(|entries| entries.last())
                .or_else(|| {
                    if self
                        .protected_value_paths
                        .contains(&(segment.span, segment.name.clone()))
                    {
                        None
                    } else {
                        self.value_bindings
                            .get(segment.name.as_str())
                            .and_then(|entries| entries.last())
                    }
                })
                .cloned()
        {
            let written = projected_input_spelling(&segment.name).unwrap_or(&segment.name);
            self.presentation
                .record_name(self.module_path, segment.span, &normalized, written);
            segment.name = normalized;
        }
        crate::pass::visit_mut::walk_expr(self, expr);
    }
}

#[cfg(all(test, feature = "prime"))]
mod tests {
    use super::*;
    use crate::ast::{Expr, Item, SignatureParam};
    #[cfg(feature = "surface")]
    use crate::pass::full::FullPipeline;
    use crate::pass::parser::parse;
    use crate::pipeline::Pipeline;
    use crate::prime::pipeline::PrimePipeline;
    use std::path::{Path, PathBuf};

    fn retained_type_argument_package() -> Package<crate::ast::Prime> {
        let source = r#"mod main;

fn outer[*F][A](value: F[A]) -> F[A] {
    let occupied = identity[A_n2](());
    let inner = .[*F][A](other: F[A]) -> F[A] {
        let qualified = identity[types.A](());
        identity[F[A]](other)
    };
    inner[F][A](value)
}
"#;
        let module = parse(source).expect("parse");
        let (modules, _) =
            PrimePipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower Kio'");
        Package::build(Path::new(""), modules, None).expect("build package shell")
    }

    #[derive(Default)]
    struct LexicalNames {
        binders: Vec<String>,
        paths: Vec<(Span, String)>,
        call_type_paths: bool,
    }

    impl TypecheckVisitMut<crate::ast::Prime> for LexicalNames {
        fn enter_type_binder(&mut self, param: &mut TypeParam, _scope: Span) {
            self.binders.push(param.name.clone());
        }

        fn visit_type(&mut self, ty: &mut Type<crate::ast::Prime>) {
            if self.call_type_paths
                && let Type::Path { segments, .. } = ty
            {
                self.paths.push((
                    segments[0].span,
                    segments
                        .iter()
                        .map(|segment| segment.name.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                ));
            }
            crate::pass::visit_mut::walk_type(self, ty);
        }

        fn visit_expr(&mut self, expr: &mut Expr<crate::ast::Prime>) {
            if let Expr::Call { callee, args, .. } = expr {
                self.visit_expr(callee);
                for arg in args {
                    match arg {
                        crate::ast::CallArg::Type(ty) => {
                            let previous = self.call_type_paths;
                            self.call_type_paths = true;
                            self.visit_type(ty);
                            self.call_type_paths = previous;
                        }
                        crate::ast::CallArg::Value(value) => self.visit_expr(value),
                    }
                }
                return;
            }
            if let Expr::Path { segments, .. } = expr {
                self.paths.push((
                    segments[0].span,
                    segments
                        .iter()
                        .map(|segment| segment.name.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                ));
            }
            crate::pass::visit_mut::walk_expr(self, expr);
        }
    }

    fn assert_retained_type_argument_names(module: &Module<crate::ast::Prime>) -> LexicalNames {
        let mut names = LexicalNames::default();
        names.visit_module(&mut module.clone());
        assert_eq!(names.binders, ["F", "A", "F_n2", "A_n3"]);
        assert_eq!(
            names
                .paths
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>(),
            [
                "identity", "A_n2", "identity", "types.A", "identity", "F_n2", "A_n3", "other",
                "inner", "F", "A", "value",
            ]
        );
        names
    }

    #[test]
    fn value_references_keep_their_owner_across_local_freshening() {
        // Compare positions rather than predicting the normalizer's chosen suffix.
        // Each initializer must see exactly the preceding prefix of the binders.
        let names = ["x", "x_n2", "x_n3", "y"];
        for mut code in 0..names.len().pow(4) {
            let [a, b, c, query] = std::array::from_fn(|_| {
                let key = names[code % names.len()];
                code /= names.len();
                key
            });
            let source = format!(
                "mod main; fn probe() {{ let {a} = {query}; let {b} = {query}; let {c} = {query}; {query} }}"
            );
            let (modules, _) = PrimePipeline::lower_package(
                vec![(PathBuf::from("main.kio"), parse(&source).expect("parse"))],
                None,
            )
            .expect("lower");
            let package = Package::build(Path::new(""), modules, None).expect("package");
            let normalized = normalize_package(&package);
            let entry = normalized.package().module("main").expect("main module");
            let [Item::FnDef(function)] = entry.module.items.as_slice() else {
                panic!("expected probe");
            };
            let mut body = &function.body;
            let mut actual = Vec::new();
            let expected = [a, b, c];
            for depth in 0..=expected.len() {
                let (value, next) = match body {
                    Expr::Let {
                        name, value, body, ..
                    } => (value.as_ref(), Some((name.as_str(), body.as_ref()))),
                    _ => (body, None),
                };
                let Expr::Path { segments, .. } = value else {
                    panic!("expected path in {source}");
                };
                let [segment] = segments.as_slice() else {
                    panic!("expected single segment in {source}");
                };
                let owner = expected[..depth].iter().rposition(|key| *key == query);
                let result = segment.name.as_str();
                assert_eq!(
                    actual.iter().rposition(|key| *key == result),
                    owner,
                    "{source}"
                );
                if owner.is_none() {
                    assert_eq!(result, query, "{source}");
                }
                assert_eq!(next.is_some(), depth < expected.len(), "{source}");
                if let Some((key, rest)) = next {
                    assert!(!actual.contains(&key), "{source}");
                    actual.push(key);
                    body = rest;
                }
            }
        }
    }

    #[test]
    fn retained_type_arguments_keep_lexical_identity_and_free_names() {
        let normalized = normalize_package(&retained_type_argument_package());
        let module = &normalized.package().module("main").expect("main").module;
        assert_retained_type_argument_names(module);
    }

    #[test]
    fn normalization_assigns_each_occurrence_and_erasure_clears_every_node() {
        #[derive(Default)]
        struct Occurrences(Vec<Option<crate::ast::ExpressionOccurrenceId>>);
        impl TypecheckVisitMut<crate::ast::Prime> for Occurrences {
            fn visit_expr(&mut self, expr: &mut Expr<crate::ast::Prime>) {
                self.0.push(expr.occurrence().assigned_key());
                crate::pass::visit_mut::walk_expr(self, expr);
            }
        }
        let raw = retained_type_argument_package();
        let first = normalize_package(&raw);
        let independent = normalize_package(first.package());
        let mut first_ids = Occurrences::default();
        first_ids.visit_package(&mut first.package().clone());
        assert!(!first_ids.0.is_empty());
        assert!(first_ids.0.iter().all(Option::is_some));
        let first_set = first_ids.0.iter().copied().collect::<HashSet<_>>();
        assert_eq!(first_set.len(), first_ids.0.len());
        let mut independent_ids = Occurrences::default();
        independent_ids.visit_package(&mut independent.package().clone());
        assert_eq!(first_ids.0.len(), independent_ids.0.len());
        assert!(independent_ids.0.iter().all(|id| !first_set.contains(id)));
        let mut erased = first.package().clone();
        erase_package_occurrences(&mut erased);
        let mut erased_ids = Occurrences::default();
        erased_ids.visit_package(&mut erased);
        assert_eq!(first_ids.0.len(), erased_ids.0.len());
        assert!(erased_ids.0.iter().all(Option::is_none));
        assert_eq!(
            erased.module("main").expect("main").module,
            first.package().module("main").expect("main").module,
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn call_stages_occurrences_refresh_and_erase_with_their_root() {
        #[derive(Default)]
        struct Occurrences(Vec<Option<crate::ast::ExpressionOccurrenceId>>, usize);
        impl TypecheckVisitMut<crate::ast::Lowered> for Occurrences {
            fn visit_expr(&mut self, expr: &mut Expr<crate::ast::Lowered>) {
                self.0.push(expr.occurrence().assigned_key());
                if let Expr::UserMacro { stages, .. } = expr {
                    assert_eq!(stages.len(), 2);
                    self.1 += stages.len();
                    self.0
                        .extend(stages.iter().map(|stage| stage.occurrence.assigned_key()));
                }
                crate::pass::visit_mut::walk_expr(self, expr);
            }
        }
        let module = parse("mod main; import __comptime__; pure fn implementation(_ct: __Comptime__, _ty: __Type__, value: __Checked_term__) -> __Checked_term__ { value } macro identity : [A] A -> A { impl implementation; }; fn run(f: . -> .) -> . { identity(f)(()) }").unwrap();
        let (modules, _) =
            FullPipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None).unwrap();
        let raw = Package::build(Path::new(""), modules, None).unwrap();
        let first = normalize_package(&raw);
        let mut ids = Occurrences::default();
        ids.visit_package(&mut first.package().clone());
        assert_eq!(
            ids.1, 2,
            "the macro retains both original written application stages"
        );
        let unique = ids.0.iter().copied().collect::<HashSet<_>>();
        assert_eq!(unique.len(), ids.0.len());
        assert!(!unique.contains(&None));
        let cloned = first.package().clone();
        let mut clone_ids = Occurrences::default();
        clone_ids.visit_package(&mut cloned.clone());
        assert_eq!(ids.0, clone_ids.0);
        let second = normalize_package(&cloned);
        let mut refreshed = Occurrences::default();
        refreshed.visit_package(&mut second.package().clone());
        assert_eq!(ids.0.len(), refreshed.0.len());
        assert!(refreshed.0.iter().all(|id| !unique.contains(id)));
        let mut erased = cloned;
        erase_package_occurrences(&mut erased);
        let mut erased_ids = Occurrences::default();
        erased_ids.visit_package(&mut erased);
        assert_eq!(ids.0.len(), erased_ids.0.len());
        assert!(erased_ids.0.iter().all(Option::is_none));
    }

    #[cfg(feature = "surface")]
    #[test]
    fn retained_type_argument_source_presentation_is_preserved() {
        let normalized = normalize_package(&retained_type_argument_package());
        let module = &normalized.package().module("main").expect("main").module;
        let names = assert_retained_type_argument_names(module);
        for (span, mut name) in names.paths {
            let expected = match name.as_str() {
                "F_n2" => "F".to_owned(),
                "A_n3" => "A".to_owned(),
                _ => name.clone(),
            };
            normalized
                .presentation()
                .present_name("main", span, &mut name);
            assert_eq!(name, expected);
        }
    }

    #[test]
    fn same_span_type_application_heads_are_lexical_and_renormalization_is_idempotent() {
        struct SameSpanCalls;

        impl TypecheckVisitMut<crate::ast::Prime> for SameSpanCalls {
            fn visit_expr(&mut self, expr: &mut Expr<crate::ast::Prime>) {
                if let Expr::Call { callee, meta, .. } = expr {
                    callee.meta_mut().span = meta.span;
                }
                crate::pass::visit_mut::walk_expr(self, expr);
            }
        }

        let mut package = retained_type_argument_package();
        SameSpanCalls.visit_package(&mut package);
        let normalized = normalize_package(&package);
        assert_retained_type_argument_names(
            &normalized.package().module("main").expect("main").module,
        );
        let repaired = normalized.renormalize_after(|_| package);
        let module = repaired
            .package()
            .module("main")
            .expect("main")
            .module
            .clone();
        assert_retained_type_argument_names(&module);
        let repeated = repaired.renormalize_after(|package| package);
        assert_eq!(
            repeated.package().module("main").expect("main").module,
            module
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn freshening_and_exact_name_presentation_are_declaration_local() {
        let source = r#"mod main;

fn first[A](seed: A) -> . {
    let f = .[A](value: A) { value };
    ()
}

fn second[A_n2](value: A_n2) -> A_n2 { value }
"#;
        let module = parse(source).expect("parse");
        let (modules, _) =
            PrimePipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower Kio'");
        let package =
            Package::build(Path::new(""), modules, None).expect("build resolved package shell");
        let normalized = normalize_package(&package);
        let entry = normalized.package().module("main").expect("main module");
        let [Item::FnDef(first), Item::FnDef(second)] = entry.module.items.as_slice() else {
            panic!("expected two functions");
        };
        let Expr::Let { value, .. } = &first.body else {
            panic!("expected let body");
        };
        let Expr::FnExpr { sig, .. } = value.as_ref() else {
            panic!("expected anonymous function");
        };
        let [SignatureParam::Type(inner), ..] = sig.params.as_slice() else {
            panic!("expected lambda type binder");
        };
        assert_eq!(inner.name, "A_n2");
        let SignatureParam::Type(second_param) = &second.sig.params[0] else {
            panic!("expected function type binder");
        };
        assert_eq!(second_param.name, "A_n2");

        let mut inner_display = inner.name.clone();
        normalized
            .presentation()
            .present_name("main", inner.span, &mut inner_display);
        assert_eq!(inner_display, "A");
        let mut second_display = second_param.name.clone();
        normalized
            .presentation()
            .present_name("main", second_param.span, &mut second_display);
        assert_eq!(second_display, "A_n2");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn projected_inputs_keep_the_ordinary_binder_order() {
        let source = r#"mod main;
pure fn pair(_left: ., _right: .) { () }
op _ + _ { impl pair; };
pub pure fn protect[A][B](pair: (first: A, _: B))(pair: (_: B, last: B)) -> A & B {
  () + ();
  (first, last)
}
pub pure fn chain[A][B](pair: A)(pair: (first: A, _: B))(pair: B) -> A & B {
  (first, pair)
}
"#;
        let module = parse(source).expect("parse");
        let (modules, _) =
            FullPipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower operators and patterns");
        let package = Package::build(Path::new(""), modules, None).expect("package");
        let normalized = normalize_package(&package);
        let entry = normalized.package().module("main").expect("main module");
        for (name, expected) in [
            ("protect", &["pair_n2", "pair_n3"][..]),
            ("chain", &["pair", "pair_n2", "pair_n3"][..]),
        ] {
            let def = entry
                .module
                .items
                .iter()
                .find_map(|item| match item {
                    Item::FnDef(def) if def.name == name => Some(def),
                    _ => None,
                })
                .unwrap();
            let actual: Vec<_> = def.sig.value_params().map(|p| p.name.as_str()).collect();
            assert_eq!(actual, expected, "{name}");
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn only_calls_replaying_a_local_reference_need_a_fresh_parameter() {
        let main = parse(
            r#"mod main;
import helper { fn run as target }
import __comptime__;
host fn read();
pure fn invoke(ct: __Comptime__, f: __Checked_term__, _unit: __Checked_term__) -> __Checked_term__ {
  __term_call__(ct, __term_type__(ct, f), f, __term_unit__(ct))
}
macro remote : . -> . { captures target; impl invoke }
macro local : . -> . { captures read; impl invoke }
pub fn unrelated(read: . -> .) { read() }
pub fn imported(target: . -> .) { target(); remote() }
pub fn same(read: . -> .) { read(); ().>local }
"#,
        )
        .unwrap();
        let helper = parse("mod helper; pub fn run() { () }").unwrap();
        let (modules, _) = FullPipeline::lower_package(
            vec![
                (PathBuf::from("helper.kio"), helper),
                (PathBuf::from("main.kio"), main),
            ],
            None,
        )
        .unwrap();
        let package = Package::build(Path::new(""), modules, None).unwrap();
        let normalized = normalize_package(&package);
        let main = &normalized.module("main").unwrap().module;
        let parameter = |name: &str| {
            main.items
                .iter()
                .find_map(|item| match item {
                    Item::FnDef(f) if f.name == name => f.sig.value_params().next(),
                    _ => None,
                })
                .unwrap()
                .name
                .as_str()
        };
        assert_eq!(parameter("unrelated"), "read");
        assert_eq!(parameter("imported"), "target");
        assert_ne!(parameter("same"), "read");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn generated_operator_call_keeps_its_declaration_target_under_a_local_shadow() {
        let source = r#"mod main;

fn apply(_left: ., _right: .) -> . { () }

op _ + _ { impl apply; };

fn shadow(apply: .) -> . {
    let observed = apply;
    () + ()
}
"#;
        let module = parse(source).expect("parse");
        let (modules, _) =
            FullPipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower operators");
        let package =
            Package::build(Path::new(""), modules, None).expect("build resolved package shell");
        let normalized = normalize_package(&package);
        let entry = normalized.package().module("main").expect("main module");
        let shadow = entry
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::FnDef(def) if def.name == "shadow" => Some(def),
                _ => None,
            })
            .expect("shadow function");
        let [SignatureParam::Value(param)] = shadow.sig.params.as_slice() else {
            panic!("expected one value parameter");
        };
        assert_eq!(param.name, "apply_n2");
        let Expr::Let { value, body, .. } = &shadow.body else {
            panic!("expected lowered let");
        };
        let Expr::Path { segments, .. } = value.as_ref() else {
            panic!("expected ordinary local reference");
        };
        assert_eq!(segments[0].name, "apply_n2");
        let Expr::Call { callee, .. } = body.as_ref() else {
            panic!("expected folded operator call");
        };
        let Expr::Path { segments, .. } = callee.as_ref() else {
            panic!("expected callable path");
        };
        assert_eq!(segments[0].name, "apply");

        let mut displayed = param.name.clone();
        normalized
            .presentation()
            .present_name("main", param.meta.span, &mut displayed);
        assert_eq!(displayed, "apply");
    }

    #[test]
    fn renormalization_treats_transformed_same_span_calls_as_ordinary_lexical_calls() {
        let source = r#"mod main;

fn run() -> . {
    let _kg0 = .(value: .) { value };
    _kg0(())
}
"#;
        let module = parse(source).expect("parse");
        let (modules, _) =
            PrimePipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower Kio'");
        let package =
            Package::build(Path::new(""), modules, None).expect("build resolved package shell");
        let normalized = normalize_package(&package);
        let repeated = normalized.renormalize_after(|mut package| {
            let entry = package.modules_mut().next().expect("one test module");
            let [Item::FnDef(run)] = entry.module.items.as_mut_slice() else {
                panic!("expected one function")
            };
            let Expr::Let { body, .. } = &mut run.body else {
                panic!("expected let body")
            };
            let Expr::Call { callee, meta, .. } = body.as_mut() else {
                panic!("expected call body")
            };
            callee.meta_mut().span = meta.span;
            package
        });
        let entry = repeated.package().module("main").expect("main module");
        let [Item::FnDef(run)] = entry.module.items.as_slice() else {
            panic!("expected one function")
        };
        let Expr::Let { name, body, .. } = &run.body else {
            panic!("expected let body")
        };
        let Expr::Call { callee, .. } = body.as_ref() else {
            panic!("expected call body")
        };
        let Expr::Path { segments, .. } = callee.as_ref() else {
            panic!("expected path callee")
        };
        assert_eq!(name, "_kg0");
        assert_eq!(segments[0].name, "_kg0");
    }

    #[test]
    fn renormalization_repairs_arbitrary_transform_output_and_is_idempotent() {
        let source = r#"mod main;

fn outer[A](seed: A) -> . {
    let inner = .[A](value: A) { value };
    ()
}
"#;
        let module = parse(source).expect("parse");
        let (modules, _) =
            PrimePipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower Kio'");
        let package =
            Package::build(Path::new(""), modules, None).expect("build resolved package shell");
        let normalized = normalize_package(&package);
        let presentation = normalized.presentation_arc();

        let repaired = normalized.renormalize_after(|_| package);
        assert!(Arc::ptr_eq(&presentation, &repaired.presentation_arc()));
        let repaired_module = repaired
            .package()
            .module("main")
            .expect("main module")
            .module
            .clone();
        let [Item::FnDef(outer)] = repaired_module.items.as_slice() else {
            panic!("expected outer function");
        };
        let Expr::Let { value, .. } = &outer.body else {
            panic!("expected let body");
        };
        let Expr::FnExpr { sig, .. } = value.as_ref() else {
            panic!("expected inner function");
        };
        let [SignatureParam::Type(inner), ..] = sig.params.as_slice() else {
            panic!("expected inner type binder");
        };
        assert_eq!(inner.name, "A_n2");

        let repeated = repaired.renormalize_after(|package| package);
        assert_eq!(
            repeated
                .package()
                .module("main")
                .expect("main module")
                .module,
            repaired_module
        );
    }
}
