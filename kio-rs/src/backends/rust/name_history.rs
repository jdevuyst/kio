//! Select the Rust namespaces where two source or generated helper names could meet.
use super::{
    RowNameHistory, ffi_owner_claims, ffi_preferred_parameter, ffi_site_claims,
    rust_depends_on_retained_host_binding,
};
use crate::ast::{Phase, SignatureFile, Surface};
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteId, BoundaryFacadeSiteOwner as Owner, BoundaryNominalDeclaration,
    checked_epoch_callable_presentation, checked_epoch_semantic_nominals,
};
use crate::backends::name_candidates::{host_labels, visit};
use crate::backends::public_names::{PublicNameClaim, PublicNameDelta, PublicNameHistory};
use crate::pass::resolve::{Package, declaration_by_id};
use crate::sig::{ContractKind, ContractSide, QualifiedName, SignatureEpoch};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct RustNameHistories {
    pub(super) rows: Vec<PublicNameDelta>,
    pub(super) ffi: Vec<PublicNameDelta>,
}

pub(crate) struct RustNameHistory {
    rows: RowNameHistory,
    sources: BTreeMap<QualifiedName, BTreeSet<BoundaryFacadeSiteId>>,
    ffi: PublicNameHistory,
    error: Option<String>,
}

impl RustNameHistory {
    pub(crate) fn new<P: Phase>(package: &Package<P>, file: &SignatureFile<Surface>) -> Self {
        let mut owners = BTreeMap::<_, BTreeMap<_, BTreeSet<_>>>::new();
        let mut selected = BTreeSet::new();
        visit(package, file, |module, leaf, site, labels| {
            let Some(site) = site else { return };
            let candidate = (QualifiedName::new(module, leaf), site.clone());
            for claim in ffi_owner_claims(&site) {
                let stem = claim
                    .preferred
                    .trim_start_matches("r#")
                    .trim_end_matches('_')
                    .to_owned();
                owners
                    .entry((claim.scope, stem))
                    .or_default()
                    .entry(claim.id)
                    .or_default()
                    .insert(candidate.clone());
            }
            // Every descendant alias appends a stage or a structural edge to its root.
            let mut roots = vec!["Output".to_owned()];
            roots.extend(
                labels
                    .iter()
                    .enumerate()
                    .map(|(i, label)| ffi_preferred_parameter(*label, i)),
            );
            for root in &mut roots {
                root.truncate(root.trim_end_matches('_').len());
            }
            roots.sort();
            if roots.windows(2).any(|pair| pair[1].starts_with(&pair[0])) {
                selected.insert(candidate);
            }
        });
        for family in owners.into_values().filter(|family| family.len() > 1) {
            selected.extend(family.into_values().flatten());
        }
        let mut sources = BTreeMap::<_, BTreeSet<_>>::new();
        for (name, site) in selected {
            sources.entry(name).or_default().insert(site);
        }
        Self {
            rows: RowNameHistory::new(package, file),
            sources,
            ffi: Default::default(),
            error: None,
        }
    }

    pub(crate) fn observe(&mut self, generation: u32, epoch: SignatureEpoch<'_>) {
        if self.error.is_some() {
            return;
        }
        if let Err(error) = self.rows.observe(generation, epoch).and_then(|()| {
            if self.sources.is_empty() {
                Ok(())
            } else {
                self.observe_ffi(generation, epoch)
            }
        }) {
            self.error = Some(error);
        }
    }

    fn observe_ffi(&mut self, generation: u32, epoch: SignatureEpoch<'_>) -> Result<(), String> {
        let mut active = BTreeMap::new();
        let mut renewed = BTreeSet::new();
        let mut record = |name: &QualifiedName, claims: Vec<PublicNameClaim>| {
            for claim in claims {
                if epoch.reintroduced().contains(name) && !claim.is_module {
                    renewed.insert(claim.id.clone());
                }
                active.insert(claim.id.clone(), claim);
            }
        };
        if let Some(package) = epoch.package {
            let semantic_nominals = checked_epoch_semantic_nominals(epoch, package);
            for (name, sites) in &self.sources {
                let Some(entry) = epoch.get(name) else {
                    continue;
                };
                let module = package
                    .module(&name.module_path)
                    .expect("checked source module");
                let id = module
                    .scope
                    .lookup(&name.leaf)
                    .expect("checked source name");
                let decl =
                    declaration_by_id(&module.module, id).expect("checked source declaration");
                for site in sites {
                    let labels = match (site.owner(), entry.side, &entry.kind) {
                        (
                            Owner::HostFunction { .. },
                            ContractSide::Env,
                            ContractKind::Fn { .. },
                        ) => host_labels(decl.host_fn().expect("checked host function")),
                        (
                            Owner::ExportedFunction { .. },
                            ContractSide::Export,
                            ContractKind::Fn { .. },
                        ) => decl
                            .fn_def()
                            .expect("checked export function")
                            .sig
                            .value_param_names()
                            .map(Some)
                            .collect(),
                        (
                            Owner::NewtypeConstructor { member, .. }
                            | Owner::NewtypeProjector { member, .. },
                            ContractSide::Export,
                            ContractKind::Newtype { .. },
                        ) => {
                            let n = decl.newtype().expect("checked newtype");
                            let projector = matches!(site.owner(), Owner::NewtypeProjector { .. });
                            let written = if projector {
                                &n.projector
                            } else {
                                &n.constructor
                            };
                            if *member != written.name || !written.vis.is_exported() {
                                continue;
                            }
                            Vec::new()
                        }
                        _ => continue,
                    };
                    let checked =
                        checked_epoch_callable_presentation(package, site, &semantic_nominals)?;
                    let existential = match site.owner() {
                        Owner::NewtypeProjector { newtype, .. } => {
                            let owner = crate::backends::boundary_facade::QualifiedTypeName::new(
                                site.module_segments().to_vec(),
                                newtype,
                            )
                            .expect("checked nominal owner");
                            matches!(checked.nominals.declaration(&owner), Some(BoundaryNominalDeclaration::Newtype { existential_params, .. }) if !existential_params.is_empty())
                        }
                        _ => false,
                    };
                    record(
                        name,
                        ffi_site_claims(
                            site,
                            &checked.plan,
                            &checked.presentation,
                            &labels,
                            existential,
                        ),
                    );
                }
            }
        }
        if epoch
            .retired()
            .any(|item| self.sources.contains_key(&item.entry.name))
        {
            let catalog = epoch.retained_catalog().map_err(ToString::to_string)?;
            for retained in &catalog.sites {
                let site = &retained.site;
                let Owner::HostFunction { name: leaf } = site.owner() else {
                    continue;
                };
                let name = QualifiedName::new(site.module_segments().join("/"), leaf);
                if !self
                    .sources
                    .get(&name)
                    .is_some_and(|sites| sites.contains(site))
                {
                    continue;
                }
                if rust_depends_on_retained_host_binding(&retained.nominals, |name| {
                    catalog.bindings.get(name)
                }) {
                    continue;
                }
                let presentation = retained.metadata.presentation();
                record(
                    &name,
                    ffi_site_claims(
                        site,
                        &retained.plan,
                        presentation,
                        &presentation.helper_parameter_labels(),
                        false,
                    ),
                );
            }
        }
        self.ffi.record(generation, active, &renewed);
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<RustNameHistories, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        Ok(RustNameHistories {
            rows: self.rows.finish(),
            ffi: self.ffi.finish(),
        })
    }
}
