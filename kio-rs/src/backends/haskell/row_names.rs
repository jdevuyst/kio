//! Public type heads, record selectors and functions in their Haskell owner module.

use super::layout;
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteOwner, BoundaryNewtypeSurface, PreparedBoundaryAlias,
    PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
};
use crate::backends::public_names::{PublicNameClaim, PublicNameDelta, allocate_public_names};
use std::collections::{BTreeMap, BTreeSet};

fn value_claim(owner: &str, id: String, preferred: String, is_source: bool) -> PublicNameClaim {
    PublicNameClaim {
        id,
        scope: format!("owner-values:{owner}"),
        preferred,
        is_module: false,
        is_source,
        forbidden_keys: BTreeSet::new(),
    }
}

pub(super) fn function_claim(owner: &str, name: &str) -> PublicNameClaim {
    value_claim(
        owner,
        function_id(owner, name),
        layout::value_name(name),
        true,
    )
}

fn function_id(owner: &str, name: &str) -> String {
    format!("function:{owner}/{name}")
}

#[derive(Clone, Copy)]
pub(super) enum OwnerType {
    Nominal,
    Row,
}

pub(super) fn owner_name_family(preferred: &str) -> String {
    preferred.trim_end_matches('\'').to_owned()
}

fn type_id(owner: &str, source: &str, kind: OwnerType) -> String {
    let role = match kind {
        OwnerType::Nominal => "nominal",
        OwnerType::Row => "row",
    };
    format!("{role}:{owner}/{source}")
}

pub(super) fn type_claim(owner: &str, source: &str, kind: OwnerType) -> PublicNameClaim {
    PublicNameClaim {
        id: type_id(owner, source, kind),
        scope: format!("owner-types:{owner}"),
        preferred: layout::type_name(source, &[]),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

fn field_name(source: &str) -> String {
    let mut source = source.to_owned();
    let start = usize::from(source.starts_with('_'));
    source[start..start + 1].make_ascii_lowercase();
    layout::value_name(&source)
}

pub(super) fn selector_claim(owner: &str, row: &str, key: &SemanticKey) -> PublicNameClaim {
    let (field, preferred) = match key {
        SemanticKey::Bare { name } => (format!("bare:{name}"), field_name(name)),
        SemanticKey::Qualified {
            module_segments,
            name,
        } => {
            let mut parts = module_segments.iter();
            let mut preferred =
                layout::value_name(parts.next().expect("qualified key has an owner"));
            for part in parts {
                preferred.push_str(&layout::type_name(part, &[]));
            }
            preferred.push_str(&layout::type_name(name, &[]));
            (
                format!("qualified:{}/{name}", module_segments.join("/")),
                preferred,
            )
        }
        SemanticKey::Positional { index } => {
            (format!("position:{index}"), format!("item{}", index + 1))
        }
    };
    value_claim(
        owner,
        format!("field:{owner}/{row}:{field}"),
        preferred,
        false,
    )
}

pub(super) struct RowNames {
    items: BTreeMap<String, String>,
}

impl RowNames {
    pub(super) fn new(
        aliases: &BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
        sites: &PreparedBoundaryCallableSites,
        history: &[PublicNameDelta],
        has_carrier: impl Fn(&QualifiedTypeName) -> bool,
    ) -> Result<Self, String> {
        let mut claims = Vec::new();
        for site in sites.sites() {
            if let BoundaryFacadeSiteOwner::ExportedFunction { name } = site.site().owner() {
                claims.push(function_claim(
                    &site.site().module_segments().join("/"),
                    name,
                ));
            }
        }
        let carriers = sites
            .public_newtypes()
            .filter(|value| {
                *value.surface() != BoundaryNewtypeSurface::Unexposed && has_carrier(value.name())
            })
            .chain(sites.retained_public_newtypes());
        for value in carriers {
            let name = value.name();
            claims.push(type_claim(
                &name.module_segments().join("/"),
                name.name(),
                OwnerType::Nominal,
            ));
        }
        for (name, alias) in aliases {
            let fields = alias.row_fields(sites);
            let owner = name.module_segments().join("/");
            claims.push(type_claim(&owner, name.name(), OwnerType::Row));
            claims.extend(
                fields
                    .into_iter()
                    .flatten()
                    .map(|field| selector_claim(&owner, name.name(), field.key)),
            );
        }
        let items = allocate_public_names(
            &claims,
            history,
            &BTreeMap::new(),
            owner_name_family,
            str::to_owned,
            |name, index| Some(format!("{name}{}", "'".repeat(index + 1))),
        )?;
        Ok(Self { items })
    }

    pub(super) fn row(&self, name: &QualifiedTypeName) -> &str {
        &self.items[&type_id(
            &name.module_segments().join("/"),
            name.name(),
            OwnerType::Row,
        )]
    }

    pub(super) fn nominal(&self, owner: &str, source: &str) -> Option<&str> {
        self.items
            .get(&type_id(owner, source, OwnerType::Nominal))
            .map(String::as_str)
    }

    pub(super) fn selector(&self, row: &QualifiedTypeName, key: &SemanticKey) -> &str {
        &self.items[&selector_claim(&row.module_segments().join("/"), row.name(), key).id]
    }

    pub(super) fn function(&self, owner: &str, source: &str) -> &str {
        &self.items[&function_id(owner, source)]
    }
}
