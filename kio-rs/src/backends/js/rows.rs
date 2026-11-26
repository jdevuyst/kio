//! Host views of canonical structural product values.

use crate::backends::boundary_facade::{
    BoundaryRowField, PreparedBoundaryAlias, PreparedBoundaryCallableSites, QualifiedTypeName,
    SemanticKey,
};
use crate::backends::public_names::host_name_core;
use std::collections::BTreeMap;
use std::fmt::Write;

pub(crate) struct RowView<'a> {
    pub(crate) name: &'a QualifiedTypeName,
    pub(crate) alias: &'a PreparedBoundaryAlias,
    pub(crate) fields: Vec<BoundaryRowField<'a>>,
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

pub(super) fn render<'a>(
    fields: impl ExactSizeIterator<Item = (&'a SemanticKey, Option<&'a str>, Option<&'a str>)>,
) -> String {
    let count = fields.len();
    assert!(count >= 2, "a row adapter renders a structural product");
    let mut construct = String::from("{ fromFields(fields) { ");
    let mut project = String::from("fields(value) { let tail = value; ");
    let mut properties = String::new();
    for (index, (key, constructor, projector)) in fields.enumerate() {
        let name = field_name(key);
        let input = format!("fields[\"{name}\"]");
        let input = constructor.map_or(input.clone(), |constructor| {
            format!("{constructor}({input})")
        });
        write!(construct, "const field{index} = {input}; ").unwrap();

        let leaf = if index + 1 == count {
            "tail"
        } else {
            "tail._0"
        };
        let output = projector.map_or_else(
            || leaf.to_owned(),
            |projector| format!("{projector}({leaf})"),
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
