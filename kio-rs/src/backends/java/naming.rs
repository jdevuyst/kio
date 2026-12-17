//! Classfile-safe Java type paths allocated in their generated lexical scopes.

use std::collections::{BTreeMap, BTreeSet};

use crate::backends::boundary_facade::{
    BoundaryHostBindingOrigin, PreparedBoundaryCallableSites, QualifiedTypeName,
};
use crate::backends::public_names::{FacadeSelector, encode_source_identity, host_name_core};
use crate::backends::public_names::{PublicNameClaim, PublicNameDelta, allocate_public_name_epoch};
use crate::backends::skin::{
    NATIVE_ASCII_COMPONENT_MAX, fnv1a_64_hex, native_ascii_component_fits,
};

/// Instance methods inherited from Object that take no arguments.
/// Provider accessors and row projections always have this arity.
pub(super) const OBJECT_NULLARY_METHODS: [&str; 8] = [
    "clone",
    "finalize",
    "getClass",
    "hashCode",
    "notify",
    "notifyAll",
    "toString",
    "wait",
];

/// The facade emits reference parameters, so neither primitive overload
/// of wait can conflict. Only equals can conflict at nonzero arity.
pub(super) fn conflicts_with_object(name: &str, erased_to_object: &[bool]) -> bool {
    match erased_to_object {
        [] => OBJECT_NULLARY_METHODS.contains(&name),
        [true] => name == "equals",
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum NominalKind {
    Host { storage: bool },
    Newtype,
    Row,
}

pub(super) fn shadows_support_package(name: &str) -> bool {
    // Qualified support references use this root in type and expression positions.
    matches!(name, "java")
}

impl NominalKind {
    pub(super) fn claim_id(self, location: &str, leaf: &str) -> String {
        format!("{location}:{leaf}/{}", self.name())
    }

    fn name(self) -> &'static str {
        match self {
            Self::Host { .. } => "Host",
            Self::Newtype => "Newtype",
            Self::Row => "Row",
        }
    }
}

#[derive(Default)]
pub(super) struct JavaNominalNames {
    paths: BTreeMap<(QualifiedTypeName, NominalKind), Vec<String>>,
    canonical: BTreeMap<String, String>,
}

impl JavaNominalNames {
    pub(super) fn new(
        prepared: &PreparedBoundaryCallableSites,
        history: &[PublicNameDelta],
        rows: impl Iterator<Item = QualifiedTypeName>,
        callbacks: bool,
    ) -> Self {
        let hosts = prepared.host_bindings().filter_map(|binding| {
            let storage = !binding.type_params().is_empty();
            (storage || matches!(binding.origin(), BoundaryHostBindingOrigin::Retained { .. }))
                .then(|| (binding.name().clone(), NominalKind::Host { storage }))
        });
        let newtypes = prepared
            .public_newtypes()
            .chain(prepared.retained_public_newtypes())
            .map(|entry| (entry.name().clone(), NominalKind::Newtype));
        let previous = history
            .iter()
            .flat_map(|delta| &delta.added)
            .filter(|claim| claim.scope.starts_with("java-shapes:"))
            .map(|claim| {
                (
                    (claim.scope.clone(), claim.id.clone()),
                    claim.preferred.clone(),
                )
            })
            .collect();
        Self::from_inventory_with_callbacks(
            hosts
                .chain(newtypes)
                .chain(rows.map(|name| (name, NominalKind::Row)))
                .collect(),
            &previous,
            callbacks,
        )
    }

    #[cfg(test)]
    pub(super) fn from_inventory(
        nominals: BTreeSet<(QualifiedTypeName, NominalKind)>,
        previous: &BTreeMap<(String, String), String>,
    ) -> Self {
        Self::from_inventory_with_callbacks(nominals, previous, false)
    }

    pub(super) fn from_inventory_with_callbacks(
        nominals: BTreeSet<(QualifiedTypeName, NominalKind)>,
        previous: &BTreeMap<(String, String), String>,
        callbacks: bool,
    ) -> Self {
        let mut omitted = BTreeSet::new();
        loop {
            let (plan, claimed) = Self::place_inventory(&nominals, previous, &omitted, callbacks);
            if claimed.is_empty() {
                return plan;
            }
            let mut used = BTreeSet::new();
            for ((name, _), path) in &plan.paths {
                if path.len() > 1 {
                    for depth in 1..=name.module_segments().len() {
                        used.insert(name.module_segments()[..depth].to_vec());
                    }
                }
            }
            // Retry only when an unused holder had an actual competitor. Returning its
            // spelling can keep another declaration within its native filename limit.
            let Some(unused) = claimed.into_iter().find(|owner| !used.contains(owner)) else {
                return plan;
            };
            omitted.insert(unused);
        }
    }

    fn place_inventory(
        nominals: &BTreeSet<(QualifiedTypeName, NominalKind)>,
        previous: &BTreeMap<(String, String), String>,
        omitted: &BTreeSet<Vec<String>>,
        callbacks: bool,
    ) -> (Self, Vec<Vec<String>>) {
        let mut contested_holders = Vec::new();
        let mut children = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
        let mut leaves = BTreeMap::<Vec<String>, Vec<(QualifiedTypeName, NominalKind)>>::new();
        for (name, kind) in nominals {
            if previous.contains_key(&(
                format!("java-shapes:{}", name.module_segments().join("/")),
                kind.claim_id("flat", name.name()),
            )) {
                continue;
            }
            let modules = name.module_segments();
            for (depth, component) in modules.iter().enumerate() {
                children
                    .entry(modules[..depth].to_vec())
                    .or_default()
                    .insert(component.clone());
            }
            leaves
                .entry(modules.to_vec())
                .or_default()
                .push((name.clone(), *kind));
        }
        let mut paths = BTreeMap::new();
        let mut canonical = BTreeMap::new();
        let mut pending = vec![(Vec::<String>::new(), Vec::<String>::new())];
        while let Some((owner, allocated_parent)) = pending.pop() {
            let mut active = BTreeMap::new();
            let mut budgets = BTreeMap::new();
            let mut module_ids = Vec::new();
            let mut nominal_ids = Vec::new();
            let overhead = "Shapes$.class".len()
                + allocated_parent
                    .iter()
                    .map(|part| part.len() + 1)
                    .sum::<usize>();
            for component in children.remove(&owner).into_iter().flatten() {
                let mut source_path = owner.clone();
                source_path.push(component.clone());
                if omitted.contains(&source_path) {
                    continue;
                }

                let preferred = module_spelling(&allocated_parent, &component);
                let id = format!("module:{component}");
                let limit = NATIVE_ASCII_COMPONENT_MAX.saturating_sub(overhead);
                if preferred.len() > limit {
                    // The complete owner cannot fit, so its descendants use their root placement.
                    continue;
                }
                active.insert(id.clone(), shape_claim(&id, &owner, preferred, true));
                budgets.insert(id.clone(), limit);
                module_ids.push((component, id));
            }
            for (name, kind) in leaves.remove(&owner).into_iter().flatten() {
                let mut path = allocated_parent.clone();
                path.push(avoid_enclosing_name(&path, host_name_core(name.name())));
                let path = place_nominal(&name, kind, path);
                if path.len() != allocated_parent.len() + 1 {
                    paths.insert((name, kind), path);
                    continue;
                }
                let preferred = path.last().unwrap().clone();
                let storage = matches!(kind, NominalKind::Host { storage: true });
                let helper = storage.then(|| storage_component(&allocated_parent, None));
                let extra = helper.as_ref().map_or(0, |name| name.len() + 1);
                let id = kind.claim_id("type", name.name());
                let mut claim = shape_claim(&id, &owner, preferred, false);
                if let Some(helper) = helper {
                    let alternate = storage_component(&allocated_parent, Some(&helper));
                    if overhead + helper.len() + 1 + alternate.len() > NATIVE_ASCII_COMPONENT_MAX {
                        claim.forbidden_keys.insert(helper.to_ascii_lowercase());
                    }
                }
                active.insert(id.clone(), claim);
                budgets.insert(
                    id.clone(),
                    NATIVE_ASCII_COMPONENT_MAX.saturating_sub(overhead + extra),
                );
                nominal_ids.push(((name, kind), id));
            }
            if owner.is_empty() {
                for support in CANONICAL_TYPES
                    .into_iter()
                    .chain(callbacks.then_some("Callbacks"))
                {
                    let id = format!("support:{support}");
                    let mut claim = shape_claim(&id, &owner, support.to_string(), false);
                    claim.is_source = false;
                    active.insert(id.clone(), claim);
                    budgets.insert(id, NATIVE_ASCII_COMPONENT_MAX - overhead);
                }
            }
            let reserved: BTreeSet<String> = allocated_parent
                .iter()
                .map(|v| v.to_ascii_lowercase())
                .chain(["shapes".to_owned(), "_".to_owned()])
                .collect();
            let scope = format!("java-shapes:{}", owner.join("/"));
            let mut names = active
                .keys()
                .filter_map(|id| {
                    previous
                        .get(&(scope.clone(), id.clone()))
                        .filter(|name| {
                            name.len() <= budgets[id]
                                && !reserved.contains(&name.to_ascii_lowercase())
                        })
                        .map(|name| (id.clone(), name.clone()))
                })
                .collect();
            allocate_public_name_epoch(
                &active,
                &mut names,
                &reserved,
                &|name| name.to_ascii_lowercase(),
                |claim, index| {
                    // A generated holder must leave its nested classfiles nameable.
                    // Number additional clashes without extending its lexical depth.
                    if claim.id == "support:Callbacks" && index > 0 {
                        Some(format!("Callbacks_{}", index + 1))
                    } else {
                        class_name_fallback(&claim.preferred, index, budgets[&claim.id])
                    }
                },
            );
            let displaced = active
                .iter()
                .any(|(id, claim)| names.get(id) != Some(&claim.preferred));
            if displaced {
                for (component, _) in &module_ids {
                    let mut child = owner.clone();
                    child.push(component.clone());
                    contested_holders.push(child);
                }
            }
            if owner.is_empty() {
                for support in CANONICAL_TYPES
                    .into_iter()
                    .chain(callbacks.then_some("Callbacks"))
                {
                    let allocated = names
                        .remove(&format!("support:{support}"))
                        .expect("short Java support name has room at root");
                    canonical.insert(support.to_string(), allocated);
                }
            }
            for (component, id) in module_ids {
                if let Some(allocated) = names.remove(&id) {
                    let mut child = owner.clone();
                    child.push(component);
                    let mut physical = allocated_parent.clone();
                    physical.push(allocated);
                    pending.push((child, physical));
                }
            }
            for (name, id) in nominal_ids {
                if let Some(allocated) = names.remove(&id) {
                    let mut path = allocated_parent.clone();
                    path.push(allocated);
                    paths.insert(name, path);
                }
            }
        }
        for (name, kind) in nominals {
            paths
                .entry((name.clone(), *kind))
                .or_insert_with(|| root_nominal(name, *kind));
        }
        (Self { paths, canonical }, contested_holders)
    }

    #[cfg(any(test, feature = "cli"))]
    pub(super) fn allocations(&self) -> BTreeMap<(String, String), String> {
        let mut result = BTreeMap::new();
        for ((name, kind), path) in &self.paths {
            if path.len() != name.module_segments().len() + 1 {
                result.insert(
                    (
                        format!("java-shapes:{}", name.module_segments().join("/")),
                        kind.claim_id("flat", name.name()),
                    ),
                    path[0].clone(),
                );
                continue;
            }
            let mut owner = String::from("java-shapes:");
            for (segment, allocated) in name.module_segments().iter().zip(path) {
                result.insert(
                    (owner.clone(), format!("module:{segment}")),
                    allocated.clone(),
                );
                if !owner.ends_with(':') {
                    owner.push('/');
                }
                owner.push_str(segment);
            }
            result.insert(
                (owner, kind.claim_id("type", name.name())),
                path.last().unwrap().clone(),
            );
        }
        for (id, allocated) in &self.canonical {
            result.insert(
                ("java-shapes:".to_owned(), format!("support:{id}")),
                allocated.clone(),
            );
        }
        result
    }

    pub(super) fn support(&self, name: &str) -> &str {
        &self.canonical[name]
    }

    pub(super) fn runtime_shadowed(&self) -> bool {
        self.paths
            .values()
            .any(|path| path.first().is_some_and(|name| name == "KioRuntime"))
    }

    pub(super) fn path(&self, name: &QualifiedTypeName, kind: NominalKind) -> &[String] {
        &self.paths[&(name.clone(), kind)]
    }
}

pub(super) const CANONICAL_TYPES: [&str; 7] =
    ["Unit", "Product", "Sum", "Left", "Right", "Fn1", "Apply1"];

fn shape_claim(id: &str, owner: &[String], preferred: String, is_module: bool) -> PublicNameClaim {
    PublicNameClaim {
        id: id.to_owned(),
        scope: owner.join("/"),
        preferred,
        is_module,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

pub(super) fn module_spelling(enclosing: &[String], component: &str) -> String {
    let mut holder = host_name_core(component);
    if let Some(first) = holder.as_bytes().iter().position(u8::is_ascii_alphabetic) {
        holder[first..=first].make_ascii_uppercase();
    }
    avoid_enclosing_name(enclosing, holder)
}

#[cfg(any(test, feature = "cli"))]
pub(super) fn nominal_path(name: &QualifiedTypeName, kind: NominalKind) -> Vec<String> {
    let mut path = Vec::new();
    for component in name.module_segments() {
        path.push(module_spelling(&path, component));
    }
    path.push(avoid_enclosing_name(&path, host_name_core(name.name())));
    place_nominal(name, kind, path)
}

/// Select the physical declaration path using the allocated holder and leaf spellings.
fn place_nominal(
    name: &QualifiedTypeName,
    kind: NominalKind,
    mut path: Vec<String>,
) -> Vec<String> {
    let (leaf, holders) = path.split_last().expect("a nominal path has a type leaf");
    let with_storage = matches!(kind, NominalKind::Host { storage: true });
    let helper = with_storage.then(|| storage_component(holders, None));
    let storage_len = helper.as_ref().map_or(0, |name| name.len() + 1);
    let prefix_len =
        "Shapes$.class".len() + holders.iter().map(|part| part.len() + 1).sum::<usize>();
    let leaf_budget = NATIVE_ASCII_COMPONENT_MAX.saturating_sub(prefix_len + storage_len);
    let legal = |candidate: &str| {
        let storage_fits = helper.as_ref().is_none_or(|helper| {
            !candidate.eq_ignore_ascii_case(helper)
                || prefix_len
                    + candidate.len()
                    + 1
                    + storage_component(holders, Some(candidate)).len()
                    <= NATIVE_ASCII_COMPONENT_MAX
        });
        storage_fits
            && java_type_identifier_ok(candidate)
            && !candidate.eq_ignore_ascii_case("Shapes")
            && !contains_folded(holders, candidate)
    };
    let longest = leaf.len().min(leaf_budget);
    if let Some(candidate) = (1..=longest)
        .rev()
        .map(|length| &leaf[..length])
        .find(|name| legal(name))
    {
        if candidate.len() != leaf.len() {
            *path.last_mut().unwrap() = candidate.to_owned();
        }
        return path;
    }
    if let Some(candidate) = (0..)
        .map_while(|index| class_name_fallback(leaf, index, leaf_budget))
        .find(|candidate| legal(candidate))
    {
        *path.last_mut().unwrap() = candidate;
        return path;
    }
    root_nominal(name, kind)
}

/// Preserve the readable suffix sequence before enumerating the remaining
/// case-folded ASCII identifiers in a physically crowded classfile scope.
pub(super) fn class_name_fallback(preferred: &str, index: usize, limit: usize) -> Option<String> {
    let count = index.checked_add(1)?;
    if let Some(name) = crate::backends::skin::bounded_stem_ordinal(preferred, limit, '_', count) {
        return Some(name);
    }
    const INITIAL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ_$";
    const REST: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_$";
    let decimal_counts = (0..limit.saturating_sub(2))
        .fold(1usize, |n, _| n.saturating_mul(10))
        .saturating_sub(1);
    let readable = decimal_counts.max(limit.saturating_sub(preferred.len()));
    let mut ordinal = index.checked_sub(readable)?;
    let mut suffixes = 1usize;
    for length in 1..=limit {
        let choices = INITIAL.len().saturating_mul(suffixes);
        if ordinal < choices {
            let mut name = vec![0; length];
            name[0] = INITIAL[ordinal / suffixes];
            for digit in name[1..].iter_mut().rev() {
                *digit = REST[ordinal % REST.len()];
                ordinal /= REST.len();
            }
            return Some(String::from_utf8(name).expect("ASCII identifier alphabet"));
        }
        ordinal -= choices;
        suffixes = suffixes.saturating_mul(REST.len());
    }
    None
}

fn java_type_identifier_ok(name: &str) -> bool {
    crate::backends::namespace::java_member_identifier_ok(name)
        && !matches!(name, "var" | "yield" | "record" | "sealed" | "permits")
}

fn root_nominal(name: &QualifiedTypeName, kind: NominalKind) -> Vec<String> {
    let identity = format!(
        "{}:{}/{}",
        kind.name(),
        name.module_segments().join("/"),
        name.name()
    );
    vec![format!(
        "KioNominal_{}_H{}",
        kind.name(),
        fnv1a_64_hex(&identity)
    )]
}

fn avoid_enclosing_name(path: &[String], mut name: String) -> String {
    while name.eq_ignore_ascii_case("Shapes") || contains_folded(path, &name) {
        name.push('_');
    }
    name
}

pub(super) fn storage_component(path: &[String], leaf: Option<&str>) -> String {
    let conflicts = |candidate: &str| {
        contains_folded(path, candidate)
            || leaf.is_some_and(|name| name.eq_ignore_ascii_case(candidate))
    };
    if !conflicts("Storage") {
        return "Storage".to_owned();
    }
    let mut helper = "KioStorage".to_owned();
    while conflicts(&helper) {
        helper.push('_');
    }
    helper
}

fn contains_folded(path: &[String], name: &str) -> bool {
    path.iter()
        .any(|component| component.eq_ignore_ascii_case(name))
}

pub(super) fn namespace_class_name(path: &[FacadeSelector], handle: &str) -> String {
    let identity = path
        .iter()
        .map(|module| format!("M_{}", encode_source_identity(module.source())))
        .collect::<Vec<_>>()
        .join("__");
    let readable = format!("Ns_{identity}");
    if native_ascii_component_fits(&format!("{handle}${readable}.class")) {
        readable
    } else {
        format!("Ns_H{}", fnv1a_64_hex(&readable))
    }
}

/// Check the complete classfile component emitted under `Shapes`.
pub(super) fn shapes_class_name_fits(name: &str, nested: Option<&str>) -> bool {
    let nested = nested.map_or(String::new(), |component| format!("${component}"));
    native_ascii_component_fits(&format!("Shapes${name}{nested}.class"))
}

#[cfg(test)]
pub(super) fn nominal_name(name: &QualifiedTypeName, kind: NominalKind) -> String {
    nominal_path(name, kind).join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(module: &str, leaf: &str) -> QualifiedTypeName {
        QualifiedTypeName::new(
            module.split('/').map(str::to_owned).collect(),
            leaf.to_owned(),
        )
        .unwrap()
    }

    #[test]
    fn nominal_paths_preserve_roles_and_ancestor_hygiene() {
        assert_eq!(
            nominal_name(&name("testapi/types", "Pick_first"), NominalKind::Newtype),
            "Testapi.Types.PickFirst"
        );
        assert_eq!(
            nominal_name(&name("api/api", "Api"), NominalKind::Newtype),
            "Api.Api_.Api__"
        );
        assert_eq!(
            nominal_name(&name("java/class", "Shapes"), NominalKind::Newtype),
            "Java.Class.Shapes_"
        );
        assert_eq!(
            storage_component(&["Api".into(), "Storage".into()], None),
            "KioStorage"
        );
        assert_eq!(
            storage_component(&["Api".into(), "Box".into()], None),
            "Storage"
        );
        assert_ne!(
            nominal_name(&name("api/foo", "Bar"), NominalKind::Newtype),
            nominal_name(&name("api", "Foo_bar"), NominalKind::Newtype)
        );
    }

    #[test]
    fn classfile_identities_preserve_roles_and_source_words_under_case_folding() {
        let sources = [
            ("api/types", "Token"),
            ("api", "Types"),
            ("api/foo_bar", "Token"),
            ("api/foobar", "Token"),
            ("api", "Foo_bar"),
            ("api", "Foobar"),
            ("api", "Kiomodule_types"),
            ("api", "Kiotype_shapes"),
            ("api", "Kionominal_host"),
        ];
        let allocated = JavaNominalNames::from_inventory(
            sources
                .iter()
                .map(|(module, leaf)| (name(module, leaf), NominalKind::Newtype))
                .collect(),
            &BTreeMap::new(),
        );
        let mut physical_keys = std::collections::BTreeSet::new();
        for (module, leaf) in sources {
            let path = allocated.path(&name(module, leaf), NominalKind::Newtype);
            let key = format!("Shapes${}.class", path.join("$")).to_ascii_lowercase();
            assert!(physical_keys.insert(key.clone()), "{module}.{leaf}: {key}");
        }
        for module in ["foo_bar", "foobar"] {
            let path = [FacadeSelector::Module(module.to_owned())];
            let key = format!("Package${}.class", namespace_class_name(&path, "Package"))
                .to_ascii_lowercase();
            assert!(physical_keys.insert(key));
        }
        assert_eq!(
            nominal_name(&name("api", "Kiomodule_types"), NominalKind::Newtype),
            "Api.KiomoduleTypes"
        );
    }

    #[test]
    fn complete_components_select_fallback_only_when_needed() {
        let at_limit = [FacadeSelector::Module("a".repeat(236))];
        let beyond = [FacadeSelector::Module("a".repeat(237))];
        let at = namespace_class_name(&at_limit, "Package");
        assert_eq!(format!("Package${at}.class").len(), 255);
        assert!(at.starts_with("Ns_M_"));
        let over = namespace_class_name(&beyond, "Package");
        assert!(over.starts_with("Ns_H"));
        assert!(native_ascii_component_fits(&format!(
            "Package${over}.class"
        )));
    }

    #[test]
    fn allocated_holder_suffix_shortens_only_its_long_descendant() {
        let holder = "Product".to_owned();
        let leaf = "X".repeat(234);
        let source = name("product", &leaf);
        let kind = NominalKind::Newtype;
        let preferred = vec![holder.clone(), leaf.clone()];
        assert_eq!(place_nominal(&source, kind, preferred.clone()), preferred);

        let displaced = format!("{holder}_");
        let shortened = place_nominal(&source, kind, vec![displaced.clone(), leaf]);
        assert_eq!(shortened, [displaced.clone(), "X".repeat(233)]);

        let short = vec![displaced, "Pair".to_owned()];
        assert_eq!(
            place_nominal(&name("product", "Pair"), kind, short.clone()),
            short
        );
    }

    #[test]
    fn only_materialized_holders_acquire_historical_names() {
        let deep = name(&format!("product/{}", ["a"; 24].join("/")), "Token");
        let mut inventory = BTreeSet::from([(deep.clone(), NominalKind::Newtype)]);
        let first = JavaNominalNames::from_inventory(inventory.clone(), &BTreeMap::new());
        assert_eq!(first.path(&deep, NominalKind::Newtype).len(), 1);
        assert_eq!(first.support("Product"), "Product");
        let pair = name("product", "Pair");
        inventory.insert((pair.clone(), NominalKind::Newtype));
        let final_plan = JavaNominalNames::from_inventory(inventory, &first.allocations());
        assert_eq!(
            final_plan.path(&pair, NominalKind::Newtype),
            ["Product_", "Pair"]
        );
        assert_eq!(
            final_plan.path(&deep, NominalKind::Newtype),
            first.path(&deep, NominalKind::Newtype)
        );
    }

    #[test]
    fn crowded_three_byte_scope_keeps_other_legal_identifiers() {
        let module = "a".repeat(238);
        let names = (0..12)
            .map(|n| (name(&module, &format!("Customer{n}")), NominalKind::Newtype))
            .collect();
        let assigned = JavaNominalNames::from_inventory(names, &BTreeMap::new());
        let mut unique = BTreeSet::new();
        for path in assigned.paths.values() {
            assert_eq!(path.len(), 2);
            assert!(path[1].len() <= 3 && unique.insert(path[1].to_ascii_lowercase()));
        }
    }

    #[test]
    fn nominal_storage_suffix_is_counted_only_when_emitted() {
        let source = name(&"a".repeat(231), "Box");
        let no_storage = nominal_path(&source, NominalKind::Host { storage: false });
        assert_eq!(no_storage.len(), 2);
        let with_storage = nominal_path(&source, NominalKind::Host { storage: true });
        assert_eq!(with_storage.len(), 2);
        assert_eq!(with_storage.last().unwrap(), "Bo");
        assert!(native_ascii_component_fits(&format!(
            "Shapes${}$Storage.class",
            with_storage.join("$")
        )));
        assert_ne!(with_storage, nominal_path(&source, NominalKind::Newtype));
    }
}
