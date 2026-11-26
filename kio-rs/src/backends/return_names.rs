//! Semantic returned-object claims shared by host backends.
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteOwner, PreparedBoundaryCallableSites, QualifiedTypeName,
};
use crate::backends::public_names::{
    PublicNameClaim, PublicNameDelta, PublicNameHistory, allocate_public_names,
};
use crate::sig::{ContractKind, ContractSide};
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub(crate) enum ReturnNameRole {
    Module,
    Function,
    Nominal,
    Member,
}

/// Native identifier spelling and equivalence for a returned object.
#[derive(Clone, Copy)]
pub(crate) struct ReturnNamePolicy {
    pub preferred: fn(ReturnNameRole, &str) -> String,
    pub family: fn(&str) -> String,
    pub key: fn(&str) -> String,
    pub fallback: fn(&str, usize) -> Option<String>,
    pub reserved: fn() -> BTreeMap<String, BTreeSet<String>>,
}

fn module_id(path: &str) -> String {
    format!("module:{path}")
}
fn function_id(owner: &str, leaf: &str) -> String {
    format!("fn:{owner}:{leaf}")
}
fn nominal_id(owner: &str, leaf: &str) -> String {
    format!("type:{owner}:{leaf}")
}
fn alias_id(owner: &str, leaf: &str) -> String {
    format!("row-alias:{owner}:{leaf}")
}
fn member_id(owner: &str, ty: &str, role: &str, leaf: &str) -> String {
    format!("member:{owner}:{ty}:{role}:{leaf}")
}
pub(crate) fn module_scope(owner: &str) -> String {
    format!("module-scope:{owner}")
}
pub(crate) fn member_scope(owner: &str, ty: &str) -> String {
    format!("member-scope:{owner}:{ty}")
}
fn insert(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    id: String,
    scope: String,
    source: &str,
    is_module: bool,
    role: ReturnNameRole,
    policy: ReturnNamePolicy,
) {
    let claim = PublicNameClaim {
        id: id.clone(),
        scope,
        preferred: (policy.preferred)(role, source),
        is_module,
        is_source: true,
        forbidden_keys: std::collections::BTreeSet::new(),
    };
    if let Some(old) = claims.insert(id, claim.clone()) {
        assert_eq!(old, claim);
    }
}
fn add_owner(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    owner: &str,
    policy: ReturnNamePolicy,
) {
    let mut parent = String::new();
    for segment in owner.split('/') {
        let path = if parent.is_empty() {
            segment.to_owned()
        } else {
            format!("{parent}/{segment}")
        };
        insert(
            claims,
            module_id(&path),
            module_scope(&parent),
            segment,
            true,
            ReturnNameRole::Module,
            policy,
        );
        parent = path;
    }
}
#[cfg(feature = "cli")]
pub(crate) fn module_owner_claims(
    owner: &str,
    policy: ReturnNamePolicy,
) -> BTreeMap<String, PublicNameClaim> {
    let mut claims = BTreeMap::new();
    add_owner(&mut claims, owner, policy);
    claims
}
fn add_fn(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    owner: &str,
    leaf: &str,
    policy: ReturnNamePolicy,
) {
    add_owner(claims, owner, policy);
    insert(
        claims,
        function_id(owner, leaf),
        module_scope(owner),
        leaf,
        false,
        ReturnNameRole::Function,
        policy,
    );
}
fn add_type(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    owner: &str,
    ty: &str,
    policy: ReturnNamePolicy,
) {
    add_owner(claims, owner, policy);
    insert(
        claims,
        nominal_id(owner, ty),
        module_scope(owner),
        ty,
        false,
        ReturnNameRole::Nominal,
        policy,
    );
}
fn add_alias(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    owner: &str,
    leaf: &str,
    policy: ReturnNamePolicy,
) {
    add_owner(claims, owner, policy);
    insert(
        claims,
        alias_id(owner, leaf),
        module_scope(owner),
        leaf,
        false,
        ReturnNameRole::Nominal,
        policy,
    );
}
fn add_member(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    owner: &str,
    ty: &str,
    role: &str,
    leaf: &str,
    policy: ReturnNamePolicy,
) {
    insert(
        claims,
        member_id(owner, ty, role, leaf),
        member_scope(owner, ty),
        leaf,
        false,
        ReturnNameRole::Member,
        policy,
    );
}

pub(crate) struct ReturnNames {
    names: BTreeMap<String, String>,
}
impl ReturnNames {
    pub(crate) fn host(
        prepared: &PreparedBoundaryCallableSites,
        history: &[PublicNameDelta],
        policy: ReturnNamePolicy,
        claims: BTreeMap<String, PublicNameClaim>,
    ) -> Result<Self, String> {
        Self::host_impl(prepared, history, policy, false, claims)
    }

    pub(crate) fn host_with_retained(
        prepared: &PreparedBoundaryCallableSites,
        history: &[PublicNameDelta],
        policy: ReturnNamePolicy,
    ) -> Result<Self, String> {
        Self::host_impl(prepared, history, policy, true, BTreeMap::new())
    }

    fn host_impl(
        prepared: &PreparedBoundaryCallableSites,
        history: &[PublicNameDelta],
        policy: ReturnNamePolicy,
        retained: bool,
        mut claims: BTreeMap<String, PublicNameClaim>,
    ) -> Result<Self, String> {
        for site in prepared
            .sites()
            .filter(|site| retained || site.execution().is_some())
        {
            if let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() {
                add_fn(
                    &mut claims,
                    &site.site().module_segments().join("/"),
                    name,
                    policy,
                );
            }
        }
        let names = allocate_public_names(
            &claims.into_values().collect::<Vec<_>>(),
            history,
            &(policy.reserved)(),
            policy.family,
            policy.key,
            policy.fallback,
        )?;
        Ok(Self { names })
    }
    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn new(
        prepared: &PreparedBoundaryCallableSites,
        history: &[PublicNameDelta],
        policy: ReturnNamePolicy,
    ) -> Result<Self, String> {
        Self::with_aliases(prepared, std::iter::empty(), history, policy)
    }

    pub(crate) fn with_aliases<'a>(
        prepared: &PreparedBoundaryCallableSites,
        aliases: impl IntoIterator<Item = &'a QualifiedTypeName>,
        history: &[PublicNameDelta],
        policy: ReturnNamePolicy,
    ) -> Result<Self, String> {
        let claims = Self::current_claims(prepared, aliases, std::iter::empty(), policy);
        let names = allocate_public_names(
            &claims.into_values().collect::<Vec<_>>(),
            history,
            &(policy.reserved)(),
            policy.family,
            policy.key,
            policy.fallback,
        )?;
        Ok(Self { names })
    }
    pub(crate) fn current_claims<'a>(
        prepared: &PreparedBoundaryCallableSites,
        aliases: impl IntoIterator<Item = &'a QualifiedTypeName>,
        extra_module_owners: impl IntoIterator<Item = &'a str>,
        policy: ReturnNamePolicy,
    ) -> BTreeMap<String, PublicNameClaim> {
        let mut claims = BTreeMap::new();
        for alias in aliases {
            add_alias(
                &mut claims,
                &alias.module_segments().join("/"),
                alias.name(),
                policy,
            );
        }
        for ty in prepared.public_newtypes() {
            add_type(
                &mut claims,
                &ty.name().module_segments().join("/"),
                ty.name().name(),
                policy,
            );
        }
        for site in prepared.sites().filter(|site| site.execution().is_some()) {
            let owner = site.site().module_segments().join("/");
            match site.site().owner() {
                BoundaryFacadeSiteOwner::ExportedFunction { name } => {
                    add_fn(&mut claims, &owner, name, policy)
                }
                BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member } => {
                    add_member(&mut claims, &owner, newtype, "ctor", member, policy)
                }
                BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                    add_member(&mut claims, &owner, newtype, "projector", member, policy)
                }
                BoundaryFacadeSiteOwner::HostFunction { .. } => {}
            }
        }
        for owner in extra_module_owners {
            add_owner(&mut claims, owner, policy);
        }
        claims
    }

    pub(crate) fn from_allocated(names: BTreeMap<String, String>) -> Self {
        Self { names }
    }

    pub(crate) fn module_path(&self, owner: &str) -> Vec<String> {
        let mut path = String::new();
        owner
            .split('/')
            .map(|segment| {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(segment);
                self.names[&module_id(&path)].clone()
            })
            .collect()
    }
    pub(crate) fn claim(&self, id: &str) -> &str {
        &self.names[id]
    }

    pub(crate) fn function(&self, owner: &str, leaf: &str) -> &str {
        &self.names[&function_id(owner, leaf)]
    }
    pub(crate) fn nominal(&self, owner: &str, ty: &str) -> &str {
        &self.names[&nominal_id(owner, ty)]
    }
    pub(crate) fn alias(&self, owner: &str, leaf: &str) -> &str {
        &self.names[&alias_id(owner, leaf)]
    }
    pub(crate) fn member(&self, owner: &str, ty: &str, role: &str, leaf: &str) -> &str {
        &self.names[&member_id(owner, ty, role, leaf)]
    }
}

#[derive(Clone, Copy)]
pub(crate) enum SourceDeclaration<'a> {
    Function {
        leaf: &'a str,
    },
    Nominal {
        leaf: &'a str,
        constructor: Option<&'a str>,
        projector: Option<&'a str>,
    },
}

pub(crate) struct ProjectedClaims {
    pub(crate) claims: BTreeMap<String, PublicNameClaim>,
    pub(crate) direct: BTreeSet<String>,
}

type ClaimSelection = fn(&[&PublicNameClaim]) -> BTreeSet<(String, String)>;

type SourceProjection = for<'a> fn(&str, SourceDeclaration<'a>) -> ProjectedClaims;
type AliasSelection = fn(
    crate::sig::SignatureEpoch<'_>,
    &BTreeSet<crate::sig::QualifiedName>,
) -> BTreeSet<crate::sig::QualifiedName>;

fn project_source(
    owner: &str,
    source: SourceDeclaration<'_>,
    policy: ReturnNamePolicy,
    projection: Option<SourceProjection>,
) -> ProjectedClaims {
    if let Some(project) = projection {
        return project(owner, source);
    }
    let mut claims = BTreeMap::new();
    match source {
        SourceDeclaration::Function { leaf } => add_fn(&mut claims, owner, leaf, policy),
        SourceDeclaration::Nominal {
            leaf,
            constructor,
            projector,
        } => {
            add_type(&mut claims, owner, leaf, policy);
            for (role, member) in [("ctor", constructor), ("projector", projector)] {
                if let Some(member) = member {
                    add_member(&mut claims, owner, leaf, role, member, policy);
                }
            }
        }
    }
    let direct = claims
        .keys()
        .filter(|id| !id.starts_with("module:"))
        .cloned()
        .collect();
    ProjectedClaims { claims, direct }
}

type RoleClaims = fn(&str, &str) -> BTreeMap<String, PublicNameClaim>;

#[derive(Clone, Copy)]
enum HistorySide {
    Export,
    Host(RoleClaims),
    HostWithRetained,
}

impl HistorySide {
    fn contract_side(self) -> ContractSide {
        match self {
            Self::Export => ContractSide::Export,
            Self::Host(_) | Self::HostWithRetained => ContractSide::Env,
        }
    }
}

pub(crate) struct ReturnNameHistory {
    policy: ReturnNamePolicy,
    projection: Option<SourceProjection>,
    side: HistorySide,
    error: Option<String>,
    selected: BTreeSet<(String, String)>,
    sources: BTreeSet<crate::sig::QualifiedName>,
    alias_selection: Option<AliasSelection>,
    history: PublicNameHistory,
}
impl ReturnNameHistory {
    #[cfg(feature = "cli")]
    pub(crate) fn new<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self::for_side(package, file, policy, HistorySide::Export, None, None, None)
    }

    pub(crate) fn with_row_aliases<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
        alias_selection: AliasSelection,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self::for_side(
            package,
            file,
            policy,
            HistorySide::Export,
            None,
            None,
            Some(alias_selection),
        )
    }

    pub(crate) fn host<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
        role_claims: RoleClaims,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self::for_side(
            package,
            file,
            policy,
            HistorySide::Host(role_claims),
            None,
            None,
            None,
        )
    }

    pub(crate) fn host_retained<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self::for_side(
            package,
            file,
            policy,
            HistorySide::HostWithRetained,
            None,
            None,
            None,
        )
    }

    #[cfg(feature = "cli")]
    pub(crate) fn with_projection<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
        projection: SourceProjection,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self::for_side(
            package,
            file,
            policy,
            HistorySide::Export,
            Some(projection),
            None,
            None,
        )
    }

    #[cfg(feature = "cli")]
    pub(crate) fn host_with_claim_selection<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
        projection: SourceProjection,
        select: ClaimSelection,
        role_claims: RoleClaims,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self::for_side(
            package,
            file,
            policy,
            HistorySide::Host(role_claims),
            Some(projection),
            Some(select),
            None,
        )
    }

    fn for_side<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
        policy: ReturnNamePolicy,
        side: HistorySide,
        projection: Option<SourceProjection>,
        select: Option<ClaimSelection>,
        alias_selection: Option<AliasSelection>,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        use crate::ast::{SigItem, TypeRecMember};
        use crate::sig::QualifiedName;
        let host = side.contract_side() == ContractSide::Env;
        let mut sources = BTreeMap::<QualifiedName, BTreeMap<String, PublicNameClaim>>::new();
        let mut add = |name: QualifiedName, claims: BTreeMap<String, PublicNameClaim>| {
            sources.entry(name).or_default().extend(claims);
        };
        let bridged = crate::pass::resolve::bridged_module_paths(package);
        for (owner, entry) in package.modules() {
            if !bridged.contains(owner) {
                continue;
            }
            for item in &entry.module.items {
                crate::pass::resolve::for_each_item_declaration(item, |declaration| {
                    if host {
                        if let Some(function) = declaration.host_fn() {
                            let claims = project_source(
                                owner,
                                SourceDeclaration::Function {
                                    leaf: &function.name,
                                },
                                policy,
                                projection,
                            )
                            .claims;
                            add(QualifiedName::new(owner, &function.name), claims);
                        }
                        if let HistorySide::Host(role_claims) = side
                            && let Some(binding) =
                                declaration.host_type().filter(|ty| ty.role.is_some())
                        {
                            add(
                                QualifiedName::new(owner, &binding.name),
                                role_claims(owner, &binding.name),
                            );
                        }
                        return;
                    }
                    if let Some(function) = declaration.fn_def().filter(|f| f.vis.is_exported()) {
                        let claims = project_source(
                            owner,
                            SourceDeclaration::Function {
                                leaf: &function.name,
                            },
                            policy,
                            projection,
                        )
                        .claims;
                        add(QualifiedName::new(owner, &function.name), claims);
                    }
                    if let Some(n) = declaration.newtype().filter(|n| n.is_host_exported()) {
                        let claims = project_source(
                            owner,
                            SourceDeclaration::Nominal {
                                leaf: &n.name,
                                constructor: Some(&n.constructor.name),
                                projector: Some(&n.projector.name),
                            },
                            policy,
                            projection,
                        )
                        .claims;
                        add(QualifiedName::new(owner, &n.name), claims);
                    }
                    if alias_selection.is_some()
                        && let Some(alias) = declaration
                            .type_alias()
                            .filter(|alias| alias.vis.is_exported())
                    {
                        let mut claims = BTreeMap::new();
                        add_alias(&mut claims, owner, &alias.name, policy);
                        add(QualifiedName::new(owner, &alias.name), claims);
                    }
                });
            }
        }
        for version in &file.versions {
            for section in version.with.iter().chain(
                version
                    .breaking
                    .iter()
                    .chain(&version.nonbreaking)
                    .flat_map(|set| set.add.iter().chain(&set.modify)),
            ) {
                let owner = section
                    .path
                    .segments
                    .iter()
                    .map(|part| part.name.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                for item in &section.items {
                    if alias_selection.is_some() {
                        let mut alias = |leaf: &str| {
                            let mut claims = BTreeMap::new();
                            add_alias(&mut claims, &owner, leaf, policy);
                            add(QualifiedName::new(&owner, leaf), claims);
                        };
                        match item {
                            SigItem::TypeAlias(item) => alias(&item.name),
                            SigItem::TypeRecGroup(group) => {
                                for member in &group.members {
                                    if let TypeRecMember::TypeAlias(item) = member {
                                        alias(&item.name);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let mut newtype = |n: &crate::ast::Newtype<crate::ast::Surface>| {
                        let name = QualifiedName::new(&owner, &n.name);
                        let claims = project_source(
                            &owner,
                            SourceDeclaration::Nominal {
                                leaf: &n.name,
                                constructor: Some(&n.constructor.name),
                                projector: Some(&n.projector.name),
                            },
                            policy,
                            projection,
                        )
                        .claims;
                        add(name, claims);
                    };
                    match item {
                        SigItem::HostFn(f) if host => {
                            let claims = project_source(
                                &owner,
                                SourceDeclaration::Function { leaf: &f.name },
                                policy,
                                projection,
                            )
                            .claims;
                            add(QualifiedName::new(&owner, &f.name), claims);
                        }
                        SigItem::HostType(binding) if binding.role.is_some() => {
                            if let HistorySide::Host(role_claims) = side {
                                add(
                                    QualifiedName::new(&owner, &binding.name),
                                    role_claims(&owner, &binding.name),
                                );
                            }
                        }
                        _ if host => {}
                        SigItem::ExportFn(f) => {
                            let name = QualifiedName::new(&owner, &f.function.name);
                            let claims = project_source(
                                &owner,
                                SourceDeclaration::Function {
                                    leaf: &f.function.name,
                                },
                                policy,
                                projection,
                            )
                            .claims;
                            add(name, claims);
                        }
                        SigItem::Newtype(n) => newtype(n),
                        SigItem::TypeRecGroup(group) => {
                            for member in &group.members {
                                if let TypeRecMember::Newtype(n) = member {
                                    newtype(n);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let selected = if let Some(select) = select {
            let claims = sources
                .values()
                .flat_map(|claims| claims.values())
                .collect::<Vec<_>>();
            select(&claims)
        } else {
            let mut groups = BTreeMap::<(String, String), BTreeSet<String>>::new();
            let reserved = (policy.reserved)();
            let mut selected = BTreeSet::new();
            for claim in sources.values().flat_map(|claims| claims.values()) {
                let group = (claim.scope.clone(), (policy.family)(&claim.preferred));
                if reserved
                    .get(&claim.scope)
                    .is_some_and(|names| names.contains(&(policy.key)(&claim.preferred)))
                {
                    selected.insert(group.clone());
                }
                groups.entry(group).or_default().insert(claim.id.clone());
            }
            selected.extend(
                groups
                    .into_iter()
                    .filter_map(|(group, ids)| (ids.len() > 1).then_some(group)),
            );
            selected
        };
        let sources = sources
            .into_iter()
            .filter_map(|(source, claims)| {
                claims
                    .values()
                    .any(|claim| {
                        selected.contains(&(claim.scope.clone(), (policy.family)(&claim.preferred)))
                    })
                    .then_some(source)
            })
            .collect();
        Self {
            policy,
            projection,
            side,
            error: None,
            selected,
            sources,
            alias_selection,
            history: PublicNameHistory::default(),
        }
    }
    pub(crate) fn observe(&mut self, generation: u32, epoch: crate::sig::SignatureEpoch<'_>) {
        if self.selected.is_empty() || self.error.is_some() {
            return;
        }
        let mut claims = BTreeMap::new();
        let mut renewed = BTreeSet::new();
        let aliases = self
            .alias_selection
            .map(|select| select(epoch, &self.sources));
        for name in &self.sources {
            let Some(entry) = epoch
                .get(name)
                .filter(|entry| entry.side == self.side.contract_side())
            else {
                continue;
            };
            if let HistorySide::Host(role_claims) = self.side
                && matches!(&entry.kind, ContractKind::HostType { role: Some(_), .. })
            {
                let adapters = role_claims(&name.module_path, &name.leaf);
                if epoch.reintroduced().contains(name) {
                    renewed.extend(adapters.keys().cloned());
                }
                claims.extend(adapters);
                continue;
            }
            if matches!(entry.kind, ContractKind::Alias { .. }) {
                if aliases
                    .as_ref()
                    .is_some_and(|aliases| aliases.contains(name))
                {
                    add_alias(&mut claims, &name.module_path, &name.leaf, self.policy);
                    if epoch.reintroduced().contains(name) {
                        renewed.insert(alias_id(&name.module_path, &name.leaf));
                    }
                }
                continue;
            }
            let Some(source) = source_declaration(&entry.kind, &name.leaf) else {
                continue;
            };
            let projected = project_source(&name.module_path, source, self.policy, self.projection);
            if epoch.reintroduced().contains(name) {
                renewed.extend(projected.direct);
            }
            claims.extend(projected.claims);
        }
        if matches!(self.side, HistorySide::HostWithRetained) && epoch.retired().next().is_some() {
            let catalog = match epoch.retained_catalog() {
                Ok(catalog) => catalog,
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            };
            for site in &catalog.sites {
                if let BoundaryFacadeSiteOwner::HostFunction { name } = site.site.owner() {
                    add_fn(
                        &mut claims,
                        &site.site.module_segments().join("/"),
                        name,
                        self.policy,
                    );
                }
            }
        }
        claims.retain(|_, claim| {
            self.selected
                .contains(&(claim.scope.clone(), (self.policy.family)(&claim.preferred)))
        });
        self.history.record(generation, claims, &renewed);
    }
    pub(crate) fn finish(self) -> Vec<PublicNameDelta> {
        assert!(
            self.error.is_none(),
            "retained history requires checked finish"
        );
        self.history.finish()
    }

    pub(crate) fn finish_checked(self) -> Result<Vec<PublicNameDelta>, String> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.history.finish()),
        }
    }
}
#[cfg(feature = "cli")]
pub(crate) fn checked_export_claims(
    entry: &crate::sig::ContractEntry,
    policy: ReturnNamePolicy,
) -> Option<ProjectedClaims> {
    if entry.side != ContractSide::Export {
        return None;
    }
    let source = source_declaration(&entry.kind, &entry.name.leaf)?;
    Some(project_source(
        &entry.name.module_path,
        source,
        policy,
        None,
    ))
}

fn source_declaration<'a>(kind: &'a ContractKind, leaf: &'a str) -> Option<SourceDeclaration<'a>> {
    match kind {
        ContractKind::Fn { .. } => Some(SourceDeclaration::Function { leaf }),
        ContractKind::Newtype { surface, .. } => {
            let (constructor, projector) = surface.member_names();
            Some(SourceDeclaration::Nominal {
                leaf,
                constructor,
                projector,
            })
        }
        _ => None,
    }
}
