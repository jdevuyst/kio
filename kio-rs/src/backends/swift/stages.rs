//! Context names for structural types and first-class generic stages.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::backends::boundary_facade::{
    BoundaryAliasUses, BoundaryCallablePlan, BoundaryFacadePlan, BoundaryFacadeSiteId,
    BoundaryFacadeSiteOwner, BoundaryFacadeSupportOrigin, FacadeBinderId,
    PreparedBoundaryCallableSite, PreparedBoundaryCallableSites, QualifiedTypeName,
};
use crate::backends::public_names::{FacadeSelector, PublicNameClaim};
use crate::backends::value_plan::{ValuePlan, ValueUse, ValueUseId};

use super::emit::{EmitError, SwiftNames, export_ns_type_name, swift_type_stem};
use super::rows::source_owner;
use super::skin::{PreparedSwiftShapes, swift_generic_use};
use super::value::Types;

#[derive(Clone)]
pub(super) struct StageAlias {
    occurrence: String,
    root: ValueUseId,
    preferred: String,
    free: Vec<FacadeBinderId>,
    leaf: String,
    implementation: String,
    specialized: String,
}

impl StageAlias {
    pub(super) fn claims(&self, path: &[FacadeSelector]) -> [PublicNameClaim; 3] {
        let owner = export_ns_type_name(path);
        [
            ("", ""),
            (":implementation", "Implementation"),
            (":specialized", "Specialized"),
        ]
        .map(|(role, suffix)| PublicNameClaim {
            id: format!("swift-context-stage:{owner}:{}{role}", self.occurrence),
            scope: format!("swift-export-type:{owner}"),
            preferred: format!("{}{suffix}", self.preferred),
            is_module: false,
            is_source: false,
            forbidden_keys: Default::default(),
        })
    }

    pub(super) fn allocate(&mut self, leaf: String, implementation: String, specialized: String) {
        self.leaf = leaf;
        self.implementation = implementation;
        self.specialized = specialized;
    }

    pub(super) fn root(&self) -> ValueUseId {
        self.root
    }

    pub(super) fn reference(
        &self,
        scope: &super::value::Scope,
        owner: &str,
    ) -> Result<String, EmitError> {
        let arguments = self
            .free
            .iter()
            .map(|binder| {
                scope.get(binder).cloned().ok_or_else(|| {
                    EmitError::internal("Swift callback context has an unbound type parameter")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(format!(
            "{owner}.{}{}",
            self.leaf,
            swift_generic_use(&arguments)
        ))
    }
}

pub(super) fn owner(names: &SwiftNames, site: &BoundaryFacadeSiteId, host: Option<&str>) -> String {
    source_owner(names, site.module_segments(), host)
}

pub(super) fn project(
    package: &crate::pass::resolve::Package<crate::ast::Routed>,
    site: PreparedBoundaryCallableSite<'_>,
    visible: impl Fn(&QualifiedTypeName) -> bool,
) -> Result<BoundaryAliasUses, crate::backends::boundary_facade::BoundaryFacadeCollectionError> {
    if site.retained().is_some() {
        project_retained(
            site.site(),
            site.plan(),
            site.presentation(),
            site.nominals(),
            visible,
        )
    } else {
        Ok(crate::backends::boundary_facade::project_live_callable_aliases(package, site, visible))
    }
}

pub(super) fn project_retained(
    site: &BoundaryFacadeSiteId,
    plan: &BoundaryCallablePlan,
    presentation: &crate::backends::boundary_facade::CallablePresentationLayout,
    admitted: &crate::backends::boundary_facade::BoundaryNominalDependencies,
    visible: impl Fn(&QualifiedTypeName) -> bool,
) -> Result<BoundaryAliasUses, crate::backends::boundary_facade::BoundaryFacadeCollectionError> {
    use crate::backends::boundary_facade::{
        prepare_retained_alias_argument, project_retained_callable_aliases,
    };
    let mut display = project_retained_callable_aliases(plan, presentation, visible);
    let mut unavailable = Vec::new();
    for (id, alias) in &display.uses {
        if alias.arguments.is_empty() {
            continue;
        }
        let ambient = alias
            .scope
            .iter()
            .map(|(parameter, _)| parameter.clone())
            .collect::<Vec<_>>();
        for argument in &alias.arguments {
            if prepare_retained_alias_argument(&display, site, &ambient, argument, admitted)?
                .is_none()
            {
                unavailable.push(*id);
                break;
            }
        }
    }
    for id in unavailable {
        display.uses.remove(&id);
    }
    Ok(display)
}

pub(super) fn select(
    site: &BoundaryFacadeSiteId,
    plan: &BoundaryCallablePlan,
    display: &BoundaryAliasUses,
) -> Vec<StageAlias> {
    let values = plan.value_plan();
    let returned = values.source(plan.entry().returned);
    let binders = (0..plan.facade().binders().len())
        .map(FacadeBinderId::from_index)
        .collect::<Vec<_>>();
    let (owner, roots) = site_roots(site, returned, display);
    let mut result = Vec::new();
    crate::backends::callback_stage::walk(
        values,
        roots,
        |id| display.uses.contains_key(&id),
        |root, path, preferred| {
            result.push(StageAlias {
                occurrence: format!("{owner}:{path}"),
                root,
                preferred,
                free: values.free_binders(root, &binders),
                leaf: String::new(),
                implementation: String::new(),
                specialized: String::new(),
            })
        },
    );
    result
}

fn site_roots(
    site: &BoundaryFacadeSiteId,
    returned: ValueUseId,
    display: &BoundaryAliasUses,
) -> (String, Vec<(ValueUseId, String, String)>) {
    let (owner, source) = match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name } => {
            (format!("host:{name}"), swift_type_stem(name))
        }
        BoundaryFacadeSiteOwner::ExportedFunction { name } => {
            (format!("export:{name}"), swift_type_stem(name))
        }
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member } => (
            format!("constructor:{newtype}:{member}"),
            swift_type_stem(newtype),
        ),
        BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => (
            format!("projector:{newtype}:{member}"),
            swift_type_stem(newtype),
        ),
    };
    let roots = display
        .parameters
        .iter()
        .flatten()
        .enumerate()
        .map(|(index, &root)| {
            let tail = display.parameter_label(root).map_or_else(
                || {
                    if matches!(
                        site.owner(),
                        BoundaryFacadeSiteOwner::NewtypeConstructor { .. }
                    ) {
                        "Payload".to_owned()
                    } else {
                        format!("Argument{}", index + 1)
                    }
                },
                swift_type_stem,
            );
            let tail = if tail == source {
                "Argument".to_owned()
            } else {
                tail
            };
            (root, format!("arg{index}"), format!("{source}{tail}"))
        })
        .chain(std::iter::once((
            returned,
            "result".to_owned(),
            format!("{source}Result"),
        )))
        .collect();
    (owner, roots)
}

#[derive(Clone)]
pub(super) struct StructuralAlias {
    pub root: ValueUseId,
    occurrence: String,
    preferred: String,
    free: Vec<FacadeBinderId>,
    pub leaf: String,
}

impl StructuralAlias {
    pub fn claim(&self, path: &[FacadeSelector]) -> PublicNameClaim {
        let owner = export_ns_type_name(path);
        PublicNameClaim {
            id: format!("swift-context-structure:{owner}:{}", self.occurrence),
            scope: format!("swift-export-type:{owner}"),
            preferred: self.preferred.clone(),
            is_module: false,
            is_source: false,
            forbidden_keys: Default::default(),
        }
    }

    pub fn reference(&self, scope: &super::value::Scope, owner: &str) -> Result<String, EmitError> {
        let arguments = self
            .free
            .iter()
            .map(|binder| {
                scope.get(binder).cloned().ok_or_else(|| {
                    EmitError::internal("Swift structural context has an unbound type parameter")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(format!(
            "{owner}.{}{}",
            self.leaf,
            swift_generic_use(&arguments)
        ))
    }
}

pub(super) fn select_structures(
    site: &BoundaryFacadeSiteId,
    plan: &BoundaryCallablePlan,
    display: &BoundaryAliasUses,
) -> Vec<StructuralAlias> {
    let values = plan.value_plan();
    let returned = values.source(plan.entry().returned);
    let (owner, mut pending) = site_roots(site, returned, display);
    let binders = (0..plan.facade().binders().len())
        .map(FacadeBinderId::from_index)
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    pending.reverse();
    while let Some((root, path, preferred)) = pending.pop() {
        if display.uses.contains_key(&root) {
            continue;
        }
        match values.use_at(root) {
            ValueUse::Product { .. } | ValueUse::Sum { .. } => result.push(StructuralAlias {
                root,
                occurrence: format!("{owner}:{path}"),
                preferred,
                free: values.free_binders(root, &binders),
                leaf: String::new(),
            }),
            ValueUse::Function {
                domain,
                result: ret,
                ..
            } => {
                pending.push((*ret, format!("{path}:result"), format!("{preferred}Result")));
                pending.push((
                    *domain,
                    format!("{path}:argument"),
                    format!("{preferred}Argument"),
                ));
            }
            _ => {}
        }
    }
    result
}

pub(super) fn render_structures(
    prepared: &PreparedBoundaryCallableSites,
    shapes: &PreparedSwiftShapes<'_>,
    names: &SwiftNames,
    out: &mut String,
) -> Result<(), EmitError> {
    for site in prepared.sites() {
        let Some(aliases) = names.structural_aliases.get(site.site()) else {
            continue;
        };
        let owner = owner(names, site.site(), None);
        let values = Types {
            plan: site.plan().value_plan(),
            shapes,
            retained_nominals: Some(site.nominals()),
            origin: origin(site),
        };
        writeln!(out, "\nextension {owner} {{").unwrap();
        for alias in aliases {
            let parameters = (0..alias.free.len())
                .map(|index| format!("T{index}"))
                .collect::<Vec<_>>();
            let scope = alias
                .free
                .iter()
                .copied()
                .zip(parameters.iter().cloned())
                .collect();
            let ty = values.native(alias.root, &scope, shapes.host_binder())?;
            if let Some(removed_at_version) = values.origin.removed_at_version() {
                let message = format!(
                    "Kio structural type is retained for a removed host declaration from contract v{removed_at_version}"
                );
                write!(
                    out,
                    "    {}",
                    super::skin::swift_deprecated_attribute(&message)
                )
                .unwrap();
            }
            writeln!(
                out,
                "    public typealias {}{} = {ty}",
                alias.leaf,
                swift_generic_use(&parameters),
            )
            .unwrap();
        }
        writeln!(out, "}}").unwrap();
    }
    Ok(())
}

/// Select descendant stages beneath an explicitly named source type. The
/// declaration's own stage is named by the source alias itself.
pub(super) fn select_alias(
    name: &QualifiedTypeName,
    plan: &BoundaryFacadePlan,
    values: &ValuePlan,
    display: &BoundaryAliasUses,
) -> Vec<StageAlias> {
    let source = swift_type_stem(name.name());
    let root = values.root();
    let root = if let ValueUse::Forall { result, .. } = values.use_at(root) {
        (*result, "next".to_owned(), format!("{source}Next"))
    } else {
        (root, "body".to_owned(), source)
    };
    let binders = (0..plan.binders().len())
        .map(FacadeBinderId::from_index)
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    crate::backends::callback_stage::walk(
        values,
        [root],
        |id| display.uses.contains_key(&id),
        |root, path, preferred| {
            result.push(StageAlias {
                occurrence: format!("alias:{}:{path}", name.name()),
                root,
                preferred,
                free: values.free_binders(root, &binders),
                leaf: String::new(),
                implementation: String::new(),
                specialized: String::new(),
            })
        },
    );
    result
}

impl StageAlias {
    pub(super) fn render(&self, values: &Types<'_, '_>, out: &mut String) -> Result<(), EmitError> {
        let name = values.forall_name(self.root)?;
        let parameters = (0..self.free.len())
            .map(|i| format!("C{i}"))
            .collect::<Vec<_>>();
        let scope = self
            .free
            .iter()
            .copied()
            .zip(parameters.iter().cloned())
            .collect();
        let ty = values.native(self.root, &scope, values.shapes.host_binder())?;
        let deprecated = values.origin.removed_at_version().map_or(String::new(), |version| {
            format!("    {}", super::skin::swift_deprecated_attribute(&format!(
                "Kio callback type is retained for a removed host declaration from contract v{version}"
            )))
        });
        writeln!(
            out,
            "{deprecated}    public typealias {}{} = {ty}",
            self.leaf,
            swift_generic_use(&parameters)
        )
        .unwrap();
        writeln!(
            out,
            "{deprecated}    public typealias {} = {}",
            self.implementation,
            values.shapes.global_type(&format!("{name}Implementation"))
        )
        .unwrap();
        render_specialized(
            values,
            self.root,
            self.free.clone(),
            &self.specialized,
            &deprecated,
            out,
        )?;
        Ok(())
    }
}

pub(super) fn render_specialized(
    values: &Types<'_, '_>,
    root: ValueUseId,
    mut ambient: Vec<FacadeBinderId>,
    name: &str,
    deprecated: &str,
    out: &mut String,
) -> Result<(), EmitError> {
    let ValueUse::Forall { binder, result } = values.plan.use_at(root) else {
        unreachable!("the callback stage owns a universal binder");
    };

    ambient.push(*binder);
    let result_binders = values.plan.free_binders(*result, &ambient);
    let parameters = (0..result_binders.len())
        .map(|index| format!("T{index}"))
        .collect::<Vec<_>>();
    let scope = result_binders
        .into_iter()
        .zip(parameters.iter().cloned())
        .collect();
    let ty = values.native(*result, &scope, values.shapes.host_binder())?;
    writeln!(
        out,
        "{deprecated}    public typealias {}{} = {ty}",
        name,
        swift_generic_use(&parameters)
    )
    .unwrap();
    Ok(())
}

pub(super) fn render(
    sites: &BTreeMap<BoundaryFacadeSiteId, Vec<StageAlias>>,
    prepared: &crate::backends::boundary_facade::PreparedBoundaryCallableSites,
    shapes: &PreparedSwiftShapes<'_>,
    names: &SwiftNames,
    out: &mut String,
) -> Result<(), EmitError> {
    for (id, aliases) in sites {
        let site = prepared
            .site(id)
            .expect("a selected stage has a prepared site");
        if aliases.is_empty() {
            continue;
        }
        let origin = origin(site);
        let values = Types {
            plan: site.plan().value_plan(),
            shapes,
            retained_nominals: Some(site.nominals()),
            origin,
        };
        let module = owner(names, id, None);
        writeln!(out, "\nextension {module} {{").unwrap();
        for alias in aliases {
            alias.render(&values, out)?;
        }
        writeln!(out, "}}").unwrap();
    }
    Ok(())
}

pub(super) fn origin(site: PreparedBoundaryCallableSite<'_>) -> BoundaryFacadeSupportOrigin {
    site.retained()
        .map_or(BoundaryFacadeSupportOrigin::Live, |metadata| {
            BoundaryFacadeSupportOrigin::Retained {
                removed_at_version: metadata.removed_at_version(),
            }
        })
}
