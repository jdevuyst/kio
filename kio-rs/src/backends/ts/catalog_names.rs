//! Historical allocation for the declaration-only type catalog.
use super::emit::ts_host_module_path;
use crate::ast::{Purity, SigItem, SignatureFile, Surface, TypeRecMember};
use crate::backends::boundary_facade::{BoundaryHostBindingOrigin, QualifiedTypeName};
use crate::backends::public_names::{
    PublicNameClaim, PublicNameDelta, PublicNameHistory, allocate_public_names,
    encode_source_identity, host_name_core,
};
use crate::pass::resolve::{
    ExportContractPhase, Package, bridged_module_paths, for_each_item_declaration,
};
use crate::sig::{ContractKind, ContractSide, QualifiedName, SignatureEpoch};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub(super) enum CatalogKind {
    Host,
    Newtype,
    Alias,
}

impl CatalogKind {
    fn id(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Newtype => "newtype",
            Self::Alias => "alias",
        }
    }
}

fn module_claim(module: &str) -> PublicNameClaim {
    PublicNameClaim {
        id: format!("module:{}", encode_source_identity(module)),
        scope: "modules".to_owned(),
        preferred: ts_host_module_path(module),
        is_module: true,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

fn type_claim(module: &str, leaf: &str, kind: CatalogKind) -> PublicNameClaim {
    let module = encode_source_identity(module);
    PublicNameClaim {
        id: format!(
            "type:{module}:{}:{}",
            kind.id(),
            encode_source_identity(leaf)
        ),
        scope: format!("types:{module}"),
        preferred: host_name_core(leaf),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

fn alias_claim(module: &str, leaf: &str) -> PublicNameClaim {
    PublicNameClaim {
        id: format!(
            "alias:{}:{}",
            encode_source_identity(module),
            encode_source_identity(leaf)
        ),
        scope: "alias-declarations".to_owned(),
        preferred: host_name_core(leaf),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

fn insert_claim(
    claims: &mut BTreeMap<String, PublicNameClaim>,
    module: &str,
    leaf: &str,
    kind: CatalogKind,
) {
    for claim in [module_claim(module), type_claim(module, leaf, kind)] {
        claims.insert(claim.id.clone(), claim);
    }
    if matches!(kind, CatalogKind::Alias) {
        let alias = alias_claim(module, leaf);
        claims.insert(alias.id.clone(), alias);
    }
}

type CollisionFamily = (String, String);

fn family(name: &str) -> String {
    name.trim_end_matches('_').to_owned()
}

fn claim_family(claim: &PublicNameClaim) -> CollisionFamily {
    (claim.scope.clone(), family(&claim.preferred))
}

pub(super) struct TypeCatalogNames(BTreeMap<String, String>);

impl TypeCatalogNames {
    pub(super) fn new<'a>(
        entries: impl Iterator<Item = (&'a QualifiedTypeName, CatalogKind)>,
        history: &[PublicNameDelta],
        reserved_aliases: BTreeSet<String>,
    ) -> Result<Self, String> {
        let mut claims = BTreeMap::new();
        for (name, kind) in entries {
            insert_claim(
                &mut claims,
                &name.module_segments().join("/"),
                name.name(),
                kind,
            );
        }

        allocate_public_names(
            &claims.into_values().collect::<Vec<_>>(),
            history,
            &BTreeMap::from([("alias-declarations".to_owned(), reserved_aliases)]),
            family,
            str::to_owned,
            |name, index| Some(format!("{name}{}", "_".repeat(index + 1))),
        )
        .map(Self)
    }

    pub(super) fn name(&self, name: &QualifiedTypeName, kind: CatalogKind) -> (String, String) {
        let module = name.module_segments().join("/");
        (
            self.0[&module_claim(&module).id].clone(),
            self.0[&type_claim(&module, name.name(), kind).id].clone(),
        )
    }

    pub(super) fn alias_name(&self, name: &QualifiedTypeName) -> &str {
        &self.0[&alias_claim(&name.module_segments().join("/"), name.name()).id]
    }
}

pub(crate) struct TypeCatalogNameHistory {
    selected: BTreeSet<CollisionFamily>,
    sources: BTreeSet<QualifiedName>,
    history: PublicNameHistory,
    error: Option<String>,
}

impl TypeCatalogNameHistory {
    pub(crate) fn new<P>(package: &Package<P>, file: &SignatureFile<Surface>) -> Self
    where
        P: ExportContractPhase + crate::ast::Phase<FnPurity = Purity> + Clone,
    {
        let mut candidates = BTreeMap::<QualifiedName, BTreeMap<String, PublicNameClaim>>::new();
        let mut add = |module: &str, leaf: &str, kind| {
            let claims = candidates
                .entry(QualifiedName::new(module, leaf))
                .or_default();
            insert_claim(claims, module, leaf, kind);
        };
        let bridged = bridged_module_paths(package);
        for (module, entry) in package.modules() {
            if !bridged.contains(module) {
                continue;
            }
            for item in &entry.module.items {
                for_each_item_declaration(item, |decl| {
                    if let Some(host) = decl.host_type() {
                        add(module, &host.name, CatalogKind::Host);
                    }
                    if let Some(alias) = decl.type_alias().filter(|alias| alias.vis.is_exported()) {
                        add(module, &alias.name, CatalogKind::Alias);
                    }
                    if let Some(newtype) =
                        decl.newtype().filter(|newtype| newtype.is_host_exported())
                    {
                        add(module, &newtype.name, CatalogKind::Newtype);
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
                        SigItem::HostType(host) => add(&module, &host.name, CatalogKind::Host),
                        SigItem::TypeAlias(alias) => add(&module, &alias.name, CatalogKind::Alias),
                        SigItem::Newtype(newtype) => {
                            add(&module, &newtype.name, CatalogKind::Newtype)
                        }
                        SigItem::TypeRecGroup(group) => {
                            for member in &group.members {
                                match member {
                                    TypeRecMember::TypeAlias(alias) => {
                                        add(&module, &alias.name, CatalogKind::Alias)
                                    }
                                    TypeRecMember::Newtype(newtype) => {
                                        add(&module, &newtype.name, CatalogKind::Newtype)
                                    }
                                    TypeRecMember::Labels(_, _) => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        let mut groups = BTreeMap::<CollisionFamily, BTreeSet<String>>::new();
        for claim in candidates.values().flat_map(|claims| claims.values()) {
            groups
                .entry(claim_family(claim))
                .or_default()
                .insert(claim.id.clone());
        }
        let selected = groups
            .into_iter()
            .filter_map(|(group, claims)| (claims.len() > 1).then_some(group))
            .collect::<BTreeSet<_>>();
        let sources = candidates
            .into_iter()
            .filter_map(|(name, claims)| {
                claims
                    .values()
                    .any(|claim| selected.contains(&claim_family(claim)))
                    .then_some(name)
            })
            .collect();
        Self {
            selected,
            sources,
            history: PublicNameHistory::default(),
            error: None,
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: SignatureEpoch<'_>) {
        if self.selected.is_empty() || self.error.is_some() {
            return;
        }
        let mut claims = BTreeMap::new();
        let mut renewed = BTreeSet::new();
        for name in &self.sources {
            let Some(entry) = epoch.get(name) else {
                continue;
            };
            let kind = match (&entry.side, &entry.kind) {
                (ContractSide::Env, ContractKind::HostType { .. }) => CatalogKind::Host,
                (ContractSide::Export, ContractKind::Newtype { .. }) => CatalogKind::Newtype,
                (ContractSide::Export, ContractKind::Alias { .. }) => CatalogKind::Alias,
                _ => continue,
            };
            insert_claim(&mut claims, &name.module_path, &name.leaf, kind);
            if epoch.reintroduced().contains(name) {
                renewed.insert(type_claim(&name.module_path, &name.leaf, kind).id);
                if matches!(kind, CatalogKind::Alias) {
                    renewed.insert(alias_claim(&name.module_path, &name.leaf).id);
                }
            }
        }

        if epoch.retired().next().is_some() {
            let catalog = match epoch.retained_catalog() {
                Ok(catalog) => catalog,
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            };
            let retained_nominals = catalog
                .sites
                .iter()
                .flat_map(|site| site.nominals.declarations().map(|(name, _)| name))
                .collect::<BTreeSet<_>>();
            for (name, binding) in &catalog.bindings {
                if matches!(binding.origin(), BoundaryHostBindingOrigin::Live)
                    || retained_nominals.contains(name)
                {
                    insert_claim(
                        &mut claims,
                        &name.module_segments().join("/"),
                        name.name(),
                        CatalogKind::Host,
                    );
                }
            }
            for name in catalog.retained_public_newtypes.keys() {
                insert_claim(
                    &mut claims,
                    &name.module_segments().join("/"),
                    name.name(),
                    CatalogKind::Newtype,
                );
            }
            let retained_aliases = catalog.retained_alias_names(epoch, |name| {
                let module = name.module_segments().join("/");
                [
                    module_claim(&module),
                    type_claim(&module, name.name(), CatalogKind::Alias),
                    alias_claim(&module, name.name()),
                ]
                .iter()
                .any(|claim| self.selected.contains(&claim_family(claim)))
            });
            match retained_aliases {
                Ok(names) => {
                    for name in names {
                        insert_claim(
                            &mut claims,
                            &name.module_segments().join("/"),
                            name.name(),
                            CatalogKind::Alias,
                        );
                    }
                }
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            }
        }

        claims.retain(|_, claim| self.selected.contains(&claim_family(claim)));
        self.history.record(generation, claims, &renewed);
    }

    pub(crate) fn finish_checked(self) -> Result<Vec<PublicNameDelta>, String> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.history.finish()),
        }
    }
}
