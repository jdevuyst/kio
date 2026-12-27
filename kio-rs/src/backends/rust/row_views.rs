//! Source aliases for canonical Rust products and sums, and named product views.

use std::fmt::Write as _;

use crate::ast::Routed;
use crate::backends::boundary_facade::{
    BoundaryAliasUse, BoundaryAliasUses, BoundaryFacadePlan, BoundaryRowField, SemanticKey,
    prepare_canonical_alias_argument, project_live_callable_aliases, project_live_declared_aliases,
};
use crate::backends::public_names::PublicNameDelta;
use crate::backends::value_plan::{ValuePlan, ValueUse, ValueUseId};
use crate::pass::resolve::Package;

use super::{
    BTreeMap, BTreeSet, BoundaryFacadeSiteOwner, BoundaryHostBindingOrigin,
    BoundaryHostTypeBinding, BoundaryNominalDeclaration, EmitError, FacadeBinderId, FacadeUse,
    FacadeUseId, PreparedBoundaryAlias, PreparedBoundaryCallableSite,
    PreparedBoundaryCallableSites, PreparedRustRenderContext, PreparedRustScope,
    PreparedRustTypeParameter, PreparedRustTypePosition, PreparedRustUseOwner,
    PreparedRustUseRenderContext, QualifiedTypeName, RUST_HOST_PARAMETER, TypeCtx,
    escape_rust_keyword, prepared_alias_dependencies, prepared_host_assoc_name,
    render_prepared_use, role_literal_primitive_type, rust_host_owner, rust_public_ident,
};

pub(super) struct Display<'a> {
    package: &'a Package<Routed>,
    pub(super) names: super::row_names::RowNames,
    rows: BTreeMap<&'a QualifiedTypeName, &'a PreparedBoundaryAlias>,
    sites: BTreeMap<&'a super::BoundaryFacadeSiteId, BoundaryAliasUses>,
}

impl<'a> Display<'a> {
    pub(super) fn new(
        package: &'a Package<Routed>,
        prepared: &'a PreparedBoundaryCallableSites,
        aliases: &Aliases<'a>,
        history: &[PublicNameDelta],
        facade_index: &super::PreparedRustFacadeIndex,
    ) -> Result<Self, EmitError> {
        let rows = aliases
            .iter()
            .map(|(name, alias, _)| (*name, *alias))
            .collect::<BTreeMap<_, _>>();
        let names = super::row_names::RowNames::new(
            aliases
                .iter()
                .map(|(name, _, fields)| (*name, fields.is_some())),
            prepared
                .host_bindings()
                .filter(|binding| matches!(binding.origin(), BoundaryHostBindingOrigin::Live))
                .map(|binding| (binding.name(), binding.type_params())),
            prepared
                .public_newtypes()
                .chain(prepared.retained_public_newtypes().filter(|entry| {
                    facade_index
                        .eligible_retained_newtypes
                        .contains(entry.name())
                }))
                .map(|entry| (entry.name(), entry.type_params())),
            history,
        )
        .map_err(EmitError::unsupported)?;
        let sites = if rows.is_empty() {
            BTreeMap::new()
        } else {
            prepared
                .sites()
                .filter(|site| site.execution().is_some())
                .filter_map(|site| {
                    let aliases = project_live_callable_aliases(package, site, |name| {
                        rows.contains_key(name)
                    });
                    (!aliases.uses.is_empty()).then_some((site.site(), aliases))
                })
                .collect()
        };
        Ok(Self {
            package,
            names,
            rows,
            sites,
        })
    }

    pub(super) fn parameter_root(
        &self,
        site: PreparedBoundaryCallableSite<'_>,
        value_stage: usize,
        parameter: usize,
    ) -> Option<ValueUseId> {
        Some(
            *self
                .sites
                .get(site.site())?
                .parameters
                .get(value_stage)?
                .get(parameter)?,
        )
    }

    fn alias_use(
        &self,
        context: PreparedRustUseRenderContext<'_>,
        use_: &BoundaryAliasUse,
    ) -> Result<Option<String>, EmitError> {
        let alias = self.rows[&use_.name];
        if use_.arguments.len() != alias.binders().len() {
            return Ok(None);
        }
        let dependencies = prepared_alias_dependencies(&alias.plan, alias.plan.root());
        let mut marker_parameters = BTreeSet::new();
        marker_binders(
            &alias.plan,
            alias.plan.root(),
            false,
            &mut marker_parameters,
        );
        let mut arguments = Vec::new();
        if dependencies.host {
            arguments.push(context.type_ctx.host_param().to_owned());
        }
        let ambient = use_
            .scope
            .iter()
            .map(|(param, _)| param.clone())
            .collect::<Vec<_>>();
        for (argument, binder) in use_.arguments.iter().zip(alias.binders()) {
            if !dependencies.binders.contains(&binder) {
                continue;
            }
            let plan = prepare_canonical_alias_argument(
                self.package,
                &ambient,
                argument,
                context.shapes.prepared,
                |name| self.rows.contains_key(name),
            )
            .map_err(|error| EmitError::unsupported(error.to_string()))?;
            let mut scope = PreparedRustScope::default();
            for (local, (_, outer)) in plan.binders.iter().copied().zip(&use_.scope) {
                let Some(spelling) = context.scope.binders.get(outer) else {
                    return Ok(None);
                };
                scope.binders.insert(local, spelling.clone());
                if let Some(view) = context.scope.direct_views.get(outer) {
                    scope.direct_views.insert(local, view.clone());
                }
            }
            let argument_context = PreparedRustUseRenderContext {
                owner: PreparedRustUseOwner::Standalone {
                    nominals: &plan.nominals,
                    presentation: &plan.execution,
                    values: &plan.values,
                    native_binders: &BTreeSet::new(),
                },
                plan: &plan.facade,
                scope: &scope,
                ..context
            };
            let root = plan.facade.root();
            let rendered = if marker_parameters.contains(&binder) {
                render_prepared_use(argument_context, root, PreparedRustTypePosition::Marker)?
            } else {
                self.render(
                    argument_context,
                    &plan.values,
                    &plan.display,
                    plan.values.root(),
                    root,
                )?
            };
            arguments.push(rendered);
        }
        let name = self.names.alias(&use_.name);
        let owner = self.names.path(&use_.name).join("::");
        Ok(Some(format!(
            "{}::shapes::{owner}::{name}{}",
            context.shapes.crate_root(),
            generics(&arguments)
        )))
    }

    fn render(
        &self,
        context: PreparedRustUseRenderContext<'_>,
        values: &ValuePlan,
        aliases: &BoundaryAliasUses,
        value: ValueUseId,
        facade: FacadeUseId,
    ) -> Result<String, EmitError> {
        if let Some(alias) = aliases.uses.get(&value)
            && let Some(rendered) = self.alias_use(context, alias)?
        {
            return Ok(rendered);
        }
        let (slots, product) = match context.plan.use_at(facade) {
            FacadeUse::Product { args, .. } => (args.as_slice(), true),
            FacadeUse::Sum { args, .. } => (args.as_slice(), false),
            _ => return render_prepared_use(context, facade, PreparedRustTypePosition::Value),
        };
        self.render_spine(context, values, aliases, value, slots, product)
    }

    fn render_spine(
        &self,
        context: PreparedRustUseRenderContext<'_>,
        values: &ValuePlan,
        aliases: &BoundaryAliasUses,
        value: ValueUseId,
        slots: &[FacadeUseId],
        product: bool,
    ) -> Result<String, EmitError> {
        let mut rendered = Vec::with_capacity(slots.len());
        let mut next = value;
        let (last, prefix) = slots.split_last().expect("a source spine contains a slot");
        let mut tail = None;
        for slot in prefix {
            if let Some(alias) = aliases.uses.get(&next)
                && let Some(rendered_alias) = self.alias_use(context, alias)?
            {
                tail = Some(rendered_alias);
                break;
            }
            let (left, right) = match values.use_at(next) {
                ValueUse::Product { left, right } if product => (*left, *right),
                ValueUse::Sum { left, right } if !product => (*left, *right),
                _ => unreachable!("Rust source display follows the checked binary value spine"),
            };
            rendered.push(self.render(context, values, aliases, left, *slot)?);
            next = right;
        }
        let mut tail = match tail {
            Some(tail) => tail,
            None => self.render(context, values, aliases, next, *last)?,
        };
        let name = if product { "Product" } else { "Sum" };
        for first in rendered.into_iter().rev() {
            tail = format!(
                "{}::shapes::{name}<{first}, {tail}>",
                context.shapes.crate_root()
            );
        }
        Ok(tail)
    }

    pub(super) fn render_value(
        &self,
        context: PreparedRustUseRenderContext<'_>,
        facade: FacadeUseId,
    ) -> Result<String, EmitError> {
        let site = context.owner.callable();
        let Some(aliases) = self.sites.get(site.site()) else {
            return render_prepared_use(context, facade, PreparedRustTypePosition::Value);
        };
        let values = site.plan().value_plan();
        self.render(context, values, aliases, values.source(facade), facade)
    }

    pub(super) fn render_parameter(
        &self,
        context: PreparedRustUseRenderContext<'_>,
        value: ValueUseId,
        slots: &[FacadeUseId],
    ) -> Result<String, EmitError> {
        let site = context.owner.callable();
        self.render_spine(
            context,
            site.plan().value_plan(),
            &self.sites[site.site()],
            value,
            slots,
            true,
        )
    }
}

pub(super) type Aliases<'a> = Vec<(
    &'a QualifiedTypeName,
    &'a PreparedBoundaryAlias,
    Option<Vec<BoundaryRowField<'a>>>,
)>;

pub(super) fn aliases<'a>(
    catalog: &'a BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
    prepared: &PreparedBoundaryCallableSites,
) -> Aliases<'a> {
    catalog
        .iter()
        .filter_map(|(name, alias)| {
            if matches!(alias.plan.use_at(alias.plan.root()), FacadeUse::Sum { .. }) {
                let nameable = alias.plan.uses().iter().all(|node| match node {
                    FacadeUse::Nominal { name, .. } => {
                        prepared.public_newtype(name).is_some()
                            || prepared.host_binding(name).is_some_and(|binding| {
                                binding.origin() == BoundaryHostBindingOrigin::Live
                            })
                    }
                    _ => true,
                });
                return nameable.then_some((name, alias, None));
            }
            let fields = alias.row_fields(prepared)?;
            let nameable =
                alias
                    .nominals
                    .declarations()
                    .all(|(name, declaration)| match declaration {
                        BoundaryNominalDeclaration::HostType { .. } => {
                            prepared.host_binding(name).is_some_and(|binding| {
                                binding.origin() == BoundaryHostBindingOrigin::Live
                            })
                        }
                        BoundaryNominalDeclaration::Newtype { .. } => {
                            prepared.public_newtype(name).is_some()
                        }
                    });
            nameable.then_some((name, alias, Some(fields)))
        })
        .collect()
}

fn marker_binders(
    plan: &BoundaryFacadePlan,
    id: FacadeUseId,
    marker: bool,
    binders: &mut BTreeSet<FacadeBinderId>,
) {
    match plan.use_at(id) {
        FacadeUse::Bound { binder, .. } if marker => {
            binders.insert(*binder);
        }
        FacadeUse::Apply {
            constructor, args, ..
        } => {
            marker_binders(plan, *constructor, true, binders);
            for arg in args {
                marker_binders(plan, *arg, true, binders);
            }
        }
        FacadeUse::Forall { result, .. } => marker_binders(plan, *result, true, binders),
        FacadeUse::Function { slots, result, .. } => {
            for slot in slots {
                marker_binders(plan, *slot, true, binders);
            }
            marker_binders(plan, *result, true, binders);
        }
        FacadeUse::Product { args, .. } | FacadeUse::Sum { args, .. } => {
            for arg in args {
                marker_binders(plan, *arg, marker, binders);
            }
        }
        _ => {}
    }
}

fn generics(args: &[String]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!("<{}>", args.join(", "))
    }
}

struct FlatField {
    owner: String,
    associated: String,
    primitive: String,
    nominal: String,
    constructor: String,
    projector: String,
}

fn flat_field(
    alias: &PreparedBoundaryAlias,
    field: &BoundaryRowField<'_>,
    nominal: &str,
) -> Option<FlatField> {
    let name = field.nominal?;
    let BoundaryFacadeSiteOwner::NewtypeConstructor {
        member: constructor,
        ..
    } = field.constructor.as_ref()?.owner()
    else {
        unreachable!("the shared row plan assigns a constructor site");
    };
    let BoundaryFacadeSiteOwner::NewtypeProjector {
        member: projector, ..
    } = field.projector.as_ref()?.owner()
    else {
        unreachable!("the shared row plan assigns a projector site");
    };
    let BoundaryNominalDeclaration::Newtype {
        type_params,
        existential_params,
        transparent_payload: Some(payload),
        ..
    } = alias.nominals.declaration(name)?
    else {
        return None;
    };
    if !type_params.is_empty() || !existential_params.is_empty() {
        return None;
    }
    let FacadeUse::Nominal { name: host, .. } = payload.facade().use_at(payload.payload_root())
    else {
        return None;
    };
    let BoundaryNominalDeclaration::HostType {
        type_params,
        binding: BoundaryHostTypeBinding::Role(role),
    } = alias.nominals.declaration(host)?
    else {
        return None;
    };
    if !type_params.is_empty() {
        return None;
    }
    Some(FlatField {
        owner: rust_host_owner(&host.module_segments().join("/")),
        associated: prepared_host_assoc_name(host),
        primitive: if *role == crate::ast::Role::Str {
            "::std::string::String".to_owned()
        } else {
            format!("::std::primitive::{}", role_literal_primitive_type(*role))
        },
        nominal: nominal.to_owned(),
        constructor: rust_public_ident(constructor),
        projector: rust_public_ident(projector),
    })
}

fn field_name(key: &SemanticKey) -> String {
    match key {
        SemanticKey::Bare { name } => name.to_ascii_lowercase(),
        SemanticKey::Qualified {
            module_segments,
            name,
        } => {
            format!(
                "{}_{}",
                module_segments.join("_"),
                name.to_ascii_lowercase()
            )
        }
        SemanticKey::Positional { index } => format!("_{index}"),
    }
}

fn conversions(
    out: &mut String,
    host_bound: &str,
    view_name: &str,
    fields: &[(String, String)],
    types: &[String],
    raw_fields: &[bool],
    crate_root: &str,
) {
    let relation = format!("{crate_root}::shapes::__KioRowField");
    let mut impl_declarations = Vec::new();
    if raw_fields.contains(&true) {
        impl_declarations.push(host_bound.to_owned());
    }
    let mut carriers = Vec::new();
    let mut parameters = Vec::new();
    let mut paths = Vec::new();
    let mut prefix = "value".to_owned();
    for _ in 1..fields.len() {
        paths.push(format!("{prefix}._0"));
        prefix.push_str("._1");
    }
    paths.push(prefix);
    let mut to_fields = Vec::new();
    let mut values = Vec::new();
    for ((((field, parameter), exact), path), raw) in
        fields.iter().zip(types).zip(paths).zip(raw_fields)
    {
        if *raw {
            impl_declarations.push(format!("{parameter}: {relation}<{exact}>"));
            carriers.push(exact.clone());
            to_fields.push(format!(
                "{field}: <{parameter} as {relation}<{exact}>>::view({path})"
            ));
            values.push(format!(
                "<{parameter} as {relation}<{exact}>>::lift(value.{field})"
            ));
        } else {
            // The conversion moves each leaf at its concrete Rust type. An
            // associated type in the source alias need not determine its input.
            impl_declarations.push(format!("{parameter}: ::std::clone::Clone + 'static"));
            carriers.push(parameter.clone());
            to_fields.push(format!("{field}: {path}"));
            values.push(format!("value.{field}"));
        }
        parameters.push(parameter.clone());
    }
    let alias_type = carriers
        .into_iter()
        .rev()
        .reduce(|tail, head| format!("{crate_root}::shapes::Product<{head}, {tail}>"))
        .expect("a product has fields");
    let mut from_fields = values.last().expect("a product has fields").clone();
    for value in values[..values.len() - 1].iter().rev() {
        from_fields = format!("{crate_root}::shapes::Product {{ _0: {value}, _1: {from_fields} }}");
    }
    let to_fields = to_fields.join(", ");
    let view_type = format!("{view_name}{}", generics(&parameters));
    let decl = generics(&impl_declarations);
    writeln!(out, "impl{decl} ::std::convert::From<{alias_type}> for {view_type} {{ fn from(value: {alias_type}) -> Self {{ Self {{ {to_fields} }} }} }}").unwrap();
    writeln!(out, "impl{decl} ::std::convert::From<{view_type}> for {alias_type} {{ fn from(value: {view_type}) -> Self {{ {from_fields} }} }}").unwrap();
}

fn field_relation(
    out: &mut String,
    fields: BTreeMap<String, FlatField>,
    shapes: PreparedRustRenderContext<'_>,
) {
    out.push_str(
        r#"
mod __kio_row_field_private {
    pub trait Sealed<T> {}
    impl<T> Sealed<T> for T {}
}

#[doc(hidden)]
pub trait __KioRowField<T>: __kio_row_field_private::Sealed<T> {
    fn lift(value: Self) -> T;
    fn view(value: T) -> Self;
}

impl<T> __KioRowField<T> for T {
    fn lift(value: Self) -> Self { value }
    fn view(value: Self) -> Self { value }
}
"#,
    );
    for field in fields.into_values() {
        let FlatField {
            owner,
            associated,
            primitive,
            nominal,
            constructor,
            projector,
        } = field;
        let bounds = format!(
            "<{RUST_HOST_PARAMETER}: {}::host::Host + {owner}<{associated} = {primitive}>>",
            shapes.crate_root()
        );
        writeln!(
            out,
            "impl{bounds} __kio_row_field_private::Sealed<{nominal}> for {primitive} {{}}"
        )
        .unwrap();
        writeln!(
            out,
            "impl{bounds} __KioRowField<{nominal}> for {primitive} {{
    fn lift(value: Self) -> {nominal} {{ <{nominal}>::{constructor}(value) }}
    fn view(value: {nominal}) -> Self {{ <{nominal}>::{projector}(value) }}
}}"
        )
        .unwrap();
    }
}

#[derive(Default)]
pub(super) struct Namespace {
    children: BTreeMap<String, Namespace>,
    items: String,
}

impl Namespace {
    pub(super) fn at(&mut self, path: &[String]) -> &mut String {
        match path.split_first() {
            Some((segment, rest)) => self.children.entry(segment.clone()).or_default().at(rest),
            None => &mut self.items,
        }
    }

    pub(super) fn render(self, out: &mut String) {
        out.push_str(&self.items);
        for (name, child) in self.children {
            writeln!(out, "pub mod {name} {{").unwrap();
            child.render(out);
            out.push_str("}\n");
        }
    }
}

pub(super) fn render(
    aliases: &Aliases<'_>,
    shapes: PreparedRustRenderContext<'_>,
    display: &Display<'_>,
    namespace: &mut Namespace,
) -> Result<String, EmitError> {
    let names = &display.names;
    let crate_root = shapes.crate_root();
    let mut flat_fields = BTreeMap::new();
    let mut native_values = false;
    for (name, alias, row_fields) in aliases {
        let root = alias.plan.root();
        let mut marker_parameters = BTreeSet::new();
        marker_binders(&alias.plan, root, false, &mut marker_parameters);
        let mut scope = PreparedRustScope::default();
        let mut native_binders = BTreeSet::new();
        for binder in alias.binders() {
            let local = format!("__KioRowType{}", binder.index());
            scope.binders.insert(binder, local);
            if !marker_parameters.contains(&binder) {
                native_binders.insert(binder);
            }
        }
        let dependencies = prepared_alias_dependencies(&alias.plan, root);
        let mut declarations = Vec::new();
        if dependencies.host {
            declarations.push(format!("{RUST_HOST_PARAMETER}: {crate_root}::host::Host",));
        }
        for binder in dependencies.binders {
            let local = scope.binders[&binder].clone();
            declarations.push(if native_binders.contains(&binder) {
                native_values = true;
                format!("{local}: {crate_root}::shapes::__KioRowValue")
            } else {
                PreparedRustTypeParameter {
                    name: local.clone(),
                    kind_arity: alias.plan.binder(binder).kind.arity(),
                }
                .declaration(crate_root)
            });
        }
        let context = PreparedRustUseRenderContext {
            owner: PreparedRustUseOwner::Standalone {
                nominals: &alias.nominals,
                presentation: &alias.execution,
                values: &alias.values,
                native_binders: &native_binders,
            },
            plan: &alias.plan,
            scope: &scope,
            shapes,
            type_ctx: TypeCtx::Shape,
        };
        let rhs = if row_fields.is_none() {
            let written = project_live_declared_aliases(display.package, name, alias, |name| {
                display.rows.contains_key(name)
            });
            display.render(context, &alias.values, &written, alias.values.root(), root)?
        } else {
            render_prepared_use(context, root, PreparedRustTypePosition::Value)?
        };
        let alias_name = names.alias(name);
        let items = namespace.at(&names.path(name));
        if row_fields.is_some() {
            writeln!(
                items,
                "/// Convert to `{}` with `.into()` to use the fields by name.",
                names.view(name)
            )
            .unwrap();
        }
        writeln!(
            items,
            "#[allow(type_alias_bounds)]\npub type {alias_name}{} = {rhs};",
            generics(&declarations)
        )
        .unwrap();
        let Some(row_fields) = row_fields else {
            continue;
        };
        let view_name = names.view(name);
        let mut field_names = row_fields
            .iter()
            .map(|field| field_name(field.key))
            .collect::<Vec<_>>();
        let mut counts = BTreeMap::new();
        for field in &field_names {
            *counts.entry(field.clone()).or_insert(0) += 1;
        }
        for (index, field) in field_names.iter_mut().enumerate() {
            if counts[field] > 1 {
                *field = format!("__kio_field_{index}");
            }
            *field = escape_rust_keyword(field);
        }
        let types = row_fields
            .iter()
            .map(|field| {
                render_prepared_use(context, field.facade, PreparedRustTypePosition::Value)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let fields = items;
        let params = (0..types.len())
            .map(|index| format!("__KioField{index}"))
            .collect::<Vec<_>>();
        writeln!(
            fields,
            "/// Use `.into()` to build `{alias_name}` from these fields.\npub struct {view_name}{} {{",
            generics(&params)
        )
        .unwrap();
        for (name, param) in field_names.iter().zip(&params) {
            writeln!(fields, "    pub {name}: {param},").unwrap();
        }
        fields.push_str("}\n");
        let flat = row_fields
            .iter()
            .zip(&types)
            .map(|(field, ty)| flat_field(alias, field, ty))
            .collect::<Vec<_>>();
        conversions(
            fields,
            &format!("{RUST_HOST_PARAMETER}: {crate_root}::host::Host",),
            view_name,
            &field_names.into_iter().zip(params).collect::<Vec<_>>(),
            &types,
            &flat.iter().map(Option::is_some).collect::<Vec<_>>(),
            crate_root,
        );
        for field in flat.into_iter().flatten() {
            flat_fields.entry(field.nominal.clone()).or_insert(field);
        }
    }
    let mut out = String::new();
    if native_values {
        out.push_str(
            "\n#[doc(hidden)]\npub trait __KioRowValue: Clone + 'static {}\n\
            impl<T: Clone + 'static> __KioRowValue for T {}\n",
        );
    }
    if !flat_fields.is_empty() {
        field_relation(&mut out, flat_fields, shapes);
    }
    Ok(out)
}
