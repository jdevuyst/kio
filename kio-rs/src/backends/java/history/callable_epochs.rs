//! Public callback and method argument types in one validated Java signature generation.
use super::super::naming::ArgumentClasses;
use crate::ast::{HostFn, HostFnParam, Newtype, SigItem, Surface, Type, TypeRecMember};
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteId, BoundaryFacadeSiteOwner as Owner, QualifiedTypeName,
    checked_epoch_alias_nominals, checked_epoch_callable_presentation,
    checked_epoch_named_row_aliases, checked_epoch_semantic_nominals, plan_checked_epoch_alias,
};
use crate::backends::java::callbacks::Inventory;
use crate::backends::name_candidates::host_labels;
use crate::backends::value_plan::{ValuePlan, ValueUse};
use crate::pass::resolve::declaration_by_id;
use crate::sig::{ContractKind, ContractSide, SignatureEpoch};
use std::collections::BTreeMap;

/// Only explicit type stages or existential openings can contribute a callback.
/// This prefilter includes dependencies and never selects the published occurrence.
pub(super) fn callbacks_possible(item: &SigItem<Surface>) -> bool {
    fn contains_stage(ty: &Type<Surface>) -> bool {
        match ty {
            Type::Forall { .. } => true,
            Type::Function { param, ret, .. } => contains_stage(param) || contains_stage(ret),
            Type::Product { left, right, .. } | Type::Sum { left, right, .. } => {
                contains_stage(left) || contains_stage(right)
            }
            Type::Path { args, .. } => args.iter().any(contains_stage),
            Type::Unit { .. } | Type::Bottom { .. } | Type::Infer { .. } => false,
            Type::Goal { ext, .. } => match *ext {},
        }
    }
    fn function(f: &HostFn<Surface>) -> bool {
        contains_stage(&f.ret)
            || f.params.iter().any(|p| match p {
                HostFnParam::Type(_) => false,
                HostFnParam::Value(v) => contains_stage(&v.ty),
            })
    }
    fn nominal(n: &Newtype<Surface>) -> bool {
        !n.existential_params.is_empty() || contains_stage(&n.payload)
    }
    match item {
        SigItem::HostFn(f) => function(f),
        SigItem::ExportFn(f) => function(&f.function),
        SigItem::Newtype(n) => nominal(n),
        SigItem::TypeAlias(a) => contains_stage(&a.body),
        SigItem::TypeRecGroup(g) => g.members.iter().any(|m| match m {
            TypeRecMember::Newtype(n) => nominal(n),
            TypeRecMember::TypeAlias(a) => contains_stage(&a.body),
            TypeRecMember::Labels(..) => true,
        }),
        SigItem::HostType(_) => false,
    }
}

/// Unit parameters can disappear in the checked presentation. The
/// written parameter count is only an upper bound for the prefilter.
pub(super) fn arguments_possible(item: &SigItem<Surface>) -> bool {
    let function = match item {
        SigItem::HostFn(f) => f,
        SigItem::ExportFn(f) => &f.function,
        _ => return false,
    };
    function
        .params
        .iter()
        .filter(|p| matches!(p, HostFnParam::Value(_)))
        .count()
        > super::super::skin::JAVA_INSTANCE_REFERENCE_SLOT_LIMIT
}

#[derive(Default)]
pub(super) struct CallableEpoch {
    pub(super) callbacks: Inventory,
    pub(super) arguments: ArgumentClasses,
    pub(super) reintroduced_arguments: Vec<String>,
}

pub(super) fn collect(
    epoch: SignatureEpoch<'_>,
    previous: &mut BTreeMap<String, String>,
) -> Result<CallableEpoch, String> {
    let mut arguments = ArgumentClasses::default();
    let mut reintroduced_arguments = Vec::new();
    let mut kept = Inventory::default();
    let mut reintroduced = Inventory::default();
    if let Some(package) = epoch.package {
        let nominals = checked_epoch_semantic_nominals(epoch, package);
        let aliases = epoch
            .live()
            .filter(|(_, d)| {
                d.side == ContractSide::Export && matches!(d.kind, ContractKind::Alias { .. })
            })
            .map(|(name, _)| name.clone())
            .collect();
        let rows = checked_epoch_named_row_aliases(epoch, &aliases);
        for (name, entry) in epoch.live() {
            if matches!(entry.kind, ContractKind::HostType { .. })
                || matches!(entry.kind, ContractKind::Alias { .. }) && !rows.contains(name)
            {
                continue;
            }
            let module = package
                .module(&name.module_path)
                .expect("checked source module");
            let id = module
                .scope
                .lookup(&name.leaf)
                .expect("checked public declaration");
            let decl = declaration_by_id(&module.module, id).expect("checked public declaration");
            let parts = name
                .module_path
                .split('/')
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let callbacks = if epoch.reintroduced().contains(name) {
                &mut reintroduced
            } else {
                &mut kept
            };
            let mut visit = |owner, labels: Vec<Option<&str>>| {
                let site = BoundaryFacadeSiteId::new(parts.clone(), owner)
                    .expect("checked public callable");
                let checked = checked_epoch_callable_presentation(package, &site, &nominals)?;
                if let Some(key) = arguments.observe(&site, checked.presentation.head_stages())
                    && epoch.reintroduced().contains(name)
                {
                    reintroduced_arguments.push(key);
                }
                callbacks.site(
                    &site,
                    &checked.plan,
                    &checked.presentation,
                    &checked.nominals,
                    &labels,
                )
            };
            match (&entry.kind, entry.side) {
                (ContractKind::Fn { .. }, ContractSide::Env) => {
                    visit(
                        Owner::HostFunction {
                            name: name.leaf.clone(),
                        },
                        host_labels(decl.host_fn().expect("checked host function")),
                    )?;
                }
                (ContractKind::Fn { .. }, ContractSide::Export) => {
                    visit(
                        Owner::ExportedFunction {
                            name: name.leaf.clone(),
                        },
                        decl.fn_def()
                            .expect("checked exported function")
                            .sig
                            .value_param_names()
                            .map(Some)
                            .collect(),
                    )?;
                }
                (ContractKind::Newtype { .. }, ContractSide::Export) => {
                    let n = decl.newtype().expect("checked source newtype");
                    if n.constructor.vis.is_exported() {
                        visit(
                            Owner::NewtypeConstructor {
                                newtype: n.name.clone(),
                                member: n.constructor.name.clone(),
                            },
                            vec![],
                        )?;
                    }
                    if n.projector.vis.is_exported() {
                        visit(
                            Owner::NewtypeProjector {
                                newtype: n.name.clone(),
                                member: n.projector.name.clone(),
                            },
                            vec![],
                        )?;
                    }
                }
                (ContractKind::Alias { .. }, ContractSide::Export) => {
                    let alias = decl.type_alias().expect("checked source row");
                    let plan = plan_checked_epoch_alias(package, module, alias, &nominals)
                        .map_err(|e| e.to_string())?;
                    let values = ValuePlan::from_facade(&plan);
                    if values
                        .uses()
                        .iter()
                        .any(|v| matches!(v, ValueUse::Forall { .. }))
                    {
                        let deps = checked_epoch_alias_nominals(package, &plan, &nominals)
                            .map_err(|e| e.to_string())?;
                        let row =
                            QualifiedTypeName::new(parts, &name.leaf).expect("checked source row");
                        callbacks.row(&row, &values, &deps)?;
                    }
                }
                _ => {}
            }
        }
    }
    if epoch.retired().next().is_some() {
        let catalog = epoch.retained_catalog().map_err(ToString::to_string)?;
        for site in &catalog.sites {
            let presentation = site.metadata.presentation();
            arguments.observe(&site.site, presentation.head_stages());
            kept.site(
                &site.site,
                &site.plan,
                presentation,
                &site.nominals,
                &presentation.helper_parameter_labels(),
            )?;
            for (name, decl) in site.nominals.declarations() {
                if catalog.retained_public_newtypes.contains_key(name)
                    && let Some(payload) = decl.public_structural_payload()
                {
                    let values = payload.value_plan();
                    kept.payload(
                        name,
                        values,
                        values.source(payload.payload_root()),
                        &site.nominals,
                    )?;
                }
            }
        }
    }
    if !reintroduced.is_empty() {
        // A second live or retained occurrence keeps the shared interface alive
        // across another declaration's explicit withdrawal and return.
        let continued = kept.identities().collect::<std::collections::BTreeSet<_>>();
        for id in reintroduced
            .identities()
            .filter(|id| !continued.contains(*id))
        {
            previous.remove(id);
        }
        kept.extend(reintroduced);
    }
    Ok(CallableEpoch {
        callbacks: kept,
        arguments,
        reintroduced_arguments,
    })
}
