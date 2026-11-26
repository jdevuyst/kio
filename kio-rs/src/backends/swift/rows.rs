//! Named views preserve the canonical generic Product used by the boundary.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::backends::boundary_facade::{
    BoundaryAliasUses, BoundaryCallableHeadStage, BoundaryCallablePlan, BoundaryFacadePlan,
    BoundaryFacadeSiteId, BoundaryFacadeSiteOwner, BoundaryFacadeSupportOrigin,
    BoundaryNewtypeSurface, CallableExecutionStage, FacadeKind, FacadeShellId, FacadeUse,
    FacadeUseId, PreparedBoundaryAlias, PreparedBoundaryCallableSite,
    PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
    prepare_canonical_alias_argument, project_live_declared_aliases,
};
use crate::backends::public_names::{
    FacadeSelector, PublicNameClaim, PublicNameDelta, allocate_public_names_by_claim,
    encode_source_identity, host_name_core,
};

use super::emit::{
    EmitError, SwiftFacadeScope, SwiftNames, escaping_param_ty, prepared_site, swift_ident,
    swift_row_member_payload,
};
use super::skin::{PreparedSwiftShapes, swift_generic_use, swift_nominal_identity};
use super::value::{Scope, Types};
use crate::backends::value_plan::{ValueUse, ValueUseId};

const FIELD_SCOPE: &str = "swift-product-field";

pub(super) fn is_source_alias_root(root: &FacadeUse) -> bool {
    matches!(
        root,
        FacadeUse::Product { .. }
            | FacadeUse::Sum { .. }
            | FacadeUse::Function { .. }
            | FacadeUse::Forall { .. }
    )
}

pub(super) struct SourceAliases(BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>);

impl SourceAliases {
    pub(super) fn new(aliases: BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>) -> Self {
        Self(
            aliases
                .into_iter()
                .filter(|(_, alias)| is_source_alias_root(alias.plan.use_at(alias.plan.root())))
                .collect(),
        )
    }

    pub(super) fn contains(&self, name: &QualifiedTypeName) -> bool {
        self.0.contains_key(name)
    }

    pub(super) fn visible(
        &self,
        site: PreparedBoundaryCallableSite<'_>,
        name: &QualifiedTypeName,
    ) -> bool {
        self.0
            .get(name)
            .is_some_and(|alias| site.retained().is_none() || alias.removed_at_version.is_some())
    }

    pub(super) fn names(&self) -> impl Iterator<Item = (&QualifiedTypeName, usize, bool, bool)> {
        self.0.iter().map(|(name, alias)| {
            (
                name,
                alias.binders().len(),
                matches!(
                    alias.plan.use_at(alias.plan.root()),
                    FacadeUse::Forall { .. }
                ),
                alias.removed_at_version.is_some(),
            )
        })
    }

    pub(super) fn stages(
        &self,
        package: &crate::pass::resolve::Package<crate::ast::Routed>,
    ) -> impl Iterator<Item = (&QualifiedTypeName, Vec<super::stages::StageAlias>)> {
        self.0.iter().filter_map(move |(name, alias)| {
            let display = if alias.removed_at_version.is_none() {
                project_live_declared_aliases(package, name, alias, |name| self.contains(name))
            } else {
                BoundaryAliasUses::default()
            };
            let stages = super::stages::select_alias(name, &alias.plan, &alias.values, &display);
            (!stages.is_empty()).then_some((name, stages))
        })
    }

    pub(super) fn render(
        &self,
        prepared: &PreparedBoundaryCallableSites,
        shapes: &PreparedSwiftShapes<'_>,
        names: &SwiftNames,
        history: &[PublicNameDelta],
        out: &mut String,
    ) -> Result<(), EmitError> {
        let is_nominal = |name: &QualifiedTypeName| {
            prepared.public_newtype(name).is_some()
                || prepared.retained_public_newtype(name).is_some()
        };
        let mut rows = ProductRows::default();
        for site in prepared.sites() {
            rows.include_callable(site.plan(), site.presentation().head_stages(), is_nominal);
        }
        for (name, alias) in &self.0 {
            let mut scope = SwiftFacadeScope::new(shapes);
            let generics =
                swift_generic_use(&alias.binders().map(|id| scope.bind(id)).collect::<Vec<_>>());
            let origin = alias
                .removed_at_version
                .map_or(BoundaryFacadeSupportOrigin::Live, |removed_at_version| {
                    BoundaryFacadeSupportOrigin::Retained { removed_at_version }
                });
            let values = Types {
                plan: &alias.values,
                shapes,
                retained_nominals: Some(&alias.nominals),
                origin,
            };
            let display = if alias.removed_at_version.is_none() {
                project_live_declared_aliases(shapes.package(), name, alias, |name| {
                    names.source_aliases.contains_key(name)
                })
            } else {
                BoundaryAliasUses::default()
            };
            let renderer = SourceTypePresentation {
                prepared,
                shapes,
                names,
            };
            let ty = renderer.render_use(
                &values,
                values.plan.root(),
                &scope.binders,
                shapes.host_binder(),
                &display,
                Some(PresentationOwner::Alias(name)),
            )?;
            let owner = source_owner(names, name.module_segments(), None);
            let leaf = &names.source_aliases[name].leaf;
            writeln!(out, "\nextension {owner} {{").unwrap();
            let deprecated = alias.removed_at_version.map_or_else(String::new, |version| {
                let qualified = format!("{}.{}", name.module_segments().join("."), name.name());
                let message = format!(
                    "Kio type alias `{qualified}` is retained for a removed host declaration from contract v{version}"
                );
                format!("    {}", super::skin::swift_deprecated_attribute(&message))
            });
            writeln!(
                out,
                "{deprecated}    public typealias {leaf}{generics} = {ty}"
            )
            .unwrap();
            if let Some([implementation, specialized]) =
                &names.source_aliases[name].stage_companions
            {
                let carrier = values.forall_name(values.plan.root())?;
                let protocol = shapes.global_type(&format!("{carrier}Implementation"));
                writeln!(
                    out,
                    "{deprecated}    public typealias {implementation} = {protocol}"
                )
                .unwrap();
                super::stages::render_specialized(
                    &values,
                    values.plan.root(),
                    alias.binders().collect(),
                    specialized,
                    &deprecated,
                    out,
                )?;
            }
            if let Some(stages) = names.source_alias_stages.get(name) {
                for stage in stages {
                    stage.render(&values, out)?;
                }
            }
            writeln!(out, "}}").unwrap();
            rows.include_plan(&alias.plan, &BTreeSet::new(), is_nominal);
        }
        for binding in shapes.parameterized_host_bindings() {
            let name = &binding.name;
            let alias = &names.host_carriers[name];
            let owner = source_owner(names, name.module_segments(), None);
            let parameters = (0..alias.arity)
                .map(|index| format!("T{index}"))
                .collect::<Vec<_>>();
            let marker = shapes.host_constructor_type(name);
            let applied = super::skin::swift_host_carrier_application(
                &shapes.global_type("KioApply1"),
                &marker,
                &parameters,
            );
            writeln!(out, "\nextension {owner} {{").unwrap();
            match binding.origin {
                crate::backends::boundary_facade::BoundaryHostBindingOrigin::Live => {
                    super::emit::push_doc(
                        out,
                        crate::backends::boundary_docs::host_type(
                            shapes.package(),
                            prepared
                                .host_binding(name)
                                .expect("a live Swift carrier is prepared"),
                        ),
                        "    ",
                    );
                }
                crate::backends::boundary_facade::BoundaryHostBindingOrigin::Retained {
                    removed_at_version,
                } => {
                    let qualified = format!("{}.{}", name.module_segments().join("."), name.name());
                    let message = format!(
                        "Kio host type `{qualified}` is retained only for removed host declarations from contract v{removed_at_version}"
                    );
                    write!(
                        out,
                        "    {}",
                        super::skin::swift_deprecated_attribute(&message)
                    )
                    .unwrap();
                }
            }
            writeln!(
                out,
                "    public typealias {}{} = {applied}",
                alias.leaf,
                swift_generic_use(&parameters),
            )
            .unwrap();
            let constructor = alias
                .constructor
                .as_ref()
                .expect("parameterized host type has a marker");
            if let crate::backends::boundary_facade::BoundaryHostBindingOrigin::Retained {
                removed_at_version,
            } = binding.origin
            {
                writeln!(out, "    @available(*, deprecated, message: \"Retained for removed Kio host declarations from contract v{removed_at_version}\")").unwrap();
            }
            writeln!(out, "    public typealias {constructor} = {marker}\n}}").unwrap();
        }
        render_operations(&rows, prepared, shapes, names, history, out)
    }
}

pub(super) fn source_owner(names: &SwiftNames, module: &[String], host: Option<&str>) -> String {
    let mut owner = host.map_or_else(
        || names.handle.clone(),
        |host| format!("{}::{}<{host}>", names.ns, names.handle),
    );
    let mut path = Vec::new();
    for component in module {
        path.push(FacadeSelector::Module(component.clone()));
        write!(owner, ".{}", names.export_type(&path)).unwrap();
    }
    owner
}

pub(super) struct SourceTypePresentation<'a, 'p> {
    pub prepared: &'a PreparedBoundaryCallableSites,
    pub shapes: &'a PreparedSwiftShapes<'p>,
    pub names: &'a SwiftNames,
}

#[derive(Clone, Copy)]
enum PresentationOwner<'a> {
    Callable(&'a BoundaryFacadeSiteId),
    Alias(&'a QualifiedTypeName),
}

impl SourceTypePresentation<'_, '_> {
    pub(super) fn callable(
        &self,
        site: PreparedBoundaryCallableSite<'_>,
        scope: &Scope,
        host: &str,
        parameters: &mut [String],
        returned: &mut String,
    ) -> Result<(), EmitError> {
        let origin = super::stages::origin(site);
        let display = super::stages::project(self.shapes.package(), site, |name| {
            self.names
                .source_aliases
                .get(name)
                .is_some_and(|alias| site.retained().is_none() || alias.retained)
        })
        .map_err(|error| EmitError::internal(error.to_string()))?;
        let values = Types {
            plan: site.plan().value_plan(),
            shapes: self.shapes,
            retained_nominals: Some(site.nominals()),
            origin,
        };
        for (param, id) in parameters
            .iter_mut()
            .zip(display.parameters.iter().flatten())
        {
            *param = self.render_use(
                &values,
                *id,
                scope,
                host,
                &display,
                Some(PresentationOwner::Callable(site.site())),
            )?;
        }
        let result = values.plan.source(site.plan().entry().returned);
        *returned = self.render_use(
            &values,
            result,
            scope,
            host,
            &display,
            Some(PresentationOwner::Callable(site.site())),
        )?;
        Ok(())
    }

    fn present_nominal_payload(
        &self,
        site: PreparedBoundaryCallableSite<'_>,
        constructor: bool,
        host: &str,
        bound: &[String],
        output: &mut String,
    ) -> Result<(), EmitError> {
        let display = super::stages::project(self.shapes.package(), site, |name| {
            self.names
                .source_aliases
                .get(name)
                .is_some_and(|alias| site.retained().is_none() || alias.retained)
        })
        .map_err(|error| EmitError::internal(error.to_string()))?;
        let plan = site.plan();
        let values = Types {
            plan: plan.value_plan(),
            shapes: self.shapes,
            retained_nominals: Some(site.nominals()),
            origin: super::stages::origin(site),
        };
        let root = if constructor {
            let Some(root) = display.parameters.iter().flatten().next() else {
                return Ok(());
            };
            *root
        } else {
            values.plan.source(plan.entry().returned)
        };
        let scope = plan
            .entry()
            .head_stages
            .iter()
            .filter_map(|head| match head {
                BoundaryCallableHeadStage::Type { id, .. } => Some(*id),
                _ => None,
            })
            .zip(bound.iter().cloned())
            .collect();
        *output = self.render_use(
            &values,
            root,
            &scope,
            host,
            &display,
            Some(PresentationOwner::Callable(site.site())),
        )?;
        Ok(())
    }

    fn alias(&self, name: &QualifiedTypeName, leaf: &str, host: &str, args: &[String]) -> String {
        let owner = source_owner(self.names, name.module_segments(), Some(host));
        format!("{owner}.{leaf}{}", swift_generic_use(args))
    }

    fn render_use(
        &self,
        values: &Types<'_, '_>,
        root: ValueUseId,
        scope: &Scope,
        host: &str,
        display: &BoundaryAliasUses,
        owner: Option<PresentationOwner<'_>>,
    ) -> Result<String, EmitError> {
        let stages = owner.and_then(|owner| {
            let aliases = match owner {
                PresentationOwner::Callable(site) => self.names.stage_aliases.get(site),
                PresentationOwner::Alias(name) => self.names.source_alias_stages.get(name),
            }?;
            Some((owner, aliases))
        });
        values.native_with_presentation(root, scope, host, |id| {
            if let Some((owner, aliases)) = stages
                && let Some(stage) = aliases.iter().find(|stage| stage.root() == id)
            {
                let path = match owner {
                    PresentationOwner::Callable(site) => {
                        super::stages::owner(self.names, site, Some(host))
                    }
                    PresentationOwner::Alias(name) => {
                        source_owner(self.names, name.module_segments(), Some(host))
                    }
                };
                return stage.reference(scope, &path).map(Some);
            }
            if let Some(PresentationOwner::Callable(site)) = owner
                && let Some(alias) = self
                    .names
                    .structural_aliases
                    .get(site)
                    .and_then(|aliases| aliases.iter().find(|alias| alias.root == id))
            {
                let path = super::stages::owner(self.names, site, Some(host));
                return alias.reference(scope, &path).map(Some);
            }
            let Some(alias) = display.uses.get(&id) else {
                let (constructor, args) = match values.plan.use_at(id) {
                    ValueUse::Apply { constructor, args } => (*constructor, args.as_slice()),
                    _ => (id, &[][..]),
                };
                let ValueUse::Nominal(name) = values.plan.use_at(constructor) else {
                    return Ok(None);
                };
                let Some(nominal) = self
                    .names
                    .nominal_aliases
                    .get(name)
                    .or_else(|| self.names.host_carriers.get(name))
                    .filter(|alias| alias.arity == args.len())
                else {
                    return Ok(None);
                };
                let args = args
                    .iter()
                    .map(|arg| self.render_use(values, *arg, scope, host, display, owner))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(Some(self.alias(name, &nominal.leaf, host, &args)));
            };
            let declared = &self.names.source_aliases[&alias.name];
            if declared.arity != alias.arguments.len() {
                return Ok(None);
            }
            let ambient = alias
                .scope
                .iter()
                .map(|(param, _)| param.clone())
                .collect::<Vec<_>>();
            let mut arguments = Vec::with_capacity(alias.arguments.len());
            for arg in &alias.arguments {
                let prepared = if values.origin.removed_at_version().is_some() {
                    let Some(PresentationOwner::Callable(site)) = owner else {
                        return Ok(None);
                    };
                    let Some(prepared) =
                        crate::backends::boundary_facade::prepare_retained_alias_argument(
                            display,
                            site,
                            &ambient,
                            arg,
                            values
                                .retained_nominals
                                .expect("retained Swift arguments have admitted nominals"),
                        )
                        .map_err(|error| {
                            EmitError::internal(format!("Swift retained alias argument: {error}"))
                        })?
                    else {
                        return Ok(None);
                    };
                    prepared
                } else {
                    prepare_canonical_alias_argument(
                        self.shapes.package(),
                        &ambient,
                        arg,
                        self.prepared,
                        |name| self.names.source_aliases.contains_key(name),
                    )
                    .map_err(|error| {
                        EmitError::internal(format!("Swift source alias argument: {error}"))
                    })?
                };
                let scope = prepared
                    .binders
                    .iter()
                    .copied()
                    .zip(&alias.scope)
                    .map(|(id, (_, source))| {
                        let ty = scope.get(source).ok_or_else(|| {
                            EmitError::internal("Swift row alias has an unbound type argument")
                        })?;
                        Ok((id, ty.clone()))
                    })
                    .collect::<Result<Scope, EmitError>>()?;
                let nested = Types {
                    plan: &prepared.values,
                    shapes: self.shapes,
                    retained_nominals: Some(&prepared.nominals),
                    origin: values.origin,
                };
                arguments.push(self.render_use(
                    &nested,
                    prepared.values.root(),
                    &scope,
                    host,
                    &prepared.display,
                    None,
                )?);
            }
            Ok(Some(self.alias(
                &alias.name,
                &declared.leaf,
                host,
                &arguments,
            )))
        })
    }
}

#[derive(Default)]
pub(super) struct ProductRows(BTreeSet<Vec<Field>>);

impl ProductRows {
    fn include(
        &mut self,
        plan: &BoundaryFacadePlan,
        shell: &FacadeShellId,
        slots: &[FacadeUseId],
        is_nominal: impl Fn(&QualifiedTypeName) -> bool,
    ) {
        self.0.insert(
            shell
                .ordered_keys()
                .iter()
                .zip(slots)
                .map(|(key, &id)| Field {
                    key: key.clone(),
                    nominal: plan
                        .nominal_head(id)
                        .filter(|name| is_nominal(name))
                        .cloned(),
                })
                .collect(),
        );
    }

    pub(super) fn include_plan(
        &mut self,
        plan: &BoundaryFacadePlan,
        callable_head: &BTreeSet<FacadeUseId>,
        is_nominal: impl Fn(&QualifiedTypeName) -> bool + Copy,
    ) {
        for (id, use_) in plan.uses_with_ids() {
            match use_ {
                FacadeUse::Product { shell, args, .. } => {
                    self.include(plan, shell, args, is_nominal)
                }
                FacadeUse::Function {
                    shell: Some(shell),
                    slots,
                    ..
                } if !callable_head.contains(&id) => {
                    self.include(plan, shell, slots, is_nominal);
                }
                _ => {}
            }
        }
    }

    pub(super) fn include_callable(
        &mut self,
        callable: &BoundaryCallablePlan,
        layout: &[CallableExecutionStage],
        is_nominal: impl Fn(&QualifiedTypeName) -> bool + Copy,
    ) {
        let plan = callable.facade();
        let mut head = BTreeSet::new();
        let mut cursor = plan.root();
        let entry = callable.entry();
        for (stage, layout) in entry.head_stages.iter().zip(layout) {
            if let (
                BoundaryCallableHeadStage::Value { slots },
                CallableExecutionStage::Value(layout),
            ) = (stage, layout)
            {
                for param in layout.source_params() {
                    if let Some(shell) = param.product_shell() {
                        self.include(plan, shell, &slots[param.facade_slots()], is_nominal);
                    }
                }
                head.insert(cursor);
            }
            cursor = match plan.use_at(cursor) {
                FacadeUse::Function { result, .. } | FacadeUse::Forall { result, .. } => *result,
                _ => unreachable!("Swift head layout follows semantic stages"),
            };
        }
        self.include_plan(plan, &head, is_nominal);
    }

    pub(super) fn property_claims(&self) -> BTreeMap<String, PublicNameClaim> {
        property_claims(&self.0)
    }
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Field {
    key: SemanticKey,
    nominal: Option<QualifiedTypeName>,
}

impl Field {
    fn preferred(&self) -> String {
        let mut name = match &self.key {
            SemanticKey::Bare { name } => host_name_core(name),
            SemanticKey::Qualified {
                module_segments,
                name,
            } => {
                let mut parts = module_segments.clone();
                parts.push(name.clone());
                host_name_core(&parts.join("_"))
            }
            SemanticKey::Positional { index } => return format!("_{index}"),
        };
        if let Some((index, first)) = name.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
            name.replace_range(index..index + 1, &first.to_ascii_lowercase().to_string());
        }
        name
    }

    fn claim(&self, path: Location) -> Option<PublicNameClaim> {
        let preferred = self.preferred();
        let reuses_storage = self.nominal.is_none()
            && ((path.rights == 0 && preferred == "_0")
                || (path.rights == 1 && !path.left && preferred == "_1"));
        if reuses_storage {
            return None;
        }
        let nominal = self.nominal.as_ref().map_or_else(String::new, |name| {
            encode_source_identity(&format!(
                "{}/{}",
                name.module_segments().join("/"),
                name.name()
            ))
        });
        let key = FacadeShellId::new(FacadeKind::Product, vec![self.key.clone()]).encode_public();
        let id = format!(
            "{FIELD_SCOPE}:{}:{}:{nominal}:{key}",
            path.rights,
            u8::from(path.left)
        );
        Some(PublicNameClaim {
            id,
            scope: FIELD_SCOPE.to_owned(),
            preferred,
            is_module: false,
            is_source: false,
            forbidden_keys: BTreeSet::new(),
        })
    }
}

struct Member<'a> {
    marker: String,
    constructor: Constructor<'a>,
    output: Option<String>,
}

enum Constructor<'a> {
    None,
    Unit,
    Payload(String),
    Existential(ExistentialConstructor<'a>),
}

struct ExistentialConstructor<'a> {
    site: PreparedBoundaryCallableSite<'a>,
    host: String,
    universal: Vec<String>,
    hidden_count: usize,
}

struct MemberExtension {
    header: String,
    host: String,
    arguments: Vec<String>,
    verify_constructor: String,
}

fn render_member_extension(
    name: &QualifiedTypeName,
    suffix: &str,
    arity: usize,
    conformance: &str,
    shapes: &PreparedSwiftShapes<'_>,
    out: &mut String,
) -> MemberExtension {
    if arity == 0 {
        let carrier = shapes.nominal_type(name, arity, None);
        return MemberExtension {
            header: format!("extension {carrier}{conformance}"),
            host: shapes.host_binder().to_owned(),
            arguments: Vec::new(),
            verify_constructor: String::new(),
        };
    }
    let prefix = format!("__KioRowPrefix_{suffix}_");
    let host = format!("__KioRowHost_{suffix}");
    let constructor = shapes.nominal_type(name, arity, None);
    let protocol = shapes.host_protocol();
    let binder = shapes.host_binder();
    writeln!(out, "\npublic protocol {prefix}0 {{ associatedtype {host}: {protocol} }}\nextension {constructor}: {prefix}0 {{\n    public typealias {host} = {binder}\n}}").unwrap();
    let mut arguments = Vec::with_capacity(arity);
    let mut current = String::from("F");
    for index in (1..arity).rev() {
        let previous = index - 1;
        let link = format!("__KioRowLink_{suffix}_{index}");
        let argument = format!("__KioRowArgument_{suffix}_{index}");
        writeln!(out, "\npublic protocol {prefix}{index} {{\n    associatedtype {link}: {prefix}{previous}\n    associatedtype {argument}\n}}\nextension KioApply1: {prefix}{index} where F: {prefix}{previous} {{\n    public typealias {link} = F\n    public typealias {argument} = T\n}}").unwrap();
        arguments.push(format!("{current}.{argument}"));
        write!(current, ".{link}").unwrap();
    }
    arguments.reverse();
    let host = format!("{current}.{host}");
    // Public conformances provide the generic arguments. The concrete type
    // equality supplies authority even when a host adds its own conformances.
    let application = shapes.global_type("KioApply1");
    let mut exact_prefix = shapes.nominal_type(name, arity, Some(&host));
    for argument in &arguments {
        exact_prefix = format!("{application}<{exact_prefix}, {argument}>");
    }
    let verify_constructor = format!(
        "guard Swift::ObjectIdentifier(F.self) == Swift::ObjectIdentifier(({exact_prefix}).self) else {{ Swift::fatalError(\"invalid Kio nominal constructor conformance\") }}; "
    );
    arguments.push("T".to_owned());
    MemberExtension {
        header: format!(
            "extension KioApply1{conformance} where F: {prefix}{}",
            arity - 1
        ),
        host,
        arguments,
        verify_constructor,
    }
}

fn render_member<'a>(
    name: &QualifiedTypeName,
    prepared: &'a PreparedBoundaryCallableSites,
    shapes: &PreparedSwiftShapes<'_>,
    names: &SwiftNames,
    named_row: bool,
    out: &mut String,
) -> Result<Member<'a>, EmitError> {
    let live = prepared.public_newtype(name);
    let declaration = live
        .or_else(|| prepared.retained_public_newtype(name))
        .expect("the row names a public newtype");
    let suffix = swift_nominal_identity(name);
    let marker = format!("__KioRowField_{suffix}");
    let (constructor, projector) = match live.map(|decl| decl.surface()) {
        Some(BoundaryNewtypeSurface::Both {
            constructor,
            projector,
        }) => (Some(constructor), Some(projector)),
        Some(BoundaryNewtypeSurface::Constructor { member }) => (Some(member), None),
        Some(BoundaryNewtypeSurface::Projector { member }) => (None, Some(member)),
        _ => (None, None),
    };
    let mut result = Member {
        marker,
        constructor: Constructor::None,
        output: None,
    };
    if !named_row && constructor.is_none() && projector.is_none() {
        return Ok(result);
    }

    let arity = declaration.type_params().len();
    let conformance = if named_row {
        format!(": {}", result.marker)
    } else {
        String::new()
    };
    let MemberExtension {
        header,
        host,
        arguments,
        verify_constructor,
    } = render_member_extension(name, &suffix, arity, &conformance, shapes, out);
    let source_types = SourceTypePresentation {
        prepared,
        shapes,
        names,
    };
    let mut requirements = String::new();
    let mut implementation = String::new();
    for (constructs, member) in [(true, constructor), (false, projector)] {
        let Some(member) = member else { continue };
        let newtype = name.name().to_owned();
        let member = member.clone();
        let owner = if constructs {
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
        } else {
            BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member }
        };
        let site = BoundaryFacadeSiteId::new(name.module_segments().to_vec(), owner)
            .expect("a public nominal member has an exact site identity");
        let site = prepared_site(prepared, &site)?;
        let hidden_count = declaration.existential_params().len();
        if constructs && hidden_count != 0 {
            let (host_ref, type_refs) = if named_row {
                let host_alias = format!("__KioRowRoot_{suffix}");
                let argument_aliases = (0..arity)
                    .map(|index| format!("__KioRowType_{suffix}_{index}"))
                    .collect::<Vec<_>>();
                writeln!(
                    requirements,
                    "    associatedtype {host_alias}: {}",
                    shapes.host_protocol()
                )
                .unwrap();
                writeln!(implementation, "    public typealias {host_alias} = {host}").unwrap();
                for (alias, ty) in argument_aliases.iter().zip(&arguments) {
                    writeln!(requirements, "    associatedtype {alias}").unwrap();
                    writeln!(implementation, "    public typealias {alias} = {ty}").unwrap();
                }
                result.constructor = Constructor::Existential(ExistentialConstructor {
                    site,
                    host: host_alias.clone(),
                    universal: argument_aliases.clone(),
                    hidden_count,
                });
                (host_alias, argument_aliases)
            } else {
                (host.clone(), arguments.clone())
            };
            let hidden = (0..hidden_count)
                .map(|index| format!("KioHidden{index}"))
                .collect::<Vec<_>>();
            let bound = type_refs
                .into_iter()
                .chain(hidden.iter().cloned())
                .collect::<Vec<_>>();
            let mut payload = swift_row_member_payload(site, shapes, true, &host_ref, &bound)?;
            source_types.present_nominal_payload(site, true, &host_ref, &bound, &mut payload.ty)?;
            let mut params = Vec::new();
            let value = if payload.is_unit {
                format!("{}()", shapes.global_type("KioUnit"))
            } else {
                params.push(format!(
                    "_ value: {}",
                    escaping_param_ty(&payload.ty, payload.escaping)
                ));
                "value".to_owned()
            };
            for (index, ty) in hidden.iter().enumerate() {
                if !payload.captured.contains(ty) {
                    params.push(format!("asKioType{index} _: {ty}.Type"));
                }
            }
            let signature = format!("init{}({})", swift_generic_use(&hidden), params.join(", "));
            let witnesses = hidden
                .iter()
                .map(|ty| format!("__KioNativeWitness<{ty}>()"))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(requirements, "    {signature}").unwrap();
            writeln!(implementation, "    public {signature} {{ {verify_constructor}self.init(__kioPayload: __KioExistential(payload: {value}, witnesses: [{witnesses}])) }}").unwrap();
            continue;
        }

        let mut payload = swift_row_member_payload(site, shapes, constructs, &host, &arguments)?;
        source_types.present_nominal_payload(
            site,
            constructs,
            &host,
            &arguments,
            &mut payload.ty,
        )?;
        if constructs {
            if payload.is_unit {
                let unit = shapes.global_type("KioUnit");
                result.constructor = Constructor::Unit;
                requirements.push_str("    init()\n");
                writeln!(
                    implementation,
                    "    public init() {{ {verify_constructor}self.init(__kioPayload: {unit}()) }}"
                )
                .unwrap();
            } else {
                let role = format!("__KioRowInput_{suffix}");
                let argument = escaping_param_ty(&payload.ty, payload.escaping);
                if named_row {
                    writeln!(
                        requirements,
                        "    associatedtype {role}\n    init(_ value: {role})"
                    )
                    .unwrap();
                    writeln!(
                        implementation,
                        "    public typealias {role} = {}",
                        payload.ty
                    )
                    .unwrap();
                }
                writeln!(
                    implementation,
                    "    public init(_ value: {argument}) {{ {verify_constructor}self.init(__kioPayload: value) }}"
                )
                .unwrap();
                result.constructor = Constructor::Payload(role);
            }
        } else {
            let role = format!("__KioRowOutput_{suffix}");
            let value = payload.projected.as_deref().unwrap_or("__kioValue");
            if named_row {
                writeln!(
                    requirements,
                    "    associatedtype {role}\n    var value: {role} {{ get }}"
                )
                .unwrap();
                writeln!(
                    implementation,
                    "    public typealias {role} = {}",
                    payload.ty
                )
                .unwrap();
            }
            let ty = payload.ty;
            writeln!(
                implementation,
                "    public var value: {ty} {{ {verify_constructor}return __kioChecked({value}, as: ({ty}).self) }}"
            )
            .unwrap();
            result.output = Some(role);
        }
    }
    if named_row {
        writeln!(
            out,
            "\npublic protocol {} {{\n{requirements}}}",
            result.marker
        )
        .unwrap();
    }
    writeln!(out, "\n{header} {{\n{implementation}}}").unwrap();
    Ok(result)
}

// A native field location has a count of right edges and a final left edge,
// except the last slot, whose path has only right edges.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Location {
    rights: usize,
    left: bool,
}

impl Location {
    fn at(index: usize, arity: usize) -> Self {
        Self {
            rights: index,
            left: index + 1 < arity,
        }
    }

    fn render(self) -> (Vec<String>, String, String) {
        if self.rights == 0 {
            return (Vec::new(), "A".to_owned(), "_0".to_owned());
        }
        let mut constraints = Vec::new();
        let mut ty = String::from("B");
        let mut value = String::from("_1");
        let mut remaining = self.rights - 1;
        while remaining != 0 {
            let hop = 1 << remaining.ilog2();
            let suffix = tail_suffix(hop);
            constraints.push(format!("{ty}: __KioRowTail{suffix}"));
            ty.push_str(&format!(".Right{suffix}"));
            value.push_str(&format!(".__kioRight{suffix}"));
            remaining -= hop;
        }
        if self.left {
            constraints.push(format!("{ty}: __KioRowTail"));
            ty.push_str(".Left");
            value.push_str(".__kioLeft");
        }
        (constraints, ty, value)
    }

    fn ancestor_of(self, other: Self) -> bool {
        !self.left && self != other && self.rights <= other.rights
    }
}

fn tail_suffix(width: usize) -> String {
    if width == 1 {
        String::new()
    } else {
        width.to_string()
    }
}

fn render_operations(
    rows: &ProductRows,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &PreparedSwiftShapes<'_>,
    names: &SwiftNames,
    history: &[PublicNameDelta],
    out: &mut String,
) -> Result<(), EmitError> {
    let claims = rows.property_claims();
    let rows = &rows.0;
    if rows.iter().any(|row| row.len() > 2) {
        out.push_str(concat!(
            "\npublic protocol __KioRowTail {\n",
            "    associatedtype Left\n",
            "    associatedtype Right\n",
            "    var __kioLeft: Left { get }\n",
            "    var __kioRight: Right { get }\n",
            "}\nextension Product: __KioRowTail {\n",
            "    public typealias Left = A\n",
            "    public typealias Right = B\n",
            "    public var __kioLeft: A { _0 }\n",
            "    public var __kioRight: B { _1 }\n",
            "}\n",
        ));
    }
    // Compose powers of two so each accessor depends on a logarithmic
    // number of associated-type projections. Swift otherwise expands
    // every intervening tail conformance in one generic signature.
    let largest_skip = rows.iter().map(|row| row.len() - 2).max().unwrap_or(0);
    for power in (1..usize::BITS)
        .map(|exponent| 1usize << exponent)
        .take_while(|width| *width <= largest_skip)
    {
        let (constraints, ty, value) = Location {
            rights: power,
            left: false,
        }
        .render();
        let clause = where_clause(constraints);
        writeln!(
            out,
            "\npublic protocol __KioRowTail{power} {{\n    associatedtype Right{power}\n    var __kioRight{power}: Right{power} {{ get }}\n}}\nextension Product: __KioRowTail{power}{clause} {{\n    public var __kioRight{power}: {ty} {{ {value} }}\n}}",
        ).unwrap();
    }
    let row_members = rows
        .iter()
        .flatten()
        .filter_map(|field| field.nominal.as_ref())
        .collect::<BTreeSet<_>>();
    let mut members = BTreeMap::new();
    for name in prepared
        .public_newtypes()
        .map(|declaration| declaration.name())
        .chain(row_members.iter().copied())
        .collect::<BTreeSet<_>>()
    {
        let in_row = row_members.contains(name);
        let member = render_member(name, prepared, shapes, names, in_row, out)?;
        if in_row {
            members.insert(name, member);
        }
    }
    let names = allocate_public_names_by_claim(
        &claims.into_values().collect::<Vec<_>>(),
        history,
        &BTreeMap::from([(
            FIELD_SCOPE.to_owned(),
            BTreeSet::from(["_0".to_owned(), "_1".to_owned()]),
        )]),
        |name| name.trim_end_matches('_').to_owned(),
        str::to_owned,
        |claim, index| Some(format!("{}{}", claim.preferred, "_".repeat(index + 1))),
        fields_can_overlap,
    )
    .map_err(EmitError::internal)?;
    let mut getters = BTreeSet::new();
    let mut initializers = BTreeSet::new();
    for row in rows {
        let arity = row.len();
        let mut constraints = BTreeSet::new();
        let mut parameters = Vec::with_capacity(arity);
        let mut values = Vec::with_capacity(arity);
        let mut generics = Vec::new();
        let mut selectors = Vec::new();
        let field_types = match arity {
            2 => vec!["A".to_owned(), "B".to_owned()],
            _ => {
                // Bind each tail field directly. Express the spine with one
                // same-type requirement instead of a growing chain of
                // dependent associated types in the initializer signature.
                generics.extend((1..arity).map(|index| format!("KioField{index}")));
                std::iter::once("A".to_owned())
                    .chain(generics.iter().cloned())
                    .collect::<Vec<_>>()
            }
        };
        for (index, field) in row.iter().enumerate() {
            let path = Location::at(index, arity);
            let (mut field_constraints, ty, value) = path.render();
            let member = field.nominal.as_ref().and_then(|name| members.get(name));
            if let Some(member) = member {
                field_constraints.push(format!("{ty}: {}", member.marker));
            }
            let claim = field.claim(path);
            let name = claim
                .as_ref()
                .map_or_else(|| field.preferred(), |claim| names[&claim.id].clone());
            if let Some(claim) = claim
                && getters.insert(claim.id)
            {
                let (ret, body) =
                    if let Some(output) = member.and_then(|member| member.output.as_ref()) {
                        (format!("{ty}.{output}"), format!("{value}.value"))
                    } else {
                        (ty.clone(), value)
                    };
                let where_clause = where_clause(field_constraints);
                let property = swift_ident(&name);
                writeln!(out, "\npublic extension Product{where_clause} {{\n    var {property}: {ret} {{ {body} }}\n}}").unwrap();
            }
            let label = swift_ident(&name);
            let ty = &field_types[index];
            if let Some(member) = member {
                constraints.insert(format!("{ty}: {}", member.marker));
            }
            match member
                .map(|member| &member.constructor)
                .unwrap_or(&Constructor::None)
            {
                Constructor::Existential(existential) => {
                    let hidden = (0..existential.hidden_count)
                        .map(|stage| format!("KioRowType_{index}_{stage}"))
                        .collect::<Vec<_>>();
                    let bound = existential
                        .universal
                        .iter()
                        .map(|argument| format!("{ty}.{argument}"))
                        .chain(hidden.iter().cloned())
                        .collect::<Vec<_>>();
                    let host = format!("{ty}.{}", existential.host);
                    let payload =
                        swift_row_member_payload(existential.site, shapes, true, &host, &bound)?;
                    parameters.push(format!(
                        "{label} value{index}: {}",
                        escaping_param_ty(&payload.ty, payload.escaping)
                    ));
                    let mut operands = Vec::new();
                    if !payload.is_unit {
                        operands.push(format!("value{index}"));
                    }
                    for (stage, generic) in hidden.iter().enumerate() {
                        if !payload.captured.contains(generic) {
                            selectors.push(format!("asKioType{index}_{stage} _: {generic}.Type"));
                            operands.push(format!("asKioType{stage}: {generic}.self"));
                        }
                    }
                    let operands = operands.join(", ");
                    values.push(format!("{ty}({operands})"));
                    generics.extend(hidden);
                }
                Constructor::Payload(input) => {
                    parameters.push(format!("{label} value{index}: {ty}.{input}"));
                    values.push(format!("{ty}(value{index})"));
                }
                Constructor::Unit => {
                    parameters.push(format!("{label} _: {}", shapes.global_type("KioUnit")));
                    values.push(format!("{ty}()"));
                }
                Constructor::None => {
                    parameters.push(format!("{label} value{index}: {ty}"));
                    values.push(format!("value{index}"));
                }
            }
        }
        if parameters == ["_0 value0: A", "_1 value1: B"] {
            continue;
        }
        let product = shapes.global_type("Product");
        let mut right = values.pop().expect("a row has at least two fields");
        let mut body = String::new();
        if arity > 2 {
            let mut tail = String::new();
            for ty in &field_types[1..arity - 1] {
                write!(tail, "{product}<{ty}, ").unwrap();
            }
            write!(tail, "{}{}", field_types[arity - 1], ">".repeat(arity - 2)).unwrap();
            constraints.insert(format!("B == {tail}"));
            for index in (1..arity - 1).rev() {
                let local = format!("tail{index}");
                let ty = &field_types[index];
                let value = &values[index];
                writeln!(
                    body,
                    "let {local} = {product}<{ty}, _>(_0: {value}, _1: {right})"
                )
                .unwrap();
                right = local;
            }
        }
        let where_clause = where_clause(constraints);
        let left = &values[0];
        parameters.extend(selectors);
        let params = parameters.join(", ");
        let generics = swift_generic_use(&generics);
        if initializers.insert((where_clause.clone(), params.clone())) {
            if arity == 2 {
                writeln!(out, "\npublic extension Product{where_clause} {{\n    init{generics}({params}) {{ self.init(_0: {left}, _1: {right}) }}\n}}").unwrap();
            } else {
                writeln!(
                    out,
                    "\npublic extension Product {{\n    init{generics}({params}){where_clause} {{"
                )
                .unwrap();
                for line in body.lines() {
                    writeln!(out, "        {line}").unwrap();
                }
                writeln!(
                    out,
                    "        self.init(_0: {left}, _1: {right})\n    }}\n}}"
                )
                .unwrap();
            }
        }
    }
    Ok(())
}

fn where_clause(constraints: impl IntoIterator<Item = String>) -> String {
    let constraints = constraints.into_iter().collect::<Vec<_>>();
    if constraints.is_empty() {
        String::new()
    } else {
        format!(" where {}", constraints.join(", "))
    }
}

fn property_claims(rows: &BTreeSet<Vec<Field>>) -> BTreeMap<String, PublicNameClaim> {
    rows.iter()
        .flat_map(|row| {
            row.iter().enumerate().filter_map(|(index, field)| {
                field
                    .claim(Location::at(index, row.len()))
                    .map(|claim| (claim.id.clone(), claim))
            })
        })
        .collect()
}

fn fields_can_overlap(first: &PublicNameClaim, second: &PublicNameClaim) -> bool {
    if first.scope != FIELD_SCOPE || second.scope != FIELD_SCOPE {
        return true;
    }
    fn facts(id: &str) -> (Location, Option<&str>) {
        let mut fields = id.split(':');
        assert_eq!(fields.next(), Some(FIELD_SCOPE));
        let rights = fields
            .next()
            .expect("Swift field identity has a path")
            .parse()
            .expect("Swift paths count right edges");
        let left = fields.next() == Some("1");
        let nominal = fields.next().filter(|name| !name.is_empty());
        (Location { rights, left }, nominal)
    }
    let (first_path, first) = facts(&first.id);
    let (second_path, second) = facts(&second.id);
    if first_path == second_path {
        first.is_none() || second.is_none() || first == second
    } else {
        !(first.is_some() && first_path.ancestor_of(second_path)
            || second.is_some() && second_path.ancestor_of(first_path))
    }
}

#[cfg(test)]
mod tests {
    use super::Location;

    #[test]
    fn distant_field_paths_compose_bounded_tail_projections() {
        let (requirements, ty, value) = Location::at(47, 48).render();
        assert_eq!(
            requirements,
            [
                "B: __KioRowTail32",
                "B.Right32: __KioRowTail8",
                "B.Right32.Right8: __KioRowTail4",
                "B.Right32.Right8.Right4: __KioRowTail2",
            ]
        );
        assert_eq!(ty, "B.Right32.Right8.Right4.Right2");
        assert_eq!(value, "_1.__kioRight32.__kioRight8.__kioRight4.__kioRight2");

        let (requirements, ty, value) = Location::at(46, 48).render();
        assert_eq!(requirements.len(), 5);
        assert_eq!(ty, "B.Right32.Right8.Right4.Right.Left");
        assert_eq!(
            value,
            "_1.__kioRight32.__kioRight8.__kioRight4.__kioRight.__kioLeft"
        );
    }
}
