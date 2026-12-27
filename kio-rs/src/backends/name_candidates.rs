//! Source identities whose native names can occur in the package or a sealed signature.
use crate::ast::{
    HostFn, HostFnParam, Newtype, Phase, SigItem, SignatureFile, SignatureGroupKind, Surface,
    TypeRecMember,
};
use crate::backends::boundary_facade::{BoundaryFacadeSiteId, BoundaryFacadeSiteOwner as Owner};
use crate::pass::resolve::{Package, bridged_module_paths, for_each_item_declaration};

fn host_labels<P: Phase>(host: &HostFn<P>) -> Vec<Option<&str>> {
    host.params
        .iter()
        .filter_map(|param| match param {
            HostFnParam::Value(value) => Some(value.name.as_deref()),
            HostFnParam::Type(_) => None,
        })
        .collect()
}

/// A rename or a move across an empty group can change the preferred
/// name of a public helper. The written labels alone cannot distinguish
/// `(first: .)(second: T)()` from `()(first: T)(second: .)`.
struct WrittenParameters {
    groups: Vec<SignatureGroupKind>,
    labels: Vec<Option<String>>,
}

#[derive(Default)]
pub(crate) struct HelperLabels {
    first: std::collections::BTreeMap<BoundaryFacadeSiteId, WrittenParameters>,
}

impl HelperLabels {
    pub(crate) fn changed(
        &mut self,
        site: &BoundaryFacadeSiteId,
        labels: &[Option<&str>],
        groups: &[SignatureGroupKind],
    ) -> bool {
        let labels = labels
            .iter()
            .copied()
            .map(crate::backends::boundary_facade::helper_parameter_label);
        if let Some(first) = self.first.get(site) {
            return first.groups != groups || first.labels.iter().map(Option::as_deref).ne(labels);
        }
        self.first.insert(
            site.clone(),
            WrittenParameters {
                groups: groups.to_vec(),
                labels: labels.map(|label| label.map(str::to_owned)).collect(),
            },
        );
        false
    }
}

pub(crate) fn visit<P: Phase>(
    package: &Package<P>,
    file: &SignatureFile<Surface>,
    include: impl FnMut(
        &str,
        &str,
        Option<BoundaryFacadeSiteId>,
        &[Option<&str>],
        &[SignatureGroupKind],
    ),
) {
    visit_with_declarations(package, file, include, |_, _, _| {}, |_, _| {});
}

pub(crate) fn visit_with_declarations<P: Phase>(
    package: &Package<P>,
    file: &SignatureFile<Surface>,
    mut include: impl FnMut(
        &str,
        &str,
        Option<BoundaryFacadeSiteId>,
        &[Option<&str>],
        &[SignatureGroupKind],
    ),
    mut include_host_type: impl FnMut(&str, &str, bool),
    mut include_nominal: impl FnMut(&str, &str),
) {
    fn nominal<P: Phase>(n: &Newtype<P>, mut member: impl FnMut(Owner)) {
        if n.constructor.vis.is_exported() {
            member(Owner::NewtypeConstructor {
                newtype: n.name.clone(),
                member: n.constructor.name.clone(),
            });
        }
        if n.projector.vis.is_exported() {
            member(Owner::NewtypeProjector {
                newtype: n.name.clone(),
                member: n.projector.name.clone(),
            });
        }
    }
    let mut entry = |module: &str,
                     leaf: &str,
                     owner: Option<Owner>,
                     labels: &[Option<&str>],
                     groups: &[SignatureGroupKind]| {
        let site = owner.map(|owner| {
            BoundaryFacadeSiteId::new(module.split('/').map(str::to_owned).collect(), owner)
                .expect("validated callable owner")
        });
        include(module, leaf, site, labels, groups);
    };
    for module in bridged_module_paths(package) {
        let items = &package
            .module(&module)
            .expect("bridged module exists")
            .module
            .items;
        for item in items {
            for_each_item_declaration(item, |item| {
                if let Some(host) = item.host_type() {
                    include_host_type(&module, &host.name, !host.type_params.is_empty());
                }

                if let Some(alias) = item.type_alias().filter(|alias| alias.vis.is_exported()) {
                    entry(&module, &alias.name, None, &[], &[]);
                }
                if let Some(host) = item.host_fn() {
                    entry(
                        &module,
                        &host.name,
                        Some(Owner::HostFunction {
                            name: host.name.clone(),
                        }),
                        &host_labels(host),
                        &host.param_groups,
                    );
                }
                if let Some(export) = item.fn_def().filter(|export| export.vis.is_exported()) {
                    entry(
                        &module,
                        &export.name,
                        Some(Owner::ExportedFunction {
                            name: export.name.clone(),
                        }),
                        &export.sig.value_param_names().map(Some).collect::<Vec<_>>(),
                        &export.sig.groups,
                    );
                }
                if let Some(n) = item.newtype().filter(|n| n.host_surface().is_some()) {
                    include_nominal(&module, &n.name);
                    nominal(n, |owner| entry(&module, &n.name, Some(owner), &[], &[]));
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
            let module = section
                .path
                .segments
                .iter()
                .map(|part| part.name.as_str())
                .collect::<Vec<_>>()
                .join("/");
            for item in &section.items {
                match item {
                    SigItem::TypeAlias(alias) => entry(&module, &alias.name, None, &[], &[]),
                    SigItem::HostFn(host) => entry(
                        &module,
                        &host.name,
                        Some(Owner::HostFunction {
                            name: host.name.clone(),
                        }),
                        &host_labels(host),
                        &host.param_groups,
                    ),
                    SigItem::ExportFn(export) => {
                        let host = &export.function;
                        entry(
                            &module,
                            &host.name,
                            Some(Owner::ExportedFunction {
                                name: host.name.clone(),
                            }),
                            &host_labels(host),
                            &host.param_groups,
                        );
                    }
                    SigItem::Newtype(n) => {
                        include_nominal(&module, &n.name);
                        nominal(n, |owner| entry(&module, &n.name, Some(owner), &[], &[]))
                    }
                    SigItem::TypeRecGroup(group) => {
                        for member in &group.members {
                            match member {
                                TypeRecMember::Newtype(n) => {
                                    include_nominal(&module, &n.name);
                                    nominal(n, |owner| {
                                        entry(&module, &n.name, Some(owner), &[], &[])
                                    })
                                }
                                TypeRecMember::TypeAlias(alias) => {
                                    entry(&module, &alias.name, None, &[], &[])
                                }
                                TypeRecMember::Labels(..) => {}
                            }
                        }
                    }
                    SigItem::HostType(host) => {
                        include_host_type(&module, &host.name, !host.type_params.is_empty());
                    }
                }
            }
        }
    }
}
