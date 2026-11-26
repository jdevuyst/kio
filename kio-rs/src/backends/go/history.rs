//! Historical allocation of Go receiver selectors and host callback methods.
#[cfg(feature = "cli")]
use crate::backends::boundary_facade::{
    BoundaryAliasUse, BoundaryAliasUses, BoundaryFacadeSiteId, BoundaryNominalDependencies,
    PreparedBoundaryAlias, QualifiedTypeName, prepare_checked_epoch_alias,
    prepare_checked_epoch_alias_argument, prepare_retained_alias_argument,
    project_checked_epoch_declared_aliases, retained_alias_matches,
};
use crate::backends::public_names::{
    PublicNameClaim, PublicNameDelta, allocate_public_names_by_claim,
};
use crate::backends::return_names::{ReturnNamePolicy, ReturnNameRole};
use std::collections::{BTreeMap, BTreeSet};

fn preferred(_role: ReturnNameRole, source: &str) -> String {
    let source = source.trim_start_matches('_');
    if source.is_empty() {
        return "Kio".to_owned();
    }
    let mut name = crate::backends::public_names::host_name_core(source);
    name[..1].make_ascii_uppercase();
    name
}

pub(super) fn host_type_component(source: &str) -> String {
    preferred(ReturnNameRole::Nominal, source)
}

fn family(name: &str) -> String {
    name.trim_end_matches('_').to_owned()
}

fn key(name: &str) -> String {
    name.to_owned()
}

fn fallback(name: &str, ordinal: usize) -> Option<String> {
    Some(format!("{name}{}", "_".repeat(ordinal.checked_add(1)?)))
}

fn reserved() -> BTreeMap<String, BTreeSet<String>> {
    BTreeMap::new()
}

pub(super) const RECEIVER_POLICY: ReturnNamePolicy = ReturnNamePolicy {
    preferred,
    family,
    key,
    fallback,
    reserved,
};

const HOST_SCOPE: &str = "go-host-methods";
const HOST_ID_PREFIX: &str = "go-host:";
use crate::backends::skin::FfiDir;

fn host_role_claim(module: &str, leaf: &str, direction: FfiDir) -> PublicNameClaim {
    let suffix = crate::backends::public_names::role_adapter_suffix(direction);
    let mut claim = host_claim(module, leaf);
    claim.id = format!("{HOST_ID_PREFIX}{module}.{leaf}:{suffix}");
    claim
        .preferred
        .push_str(&preferred(ReturnNameRole::Function, suffix));
    claim.is_source = false;
    claim
}

pub(super) fn host_role_claims(module: &str, leaf: &str) -> [PublicNameClaim; 2] {
    [
        host_role_claim(module, leaf, FfiDir::In),
        host_role_claim(module, leaf, FfiDir::Out),
    ]
}

fn host_id(module: &str, leaf: &str) -> String {
    format!("{HOST_ID_PREFIX}{module}.{leaf}")
}

pub(super) fn host_claim(module: &str, leaf: &str) -> PublicNameClaim {
    PublicNameClaim {
        id: host_id(module, leaf),
        scope: HOST_SCOPE.to_owned(),
        preferred: preferred(ReturnNameRole::Function, leaf),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

fn host_fallback_base(claim: &PublicNameClaim) -> String {
    let owner = claim
        .id
        .strip_prefix(HOST_ID_PREFIX)
        .and_then(|identity| identity.rsplit_once('.'))
        .expect("Go Host claims retain their qualified owner")
        .0;
    let context: String = owner
        .split('/')
        .map(|part| preferred(ReturnNameRole::Function, part))
        .collect();
    format!("{context}{}", claim.preferred)
}

#[cfg(any(feature = "cli", test))]
fn select_host_claims(claims: &[&PublicNameClaim]) -> BTreeSet<(String, String)> {
    let mut preferred_counts = BTreeMap::<&str, usize>::new();
    let mut preferred_families = BTreeMap::<&str, Vec<&PublicNameClaim>>::new();
    for &claim in claims {
        *preferred_counts.entry(&claim.preferred).or_default() += 1;
        preferred_families
            .entry(claim.preferred.trim_end_matches('_'))
            .or_default()
            .push(claim);
    }

    let mut selected = BTreeSet::new();
    let mut pending = preferred_counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(name, _)| family(name))
        .collect::<Vec<_>>();
    // A contextual fallback can block a later preferred spelling or be
    // blocked by a contemporaneous one. Follow their families transitively.
    while let Some(stem) = pending.pop() {
        let Some(blockers) = preferred_families.get(stem.as_str()) else {
            continue;
        };
        if selected.insert((HOST_SCOPE.to_owned(), stem)) {
            pending.extend(
                blockers
                    .iter()
                    .map(|claim| family(&host_fallback_base(claim))),
            );
        }
    }
    selected
}

#[cfg(feature = "cli")]
fn project_host_claim(
    owner: &str,
    source: crate::backends::return_names::SourceDeclaration<'_>,
) -> crate::backends::return_names::ProjectedClaims {
    use crate::backends::return_names::{ProjectedClaims, SourceDeclaration};

    let SourceDeclaration::Function { leaf } = source else {
        unreachable!("Go Host methods project only host functions")
    };
    let claim = host_claim(owner, leaf);
    ProjectedClaims {
        direct: BTreeSet::from([claim.id.clone()]),
        claims: BTreeMap::from([(claim.id.clone(), claim)]),
    }
}

#[derive(Default)]
pub(super) struct HostMethods(BTreeMap<String, String>);

impl HostMethods {
    pub(super) fn get(&self, module: &str, leaf: &str) -> &str {
        &self.0[&host_id(module, leaf)]
    }

    pub(super) fn role_names(&self, module: &str, leaf: &str) -> [String; 2] {
        host_role_claims(module, leaf)
            .map(|claim| self.0.get(&claim.id).cloned().unwrap_or(claim.preferred))
    }

    pub(super) fn allocate(
        current: BTreeMap<String, PublicNameClaim>,
        history: &[PublicNameDelta],
    ) -> Result<Self, String> {
        // A fallback includes the owner and can collide with a different
        // method's preferred name. All methods share one native selector scope.
        let names = allocate_public_names_by_claim(
            &current.into_values().collect::<Vec<_>>(),
            history,
            &BTreeMap::new(),
            |_| String::new(),
            key,
            |claim, ordinal| {
                Some(format!(
                    "{}{}",
                    host_fallback_base(claim),
                    "_".repeat(ordinal)
                ))
            },
            |_, _| true,
        )?;
        Ok(Self(names))
    }
}

pub(super) fn source_alias_claim(owner: &str, leaf: &str) -> PublicNameClaim {
    PublicNameClaim {
        id: format!("go-source-alias:{owner}.{leaf}"),
        scope: "go-package".to_owned(),
        preferred: preferred(ReturnNameRole::Nominal, leaf),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

const MODULE_TYPE_ID_PREFIX: &str = "go-module-type:";

pub(super) fn receiver_type_claim(module: &str, nominal: Option<&str>) -> PublicNameClaim {
    match nominal {
        Some(leaf) => {
            let mut claim = source_alias_claim(module, leaf);
            claim.id = format!("go-operations-type:{module}.{leaf}");
            claim.preferred.push_str("Operations");
            claim.is_source = false;
            claim
        }
        None => {
            let leaf = module
                .rsplit('/')
                .next()
                .expect("a source module has a leaf");
            let mut claim = source_alias_claim(module, leaf);
            claim.id = format!("{MODULE_TYPE_ID_PREFIX}{module}");
            claim.is_module = true;
            claim
        }
    }
}

#[cfg(feature = "cli")]
pub(super) fn receiver_type_claims(
    module: &str,
    nominal: Option<&str>,
) -> impl Iterator<Item = PublicNameClaim> {
    module
        .match_indices('/')
        .map(|(end, _)| &module[..end])
        .chain(std::iter::once(module))
        .map(|owner| receiver_type_claim(owner, None))
        .chain(nominal.map(|leaf| receiver_type_claim(module, Some(leaf))))
}

const NOMINAL_CARRIER_ID_PREFIX: &str = "go-nominal-carrier:";

pub(super) fn nominal_carrier_claim(owner: &str, leaf: &str) -> PublicNameClaim {
    PublicNameClaim {
        id: format!("{NOMINAL_CARRIER_ID_PREFIX}{owner}.{leaf}"),
        ..source_alias_claim(owner, leaf)
    }
}

pub(super) fn host_carrier_claims(owner: &str, leaf: &str) -> [PublicNameClaim; 2] {
    let alias = source_alias_claim(owner, leaf);
    [
        PublicNameClaim {
            id: format!("go-host-carrier:{owner}.{leaf}"),
            ..alias.clone()
        },
        PublicNameClaim {
            id: format!("go-host-native:{owner}.{leaf}"),
            preferred: format!("Unsafe{}FromNative", alias.preferred),
            is_source: false,
            ..alias
        },
    ]
}

pub(super) fn host_view_claim(owner: &str, leaf: &str) -> PublicNameClaim {
    PublicNameClaim {
        id: format!("go-host-view:{owner}.{leaf}"),
        scope: crate::backends::return_names::module_scope(owner),
        preferred: format!("{}View", preferred(ReturnNameRole::Nominal, leaf)),
        is_module: false,
        is_source: false,
        forbidden_keys: BTreeSet::new(),
    }
}

pub(super) fn source_alias_case_claim(
    root: &PublicNameClaim,
    index: u64,
    suffix: &str,
    constructor: bool,
) -> PublicNameClaim {
    let role = if constructor { "New" } else { "" };
    PublicNameClaim {
        id: format!("{}:{role}{index}", root.id),
        preferred: format!("{role}{}{suffix}", root.preferred),
        is_source: false,
        ..root.clone()
    }
}

#[cfg(feature = "cli")]
type CheckedPackage = crate::pass::resolve::Package<crate::pass::contract::Contract>;

#[cfg(feature = "cli")]
pub(super) struct CheckedGoRowContext<'a> {
    package: &'a CheckedPackage,
    semantic_nominals: &'a BTreeSet<QualifiedTypeName>,
    retained: Option<RetainedGoRows<'a>>,
    visible: &'a dyn Fn(&QualifiedTypeName) -> bool,
}

#[cfg(feature = "cli")]
struct RetainedGoRows<'a> {
    display: &'a BoundaryAliasUses,
    site: &'a BoundaryFacadeSiteId,
    admitted: &'a BoundaryNominalDependencies,
    aliases: &'a BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
}

#[cfg(feature = "cli")]
impl<'a> CheckedGoRowContext<'a> {
    fn live_declaration(
        &self,
        name: &QualifiedTypeName,
    ) -> Option<(
        &'a crate::pass::resolve::ModuleEntry<crate::pass::contract::Contract>,
        &'a crate::ast::TypeAlias<crate::pass::contract::Contract>,
    )> {
        let module = self.package.module(&name.module_segments().join("/"))?;
        let id = module.scope.lookup(name.name())?;
        let alias = crate::pass::resolve::declaration_by_id(&module.module, id)?.type_alias()?;
        Some((module, alias))
    }
}

#[cfg(feature = "cli")]
impl super::emit::GoRowApplications
    for (&super::facade::GoHostBindingPlan, &CheckedGoRowContext<'_>)
{
    fn render(
        &self,
        use_: &BoundaryAliasUse,
        occurrence: &super::facade::GoFacadeUseRef<'_, '_>,
        expected: &super::facade::GoType,
    ) -> Result<Option<Vec<String>>, super::emit::EmitError> {
        use super::emit::EmitError;
        let (bindings, context) = self;
        let live;
        let declaration = if let Some(alias) = context
            .retained
            .as_ref()
            .and_then(|retained| retained.aliases.get(&use_.name))
        {
            alias
        } else {
            let Some((module, alias)) = context.live_declaration(&use_.name) else {
                return Ok(None);
            };
            live = prepare_checked_epoch_alias(
                context.package,
                module,
                alias,
                context.semantic_nominals,
            )
            .map_err(|error| EmitError::unsupported(error.to_string()))?;
            &live
        };
        if declaration.binders().len() != use_.arguments.len() {
            return Ok(None);
        }
        if let Some(retained) = &context.retained
            && declaration.removed_at_version.is_none()
            && !retained_alias_matches(retained.display, retained.site, &use_.name, declaration)
                .map_err(|error| EmitError::unsupported(error.to_string()))?
        {
            return Ok(None);
        }
        let ambient = use_
            .scope
            .iter()
            .map(|(param, _)| param.clone())
            .collect::<Vec<_>>();
        let mut arguments = Vec::with_capacity(use_.arguments.len());
        let mut bindings = (**bindings).clone();
        bindings
            .add_checked_declarations(&declaration.nominals)
            .map_err(|error| EmitError::unsupported(error.to_string()))?;
        for written in &use_.arguments {
            let argument = if let Some(retained) = &context.retained {
                prepare_retained_alias_argument(
                    retained.display,
                    retained.site,
                    &ambient,
                    written,
                    retained.admitted,
                )
            } else {
                prepare_checked_epoch_alias_argument(
                    context.package,
                    &ambient,
                    written,
                    context.semantic_nominals,
                )
                .map(Some)
            }
            .map_err(|error| EmitError::unsupported(error.to_string()))?;
            let Some(argument) = argument else {
                return Ok(None);
            };
            bindings
                .add_checked_declarations(&argument.nominals)
                .map_err(|error| EmitError::unsupported(error.to_string()))?;
            arguments.push(argument);
        }
        let applied = bindings
            .source_alias_arguments(declaration, use_, &arguments, occurrence)
            .map_err(|error| EmitError::unsupported(error.to_string()))?;
        Ok(applied.and_then(|(arguments, native)| (&native == expected).then_some(arguments)))
    }

    fn closed_row_children(
        &self,
        name: &QualifiedTypeName,
    ) -> Result<BTreeMap<usize, QualifiedTypeName>, super::emit::EmitError> {
        let (_, context) = self;
        let Some((module, alias)) = context.live_declaration(name) else {
            return Ok(BTreeMap::new());
        };
        let declaration =
            prepare_checked_epoch_alias(context.package, module, alias, context.semantic_nominals)
                .map_err(|error| super::emit::EmitError::unsupported(error.to_string()))?;
        let display = project_checked_epoch_declared_aliases(
            context.package,
            module,
            alias,
            &declaration.values,
            context.visible,
        );
        Ok(super::emit::closed_row_children(&declaration, &display))
    }
}

#[cfg(feature = "cli")]
struct FfiAliasHistory {
    candidates: BTreeSet<crate::sig::QualifiedName>,
    host_carriers: BTreeSet<crate::sig::QualifiedName>,
    nominal_carriers: BTreeSet<crate::sig::QualifiedName>,
    view_hosts: BTreeSet<crate::sig::QualifiedName>,
    view_sources: BTreeSet<crate::sig::QualifiedName>,
    sites: BTreeMap<
        crate::sig::QualifiedName,
        BTreeSet<crate::backends::boundary_facade::BoundaryFacadeSiteId>,
    >,
    history: crate::backends::public_names::PublicNameHistory,
    error: Option<String>,
}

#[cfg(feature = "cli")]
impl FfiAliasHistory {
    fn new(
        package: &crate::pass::resolve::Package<crate::ast::Prime>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
    ) -> Self {
        use crate::sig::QualifiedName;

        use crate::backends::boundary_facade::BoundaryFacadeSiteId;
        #[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
        enum Candidate {
            Receiver(String),
            Alias(QualifiedName),
            HostCarrier(QualifiedName),
            NominalCarrier(QualifiedName),
            ViewHost(QualifiedName),
            ViewSource(QualifiedName),
            Site(QualifiedName, BoundaryFacadeSiteId),
        }
        let mut stems = BTreeMap::<String, BTreeSet<Candidate>>::new();
        let mut nominal_sites = BTreeMap::<QualifiedName, BTreeSet<BoundaryFacadeSiteId>>::new();
        use crate::backends::boundary_facade::BoundaryFacadeSiteOwner;
        use crate::backends::return_names::{member_scope, module_scope};
        let carrier_stems = std::cell::RefCell::new(BTreeMap::<String, BTreeSet<Candidate>>::new());
        let scoped = std::cell::RefCell::new(BTreeMap::<String, BTreeSet<Candidate>>::new());
        let note = |scope: String, stem: &str, candidate: Candidate| {
            scoped
                .borrow_mut()
                .entry(format!("{scope}:{stem}"))
                .or_default()
                .insert(candidate);
        };
        let namespace = std::cell::RefCell::new(BTreeMap::<
            (String, String),
            BTreeSet<(String, Candidate, bool)>,
        >::new());
        let receiver_owners =
            std::cell::RefCell::new(BTreeMap::<String, BTreeSet<Candidate>>::new());
        let note_receiver = |claim: PublicNameClaim, candidate: Candidate| {
            carrier_stems
                .borrow_mut()
                .entry(claim.preferred)
                .or_default()
                .insert(Candidate::Receiver(claim.id.clone()));
            receiver_owners
                .borrow_mut()
                .entry(claim.id)
                .or_default()
                .insert(candidate);
        };
        let note_owner = |owner: &str, candidate: Candidate, adds_view_owner: bool| {
            for claim in receiver_type_claims(owner, None) {
                note_receiver(claim, candidate.clone());
            }
            for claim in crate::backends::return_names::module_owner_claims(owner, RECEIVER_POLICY)
                .into_values()
            {
                namespace
                    .borrow_mut()
                    .entry((claim.scope, family(&claim.preferred)))
                    .or_default()
                    .insert((claim.id, candidate.clone(), adds_view_owner));
            }
        };
        let note_member = |owner: &str, leaf: &str, name: &QualifiedName| {
            let spelling = preferred(ReturnNameRole::Function, leaf);
            namespace
                .borrow_mut()
                .entry((module_scope(owner), family(&spelling)))
                .or_default()
                .insert((
                    format!("source:{owner}.{leaf}"),
                    Candidate::ViewSource(name.clone()),
                    false,
                ));
        };
        let note_source = |scope: String, source: &str, name: &QualifiedName| {
            let spelling = preferred(ReturnNameRole::Function, source);
            if spelling.trim_end_matches('_').ends_with("View") {
                note(scope, &spelling, Candidate::ViewSource(name.clone()));
            }
        };

        crate::backends::name_candidates::visit_with_declarations(
            package,
            file,
            |owner, leaf, site, _labels| {
                let name = QualifiedName::new(owner, leaf);
                if let Some(site) = site {
                    let stem = super::emit::ffi_context_stem(&site);
                    match site.owner() {
                        BoundaryFacadeSiteOwner::ExportedFunction { name: leaf } => {
                            note_source(module_scope(owner), leaf, &name);
                            note_member(owner, leaf, &name);
                            note_owner(owner, Candidate::ViewSource(name.clone()), false);
                        }
                        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
                        | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                            let scope = member_scope(owner, newtype);
                            note_source(scope.clone(), member, &name);
                            for stem in [
                                "View",
                                "PayloadView",
                                "ConstructorPayloadView",
                                "ProjectorPayloadView",
                            ] {
                                note(
                                    scope.clone(),
                                    stem,
                                    Candidate::Site(name.clone(), site.clone()),
                                );
                            }
                        }
                        BoundaryFacadeSiteOwner::HostFunction { .. } => {
                            note_owner(owner, Candidate::Site(name.clone(), site.clone()), true);
                        }
                    }
                    let candidate = Candidate::Site(name, site.clone());
                    note(module_scope(owner), &stem, candidate.clone());
                    if let BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
                    | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. } = site.owner()
                    {
                        nominal_sites
                            .entry(QualifiedName::new(owner, newtype))
                            .or_default()
                            .insert(site.clone());
                        for role in ["Input", "Payload"] {
                            stems
                                .entry(format!(
                                    "{}{role}",
                                    preferred(ReturnNameRole::Nominal, newtype)
                                ))
                                .or_default()
                                .insert(candidate.clone());
                        }
                    }
                    for stage in [stem.as_str(), leaf] {
                        let stage = preferred(ReturnNameRole::Function, stage);
                        for operation in ["Select", "New"] {
                            stems
                                .entry(format!("{operation}{stage}"))
                                .or_default()
                                .insert(candidate.clone());
                        }
                    }
                    for edge in ["Arg", "Result"] {
                        stems
                            .entry(format!("{stem}{edge}"))
                            .or_default()
                            .insert(candidate.clone());
                        stems
                            .entry(format!("New{stem}{edge}"))
                            .or_default()
                            .insert(candidate.clone());
                    }
                } else {
                    let stem = preferred(ReturnNameRole::Nominal, leaf);
                    stems
                        .entry(format!("New{stem}"))
                        .or_default()
                        .insert(Candidate::Alias(name.clone()));
                    stems
                        .entry(stem)
                        .or_default()
                        .insert(Candidate::Alias(name));
                }
            },
            |owner, leaf, parameterized| {
                let name = QualifiedName::new(owner, leaf);
                note_owner(owner, Candidate::ViewHost(name.clone()), true);
                let preferred = format!("{}View", preferred(ReturnNameRole::Nominal, leaf));
                note(
                    module_scope(owner),
                    &preferred,
                    Candidate::ViewHost(name.clone()),
                );
                if parameterized {
                    for claim in host_carrier_claims(owner, leaf) {
                        carrier_stems
                            .borrow_mut()
                            .entry(claim.preferred)
                            .or_default()
                            .insert(Candidate::HostCarrier(name.clone()));
                    }
                }
            },
            |owner, leaf| {
                let name = QualifiedName::new(owner, leaf);
                note_source(module_scope(owner), leaf, &name);
                note_member(owner, leaf, &name);
                note_owner(owner, Candidate::ViewSource(name.clone()), false);
                note_receiver(
                    receiver_type_claim(owner, Some(leaf)),
                    Candidate::ViewSource(name.clone()),
                );
                let claim = nominal_carrier_claim(owner, leaf);
                carrier_stems
                    .borrow_mut()
                    .entry(claim.preferred)
                    .or_default()
                    .insert(Candidate::NominalCarrier(name));
            },
        );
        stems.extend(scoped.into_inner());
        for (stem, owners) in carrier_stems.into_inner() {
            stems.entry(stem).or_default().extend(owners);
        }
        // If two generated names can coincide, their fixed prefixes overlap.
        // Full names and actual generated declarations are checked during replay.
        let mut colliding = BTreeSet::new();
        for candidates in namespace.into_inner().into_values() {
            let distinct_claims = candidates
                .first()
                .zip(candidates.last())
                .is_some_and(|(first, last)| first.0 != last.0);
            if distinct_claims
                && candidates
                    .iter()
                    .any(|(_, _, adds_view_owner)| *adds_view_owner)
            {
                colliding.extend(candidates.into_iter().map(|(_, candidate, _)| candidate));
            }
        }
        for (prefix, owners) in &stems {
            for (_, other) in stems
                .range(prefix.clone()..)
                .take_while(|(name, _)| name.starts_with(prefix))
            {
                if owners.len() + other.len() > 2 || owners != other {
                    colliding.extend(owners.iter().cloned());
                    colliding.extend(other.iter().cloned());
                }
            }
        }
        let mut candidates = BTreeSet::new();
        let mut host_carriers = BTreeSet::new();
        let mut nominal_carriers = BTreeSet::new();
        let mut view_hosts = BTreeSet::new();
        let mut view_sources = BTreeSet::new();
        let mut sites = BTreeMap::<_, BTreeSet<_>>::new();
        let receiver_owners = receiver_owners.into_inner();
        let receiver_sources = colliding
            .iter()
            .filter_map(|candidate| match candidate {
                Candidate::Receiver(id) => Some(&receiver_owners[id]),
                _ => None,
            })
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        colliding.extend(receiver_sources);
        for candidate in colliding {
            match candidate {
                Candidate::Receiver(_) => {}
                Candidate::ViewHost(name) => {
                    view_hosts.insert(name);
                }
                Candidate::ViewSource(name) => {
                    view_sources.insert(name);
                }
                Candidate::HostCarrier(name) => {
                    host_carriers.insert(name);
                }
                Candidate::NominalCarrier(name) => {
                    if let Some(members) = nominal_sites.get(&name) {
                        sites
                            .entry(name.clone())
                            .or_default()
                            .extend(members.iter().cloned());
                    }
                    nominal_carriers.insert(name);
                }
                Candidate::Alias(name) => {
                    candidates.insert(name);
                }
                Candidate::Site(name, site) => {
                    sites.entry(name).or_default().insert(site);
                }
            }
        }
        Self {
            candidates,
            host_carriers,
            nominal_carriers,
            view_hosts,
            view_sources,
            sites,
            history: Default::default(),
            error: None,
        }
    }

    fn observe(&mut self, generation: u32, epoch: crate::sig::SignatureEpoch<'_>) {
        use crate::backends::boundary_facade::{FacadeUse, plan_checked_epoch_alias};
        use crate::sig::{ContractKind, ContractSide};
        if (self.candidates.is_empty()
            && self.host_carriers.is_empty()
            && self.nominal_carriers.is_empty()
            && self.view_hosts.is_empty()
            && self.view_sources.is_empty()
            && self.sites.is_empty())
            || self.error.is_some()
        {
            return;
        }
        let Some(package) = epoch.package else { return };
        let mut claims = BTreeMap::new();
        let mut renewed = BTreeSet::new();
        let mut payloads = super::emit::GoPayloadViews::default();
        for name in &self.view_hosts {
            if epoch.get(name).is_some_and(|entry| {
                entry.side == ContractSide::Env
                    && matches!(entry.kind, ContractKind::HostType { .. })
            }) {
                for receiver in receiver_type_claims(&name.module_path, None) {
                    claims.insert(receiver.id.clone(), receiver);
                }
                let claim = host_view_claim(&name.module_path, &name.leaf);
                if epoch.reintroduced().contains(name) {
                    renewed.insert(claim.id.clone());
                }
                claims.extend(crate::backends::return_names::module_owner_claims(
                    &name.module_path,
                    RECEIVER_POLICY,
                ));
                claims.insert(claim.id.clone(), claim);
            }
        }
        for name in &self.view_sources {
            let Some(entry) = epoch.get(name) else {
                continue;
            };
            let Some(projected) =
                crate::backends::return_names::checked_export_claims(entry, RECEIVER_POLICY)
            else {
                continue;
            };
            if epoch.reintroduced().contains(name) {
                renewed.extend(projected.direct);
            }
            let nominal =
                matches!(entry.kind, ContractKind::Newtype { .. }).then_some(name.leaf.as_str());
            for receiver in receiver_type_claims(&name.module_path, nominal) {
                if !receiver.is_module && epoch.reintroduced().contains(name) {
                    renewed.insert(receiver.id.clone());
                }
                claims.insert(receiver.id.clone(), receiver);
            }
            claims.extend(projected.claims);
        }

        for name in &self.host_carriers {
            let active = epoch.get(name);
            let entry = active.or_else(|| {
                epoch
                    .retired()
                    .find(|old| old.entry.name == *name)
                    .map(|old| &old.entry)
            });
            if entry.is_some_and(|entry| {
                entry.side == ContractSide::Env && matches!(&entry.kind, ContractKind::HostType { param_kinds, .. } if !param_kinds.is_empty())
            }) {
                for claim in host_carrier_claims(&name.module_path, &name.leaf) {
                    if epoch.reintroduced().contains(name) {
                        renewed.insert(claim.id.clone());
                    }
                    claims.insert(claim.id.clone(), claim);
                }
            }
        }
        use crate::sig::PublicNewtypeSurface;
        let retained = if !self.nominal_carriers.is_empty()
            && epoch
                .retired()
                .any(|old| self.nominal_carriers.contains(&old.entry.name))
        {
            match epoch.retained_catalog() {
                Ok(catalog) => Some(catalog),
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            }
        } else {
            None
        };
        for name in &self.nominal_carriers {
            let active = epoch.get(name).is_some_and(|entry| {
                entry.side == ContractSide::Export
                    && matches!(&entry.kind, ContractKind::Newtype { surface, .. }
                        if !matches!(surface, PublicNewtypeSurface::ConstructorAndProjector { .. }))
            });
            let retained = retained.as_ref().is_some_and(|catalog| {
                let exact = crate::backends::boundary_facade::QualifiedTypeName::new(
                    name.module_path.split('/').map(str::to_owned).collect(),
                    &name.leaf,
                )
                .expect("a sealed nominal has a qualified declaration name");
                catalog
                    .retained_public_newtypes
                    .get(&exact)
                    .is_some_and(|(entry, _)| entry.surface().uses_nominal_carrier())
            });
            if active || retained {
                let claim = nominal_carrier_claim(&name.module_path, &name.leaf);
                if epoch.reintroduced().contains(name) {
                    renewed.insert(claim.id.clone());
                }
                claims.insert(claim.id.clone(), claim);
            }
        }
        if self.candidates.is_empty() && self.sites.is_empty() {
            self.history.record(generation, claims, &renewed);
            return;
        }

        let semantic_nominals =
            crate::backends::boundary_facade::checked_epoch_semantic_nominals(epoch, package);
        let alias_declaration = |name: &crate::sig::QualifiedName| {
            epoch.get(name).filter(|entry| {
                matches!(entry.kind, ContractKind::Alias { .. })
                    && entry.side == ContractSide::Export
            })?;
            let module = package
                .module(&name.module_path)
                .expect("checked Go alias owner");
            let id = module
                .scope
                .lookup(&name.leaf)
                .expect("checked Go alias name");
            let declaration = crate::pass::resolve::declaration_by_id(&module.module, id)
                .and_then(|item| item.type_alias())
                .expect("checked Go alias declaration");
            Some((module, declaration))
        };
        let visible_aliases = std::cell::RefCell::new(BTreeMap::new());
        let visibility_error = std::cell::RefCell::new(None);
        let visible = |alias: &crate::backends::boundary_facade::QualifiedTypeName| {
            let name =
                crate::sig::QualifiedName::new(alias.module_segments().join("/"), alias.name());
            *visible_aliases
                .borrow_mut()
                .entry(name.clone())
                .or_insert_with(|| {
                    let Some((module, declaration)) = alias_declaration(&name) else {
                        return false;
                    };
                    match plan_checked_epoch_alias(package, module, declaration, &semantic_nominals)
                    {
                        Ok(plan) => matches!(
                            plan.use_at(plan.root()),
                            FacadeUse::Product { .. } | FacadeUse::Sum { .. }
                        ),
                        Err(error) => {
                            visibility_error.replace(Some(error.to_string()));
                            false
                        }
                    }
                })
        };
        for name in &self.candidates {
            let Some((module, declaration)) = alias_declaration(name) else {
                continue;
            };
            let plan =
                match plan_checked_epoch_alias(package, module, declaration, &semantic_nominals) {
                    Ok(plan) => plan,
                    Err(error) => {
                        self.error = Some(error.to_string());
                        return;
                    }
                };
            let is_row = matches!(
                plan.use_at(plan.root()),
                FacadeUse::Product { .. } | FacadeUse::Sum { .. }
            );
            visible_aliases.borrow_mut().insert(name.clone(), is_row);
            if is_row {
                let claim = source_alias_claim(&name.module_path, &name.leaf);
                if epoch.reintroduced().contains(name) {
                    renewed.insert(claim.id.clone());
                }
                if matches!(plan.use_at(plan.root()), FacadeUse::Sum { .. }) {
                    let values = crate::backends::value_plan::ValuePlan::from_facade(&plan);
                    let display =
                        crate::backends::boundary_facade::project_checked_epoch_declared_aliases(
                            package,
                            module,
                            declaration,
                            &values,
                            visible,
                        );
                    for (_, (case, constructor)) in
                        super::emit::source_alias_case_claims(&claim, &plan, &values, &display)
                    {
                        if epoch.reintroduced().contains(name) {
                            renewed.extend([case.id.clone(), constructor.id.clone()]);
                        }
                        claims.insert(case.id.clone(), case);
                        claims.insert(constructor.id.clone(), constructor);
                    }
                }
                claims.insert(claim.id.clone(), claim);
            }
        }
        if !self.sites.is_empty() {
            for (name, sites) in &self.sites {
                let Some(entry) = epoch.get(name) else {
                    continue;
                };
                for site in sites {
                    use crate::backends::boundary_facade::BoundaryFacadeSiteOwner::*;
                    let live = match (site.owner(), entry.side, &entry.kind) {
                        (HostFunction { .. }, ContractSide::Env, ContractKind::Fn { .. })
                        | (
                            ExportedFunction { .. },
                            ContractSide::Export,
                            ContractKind::Fn { .. },
                        ) => true,
                        (
                            NewtypeConstructor { member, .. } | NewtypeProjector { member, .. },
                            ContractSide::Export,
                            ContractKind::Newtype { .. },
                        ) => {
                            let module = package
                                .module(&name.module_path)
                                .expect("checked nominal owner");
                            let id = module
                                .scope
                                .lookup(&name.leaf)
                                .expect("checked nominal name");
                            let nominal =
                                crate::pass::resolve::declaration_by_id(&module.module, id)
                                    .and_then(|item| item.newtype())
                                    .expect("checked nominal declaration");
                            let written = if matches!(site.owner(), NewtypeConstructor { .. }) {
                                &nominal.constructor
                            } else {
                                &nominal.projector
                            };
                            written.name == *member && written.vis.is_exported()
                        }
                        _ => false,
                    };
                    if !live {
                        continue;
                    }
                    let result = crate::backends::boundary_facade::checked_epoch_callable_presentation(
                        package, site, &semantic_nominals,
                    ).and_then(|checked| {
                        let aliases = crate::backends::boundary_facade::project_checked_epoch_callable_aliases(
                            package, site, &checked.plan, visible,
                        );
                        super::emit::checked_site_alias_claims(
                            site, &checked, &aliases, &mut payloads,
                            &CheckedGoRowContext {
                                package,
                                semantic_nominals: &semantic_nominals,
                                retained: None,
                                visible: &visible,
                            },
                            |name| semantic_nominals.contains(name),
                        )
                    });
                    match result {
                        Ok(site_claims) => {
                            if epoch.reintroduced().contains(name) {
                                let nominal_carrier =
                                    nominal_carrier_claim(&name.module_path, &name.leaf);
                                renewed.extend(
                                    site_claims
                                        .keys()
                                        .filter(|id| {
                                            !id.starts_with("module:")
                                                && !id.starts_with(MODULE_TYPE_ID_PREFIX)
                                                && !id.starts_with("go-operations-type:")
                                                && (!id.starts_with(NOMINAL_CARRIER_ID_PREFIX)
                                                    || id.as_str() == nominal_carrier.id.as_str())
                                        })
                                        .cloned(),
                                );
                            }
                            claims.extend(site_claims);
                        }
                        Err(error) => {
                            self.error = Some(error);
                            return;
                        }
                    }
                }
            }
        }
        let retired_sites = epoch
            .retired()
            .any(|removed| self.sites.contains_key(&removed.entry.name));
        if retired_sites
            || retained.is_some()
            || epoch
                .retired()
                .any(|removed| self.candidates.contains(&removed.entry.name))
        {
            let catalog = match epoch.retained_catalog() {
                Ok(catalog) => catalog,
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            };
            let retained_aliases = match catalog.retained_aliases(epoch, |name| {
                retired_sites
                    || self.candidates.contains(&crate::sig::QualifiedName::new(
                        name.module_segments().join("/"),
                        name.name(),
                    ))
            }) {
                Ok(aliases) => aliases,
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            };
            for (name, alias) in &retained_aliases {
                if self.candidates.contains(&crate::sig::QualifiedName::new(
                    name.module_segments().join("/"),
                    name.name(),
                )) && matches!(
                    alias.plan.use_at(alias.plan.root()),
                    FacadeUse::Product { .. } | FacadeUse::Sum { .. }
                ) {
                    let root = source_alias_claim(&name.module_segments().join("/"), name.name());
                    for (_, (case, constructor)) in super::emit::source_alias_case_claims(
                        &root,
                        &alias.plan,
                        &alias.values,
                        &Default::default(),
                    ) {
                        claims.insert(case.id.clone(), case);
                        claims.insert(constructor.id.clone(), constructor);
                    }
                    claims.insert(root.id.clone(), root);
                }
            }
            for retained in &catalog.sites {
                let crate::backends::boundary_facade::BoundaryFacadeSiteOwner::HostFunction {
                    name,
                } = retained.site.owner()
                else {
                    continue;
                };
                let name =
                    crate::sig::QualifiedName::new(retained.site.module_segments().join("/"), name);
                let alias_site = self
                    .sites
                    .get(&name)
                    .is_some_and(|sites| sites.contains(&retained.site));
                let retained_nominal =
                    |exact: &crate::backends::boundary_facade::QualifiedTypeName| {
                        self.nominal_carriers
                            .contains(&crate::sig::QualifiedName::new(
                                exact.module_segments().join("/"),
                                exact.name(),
                            ))
                            && catalog.retained_public_newtypes.contains_key(exact)
                    };
                if !alias_site
                    && !retained
                        .nominals
                        .declarations()
                        .any(|(exact, _)| retained_nominal(exact))
                {
                    continue;
                }
                let checked =
                    crate::backends::boundary_facade::CheckedEpochCallablePresentation::retained(
                        retained,
                    );
                let aliases = crate::backends::boundary_facade::project_retained_callable_aliases(
                    &checked.plan,
                    &checked.presentation,
                    |name| {
                        visible(name)
                            || retained_aliases.get(name).is_some_and(|alias| {
                                matches!(
                                    alias.plan.use_at(alias.plan.root()),
                                    FacadeUse::Product { .. } | FacadeUse::Sum { .. }
                                )
                            })
                    },
                );
                let mut isolated_payloads = super::emit::GoPayloadViews::default();
                let payloads = if alias_site {
                    &mut payloads
                } else {
                    &mut isolated_payloads
                };
                match super::emit::checked_site_alias_claims(
                    &retained.site,
                    &checked,
                    &aliases,
                    payloads,
                    &CheckedGoRowContext {
                        package,
                        semantic_nominals: &semantic_nominals,
                        retained: Some(RetainedGoRows {
                            display: &aliases,
                            site: &retained.site,
                            admitted: &checked.nominals,
                            aliases: &retained_aliases,
                        }),
                        visible: &visible,
                    },
                    retained_nominal,
                ) {
                    Ok(site_claims) => {
                        claims.extend(site_claims.into_iter().filter(|(id, _)| {
                            alias_site || id.starts_with(NOMINAL_CARRIER_ID_PREFIX)
                        }));
                    }
                    Err(error) => {
                        self.error = Some(error);
                        return;
                    }
                }
            }
        }
        if let Some(error) = visibility_error.into_inner() {
            self.error = Some(error);
            return;
        }
        self.history.record(generation, claims, &renewed);
    }

    fn finish(self) -> Result<Vec<PublicNameDelta>, String> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.history.finish()),
        }
    }
}

#[cfg(feature = "cli")]
pub(crate) struct GoHistoryIndex {
    receivers: crate::backends::return_names::ReturnNameHistory,
    hosts: crate::backends::return_names::ReturnNameHistory,
    aliases: FfiAliasHistory,
}

#[cfg(feature = "cli")]
impl GoHistoryIndex {
    pub(crate) fn new(
        package: &crate::pass::resolve::Package<crate::ast::Prime>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
    ) -> Self {
        Self {
            receivers: crate::backends::return_names::ReturnNameHistory::new(
                package,
                file,
                RECEIVER_POLICY,
            ),
            aliases: FfiAliasHistory::new(package, file),
            hosts: crate::backends::return_names::ReturnNameHistory::host_with_claim_selection(
                package,
                file,
                RECEIVER_POLICY,
                project_host_claim,
                select_host_claims,
                |owner, leaf| {
                    host_role_claims(owner, leaf)
                        .into_iter()
                        .map(|claim| (claim.id.clone(), claim))
                        .collect()
                },
            ),
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: crate::sig::SignatureEpoch<'_>) {
        self.receivers.observe(generation, epoch);
        self.hosts.observe(generation, epoch);
        self.aliases.observe(generation, epoch);
    }

    pub(crate) fn finish(
        self,
    ) -> Result<Vec<crate::backends::public_names::PublicNameDelta>, String> {
        let epochs = crate::backends::public_names::group_name_deltas(
            self.receivers
                .finish_checked()?
                .into_iter()
                .chain(self.hosts.finish())
                .chain(self.aliases.finish()?),
        );
        Ok(epochs.into_values().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(items: &[(&str, &str)]) -> Vec<PublicNameClaim> {
        items
            .iter()
            .map(|(module, leaf)| host_claim(module, leaf))
            .collect()
    }

    #[test]
    fn unique_host_methods_need_no_sealed_history() {
        let declarations = claims(&[("api", "open"), ("audit", "print"), ("store", "close")]);
        let candidates = declarations.iter().collect::<Vec<_>>();
        assert!(select_host_claims(&candidates).is_empty());
        let current = declarations
            .into_iter()
            .map(|claim| (claim.id.clone(), claim))
            .collect();
        let methods = HostMethods::allocate(current, &[]).unwrap();
        assert_eq!(methods.get("api", "open"), "Open");
        assert_eq!(methods.get("audit", "print"), "Print");
        assert_eq!(methods.get("store", "close"), "Close");
    }

    #[test]
    fn conversion_adapter_and_host_function_share_sealed_selector_ownership() {
        let adapter = host_role_claims("data_api", "Text")[0].clone();
        let source = host_claim("host", "text_to_kio");
        assert_eq!(adapter.preferred, "TextToKio");
        assert_eq!(source.preferred, adapter.preferred);
        assert_eq!(
            select_host_claims(&[&adapter, &source]),
            BTreeSet::from([(HOST_SCOPE.to_owned(), "TextToKio".to_owned())]),
        );
        let current = [adapter.clone(), source.clone()]
            .into_iter()
            .map(|claim| (claim.id.clone(), claim))
            .collect::<BTreeMap<_, _>>();
        let initial = HostMethods::allocate(current.clone(), &[]).unwrap();
        assert_eq!(initial.get("host", "text_to_kio"), "TextToKio");
        assert_eq!(
            initial.role_names("data_api", "Text")[0],
            "DataApiTextToKio"
        );

        let history = [PublicNameDelta {
            generation: 1,
            added: vec![adapter],
            removed: vec![],
        }];
        let sealed = HostMethods::allocate(current, &history).unwrap();
        assert_eq!(sealed.get("host", "text_to_kio"), "HostTextToKio");
        assert_eq!(sealed.role_names("data_api", "Text")[0], "TextToKio");
    }

    #[test]
    fn contextual_fallbacks_pull_later_preferred_names_into_history() {
        let declarations = claims(&[
            ("printer", "print"),
            ("audit", "print"),
            ("store", "audit_print"),
            ("report", "store_audit_print"),
            ("unrelated", "open"),
        ]);
        let candidates = declarations.iter().collect::<Vec<_>>();
        let selected = select_host_claims(&candidates);
        assert_eq!(
            selected
                .iter()
                .map(|(_, stem)| stem.as_str())
                .collect::<Vec<_>>(),
            ["AuditPrint", "Print", "StoreAuditPrint"],
        );

        let staged = |generation, added: Vec<usize>, removed: Vec<usize>| PublicNameDelta {
            generation,
            added: added
                .into_iter()
                .map(|index| declarations[index].clone())
                .collect(),
            removed: removed
                .into_iter()
                .map(|index| declarations[index].id.clone())
                .collect(),
        };
        let history = [
            staged(1, vec![0, 4], vec![]),
            staged(2, vec![1], vec![]),
            staged(3, vec![2], vec![0]),
            staged(4, vec![3], vec![]),
        ];
        let current: BTreeMap<_, _> = declarations[1..]
            .iter()
            .map(|claim| (claim.id.clone(), claim.clone()))
            .collect();
        let pruned = history.clone().map(|mut delta| {
            delta.added.retain(|claim| {
                selected.contains(&(HOST_SCOPE.to_owned(), family(&claim.preferred).to_owned()))
            });
            delta
        });
        let complete = HostMethods::allocate(current.clone(), &history).unwrap();
        let methods = HostMethods::allocate(current, &pruned).unwrap();
        assert_eq!(complete.0, methods.0);
        assert_eq!(methods.get("audit", "print"), "AuditPrint");
        assert_eq!(methods.get("store", "audit_print"), "StoreAuditPrint");
        assert_eq!(
            methods.get("report", "store_audit_print"),
            "ReportStoreAuditPrint"
        );
        assert_eq!(methods.get("unrelated", "open"), "Open");
    }
}
