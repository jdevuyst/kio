//! Native Haskell realization of the shared boundary-facade plan.
//!
//! This module is intentionally a renderer, not another planner.  It projects
//! the package-complete [`PreparedBoundaryCallableSites`] transaction into the
//! Haskell backend's exact native types, stable boundary identities, and live
//! source-parameter adapters.  Public callable stages, positional slots,
//! structural keys, and direct-Unit versus retained-Unit distinctions all
//! come from the shared plan.

use std::collections::BTreeMap;

use crate::ast::{Meta, Routed, Type, TypeParam};
use crate::backends::boundary_facade::{
    BoundaryCallableHeadStage, BoundaryFacadeExecutionPlan, BoundaryFacadeExecutionUse,
    BoundaryFacadePlan, BoundaryFacadeSiteId, BoundaryFacadeSiteOwner, BoundaryFacadeSupportOrigin,
    BoundaryNewtypePayloadPlan, BoundaryNominalDeclaration, BoundaryNominalDependencies,
    CallableExecutionStage, CallableSourceParamAdapter, CallableValueStageLayout, FacadeBinderId,
    FacadeKind, FacadeUse, FacadeUseId, PreparedBoundaryCallableSite,
    PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
};

use super::naming::{BoundaryId, BoundaryRoot, BoundaryStep, ItemId, ModuleId, StructuralKey};
use super::skin::HaskellShapes;

/// Render native parameter types, patterns, or arguments from the same frozen
/// source partition. Semantic slots and their boundary identities stay intact;
/// only a written product parameter becomes one right-nested Haskell tuple.
pub(crate) fn source_parameters(
    layout: &CallableValueStageLayout,
    slots: &[String],
) -> Vec<String> {
    assert_eq!(layout.facade_slot_count(), slots.len());
    layout
        .source_params()
        .iter()
        .filter_map(|source| {
            let values = &slots[source.facade_slots()];
            match source.adapter() {
                CallableSourceParamAdapter::UnitValue => {
                    assert!(values.is_empty());
                    None
                }
                CallableSourceParamAdapter::Identity => {
                    let [value] = values else {
                        unreachable!("an identity source parameter has exactly one slot")
                    };
                    Some(value.clone())
                }
                CallableSourceParamAdapter::RightNest => {
                    Some(super::native::nest_tuple_value(values))
                }
            }
        })
        .collect()
}

/// One semantic declaration-head stage rendered for Haskell.
#[derive(Clone, Debug)]
pub(crate) enum HaskellCallableHeadStage {
    Type(TypeParam),
    Value {
        slots: Vec<HaskellFacadeSlot>,
        grouped_domains: Vec<HaskellFacadeSlot>,
        execution: Option<CallableValueStageLayout>,
        presentation: CallableValueStageLayout,
    },
}

/// One exact public slot with its stable Haskell ABI identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HaskellFacadeSlot {
    boundary: BoundaryId,
    ty: Type<Routed>,
}

/// One exact prepared structural boundary and its nominal-cut-preserving slots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HaskellStructuralOccurrence {
    kind: FacadeKind,
    slots: Vec<HaskellFacadeSlot>,
    keys: Vec<StructuralKey>,
}

impl HaskellStructuralOccurrence {
    pub(crate) fn kind(&self) -> FacadeKind {
        self.kind
    }

    pub(crate) fn slots(&self) -> &[HaskellFacadeSlot] {
        &self.slots
    }

    pub(crate) fn keys(&self) -> &[StructuralKey] {
        &self.keys
    }
}

impl HaskellFacadeSlot {
    pub(crate) fn boundary(&self) -> &BoundaryId {
        &self.boundary
    }

    pub(crate) fn ty(&self) -> &Type<Routed> {
        &self.ty
    }
}

/// Declaration-head cut plus its post-cut result.
#[derive(Clone, Debug)]
pub(crate) struct HaskellCallableEntry {
    stages: Vec<HaskellCallableHeadStage>,
    returned: HaskellFacadeSlot,
    origin: BoundaryFacadeSupportOrigin,
}

impl HaskellCallableEntry {
    pub(crate) fn stages(&self) -> &[HaskellCallableHeadStage] {
        &self.stages
    }

    pub(crate) fn returned(&self) -> &HaskellFacadeSlot {
        &self.returned
    }

    pub(crate) fn is_live(&self) -> bool {
        self.origin == BoundaryFacadeSupportOrigin::Live
    }

    pub(crate) fn origin(&self) -> BoundaryFacadeSupportOrigin {
        self.origin
    }

    pub(crate) fn source_parameters(&self, slots: &[String]) -> Vec<String> {
        self.public_source_parameters(slots, &BTreeMap::new())
    }

    pub(super) fn public_source_parameters(
        &self,
        slots: &[String],
        rows: &BTreeMap<BoundaryId, String>,
    ) -> Vec<String> {
        let mut offset = 0;
        let mut parameters = Vec::new();
        for stage in &self.stages {
            if let HaskellCallableHeadStage::Value {
                presentation: layout,
                slots: stage_slots,
                ..
            } = stage
            {
                let end = offset + stage_slots.len();
                let mut source = layout
                    .source_params()
                    .iter()
                    .filter(|param| !param.facade_slots().is_empty());
                parameters.extend(
                    source_parameters(layout, &slots[offset..end])
                        .into_iter()
                        .map(|rendered| {
                            let param = source
                                .next()
                                .expect("one rendered source parameter per nonempty partition");
                            param
                                .product_shell()
                                .and_then(|_| {
                                    rows.get(
                                        &stage_slots[param.facade_slots().start]
                                            .boundary
                                            .nested(BoundaryStep::HeadDomain),
                                    )
                                })
                                .cloned()
                                .unwrap_or(rendered)
                        }),
                );
                offset = end;
            }
        }
        assert_eq!(offset, slots.len());
        parameters
    }
}

/// Determine whether the callable publishes at least one per-site pattern.
/// Source row aliases replace only the matching product occurrence. Its
/// descendants can still publish contextual patterns.
#[cfg(any(feature = "cli", debug_assertions))]
pub(crate) fn plan_has_view_patterns(
    plan: &crate::backends::boundary_facade::BoundaryCallablePlan,
    head: &[CallableExecutionStage],
    nominals: &BoundaryNominalDependencies,
    aliases: &crate::backends::boundary_facade::BoundaryAliasUses,
    transparent: impl Fn(&QualifiedTypeName) -> bool,
) -> bool {
    use crate::backends::value_plan::{ValuePlan, ValueUse, ValueUseId};

    struct ViewPlan<'a, F> {
        values: &'a ValuePlan,
        aliases: &'a crate::backends::boundary_facade::BoundaryAliasUses,
        nominals: &'a BoundaryNominalDependencies,
        transparent: F,
    }

    impl<F: Fn(&QualifiedTypeName) -> bool> ViewPlan<'_, F> {
        fn payload(&self, name: &QualifiedTypeName) -> Option<&BoundaryNewtypePayloadPlan> {
            if !(self.transparent)(name) {
                return None;
            }
            self.nominals
                .declaration(name)
                .and_then(BoundaryNominalDeclaration::public_structural_payload)
        }

        // Rank-N patterns under native applications use canonical callback
        // domains. The source pattern can serve both contexts unless this
        // product contains a forall and changes the representation of a
        // callback domain. Nested applications are canonical in either case.
        fn contextual_product(&self, plan: &BoundaryFacadePlan, slots: &[FacadeUseId]) -> bool {
            fn inspect<F: Fn(&QualifiedTypeName) -> bool>(
                views: &ViewPlan<'_, F>,
                plan: &BoundaryFacadePlan,
                slot: FacadeUseId,
                canonical: bool,
                has_forall: &mut bool,
                repacks: &mut bool,
            ) {
                let (children, canonical) = match plan.use_at(slot) {
                    FacadeUse::Forall { result, .. } => {
                        *has_forall = true;
                        (std::slice::from_ref(result), canonical)
                    }
                    FacadeUse::Function { slots, result, .. } => {
                        *repacks |= !canonical && slots.len() != 1;
                        inspect(views, plan, *result, canonical, has_forall, repacks);
                        (slots.as_slice(), canonical)
                    }
                    FacadeUse::Apply { args, .. } => (args.as_slice(), true),
                    FacadeUse::Product { args, .. } | FacadeUse::Sum { args, .. } => {
                        (args.as_slice(), canonical)
                    }
                    FacadeUse::Nominal { name, .. } => {
                        if let Some(payload) = views.payload(name) {
                            inspect(
                                views,
                                payload.facade(),
                                payload.payload_root(),
                                canonical,
                                has_forall,
                                repacks,
                            );
                        }
                        return;
                    }
                    FacadeUse::Unit { .. } | FacadeUse::Bottom { .. } | FacadeUse::Bound { .. } => {
                        return;
                    }
                };
                for &child in children {
                    if *has_forall && *repacks {
                        break;
                    }
                    inspect(views, plan, child, canonical, has_forall, repacks);
                }
            }

            let (mut has_forall, mut repacks) = (false, false);
            for &slot in slots {
                inspect(self, plan, slot, false, &mut has_forall, &mut repacks);
                if has_forall && repacks {
                    return true;
                }
            }
            false
        }

        fn product(
            &self,
            plan: &BoundaryFacadePlan,
            slots: &[FacadeUseId],
            source: Option<ValueUseId>,
            inside_application: bool,
        ) -> bool {
            source.is_none_or(|source| !self.aliases.uses.contains_key(&source))
                || (inside_application && self.contextual_product(plan, slots))
        }

        fn visit(
            &self,
            plan: &BoundaryFacadePlan,
            id: FacadeUseId,
            inside_application: bool,
            track_source: bool,
        ) -> bool {
            let visit = |slot| self.visit(plan, slot, inside_application, track_source);
            let source = || track_source.then(|| self.values.source(id));
            match plan.use_at(id) {
                FacadeUse::Product { args, .. } => {
                    self.product(plan, args, source(), inside_application)
                        || args.iter().copied().any(visit)
                }
                FacadeUse::Sum { args, .. } => !args.is_empty(),
                FacadeUse::Function {
                    slots,
                    shell,
                    result,
                    ..
                } => {
                    let domain = source().map(|source| {
                        let ValueUse::Function { domain, .. } = self.values.use_at(source) else {
                            unreachable!("a checked callable has a semantic domain")
                        };
                        *domain
                    });
                    (shell.is_some() && self.product(plan, slots, domain, inside_application))
                        || slots.iter().copied().any(visit)
                        || visit(*result)
                }
                FacadeUse::Forall { result, .. } => visit(*result),
                FacadeUse::Apply { args, .. } => args
                    .iter()
                    .any(|arg| self.visit(plan, *arg, true, track_source)),
                FacadeUse::Nominal { name, .. } => self.payload(name).is_some_and(|payload| {
                    self.visit(
                        payload.facade(),
                        payload.payload_root(),
                        inside_application,
                        false,
                    )
                }),
                FacadeUse::Unit { .. } | FacadeUse::Bottom { .. } | FacadeUse::Bound { .. } => {
                    false
                }
            }
        }
    }

    let views = ViewPlan {
        values: plan.value_plan(),
        aliases,
        nominals,
        transparent,
    };
    let entry = plan.entry();
    let facade = plan.facade();
    let mut value_stage = 0;
    let track_source = !aliases.uses.is_empty();
    for (stage, layout) in entry.head_stages.iter().zip(head) {
        if let (BoundaryCallableHeadStage::Value { slots }, CallableExecutionStage::Value(layout)) =
            (stage, layout)
        {
            let parameters = aliases.parameters.get(value_stage);
            if slots
                .iter()
                .any(|slot| views.visit(facade, *slot, false, track_source))
                || layout
                    .source_params()
                    .iter()
                    .enumerate()
                    .any(|(index, source)| {
                        source.product_shell().is_some()
                            && views.product(
                                facade,
                                &slots[source.facade_slots()],
                                parameters
                                    .and_then(|parameters| parameters.get(index))
                                    .copied(),
                                false,
                            )
                    })
            {
                return true;
            }
            value_stage += 1;
        }
    }
    views.visit(facade, entry.returned, false, track_source)
}

/// One exact prepared callable site.
#[derive(Clone, Debug)]
pub(crate) struct HaskellFacadeSite {
    id: BoundaryFacadeSiteId,
    entry: HaskellCallableEntry,
}

impl HaskellFacadeSite {
    pub(crate) fn id(&self) -> &BoundaryFacadeSiteId {
        &self.id
    }

    pub(crate) fn entry(&self) -> &HaskellCallableEntry {
        &self.entry
    }
}

#[derive(Clone, Debug)]
pub(super) struct NamedRowUse {
    pub(super) name: QualifiedTypeName,
    pub(super) arguments: Vec<Type<Routed>>,
    pub(super) scope: Vec<TypeParam>,
}

#[derive(Clone, Copy)]
struct BoundaryDependencies<'a> {
    nominals: &'a BoundaryNominalDependencies,
    payloads: &'a BTreeMap<QualifiedTypeName, BoundaryFacadeExecutionPlan>,
}

impl<'a> From<PreparedBoundaryCallableSite<'a>> for BoundaryDependencies<'a> {
    fn from(site: PreparedBoundaryCallableSite<'a>) -> Self {
        Self {
            nominals: site.nominals(),
            payloads: site.presentation().transparent_payloads(),
        }
    }
}

/// Package-complete native projection of the shared callable catalog.
#[derive(Clone, Debug, Default)]
pub(crate) struct HaskellFacadeCatalog {
    sites: BTreeMap<BoundaryFacadeSiteId, HaskellFacadeSite>,
    boundary_types: BTreeMap<BoundaryId, Type<Routed>>,
    function_layouts: BTreeMap<BoundaryId, CallableValueStageLayout>,
    structural_occurrences: BTreeMap<BoundaryId, HaskellStructuralOccurrence>,
    pub(super) row_uses: BTreeMap<BoundaryId, NamedRowUse>,
}

impl HaskellFacadeCatalog {
    pub(crate) fn new(
        prepared: &PreparedBoundaryCallableSites,
        shapes: &HaskellShapes<'_>,
    ) -> Self {
        let mut catalog = Self::default();
        for site in prepared.sites() {
            let realized = catalog.realize_site(site, shapes);
            let replaced = catalog.sites.insert(realized.id.clone(), realized);
            assert!(
                replaced.is_none(),
                "the prepared Haskell facade has one realization per exact site"
            );
        }
        catalog
    }

    /// Map selected source-written aliases to the existing Haskell positions.
    /// Flattened callable domains have a position separate from their value slots.
    pub(super) fn select_named_rows(
        &mut self,
        package: &crate::pass::resolve::Package<Routed>,
        prepared: &PreparedBoundaryCallableSites,
        rows: &BTreeMap<QualifiedTypeName, crate::backends::boundary_facade::PreparedBoundaryAlias>,
    ) {
        use crate::backends::boundary_facade::project_live_callable_aliases;
        let visible = |name: &QualifiedTypeName| rows.contains_key(name);
        for site in prepared.sites() {
            let aliases = project_live_callable_aliases(package, site, visible);
            if aliases.uses.is_empty() {
                continue;
            }
            let plan = site.plan();
            let facade = plan.facade();
            let values = plan.value_plan();
            let mut pending = Vec::new();
            let mut next_argument = 0;
            let mut value_stage = 0;
            let realized = &self.sites[site.site()];
            for (stage, actual) in plan.entry().head_stages.iter().zip(realized.entry.stages()) {
                if let (
                    BoundaryCallableHeadStage::Value { slots },
                    HaskellCallableHeadStage::Value {
                        slots: actual,
                        presentation,
                        ..
                    },
                ) = (stage, actual)
                {
                    for slot in *slots {
                        pending.push((
                            boundary_for(site.site(), BoundaryRoot::Arg(next_argument)),
                            *slot,
                        ));
                        next_argument += 1;
                    }
                    if let Some(parameters) = aliases.parameters.get(value_stage) {
                        for (source, root) in presentation.source_params().iter().zip(parameters) {
                            if source.product_shell().is_some() {
                                Self::record_row_use(
                                    &mut self.row_uses,
                                    &aliases,
                                    &actual[source.facade_slots().start]
                                        .boundary
                                        .nested(BoundaryStep::HeadDomain),
                                    *root,
                                );
                            }
                        }
                    }
                    value_stage += 1;
                }
            }
            pending.push((
                boundary_for(site.site(), BoundaryRoot::Ret),
                plan.entry().returned,
            ));
            Self::collect_row_uses(&mut self.row_uses, facade, values, &aliases, pending);
        }
        for (name, row) in rows {
            let aliases = crate::backends::boundary_facade::project_live_declared_aliases(
                package, name, row, visible,
            );
            if !aliases.uses.is_empty() {
                Self::collect_row_uses(
                    &mut self.row_uses,
                    &row.plan,
                    &row.values,
                    &aliases,
                    vec![(row_boundary(name), row.plan.root())],
                );
            }
        }
    }

    fn record_row_use(
        rows: &mut BTreeMap<BoundaryId, NamedRowUse>,
        aliases: &crate::backends::boundary_facade::BoundaryAliasUses,
        boundary: &BoundaryId,
        source: crate::backends::value_plan::ValueUseId,
    ) {
        if let Some(alias) = aliases.uses.get(&source) {
            rows.insert(
                boundary.clone(),
                NamedRowUse {
                    name: alias.name.clone(),
                    arguments: alias.arguments.clone(),
                    scope: alias.scope.iter().map(|(p, _)| p.clone()).collect(),
                },
            );
        }
    }

    fn collect_row_uses(
        rows: &mut BTreeMap<BoundaryId, NamedRowUse>,
        facade: &BoundaryFacadePlan,
        values: &crate::backends::value_plan::ValuePlan,
        aliases: &crate::backends::boundary_facade::BoundaryAliasUses,
        mut pending: Vec<(BoundaryId, FacadeUseId)>,
    ) {
        use crate::backends::value_plan::ValueUse;
        while let Some((boundary, id)) = pending.pop() {
            let source = values.source(id);
            Self::record_row_use(rows, aliases, &boundary, source);
            match facade.use_at(id) {
                FacadeUse::Product { args, .. } | FacadeUse::Sum { args, .. } => pending.extend(
                    args.iter()
                        .enumerate()
                        .map(|(i, arg)| (boundary.nested(BoundaryStep::Slot(i as u32)), *arg)),
                ),
                FacadeUse::Apply { args, .. } => pending.extend(
                    args.iter()
                        .enumerate()
                        .map(|(i, arg)| (boundary.nested(BoundaryStep::App(i as u32)), *arg)),
                ),
                FacadeUse::Function {
                    slots,
                    shell,
                    result,
                    ..
                } => {
                    if shell.is_some() {
                        let ValueUse::Function { domain, .. } = values.use_at(source) else {
                            unreachable!("a checked callable has a semantic domain")
                        };
                        Self::record_row_use(
                            rows,
                            aliases,
                            &boundary.nested(BoundaryStep::CallbackDomain),
                            *domain,
                        );
                    }
                    pending.push((boundary.nested(BoundaryStep::CallbackRet), *result));
                    pending.extend(slots.iter().enumerate().map(|(i, arg)| {
                        (boundary.nested(BoundaryStep::CallbackArg(i as u32)), *arg)
                    }));
                }
                FacadeUse::Forall { result, .. } => pending.push((boundary, *result)),
                FacadeUse::Bound { .. }
                | FacadeUse::Nominal { .. }
                | FacadeUse::Bottom { .. }
                | FacadeUse::Unit { .. } => {}
            }
        }
    }

    pub(super) fn alias_argument(
        argument: &crate::backends::boundary_facade::CanonicalAliasArgument,
        root: &BoundaryId,
        shapes: &HaskellShapes<'_>,
    ) -> Self {
        let mut catalog = Self::default();
        catalog.realize_boundary_use(
            BoundaryDependencies {
                nominals: &argument.nominals,
                payloads: &argument.transparent_payloads,
            },
            &argument.facade,
            Some(&argument.execution),
            argument.facade.root(),
            root,
            &BTreeMap::new(),
            shapes,
        );
        Self::collect_row_uses(
            &mut catalog.row_uses,
            &argument.facade,
            &argument.values,
            &argument.display,
            vec![(root.clone(), argument.facade.root())],
        );
        catalog
    }

    pub(super) fn realize_rows(
        &mut self,
        aliases: &BTreeMap<
            QualifiedTypeName,
            crate::backends::boundary_facade::PreparedBoundaryAlias,
        >,
        shapes: &HaskellShapes<'_>,
    ) {
        for (name, alias) in aliases {
            let boundary = row_boundary(name);
            self.realize_boundary_use(
                BoundaryDependencies {
                    nominals: &alias.nominals,
                    payloads: &alias.transparent_payloads,
                },
                &alias.plan,
                Some(&alias.execution),
                alias.plan.root(),
                &boundary,
                &BTreeMap::new(),
                shapes,
            );
        }
    }

    pub(crate) fn sites(
        &self,
    ) -> impl DoubleEndedIterator<Item = &HaskellFacadeSite> + ExactSizeIterator {
        self.sites.values()
    }

    pub(crate) fn host_site(&self, module: &str, name: &str) -> &HaskellFacadeSite {
        self.site(
            module,
            BoundaryFacadeSiteOwner::HostFunction {
                name: name.to_owned(),
            },
        )
    }

    pub(crate) fn exported_fn_site(&self, module: &str, name: &str) -> &HaskellFacadeSite {
        self.site(
            module,
            BoundaryFacadeSiteOwner::ExportedFunction {
                name: name.to_owned(),
            },
        )
    }

    pub(crate) fn newtype_constructor_site(
        &self,
        module: &str,
        newtype: &str,
        member: &str,
    ) -> &HaskellFacadeSite {
        self.site(
            module,
            BoundaryFacadeSiteOwner::NewtypeConstructor {
                newtype: newtype.to_owned(),
                member: member.to_owned(),
            },
        )
    }

    pub(crate) fn newtype_projector_site(
        &self,
        module: &str,
        newtype: &str,
        member: &str,
    ) -> &HaskellFacadeSite {
        self.site(
            module,
            BoundaryFacadeSiteOwner::NewtypeProjector {
                newtype: newtype.to_owned(),
                member: member.to_owned(),
            },
        )
    }

    /// Whether this site's realized semantic boundaries produce at least one
    /// flat product or sum pattern, without rendering Haskell source.
    #[cfg(debug_assertions)]
    pub(crate) fn has_view_patterns(&self, site: &BoundaryFacadeSiteId) -> bool {
        let owner = boundary_for(site, BoundaryRoot::Ret).owner;
        self.structural_occurrences
            .iter()
            .any(|(boundary, occurrence)| {
                boundary.owner == owner
                    && (occurrence.kind == FacadeKind::Product || !occurrence.slots.is_empty())
            })
    }

    pub(crate) fn function_layout(
        &self,
        boundary: &BoundaryId,
    ) -> Option<&CallableValueStageLayout> {
        self.function_layouts.get(boundary)
    }

    pub(crate) fn boundary_type(&self, boundary: &BoundaryId) -> Option<&Type<Routed>> {
        self.boundary_types.get(boundary)
    }

    pub(crate) fn structural_occurrence(
        &self,
        boundary: &BoundaryId,
        expected: FacadeKind,
    ) -> Option<&HaskellStructuralOccurrence> {
        self.structural_occurrences
            .get(boundary)
            .and_then(|occurrence| (occurrence.kind == expected).then_some(occurrence))
    }

    fn site(&self, module: &str, owner: BoundaryFacadeSiteOwner) -> &HaskellFacadeSite {
        let id = BoundaryFacadeSiteId::new(module_segments(module), owner)
            .expect("a bridged Haskell site has a nonempty exact module identity");
        self.sites
            .get(&id)
            .unwrap_or_else(|| panic!("missing prepared Haskell facade site {id:?}"))
    }

    fn realize_site(
        &mut self,
        prepared: PreparedBoundaryCallableSite<'_>,
        shapes: &HaskellShapes<'_>,
    ) -> HaskellFacadeSite {
        let id = prepared.site().clone();
        let callable = prepared.plan();
        let semantic = callable.entry();
        let execution = prepared.execution();
        let mut execution_stages = execution.map(|layout| layout.head_stages().iter());
        let mut presentation_stages = prepared.presentation().head_stages().iter();
        let mut scope = BTreeMap::<FacadeBinderId, Type<Routed>>::new();
        let mut stages = Vec::with_capacity(semantic.head_stages.len());
        let mut argument_index = 0u32;

        for stage in semantic.head_stages {
            let paired = execution_stages.as_mut().and_then(Iterator::next);
            let presentation = presentation_stages
                .next()
                .expect("the prepared presentation has every head stage");
            match stage {
                BoundaryCallableHeadStage::Type {
                    id: binder_id,
                    binder,
                } => {
                    assert!(
                        matches!(presentation, CallableExecutionStage::Type { .. }),
                        "a Haskell type stage has a matching presentation"
                    );
                    if let Some(CallableExecutionStage::Type { .. }) = paired {
                    } else if execution.is_some() {
                        unreachable!("a live Haskell type stage lost its paired execution action")
                    }
                    let param = TypeParam {
                        presentation: Default::default(),
                        name: binder.name.clone(),
                        span: binder.span,
                        kind: Some(Box::new(binder.kind.clone())),
                    };
                    scope.insert(
                        binder_id,
                        Type::synth_path(vec![binder.name.clone()], Vec::new(), binder.span),
                    );
                    stages.push(HaskellCallableHeadStage::Type(param));
                }
                BoundaryCallableHeadStage::Value { slots } => {
                    let CallableExecutionStage::Value(presentation) = presentation else {
                        unreachable!("a Haskell value stage has a matching presentation")
                    };
                    let paired_layout = match paired {
                        Some(CallableExecutionStage::Value(layout)) => Some(layout.clone()),
                        None if execution.is_none() => None,
                        _ => unreachable!(
                            "a live Haskell value stage lost its paired execution layout"
                        ),
                    };
                    let mut realized_slots = Vec::with_capacity(slots.len());
                    for use_id in slots {
                        let boundary =
                            boundary_for(prepared.site(), BoundaryRoot::Arg(argument_index));
                        argument_index = argument_index
                            .checked_add(1)
                            .expect("a Haskell facade argument index fits in u32");
                        let ty = self.realize_boundary_use(
                            prepared.into(),
                            callable.facade(),
                            Some(prepared.presentation().root_uses()),
                            *use_id,
                            &boundary,
                            &scope,
                            shapes,
                        );
                        realized_slots.push(HaskellFacadeSlot { boundary, ty });
                    }
                    if let Some(layout) = &paired_layout {
                        assert_eq!(
                            layout.facade_slot_count(),
                            realized_slots.len(),
                            "the Haskell value stage renders every shared facade slot"
                        );
                    }
                    let mut grouped_domains = Vec::new();
                    for source in presentation.source_params() {
                        let Some(shell) = source.product_shell() else {
                            continue;
                        };
                        let selected = &realized_slots[source.facade_slots()];
                        let first = selected.first().expect("a grouped product has slots");
                        let boundary = first.boundary.nested(BoundaryStep::HeadDomain);
                        let ty = crate::ast::build_product_right_fold(
                            selected.iter().map(|slot| slot.ty.clone()).collect(),
                            first.ty.span(),
                        );
                        let occurrence = HaskellStructuralOccurrence {
                            kind: FacadeKind::Product,
                            slots: selected.to_vec(),
                            keys: shell.ordered_keys().iter().map(structural_key).collect(),
                        };
                        claim_same(&mut self.boundary_types, boundary.clone(), ty.clone());
                        claim_same(
                            &mut self.structural_occurrences,
                            boundary.clone(),
                            occurrence,
                        );
                        grouped_domains.push(HaskellFacadeSlot { boundary, ty });
                    }
                    stages.push(HaskellCallableHeadStage::Value {
                        slots: realized_slots,
                        grouped_domains,
                        execution: paired_layout,
                        presentation: presentation.clone(),
                    });
                }
            }
        }
        assert!(
            presentation_stages.next().is_none(),
            "the Haskell callable consumed every presentation stage"
        );
        if let Some(mut remaining) = execution_stages {
            assert!(
                remaining.next().is_none(),
                "the Haskell callable consumed every paired head stage"
            );
        }

        let returned_boundary = boundary_for(prepared.site(), BoundaryRoot::Ret);
        let returned_ty = self.realize_boundary_use(
            prepared.into(),
            callable.facade(),
            Some(prepared.presentation().root_uses()),
            semantic.returned,
            &returned_boundary,
            &scope,
            shapes,
        );
        HaskellFacadeSite {
            id,
            entry: HaskellCallableEntry {
                stages,
                returned: HaskellFacadeSlot {
                    boundary: returned_boundary,
                    ty: returned_ty,
                },
                origin: prepared.support_origin(),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn realize_boundary_use(
        &mut self,
        site: BoundaryDependencies<'_>,
        plan: &BoundaryFacadePlan,
        execution: Option<&BoundaryFacadeExecutionPlan>,
        use_id: FacadeUseId,
        boundary: &BoundaryId,
        substitutions: &BTreeMap<FacadeBinderId, Type<Routed>>,
        shapes: &HaskellShapes<'_>,
    ) -> Type<Routed> {
        let ty = Self::materialize_use(site.nominals, plan, use_id, substitutions, shapes);
        claim_same(&mut self.boundary_types, boundary.clone(), ty.clone());
        self.register_nested_uses(
            site,
            plan,
            execution,
            use_id,
            boundary,
            substitutions,
            shapes,
        );
        ty
    }

    #[allow(clippy::too_many_arguments)]
    fn register_nested_uses(
        &mut self,
        site: BoundaryDependencies<'_>,
        plan: &BoundaryFacadePlan,
        execution: Option<&BoundaryFacadeExecutionPlan>,
        use_id: FacadeUseId,
        boundary: &BoundaryId,
        substitutions: &BTreeMap<FacadeBinderId, Type<Routed>>,
        shapes: &HaskellShapes<'_>,
    ) {
        match plan.use_at(use_id) {
            FacadeUse::Apply {
                constructor, args, ..
            } => {
                if self.register_transparent_application(
                    site,
                    plan,
                    execution,
                    *constructor,
                    args,
                    boundary,
                    substitutions,
                    shapes,
                ) {
                    return;
                }
                for (index, arg) in args.iter().enumerate() {
                    let nested = boundary.nested(BoundaryStep::App(
                        index.try_into().expect("type application index fits u32"),
                    ));
                    self.realize_boundary_use(
                        site,
                        plan,
                        execution,
                        *arg,
                        &nested,
                        substitutions,
                        shapes,
                    );
                }
            }
            FacadeUse::Nominal { name, .. } => {
                self.register_transparent_nominal(site, name, &[], boundary, substitutions, shapes);
            }
            FacadeUse::Product { shell, args, .. } | FacadeUse::Sum { shell, args, .. } => {
                let keys = shell
                    .ordered_keys()
                    .iter()
                    .map(structural_key)
                    .collect::<Vec<_>>();
                let mut slots = Vec::with_capacity(args.len());
                for (index, arg) in args.iter().enumerate() {
                    let nested = boundary.nested(BoundaryStep::Slot(
                        index.try_into().expect("structural slot index fits u32"),
                    ));
                    let ty = self.realize_boundary_use(
                        site,
                        plan,
                        execution,
                        *arg,
                        &nested,
                        substitutions,
                        shapes,
                    );
                    slots.push(HaskellFacadeSlot {
                        boundary: nested,
                        ty,
                    });
                }
                claim_same(
                    &mut self.structural_occurrences,
                    boundary.clone(),
                    HaskellStructuralOccurrence {
                        kind: shell.kind(),
                        slots,
                        keys,
                    },
                );
            }
            FacadeUse::Function {
                slots,
                shell,
                result,
                ..
            } => {
                if let Some(execution) = execution {
                    let BoundaryFacadeExecutionUse::Function(layout) = execution.use_at(use_id)
                    else {
                        unreachable!("a live semantic Function owns one paired layout")
                    };
                    claim_same(&mut self.function_layouts, boundary.clone(), layout.clone());
                }
                let mut domain_slots = Vec::with_capacity(slots.len());
                for (index, slot) in slots.iter().enumerate() {
                    let nested = boundary.nested(BoundaryStep::CallbackArg(
                        index.try_into().expect("callback argument index fits u32"),
                    ));
                    let ty = self.realize_boundary_use(
                        site,
                        plan,
                        execution,
                        *slot,
                        &nested,
                        substitutions,
                        shapes,
                    );
                    domain_slots.push(HaskellFacadeSlot {
                        boundary: nested,
                        ty,
                    });
                }
                if let Some(shell) = shell {
                    let domain = boundary.nested(BoundaryStep::CallbackDomain);
                    let keys = shell.ordered_keys().iter().map(structural_key).collect();
                    let ty = crate::ast::build_product_right_fold(
                        domain_slots.iter().map(|slot| slot.ty.clone()).collect(),
                        domain_slots
                            .first()
                            .expect("product domain has slots")
                            .ty
                            .span(),
                    );
                    claim_same(&mut self.boundary_types, domain.clone(), ty);
                    claim_same(
                        &mut self.structural_occurrences,
                        domain,
                        HaskellStructuralOccurrence {
                            kind: FacadeKind::Product,
                            slots: domain_slots,
                            keys,
                        },
                    );
                }
                let nested = boundary.nested(BoundaryStep::CallbackRet);
                self.realize_boundary_use(
                    site,
                    plan,
                    execution,
                    *result,
                    &nested,
                    substitutions,
                    shapes,
                );
            }
            FacadeUse::Forall { binder, result, .. } => {
                let mut nested_substitutions = substitutions.clone();
                let binder = plan.binder(*binder);
                nested_substitutions.insert(
                    match plan.use_at(use_id) {
                        FacadeUse::Forall { binder, .. } => *binder,
                        _ => unreachable!(),
                    },
                    Type::synth_path(vec![binder.name.clone()], Vec::new(), binder.span),
                );
                // A `forall` is an application stage at the same boundary,
                // not a second boundary value. Keep the outer polymorphic
                // type as the identity's sole claimed type while registering
                // the result's nested callable and structural uses.
                self.register_nested_uses(
                    site,
                    plan,
                    execution,
                    *result,
                    boundary,
                    &nested_substitutions,
                    shapes,
                );
            }
            FacadeUse::Unit { .. } | FacadeUse::Bottom { .. } | FacadeUse::Bound { .. } => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn register_transparent_application(
        &mut self,
        site: BoundaryDependencies<'_>,
        plan: &BoundaryFacadePlan,
        _execution: Option<&BoundaryFacadeExecutionPlan>,
        constructor: FacadeUseId,
        args: &[FacadeUseId],
        boundary: &BoundaryId,
        substitutions: &BTreeMap<FacadeBinderId, Type<Routed>>,
        shapes: &HaskellShapes<'_>,
    ) -> bool {
        let FacadeUse::Nominal { name, .. } = plan.use_at(constructor) else {
            return false;
        };
        let rendered_args = args
            .iter()
            .map(|arg| Self::materialize_use(site.nominals, plan, *arg, substitutions, shapes))
            .collect::<Vec<_>>();
        self.register_transparent_nominal(
            site,
            name,
            &rendered_args,
            boundary,
            substitutions,
            shapes,
        )
    }

    fn register_transparent_nominal(
        &mut self,
        site: BoundaryDependencies<'_>,
        name: &QualifiedTypeName,
        arguments: &[Type<Routed>],
        boundary: &BoundaryId,
        _substitutions: &BTreeMap<FacadeBinderId, Type<Routed>>,
        shapes: &HaskellShapes<'_>,
    ) -> bool {
        if shapes
            .newtype_has_nominal_boundary_carrier(&name.module_segments().join("/"), name.name())
        {
            return false;
        }
        let Some(BoundaryNominalDeclaration::Newtype {
            transparent_payload: Some(payload),
            ..
        }) = site.nominals.declaration(name)
        else {
            return false;
        };
        let Some(execution) = site.payloads.get(name) else {
            return false;
        };
        let substitutions = payload_substitutions(payload, arguments);
        self.realize_boundary_use(
            site,
            payload.facade(),
            Some(execution),
            payload.payload_root(),
            boundary,
            &substitutions,
            shapes,
        );
        true
    }

    pub(super) fn materialize_use(
        nominals: &BoundaryNominalDependencies,
        plan: &BoundaryFacadePlan,
        use_id: FacadeUseId,
        substitutions: &BTreeMap<FacadeBinderId, Type<Routed>>,
        shapes: &HaskellShapes<'_>,
    ) -> Type<Routed> {
        match plan.use_at(use_id) {
            FacadeUse::Unit { span } => Type::Unit {
                meta: Meta::new(*span),
            },
            FacadeUse::Bottom { span } => Type::Bottom {
                meta: Meta::new(*span),
            },
            FacadeUse::Bound { binder, span } => {
                substitutions.get(binder).cloned().unwrap_or_else(|| {
                    Type::synth_path(vec![plan.binder(*binder).name.clone()], Vec::new(), *span)
                })
            }
            FacadeUse::Nominal { name, span } => {
                if let Some(payload) = transparent_payload(nominals, name, shapes) {
                    let substitutions = payload_substitutions(payload, &[]);
                    return Self::materialize_use(
                        nominals,
                        payload.facade(),
                        payload.payload_root(),
                        &substitutions,
                        shapes,
                    );
                }
                Type::synth_path(
                    name.module_segments()
                        .iter()
                        .cloned()
                        .chain(std::iter::once(name.name().to_owned()))
                        .collect(),
                    Vec::new(),
                    *span,
                )
            }
            FacadeUse::Apply {
                constructor,
                args,
                span: _,
            } => {
                let rendered_args = args
                    .iter()
                    .map(|arg| Self::materialize_use(nominals, plan, *arg, substitutions, shapes))
                    .collect::<Vec<_>>();
                if let FacadeUse::Nominal { name, .. } = plan.use_at(*constructor)
                    && let Some(payload) = transparent_payload(nominals, name, shapes)
                {
                    let substitutions = payload_substitutions(payload, &rendered_args);
                    return Self::materialize_use(
                        nominals,
                        payload.facade(),
                        payload.payload_root(),
                        &substitutions,
                        shapes,
                    );
                }
                let mut head =
                    Self::materialize_use(nominals, plan, *constructor, substitutions, shapes);
                let Type::Path {
                    args: head_args, ..
                } = &mut head
                else {
                    unreachable!("a prepared Haskell type application has a path head")
                };
                head_args.extend(rendered_args);
                head
            }
            FacadeUse::Product { args, span, .. } => Type::right_fold_args(
                args.iter()
                    .map(|arg| Self::materialize_use(nominals, plan, *arg, substitutions, shapes))
                    .collect(),
                *span,
            ),
            FacadeUse::Sum { args, span, .. } => right_fold_sum(
                args.iter()
                    .map(|arg| Self::materialize_use(nominals, plan, *arg, substitutions, shapes))
                    .collect(),
                *span,
            ),
            FacadeUse::Function {
                slots,
                result,
                caps,
                span,
                ..
            } => Type::Function {
                param: Box::new(Type::right_fold_args(
                    slots
                        .iter()
                        .map(|slot| {
                            Self::materialize_use(nominals, plan, *slot, substitutions, shapes)
                        })
                        .collect(),
                    *span,
                )),
                ret: Box::new(Self::materialize_use(
                    nominals,
                    plan,
                    *result,
                    substitutions,
                    shapes,
                )),
                meta: Meta::new(*span),
                abi_arity: slots.len(),
                caps: caps.clone(),
            },
            FacadeUse::Forall {
                binder,
                result,
                span,
            } => {
                let binder_meta = plan.binder(*binder);
                let param = TypeParam {
                    presentation: Default::default(),
                    name: binder_meta.name.clone(),
                    span: binder_meta.span,
                    kind: Some(Box::new(binder_meta.kind.clone())),
                };
                let mut nested = substitutions.clone();
                nested.insert(
                    *binder,
                    Type::synth_path(vec![param.name.clone()], Vec::new(), param.span),
                );
                Type::Forall {
                    param,
                    body: Box::new(Self::materialize_use(
                        nominals, plan, *result, &nested, shapes,
                    )),
                    meta: Meta::new(*span),
                }
            }
        }
    }
}

pub(super) fn row_boundary(name: &QualifiedTypeName) -> BoundaryId {
    BoundaryId {
        owner: super::naming::BoundaryOwner::Alias(super::naming::ModuleItemId::new(
            &name.module_segments().join("/"),
            name.name(),
        )),
        root: BoundaryRoot::Ret,
        tail: Vec::new(),
    }
}

fn transparent_payload<'a>(
    nominals: &'a BoundaryNominalDependencies,
    name: &QualifiedTypeName,
    shapes: &HaskellShapes<'_>,
) -> Option<&'a BoundaryNewtypePayloadPlan> {
    if shapes.newtype_has_nominal_boundary_carrier(&name.module_segments().join("/"), name.name()) {
        return None;
    }
    match nominals.declaration(name) {
        Some(BoundaryNominalDeclaration::Newtype {
            transparent_payload: Some(payload),
            ..
        }) => Some(payload),
        _ => None,
    }
}

fn payload_substitutions(
    payload: &BoundaryNewtypePayloadPlan,
    arguments: &[Type<Routed>],
) -> BTreeMap<FacadeBinderId, Type<Routed>> {
    assert!(
        arguments.len() <= payload.declaration_binders().len(),
        "a transparent Haskell nominal has no more arguments than declaration binders"
    );
    payload
        .declaration_binders()
        .iter()
        .copied()
        .zip(arguments.iter().cloned())
        .collect()
}

fn boundary_for(site: &BoundaryFacadeSiteId, root: BoundaryRoot) -> BoundaryId {
    let module = site.module_segments().join("/");
    match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name } => BoundaryId::env(&module, name, root),
        BoundaryFacadeSiteOwner::ExportedFunction { name } => {
            BoundaryId::exp(ItemId::item(&module, name), root)
        }
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
        | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
            BoundaryId::exp(ItemId::newtype_member(&module, newtype, member), root)
        }
    }
}

fn module_segments(module: &str) -> Vec<String> {
    module.split('/').map(str::to_owned).collect()
}

fn structural_key(key: &SemanticKey) -> StructuralKey {
    match key {
        SemanticKey::Bare { name } => StructuralKey::BareNewtype(name.clone()),
        SemanticKey::Qualified {
            module_segments,
            name,
        } => StructuralKey::QualifiedNewtype {
            module: ModuleId::from_path(&module_segments.join("/")),
            newtype: name.clone(),
        },
        SemanticKey::Positional { index } => StructuralKey::Positional(
            (*index)
                .try_into()
                .expect("a shared facade key index fits Haskell's u32 ABI codec"),
        ),
    }
}

fn right_fold_sum(mut slots: Vec<Type<Routed>>, span: crate::span::Span) -> Type<Routed> {
    assert!(!slots.is_empty(), "a prepared sum has at least one arm");
    if slots.len() == 1 {
        return slots.pop().expect("one sum arm");
    }
    let mut acc = slots.pop().expect("a nonempty sum has a final arm");
    while let Some(left) = slots.pop() {
        acc = Type::Sum {
            left: Box::new(left),
            right: Box::new(acc),
            meta: Meta::new(span),
        };
    }
    acc
}

fn claim_same<K, V>(map: &mut BTreeMap<K, V>, key: K, value: V)
where
    K: Ord + std::fmt::Debug,
    V: Eq + std::fmt::Debug,
{
    match map.entry(key) {
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(value);
        }
        std::collections::btree_map::Entry::Occupied(entry) => {
            assert_eq!(
                entry.get(),
                &value,
                "one Haskell facade identity rendered inconsistently"
            );
        }
    }
}
