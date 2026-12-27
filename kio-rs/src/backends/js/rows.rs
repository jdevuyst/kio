//! Host views of canonical structural product values.

use crate::backends::boundary_facade::{
    BoundaryFacadeSiteId, BoundaryFacadeSupportOrigin, BoundaryRowField, PreparedBoundaryAlias,
    PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
};
use crate::backends::public_names::host_name_core;
use std::collections::BTreeMap;
use std::fmt::Write;

pub(crate) struct RowView<'a> {
    pub(crate) name: &'a QualifiedTypeName,
    pub(crate) alias: &'a PreparedBoundaryAlias,
    pub(crate) fields: Vec<BoundaryRowField<'a>>,
}

impl RowView<'_> {
    pub(super) fn path(&self, names: &super::return_names::ReturnNames) -> Vec<String> {
        let owner = self.name.module_segments().join("/");
        let mut path = names.module_path(&owner);
        path.push(names.alias(&owner, self.name.name()).to_owned());
        path
    }
}

pub(crate) fn prepare<'a>(
    aliases: &'a BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
    sites: &PreparedBoundaryCallableSites,
) -> Vec<RowView<'a>> {
    aliases
        .iter()
        .filter_map(|(name, alias)| {
            let fields = alias.row_fields(sites)?;
            Some(RowView {
                name,
                alias,
                fields,
            })
        })
        .collect()
}

pub(crate) fn field_name(key: &SemanticKey) -> String {
    fn lower_first(source: &str) -> String {
        let mut name = host_name_core(source);
        if let Some((index, initial)) = name.char_indices().find(|(_, ch)| ch.is_ascii_alphabetic())
        {
            name.replace_range(index..index + 1, &initial.to_ascii_lowercase().to_string());
        }
        name
    }
    match key {
        SemanticKey::Bare { name } => lower_first(name),
        SemanticKey::Qualified {
            module_segments,
            name,
        } => {
            let module = module_segments
                .iter()
                .map(|part| host_name_core(part))
                .collect::<Vec<_>>()
                .join("/");
            format!("{module}.{}", lower_first(name))
        }
        SemanticKey::Positional { index } => format!("_{index}"),
    }
}

pub(super) fn render(
    row: &RowView<'_>,
    members: &BTreeMap<BoundaryFacadeSiteId, super::emit::ExportWrapper>,
) -> String {
    let count = row.fields.len();
    assert!(count >= 2, "a row adapter renders a structural product");
    let mut construct = String::from("{ fromFields(fields) { ");
    let mut project = String::from("fields(value) { let tail = value; ");
    let mut properties = String::new();
    for (index, field) in row.fields.iter().enumerate() {
        let name = field_name(field.key);
        let input = format!("fields[\"{name}\"]");
        let input = match field.constructor.as_ref().map(|id| &members[id]) {
            None => input,
            Some(member) if member.arity == 0 => format!("{}()", member.name),
            Some(member) => format!("{}({input})", member.name),
        };
        write!(construct, "const field{index} = {input}; ").unwrap();

        let leaf = if index + 1 == count {
            "tail"
        } else {
            "tail._0"
        };
        let output = field.projector.as_ref().map_or_else(
            || leaf.to_owned(),
            |id| format!("{}({leaf})", members[id].name),
        );
        write!(project, "const field{index} = {output}; ").unwrap();
        if index + 1 != count {
            project.push_str("tail = tail._1; ");
        }
        if index > 0 {
            properties.push_str(", ");
        }
        write!(properties, "[\"{name}\"]: field{index}").unwrap();
    }
    write!(construct, "let row = field{}; ", count - 1).unwrap();
    for index in (0..count - 1).rev() {
        write!(construct, "row = {{ _0: field{index}, _1: row }}; ").unwrap();
    }
    write!(
        construct,
        "return row; }}, {project}return {{ {properties} }}; }} }}"
    )
    .unwrap();
    construct
}

/// The runtime and declarations export the same width-specific functions.
/// Count steps from the declared product, never from a runtime value:
/// the last element may itself be a product or a host object with `_1`.
pub(crate) fn render_tuple_views(
    out: &mut String,
    widths: &BTreeMap<usize, BoundaryFacadeSupportOrigin>,
    declarations: bool,
) {
    for (&width, origin) in widths.range(3..) {
        let note = origin
            .removed_at_version()
            .map_or_else(String::new, |version| {
                format!("\n * @deprecated Retained for signatures removed at v({version}).")
            });
        let read = format!(
            "/** Read {width} components in order. The last component stays intact.{note}\n */"
        );
        let pack =
            format!("/** Build a product from exactly {width} components in order.{note}\n */");
        if declarations {
            let names = (0..width)
                .map(|i| format!("T{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let mut product = String::new();
            for i in 0..width - 1 {
                write!(product, "{{ _0: T{i}; _1: ").unwrap();
            }
            write!(product, "T{}{}", width - 1, " }".repeat(width - 1)).unwrap();
            writeln!(
                out,
                "{read}\nexport function asTuple{width}<{names}>(value: {product}): [{names}];"
            )
            .unwrap();
            writeln!(out, "{pack}\nexport function fromTuple{width}<{names}>(fields: readonly [{names}]): {product};").unwrap();
        } else {
            writeln!(
                out,
                r#"{read}
export function asTuple{width}(value) {{
  const fields = [];
  for (let i = 1; i < {width}; i++) {{
    fields.push(value._0);
    value = value._1;
  }}
  fields.push(value);
  return fields;
}}
{pack}
export function fromTuple{width}(fields) {{
  if (!Array.isArray(fields) || fields.length !== {width}) {{
    throw new TypeError("fromTuple{width} expects an array of {width} components");
  }}
  let value = fields[{last}];
  for (let i = {previous}; i >= 0; i--) value = {{ _0: fields[i], _1: value }};
  return value;
}}"#,
                last = width - 1,
                previous = width - 2
            )
            .unwrap();
        }
    }
}
