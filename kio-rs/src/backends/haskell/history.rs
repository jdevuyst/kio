//! Candidate-only source scan, before validated semantic history is observed.
use super::path_plan::{identity, view_identity};
use crate::ast::{Prime, SigItem, SignatureFile, Surface, TypeRecMember};
use crate::backends::boundary_facade::{BoundaryFacadeSiteId, BoundaryFacadeSiteOwner};
use crate::backends::public_names::PublicNameClaim;
use crate::pass::resolve::{Package, bridged_module_paths, for_each_item_declaration};
use crate::sig::QualifiedName;
use std::collections::{BTreeMap, BTreeSet};

struct Potentials<'a> {
    aliases: BTreeSet<QualifiedName>,
    nominals: BTreeSet<QualifiedName>,
    package: &'a str,
    namespace: &'a str,
    claims: BTreeMap<String, PublicNameClaim>,
    sites: BTreeMap<String, BoundaryFacadeSiteId>,
}
impl Potentials<'_> {
    fn add(&mut self, id: String, preferred: String, source: bool) {
        let value = PublicNameClaim {
            id: id.clone(),
            scope: String::new(),
            preferred,
            is_module: source,
            is_source: source,
            forbidden_keys: std::collections::BTreeSet::new(),
        };
        if let Some(previous) = self.claims.insert(id, value.clone()) {
            assert_eq!(
                previous, value,
                "candidate identity has one fixed preferred path"
            );
        }
    }
    fn owner(&mut self, role: &str, owner: &str) {
        let suffix = super::layout::owner_suffix(self.package, owner).join(".");
        let preferred = match role {
            "export" => format!("{}.{suffix}", self.namespace),
            "host" => format!("{}.Host.{suffix}", self.namespace),
            "host-types" => format!("{}.Host.Types.{suffix}", self.namespace),
            "nominal" => format!("{}.Internal.Nominal.{suffix}", self.namespace),
            _ => unreachable!("unknown owner role"),
        };
        self.add(identity(role, owner), preferred, role == "export");
    }
    fn site(&mut self, owner: &str, role: BoundaryFacadeSiteOwner) {
        let segments = owner.split('/').map(str::to_owned).collect();
        let id = BoundaryFacadeSiteId::new(segments, role).expect("validated source identity");
        let root = format!("{}.Interface.Views", self.namespace);
        let preferred = super::emit::view_module_name(&root, self.package, &id);
        let key = view_identity(&id);
        self.sites.insert(key.clone(), id);
        self.add(key, preferred, false);
    }
    fn newtype<P: crate::ast::Phase>(
        &mut self,
        owner: &str,
        n: &crate::ast::Newtype<P>,
        contract_item: bool,
    ) {
        // A private head may still appear in a public callable. Exact identity
        // exposure is established only by the selected checked epoch.
        self.owner("nominal", owner);
        if !contract_item || !n.is_host_exported() {
            return;
        }
        self.nominals.insert(QualifiedName::new(owner, &n.name));
        self.owner("export", owner);
        let suffix = super::layout::owner_suffix(self.package, owner).join(".");
        let leaf = super::layout::type_module_segment(&n.name);
        if n.constructor.vis.is_exported() || n.projector.vis.is_exported() {
            self.add(
                identity("member", &format!("{owner}/{}", n.name)),
                format!("{}.Types.{suffix}.{leaf}", self.namespace),
                false,
            );
        }
        if n.constructor.vis.is_exported() {
            self.site(
                owner,
                BoundaryFacadeSiteOwner::NewtypeConstructor {
                    newtype: n.name.clone(),
                    member: n.constructor.name.clone(),
                },
            );
        }
        if n.projector.vis.is_exported() {
            self.site(
                owner,
                BoundaryFacadeSiteOwner::NewtypeProjector {
                    newtype: n.name.clone(),
                    member: n.projector.name.clone(),
                },
            );
        }
    }
    fn alias(&mut self, owner: &str, name: &str) {
        self.owner("export", owner);
        self.aliases.insert(QualifiedName::new(owner, name));
    }

    fn host(&mut self, owner: &str, name: Option<&str>) {
        self.owner("host", owner);
        self.owner("host-types", owner);
        if let Some(name) = name {
            self.site(
                owner,
                BoundaryFacadeSiteOwner::HostFunction {
                    name: name.to_owned(),
                },
            );
        }
    }
    fn export_fn(&mut self, owner: &str, name: &str) {
        self.owner("export", owner);
        self.site(
            owner,
            BoundaryFacadeSiteOwner::ExportedFunction {
                name: name.to_owned(),
            },
        );
    }
    fn sig_item(&mut self, owner: &str, item: &SigItem<Surface>, contract_item: bool) {
        match item {
            SigItem::HostFn(f) if contract_item => self.host(owner, Some(&f.name)),
            SigItem::HostType(_) => self.host(owner, None),
            SigItem::ExportFn(f) if contract_item => self.export_fn(owner, &f.function.name),
            SigItem::TypeAlias(alias) if contract_item => self.alias(owner, &alias.name),
            SigItem::Newtype(n) => self.newtype(owner, n, contract_item),
            SigItem::TypeRecGroup(group) => {
                for member in &group.members {
                    match member {
                        TypeRecMember::Newtype(n) => self.newtype(owner, n, contract_item),
                        TypeRecMember::TypeAlias(alias) if contract_item => {
                            self.alias(owner, &alias.name)
                        }
                        TypeRecMember::Labels(group, _) if contract_item => {
                            if let Some(name) = &group.type_alias_name {
                                self.alias(owner, name);
                            }
                        }
                        TypeRecMember::Labels(..) | TypeRecMember::TypeAlias(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn path(path: &crate::ast::ModulePath) -> String {
    path.segments
        .iter()
        .map(|segment| segment.name.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn direct_name(item: &SigItem<Surface>) -> Option<&str> {
    match item {
        SigItem::HostFn(f) => Some(&f.name),
        SigItem::HostType(t) => Some(&t.name),
        SigItem::TypeAlias(t) => Some(&t.name),
        SigItem::Newtype(n) => Some(&n.name),
        SigItem::ExportFn(f) => Some(&f.function.name),
        SigItem::TypeRecGroup(_) => None,
    }
}

fn collect_candidates<'a>(
    package: &'a Package<Prime>,
    file: &SignatureFile<Surface>,
    namespace: &'a str,
) -> Potentials<'a> {
    let package_name = &package.package_file().expect("build package").package_name;
    let mut out = Potentials {
        aliases: BTreeSet::new(),
        nominals: BTreeSet::new(),
        package: package_name,
        namespace,
        claims: BTreeMap::new(),
        sites: BTreeMap::new(),
    };
    out.add(identity("root", ""), namespace.to_owned(), false);
    out.add(
        identity("interface", ""),
        format!("{namespace}.Interface"),
        false,
    );
    let bridged = bridged_module_paths(package);
    for (owner, entry) in package.modules() {
        let contract_item = bridged.contains(owner);
        for item in &entry.module.items {
            for_each_item_declaration(item, |decl| {
                if let Some(n) = decl.newtype() {
                    out.newtype(owner, n, contract_item);
                }
                if decl.host_type().is_some() {
                    out.host(owner, None);
                }
                if !contract_item {
                    return;
                }
                if let Some(alias) = decl.type_alias().filter(|alias| alias.vis.is_exported()) {
                    out.alias(owner, &alias.name);
                }
                if let Some(f) = decl.fn_def().filter(|f| f.vis.is_exported()) {
                    out.export_fn(owner, &f.name);
                }
                if let Some(f) = decl.host_fn() {
                    out.host(owner, Some(&f.name));
                }
            });
        }
    }
    // Include every historical origin even if it is removed by the final
    // generation. A collision can have determined a survivor's old spelling.
    for version in &file.versions {
        let referenced = version
            .breaking
            .iter()
            .chain(&version.nonbreaking)
            .flat_map(|changes| changes.add_refs.iter().chain(&changes.modify_refs))
            .map(|item| (path(&item.path), item.name.clone()))
            .collect::<std::collections::BTreeSet<_>>();
        for changes in version.breaking.iter().chain(&version.nonbreaking) {
            for section in changes.add.iter().chain(&changes.modify) {
                let owner = path(&section.path);
                for item in &section.items {
                    out.sig_item(&owner, item, true);
                }
            }
        }
        for section in &version.with {
            let owner = path(&section.path);
            for item in &section.items {
                if let SigItem::TypeRecGroup(group) = item {
                    for member in &group.members {
                        match member {
                            TypeRecMember::Newtype(n) => out.newtype(
                                &owner,
                                n,
                                referenced.contains(&(owner.clone(), n.name.clone())),
                            ),
                            TypeRecMember::TypeAlias(alias)
                                if referenced.contains(&(owner.clone(), alias.name.clone())) =>
                            {
                                out.alias(&owner, &alias.name)
                            }
                            TypeRecMember::Labels(group, _) => {
                                if let Some(name) = &group.type_alias_name
                                    && referenced.contains(&(owner.clone(), name.clone()))
                                {
                                    out.alias(&owner, name);
                                }
                            }
                            TypeRecMember::TypeAlias(_) => {}
                        }
                    }
                } else {
                    let is_target = direct_name(item)
                        .is_some_and(|name| referenced.contains(&(owner.clone(), name.to_owned())));
                    out.sig_item(&owner, item, is_target);
                }
            }
        }
    }
    out
}

fn competing_nominals(
    aliases: &BTreeSet<QualifiedName>,
    nominals: BTreeSet<QualifiedName>,
) -> BTreeSet<QualifiedName> {
    // If a row and a nominal claim the same head, a fallback such as Foo'
    // can also compete with the preferred spelling of a declaration Foo_.
    let type_family = |name: &QualifiedName| {
        let preferred = super::layout::type_name(&name.leaf, &[]);
        QualifiedName::new(
            &name.module_path,
            super::row_names::owner_name_family(&preferred),
        )
    };
    let competing_families: BTreeSet<_> =
        aliases.intersection(&nominals).map(type_family).collect();
    if competing_families.is_empty() {
        BTreeSet::new()
    } else {
        nominals
            .into_iter()
            .filter(|name| competing_families.contains(&type_family(name)))
            .collect()
    }
}

fn checked_sum_aliases(
    epoch: crate::sig::SignatureEpoch<'_>,
    candidates: &BTreeSet<QualifiedName>,
) -> Result<BTreeSet<QualifiedName>, String> {
    use crate::ast::Type;
    use crate::sig::{ContractKind, ContractSide};
    let mut sums = BTreeSet::new();
    let Some(package) = epoch.package else {
        return Ok(sums);
    };
    for name in candidates {
        if !epoch.get(name).is_some_and(|entry| {
            entry.side == ContractSide::Export && matches!(entry.kind, ContractKind::Alias { .. })
        }) {
            continue;
        }
        let module = package
            .module(&name.module_path)
            .expect("checked alias owner");
        let alias = module
            .scope
            .lookup(&name.leaf)
            .and_then(|id| crate::pass::resolve::declaration_by_id(&module.module, id))
            .and_then(|declaration| declaration.type_alias())
            .expect("checked alias declaration");
        if matches!(alias.body, Type::Sum { .. } | Type::Path { .. }) {
            let plan = crate::backends::boundary_facade::plan_checked_epoch_alias(
                package,
                module,
                alias,
                &BTreeSet::new(),
            )
            .map_err(|err| err.to_string())?;
            if super::emit::rows::is_sum(&plan) {
                sums.insert(name.clone());
            }
        }
    }
    Ok(sums)
}

/// Haskell carrier policy for one declaration in an already checked epoch.
fn checked_epoch_has_carrier(
    package: &Package<crate::pass::contract::Contract>,
    name: &crate::backends::boundary_facade::QualifiedTypeName,
) -> bool {
    use crate::ast::{Newtype, NewtypeHostSurface, Routed, Type};
    use crate::pass::contract::Contract;
    use std::borrow::Cow;
    use std::collections::{BTreeSet, HashMap};

    fn lookup<'a>(
        package: &'a Package<Contract>,
        owner: &str,
        name: &str,
    ) -> Option<&'a Newtype<Contract>> {
        let entry = package.module(owner)?;
        let id = entry.scope.lookup(name)?;
        crate::pass::resolve::declaration_by_id(&entry.module, id)?.newtype()
    }
    fn rebrand(package: &Package<Contract>, declaration: &Newtype<Contract>) -> Newtype<Routed> {
        let binders = declaration
            .type_params
            .iter()
            .chain(&declaration.existential_params)
            .map(|param| param.name.clone())
            .collect();
        let local = HashMap::new();
        let cross_module = HashMap::new();
        let aliases = crate::pass::typecheck_core::AliasCtx {
            local: &local,
            cross_module: &cross_module,
            type_interner: None,
            source_module: None,
            package: Some(package),
            binder_locals: Some(&binders),
        };
        let (payload, canonical) = crate::pass::typecheck_core::canonicalize_deep_for_comparison(
            &declaration.payload,
            &aliases,
            true,
        );
        assert!(
            canonical,
            "validated epoch nominal payload keeps exact identities"
        );
        let mut result = crate::ast::convert_newtype::<_, Routed>(declaration);
        result.payload = crate::ast::convert_type(&payload);
        result
    }
    fn opaque_surface(n: &Newtype<Routed>) -> bool {
        matches!(n.host_surface(), Some(surface) if !matches!(surface, NewtypeHostSurface::Both { .. }))
    }
    let owner = name.module_segments().join("/");
    let Some(declaration) = lookup(package, &owner, name.name()) else {
        return true;
    };
    let root = rebrand(package, declaration);
    if !root.type_params.is_empty() || !root.existential_params.is_empty() || opaque_surface(&root)
    {
        return true;
    }
    super::skin::newtype_is_recursive_with_resolver(
        &root,
        &owner,
        &|ty, referring| {
            let Type::Path { segments, .. } = ty else {
                return None;
            };
            let (leaf, prefix) = segments.split_last()?;
            let owner = if prefix.is_empty() {
                referring?.to_owned()
            } else {
                prefix
                    .iter()
                    .map(|segment| segment.as_str())
                    .collect::<Vec<_>>()
                    .join("/")
            };
            let declaration = lookup(package, &owner, leaf.as_str())?;
            Some((Cow::Owned(rebrand(package, declaration)), owner))
        },
        &|declaration, ty, _, _, _bound: &BTreeSet<String>| {
            let Type::Path { args, .. } = ty else {
                return None;
            };
            if args.len() != declaration.type_params.len() {
                return None;
            }
            let substitutions = declaration
                .type_params
                .iter()
                .zip(args)
                .map(|(param, arg)| (param.name.clone(), arg.clone()))
                .collect();
            Some(crate::pass::typecheck_core::subst_type(
                &declaration.payload,
                &substitutions,
            ))
        },
        &|_, declaration| opaque_surface(declaration),
    )
}

/// Collision-directed public module history over already validated epochs.
/// The input scan is conservative; only checked epoch facts become claims.
pub(crate) struct HaskellHistoryIndex {
    competing_nominals: BTreeSet<QualifiedName>,
    aliases: BTreeSet<QualifiedName>,
    alias_owners: BTreeSet<String>,
    owner_items: crate::backends::public_names::PublicNameHistory,
    candidates: BTreeMap<String, PublicNameClaim>,
    sites: BTreeMap<String, BoundaryFacadeSiteId>,
    selected: std::collections::BTreeSet<String>,
    history: crate::backends::public_names::PublicNameHistory,
    error: Option<String>,
}

impl HaskellHistoryIndex {
    pub(crate) fn new(
        package: &Package<Prime>,
        file: &SignatureFile<Surface>,
        namespace: &str,
    ) -> Self {
        let Potentials {
            claims: candidates,
            sites,
            aliases,
            nominals,
            ..
        } = collect_candidates(package, file, namespace);
        let competing_nominals = competing_nominals(&aliases, nominals);
        let selected = super::path_plan::CandidateIndex::new(candidates.values()).affected;
        Self {
            competing_nominals,
            alias_owners: aliases
                .iter()
                .map(|alias| alias.module_path.clone())
                .collect(),
            aliases,
            owner_items: Default::default(),
            candidates,
            sites,
            selected,
            history: crate::backends::public_names::PublicNameHistory::default(),
            error: None,
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: crate::sig::SignatureEpoch<'_>) {
        if self.error.is_some() || (self.selected.is_empty() && self.aliases.is_empty()) {
            return;
        }
        if let Err(error) = self.observe_checked(generation, epoch) {
            self.error = Some(error);
        }
    }

    fn observe_checked(
        &mut self,
        generation: u32,
        epoch: crate::sig::SignatureEpoch<'_>,
    ) -> Result<(), String> {
        use crate::backends::boundary_facade::{
            BoundaryNewtypeSurface, BoundaryNominalDeclaration, QualifiedTypeName,
            checked_epoch_nominal_dependencies, plan_checked_epoch_export, plan_checked_epoch_host,
            plan_checked_epoch_member,
        };
        use crate::sig::{ContractKind, ContractSide};
        use std::collections::BTreeSet;
        let rows = crate::backends::boundary_facade::checked_epoch_row_keys(epoch, &self.aliases);
        let sums = checked_sum_aliases(epoch, &self.aliases)?;
        if !self.aliases.is_empty() {
            let mut current = BTreeMap::new();
            let mut renewed = BTreeSet::new();
            let mut record = |source: &QualifiedName, claim: PublicNameClaim| {
                if epoch.reintroduced().contains(source) {
                    renewed.insert(claim.id.clone());
                }
                current.insert(claim.id.clone(), claim);
            };
            use super::row_names::{OwnerType, type_claim};
            for (name, keys) in &rows {
                record(
                    name,
                    type_claim(&name.module_path, &name.leaf, OwnerType::Row),
                );
                for key in keys {
                    record(
                        name,
                        super::row_names::selector_claim(&name.module_path, &name.leaf, key),
                    );
                }
            }
            for name in &sums {
                record(
                    name,
                    type_claim(&name.module_path, &name.leaf, OwnerType::Row),
                );
            }
            for (name, entry) in epoch.live() {
                if self.alias_owners.contains(&name.module_path)
                    && entry.side == ContractSide::Export
                    && matches!(entry.kind, ContractKind::Fn { .. })
                {
                    record(
                        name,
                        super::row_names::function_claim(&name.module_path, &name.leaf),
                    );
                }
            }
            let mut retained_claims = Vec::new();
            if !self.competing_nominals.is_empty() {
                for name in &self.competing_nominals {
                    let nominal = QualifiedTypeName::new(
                        name.module_path.split('/').map(str::to_owned).collect(),
                        &name.leaf,
                    )
                    .expect("qualified type");
                    if epoch.get(name).is_some_and(|entry| {
                        entry.side == ContractSide::Export
                            && matches!(entry.kind, ContractKind::Newtype { .. })
                    }) && epoch
                        .package
                        .is_some_and(|package| checked_epoch_has_carrier(package, &nominal))
                    {
                        record(
                            name,
                            type_claim(&name.module_path, &name.leaf, OwnerType::Nominal),
                        );
                    } else if epoch.retired().next().is_some()
                        && epoch
                            .retained_catalog()
                            .map_err(|err| err.to_string())?
                            .retained_public_newtypes
                            .contains_key(&nominal)
                    {
                        // A retired callback keeps this public carrier alive. Reintroducing
                        // its source name as a row does not restart the carrier's episode.
                        let claim = type_claim(&name.module_path, &name.leaf, OwnerType::Nominal);
                        retained_claims.push(claim);
                    }
                }
            }
            current.extend(
                retained_claims
                    .into_iter()
                    .map(|claim| (claim.id.clone(), claim)),
            );
            self.owner_items.record(generation, current, &renewed);
        }
        if self.selected.is_empty() {
            return Ok(());
        }
        let mut current = BTreeMap::new();
        for role in ["root", "interface"] {
            let id = identity(role, "");
            if self.selected.contains(&id) {
                current.insert(id.clone(), self.candidates[&id].clone());
            }
        }
        let live = epoch
            .live()
            .map(|(name, entry)| (name.clone(), entry.clone()))
            .collect::<BTreeMap<_, _>>();
        let needs_retained = self.selected.iter().any(|id| {
            id.starts_with("6:export")
                || id.starts_with("4:host")
                || id.starts_with("10:host-types")
                || id.starts_with("7:nominal")
                || self.sites.get(id).is_some_and(|site| {
                    matches!(site.owner(), BoundaryFacadeSiteOwner::HostFunction { .. })
                })
        });
        let needs_nominal = self.selected.iter().any(|id| id.starts_with("7:nominal"));
        let retained = if needs_retained && (needs_nominal || epoch.retired().next().is_some()) {
            Some(
                epoch
                    .retained_catalog()
                    .map_err(|error| error.to_string())?,
            )
        } else {
            None
        };
        if let Some(catalog) = &retained {
            for binding in catalog.bindings.values() {
                let owner = binding.name().module_segments().join("/");
                for role in ["host", "host-types"] {
                    let id = identity(role, &owner);
                    if self.selected.contains(&id) {
                        current.insert(id.clone(), self.candidates[&id].clone());
                    }
                }
            }
            for site in &catalog.sites {
                let owner = site.site.module_segments().join("/");
                for role in ["host", "host-types"] {
                    let id = identity(role, &owner);
                    if self.selected.contains(&id) {
                        current.insert(id.clone(), self.candidates[&id].clone());
                    }
                }
                for (nominal, declaration) in site.nominals.declarations() {
                    let BoundaryNominalDeclaration::Newtype { surface, .. } = declaration else {
                        continue;
                    };
                    if matches!(surface, BoundaryNewtypeSurface::Unexposed) {
                        continue;
                    }
                    let name = crate::sig::QualifiedName::new(
                        nominal.module_segments().join("/"),
                        nominal.name(),
                    );
                    let live_public = live.get(&name).is_some_and(|entry| {
                        entry.side == ContractSide::Export
                            && matches!(entry.kind, ContractKind::Newtype { .. })
                    });
                    if live_public {
                        continue;
                    }
                    let owner = nominal.module_segments().join("/");
                    for role in ["nominal", "export"] {
                        let id = identity(role, &owner);
                        if self.selected.contains(&id) {
                            current.insert(id.clone(), self.candidates[&id].clone());
                        }
                    }
                }
                let id = view_identity(&site.site);
                if !self.selected.contains(&id) {
                    continue;
                }
                let has_view = super::facade::plan_has_view_patterns(
                    &site.plan,
                    site.metadata.presentation().head_stages(),
                    &site.nominals,
                    &Default::default(),
                    |nominal| {
                        let name = crate::sig::QualifiedName::new(
                            nominal.module_segments().join("/"),
                            nominal.name(),
                        );
                        let live_public = live.get(&name).is_some_and(|entry| {
                            entry.side == ContractSide::Export
                                && matches!(entry.kind, ContractKind::Newtype { .. })
                        });
                        if live_public || catalog.live_reached.contains(nominal) {
                            epoch
                                .package
                                .is_some_and(|package| !checked_epoch_has_carrier(package, nominal))
                        } else {
                            false
                        }
                    },
                );
                if has_view {
                    current.insert(id.clone(), self.candidates[&id].clone());
                }
            }
        }
        let Some(package) = epoch.package else {
            self.history.record(generation, current, &BTreeSet::new());
            return Ok(());
        };
        // A semantic nominal-name catalog is only assembled for a selected
        // collision family. The declarations and bodies remain in the
        // already checked epoch package.
        let mut semantic_nominals = BTreeSet::new();
        if needs_nominal || self.sites.keys().any(|id| self.selected.contains(id)) {
            for (module, entry) in package.modules() {
                for item in &entry.module.items {
                    for_each_item_declaration(item, |declaration| {
                        let name = declaration
                            .newtype()
                            .filter(|n| n.host_surface().is_some())
                            .map(|n| n.name.as_str());
                        if let Some(name) = name
                            && let Some(qualified) = QualifiedTypeName::new(
                                module.split('/').map(str::to_owned).collect(),
                                name,
                            )
                        {
                            semantic_nominals.insert(qualified);
                        }
                    });
                }
            }
        }
        if needs_nominal {
            let mut exposed = semantic_nominals.clone();
            if let Some(catalog) = &retained {
                exposed.extend(catalog.live_reached.iter().cloned());
            }
            for nominal in exposed {
                let owner = nominal.module_segments().join("/");
                let is_newtype = package.module(&owner).is_some_and(|entry| {
                    let mut found = false;
                    for item in &entry.module.items {
                        for_each_item_declaration(item, |declaration| {
                            found |= declaration
                                .newtype()
                                .is_some_and(|n| n.name == nominal.name());
                        });
                    }
                    found
                });
                if is_newtype && checked_epoch_has_carrier(package, &nominal) {
                    let id = identity("nominal", &owner);
                    if self.selected.contains(&id) {
                        current.insert(id.clone(), self.candidates[&id].clone());
                    }
                }
            }
        }
        for (name, entry) in &live {
            if entry.side == ContractSide::Env
                && matches!(
                    entry.kind,
                    ContractKind::Fn { .. } | ContractKind::HostType { .. }
                )
            {
                for role in ["host", "host-types"] {
                    let id = identity(role, &name.module_path);
                    if self.selected.contains(&id) {
                        current.insert(id.clone(), self.candidates[&id].clone());
                    }
                }
            }
            if entry.side != ContractSide::Export {
                continue;
            }
            if let ContractKind::Newtype { surface, .. } = &entry.kind
                && !matches!(surface, crate::sig::PublicNewtypeSurface::Opaque)
            {
                let id = identity("member", &format!("{}/{}", name.module_path, name.leaf));
                if self.selected.contains(&id) {
                    current.insert(id.clone(), self.candidates[&id].clone());
                }
            }
            let owner_id = identity("export", &name.module_path);
            if !self.selected.contains(&owner_id) {
                continue;
            }
            let emits_owner = match &entry.kind {
                ContractKind::Alias { .. } => rows.contains_key(name) || sums.contains(name),
                ContractKind::Fn { .. } => true,
                ContractKind::Newtype { .. } => {
                    let nominal = QualifiedTypeName::new(
                        name.module_path.split('/').map(str::to_owned).collect(),
                        &name.leaf,
                    )
                    .expect("validated nominal identity");
                    checked_epoch_has_carrier(package, &nominal)
                }
                _ => false,
            };
            if emits_owner {
                current.insert(owner_id.clone(), self.candidates[&owner_id].clone());
            }
        }
        for (id, site) in &self.sites {
            if !self.selected.contains(id) {
                continue;
            }
            let owner = site.module_segments().join("/");
            let (name, side) = match site.owner() {
                BoundaryFacadeSiteOwner::ExportedFunction { name } => (name, ContractSide::Export),
                BoundaryFacadeSiteOwner::HostFunction { name } => (name, ContractSide::Env),
                BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
                | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. } => {
                    (newtype, ContractSide::Export)
                }
            };
            let key = crate::sig::QualifiedName::new(&owner, name);
            let Some(contract) = live.get(&key).filter(|entry| entry.side == side) else {
                continue;
            };
            let entry = package
                .module(&owner)
                .ok_or_else(|| format!("checked epoch lost callable owner `{owner}`"))?;
            let mut function = None;
            let mut host = None;
            let mut nominal = None;
            for item in &entry.module.items {
                for_each_item_declaration(item, |declaration| {
                    if let Some(found) = declaration.fn_def().filter(|found| found.name == *name) {
                        function = Some(found);
                    }
                    if let Some(found) = declaration.host_fn().filter(|found| found.name == *name) {
                        host = Some(found);
                    }
                    if let Some(found) = declaration.newtype().filter(|found| found.name == *name) {
                        nominal = Some(found);
                    }
                });
            }
            let plan = match site.owner() {
                BoundaryFacadeSiteOwner::ExportedFunction { .. }
                    if matches!(contract.kind, ContractKind::Fn { .. }) =>
                {
                    let function =
                        function.ok_or_else(|| format!("checked epoch lost callable `{key}`"))?;
                    plan_checked_epoch_export(package, function, &semantic_nominals)
                        .map_err(|error| error.to_string())?
                }
                BoundaryFacadeSiteOwner::HostFunction { .. }
                    if matches!(contract.kind, ContractKind::Fn { .. }) =>
                {
                    let host =
                        host.ok_or_else(|| format!("checked epoch lost host callable `{key}`"))?;
                    plan_checked_epoch_host(package, host, &semantic_nominals)
                        .map_err(|error| error.to_string())?
                }
                BoundaryFacadeSiteOwner::NewtypeConstructor { member, .. }
                    if matches!(contract.kind, ContractKind::Newtype { .. }) =>
                {
                    let nominal =
                        nominal.ok_or_else(|| format!("checked epoch lost nominal `{key}`"))?;
                    if !nominal.constructor.vis.is_exported() || nominal.constructor.name != *member
                    {
                        continue;
                    }
                    plan_checked_epoch_member(package, &owner, nominal, true, &semantic_nominals)?
                }
                BoundaryFacadeSiteOwner::NewtypeProjector { member, .. }
                    if matches!(contract.kind, ContractKind::Newtype { .. }) =>
                {
                    let nominal =
                        nominal.ok_or_else(|| format!("checked epoch lost nominal `{key}`"))?;
                    if !nominal.projector.vis.is_exported() || nominal.projector.name != *member {
                        continue;
                    }
                    plan_checked_epoch_member(package, &owner, nominal, false, &semantic_nominals)?
                }
                _ => continue,
            };
            let dependencies =
                checked_epoch_nominal_dependencies(package, site, plan.plan(), &semantic_nominals)
                    .map_err(|error| error.to_string())?;
            let aliases = if rows.is_empty() {
                Default::default()
            } else {
                crate::backends::boundary_facade::project_checked_epoch_callable_aliases(
                    package,
                    site,
                    plan.plan(),
                    |alias| {
                        rows.contains_key(&QualifiedName::new(
                            alias.module_segments().join("/"),
                            alias.name(),
                        ))
                    },
                )
            };
            let has_view = super::facade::plan_has_view_patterns(
                plan.plan(),
                plan.head_stages(),
                &dependencies,
                &aliases,
                |nominal| !checked_epoch_has_carrier(package, nominal),
            );
            if has_view {
                current.insert(id.clone(), self.candidates[id].clone());
            }
        }
        let mut renewed: BTreeSet<String> = self
            .sites
            .iter()
            .filter_map(|(id, site)| {
                let name = match site.owner() {
                    BoundaryFacadeSiteOwner::ExportedFunction { name }
                    | BoundaryFacadeSiteOwner::HostFunction { name } => name,
                    BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
                    | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. } => newtype,
                };
                let key = crate::sig::QualifiedName::new(site.module_segments().join("/"), name);
                (epoch.reintroduced().contains(&key) && current.contains_key(id))
                    .then(|| id.clone())
            })
            .collect();
        for name in epoch.reintroduced() {
            let id = identity("member", &format!("{}/{}", name.module_path, name.leaf));
            if self.selected.contains(&id) && current.contains_key(&id) {
                renewed.insert(id);
            }
        }
        self.history.record(generation, current, &renewed);
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<super::HaskellPublicHistory, String> {
        if let Some(error) = self.error {
            Err(error)
        } else {
            Ok(super::HaskellPublicHistory {
                modules: self.history.finish(),
                owner_items: self.owner_items.finish(),
            })
        }
    }
}
