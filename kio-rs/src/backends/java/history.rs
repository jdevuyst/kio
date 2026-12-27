//! Collision-directed host-provider history from checked signature epochs.
mod callable_epochs;

use std::collections::{BTreeMap, BTreeSet};

use super::emit::{
    JAVA_EXPORT_POLICY, JavaClaimOwner, builder_claim, export_method_claim, export_method_family,
    host_claim, java_export_projection, java_host_claims, java_object_erased_parameters,
    java_owner_wide,
};
use super::naming::{CANONICAL_TYPES, JavaNominalNames, NominalKind, OBJECT_NULLARY_METHODS};
use crate::ast::{Prime, SigItem, SignatureFile, Surface, TypeRecMember};
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteOwner, BoundaryHostTypeBinding, QualifiedTypeName,
    checked_epoch_named_row_aliases, checked_epoch_semantic_nominals, plan_checked_epoch_export,
    plan_checked_epoch_host,
};
use crate::backends::public_names::{PublicNameDelta, PublicNameHistory, group_name_deltas};
use crate::pass::resolve::{Package, bridged_module_paths, for_each_item_declaration};
use crate::sig::{ContractKind, ContractSide, SignatureEpoch};

fn path(path: &crate::ast::ModulePath) -> String {
    path.segments
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join("/")
}
fn add_item(owners: &mut BTreeMap<String, JavaClaimOwner>, owner: &str, item: &SigItem<Surface>) {
    match item {
        SigItem::HostFn(f) => {
            owners
                .entry(owner.into())
                .or_default()
                .functions
                .insert(f.name.clone(), Vec::new());
        }
        SigItem::HostType(t) if t.role.is_some() => {
            owners
                .entry(owner.into())
                .or_default()
                .bindings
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

pub(crate) struct JavaHistoryIndex {
    handle: String,
    selected: BTreeSet<(String, String)>,
    wide: bool,
    history: PublicNameHistory,
    exports: crate::backends::return_names::ReturnNameHistory,
    shape_candidates: BTreeSet<QualifiedTypeName>,
    shape_previous: BTreeMap<(String, String), String>,
    shape_inventory: Option<BTreeSet<(QualifiedTypeName, NominalKind)>>,
    shape_generation: u32,
    root_parameter_generations: BTreeMap<crate::sig::QualifiedName, Option<u32>>,
    callable_support: bool,
    arguments: super::naming::ArgumentClasses,
    callback_holder: Option<String>,
    callback_leaves: BTreeMap<String, String>,
    error: Option<String>,
}

impl JavaHistoryIndex {
    pub(crate) fn new(package: &Package<Prime>, file: &SignatureFile<Surface>) -> Self {
        let handle = super::package_handle_name(&file.pkg);
        let mut candidates = BTreeMap::<String, JavaClaimOwner>::new();
        let mut shape_candidates = BTreeMap::new();
        let mut add_shape = |owner: &str, leaf: &str, kind| {
            let qualified =
                QualifiedTypeName::new(owner.split('/').map(str::to_owned).collect(), leaf)
                    .expect("a signature declaration has an owner");
            shape_candidates
                .entry(qualified)
                .or_insert_with(BTreeSet::new)
                .insert(kind);
        };
        let bridged = bridged_module_paths(package);
        for (owner, entry) in package.modules() {
            if !bridged.contains(owner) {
                continue;
            }
            for item in &entry.module.items {
                for_each_item_declaration(item, |decl| {
                    if let Some(n) = decl.newtype().filter(|n| n.is_host_exported()) {
                        add_shape(owner, &n.name, NominalKind::Newtype);
                    }
                    if let Some(alias) = decl.type_alias().filter(|alias| alias.vis.is_exported()) {
                        add_shape(owner, &alias.name, NominalKind::Row);
                    }
                    if let Some(h) = decl.host_type() {
                        add_shape(
                            owner,
                            &h.name,
                            NominalKind::Host {
                                storage: !h.type_params.is_empty(),
                            },
                        );
                    }
                    if let Some(f) = decl.host_fn() {
                        candidates
                            .entry(owner.to_owned())
                            .or_default()
                            .functions
                            .insert(f.name.clone(), Vec::new());
                    }
                    if let Some(t) = decl.host_type().filter(|t| t.role.is_some()) {
                        candidates
                            .entry(owner.to_owned())
                            .or_default()
                            .bindings
                            .insert(t.name.clone());
                    }
                });
            }
        }
        let mut callback_possible = false;
        let mut arguments_possible = false;
        let mut selected = BTreeSet::new();
        for version in &file.versions {
            for section in version.with.iter().chain(
                version
                    .breaking
                    .iter()
                    .chain(&version.nonbreaking)
                    .flat_map(|changes| changes.add.iter().chain(&changes.modify)),
            ) {
                let owner = path(&section.path);
                for item in &section.items {
                    callback_possible |= callable_epochs::callbacks_possible(item);
                    arguments_possible |= callable_epochs::arguments_possible(item);
                    match item {
                        SigItem::ExportFn(f) => {
                            // A keyword or inherited method can take a sibling's
                            // ordinary spelling. Replay the whole suffix family.
                            let family = export_method_family(&owner, &f.function.name);
                            if callable_epochs::arguments_possible(item) {
                                let helper = builder_claim(&owner, &f.function.name);
                                selected.insert((helper.scope, helper.preferred));
                                selected.insert(family.clone());
                            }
                            if !crate::backends::namespace::java_member_identifier_ok(&family.1)
                                || OBJECT_NULLARY_METHODS.contains(&family.1.as_str())
                                || family.1 == "equals"
                            {
                                selected.insert(family);
                            }
                        }
                        SigItem::Newtype(n) => add_shape(&owner, &n.name, NominalKind::Newtype),
                        SigItem::TypeAlias(alias) => {
                            add_shape(&owner, &alias.name, NominalKind::Row)
                        }
                        SigItem::HostType(h) => add_shape(
                            &owner,
                            &h.name,
                            NominalKind::Host {
                                storage: !h.type_params.is_empty(),
                            },
                        ),
                        SigItem::TypeRecGroup(group) => {
                            for member in &group.members {
                                match member {
                                    TypeRecMember::Newtype(n) => {
                                        add_shape(&owner, &n.name, NominalKind::Newtype)
                                    }
                                    TypeRecMember::TypeAlias(alias) => {
                                        add_shape(&owner, &alias.name, NominalKind::Row)
                                    }
                                    TypeRecMember::Labels(..) => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            let referenced = version
                .breaking
                .iter()
                .chain(&version.nonbreaking)
                .flat_map(|changes| changes.add_refs.iter().chain(&changes.modify_refs))
                .map(|item| (path(&item.path), item.name.clone()))
                .collect::<BTreeSet<_>>();
            for changes in version.breaking.iter().chain(&version.nonbreaking) {
                for section in changes.add.iter().chain(&changes.modify) {
                    for item in &section.items {
                        add_item(&mut candidates, &path(&section.path), item);
                    }
                }
            }
            for section in &version.with {
                let owner = path(&section.path);
                for item in &section.items {
                    if matches!(item, SigItem::HostType(_))
                        || direct_name(item).is_some_and(|name| {
                            referenced.contains(&(owner.clone(), name.to_owned()))
                        })
                    {
                        add_item(&mut candidates, &owner, item);
                    }
                }
            }
        }
        let (claims, reserved) = java_host_claims(&candidates, &handle);
        let wide = java_owner_wide(&claims, &handle);
        let mut groups = BTreeMap::<(String, String), Vec<_>>::new();
        for claim in claims {
            let family = if claim.scope == "owner-types" && wide {
                String::new()
            } else if claim.scope == "owner-types" {
                claim.preferred.trim_end_matches('_').to_ascii_lowercase()
            } else {
                claim.preferred.trim_end_matches('_').to_owned()
            };
            groups
                .entry((claim.scope.clone(), family))
                .or_default()
                .push(claim);
        }
        selected.extend(groups.into_iter().filter_map(|(key, claims)| {
            let mut seen = BTreeSet::new();
            let collision = claims.iter().any(|claim| {
                let native_key = if key.0 == "owner-types" {
                    claim.preferred.to_ascii_lowercase()
                } else {
                    claim.preferred.clone()
                };
                !seen.insert(native_key.clone())
                    || reserved
                        .get(&key.0)
                        .is_some_and(|r| r.contains(&native_key))
                    || !claim.forbidden_keys.is_empty()
                    || (claim.scope.starts_with("owner:") && claim.preferred == "equals")
            });
            collision.then_some(key)
        }));
        // Only homonymous host parameters need the order of their live episodes.
        let mut parameter_families = BTreeMap::<String, Vec<_>>::new();
        for (name, kinds) in &shape_candidates {
            if kinds.contains(&NominalKind::Host { storage: false }) {
                parameter_families
                    .entry(crate::backends::public_names::host_name_core(name.name()))
                    .or_default()
                    .push(crate::sig::QualifiedName::new(
                        name.module_segments().join("/"),
                        name.name(),
                    ));
            }
        }
        let root_parameter_generations = parameter_families
            .into_values()
            .filter(|family| family.len() > 1)
            .flatten()
            .map(|name| (name, None))
            .collect();
        let selected_shape_roots = shape_collision_roots(&shape_candidates);
        let shape_candidates = shape_candidates
            .into_keys()
            .filter(|name| {
                arguments_possible || selected_shape_roots.contains(&name.module_segments()[0])
            })
            .collect();
        Self {
            root_parameter_generations,
            shape_candidates,
            shape_previous: BTreeMap::new(),
            shape_inventory: None,
            shape_generation: 0,
            callable_support: callback_possible || arguments_possible,
            arguments: super::naming::ArgumentClasses::default(),
            callback_holder: None,
            callback_leaves: BTreeMap::new(),
            handle,
            selected,
            wide,
            history: PublicNameHistory::default(),
            exports: crate::backends::return_names::ReturnNameHistory::with_projection(
                package,
                file,
                JAVA_EXPORT_POLICY,
                java_export_projection,
            ),
            error: None,
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: SignatureEpoch<'_>) {
        self.exports.observe(generation, epoch);
        for (name, first) in &mut self.root_parameter_generations {
            if epoch.get(name).is_some_and(|entry| entry.side == ContractSide::Env &&
                matches!(&entry.kind, ContractKind::HostType {param_kinds,..} if param_kinds.is_empty())) {
                if first.is_none() || epoch.reintroduced().contains(name) {
                    *first = Some(generation);
                }
            } else {
                *first = None;
            }
        }
        if self.error.is_none()
            && (self.callable_support || !self.shape_candidates.is_empty())
            && let Err(error) = self.observe_shapes(generation, epoch)
        {
            self.error = Some(error);
        }
        if self.error.is_some() || self.selected.is_empty() {
            return;
        }
        if let Err(error) = self.observe_checked(generation, epoch) {
            self.error = Some(error);
        }
    }

    fn observe_shapes(&mut self, generation: u32, epoch: SignatureEpoch<'_>) -> Result<(), String> {
        let callable_epochs::CallableEpoch {
            callbacks,
            arguments,
            reintroduced_arguments,
        } = if self.callable_support {
            callable_epochs::collect(epoch, &mut self.callback_leaves)?
        } else {
            Default::default()
        };
        let has_callbacks = !callbacks.is_empty();
        let mut inventory = BTreeSet::new();
        let aliases = self
            .shape_candidates
            .iter()
            .map(|name| {
                crate::sig::QualifiedName::new(name.module_segments().join("/"), name.name())
            })
            .collect();
        let named_rows = checked_epoch_named_row_aliases(epoch, &aliases);
        for name in &self.shape_candidates {
            let source =
                crate::sig::QualifiedName::new(name.module_segments().join("/"), name.name());
            if let Some(entry) = epoch.get(&source) {
                let kind = match &entry.kind {
                    ContractKind::Alias { .. } if named_rows.contains(&source) => NominalKind::Row,
                    ContractKind::Newtype { .. } if entry.side == ContractSide::Export => {
                        NominalKind::Newtype
                    }
                    ContractKind::HostType { param_kinds, .. } if !param_kinds.is_empty() => {
                        NominalKind::Host { storage: true }
                    }
                    _ => continue,
                };
                inventory.insert((name.clone(), kind));
            }
        }
        if epoch.retired().next().is_some() {
            let catalog = epoch.retained_catalog().map_err(|e| e.to_string())?;
            for name in catalog
                .retained_public_newtypes
                .keys()
                .filter(|n| self.shape_candidates.contains(*n))
            {
                inventory.insert((name.clone(), NominalKind::Newtype));
            }
            for (name, binding) in &catalog.bindings {
                if self.shape_candidates.contains(name)
                    && matches!(
                        binding.origin(),
                        crate::backends::boundary_facade::BoundaryHostBindingOrigin::Retained { .. }
                    )
                {
                    inventory.insert((
                        name.clone(),
                        NominalKind::Host {
                            storage: !binding.type_params().is_empty(),
                        },
                    ));
                }
            }
        }
        // Removing and reintroducing a claim in one generation changes its
        // priority even when the inventory of spellings stays identical.
        let mut renewed = false;
        for key in reintroduced_arguments {
            renewed |= self
                .shape_previous
                .remove(&("java-shapes:".into(), format!("support:{key}")))
                .is_some();
        }
        for name in epoch.reintroduced() {
            let Some(kind) = epoch.get(name).and_then(|entry| match &entry.kind {
                ContractKind::Newtype { .. } => Some(NominalKind::Newtype),
                ContractKind::Alias { .. } => Some(NominalKind::Row),
                ContractKind::HostType { param_kinds, .. } => Some(NominalKind::Host {
                    storage: !param_kinds.is_empty(),
                }),
                _ => None,
            }) else {
                continue;
            };
            for role in ["type", "flat"] {
                renewed |= self
                    .shape_previous
                    .remove(&(
                        format!("java-shapes:{}", name.module_path),
                        kind.claim_id(role, &name.leaf),
                    ))
                    .is_some();
            }
        }
        if renewed
            || self.shape_inventory.as_ref() != Some(&inventory)
            || self.arguments != arguments
            || self.callback_holder.is_some() != has_callbacks
        {
            let assigned = JavaNominalNames::from_inventory_with_support(
                inventory.clone(),
                &self.shape_previous,
                has_callbacks,
                &arguments,
            );
            self.arguments = arguments;
            self.callback_holder = has_callbacks.then(|| assigned.support("Callbacks").to_owned());
            self.shape_previous = assigned.allocations();
            self.shape_inventory = Some(inventory);
        }
        self.callback_leaves = match &self.callback_holder {
            Some(holder) => callbacks.allocate(&self.callback_leaves, holder),
            None => BTreeMap::new(),
        };
        self.shape_generation = generation;
        Ok(())
    }

    fn observe_checked(
        &mut self,
        generation: u32,
        epoch: SignatureEpoch<'_>,
    ) -> Result<(), String> {
        let mut owners = BTreeMap::<String, JavaClaimOwner>::new();
        let mut live_nullary_hosts = BTreeSet::new();
        let mut live_functions = Vec::new();
        let mut current = BTreeMap::new();
        let mut renewed = BTreeSet::new();
        for (name, entry) in epoch.live() {
            if entry.side == ContractSide::Export {
                if matches!(entry.kind, ContractKind::Fn { .. })
                    && self
                        .selected
                        .contains(&export_method_family(&name.module_path, &name.leaf))
                {
                    live_functions.push((name, entry.side));
                }
                continue;
            }
            match &entry.kind {
                ContractKind::Fn { .. } => {
                    live_functions.push((name, entry.side));
                }
                ContractKind::HostType { param_kinds, role } => {
                    if role.is_some() {
                        owners
                            .entry(name.module_path.clone())
                            .or_default()
                            .bindings
                            .insert(name.leaf.clone());
                    }
                    if param_kinds.is_empty() {
                        live_nullary_hosts.insert((name.module_path.clone(), name.leaf.clone()));
                    }
                }
                _ => {}
            }
        }
        let live_host = |name: &QualifiedTypeName| {
            live_nullary_hosts.contains(&(name.module_segments().join("/"), name.name().to_owned()))
        };
        {
            let package = epoch.package;
            let semantic_nominals = checked_epoch_semantic_nominals(epoch, package);
            for (name, side) in live_functions {
                let module = package
                    .module(&name.module_path)
                    .expect("checked callable owner");
                let id = module
                    .scope
                    .lookup(&name.leaf)
                    .expect("checked callable name");
                let decl = crate::pass::resolve::declaration_by_id(&module.module, id)
                    .expect("checked callable declaration");
                let plan = match side {
                    ContractSide::Export => plan_checked_epoch_export(
                        package,
                        decl.fn_def().expect("checked export"),
                        &semantic_nominals,
                    ),
                    ContractSide::Env => plan_checked_epoch_host(
                        package,
                        decl.host_fn().expect("checked host function"),
                        &semantic_nominals,
                    ),
                }
                .map_err(|e| e.to_string())?;
                let erased =
                    java_object_erased_parameters(plan.plan(), plan.head_stages(), live_host)
                        .map_err(|e| e.to_string())?;
                if side == ContractSide::Export {
                    if super::naming::requires_argument_class(plan.head_stages()) {
                        let builder = builder_claim(&name.module_path, &name.leaf);
                        if epoch.reintroduced().contains(name) {
                            renewed.insert(builder.id.clone());
                        }
                        current.insert(builder.id.clone(), builder);
                    }
                    let claim = export_method_claim(&name.module_path, &name.leaf, &erased);
                    if epoch.reintroduced().contains(name) {
                        renewed.insert(claim.id.clone());
                    }
                    current.insert(claim.id.clone(), claim);
                } else {
                    owners
                        .entry(name.module_path.clone())
                        .or_default()
                        .functions
                        .insert(name.leaf.clone(), erased);
                }
            }
        }
        if epoch.retired().next().is_some() {
            let catalog = epoch.retained_catalog().map_err(|e| e.to_string())?;
            for binding in catalog.bindings.values() {
                if matches!(binding.binding(), BoundaryHostTypeBinding::Role(_)) {
                    owners
                        .entry(binding.name().module_segments().join("/"))
                        .or_default()
                        .bindings
                        .insert(binding.name().name().to_owned());
                }
            }
            for site in &catalog.sites {
                let BoundaryFacadeSiteOwner::HostFunction { name } = site.site.owner() else {
                    unreachable!()
                };
                let erased = java_object_erased_parameters(
                    &site.plan,
                    site.metadata.presentation().head_stages(),
                    live_host,
                )
                .map_err(|e| e.to_string())?;
                owners
                    .entry(site.site.module_segments().join("/"))
                    .or_default()
                    .functions
                    .insert(name.clone(), erased);
            }
        }
        owners.retain(|_, value| !value.bindings.is_empty() || !value.functions.is_empty());
        let (claims, _) = java_host_claims(&owners, &self.handle);
        current.extend(
            claims
                .into_iter()
                .filter(|claim| {
                    self.selected.contains(&(
                        claim.scope.clone(),
                        if claim.scope == "owner-types" && self.wide {
                            String::new()
                        } else if claim.scope == "owner-types" {
                            claim.preferred.trim_end_matches('_').to_ascii_lowercase()
                        } else {
                            claim.preferred.trim_end_matches('_').to_owned()
                        },
                    ))
                })
                .map(|claim| (claim.id.clone(), claim)),
        );
        for name in epoch.reintroduced() {
            if let Some(entry) = epoch
                .get(name)
                .filter(|entry| entry.side == ContractSide::Env)
            {
                match entry.kind {
                    ContractKind::Fn { .. } => {
                        renewed.insert(host_claim("fn", &name.module_path, &name.leaf));
                    }
                    ContractKind::HostType { role: Some(_), .. } => {
                        for role in ["from", "to"] {
                            renewed.insert(host_claim(role, &name.module_path, &name.leaf));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.history.record(generation, current, &renewed);
        Ok(())
    }
    pub(crate) fn finish(self) -> Result<Vec<PublicNameDelta>, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut generations = group_name_deltas(
            self.history
                .finish()
                .into_iter()
                .chain(self.exports.finish()),
        );
        for (name, generation) in self.root_parameter_generations {
            if let Some(generation) = generation {
                generations
                    .entry(generation)
                    .or_insert_with(|| PublicNameDelta {
                        generation,
                        added: Vec::new(),
                        removed: Vec::new(),
                    })
                    .added
                    .push(crate::backends::public_names::PublicNameClaim {
                        scope: super::skin::ROOT_PARAMETER_SCOPE.to_owned(),
                        id: name.to_string(),
                        preferred: name.leaf,
                        is_module: false,
                        is_source: true,
                        forbidden_keys: BTreeSet::new(),
                    });
            }
        }
        if !self.shape_previous.is_empty() || !self.callback_leaves.is_empty() {
            let delta =
                generations
                    .entry(self.shape_generation)
                    .or_insert_with(|| PublicNameDelta {
                        generation: self.shape_generation,
                        added: Vec::new(),
                        removed: Vec::new(),
                    });
            delta
                .added
                .extend(self.callback_leaves.into_iter().map(|(id, preferred)| {
                    crate::backends::public_names::PublicNameClaim {
                        is_module: false,
                        is_source: false,
                        scope: "java-callbacks".to_owned(),
                        id,
                        preferred,
                        forbidden_keys: BTreeSet::new(),
                    }
                }));
            for ((scope, id), preferred) in self.shape_previous {
                delta
                    .added
                    .push(crate::backends::public_names::PublicNameClaim {
                        is_module: id.starts_with("module:"),
                        is_source: !id.starts_with("support:"),
                        scope,
                        id,
                        preferred,
                        forbidden_keys: BTreeSet::new(),
                    });
            }
        }
        Ok(generations.into_values().collect())
    }
}

fn shape_collision_roots(
    candidates: &BTreeMap<QualifiedTypeName, BTreeSet<NominalKind>>,
) -> BTreeSet<String> {
    let mut groups = BTreeMap::<(Vec<String>, String), BTreeMap<String, (String, String)>>::new();
    let mut add = |owner: &[String], id: String, preferred: String, root: String| {
        let key = preferred.to_ascii_lowercase();
        groups
            .entry((owner.to_vec(), key.trim_end_matches('_').to_owned()))
            .or_default()
            .insert(id, (key, root));
    };
    for support in CANONICAL_TYPES.iter().copied().chain(["Callbacks"]) {
        add(
            &[],
            format!("support:{support}"),
            support.to_string(),
            String::new(),
        );
    }
    for (name, kinds) in candidates {
        let modules = name.module_segments();
        let root = &modules[0];
        let mut physical = Vec::new();
        for (depth, module) in modules.iter().enumerate() {
            let preferred = super::naming::module_spelling(&physical, module);
            add(
                &modules[..depth],
                format!("module:{module}"),
                preferred.clone(),
                root.clone(),
            );
            physical.push(preferred);
        }
        for kind in kinds {
            let path = super::naming::nominal_path(name, *kind);
            if path.len() > 1 {
                add(
                    modules,
                    kind.claim_id("type", name.name()),
                    path.last().unwrap().clone(),
                    root.clone(),
                );
            }
        }
    }
    let mut selected = BTreeSet::new();
    for claims in groups.into_values() {
        let mut used = BTreeSet::new();
        if claims.values().any(|(key, _)| !used.insert(key)) {
            selected.extend(
                claims
                    .into_values()
                    .filter_map(|(_, root)| (!root.is_empty()).then_some(root)),
            );
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_colliding_preferred_shapes_select_history() {
        let candidates = |items: &[(&str, &str)]| {
            items
                .iter()
                .map(|(module, leaf)| {
                    let name = QualifiedTypeName::new(vec![(*module).to_owned()], *leaf).unwrap();
                    (name, BTreeSet::from([NominalKind::Newtype]))
                })
                .collect()
        };
        let long = "A".repeat(250);
        assert!(
            shape_collision_roots(&candidates(&[("product_", "Token"), ("large", &long)]))
                .is_empty()
        );
        let colliding = candidates(&[
            ("product", "Pair"),
            ("foo_bar", "Token"),
            ("foobar", "Token"),
            ("unrelated", "Token"),
        ]);
        assert_eq!(
            shape_collision_roots(&colliding),
            BTreeSet::from(["product".into(), "foo_bar".into(), "foobar".into()])
        );
    }
}
