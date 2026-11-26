//! Source-owned type synonyms and record patterns for checked structural aliases.
use super::*;
use crate::backends::boundary_facade::{PreparedBoundaryAlias, QualifiedTypeName};
use crate::backends::haskell::{row_names::RowNames, skin::HaskellShapes};

#[derive(Default)]
pub(super) struct OwnerRows {
    pub(super) exports: Vec<String>,
    pub(super) imports: std::collections::BTreeSet<String>,
    pub(super) body: String,
}

pub(super) struct RowType {
    pub(super) name: String,
    selectors: Vec<String>,
    host: bool,
    monad: bool,
    binders: Vec<TypeParam>,
    body: Type<Routed>,
    canonical_type: bool,
}

fn uses_binder(ty: &str, binder: &str) -> bool {
    ty.split(|ch: char| !haskell_name_character(ch))
        .any(|token| token == binder)
}

impl RowType {
    fn parameters(&self, names: &super::super::naming::StandardNames) -> String {
        let mut params = Vec::new();
        if self.host {
            params.push(format!("(h :: {}.Type)", names.data_kind));
        }
        if self.monad {
            params.push(format!("(m :: {0}.Type -> {0}.Type)", names.data_kind));
        }
        params.extend(
            self.binders
                .iter()
                .map(|p| super::super::skin::kinded_haskell_binder(p, names)),
        );
        params.into_iter().map(|p| format!(" {p}")).collect()
    }
}

pub(in crate::backends::haskell) fn is_sum(
    plan: &crate::backends::boundary_facade::BoundaryFacadePlan,
) -> bool {
    matches!(
        plan.use_at(plan.root()),
        crate::backends::boundary_facade::FacadeUse::Sum { .. }
    )
}

pub(super) fn prepare(
    row: &QualifiedTypeName,
    alias: &PreparedBoundaryAlias,
    names: &RowNames,
    prepared: &PreparedBoundaryCallableSites,
    facade: &HaskellFacadeCatalog,
    shapes: &HaskellShapes<'_>,
) -> Result<RowType, EmitError> {
    let body_id = super::super::facade::row_boundary(row);
    let owner = row.module_segments().join("/");
    let binders = alias
        .binders()
        .map(|id| {
            let binder = alias.plan.binder(id);
            TypeParam {
                presentation: Default::default(),
                name: binder.name.clone(),
                span: binder.span,
                kind: Some(Box::new(binder.kind.clone())),
            }
        })
        .collect::<Vec<_>>();
    let body = facade.boundary_type(&body_id).expect("row type");
    let ty = boundary_type(
        body,
        &body_id,
        &binders,
        Some(&owner),
        shapes,
        facade,
        &BTreeMap::new(),
        false,
    )?;
    let canonical = boundary_type(
        body,
        &body_id,
        &binders,
        Some(&owner),
        shapes,
        facade,
        &BTreeMap::new(),
        true,
    )?;
    Ok(RowType {
        name: names.row(row).to_owned(),
        selectors: alias
            .row_fields(prepared)
            .into_iter()
            .flatten()
            .map(|field| names.selector(row, field.key).to_owned())
            .collect(),
        host: uses_binder(&ty, "h"),
        monad: uses_binder(&ty, "m"),
        binders,
        canonical_type: canonical == ty,
        body: body.clone(),
    })
}

pub(super) fn render(
    row: &QualifiedTypeName,
    decl: RowType,
    facade: &HaskellFacadeCatalog,
    shapes: &HaskellShapes<'_>,
    public_module: &str,
    references: &BTreeMap<BoundaryId, String>,
    public_types: &public_types::PublicTypeNames,
) -> Result<OwnerRows, EmitError> {
    let body_id = super::super::facade::row_boundary(row);
    let owner = row.module_segments().join("/");
    let name = &decl.name;
    let ty = boundary_type(
        &decl.body,
        &body_id,
        &decl.binders,
        Some(&owner),
        shapes,
        facade,
        references,
        false,
    )?;
    let mut types = public_types.in_module(public_module);
    let ty = types.render(&ty, false);
    let mut body = format!(
        "type {name}{} = {ty}\n",
        types.render(&decl.parameters(shapes.standard_names()), false)
    );
    if decl.selectors.is_empty() {
        return Ok(OwnerRows {
            exports: vec![format!("type {name}")],
            imports: types.imports,
            body,
        });
    }
    let occurrence = facade
        .structural_occurrence(
            &body_id,
            crate::backends::boundary_facade::FacadeKind::Product,
        )
        .expect("a source-owned row has an exact structural product");
    let slots = occurrence
        .slots()
        .iter()
        .map(|s| s.ty())
        .collect::<Vec<_>>();
    let selectors = &decl.selectors;
    let shape = rank_n_pattern_shape(&slots, &decl.binders, Some(&owner), shapes, false)?;
    if let Some(mut shape) = shape {
        for slot in &mut shape.slots {
            *slot = types.render(slot, false);
        }
        if !shape.binders.is_empty() {
            types.require(&shapes.standard_names().data_kind);
        }
        types.require(&shapes.standard_names().prelude);
        let (pattern, _) = render_rank_n_product_pattern(
            &PatternId::Product(body_id),
            name,
            selectors,
            &shape,
            shapes.structural_names(),
            shapes.standard_names(),
        );
        body.push_str(&pattern);
    } else {
        body.push_str(&format!(
            "pattern {name} {{ {} }} = {}\n",
            selectors.join(", "),
            nested_product_pattern(selectors)
        ));
    }
    body.push_str(&format!("{{-# COMPLETE {public_module}.{name} #-}}\n"));
    let mut exports = vec![format!("type {name}"), format!("pattern {name}")];
    exports.extend(decl.selectors);
    Ok(OwnerRows {
        exports,
        imports: types.imports,
        body,
    })
}

#[allow(clippy::too_many_arguments)]
pub(in crate::backends::haskell) fn boundary_type(
    ty: &Type<Routed>,
    boundary: &BoundaryId,
    scope: &[TypeParam],
    module: Option<&str>,
    shapes: &HaskellShapes<'_>,
    facade: &HaskellFacadeCatalog,
    names: &BTreeMap<BoundaryId, String>,
    canonical: bool,
) -> Result<String, EmitError> {
    render_type(
        ty,
        boundary,
        scope,
        module,
        shapes,
        facade,
        names,
        canonical,
        &BTreeMap::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_type(
    ty: &Type<Routed>,
    boundary: &BoundaryId,
    scope: &[TypeParam],
    module: Option<&str>,
    shapes: &HaskellShapes<'_>,
    facade: &HaskellFacadeCatalog,
    names: &BTreeMap<BoundaryId, String>,
    canonical: bool,
    arguments: &BTreeMap<&str, &str>,
) -> Result<String, EmitError> {
    if let Some(name) = names.get(boundary)
        && matches!(ty, Type::Product { .. } | Type::Sum { .. })
    {
        return Ok(name.clone());
    }
    let render = |ty, step| {
        render_type(
            ty,
            &boundary.nested(step),
            scope,
            module,
            shapes,
            facade,
            names,
            canonical,
            arguments,
        )
    };
    let rendered = match ty {
        Type::Product { .. } | Type::Sum { .. } => {
            let sum = matches!(ty, Type::Sum { .. });
            let kind = if sum {
                crate::backends::boundary_facade::FacadeKind::Sum
            } else {
                crate::backends::boundary_facade::FacadeKind::Product
            };
            let occurrence = facade
                .structural_occurrence(boundary, kind)
                .expect("a rendered compound retains its checked field partition");
            let fields = occurrence
                .slots()
                .iter()
                .map(|field| {
                    render_type(
                        field.ty(),
                        field.boundary(),
                        scope,
                        module,
                        shapes,
                        facade,
                        names,
                        canonical,
                        arguments,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            if sum {
                raw_sum_type(&fields, shapes.standard_names())
            } else {
                raw_product_type(&fields)
            }
        }
        Type::Function {
            param,
            ret,
            abi_arity,
            ..
        } => {
            let slots = Type::right_spine_take(param, *abi_arity)
                .into_iter()
                .enumerate()
                .map(|(i, ty)| render(ty, BoundaryStep::CallbackArg(i as u32)))
                .collect::<Result<Vec<_>, _>>()?;
            let mut parameters = if canonical {
                vec![raw_product_type(&slots)]
            } else {
                super::super::facade::source_parameters(
                    facade
                        .function_layout(boundary)
                        .expect("checked callable has a boundary parameter partition"),
                    &slots,
                )
            };
            if let Some(named) = names.get(&boundary.nested(BoundaryStep::CallbackDomain)) {
                parameters = vec![named.clone()];
            }
            parameters.push(format!(
                "m {}",
                ty_arg_paren(&render(ret, BoundaryStep::CallbackRet)?)
            ));
            format!(
                "({})",
                parameters
                    .iter()
                    .enumerate()
                    .map(|(i, p)| if i + 1 == parameters.len() {
                        p.clone()
                    } else {
                        fn_arg_paren(p)
                    })
                    .collect::<Vec<_>>()
                    .join(" -> ")
            )
        }
        Type::Forall { param, body, .. } => {
            let nested = super::super::skin::extend_type_scope(scope, param);
            let mut outer = arguments.clone();
            outer.remove(param.name.as_str());
            let body = render_type(
                body, boundary, &nested, module, shapes, facade, names, canonical, &outer,
            )?;
            format!(
                "forall {}. m {}",
                super::super::skin::kinded_haskell_binder(param, shapes.standard_names()),
                ty_arg_paren(&body)
            )
        }
        Type::Path {
            segments,
            args,
            meta,
        } => {
            let scoped = matches!(segments.as_slice(), [name] if scope.iter().any(|p| p.name == name.as_str()));
            let mut head = if scoped && let Some(argument) = arguments.get(segments[0].as_str()) {
                (*argument).to_owned()
            } else if !scoped && let Some(binding) = shapes.host_types().resolve(ty, module) {
                format!("{} h", binding.assoc_name)
            } else {
                let head = Type::Path {
                    segments: segments.clone(),
                    args: Vec::new(),
                    meta: meta.clone(),
                };
                shapes.opaque_argument_haskell_type_in(&head, scope, module)
            };
            for (i, arg) in args.iter().enumerate() {
                let arg = render_type(
                    arg,
                    &boundary.nested(BoundaryStep::App(i as u32)),
                    scope,
                    module,
                    shapes,
                    facade,
                    names,
                    true,
                    arguments,
                )?;
                if i == 0 && scoped && arguments.contains_key(segments[0].as_str()) {
                    head = ty_arg_paren(&head);
                }
                head.push(' ');
                head.push_str(&ty_arg_paren(&arg));
            }
            head
        }
        _ => shapes.opaque_argument_haskell_type_in(ty, scope, module),
    };
    Ok(rendered)
}

pub(super) fn has_owner_pattern(
    occurrence: &HaskellStructuralOccurrence,
    boundary: &BoundaryId,
    scope: &[TypeParam],
    module: Option<&str>,
    shapes: &HaskellShapes<'_>,
) -> Result<bool, EmitError> {
    if !boundary
        .tail
        .iter()
        .any(|s| matches!(s, BoundaryStep::App(_)))
    {
        return Ok(true);
    }
    let slots = occurrence
        .slots()
        .iter()
        .map(|slot| slot.ty())
        .collect::<Vec<_>>();
    let direct = rank_n_pattern_shape(&slots, scope, module, shapes, false)?;
    let Some(direct) = direct else {
        return Ok(true);
    };
    let canonical = rank_n_pattern_shape(&slots, scope, module, shapes, true)?
        .expect("polymorphic slots present");
    Ok(canonical.slots == direct.slots)
}

pub(super) fn applications(
    package: &Package<Routed>,
    package_name: &str,
    names: &HaskellNames,
    facade: &HaskellFacadeCatalog,
    shapes: &HaskellShapes<'_>,
    types: &BTreeMap<QualifiedTypeName, RowType>,
    prepared: &PreparedBoundaryCallableSites,
) -> Result<BTreeMap<BoundaryId, String>, EmitError> {
    Applications {
        package,
        package_name,
        names,
        aliases: facade,
        shapes,
        types,
        prepared,
    }
    .references(facade, false)
}

struct Applications<'a, 'p> {
    package: &'p Package<Routed>,
    package_name: &'a str,
    names: &'a HaskellNames,
    aliases: &'a HaskellFacadeCatalog,
    shapes: &'a HaskellShapes<'p>,
    types: &'a BTreeMap<QualifiedTypeName, RowType>,
    prepared: &'a PreparedBoundaryCallableSites,
}

impl Applications<'_, '_> {
    fn references(
        &self,
        facade: &HaskellFacadeCatalog,
        opaque: bool,
    ) -> Result<BTreeMap<BoundaryId, String>, EmitError> {
        let Self {
            package,
            package_name,
            names,
            shapes,
            types,
            prepared,
            ..
        } = *self;
        let mut references = BTreeMap::new();
        for (boundary, use_) in &facade.row_uses {
            let Some(ty) = facade.boundary_type(boundary) else {
                continue;
            };
            let Some(row) = types.get(&use_.name) else {
                continue;
            };
            if row.binders.len() != use_.arguments.len() {
                continue;
            }
            let owner = use_.name.module_segments().join("/");
            let scope = &use_.scope;

            let actual_module = match &boundary.owner {
                super::super::naming::BoundaryOwner::Env(item)
                | super::super::naming::BoundaryOwner::Exp(ItemId::Item(item))
                | super::super::naming::BoundaryOwner::Alias(item) => {
                    item.module.segments().join("/")
                }
                super::super::naming::BoundaryOwner::Exp(ItemId::NewtypeMember {
                    module, ..
                }) => module.segments().join("/"),
            };
            let canonical = opaque
                || boundary
                    .tail
                    .iter()
                    .any(|step| matches!(step, BoundaryStep::App(_)));
            if canonical && !row.canonical_type {
                continue;
            }
            let mut arguments = Vec::new();
            let mut presented_arguments = Vec::new();
            for (index, arg) in use_.arguments.iter().enumerate() {
                let argument = crate::backends::boundary_facade::prepare_canonical_alias_argument(
                    package,
                    scope,
                    arg,
                    prepared,
                    |name| types.contains_key(name),
                )
                .map_err(|error| EmitError::unsupported(error.to_string()))?;
                let root = boundary.nested(BoundaryStep::App(index as u32));
                let local = HaskellFacadeCatalog::alias_argument(&argument, &root, shapes);
                let ty = local.boundary_type(&root).expect("checked alias argument");
                let raw = boundary_type(
                    ty,
                    &root,
                    scope,
                    Some(&actual_module),
                    shapes,
                    &local,
                    &BTreeMap::new(),
                    true,
                )?;
                let presented = if local.row_uses.is_empty() {
                    raw.clone()
                } else {
                    let nested = self.references(&local, true)?;
                    boundary_type(
                        ty,
                        &root,
                        scope,
                        Some(&actual_module),
                        shapes,
                        &local,
                        &nested,
                        true,
                    )?
                };
                arguments.push(raw);
                presented_arguments.push(presented);
            }
            let mut reference = format!(
                "{}.{}",
                names.owner_module("export", package_name, &owner),
                row.name
            );
            if row.host {
                reference.push_str(" h")
            }
            if row.monad {
                reference.push_str(" m")
            }
            for argument in &presented_arguments {
                reference.push(' ');
                reference.push_str(&ty_arg_paren(argument));
            }
            if let super::super::naming::BoundaryOwner::Alias(item) = &boundary.owner {
                let owner = QualifiedTypeName::new(item.module.segments().to_vec(), &item.item)
                    .expect("checked alias owner");
                let enclosing = &types[&owner];
                if (!enclosing.host && uses_binder(&reference, "h"))
                    || (!enclosing.monad && uses_binder(&reference, "m"))
                {
                    continue;
                }
            }
            // A generic parameter may be instantiated with a callback whose direct
            // and opaque domains differ. Only substitute the source synonym when its
            // expansion equals the type already selected for this exact position.
            let substitutions = row
                .binders
                .iter()
                .zip(&arguments)
                .map(|(p, arg)| (p.name.as_str(), arg.as_str()))
                .collect();
            let expanded = render_type(
                &row.body,
                &super::super::facade::row_boundary(&use_.name),
                &row.binders,
                Some(&owner),
                shapes,
                self.aliases,
                &BTreeMap::new(),
                false,
                &substitutions,
            )?;
            let actual = boundary_type(
                ty,
                boundary,
                scope,
                Some(&actual_module),
                shapes,
                facade,
                &BTreeMap::new(),
                canonical,
            )?;
            if expanded == actual {
                references.insert(boundary.clone(), reference);
            }
        }
        Ok(references)
    }
}
