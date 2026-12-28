//! Haskell types at the host boundary.
//!
//! [`HaskellShapes`] renders the native type for each prepared boundary
//! position. Products and sums use pairs and `Either`. Host type bindings
//! use the source module's associated type families. Calls and first-class
//! polymorphic application stages carry the host monad.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::ast::{Kind, Newtype, PathSegment, Routed, Type, TypeParam};
use crate::backends::boundary_facade::{
    BoundaryHostBindingOrigin, BoundaryHostTypeBinding, PreparedBoundaryCallableSites,
};
use crate::backends::skin::{self, TypeReachAction, canonical_type_string};
use crate::pass::resolve::Package;

use super::emit::EmitError;
use super::naming::{BoundaryId, BoundaryStep, HaskellName};

fn scoped_shape_binders(ty: &Type<Routed>, scope: &[TypeParam]) -> Vec<TypeParam> {
    let scope_names: BTreeSet<String> = scope.iter().map(|param| param.name.clone()).collect();
    let referenced = skin::type_vars_referenced_in_args(std::slice::from_ref(ty), &scope_names);
    scope
        .iter()
        .filter(|param| referenced.contains(&param.name))
        .cloned()
        .collect()
}

/// Extend a lexical type-parameter scope, replacing a shadowed outer binder.
/// The order remains the order of the binders that are actually in scope.
pub(crate) fn extend_type_scope(scope: &[TypeParam], param: &TypeParam) -> Vec<TypeParam> {
    let mut nested: Vec<TypeParam> = scope
        .iter()
        .filter(|outer| outer.name != param.name)
        .cloned()
        .collect();
    nested.push(param.clone());
    nested
}

#[cfg(test)]
mod scoped_shape_tests {
    use std::collections::{BTreeMap, BTreeSet};

    use crate::ast::Type;
    use crate::span::Span;

    use super::NewtypeResolution;

    #[test]
    fn every_qualified_newtype_path_is_direct() {
        let resolution = NewtypeResolution {
            scopes: BTreeMap::new(),
            exact_keys: BTreeSet::from(["a.Thing".to_owned(), "a/b.Thing".to_owned()]),
        };
        let canonical = Type::synth_path(
            vec!["a".to_owned(), "b".to_owned(), "Thing".to_owned()],
            Vec::new(),
            Span::new(0, 0),
        );
        let one_segment = Type::synth_path(
            vec!["a".to_owned(), "Thing".to_owned()],
            Vec::new(),
            Span::new(0, 0),
        );

        assert_eq!(
            resolution.key_of(&canonical, Some("caller")).as_deref(),
            Some("a/b.Thing"),
        );
        assert_eq!(
            resolution.key_of(&one_segment, Some("caller")).as_deref(),
            Some("a.Thing"),
        );
    }
}

pub(super) fn haskell_kind(kind: &Kind, standard_names: &super::naming::StandardNames) -> String {
    let star = format!("{}.Type", standard_names.data_kind);
    match kind {
        Kind::Star => star,
        Kind::Arrow(domain, codomain) => {
            let domain = haskell_kind(domain, standard_names);
            let domain = if domain == star {
                domain
            } else {
                format!("({domain})")
            };
            format!("{domain} -> {}", haskell_kind(codomain, standard_names))
        }
    }
}

pub(super) fn kinded_haskell_binder(
    param: &TypeParam,
    standard_names: &super::naming::StandardNames,
) -> String {
    format!(
        "({} :: {})",
        haskell_type_var(&param.name),
        haskell_kind(&param.effective_kind(), standard_names)
    )
}

/// One exact Kio `host type` binding in the generated Haskell marker
/// class. The associated family name encodes the declaring module as well
/// as the leaf, so two modules may declare the same leaf without sharing a
/// host-side equation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HaskellHostType {
    pub module_path: String,
    pub source_name: String,
    pub assoc_name: String,
    pub type_params: Vec<crate::ast::TypeParam>,
    pub role: Option<crate::ast::Role>,
    pub origin: BoundaryHostBindingOrigin,
}

impl HaskellHostType {
    /// Applying the associated type family to the host already saturates it.
    /// The Kio parameters belong to its result kind, so a constructor such as
    /// `Box h` can be passed to another type before receiving an element type.
    pub(super) fn family_head(&self, supplied: usize) -> Result<String, EmitError> {
        if supplied > self.type_params.len() {
            return Err(EmitError::unsupported(format!(
                "Haskell emitter: host type `{}/{}` reached code generation with {supplied} argument(s), expected at most {}",
                self.module_path,
                self.source_name,
                self.type_params.len()
            )));
        }
        Ok(format!("{} h", self.assoc_name))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExactHostConstraint {
    Integral,
    Fractional,
    String,
    Boolean,
}

/// The exact Haskell type selected by one Kio syntax site and the ordinary
/// Haskell constraint required to spell that site at the selected type.
pub(crate) struct ExactHostSyntax {
    pub rendered: String,
    pub constraint: String,
}

/// Exact, module-aware resolution for Haskell host-type references.
///
/// Routed qualified paths already carry their canonical module identity. A
/// bare reference resolves only against the referring module's own
/// declarations and selective imports. Every successful lookup returns the
/// declaration's full `(module, leaf)` identity.
#[derive(Debug, Default)]
pub(crate) struct HaskellHostTypes {
    by_key: BTreeMap<String, HaskellHostType>,
    scopes: BTreeMap<String, BTreeMap<String, String>>,
}

impl HaskellHostTypes {
    pub(crate) fn build(
        package: &Package<Routed>,
        prepared: &PreparedBoundaryCallableSites,
        names: &super::naming::StructuralNames,
    ) -> Self {
        let mut by_key = BTreeMap::new();
        for binding in prepared.host_bindings() {
            let module_path = binding.name().module_segments().join("/");
            let source_name = binding.name().name();
            let key = host_type_key(&module_path, source_name);
            by_key.insert(
                key,
                HaskellHostType {
                    module_path: module_path.clone(),
                    source_name: source_name.to_owned(),
                    assoc_name: names.host_assoc_name(&module_path, source_name),
                    type_params: binding
                        .type_params()
                        .iter()
                        .map(|param| TypeParam {
                            presentation: Default::default(),
                            name: param.name().to_owned(),
                            span: crate::span::Span::new(0, 0),
                            kind: Some(Box::new(param.kind().clone())),
                        })
                        .collect(),
                    role: match binding.binding() {
                        BoundaryHostTypeBinding::Role(role) => Some(role),
                        BoundaryHostTypeBinding::Roleless => None,
                    },
                    origin: binding.origin(),
                },
            );
        }

        let mut scopes = BTreeMap::new();
        for (path, entry) in package.modules() {
            let mut scope = BTreeMap::new();
            for binding in by_key.values().filter(|b| {
                b.module_path == path && matches!(b.origin, BoundaryHostBindingOrigin::Live)
            }) {
                scope.insert(
                    binding.source_name.clone(),
                    host_type_key(&binding.module_path, &binding.source_name),
                );
            }
            for import_decl in &entry.module.imports {
                if let crate::ast::ImportKind::Selective { items, from } = &import_decl.kind {
                    let from_path = from
                        .segments
                        .iter()
                        .map(|segment| segment.as_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    for item in items {
                        let Some(leaf) = item.as_name() else {
                            continue;
                        };
                        let local = item.as_local_name().expect("named import has a local name");
                        if by_key
                            .get(&host_type_key(&from_path, leaf))
                            .is_some_and(|b| matches!(b.origin, BoundaryHostBindingOrigin::Live))
                            && !scope.contains_key(local)
                        {
                            scope.insert(local.to_owned(), host_type_key(&from_path, leaf));
                        }
                    }
                }
            }
            scopes.insert(path.to_owned(), scope);
        }

        HaskellHostTypes { by_key, scopes }
    }

    /// Exact source owners and their independently declared host types.
    pub(crate) fn declarations_by_owner(&self) -> BTreeMap<&str, Vec<&HaskellHostType>> {
        let mut owners: BTreeMap<&str, Vec<&HaskellHostType>> = BTreeMap::new();
        for declaration in self.by_key.values() {
            owners
                .entry(&declaration.module_path)
                .or_default()
                .push(declaration);
        }
        owners
    }

    pub(crate) fn resolve(
        &self,
        ty: &Type<Routed>,
        referring_module: Option<&str>,
    ) -> Option<&HaskellHostType> {
        self.resolve_for(ty, referring_module, super::native::TypeUse::Boundary)
    }

    pub(super) fn resolve_for(
        &self,
        ty: &Type<Routed>,
        referring_module: Option<&str>,
        usage: super::native::TypeUse,
    ) -> Option<&HaskellHostType> {
        let Type::Path { segments, .. } = ty else {
            return None;
        };
        let (leaf, prefix) = segments.split_last()?;
        if prefix.is_empty() {
            let key = self.scopes.get(referring_module?)?.get(leaf.as_str())?;
            return self.by_key.get(key);
        }
        let module = prefix
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("/");
        let key = host_type_key(&module, leaf.as_str());
        self.by_key.get(&key).filter(|binding| {
            usage == super::native::TypeUse::Boundary
                || matches!(binding.origin, BoundaryHostBindingOrigin::Live)
        })
    }
}

fn host_type_key(module_path: &str, leaf: &str) -> String {
    format!("{module_path}\0{leaf}")
}

#[cfg(test)]
mod host_assoc_name_tests {
    use std::collections::BTreeMap;

    use crate::ast::{Routed, Type};
    use crate::span::Span;

    use crate::backends::boundary_facade::BoundaryHostBindingOrigin;

    use super::{HaskellHostType, HaskellHostTypes, host_type_key};
    use crate::backends::haskell::naming::StructuralNames;

    #[test]
    fn source_type_variables_keep_word_boundaries_and_affixes() {
        assert_eq!(super::haskell_type_var("Item_type"), "t_itemType");
        assert_eq!(super::haskell_type_var("_Item_type__"), "t__itemType__");
        assert_ne!(
            super::haskell_type_var("Item_type"),
            super::haskell_type_var("Itemtype")
        );
    }

    #[test]
    fn exact_identity_survives_readable_suffix_collisions() {
        let names = StructuralNames::new("Pkg");
        let slash = names.host_assoc_name("a/b", "Thing");
        let underscores = names.host_assoc_name("a__b", "Thing");

        assert_ne!(slash, underscores);
        assert_eq!(slash, "HostType__a__b__Thing");
        assert!(underscores.ends_with("__aB__Thing"));
    }

    #[test]
    fn canonical_multi_segment_host_path_resolves_exactly() {
        let canonical = HaskellHostType {
            module_path: "a/b".to_owned(),
            source_name: "Thing".to_owned(),
            assoc_name: StructuralNames::new("Pkg").host_assoc_name("a/b", "Thing"),
            type_params: Vec::new(),
            role: None,
            origin: BoundaryHostBindingOrigin::Live,
        };
        let decoy = HaskellHostType {
            module_path: "x/b".to_owned(),
            source_name: "Thing".to_owned(),
            assoc_name: StructuralNames::new("Pkg").host_assoc_name("x/b", "Thing"),
            type_params: Vec::new(),
            role: None,
            origin: BoundaryHostBindingOrigin::Live,
        };
        let mut by_key = BTreeMap::new();
        by_key.insert(host_type_key("a/b", "Thing"), canonical);
        by_key.insert(host_type_key("x/b", "Thing"), decoy);
        let registry = HaskellHostTypes {
            by_key,
            scopes: BTreeMap::new(),
        };
        let ty: Type<Routed> = Type::synth_path(
            vec!["a".to_owned(), "b".to_owned(), "Thing".to_owned()],
            Vec::new(),
            Span::new(0, 0),
        );

        let resolved = registry.resolve(&ty, Some("caller")).unwrap();
        assert_eq!(resolved.module_path, "a/b");
    }

    #[test]
    fn canonical_single_segment_host_path_resolves_exactly() {
        let direct = HaskellHostType {
            module_path: "a".to_owned(),
            source_name: "Thing".to_owned(),
            assoc_name: StructuralNames::new("Pkg").host_assoc_name("a", "Thing"),
            type_params: Vec::new(),
            role: None,
            origin: BoundaryHostBindingOrigin::Live,
        };
        let aliased = HaskellHostType {
            module_path: "x".to_owned(),
            source_name: "Thing".to_owned(),
            assoc_name: StructuralNames::new("Pkg").host_assoc_name("x", "Thing"),
            type_params: Vec::new(),
            role: None,
            origin: BoundaryHostBindingOrigin::Live,
        };
        let registry = HaskellHostTypes {
            by_key: BTreeMap::from([
                (host_type_key("a", "Thing"), direct),
                (host_type_key("x", "Thing"), aliased),
            ]),
            scopes: BTreeMap::new(),
        };
        let ty: Type<Routed> = Type::synth_path(
            vec!["a".to_owned(), "Thing".to_owned()],
            Vec::new(),
            Span::new(0, 0),
        );

        let resolved = registry.resolve(&ty, Some("caller")).unwrap();
        assert_eq!(resolved.module_path, "a");
    }

    #[test]
    fn adding_same_leaf_host_type_cannot_change_moduleless_bare_lookup() {
        let names = StructuralNames::new("Pkg");
        let left = HaskellHostType {
            module_path: "left".to_owned(),
            source_name: "Shared".to_owned(),
            assoc_name: names.host_assoc_name("left", "Shared"),
            type_params: Vec::new(),
            role: None,
            origin: BoundaryHostBindingOrigin::Live,
        };
        let right = HaskellHostType {
            module_path: "right".to_owned(),
            source_name: "Shared".to_owned(),
            assoc_name: names.host_assoc_name("right", "Shared"),
            type_params: Vec::new(),
            role: None,
            origin: BoundaryHostBindingOrigin::Live,
        };
        let single = HaskellHostTypes {
            by_key: BTreeMap::from([(host_type_key("left", "Shared"), left.clone())]),
            scopes: BTreeMap::new(),
        };
        let homonymous = HaskellHostTypes {
            by_key: BTreeMap::from([
                (host_type_key("left", "Shared"), left),
                (host_type_key("right", "Shared"), right),
            ]),
            scopes: BTreeMap::new(),
        };
        let ty: Type<Routed> =
            Type::synth_path(vec!["Shared".to_owned()], Vec::new(), Span::new(0, 0));

        assert!(single.resolve(&ty, None).is_none());
        assert!(homonymous.resolve(&ty, None).is_none());
    }
}

/// The Haskell boundary-shape renderer.
pub struct HaskellShapes<'p> {
    package: &'p Package<Routed>,
    host_types: HaskellHostTypes,
    native_types: super::native::NativeTypes<'p>,
    /// The module-scoped newtype resolver. Qualified paths carry canonical
    /// owners; bare leaves resolve only in their referring module.
    resolution: NewtypeResolution,
    structural_names: super::naming::StructuralNames,
    runtime_names: super::naming::RuntimeNames,
    standard_names: super::naming::StandardNames,
}

impl<'p> HaskellShapes<'p> {
    /// Build a renderer over the package's exact host declarations.
    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn new(package: &'p Package<Routed>, names: &super::emit::HaskellNames) -> Self {
        let prepared = PreparedBoundaryCallableSites::collect_live(package)
            .expect("prepare Haskell test facade");
        Self::new_with_prepared(package, names, &prepared)
    }

    /// Build a renderer from the package-complete shared binding transaction.
    pub(crate) fn new_with_prepared(
        package: &'p Package<Routed>,
        names: &super::emit::HaskellNames,
        prepared: &PreparedBoundaryCallableSites,
    ) -> Self {
        HaskellShapes {
            package,
            host_types: HaskellHostTypes::build(package, prepared, &names.structural_names),
            native_types: super::native::NativeTypes::build(
                package,
                prepared,
                &names.runtime_names,
                &names.standard_names,
                &names.structural_names,
                package
                    .package_file()
                    .map(|file| (names.ns.as_str(), file.package_name.as_str())),
                super::native::TypeUse::Boundary,
            ),
            resolution: NewtypeResolution::build(package),
            structural_names: names.structural_names.clone(),
            runtime_names: names.runtime_names.clone(),
            standard_names: names.standard_names.clone(),
        }
    }

    pub(super) fn apply_module_paths(
        &mut self,
        plan: &super::path_plan::ModulePlan,
        names: &super::row_names::RowNames,
    ) {
        self.native_types.apply_module_paths(plan, names);
    }

    pub(crate) fn host_types(&self) -> &HaskellHostTypes {
        &self.host_types
    }

    /// The shared module-scoped newtype resolver (also used by the native
    /// body so both paths agree on which module a bare leaf names).
    pub(crate) fn resolution(&self) -> &NewtypeResolution {
        &self.resolution
    }

    pub(crate) fn has_nominal_boundary_carrier(
        &self,
        ty: &Type<Routed>,
        referring_module: Option<&str>,
    ) -> bool {
        self.native_types
            .has_nominal_boundary_carrier(ty, referring_module)
    }

    pub(crate) fn newtype_has_nominal_boundary_carrier(
        &self,
        module_path: &str,
        name: &str,
    ) -> bool {
        self.native_types
            .has_nominal_boundary_carrier_key(&newtype_qual_key(module_path, name))
    }

    pub(crate) fn structural_names(&self) -> &super::naming::StructuralNames {
        &self.structural_names
    }

    pub(crate) fn standard_names(&self) -> &super::naming::StandardNames {
        &self.standard_names
    }

    /// The boundary Haskell type, resolving a bare newtype leaf in the
    /// referring module's scope (so a same-leaf newtype in another module
    /// never supplies the wrong payload). The module-aware entry the native
    /// export-wrapper / host-record emitters use.
    pub fn boundary_haskell_type_in(
        &self,
        ty: &Type<Routed>,
        module: Option<&str>,
    ) -> Result<String, EmitError> {
        self.haskell_type_of(ty, &mut BTreeSet::new(), module)
    }

    pub(crate) fn boundary_haskell_type_scoped_in(
        &self,
        ty: &Type<Routed>,
        scope: &[TypeParam],
        module: Option<&str>,
    ) -> Result<String, EmitError> {
        self.haskell_type_of_scoped(ty, &mut BTreeSet::new(), module, scope)
    }

    pub(crate) fn boundary_alias_haskell_type_in(
        &self,
        facade: &super::facade::HaskellFacadeCatalog,
        boundary: &BoundaryId,
        ty: &Type<Routed>,
        scope: &[TypeParam],
        module: Option<&str>,
    ) -> Result<String, EmitError> {
        if boundary
            .tail
            .iter()
            .any(|step| matches!(step, BoundaryStep::App(_)))
        {
            return Ok(self.opaque_argument_haskell_type_in(ty, scope, module));
        }
        match ty {
            Type::Product { .. } | Type::Sum { .. } => Ok(self.applied_alias(
                &self
                    .structural_names
                    .render(&HaskellName::BoundaryAlias(boundary.clone())),
                ty,
                scope,
            )),
            Type::Function {
                param,
                ret,
                abi_arity,
                ..
            } => {
                let mut rendered = String::new();
                let mut slots = Vec::new();
                for (index, param) in Type::right_spine_take(param, *abi_arity)
                    .into_iter()
                    .enumerate()
                {
                    let param = self.boundary_alias_haskell_type_in(
                        facade,
                        &boundary.nested(BoundaryStep::CallbackArg(
                            index.try_into().expect("callback argument index fits u32"),
                        )),
                        param,
                        scope,
                        module,
                    )?;
                    slots.push(param);
                }
                let layout = facade.function_layout(boundary).unwrap_or_else(|| {
                    unreachable!("a live Haskell callback has a prepared source layout")
                });
                for param in super::facade::source_parameters(layout, &slots) {
                    rendered.push_str(&paren_arg(&param));
                    rendered.push_str(" -> ");
                }
                let ret = self.boundary_alias_haskell_type_in(
                    facade,
                    &boundary.nested(BoundaryStep::CallbackRet),
                    ret,
                    scope,
                    module,
                )?;
                rendered.push_str(&format!("m {}", paren_arg(&ret)));
                Ok(format!("({rendered})"))
            }
            Type::Forall { param, body, .. } => {
                let nested = extend_type_scope(scope, param);
                let body =
                    self.boundary_alias_haskell_type_in(facade, boundary, body, &nested, module)?;
                Ok(format!(
                    "forall {}. m {}",
                    kinded_haskell_binder(param, &self.standard_names),
                    paren_arg(&body)
                ))
            }
            Type::Path { segments, args, .. } => {
                let head = if let [name] = segments.as_slice()
                    && scope.iter().any(|param| param.name == name.as_str())
                {
                    Some(haskell_type_var(name.as_str()))
                } else if let Some(binding) = self.host_types.resolve(ty, module) {
                    Some(binding.family_head(args.len())?)
                } else {
                    None
                };
                if let Some(mut rendered) = head {
                    for (index, arg) in args.iter().enumerate() {
                        let arg = self.boundary_alias_haskell_type_in(
                            facade,
                            &boundary.nested(BoundaryStep::App(
                                index.try_into().expect("type argument index fits u32"),
                            )),
                            arg,
                            scope,
                            module,
                        )?;
                        rendered.push(' ');
                        rendered.push_str(&super::native::paren_ty(&arg));
                    }
                    return Ok(rendered);
                }
                if let Some((body, owner)) = self.boundary_path_expansion_in(ty, scope, module) {
                    return self.boundary_alias_haskell_type_in(
                        facade,
                        boundary,
                        &body,
                        scope,
                        Some(&owner),
                    );
                }
                self.boundary_haskell_type_scoped_in(ty, scope, module)
            }
            Type::Unit { .. } | Type::Bottom { .. } => {
                self.boundary_haskell_type_scoped_in(ty, scope, module)
            }
            Type::Infer { ext, .. } => match *ext {},
            Type::Goal { ext, .. } => match *ext {},
        }
    }

    /// Expand a path whose public boundary representation is its body while
    /// preserving the declaration module used to resolve nested bare names.
    pub(crate) fn boundary_path_expansion_in(
        &self,
        ty: &Type<Routed>,
        scope: &[TypeParam],
        module: Option<&str>,
    ) -> Option<(Type<Routed>, String)> {
        if self.is_host_type_in(ty, module) {
            return None;
        }
        self.native_types.path_expansion_in(ty, scope, module)
    }

    fn applied_alias(&self, alias: &str, ty: &Type<Routed>, scope: &[TypeParam]) -> String {
        let mut rendered = format!("{alias} h m");
        for binder in scoped_shape_binders(ty, scope) {
            rendered.push(' ');
            rendered.push_str(&haskell_type_var(&binder.name));
        }
        rendered
    }

    pub(crate) fn scoped_binders(&self, ty: &Type<Routed>, scope: &[TypeParam]) -> Vec<TypeParam> {
        scoped_shape_binders(ty, scope)
    }

    /// Prepared signatures qualify nominal names. Bare names here are bound
    /// parameters, even if they share a spelling with a removed declaration.
    pub(super) fn mentions_retired_type(&self, ty: &Type<Routed>) -> bool {
        super::emit::type_contains(ty, &|node| {
            self.native_types.retained_kind(node).is_some()
                || self.host_types.resolve(node, None).is_some_and(|binding| {
                    matches!(binding.origin, BoundaryHostBindingOrigin::Retained { .. })
                })
        })
    }

    /// Whether `ty` names one exact host declaration in `module`'s scope.
    pub(crate) fn is_host_type_in(&self, ty: &Type<Routed>, module: Option<&str>) -> bool {
        self.host_types.resolve(ty, module).is_some()
    }

    /// The kind of a path head as it appears in one lexical scope.
    /// Boundary pattern helpers use this to replace a potentially
    /// non-injective host-associated family with a representation variable
    /// of the same kind.
    pub(crate) fn path_kind_scoped_in(
        &self,
        ty: &Type<Routed>,
        scope: &[TypeParam],
        module: Option<&str>,
    ) -> Option<Kind> {
        fn constructor_kind(params: &[TypeParam]) -> Kind {
            params.iter().rev().fold(Kind::Star, |result, param| {
                Kind::Arrow(Box::new(param.effective_kind()), Box::new(result))
            })
        }

        let Type::Path { segments, args, .. } = ty else {
            return None;
        };
        if let [name] = segments.as_slice()
            && let Some(param) = scope.iter().rev().find(|param| param.name == name.as_str())
        {
            return Some(param.effective_kind());
        }
        if let Some(kind) = self.native_types.retained_kind(ty) {
            return Some(kind.clone());
        }
        if let Some(binding) = self.host_types.resolve(ty, module) {
            return Some(constructor_kind(&binding.type_params));
        }
        if let Some((declaration, _)) =
            resolve_newtype_in(ty, self.package, &self.resolution, module)
        {
            return Some(constructor_kind(&declaration.type_params));
        }

        let (leaf, prefix) = segments.split_last()?;
        let exact_module = if prefix.is_empty() {
            module.map(str::to_owned)
        } else {
            Some(
                prefix
                    .iter()
                    .map(PathSegment::as_str)
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        };
        if let Some(exact_module) = exact_module
            && let Some(entry) = self.package.module(&exact_module)
        {
            for item in &entry.module.items {
                let mut found = None;
                crate::pass::resolve::for_each_item_declaration(item, |declaration| {
                    if let Some(alias) = declaration.type_alias()
                        && alias.name == leaf.as_str()
                    {
                        found = Some(alias);
                    }
                });
                if let Some(alias) = found {
                    return Some(constructor_kind(&alias.type_params));
                }
            }
        }
        Some(Kind::arrow_chain(args.len()))
    }

    /// Render an exact host-type application, if `ty` is one, using the
    /// associated family selected by the host marker. Non-host paths return
    /// `None`; all recursive argument rendering follows the ordinary boundary
    /// type path.
    pub(crate) fn exact_host_haskell_type_in(
        &self,
        ty: &Type<Routed>,
        module: Option<&str>,
    ) -> Result<Option<String>, EmitError> {
        if !self.is_host_type_in(ty, module) {
            return Ok(None);
        }
        self.haskell_type_of(ty, &mut BTreeSet::new(), module)
            .map(Some)
    }

    /// Render the exact host type selected by an annotated literal or a
    /// conditional condition, following transparent aliases but never
    /// consulting role metadata. Returns both the rendered type and the
    /// ordinary Haskell constraint induced by that syntax site; the native
    /// call-graph analysis attaches it only to functions that can reach it.
    pub(crate) fn exact_host_syntax(
        &self,
        ty: &Type<Routed>,
        module: Option<&str>,
        constraint: ExactHostConstraint,
    ) -> Result<ExactHostSyntax, EmitError> {
        if self.host_types.resolve(ty, module).is_none() {
            unreachable!(
                "Haskell emitter: checked literal and conditional annotations name exact host types: `{}`",
                canonical_type_string(ty)
            );
        }
        let rendered = self
            .exact_host_haskell_type_in(ty, module)?
            .unwrap_or_else(|| {
                unreachable!(
                    "Haskell emitter: exact host resolution established an annotated syntax declaration for `{}`",
                    canonical_type_string(ty)
                )
            });
        let constraint = match constraint {
            ExactHostConstraint::Integral => format!("Num ({rendered})"),
            ExactHostConstraint::Fractional => format!("Fractional ({rendered})"),
            ExactHostConstraint::String => {
                format!("{}.IsString ({rendered})", self.standard_names.data_string)
            }
            ExactHostConstraint::Boolean => format!("({rendered} ~ Bool)"),
        };
        Ok(ExactHostSyntax {
            rendered,
            constraint,
        })
    }

    fn haskell_type_of(
        &self,
        ty: &Type<Routed>,
        seen_newtypes: &mut BTreeSet<String>,
        module: Option<&str>,
    ) -> Result<String, EmitError> {
        self.haskell_type_of_scoped(ty, seen_newtypes, module, &[])
    }

    fn haskell_type_of_scoped(
        &self,
        ty: &Type<Routed>,
        seen_newtypes: &mut BTreeSet<String>,
        module: Option<&str>,
        scope: &[TypeParam],
    ) -> Result<String, EmitError> {
        let retained_scope = scope.iter().map(|param| param.name.as_str()).collect();
        if let Some(retained) = self.native_types.render_retained_reference(
            ty,
            &retained_scope,
            module,
            &self.host_types,
        ) {
            return Ok(retained);
        }
        if let Type::Path { segments, args, .. } = ty
            && let [name] = segments.as_slice()
            && scope.iter().any(|param| param.name == name.as_str())
        {
            let mut rendered = haskell_type_var(name.as_str());
            for arg in args {
                rendered.push(' ');
                rendered.push_str(&super::native::paren_ty(
                    &self.opaque_argument_haskell_type_in(arg, scope, module),
                ));
            }
            return Ok(rendered);
        }
        if let Type::Path { args, .. } = ty
            && !self.is_host_type_in(ty, module)
            && let Some((declaration, owner)) =
                resolve_newtype_in(ty, self.package, &self.resolution, module)
            && self.has_nominal_boundary_carrier(ty, module)
        {
            if args.len() > declaration.type_params.len() {
                return Err(EmitError::unsupported(format!(
                    "Haskell emitter: nominal newtype `{owner}/{}` reached code generation with {} argument(s), expected at most {}",
                    declaration.name,
                    args.len(),
                    declaration.type_params.len(),
                )));
            }
            let native_scope = scope
                .iter()
                .map(|param| param.name.as_str())
                .collect::<std::collections::HashSet<_>>();
            return Ok(self.native_types.render_type_scoped(
                ty,
                &native_scope,
                module,
                &self.host_types,
            ));
        }
        match ty {
            Type::Unit { .. } => Ok("()".to_owned()),
            Type::Bottom { .. } => Ok(format!("{}.Void", self.standard_names.data_void)),
            Type::Product { .. } => self.render_structural_family(
                self.structural_names.product_family(),
                Type::right_spine_product(ty),
                seen_newtypes,
                module,
                scope,
            ),
            Type::Sum { .. } => self.render_structural_family(
                self.structural_names.sum_family(),
                Type::right_spine_sum(ty),
                seen_newtypes,
                module,
                scope,
            ),
            Type::Function {
                param,
                ret,
                abi_arity,
                ..
            } => {
                let param_slots = Type::right_spine_take(param, *abi_arity);
                let mut parts = Vec::with_capacity(param_slots.len());
                for p in &param_slots {
                    parts.push(self.haskell_type_of_scoped(p, seen_newtypes, module, scope)?);
                }
                let ret_ty = self.haskell_type_of_scoped(ret, seen_newtypes, module, scope)?;
                // A Haskell function is curried: `a -> b -> m ret`.
                let mut out = String::new();
                for p in &parts {
                    out.push_str(&paren_arg(p));
                    out.push_str(" -> ");
                }
                out.push_str(&format!("m {}", paren_arg(&ret_ty)));
                Ok(format!("({out})"))
            }
            Type::Forall { param, body, .. } => {
                let nested = extend_type_scope(scope, param);
                let body = self.haskell_type_of_scoped(body, seen_newtypes, module, &nested)?;
                Ok(format!(
                    "forall {}. m {}",
                    kinded_haskell_binder(param, &self.standard_names),
                    paren_arg(&body)
                ))
            }
            Type::Path { args, .. } => {
                if let Some(binding) = self.host_types.resolve(ty, module) {
                    let mut rendered = binding.family_head(args.len())?;
                    for arg in args {
                        rendered.push(' ');
                        rendered.push_str(&super::native::paren_ty(
                            &self.opaque_argument_haskell_type_in(arg, scope, module),
                        ));
                    }
                    return Ok(rendered);
                }
                match resolve_newtype_in(ty, self.package, &self.resolution, module) {
                    Some((d, module_path)) => {
                        if self.has_nominal_boundary_carrier(ty, module) {
                            return Ok(format!("({} h m)", self.runtime_names.opaque));
                        }
                        let key = format!("{module_path}.{}", d.name);
                        if !seen_newtypes.insert(key.clone()) {
                            return Ok(format!("({} h m)", self.runtime_names.opaque));
                        }
                        let bound = scope.iter().map(|param| param.name.clone()).collect();
                        let Some(payload) = instantiate_newtype_payload_in(
                            d,
                            ty,
                            self.package,
                            &module_path,
                            module,
                            &bound,
                        ) else {
                            seen_newtypes.remove(&key);
                            let native_scope = scope
                                .iter()
                                .map(|param| param.name.as_str())
                                .collect::<std::collections::HashSet<_>>();
                            return Ok(self.native_types.render_type_scoped(
                                ty,
                                &native_scope,
                                module,
                                &self.host_types,
                            ));
                        };
                        // The payload's bare leaves are written in the
                        // newtype's declaring module, so resolution continues
                        // against `module_path`, not the use site.
                        let t = self.haskell_type_of_scoped(
                            &payload,
                            seen_newtypes,
                            Some(&module_path),
                            scope,
                        )?;
                        seen_newtypes.remove(&key);
                        Ok(t)
                    }
                    None => Ok(format!("({} h m)", self.runtime_names.opaque)),
                }
            }
            Type::Infer { ext, .. } => match *ext {},
            Type::Goal { ext, .. } => match *ext {},
        }
    }

    /// An opaque application is transported unchanged, so its arguments keep
    /// their native representation rather than a direct boundary-call layout.
    pub(super) fn opaque_argument_haskell_type_in(
        &self,
        ty: &Type<Routed>,
        scope: &[TypeParam],
        module: Option<&str>,
    ) -> String {
        let scope = scope.iter().map(|param| param.name.as_str()).collect();
        self.native_types
            .render_type_scoped(ty, &scope, module, &self.host_types)
    }

    fn render_structural_family(
        &self,
        family: &str,
        slots: Vec<&Type<Routed>>,
        seen_newtypes: &mut BTreeSet<String>,
        module: Option<&str>,
        scope: &[TypeParam],
    ) -> Result<String, EmitError> {
        let rendered = slots
            .into_iter()
            .map(|slot| {
                self.haskell_type_of_scoped(slot, seen_newtypes, module, scope)
                    .map(|slot| paren_arg(&slot))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(format!("{family} '[{}]", rendered.join(", ")))
    }

    pub(crate) fn is_passthrough_scoped_in(
        &self,
        ty: &Type<Routed>,
        scope: &[TypeParam],
        module: Option<&str>,
    ) -> bool {
        self.is_passthrough_inner(ty, &mut BTreeSet::new(), module, scope)
    }

    fn is_passthrough_inner(
        &self,
        ty: &Type<Routed>,
        seen: &mut BTreeSet<String>,
        module: Option<&str>,
        scope: &[TypeParam],
    ) -> bool {
        if let Type::Path { segments, .. } = ty
            && let [name] = segments.as_slice()
            && scope.iter().any(|param| param.name == name.as_str())
        {
            return true;
        }
        if self.has_nominal_boundary_carrier(ty, module) {
            return true;
        }
        match ty {
            // Unit and bottom have distinct public and universal-body
            // representations, so neither is passthrough.
            Type::Unit { .. } | Type::Bottom { .. } => false,
            Type::Product { .. } | Type::Sum { .. } => false,
            Type::Function { .. } => false,
            Type::Forall { param, body, .. } => {
                let nested = extend_type_scope(scope, param);
                self.is_passthrough_inner(body, seen, module, &nested)
            }
            Type::Path { .. } => {
                if self.host_types.resolve(ty, module).is_some() {
                    // A concrete host type has an exact associated-family
                    // representation and therefore is never an erased slot.
                    return false;
                }
                match resolve_newtype_in(ty, self.package, &self.resolution, module) {
                    None => true,
                    Some((d, module_path)) => {
                        let key = format!("{module_path}.{}", d.name);
                        if !seen.insert(key.clone()) {
                            return true;
                        }
                        let Some(payload) = instantiate_newtype_payload_in(
                            d,
                            ty,
                            self.package,
                            &module_path,
                            module,
                            &scope.iter().map(|param| param.name.clone()).collect(),
                        ) else {
                            seen.remove(&key);
                            return true;
                        };
                        let r =
                            self.is_passthrough_inner(&payload, seen, Some(&module_path), scope);
                        seen.remove(&key);
                        r
                    }
                }
            }
            Type::Infer { ext, .. } => match *ext {},
            Type::Goal { ext, .. } => match *ext {},
        }
    }

    /// Render the substitution-stable structural carriers shared by every
    /// boundary alias in this package.
    pub fn render_shape_decls(&self) -> String {
        let kind = &self.standard_names.data_kind;
        let void = &self.standard_names.data_void;
        format!(
            "\ntype family {} (xs :: [{kind}.Type]) :: {kind}.Type where\n  {} '[] = ()\n  {} '[x] = x\n  {} (x ': xs) = (x, {} xs)\n\ntype family {} (xs :: [{kind}.Type]) :: {kind}.Type where\n  {} '[] = {void}.Void\n  {} '[x] = x\n  {} (x ': xs) = Either x ({} xs)\n",
            self.structural_names.product_family(),
            self.structural_names.product_family(),
            self.structural_names.product_family(),
            self.structural_names.product_family(),
            self.structural_names.product_family(),
            self.structural_names.sum_family(),
            self.structural_names.sum_family(),
            self.structural_names.sum_family(),
            self.structural_names.sum_family(),
            self.structural_names.sum_family(),
        )
    }
}

pub(super) fn haskell_type_var(name: &str) -> String {
    let mut out = String::from("t_");
    let mut initial = true;
    for ch in crate::backends::public_names::host_name_core(name).chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '\'' {
            out.push(if initial && ch.is_ascii_alphabetic() {
                initial = false;
                ch.to_ascii_lowercase()
            } else {
                ch
            });
        } else {
            out.push('_');
        }
    }
    out
}

pub(super) fn nominal_haskell_type_name(prefix: &str, module_path: &str, name: &str) -> String {
    let role = match prefix {
        "KioCarrier" => "KioType",
        "KioExistential" => "KioExists",
        _ => unreachable!("Haskell nominal names have a carrier or existential role"),
    };
    let identity = crate::backends::public_names::readable_public_identity(
        module_path
            .split('/')
            .filter(|part| !part.is_empty())
            .chain([name]),
    );
    format!("{role}_{identity}")
}

/// Parenthesize a rendered Haskell type in an argument position.
fn paren_arg(ty: &str) -> String {
    let t = ty.trim();
    if !t.contains(' ') {
        return t.to_owned();
    }
    if (t.starts_with('(') && t.ends_with(')')) || (t.starts_with('[') && t.ends_with(']')) {
        return t.to_owned();
    }
    format!("({t})")
}

/// A newtype's package-global key — `<module>.<name>`. Two same-leaf
/// newtypes in different modules get distinct keys.
pub(crate) fn newtype_qual_key(module_path: &str, name: &str) -> String {
    format!("{module_path}.{name}")
}

/// Per-module bare-leaf → exact declaration resolution scope (own
/// declarations + `import N { … }` imports), built once over the package.
/// Qualified Routed paths already carry canonical module identities. Bare
/// leaves resolve only through the referring-module scope.
#[derive(Debug, Default)]
pub(crate) struct NewtypeResolution {
    /// referring-module → (bare leaf → exact declaration key).
    scopes: BTreeMap<String, BTreeMap<String, String>>,
    /// Every exact `<module>.<name>` declaration key.
    exact_keys: BTreeSet<String>,
}

impl NewtypeResolution {
    pub(crate) fn build(package: &Package<Routed>) -> Self {
        let mut exact_keys = BTreeSet::new();
        for (path, entry) in package.modules() {
            for item in &entry.module.items {
                crate::pass::resolve::for_each_item_declaration(item, |declaration| {
                    if let Some(newtype) = declaration.newtype() {
                        exact_keys.insert(newtype_qual_key(path, &newtype.name));
                    }
                });
            }
        }
        let mut scopes: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (path, entry) in package.modules() {
            let mut scope: BTreeMap<String, String> = BTreeMap::new();
            for item in &entry.module.items {
                crate::pass::resolve::for_each_item_declaration(item, |declaration| {
                    if let Some(newtype) = declaration.newtype() {
                        scope.insert(newtype.name.clone(), newtype_qual_key(path, &newtype.name));
                    }
                });
            }
            for u in &entry.module.imports {
                if let crate::ast::ImportKind::Selective { items, from } = &u.kind {
                    let from_path = from
                        .segments
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    for item in items {
                        let Some(name) = item.as_name() else {
                            continue;
                        };
                        let local = item.as_local_name().expect("named import has a local name");
                        if exact_keys.contains(&newtype_qual_key(&from_path, name))
                            && !scope.contains_key(local)
                        {
                            scope.insert(local.to_owned(), newtype_qual_key(&from_path, name));
                        }
                    }
                }
            }
            scopes.insert(path.to_owned(), scope);
        }
        NewtypeResolution { scopes, exact_keys }
    }

    /// Resolve a newtype `Type::Path` to its `<module>.<name>` key, given
    /// the referring module. Every nonempty qualifier carries its canonical
    /// module path directly. A bare leaf resolves in `referring_module`'s
    /// scope. `None` for a non-newtype path or a module-less bare leaf.
    pub(crate) fn key_of(
        &self,
        ty: &Type<Routed>,
        referring_module: Option<&str>,
    ) -> Option<String> {
        let Type::Path { segments, .. } = ty else {
            return None;
        };
        if let Some((name, module_segments)) = segments.split_last()
            && !module_segments.is_empty()
        {
            let parts: Vec<String> = module_segments
                .iter()
                .map(|s| s.as_str().to_owned())
                .collect();
            let direct = newtype_qual_key(&parts.join("/"), name.as_str());
            return self.exact_keys.contains(&direct).then_some(direct);
        }
        let [seg] = segments.as_slice() else {
            return None;
        };
        self.leaf_key(seg.as_str(), referring_module)
    }

    /// Resolve a **bare newtype leaf** to its `<module>.<name>` key in the
    /// referring module's scope (own declaration → selective import). The
    /// entry the `Low*` IR's newtype-construct / -project variants use (they
    /// carry the leaf name directly, not a `Type::Path`).
    pub(crate) fn leaf_key(&self, leaf: &str, referring_module: Option<&str>) -> Option<String> {
        let module = referring_module?;
        self.scopes.get(module).and_then(|s| s.get(leaf)).cloned()
    }
}

/// Resolve a `Type::Path` reference to the newtype it names, plus the
/// declaring module's slash-path, **scoped to the referring module** so a
/// same-leaf newtype in another module never wins. `None` for anything that
/// is not a newtype reference. This is the resolution every boundary-type /
/// body-type query must use; the bare-leaf, module-blind walk is gone.
pub(crate) fn resolve_newtype_in<'p>(
    t: &Type<Routed>,
    package: &'p Package<Routed>,
    resolution: &NewtypeResolution,
    referring_module: Option<&str>,
) -> Option<(&'p Newtype<Routed>, String)> {
    let key = resolution.key_of(t, referring_module)?;
    let (module_path, name) = key.rsplit_once('.')?;
    let entry = package.module(module_path)?;
    for item in &entry.module.items {
        let mut found = None;
        crate::pass::resolve::for_each_item_declaration(item, |declaration| {
            if let Some(newtype) = declaration.newtype()
                && newtype.name == name
            {
                found = Some(newtype);
            }
        });
        if let Some(newtype) = found {
            return Some((newtype, module_path.to_owned()));
        }
    }
    None
}

/// Instantiate a Haskell newtype payload without moving an unqualified
/// nominal actual into the declaration owner's scope. The declaration body
/// and each actual argument are first qualified in their own lexical modules;
/// only then does capture-avoiding substitution combine them. A partially
/// applied newtype remains nominal, since expanding it would turn an HKT into
/// a value-kinded payload.
pub(super) fn instantiate_newtype_payload_in(
    declaration: &Newtype<Routed>,
    reference: &Type<Routed>,
    package: &Package<Routed>,
    owner: &str,
    referring_module: Option<&str>,
    bound: &BTreeSet<String>,
) -> Option<Type<Routed>> {
    let Type::Path { args, .. } = reference else {
        return None;
    };
    if args.len() != declaration.type_params.len() {
        return None;
    }

    let owner_module = &package.module(owner)?.module;
    let owner_scope: HashMap<String, Kind> = declaration
        .type_params
        .iter()
        .chain(&declaration.existential_params)
        .map(|param| (param.name.clone(), param.effective_kind()))
        .collect();
    let payload = crate::pass::resolve::qualify_routed_contract_type_in_module(
        &declaration.payload,
        owner_module,
        &owner_scope,
    );

    let actuals = if args.is_empty() {
        Vec::new()
    } else {
        let caller = &package.module(referring_module?)?.module;
        let caller_scope: HashMap<String, Kind> = bound
            .iter()
            .map(|name| (name.clone(), Kind::Star))
            .collect();
        args.iter()
            .map(|arg| {
                crate::pass::resolve::qualify_routed_contract_type_in_module(
                    arg,
                    caller,
                    &caller_scope,
                )
            })
            .collect()
    };
    let substitutions = declaration
        .type_params
        .iter()
        .zip(actuals)
        .map(|(param, arg)| (param.name.clone(), arg))
        .collect();
    Some(crate::pass::typecheck_core::subst_type(
        &payload,
        &substitutions,
    ))
}

pub(super) fn newtype_is_recursive_with_atomic_newtypes(
    d: &Newtype<Routed>,
    module_path: &str,
    package: &Package<Routed>,
    resolution: &NewtypeResolution,
    is_atomic: impl Fn(&str, &Newtype<Routed>) -> bool,
) -> bool {
    newtype_is_recursive_with_resolver(
        d,
        module_path,
        &|ty, module| {
            resolve_newtype_in(ty, package, resolution, module)
                .map(|(declaration, owner)| (std::borrow::Cow::Borrowed(declaration), owner))
        },
        &|declaration, ty, owner, module, bound| {
            instantiate_newtype_payload_in(declaration, ty, package, owner, module, bound)
        },
        &is_atomic,
    )
}

/// Share the exact recursion walk with validated signature epochs. The
/// resolver may borrow a live declaration or materialize one canonical
/// checked declaration; no package-wide routing is needed.
pub(super) fn newtype_is_recursive_with_resolver<'a>(
    d: &Newtype<Routed>,
    module_path: &str,
    resolve: &impl Fn(
        &Type<Routed>,
        Option<&str>,
    ) -> Option<(std::borrow::Cow<'a, Newtype<Routed>>, String)>,
    instantiate: &impl Fn(
        &Newtype<Routed>,
        &Type<Routed>,
        &str,
        Option<&str>,
        &BTreeSet<String>,
    ) -> Option<Type<Routed>>,
    is_atomic: &impl Fn(&str, &Newtype<Routed>) -> bool,
) -> bool {
    let root = format!("{module_path}.{}", d.name);
    type_reaches_newtype(
        &d.payload,
        RecursionReachContext {
            module: Some(module_path.to_owned()),
            type_vars: d
                .type_params
                .iter()
                .chain(&d.existential_params)
                .map(|p| p.name.clone())
                .collect(),
            newtype_path: BTreeSet::from([root.clone()]),
        },
        &root,
        resolve,
        instantiate,
        is_atomic,
    )
}

#[derive(Clone)]
struct RecursionReachContext {
    module: Option<String>,
    type_vars: BTreeSet<String>,
    newtype_path: BTreeSet<String>,
}

fn type_reaches_newtype<'a>(
    t: &Type<Routed>,
    context: RecursionReachContext,
    root: &str,
    resolve: &impl Fn(
        &Type<Routed>,
        Option<&str>,
    ) -> Option<(std::borrow::Cow<'a, Newtype<Routed>>, String)>,
    instantiate: &impl Fn(
        &Newtype<Routed>,
        &Type<Routed>,
        &str,
        Option<&str>,
        &BTreeSet<String>,
    ) -> Option<Type<Routed>>,
    is_atomic: &impl Fn(&str, &Newtype<Routed>) -> bool,
) -> bool {
    crate::backends::skin::type_reaches_with(
        t,
        context,
        &|ty, _context: &RecursionReachContext| ty.clone(),
        &mut |_, _| false,
        &mut |ty, context: &RecursionReachContext| {
            let Type::Path { segments, args, .. } = ty else {
                return TypeReachAction::IgnoreSubtree;
            };
            if segments.len() == 1
                && let Some(name) = segments.first().map(|s| s.as_str())
                && context.type_vars.contains(name)
            {
                return TypeReachAction::TraverseArguments;
            }
            if let Some((d, module_path)) = resolve(ty, context.module.as_deref()) {
                let key = format!("{module_path}.{}", d.name);
                if key == root {
                    return TypeReachAction::Found;
                }
                if is_atomic(&module_path, &d) {
                    return TypeReachAction::IgnoreSubtree;
                }
                if context.newtype_path.contains(&key) {
                    return TypeReachAction::TraverseArguments;
                }
                let filled = args.len().min(d.type_params.len());
                let mut type_vars: BTreeSet<String> = d
                    .type_params
                    .iter()
                    .skip(filled)
                    .chain(&d.existential_params)
                    .map(|p| p.name.clone())
                    .collect();
                type_vars.extend(skin::type_vars_referenced_in_args(args, &context.type_vars));
                let Some(payload) = instantiate(
                    &d,
                    ty,
                    &module_path,
                    context.module.as_deref(),
                    &context.type_vars,
                ) else {
                    return TypeReachAction::IgnoreSubtree;
                };
                let mut newtype_path = context.newtype_path.clone();
                newtype_path.insert(key);
                return TypeReachAction::Descend {
                    ty: payload,
                    context: RecursionReachContext {
                        module: Some(module_path),
                        type_vars,
                        newtype_path,
                    },
                    // Haskell retains every parameter of a parametric
                    // newtype's abstract boundary carrier, including a
                    // phantom parameter absent from its value payload.
                    // Its arguments therefore remain relevant to whether the
                    // rendered host type needs a finite nominal anchor.
                    traverse_arguments: true,
                };
            }
            TypeReachAction::TraverseArguments
        },
        &|context, param| {
            let mut next = context.clone();
            next.type_vars.insert(param.name.clone());
            next
        },
    )
}
