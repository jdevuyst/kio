//! Collision history for declarations in the source-owned shapes namespace.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{Phase, SigItem, SignatureFile, Surface, TypeParam, TypeRecMember};
use crate::backends::boundary_facade::{
    FacadeUse, QualifiedTypeName, checked_epoch_named_row_aliases, checked_epoch_semantic_nominals,
    plan_checked_epoch_alias,
};
use crate::backends::public_names::{
    PublicNameClaim, PublicNameDelta, PublicNameHistory, allocate_public_names,
};
use crate::pass::resolve::{Package, bridged_module_paths, for_each_item_declaration};
use crate::sig::{ContractKind, ContractSide, QualifiedName, SignatureEpoch};

use super::{
    escape_rust_keyword, rust_depends_on_retained_host_binding, rust_newtype_dependencies,
    rust_public_ident,
};

fn claim(
    id: String,
    scope: &str,
    preferred: String,
    is_module: bool,
    is_source: bool,
) -> PublicNameClaim {
    PublicNameClaim {
        id,
        scope: scope.to_owned(),
        preferred,
        is_module,
        is_source,
        forbidden_keys: BTreeSet::new(),
    }
}

fn type_claims(name: &QualifiedName) -> [PublicNameClaim; 2] {
    let scope = &name.module_path;
    let spelling = rust_public_ident(&name.leaf);
    [
        claim(
            format!("alias:{scope}:{}", name.leaf),
            scope,
            spelling.clone(),
            false,
            true,
        ),
        claim(
            format!("view:{scope}:{}", name.leaf),
            scope,
            format!("{spelling}Fields"),
            false,
            false,
        ),
    ]
}

fn nominal_claim(name: &QualifiedName, provided: Option<usize>) -> PublicNameClaim {
    let scope = &name.module_path;
    let spelling = rust_public_ident(&name.leaf);
    match provided {
        None => claim(
            format!("host:{scope}:{}", name.leaf),
            scope,
            spelling,
            false,
            true,
        ),
        Some(provided) => {
            let suffix = if provided == 0 {
                "Constructor".to_owned()
            } else {
                format!("ConstructorAfter{provided}")
            };
            claim(
                format!("constructor:{scope}:{}:{provided}", name.leaf),
                scope,
                format!("{spelling}{suffix}"),
                false,
                false,
            )
        }
    }
}

// A witness can apply exactly the final run of kind-* binders.
fn nominal_claims(
    name: &QualifiedName,
    host: bool,
    kinds: impl DoubleEndedIterator<Item = bool> + ExactSizeIterator,
) -> Vec<PublicNameClaim> {
    let arity = kinds.len();
    let trailing = kinds.rev().take_while(|kind_is_star| *kind_is_star).count();
    if !host && trailing == 0 {
        return Vec::new();
    }
    let mut claims = module_claims(&name.module_path);
    if host {
        claims.push(nominal_claim(name, None));
    }
    claims.extend((arity - trailing..arity).map(|provided| nominal_claim(name, Some(provided))));
    claims
}

fn qualified(name: &QualifiedTypeName) -> QualifiedName {
    QualifiedName::new(name.module_segments().join("/"), name.name())
}

fn module_claims(module: &str) -> Vec<PublicNameClaim> {
    let mut path = String::new();
    let mut claims = Vec::new();
    for segment in module.split('/') {
        let mut next = path.clone();
        if !path.is_empty() {
            next.push('/');
        }
        next.push_str(segment);
        claims.push(claim(
            format!("module:{next}"),
            &path,
            rust_public_ident(segment),
            true,
            true,
        ));
        path = next;
    }
    claims
}

fn claims(name: &QualifiedName, fields: bool) -> impl Iterator<Item = PublicNameClaim> + use<> {
    let [alias, view] = type_claims(name);
    module_claims(&name.module_path)
        .into_iter()
        .chain([alias])
        .chain(fields.then_some(view))
}

fn family(name: &str) -> String {
    name.strip_prefix("r#")
        .unwrap_or(name)
        .trim_end_matches('_')
        .to_owned()
}

fn claim_family(claim: &PublicNameClaim) -> (String, String) {
    (claim.scope.clone(), family(&claim.preferred))
}

pub(super) struct RowNames(BTreeMap<String, String>);

impl RowNames {
    pub(super) fn new<'a>(
        names: impl Iterator<Item = (&'a QualifiedTypeName, bool)>,
        host_types: impl Iterator<
            Item = (
                &'a QualifiedTypeName,
                &'a [crate::backends::boundary_facade::BoundaryNominalTypeParam],
            ),
        >,
        newtypes: impl Iterator<
            Item = (
                &'a QualifiedTypeName,
                &'a [crate::backends::boundary_facade::BoundaryNominalTypeParam],
            ),
        >,
        history: &[PublicNameDelta],
    ) -> Result<Self, String> {
        let claims = names
            .flat_map(|(name, fields)| claims(&qualified(name), fields))
            .chain(
                host_types
                    .map(|(name, params)| (name, params, true))
                    .chain(newtypes.map(|(name, params)| (name, params, false)))
                    .flat_map(|(name, params, host)| {
                        nominal_claims(
                            &qualified(name),
                            host,
                            params.iter().map(|param| param.kind().arity() == 0),
                        )
                    }),
            )
            .map(|claim| (claim.id.clone(), claim))
            .collect::<BTreeMap<_, _>>();
        let reserved = BTreeMap::from([(String::new(), BTreeSet::from(["nominal".to_owned()]))]);
        allocate_public_names(
            &claims.into_values().collect::<Vec<_>>(),
            history,
            &reserved,
            family,
            |name| name.strip_prefix("r#").unwrap_or(name).to_owned(),
            |name, index| {
                Some(escape_rust_keyword(&format!(
                    "{}{}",
                    name.strip_prefix("r#").unwrap_or(name),
                    "_".repeat(index + 1)
                )))
            },
        )
        .map(Self)
    }

    pub(super) fn path(&self, name: &QualifiedTypeName) -> Vec<String> {
        module_claims(&name.module_segments().join("/"))
            .into_iter()
            .map(|claim| self.0[&claim.id].clone())
            .collect()
    }

    pub(super) fn nominal(&self, name: &QualifiedTypeName, provided: Option<usize>) -> &str {
        &self.0[&nominal_claim(&qualified(name), provided).id]
    }

    pub(super) fn alias(&self, name: &QualifiedTypeName) -> &str {
        let [alias, _] = type_claims(&qualified(name));
        &self.0[&alias.id]
    }

    pub(super) fn view(&self, name: &QualifiedTypeName) -> &str {
        let [_, view] = type_claims(&qualified(name));
        &self.0[&view.id]
    }
}

pub(crate) struct RowNameHistory {
    sources: BTreeSet<QualifiedName>,
    history: PublicNameHistory,
}

impl RowNameHistory {
    pub(crate) fn new<P: Phase>(package: &Package<P>, file: &SignatureFile<Surface>) -> Self {
        let mut candidates = BTreeMap::<QualifiedName, Vec<PublicNameClaim>>::new();
        // A signature can describe multiple epochs of one source declaration.
        // Combine their candidate families before selecting a checked replay.
        let mut add = |module: &str, leaf: &str, nominal: Option<(bool, &[TypeParam])>| {
            let name = QualifiedName::new(module, leaf);
            let claims = if let Some((host, params)) = nominal {
                nominal_claims(
                    &name,
                    host,
                    params
                        .iter()
                        .map(|param| param.effective_kind().arity() == 0),
                )
            } else {
                claims(&name, true).collect()
            };
            candidates.entry(name).or_default().extend(claims);
        };
        for module in bridged_module_paths(package) {
            let entry = package.module(&module).expect("bridged module exists");
            for item in &entry.module.items {
                for_each_item_declaration(item, |declaration| {
                    if let Some(alias) = declaration
                        .type_alias()
                        .filter(|alias| alias.vis.is_exported())
                    {
                        add(&module, &alias.name, None);
                    }
                    if let Some(host) = declaration.host_type() {
                        add(&module, &host.name, Some((true, &host.type_params)));
                    }
                    if let Some(newtype) = declaration
                        .newtype()
                        .filter(|newtype| newtype.host_surface().is_some())
                    {
                        add(&module, &newtype.name, Some((false, &newtype.type_params)));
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
                    .flat_map(|changes| changes.add.iter().chain(&changes.modify)),
            ) {
                let module = section
                    .path
                    .segments
                    .iter()
                    .map(|part| part.name.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                for item in &section.items {
                    match item {
                        SigItem::TypeAlias(alias) => add(&module, &alias.name, None),
                        SigItem::HostType(host) => {
                            add(&module, &host.name, Some((true, &host.type_params)))
                        }
                        SigItem::Newtype(newtype) => {
                            add(&module, &newtype.name, Some((false, &newtype.type_params)))
                        }
                        SigItem::TypeRecGroup(group) => {
                            for member in &group.members {
                                match member {
                                    TypeRecMember::TypeAlias(alias) => {
                                        add(&module, &alias.name, None)
                                    }
                                    TypeRecMember::Newtype(newtype) => add(
                                        &module,
                                        &newtype.name,
                                        Some((false, &newtype.type_params)),
                                    ),
                                    TypeRecMember::Labels(..) => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut families = BTreeMap::<_, BTreeSet<_>>::new();
        for claim in candidates.values().flatten() {
            families
                .entry(claim_family(claim))
                .or_default()
                .insert(claim.id.clone());
        }
        let sources = candidates
            .into_iter()
            .filter_map(|(name, claims)| {
                claims
                    .iter()
                    .any(|claim| families[&claim_family(claim)].len() > 1)
                    .then_some(name)
            })
            .collect();
        Self {
            sources,
            history: PublicNameHistory::default(),
        }
    }

    pub(crate) fn observe(
        &mut self,
        generation: u32,
        epoch: SignatureEpoch<'_>,
    ) -> Result<(), String> {
        if self.sources.is_empty() {
            return Ok(());
        }
        let aliases = checked_epoch_named_row_aliases(epoch, &self.sources);
        let mut semantic_nominals = None;
        let mut renewed = BTreeSet::new();
        let mut current = BTreeMap::new();
        for name in &self.sources {
            let claims = match epoch.get(name).map(|entry| &entry.kind) {
                Some(ContractKind::HostType { param_kinds, .. }) => {
                    nominal_claims(name, true, param_kinds.iter().map(|kind| kind == "*"))
                }
                Some(ContractKind::Newtype { param_kinds, .. }) => {
                    nominal_claims(name, false, param_kinds.iter().map(|kind| kind == "*"))
                }
                Some(ContractKind::Alias { .. }) if aliases.contains(name) => {
                    claims(name, true).collect()
                }
                Some(ContractKind::Alias { .. })
                    if epoch
                        .get(name)
                        .is_some_and(|entry| entry.side == ContractSide::Export) =>
                {
                    let Some(package) = epoch.package else {
                        continue;
                    };
                    let module = package
                        .module(&name.module_path)
                        .expect("checked alias module");
                    let alias = module
                        .scope
                        .lookup(&name.leaf)
                        .and_then(|id| crate::pass::resolve::declaration_by_id(&module.module, id))
                        .and_then(|entry| entry.type_alias())
                        .expect("checked alias declaration");
                    let nominals = semantic_nominals
                        .get_or_insert_with(|| checked_epoch_semantic_nominals(epoch, package));
                    let plan = plan_checked_epoch_alias(package, module, alias, nominals)
                        .map_err(|error| error.to_string())?;
                    let nameable = plan.uses().iter().all(|node| match node {
                        FacadeUse::Nominal { name, .. } => {
                            epoch.get(&qualified(name)).is_some_and(|entry| {
                                matches!(
                                    (&entry.side, &entry.kind),
                                    (ContractSide::Env, ContractKind::HostType { .. })
                                        | (ContractSide::Export, ContractKind::Newtype { .. })
                                )
                            })
                        }
                        _ => true,
                    });
                    if !nameable || !matches!(plan.use_at(plan.root()), FacadeUse::Sum { .. }) {
                        continue;
                    }
                    claims(name, false).collect()
                }
                _ => continue,
            };
            for claim in claims {
                if !claim.is_module && epoch.reintroduced().contains(name) {
                    renewed.insert(claim.id.clone());
                }
                current.insert(claim.id.clone(), claim);
            }
        }
        if epoch.retired().any(|item| {
            self.sources.contains(&item.entry.name)
                && matches!(&item.entry.kind, ContractKind::Newtype { param_kinds, .. }
                    if param_kinds.last().is_some_and(|kind| kind == "*"))
        }) {
            let retained = epoch
                .retained_catalog()
                .map_err(|error| error.to_string())?;
            let eligible = retained
                .sites
                .iter()
                .filter(|site| {
                    !rust_depends_on_retained_host_binding(&site.nominals, |name| {
                        retained.bindings.get(name)
                    })
                })
                .flat_map(|site| rust_newtype_dependencies(&site.nominals))
                .collect::<BTreeSet<_>>();
            for (name, (entry, _)) in &retained.retained_public_newtypes {
                let source = qualified(name);
                if self.sources.contains(&source) && eligible.contains(name) {
                    for claim in nominal_claims(
                        &source,
                        false,
                        entry
                            .type_params()
                            .iter()
                            .map(|param| param.kind().arity() == 0),
                    ) {
                        current.insert(claim.id.clone(), claim);
                    }
                }
            }
        }
        self.history.record(generation, current, &renewed);
        Ok(())
    }

    pub(crate) fn finish(self) -> Vec<PublicNameDelta> {
        self.history.finish()
    }
}
