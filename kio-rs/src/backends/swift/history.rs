//! Collision-directed history for Swift host-owner names.
//!
//! Selected families use the checked retained catalog so names follow the
//! same live, compatible-retained, and suppressed surfaces as emission.
use std::collections::{BTreeMap, BTreeSet};

use super::emit::{
    SwiftClaimOwner, swift_export_alias_claim, swift_export_callable_claim,
    swift_export_selector_claims, swift_host_carrier_claim, swift_host_claim, swift_host_claims,
    swift_nominal_constructor_claim, swift_stage_companion_claims,
};
use super::rows::{ProductRows, is_source_alias_root};
use crate::ast::{HostFnParam, Prime, SigItem, SignatureFile, Surface, Type, TypeParam};
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteId, BoundaryFacadeSiteOwner, BoundaryHostBindingOrigin, FacadeUse,
    QualifiedTypeName, plan_checked_epoch_alias, plan_checked_epoch_export,
    plan_checked_epoch_host, plan_checked_epoch_member, project_checked_epoch_callable_aliases,
    project_checked_epoch_declared_aliases,
};
use crate::backends::public_names::{
    FacadeSelector, PublicNameClaim, PublicNameDelta, PublicNameHistory, group_name_deltas,
    host_name_core,
};
use crate::backends::return_names::{
    ProjectedClaims, ReturnNameHistory, ReturnNamePolicy, ReturnNameRole, SourceDeclaration,
};
use crate::pass::resolve::{Package, bridged_module_paths, for_each_item_declaration};
use crate::sig::{ContractKind, ContractSide, QualifiedName, SignatureEpoch};

fn path(path: &crate::ast::ModulePath) -> String {
    path.segments
        .iter()
        .map(|segment| segment.name.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn add_sig_item(
    inventory: &mut BTreeMap<String, SwiftClaimOwner>,
    owner: &str,
    item: &SigItem<Surface>,
) {
    match item {
        SigItem::HostFn(f) => {
            inventory
                .entry(owner.to_owned())
                .or_default()
                .functions
                .insert(f.name.clone());
        }
        SigItem::HostType(t) if t.type_params.is_empty() => {
            inventory
                .entry(owner.to_owned())
                .or_default()
                .types
                .insert(t.name.clone());
        }
        _ => {}
    }
}

fn direct_name(item: &SigItem<Surface>) -> Option<&str> {
    match item {
        SigItem::HostFn(f) => Some(&f.name),
        SigItem::HostType(t) => Some(&t.name),
        _ => None,
    }
}

fn export_projection(owner: &str, declaration: SourceDeclaration<'_>) -> ProjectedClaims {
    let mut claims = BTreeMap::new();
    let mut direct = BTreeSet::new();
    if let SourceDeclaration::Function { leaf } = declaration {
        let mut path = Vec::new();
        for segment in owner.split('/') {
            path.push(FacadeSelector::Module(segment.to_owned()));
            let [_, claim] = swift_export_selector_claims(&path);
            claims.insert(claim.id.clone(), claim);
        }
        let claim = swift_export_callable_claim(&path, leaf);
        direct.insert(claim.id.clone());
        claims.insert(claim.id.clone(), claim);
    }
    ProjectedClaims { claims, direct }
}

fn preferred(_role: ReturnNameRole, source: &str) -> String {
    host_name_core(source)
}
fn family(name: &str) -> String {
    name.trim_end_matches('_').to_owned()
}
fn key(name: &str) -> String {
    name.to_owned()
}
fn fallback(name: &str, index: usize) -> Option<String> {
    Some(format!("{name}{}", "_".repeat(index + 1)))
}
fn reserved() -> BTreeMap<String, BTreeSet<String>> {
    BTreeMap::new()
}
const EXPORT_POLICY: ReturnNamePolicy = ReturnNamePolicy {
    preferred,
    family,
    key,
    fallback,
    reserved,
};

fn row_candidate<P: crate::ast::Phase>(
    ty: &Type<P>,
    aliases: &BTreeSet<QualifiedTypeName>,
) -> bool {
    match ty {
        Type::Product { .. } => true,
        Type::Path { segments, args, .. } => {
            (segments.len() > 1
                && aliases.contains(
                    &QualifiedTypeName::new(
                        segments[..segments.len() - 1]
                            .iter()
                            .map(|segment| segment.name.clone())
                            .collect(),
                        &segments[segments.len() - 1].name,
                    )
                    .expect("a checked path is qualified"),
                ))
                || args.iter().any(|arg| row_candidate(arg, aliases))
        }
        Type::Sum { .. } => true,
        Type::Function { param, ret, .. } => {
            row_candidate(param, aliases) || row_candidate(ret, aliases)
        }
        Type::Forall { .. } => true,
        _ => false,
    }
}

fn module_type_claims(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    owner: &str,
) -> Vec<FacadeSelector> {
    let mut path = Vec::new();
    for segment in owner.split('/') {
        path.push(FacadeSelector::Module(segment.to_owned()));
        let [claim, _] = swift_export_selector_claims(&path);
        claims.insert(claim.id.clone(), claim);
    }
    path
}

fn checked_row_claims(
    epoch: SignatureEpoch<'_>,
    named_rows: &mut BTreeSet<QualifiedTypeName>,
) -> Result<(BTreeMap<String, PublicNameClaim>, BTreeSet<String>), String> {
    let mut claims = BTreeMap::new();
    let mut renewed = BTreeSet::new();
    fn constructor(
        claims: &mut BTreeMap<String, PublicNameClaim>,
        renewed: &mut BTreeSet<String>,
        path: &[FacadeSelector],
        leaf: &str,
        reintroduced: bool,
    ) {
        let claim = swift_nominal_constructor_claim(path, leaf);
        if reintroduced {
            renewed.insert(claim.id.clone());
        }
        claims.insert(claim.id.clone(), claim);
    }
    let mut semantic_nominals = BTreeSet::new();
    for (name, entry) in epoch
        .live()
        .filter(|(_, entry)| entry.side == ContractSide::Export)
    {
        match entry.kind {
            ContractKind::Fn { .. } => {
                module_type_claims(&mut claims, &name.module_path);
            }
            ContractKind::Newtype {
                ref param_kinds, ..
            } => {
                let mut path = module_type_claims(&mut claims, &name.module_path);
                if !param_kinds.is_empty() {
                    constructor(
                        &mut claims,
                        &mut renewed,
                        &path,
                        &name.leaf,
                        epoch.reintroduced().contains(name),
                    );
                }
                path.push(FacadeSelector::Type(name.leaf.clone()));
                let [claim, _] = swift_export_selector_claims(&path);
                if epoch.reintroduced().contains(name) {
                    renewed.insert(claim.id.clone());
                }
                claims.insert(claim.id.clone(), claim);
                semantic_nominals.insert(
                    QualifiedTypeName::new(
                        name.module_path.split('/').map(str::to_owned).collect(),
                        &name.leaf,
                    )
                    .expect("a sealed newtype has a qualified identity"),
                );
            }
            _ => {}
        }
    }
    for (name, entry) in epoch.live() {
        if entry.side == ContractSide::Env
            && matches!(&entry.kind, ContractKind::HostType { param_kinds, .. } if !param_kinds.is_empty())
        {
            let path = module_type_claims(&mut claims, &name.module_path);
            constructor(
                &mut claims,
                &mut renewed,
                &path,
                &name.leaf,
                epoch.reintroduced().contains(name),
            );
            let claim = swift_host_carrier_claim(&path, &name.leaf);
            if epoch.reintroduced().contains(name) {
                renewed.insert(claim.id.clone());
            }
            claims.insert(claim.id.clone(), claim);
        }
    }
    let Some(package) = epoch.package else {
        return Ok((claims, renewed));
    };
    let mut alias_names = BTreeSet::new();
    let mut has_named_alias = false;
    for (owner, module) in package.modules() {
        for item in &module.module.items {
            for_each_item_declaration(item, |decl| {
                if let Some(alias) = decl.type_alias() {
                    has_named_alias |= matches!(alias.body, Type::Function { .. })
                        || row_candidate(&alias.body, &BTreeSet::new());
                    alias_names.insert(
                        QualifiedTypeName::new(
                            owner.split('/').map(str::to_owned).collect(),
                            &alias.name,
                        )
                        .expect("a checked alias has a qualified identity"),
                    );
                }
            });
        }
    }
    if !has_named_alias {
        alias_names.clear();
    }
    let mut live_stages = Vec::new();
    let mut admitted_aliases = BTreeSet::new();
    let mut live_aliases = Vec::new();
    let mut rows = ProductRows::default();
    let is_nominal = |name: &QualifiedTypeName| semantic_nominals.contains(name);
    for (owner, module) in package.modules() {
        let relevant =
            |ty: &Type<crate::pass::contract::Contract>,
             binders: &std::collections::HashMap<String, crate::ast::Kind>| {
                let qualified =
                    crate::pass::resolve::qualify_contract_type_in_entry(ty, module, binders);
                row_candidate(&qualified, &alias_names)
            };
        for item in &module.module.items {
            let mut result = Ok(());
            for_each_item_declaration(item, |decl| {
                if result.is_err() {
                    return;
                }
                result = (|| -> Result<(), String> {
                    if let Some(alias) = decl.type_alias() {
                        let name = QualifiedName::new(owner, &alias.name);
                        if matches!(epoch.get(&name), Some(entry) if entry.side == ContractSide::Export && matches!(entry.kind, ContractKind::Alias { .. }))
                            && matches!(
                                alias.body,
                                Type::Product { .. }
                                    | Type::Sum { .. }
                                    | Type::Function { .. }
                                    | Type::Forall { .. }
                                    | Type::Path { .. }
                            )
                            && (matches!(alias.body, Type::Function { .. })
                                || relevant(&alias.body, &binder_kinds(alias.type_params.iter())))
                        {
                            let plan = plan_checked_epoch_alias(
                                package,
                                module,
                                alias,
                                &semantic_nominals,
                            )
                            .map_err(|error| error.to_string())?;
                            if is_source_alias_root(plan.use_at(plan.root())) {
                                let qualified = QualifiedTypeName::new(
                                    owner.split('/').map(str::to_owned).collect(),
                                    &alias.name,
                                )
                                .expect("a checked source alias has a qualified identity");
                                named_rows.insert(qualified.clone());
                                admitted_aliases.insert(qualified.clone());
                                let path = module_type_claims(&mut claims, owner);
                                let claim = swift_export_alias_claim(&path, &alias.name);
                                if epoch.reintroduced().contains(&name) {
                                    renewed.insert(claim.id.clone());
                                }
                                claims.insert(claim.id.clone(), claim);
                                if matches!(plan.use_at(plan.root()), FacadeUse::Forall { .. }) {
                                    for claim in swift_stage_companion_claims(&path, &alias.name) {
                                        if epoch.reintroduced().contains(&name) {
                                            renewed.insert(claim.id.clone());
                                        }
                                        claims.insert(claim.id.clone(), claim);
                                    }
                                }
                                rows.include_plan(&plan, &BTreeSet::new(), is_nominal);
                                live_aliases.push((
                                    qualified,
                                    module,
                                    alias,
                                    plan,
                                    epoch.reintroduced().contains(&name),
                                ));
                            }
                        }
                    }
                    if let Some(host) = decl.host_fn() {
                        let name = QualifiedName::new(owner, &host.name);
                        let binders =
                            binder_kinds(host.params.iter().filter_map(|param| match param {
                                HostFnParam::Type(param) => Some(param),
                                HostFnParam::Value(_) => None,
                            }));
                        if matches!(epoch.get(&name), Some(entry) if entry.side == ContractSide::Env && matches!(entry.kind, ContractKind::Fn { .. }))
                            && (relevant(&host.ret, &binders)
                                || host.params.iter().any(|param| match param {
                                    HostFnParam::Value(param) => relevant(&param.ty, &binders),
                                    HostFnParam::Type(_) => false,
                                }))
                        {
                            let plan = plan_checked_epoch_host(package, host, &semantic_nominals)
                                .map_err(|error| error.to_string())?;
                            rows.include_callable(plan.plan(), plan.head_stages(), is_nominal);
                            let id = checked_stage_site(
                                owner,
                                BoundaryFacadeSiteOwner::HostFunction {
                                    name: host.name.clone(),
                                },
                            );
                            live_stages.push((id, plan, epoch.reintroduced().contains(&name)));
                        }
                    }
                    if let Some(function) = decl.fn_def() {
                        let name = QualifiedName::new(owner, &function.name);
                        let binders = binder_kinds(function.sig.params.iter().filter_map(
                            |param| match param {
                                crate::ast::SignatureParam::Type(param) => Some(param),
                                crate::ast::SignatureParam::Value(_) => None,
                            },
                        ));
                        if matches!(epoch.get(&name), Some(entry) if entry.side == ContractSide::Export && matches!(entry.kind, ContractKind::Fn { .. }))
                            && (relevant(&function.ret, &binders)
                                || function.sig.params.iter().any(|param| match param {
                                    crate::ast::SignatureParam::Value(param) => {
                                        param.ty.as_ref().is_some_and(|ty| relevant(ty, &binders))
                                    }
                                    crate::ast::SignatureParam::Type(_) => false,
                                }))
                        {
                            let plan =
                                plan_checked_epoch_export(package, function, &semantic_nominals)
                                    .map_err(|error| error.to_string())?;
                            rows.include_callable(plan.plan(), plan.head_stages(), is_nominal);
                            let id = checked_stage_site(
                                owner,
                                BoundaryFacadeSiteOwner::ExportedFunction {
                                    name: function.name.clone(),
                                },
                            );
                            live_stages.push((id, plan, epoch.reintroduced().contains(&name)));
                        }
                    }
                    if let Some(newtype) = decl.newtype() {
                        let name = QualifiedName::new(owner, &newtype.name);
                        let binders = binder_kinds(
                            newtype
                                .type_params
                                .iter()
                                .chain(&newtype.existential_params),
                        );
                        if matches!(epoch.get(&name), Some(entry) if entry.side == ContractSide::Export && matches!(entry.kind, ContractKind::Newtype { .. }))
                            && relevant(&newtype.payload, &binders)
                        {
                            for constructor in [true, false] {
                                let member = if constructor {
                                    &newtype.constructor
                                } else {
                                    &newtype.projector
                                };
                                if member.vis.is_exported() {
                                    let plan = plan_checked_epoch_member(
                                        package,
                                        owner,
                                        newtype,
                                        constructor,
                                        &semantic_nominals,
                                    )?;
                                    rows.include_callable(
                                        plan.plan(),
                                        plan.head_stages(),
                                        is_nominal,
                                    );
                                    let role = if constructor {
                                        BoundaryFacadeSiteOwner::NewtypeConstructor {
                                            newtype: newtype.name.clone(),
                                            member: member.name.clone(),
                                        }
                                    } else {
                                        BoundaryFacadeSiteOwner::NewtypeProjector {
                                            newtype: newtype.name.clone(),
                                            member: member.name.clone(),
                                        }
                                    };
                                    live_stages.push((
                                        checked_stage_site(owner, role),
                                        plan,
                                        epoch.reintroduced().contains(&name),
                                    ));
                                }
                            }
                        }
                    }
                    Ok(())
                })();
            });
            result?;
        }
    }
    if epoch.retired().next().is_some() {
        let catalog = epoch
            .retained_catalog()
            .map_err(|error| error.to_string())?;
        for (name, (nominal, _)) in &catalog.retained_public_newtypes {
            let owner = name.module_segments().join("/");
            let mut path = module_type_claims(&mut claims, &owner);
            if !nominal.type_params().is_empty() {
                constructor(&mut claims, &mut renewed, &path, name.name(), false);
            }
            path.push(FacadeSelector::Type(name.name().to_owned()));
            let [claim, _] = swift_export_selector_claims(&path);
            claims.insert(claim.id.clone(), claim);
        }
        for (name, binding) in &catalog.bindings {
            if !binding.type_params().is_empty()
                && matches!(binding.origin(), BoundaryHostBindingOrigin::Retained { .. })
                && catalog.reached.contains(name)
            {
                let module = name.module_segments().join("/");
                let path = module_type_claims(&mut claims, &module);
                constructor(&mut claims, &mut renewed, &path, name.name(), false);
                let claim = swift_host_carrier_claim(&path, name.name());
                claims.insert(claim.id.clone(), claim);
            }
        }
        for site in &catalog.sites {
            rows.include_callable(
                &site.plan,
                site.metadata.presentation().head_stages(),
                |name| is_nominal(name) || catalog.retained_public_newtypes.contains_key(name),
            );
        }
        let mut admitted_retained_aliases = BTreeSet::new();
        if !named_rows.is_empty() {
            let retained = catalog
                .retained_aliases(epoch, |name| named_rows.contains(name))
                .map_err(|error| error.to_string())?;
            for (name, alias) in retained {
                if is_source_alias_root(alias.plan.use_at(alias.plan.root())) {
                    admitted_retained_aliases.insert(name.clone());
                    let path = module_type_claims(&mut claims, &name.module_segments().join("/"));
                    let claim = swift_export_alias_claim(&path, name.name());
                    claims.insert(claim.id.clone(), claim);
                    if matches!(
                        alias.plan.use_at(alias.plan.root()),
                        FacadeUse::Forall { .. }
                    ) {
                        for claim in swift_stage_companion_claims(&path, name.name()) {
                            claims.insert(claim.id.clone(), claim);
                        }
                    }
                    rows.include_plan(&alias.plan, &BTreeSet::new(), |name| {
                        is_nominal(name) || catalog.retained_public_newtypes.contains_key(name)
                    });
                    let stages = super::stages::select_alias(
                        &name,
                        &alias.plan,
                        &alias.values,
                        &Default::default(),
                    );
                    for stage in stages {
                        for claim in stage.claims(&path) {
                            claims.insert(claim.id.clone(), claim);
                        }
                    }
                }
            }
        }
        for site in &catalog.sites {
            let display = super::stages::project_retained(
                &site.site,
                &site.plan,
                site.metadata.presentation(),
                &site.nominals,
                |name| admitted_retained_aliases.contains(name),
            )
            .map_err(|error| error.to_string())?;
            add_stage_claims(
                &site.site,
                &site.plan,
                &display,
                false,
                &mut claims,
                &mut renewed,
            );
        }
    }
    for (name, module, alias, plan, is_renewed) in live_aliases {
        let values = crate::backends::value_plan::ValuePlan::from_facade(&plan);
        let display =
            project_checked_epoch_declared_aliases(package, module, alias, &values, |name| {
                admitted_aliases.contains(name)
            });
        let stages = super::stages::select_alias(&name, &plan, &values, &display);
        if !stages.is_empty() {
            let path = module_type_claims(&mut claims, &name.module_segments().join("/"));
            for stage in stages {
                for claim in stage.claims(&path) {
                    if is_renewed {
                        renewed.insert(claim.id.clone());
                    }
                    claims.insert(claim.id.clone(), claim);
                }
            }
        }
    }
    for (site, plan, is_renewed) in live_stages {
        let display = project_checked_epoch_callable_aliases(package, &site, plan.plan(), |name| {
            admitted_aliases.contains(name)
        });
        add_stage_claims(
            &site,
            plan.plan(),
            &display,
            is_renewed,
            &mut claims,
            &mut renewed,
        );
    }
    claims.extend(rows.property_claims());
    Ok((claims, renewed))
}

fn checked_stage_site(owner: &str, role: BoundaryFacadeSiteOwner) -> BoundaryFacadeSiteId {
    BoundaryFacadeSiteId::new(owner.split('/').map(str::to_owned).collect(), role)
        .expect("a checked callback has an exact source site")
}

fn add_stage_claims(
    site: &BoundaryFacadeSiteId,
    plan: &crate::backends::boundary_facade::BoundaryCallablePlan,
    display: &crate::backends::boundary_facade::BoundaryAliasUses,
    is_renewed: bool,
    claims: &mut BTreeMap<String, PublicNameClaim>,
    renewed: &mut BTreeSet<String>,
) {
    let stages = super::stages::select(site, plan, display);
    let structures = super::stages::select_structures(site, plan, display);
    if !stages.is_empty() || !structures.is_empty() {
        let path = module_type_claims(claims, &site.module_segments().join("/"));
        for claim in stages
            .iter()
            .flat_map(|stage| stage.claims(&path))
            .chain(structures.iter().map(|alias| alias.claim(&path)))
        {
            if is_renewed {
                renewed.insert(claim.id.clone());
            }
            claims.insert(claim.id.clone(), claim);
        }
    }
}

fn binder_kinds<'a>(
    binders: impl Iterator<Item = &'a TypeParam>,
) -> std::collections::HashMap<String, crate::ast::Kind> {
    binders
        .map(|param| (param.name.clone(), param.effective_kind()))
        .collect()
}

pub(crate) struct SwiftHistoryIndex {
    host_protocol: String,
    selected: BTreeSet<(String, String)>,
    selected_ids: BTreeSet<String>,
    history: PublicNameHistory,
    exports: ReturnNameHistory,
    row_names: PublicNameHistory,
    named_rows: BTreeSet<QualifiedTypeName>,
    error: Option<String>,
}

impl SwiftHistoryIndex {
    pub(crate) fn new(
        package: &Package<Prime>,
        file: &SignatureFile<Surface>,
        namespace: &str,
    ) -> Self {
        let host_protocol = format!("{namespace}Host");
        let mut candidates = BTreeMap::<String, SwiftClaimOwner>::new();
        let bridged = bridged_module_paths(package);
        for (owner, entry) in package.modules() {
            if !bridged.contains(owner) {
                continue;
            }
            for item in &entry.module.items {
                for_each_item_declaration(item, |decl| {
                    if let Some(f) = decl.host_fn() {
                        candidates
                            .entry(owner.to_owned())
                            .or_default()
                            .functions
                            .insert(f.name.clone());
                    }
                    if let Some(t) = decl.host_type().filter(|t| t.type_params.is_empty()) {
                        candidates
                            .entry(owner.to_owned())
                            .or_default()
                            .types
                            .insert(t.name.clone());
                    }
                });
            }
        }
        for version in &file.versions {
            let referenced = version
                .breaking
                .iter()
                .chain(&version.nonbreaking)
                .flat_map(|changes| changes.add_refs.iter().chain(&changes.modify_refs))
                .map(|item| (path(&item.path), item.name.clone()))
                .collect::<BTreeSet<_>>();
            for changes in version.breaking.iter().chain(&version.nonbreaking) {
                for section in changes.add.iter().chain(&changes.modify) {
                    let owner = path(&section.path);
                    for item in &section.items {
                        add_sig_item(&mut candidates, &owner, item);
                    }
                }
            }
            for section in &version.with {
                let owner = path(&section.path);
                for item in &section.items {
                    let target = direct_name(item)
                        .is_some_and(|name| referenced.contains(&(owner.clone(), name.to_owned())));
                    if !target {
                        if let SigItem::HostType(t) = item
                            && t.type_params.is_empty()
                        {
                            add_sig_item(&mut candidates, &owner, item);
                        }
                    } else {
                        add_sig_item(&mut candidates, &owner, item);
                    }
                }
            }
        }
        let sets = swift_host_claims(&candidates, &host_protocol);
        let mut groups = BTreeMap::<(String, String), BTreeMap<String, String>>::new();
        for claim in &sets.claims {
            let family = claim.preferred.trim_end_matches('_').to_owned();
            groups
                .entry((claim.scope.clone(), family))
                .or_default()
                .insert(claim.id.clone(), claim.preferred.clone());
        }
        let selected: BTreeSet<_> = groups
            .into_iter()
            .filter_map(|(key, claims)| {
                let mut seen = BTreeSet::new();
                let reserved = sets.reserved.get(&key.0);
                claims
                    .values()
                    .any(|name| {
                        reserved.is_some_and(|r| r.contains(name)) || !seen.insert(name.clone())
                    })
                    .then_some(key)
            })
            .collect();
        let selected_ids = sets
            .claims
            .iter()
            .filter(|claim| {
                selected.contains(&(
                    claim.scope.clone(),
                    claim.preferred.trim_end_matches('_').to_owned(),
                ))
            })
            .map(|claim| claim.id.clone())
            .collect::<BTreeSet<_>>();
        Self {
            host_protocol,
            selected,
            selected_ids,
            history: PublicNameHistory::default(),
            exports: ReturnNameHistory::with_projection(
                package,
                file,
                EXPORT_POLICY,
                export_projection,
            ),
            row_names: PublicNameHistory::default(),
            named_rows: BTreeSet::new(),
            error: None,
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: SignatureEpoch<'_>) {
        self.exports.observe(generation, epoch);
        if self.error.is_some() {
            return;
        }
        let result = checked_row_claims(epoch, &mut self.named_rows).map(|(claims, renewed)| {
            self.row_names.record(generation, claims, &renewed);
        });
        if let Err(error) = result.and_then(|()| {
            if self.selected.is_empty() {
                Ok(())
            } else {
                self.observe_checked(generation, epoch)
            }
        }) {
            self.error = Some(error);
        }
    }

    fn observe_checked(
        &mut self,
        generation: u32,
        epoch: SignatureEpoch<'_>,
    ) -> Result<(), String> {
        let mut inventory = BTreeMap::<String, SwiftClaimOwner>::new();
        for (name, entry) in epoch.live() {
            if entry.side != ContractSide::Env {
                continue;
            }
            match &entry.kind {
                ContractKind::Fn { .. } => {
                    inventory
                        .entry(name.module_path.clone())
                        .or_default()
                        .functions
                        .insert(name.leaf.clone());
                }
                ContractKind::HostType { param_kinds, .. } if param_kinds.is_empty() => {
                    inventory
                        .entry(name.module_path.clone())
                        .or_default()
                        .types
                        .insert(name.leaf.clone());
                }
                _ => {}
            }
        }
        // A live-only collision needs no retained semantic reconstruction.
        // If history has removals, preflight all nominal roots once for this
        // epoch before selecting any retained claim.
        if epoch.retired().next().is_some() {
            let catalog = epoch
                .retained_catalog()
                .map_err(|error| error.to_string())?;
            for site in &catalog.sites {
                let BoundaryFacadeSiteOwner::HostFunction { name } = site.site.owner() else {
                    unreachable!("retained catalog contains only host functions")
                };
                inventory
                    .entry(site.site.module_segments().join("/"))
                    .or_default()
                    .functions
                    .insert(name.clone());
            }
            for (name, binding) in &catalog.bindings {
                if binding.type_params().is_empty()
                    && matches!(binding.origin(), BoundaryHostBindingOrigin::Retained { .. })
                    && catalog.reached.contains(name)
                {
                    inventory
                        .entry(name.module_segments().join("/"))
                        .or_default()
                        .types
                        .insert(name.name().to_owned());
                }
            }
        }
        let current = swift_host_claims(&inventory, &self.host_protocol)
            .claims
            .into_iter()
            .filter(|claim| {
                self.selected.contains(&(
                    claim.scope.clone(),
                    claim.preferred.trim_end_matches('_').to_owned(),
                ))
            })
            .map(|claim| (claim.id.clone(), claim))
            .collect::<BTreeMap<_, _>>();
        let mut renewed = BTreeSet::new();
        for name in epoch.reintroduced() {
            let Some(entry) = epoch
                .get(name)
                .filter(|entry| entry.side == ContractSide::Env)
            else {
                continue;
            };
            let role = match &entry.kind {
                ContractKind::Fn { .. } => "function",
                ContractKind::HostType { param_kinds, .. } if param_kinds.is_empty() => "type",
                _ => continue,
            };
            let id = swift_host_claim(role, &name.module_path, &name.leaf);
            if self.selected_ids.contains(&id) && current.contains_key(&id) {
                renewed.insert(id);
            }
        }
        self.history.record(generation, current, &renewed);
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<Vec<PublicNameDelta>, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let generations = group_name_deltas(
            self.history
                .finish()
                .into_iter()
                .chain(self.exports.finish())
                .chain(self.row_names.finish()),
        );
        Ok(generations.into_values().collect())
    }
}
