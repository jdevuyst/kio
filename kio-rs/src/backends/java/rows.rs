//! Named and positional views of canonical Java products.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::{
    BoundaryCallableHeadStage, BoundaryFacadeSiteId, BoundaryFacadeSupportOrigin, EmitError,
    FacadeBinderId, JAVA_INSTANCE_REFERENCE_SLOT_LIMIT, JavaNominalDeclaration, JavaNominalTree,
    JavaShapes, NominalKind, PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
    ValueUse, host_name_core, java_generic_declaration, nominal_member_value_stage,
    render_java_value_use,
};
use crate::backends::boundary_facade::{BoundaryRowField, PreparedBoundaryAlias};
use crate::backends::public_names::{PublicNameClaim, allocate_public_name_epoch};

// Separate expressions bound javac's inference over deep generic products.
fn assemble(
    construction: &mut String,
    product: &str,
    mut values: Vec<String>,
    indent: &str,
) -> String {
    let mut tail = values.pop().expect("a product has construction inputs");
    for (index, left) in values.into_iter().enumerate().rev() {
        let local = format!("tail${index}");
        writeln!(
            construction,
            "{indent}var {local} = new Shapes.{product}<>({left}, {tail});"
        )
        .unwrap();
        tail = local;
    }
    tail
}

pub(super) fn render_tuple_views(
    out: &mut String,
    product: &str,
    widths: &BTreeMap<usize, BoundaryFacadeSupportOrigin>,
) -> Result<(), EmitError> {
    let mut factories = BTreeMap::<usize, BoundaryFacadeSupportOrigin>::new();
    for (&width, &origin) in widths.range(3..) {
        // All static factories whose prefix fills the descriptor share
        // the same erased signature. Its final type can be any product tail.
        let input_count = width.min(JAVA_INSTANCE_REFERENCE_SLOT_LIMIT + 1);
        factories
            .entry(input_count)
            .and_modify(|previous| *previous = previous.join(origin))
            .or_insert(origin);
        render_tuple_view(out, product, width, origin)?;
    }
    for (width, origin) in factories {
        let types = (1..=width).map(|i| format!("T{i}")).collect::<Vec<_>>();
        let generic = java_generic_declaration(&types);
        let result = super::java_binary_product_type(&types, product)?;
        let fields = (1..=width).map(|i| format!("item{i}")).collect::<Vec<_>>();
        let params = types
            .iter()
            .zip(&fields)
            .map(|(ty, name)| format!("{ty} {name}"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push('\n');
        if origin.removed_at_version().is_none() {
            let tail = if width == JAVA_INSTANCE_REFERENCE_SLOT_LIMIT + 1 {
                "For more fields, group field 255 and all later fields into one product as the final argument."
            } else {
                "The final value may itself be a product."
            };
            writeln!(
                out,
                "    /** Build a product from {width} values in order. {tail} */"
            )
            .unwrap();
        }
        super::push_java_deprecation(out, origin, "    ");
        writeln!(out, "    public static {generic} {result} of({params}) {{").unwrap();
        let value = assemble(out, product, fields, "      ");
        writeln!(out, "      return {value};\n    }}").unwrap();
    }
    Ok(())
}

fn render_tuple_view(
    out: &mut String,
    product: &str,
    width: usize,
    origin: BoundaryFacadeSupportOrigin,
) -> Result<(), EmitError> {
    let types = (1..=width).map(|i| format!("T{i}")).collect::<Vec<_>>();
    let generic = java_generic_declaration(&types);
    let input = super::java_binary_product_type(&types, product)?;
    let view = format!("Tuple{width}");
    // The record constructor also needs a JVM slot for its receiver.
    let grouped = width > JAVA_INSTANCE_REFERENCE_SLOT_LIMIT;
    let prefix = if grouped {
        JAVA_INSTANCE_REFERENCE_SLOT_LIMIT - 1
    } else {
        width - 1
    };
    let mut components = (1..=prefix)
        .map(|i| format!("T{i} item{i}"))
        .collect::<Vec<_>>();
    if grouped {
        let rest = super::java_binary_product_type(&types[prefix..], product)?;
        components.push(format!("{rest} rest"));
    } else {
        components.push(format!("T{width} item{width}"));
    }
    out.push('\n');
    if origin.removed_at_version().is_none() {
        writeln!(
            out,
            "    /** Read {width} fields in order, starting with {{@code item1()}}. */"
        )
        .unwrap();
    }
    super::push_java_deprecation(out, origin, "    ");
    writeln!(
        out,
        "    public record {view}{generic}({}) {{",
        components.join(", ")
    )
    .unwrap();
    if grouped {
        let mut tail = "rest".to_owned();
        for index in prefix + 1..=width {
            let left = if index == width { "" } else { ".left()" };
            writeln!(
                out,
                "      public T{index} item{index}() {{ return {tail}{left}; }}"
            )
            .unwrap();
            tail.push_str(".right()");
        }
    }
    out.push_str("    }\n\n");
    if origin.removed_at_version().is_none() {
        writeln!(out, "    /** Unpack {width} fields. Any remaining product stays together in the last field. */").unwrap();
    }
    super::push_java_deprecation(out, origin, "    ");
    writeln!(
        out,
        "    public static {generic} {view}{generic} asTuple{width}({input} product) {{"
    )
    .unwrap();
    let mut values = Vec::new();
    let mut tail = "product".to_owned();
    for index in 1..=prefix {
        values.push(format!("{tail}.left()"));
        writeln!(out, "      var rest{index} = {tail}.right();").unwrap();
        tail = format!("rest{index}");
    }
    values.push(tail);
    writeln!(
        out,
        "      return new {view}<>({});\n    }}",
        values.join(", ")
    )
    .unwrap();
    Ok(())
}

pub(super) struct Row<'a> {
    pub(super) name: &'a QualifiedTypeName,
    pub(super) alias: &'a PreparedBoundaryAlias,
    fields: Vec<BoundaryRowField<'a>>,
}

pub(super) fn prepare<'a>(
    aliases: &'a BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
    prepared: &PreparedBoundaryCallableSites,
) -> Vec<Row<'a>> {
    aliases
        .iter()
        .filter_map(|(name, alias)| {
            Some(Row {
                name,
                alias,
                fields: alias.row_fields_with_existentials(prepared)?,
            })
        })
        .collect()
}

pub(super) fn render(
    tree: &mut JavaNominalTree,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    rows: &[Row<'_>],
) -> Result<(), EmitError> {
    for row in rows {
        let alias = row.alias;
        let path = shapes.names.path(row.name, NominalKind::Row);
        let leaf = path.last().expect("a row has an allocated Java class");
        let product = shapes.names.support("Product");
        let binders = alias
            .binders()
            .enumerate()
            .map(|(index, binder)| (binder, format!("KioRowType_{index}")))
            .collect::<BTreeMap<_, _>>();
        let mut parameters = shapes.live_root_type_parameters().to_vec();
        parameters.extend(binders.values().cloned());
        let generic = java_generic_declaration(&parameters);
        let carrier = render_java_value_use(
            &alias.values,
            Some(&alias.nominals),
            alias.values.root(),
            &binders,
            shapes,
        )?;
        let mut body = format!(
            "private final {carrier} product;\npublic {leaf}({carrier} product) {{ this.product = product; }}\n"
        );
        let mut construction_parameters = parameters;
        let mut inputs = Vec::new();
        let mut construction = String::new();
        let mut values = Vec::new();
        let names = field_names(&row.fields);
        let mut tail = "product".to_owned();
        let value_limit = JAVA_INSTANCE_REFERENCE_SLOT_LIMIT + 1;
        let takes_input = row
            .fields
            .iter()
            .map(|field| {
                field.constructor.as_ref().is_none_or(|id| {
                    let site = prepared
                        .site(id)
                        .expect("a row constructor is an admitted member");
                    let values = site.plan().value_plan();
                    let (domain, _) = nominal_member_value_stage(values);
                    !matches!(values.use_at(domain), ValueUse::Unit)
                })
            })
            .collect::<Vec<_>>();
        // A static factory has one more reference slot than an instance method.
        // Keep the over-limit suffix in the canonical binary carrier.
        let mut consuming = takes_input.iter().enumerate().filter(|(_, takes)| **takes);
        let last_native = consuming.nth(value_limit - 1);
        let wide = consuming.next().is_some();
        let direct = if wide {
            last_native
                .expect("a wide factory fills the native prefix")
                .0
        } else {
            row.fields.len()
        };
        let mut suffix = alias.values.root();
        for (index, (field, name)) in row.fields.iter().zip(&names).enumerate() {
            let exact = || {
                render_java_value_use(
                    &alias.values,
                    Some(&alias.nominals),
                    field.value,
                    &binders,
                    shapes,
                )
            };
            if index < direct {
                let (input_type, input_value) = if let Some(site) = &field.constructor {
                    let (ty, converted) = member(
                        prepared,
                        shapes,
                        alias,
                        field,
                        &binders,
                        site,
                        if takes_input[index] { name } else { "" },
                        |ordinal| {
                            let name = format!("KioField{index}Type_{ordinal}");
                            construction_parameters.push(name.clone());
                            name
                        },
                        true,
                    )?;
                    let exact = exact()?;
                    let wrapped = format!("wrapped${index}");
                    writeln!(construction, "  {exact} {wrapped} = {converted};").unwrap();
                    (ty, wrapped)
                } else {
                    (exact()?, name.clone())
                };
                if takes_input[index] {
                    inputs.push(format!("{input_type} {name}"));
                }
                values.push(input_value);
                if let ValueUse::Product { right, .. } = alias.values.use_at(suffix) {
                    suffix = *right;
                }
            }

            let access = if index + 1 == row.fields.len() {
                tail.clone()
            } else {
                format!("{tail}.left()")
            };
            let (ty, access) = if let Some(site) = &field.projector {
                member(
                    prepared,
                    shapes,
                    alias,
                    field,
                    &binders,
                    site,
                    &access,
                    |_| unreachable!("a projector has no unbound head witness"),
                    false,
                )?
            } else {
                (exact()?, access)
            };
            writeln!(body, "public {ty} {name}() {{ return {access}; }}").unwrap();
            tail.push_str(".right()");
        }
        if wide {
            let grouped = render_java_value_use(
                &alias.values,
                Some(&alias.nominals),
                suffix,
                &binders,
                shapes,
            )?;
            let mut rest = "rest".to_owned();
            while names[..direct].contains(&rest) {
                rest.push('_');
            }
            inputs.push(format!("{grouped} {rest}"));
            values.push(rest);
        }
        let tail_value = assemble(&mut construction, product, values, "  ");
        let arguments = inputs.join(", ");
        let construction_generic = java_generic_declaration(&construction_parameters);
        let generic_space = if construction_generic.is_empty() {
            ""
        } else {
            " "
        };
        writeln!(
            body,
            "public static {construction_generic}{generic_space}{carrier} of({arguments}) {{\n{construction}  return {tail_value};\n}}"
        )
        .unwrap();
        tree.insert(
            path,
            JavaNominalDeclaration {
                identity: (row.name.clone(), NominalKind::Row),
                docs: String::new(),
                header: format!("public static final class {leaf}{generic}"),
                body,
            },
            BoundaryFacadeSupportOrigin::Live,
        )?;
    }
    Ok(())
}

fn field_names(fields: &[BoundaryRowField<'_>]) -> Vec<String> {
    let reserved = super::OBJECT_NULLARY_METHODS
        .into_iter()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    let claims = fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let mut preferred = match field.key {
                SemanticKey::Bare { name } => host_name_core(name),
                SemanticKey::Qualified {
                    module_segments,
                    name,
                } => {
                    let owner = module_segments.join("_");
                    host_name_core(&format!("{owner}_{name}"))
                }
                SemanticKey::Positional { index } => format!("_{index}"),
            };
            if let Some(first) = preferred
                .as_bytes()
                .iter()
                .position(u8::is_ascii_alphabetic)
            {
                preferred[first..=first].make_ascii_lowercase();
            }
            let forbidden_keys = super::member_exclusions(&preferred, false);
            let id = format!("{index:020}");
            (
                id.clone(),
                PublicNameClaim {
                    id,
                    scope: String::new(),
                    preferred,
                    is_module: false,
                    is_source: !matches!(field.key, SemanticKey::Positional { .. }),
                    forbidden_keys,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut allocated = BTreeMap::new();
    allocate_public_name_epoch(
        &claims,
        &mut allocated,
        &reserved,
        &str::to_owned,
        |claim, index| Some(format!("{}{}", claim.preferred, "_".repeat(index + 1))),
    );
    allocated.into_values().collect()
}

#[allow(clippy::too_many_arguments)]
fn member(
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    alias: &PreparedBoundaryAlias,
    field: &BoundaryRowField<'_>,
    binders: &BTreeMap<FacadeBinderId, String>,
    id: &BoundaryFacadeSiteId,
    expression: &str,
    mut fresh_witness: impl FnMut(usize) -> String,
    construct: bool,
) -> Result<(String, String), EmitError> {
    let site = prepared
        .site(id)
        .expect("a public row field names an admitted member");
    let nominal = field.nominal.expect("a field member has a nominal owner");
    let entry = site.plan().entry();
    let arguments = match alias.values.use_at(field.value) {
        ValueUse::Apply { args, .. } => args.as_slice(),
        _ => &[],
    };
    let actuals = arguments
        .iter()
        .map(|arg| {
            render_java_value_use(&alias.values, Some(&alias.nominals), *arg, binders, shapes)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let formal = entry
        .head_stages
        .iter()
        .filter_map(|stage| match stage {
            BoundaryCallableHeadStage::Type { id, .. } => Some(*id),
            _ => None,
        })
        .enumerate()
        .map(|(index, binder)| {
            let ty = actuals
                .get(index)
                .cloned()
                .unwrap_or_else(|| fresh_witness(index - actuals.len()));
            (binder, ty)
        })
        .collect::<BTreeMap<_, _>>();
    let values = site.plan().value_plan();
    let payload = if construct {
        nominal_member_value_stage(values).0
    } else {
        values.source(entry.returned)
    };
    let ty = render_java_value_use(values, Some(site.nominals()), payload, &formal, shapes)?;
    let owner = format!(
        "Shapes.{}",
        shapes.names.path(nominal, NominalKind::Newtype).join(".")
    );
    let expression = if arguments.is_empty() {
        if construct {
            let diamond = if shapes.live_root_type_parameters().is_empty() {
                ""
            } else {
                "<>"
            };
            format!("new {owner}{diamond}({expression})")
        } else {
            format!("{expression}.value()")
        }
    } else if construct {
        format!("{owner}.of({expression})")
    } else {
        format!("{owner}.value({expression})")
    };
    Ok((ty, expression))
}
