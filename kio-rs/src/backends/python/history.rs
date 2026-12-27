//! Allocation of Python return paths, host selectors and module-level types across sealed interfaces.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{Phase, SignatureFile, Surface};
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteId, BoundaryFacadeSiteOwner as Owner, FacadeUse, QualifiedTypeName,
    checked_epoch_semantic_nominals, plan_checked_epoch_alias, plan_checked_epoch_export,
    plan_checked_epoch_host, plan_checked_epoch_member, project_checked_epoch_callable_aliases,
};
use crate::backends::public_names::{PublicNameDelta, PublicNameHistory};
use crate::backends::return_names::ReturnNameHistory;
use crate::backends::value_plan::ValuePlan;
use crate::pass::resolve::{ExportContractPhase, Package};
use crate::sig::{ContractKind, ContractSide, QualifiedName, SignatureEpoch};

use super::stub::{
    callable_stage_views, callback_name_component, callback_site_name, declaration_claim,
    source_nested_stage_views, source_stage_id, stage_alias_claims,
};

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
enum Candidate {
    Alias(QualifiedName),
    Declaration(QualifiedName),
    Site(QualifiedName, BoundaryFacadeSiteId),
}

pub(crate) struct PythonNameHistory {
    exports: ReturnNameHistory,
    hosts: ReturnNameHistory,
    stages: StageNameHistory,
}

impl PythonNameHistory {
    pub(crate) fn new<P>(package: &Package<P>, file: &SignatureFile<Surface>) -> Self
    where
        P: ExportContractPhase + Phase<FnPurity = crate::ast::Purity> + Clone,
    {
        Self {
            exports: ReturnNameHistory::with_row_aliases(
                package,
                file,
                super::RETURN_NAME_POLICY,
                crate::backends::boundary_facade::checked_epoch_named_row_aliases,
            ),
            hosts: ReturnNameHistory::host(
                package,
                file,
                super::RETURN_NAME_POLICY,
                super::role_adapter_claims,
            ),
            stages: StageNameHistory::new(package, file),
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: SignatureEpoch<'_>) {
        self.exports.observe(generation, epoch);
        self.hosts.observe(generation, epoch);
        self.stages.observe(generation, epoch);
    }

    pub(crate) fn finish(self) -> Result<(Vec<PublicNameDelta>, Vec<PublicNameDelta>), String> {
        let mut epochs = BTreeMap::new();
        for delta in self
            .exports
            .finish()
            .into_iter()
            .chain(self.stages.finish()?)
        {
            let epoch = epochs
                .entry(delta.generation)
                .or_insert_with(|| PublicNameDelta {
                    generation: delta.generation,
                    removed: Vec::new(),
                    added: Vec::new(),
                });
            epoch.removed.extend(delta.removed);
            epoch.added.extend(delta.added);
        }
        Ok((epochs.into_values().collect(), self.hosts.finish()))
    }
}

struct StageNameHistory {
    candidates: BTreeSet<Candidate>,
    history: PublicNameHistory,
    error: Option<String>,
}

impl StageNameHistory {
    fn new<P: Phase>(package: &Package<P>, file: &SignatureFile<Surface>) -> Self {
        let mut candidates = BTreeSet::new();
        let mut helper_labels = crate::backends::name_candidates::HelperLabels::default();
        let mut stems = BTreeMap::<String, BTreeSet<Candidate>>::new();
        let mut host_types = BTreeSet::new();
        let mut nominals = BTreeSet::new();
        crate::backends::name_candidates::visit_with_declarations(
            package,
            file,
            |owner, leaf, site, labels, groups| {
                let declaration = QualifiedName::new(owner, leaf);
                if let Some(site) = site {
                    let stem = callback_site_name(&site);
                    let renamed = helper_labels.changed(&site, labels, groups);
                    let candidate = Candidate::Site(declaration, site);
                    if renamed {
                        candidates.insert(candidate.clone());
                    }
                    stems
                        .entry(format!("{stem}Result"))
                        .or_default()
                        .insert(candidate.clone());
                    stems
                        .entry(format!("{stem}Argument"))
                        .or_default()
                        .insert(candidate.clone());
                    for label in labels {
                        if let Some(label) =
                            crate::backends::boundary_facade::helper_parameter_label(*label)
                        {
                            stems
                                .entry(format!("{stem}{}", callback_name_component(label)))
                                .or_default()
                                .insert(candidate.clone());
                        }
                    }
                } else {
                    for stem in [
                        callback_name_component(leaf),
                        declaration_claim("Alias", owner, leaf).preferred,
                        declaration_claim("RowFields", owner, leaf).preferred,
                        declaration_claim("RowInput", owner, leaf).preferred,
                    ] {
                        stems
                            .entry(stem)
                            .or_default()
                            .insert(Candidate::Alias(declaration.clone()));
                    }
                }
            },
            |owner, leaf, parameterized| {
                if parameterized {
                    host_types.insert(QualifiedName::new(owner, leaf));
                }
            },
            |owner, leaf| {
                nominals.insert(QualifiedName::new(owner, leaf));
            },
        );
        for (name, roles) in host_types
            .into_iter()
            .map(|name| (name, &["Host", "HostStorage", "HostMk"][..]))
            .chain(
                nominals
                    .into_iter()
                    .map(|name| (name, &["Newtype", "NewtypeMk"][..])),
            )
        {
            for role in roles {
                let claim = declaration_claim(role, &name.module_path, &name.leaf);
                stems
                    .entry(claim.preferred)
                    .or_default()
                    .insert(Candidate::Declaration(name.clone()));
            }
        }
        for (stem, owners) in &stems {
            for (_, matching) in stems
                .range(stem.clone()..)
                .take_while(|(other, _)| other.starts_with(stem))
            {
                if owners != matching || owners.len() > 1 {
                    candidates.extend(owners.iter().chain(matching).cloned());
                }
            }
        }
        Self {
            candidates,
            history: PublicNameHistory::default(),
            error: None,
        }
    }

    fn observe(&mut self, generation: u32, epoch: SignatureEpoch<'_>) {
        if self.error.is_some() || self.candidates.is_empty() {
            return;
        }
        if let Err(error) = self.record(generation, epoch) {
            self.error = Some(error);
        }
    }

    fn record(&mut self, generation: u32, epoch: SignatureEpoch<'_>) -> Result<(), String> {
        let package = epoch.package;
        let semantic_nominals = checked_epoch_semantic_nominals(epoch, package);
        let lookup = |name: &QualifiedName| {
            let module = package.module(&name.module_path)?;
            let id = module.scope.lookup(&name.leaf)?;
            Some((
                module,
                crate::pass::resolve::declaration_by_id(&module.module, id)?,
            ))
        };
        let alias_plan = |name: &QualifiedName| {
            if !epoch.get(name).is_some_and(|entry| {
                entry.side == ContractSide::Export
                    && matches!(entry.kind, ContractKind::Alias { .. })
            }) {
                return Ok(None);
            }
            let (module, item) = lookup(name).expect("checked alias declaration is present");
            let alias = item
                .type_alias()
                .expect("checked alias matches its declaration");
            plan_checked_epoch_alias(package, module, alias, &semantic_nominals)
                .map(|plan| {
                    let bare = match plan.use_at(plan.root()) {
                        FacadeUse::Bound { .. } => true,
                        FacadeUse::Nominal { name, .. } => epoch.get(&QualifiedName::new(name.module_segments().join("/"),name.name())).is_some_and(|entry| matches!(&entry.kind, ContractKind::HostType { param_kinds, .. } if param_kinds.is_empty())),
                        _ => false,
                    };
                    (!bare).then_some(plan)
                })
                .map_err(|error| error.to_string())
        };
        let mut claims = BTreeMap::new();
        let mut renewed = BTreeSet::new();
        let alias_visibility = std::cell::RefCell::new(BTreeMap::new());
        let alias_error = std::cell::RefCell::new(None);
        let visible = |name: &QualifiedTypeName| {
            let name = QualifiedName::new(name.module_segments().join("/"), name.name());
            *alias_visibility
                .borrow_mut()
                .entry(name.clone())
                .or_insert_with(|| match alias_plan(&name) {
                    Ok(plan) => plan.is_some(),
                    Err(error) => {
                        alias_error.replace(Some(error));
                        false
                    }
                })
        };
        for candidate in &self.candidates {
            let (name, additions) = match candidate {
                Candidate::Declaration(name) => {
                    let Some(entry) = epoch.get(name) else {
                        continue;
                    };
                    let roles = match &entry.kind {
                        ContractKind::HostType { param_kinds, .. } if !param_kinds.is_empty() => {
                            &["Host", "HostStorage", "HostMk"][..]
                        }
                        ContractKind::Newtype { param_kinds, .. } if param_kinds.is_empty() => {
                            &["Newtype"][..]
                        }
                        ContractKind::Newtype { .. } => &["Newtype", "NewtypeMk"][..],
                        _ => continue,
                    };
                    (
                        name,
                        roles
                            .iter()
                            .map(|r| declaration_claim(r, &name.module_path, &name.leaf))
                            .collect(),
                    )
                }
                Candidate::Alias(name) => {
                    let Some(plan) = alias_plan(name)? else {
                        continue;
                    };
                    let id = source_stage_id(&name.module_path, &name.leaf);
                    let is_stage = matches!(plan.use_at(plan.root()), FacadeUse::Forall { .. });
                    let preferred = if is_stage {
                        callback_name_component(&name.leaf)
                    } else {
                        declaration_claim("Alias", &name.module_path, &name.leaf).preferred
                    };
                    let mut claims = vec![stage_alias_claims(&id, &preferred, true)[0].clone()];
                    if is_stage {
                        claims.push(stage_alias_claims(&id, &preferred, true)[1].clone());
                        for view in source_nested_stage_views(
                            &id,
                            &preferred,
                            &ValuePlan::from_facade(&plan),
                        )
                        .into_values()
                        {
                            claims.extend(stage_alias_claims(&view.id, &view.preferred, false));
                        }
                    }
                    if let FacadeUse::Product { shell, args, .. } = plan.use_at(plan.root())
                        && shell.ordered_keys().iter().any(|key| {
                            !matches!(
                                key,
                                crate::backends::boundary_facade::SemanticKey::Positional { .. }
                            )
                        })
                    {
                        claims.push(declaration_claim(
                            "RowFields",
                            &name.module_path,
                            &name.leaf,
                        ));
                        let asymmetric =
                            args.iter()
                                .filter_map(|&arg| plan.nominal_head(arg))
                                .any(|field| {
                                    let qtn = QualifiedName::new(
                                        field.module_segments().join("/"),
                                        field.name(),
                                    );
                                    let Some((_, item)) = lookup(&qtn) else {
                                        return false;
                                    };
                                    item.newtype().is_some_and(|n| {
                                        n.existential_params.is_empty()
                                            && n.constructor.vis.is_exported()
                                                != n.projector.vis.is_exported()
                                    })
                                });
                        if asymmetric {
                            claims.push(declaration_claim(
                                "RowInput",
                                &name.module_path,
                                &name.leaf,
                            ));
                        }
                    }
                    (name, claims)
                }
                Candidate::Site(name, site) => {
                    let Some(entry) = epoch.get(name) else {
                        continue;
                    };
                    let (_, item) = lookup(name).expect("checked callable declaration is present");
                    let checked = match (site.owner(), entry.side, &entry.kind) {
                        (
                            Owner::HostFunction { .. },
                            ContractSide::Env,
                            ContractKind::Fn { .. },
                        ) => plan_checked_epoch_host(
                            package,
                            item.host_fn().expect("checked host function"),
                            &semantic_nominals,
                        )
                        .map_err(|error| error.to_string())?,
                        (
                            Owner::ExportedFunction { .. },
                            ContractSide::Export,
                            ContractKind::Fn { .. },
                        ) => plan_checked_epoch_export(
                            package,
                            item.fn_def().expect("checked export function"),
                            &semantic_nominals,
                        )
                        .map_err(|error| error.to_string())?,
                        (
                            Owner::NewtypeConstructor { member, .. }
                            | Owner::NewtypeProjector { member, .. },
                            ContractSide::Export,
                            ContractKind::Newtype { .. },
                        ) => {
                            let nominal = item
                                .newtype()
                                .expect("checked nominal matches its declaration");
                            let constructor =
                                matches!(site.owner(), Owner::NewtypeConstructor { .. });
                            let declaration = if constructor {
                                &nominal.constructor
                            } else {
                                &nominal.projector
                            };
                            if !declaration.vis.is_exported() || declaration.name != *member {
                                continue;
                            }
                            plan_checked_epoch_member(
                                package,
                                &name.module_path,
                                nominal,
                                constructor,
                                &semantic_nominals,
                            )?
                        }
                        _ => continue,
                    };
                    let display = project_checked_epoch_callable_aliases(
                        package,
                        site,
                        checked.plan(),
                        visible,
                    );
                    let claims = callable_stage_views(site, checked.plan(), &display)
                        .into_values()
                        .flat_map(|view| {
                            let claims = stage_alias_claims(&view.id, &view.preferred, false);
                            claims.into_iter().take(if view.is_stage { 2 } else { 1 })
                        })
                        .collect();
                    (name, claims)
                }
            };
            for claim in additions {
                if epoch.reintroduced().contains(name) {
                    renewed.insert(claim.id.clone());
                }
                claims.insert(claim.id.clone(), claim);
            }
        }
        if let Some(error) = alias_error.into_inner() {
            return Err(error);
        }
        self.history.record(generation, claims, &renewed);
        Ok(())
    }

    fn finish(self) -> Result<Vec<PublicNameDelta>, String> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.history.finish()),
        }
    }
}
