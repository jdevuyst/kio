//! Classfile-safe Java type paths allocated in their generated lexical scopes.

use std::collections::{BTreeMap, BTreeSet};

use crate::backends::boundary_facade::{
    BoundaryFacadeSiteId, BoundaryFacadeSiteOwner, BoundaryHostBindingOrigin,
    CallableExecutionStage, PreparedBoundaryCallableSites, QualifiedTypeName,
};
use crate::backends::public_names::{PublicNameClaim, PublicNameDelta, allocate_public_name_epoch};
use crate::backends::public_names::{allocate_public_names, host_name_core};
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

/// Only methods crossing the JVM limit introduce a named argument type.
/// The owner survives additions of other methods with the same layout.
#[derive(Default, PartialEq)]
pub(super) struct ArgumentClasses(BTreeMap<String, (String, String)>);

pub(super) fn requires_argument_class(stages: &[CallableExecutionStage]) -> bool {
    stages
        .iter()
        .map(|stage| match stage {
            CallableExecutionStage::Value(layout) => layout.public_parameter_count(),
            CallableExecutionStage::Type { .. } => 0,
        })
        .sum::<usize>()
        > super::skin::JAVA_INSTANCE_REFERENCE_SLOT_LIMIT
}

fn argument_key(site: &BoundaryFacadeSiteId) -> String {
    let (side, name) = match site.owner() {
        BoundaryFacadeSiteOwner::ExportedFunction { name } => ("export", name),
        BoundaryFacadeSiteOwner::HostFunction { name } => ("host", name),
        _ => unreachable!("constructor and projector calls have at most one source parameter"),
    };
    format!(
        "arguments:{side}:{}:{name}",
        site.module_segments().join("/")
    )
}

impl ArgumentClasses {
    pub(super) fn observe(
        &mut self,
        site: &BoundaryFacadeSiteId,
        stages: &[CallableExecutionStage],
    ) -> Option<String> {
        if !requires_argument_class(stages) {
            return None;
        }
        let (BoundaryFacadeSiteOwner::HostFunction { name }
        | BoundaryFacadeSiteOwner::ExportedFunction { name }) = site.owner()
        else {
            unreachable!("only named methods can exceed the parameter limit");
        };
        let preferred = format!("{}Arguments", class_spelling(name));
        let module = class_spelling(site.module_segments().last().expect("nonempty source path"));
        let key = argument_key(site);
        self.0.insert(key.clone(), (preferred, module));
        Some(key)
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
        let mut arguments = ArgumentClasses::default();
        for site in prepared.sites() {
            arguments.observe(site.site(), site.presentation().head_stages());
        }
        Self::from_inventory_with_support(
            hosts
                .chain(newtypes)
                .chain(rows.map(|name| (name, NominalKind::Row)))
                .collect(),
            &previous,
            callbacks,
            &arguments,
        )
    }

    #[cfg(test)]
    pub(super) fn from_inventory(
        nominals: BTreeSet<(QualifiedTypeName, NominalKind)>,
        previous: &BTreeMap<(String, String), String>,
    ) -> Self {
        Self::from_inventory_with_support(nominals, previous, false, &ArgumentClasses::default())
    }

    pub(super) fn from_inventory_with_support(
        nominals: BTreeSet<(QualifiedTypeName, NominalKind)>,
        previous: &BTreeMap<(String, String), String>,
        callbacks: bool,
        arguments: &ArgumentClasses,
    ) -> Self {
        let mut omitted = BTreeSet::new();
        loop {
            let (plan, claimed) =
                Self::place_inventory(&nominals, previous, &omitted, callbacks, arguments);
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
        arguments: &ArgumentClasses,
    ) -> (Self, Vec<Vec<String>>) {
        let mut support_names = BTreeMap::new();
        for name in CANONICAL_TYPES
            .into_iter()
            .chain(callbacks.then_some("Callbacks"))
        {
            support_names.insert(
                name.to_string(),
                (
                    name.to_string(),
                    NATIVE_ASCII_COMPONENT_MAX - "Shapes$.class".len(),
                ),
            );
        }
        for (key, (stem, _)) in &arguments.0 {
            let budget = NATIVE_ASCII_COMPONENT_MAX - "Shapes$$Builder.class".len();
            let name = if stem.len() <= budget {
                stem.clone()
            } else {
                format!("Arguments{}", fnv1a_64_hex(key))
            };
            support_names.insert(key.clone(), (name, budget));
        }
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

                let preferred = class_spelling(&component);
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
                let storage = matches!(kind, NominalKind::Host { storage: true });
                let helper = storage.then(|| storage_component(&allocated_parent, None));
                let extra = helper.as_ref().map_or(0, |name| name.len() + 1);
                let budget = NATIVE_ASCII_COMPONENT_MAX.saturating_sub(overhead + extra);
                // Reserve enclosing names in the allocator. Escaping them here
                // would take a literal sibling's preferred spelling.
                let mut preferred = host_name_core(name.name());
                if preferred.len() > budget || !java_type_identifier_ok(&preferred) {
                    let mut path = allocated_parent.clone();
                    path.push(preferred);
                    let mut path = place_nominal(&name, kind, path);
                    if path.len() != allocated_parent.len() + 1 {
                        paths.insert((name, kind), path);
                        continue;
                    }
                    preferred = path.pop().expect("nominal leaf");
                }
                let id = kind.claim_id("type", name.name());
                let mut claim = shape_claim(&id, &owner, preferred, false);
                if let Some(helper) = helper {
                    let alternate = storage_component(&allocated_parent, Some(&helper));
                    if overhead + helper.len() + 1 + alternate.len() > NATIVE_ASCII_COMPONENT_MAX {
                        claim.forbidden_keys.insert(helper.to_ascii_lowercase());
                    }
                }
                active.insert(id.clone(), claim);
                budgets.insert(id.clone(), budget);
                nominal_ids.push(((name, kind), id));
            }
            if owner.is_empty() {
                for (key, (preferred, budget)) in &support_names {
                    let id = format!("support:{key}");
                    let mut claim = shape_claim(&id, &owner, preferred.clone(), false);
                    claim.is_source = false;
                    active.insert(id.clone(), claim);
                    budgets.insert(id, *budget);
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
                    if let Some((stem, module)) = claim
                        .id
                        .strip_prefix("support:")
                        .and_then(|key| arguments.0.get(key))
                    {
                        let limit = budgets[&claim.id];
                        if module.len() + stem.len() <= limit {
                            let qualified = format!("{module}{stem}");
                            return if index == 0 {
                                Some(qualified)
                            } else {
                                class_name_fallback(&qualified, index - 1, limit)
                            };
                        }
                    }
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
                for support in support_names.keys() {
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

    pub(super) fn arguments(&self, site: &BoundaryFacadeSiteId) -> &str {
        self.support(&argument_key(site))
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

// History selection compares the legal spelling each owner would
// receive alone, including the first fallback for a reserved name.
#[cfg(any(test, feature = "cli"))]
pub(super) fn module_spelling(enclosing: &[String], component: &str) -> String {
    avoid_enclosing_name(enclosing, class_spelling(component))
}

fn class_spelling(component: &str) -> String {
    let mut holder = host_name_core(component);
    if let Some(first) = holder.as_bytes().iter().position(u8::is_ascii_alphabetic) {
        holder[first..=first].make_ascii_uppercase();
    }
    holder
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

#[cfg(any(test, feature = "cli"))]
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

pub(super) const CLASS_SCOPE: &str = "java-namespace:";

pub(super) fn namespace_claim(owner: &str, module: &str) -> PublicNameClaim {
    let scope = format!("{CLASS_SCOPE}{owner}");
    PublicNameClaim {
        id: if owner.is_empty() {
            format!("{scope}{module}")
        } else {
            format!("{scope}/{module}")
        },
        scope,
        preferred: class_spelling(module),
        is_module: true,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

#[derive(Debug)]
pub(super) struct NamespaceClass {
    path: Vec<String>,
    pub(super) detached: bool,
}

impl NamespaceClass {
    pub(super) fn name(&self) -> &str {
        self.path.last().expect("namespace class path")
    }

    pub(super) fn reference(&self, parameters: &[String]) -> String {
        if self.detached || parameters.iter().any(|p| p == self.name()) {
            self.path.join(".")
        } else {
            self.name().to_owned()
        }
    }

    fn place(handle: &str, parent: &[String], leaf: String, identity: &str) -> Self {
        let mut path = parent.to_vec();
        path.push(leaf);
        let detached = !native_ascii_component_fits(&format!("{}.class", path.join("$")));
        if detached {
            // The JVM encodes all enclosing classes in the same filename.
            path = vec![
                handle.to_owned(),
                format!("Module{}", fnv1a_64_hex(identity)),
            ];
        }
        Self { path, detached }
    }

    fn register(&self, files: &mut BTreeSet<String>) -> Result<(), String> {
        let file = format!("{}.class", self.path.join("$"));
        if !native_ascii_component_fits(&file) {
            return Err(format!(
                "Java classfile {file} exceeds the filename component limit of {NATIVE_ASCII_COMPONENT_MAX} bytes"
            ));
        }
        if !files.insert(file.to_ascii_lowercase()) {
            return Err(format!(
                "distinct Java facade identities collide at classfile {file}"
            ));
        }
        Ok(())
    }
}

/// Replay sibling names in the Java type namespace. Each parent sorts
/// before its children, so a class can reserve its actual enclosing names.
pub(super) fn namespace_classes(
    handle: &str,
    claims: impl Iterator<Item = PublicNameClaim>,
    history: &[PublicNameDelta],
) -> Result<BTreeMap<String, NamespaceClass>, String> {
    let mut groups = BTreeMap::<String, Vec<PublicNameClaim>>::new();
    for claim in claims {
        groups.entry(claim.scope.clone()).or_default().push(claim);
    }
    let mut changes = BTreeMap::<&str, BTreeMap<u32, PublicNameDelta>>::new();
    for delta in history {
        let empty = || PublicNameDelta {
            generation: delta.generation,
            added: Vec::new(),
            removed: Vec::new(),
        };
        for claim in delta
            .added
            .iter()
            .filter(|c| c.scope.starts_with(CLASS_SCOPE))
        {
            changes
                .entry(&claim.scope)
                .or_default()
                .entry(delta.generation)
                .or_insert_with(empty)
                .added
                .push(claim.clone());
        }
        for id in delta
            .removed
            .iter()
            .filter(|id| id.starts_with(CLASS_SCOPE))
        {
            let scope = id.rsplit_once('/').map_or(CLASS_SCOPE, |(owner, _)| owner);
            changes
                .entry(scope)
                .or_default()
                .entry(delta.generation)
                .or_insert_with(empty)
                .removed
                .push(id.clone());
        }
    }
    let mut files = BTreeSet::new();
    let mut classes = BTreeMap::<String, NamespaceClass>::new();
    for (scope, siblings) in groups {
        let parent = if scope == CLASS_SCOPE {
            vec![handle.to_owned()]
        } else {
            classes[&scope].path.clone()
        };
        let reserved = parent
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .chain([
                "_".to_owned(),
                "shapes".to_owned(),
                "kioruntime".to_owned(),
                format!("{handle}Host").to_ascii_lowercase(),
            ])
            .collect();
        let deltas = changes
            .remove(scope.as_str())
            .unwrap_or_default()
            .into_values()
            .collect::<Vec<_>>();
        let mut names = allocate_public_names(
            &siblings,
            &deltas,
            &BTreeMap::from([(scope, reserved)]),
            |s| s.trim_end_matches('_').to_ascii_lowercase(),
            str::to_ascii_lowercase,
            |s, n| Some(format!("{s}{}", "_".repeat(n + 1))),
        )?;
        for claim in siblings {
            let name = names.remove(&claim.id).expect("allocated namespace");
            let class = NamespaceClass::place(handle, &parent, name, &claim.id);
            class.register(&mut files)?;
            classes.insert(claim.id, class);
        }
    }
    Ok(classes)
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
        let claims = ["foo_bar", "foobar"]
            .into_iter()
            .map(|m| namespace_claim("", m));
        let classes = namespace_classes("Package", claims, &[]).unwrap();
        assert_eq!(classes["java-namespace:foo_bar"].name(), "FooBar");
        assert_eq!(classes["java-namespace:foobar"].name(), "Foobar_");
        assert_eq!(
            nominal_name(&name("api", "Kiomodule_types"), NominalKind::Newtype),
            "Api.KiomoduleTypes"
        );
    }

    #[test]
    fn argument_names_share_the_root_and_leave_room_for_the_builder() {
        let module = (name("select_arguments", "Choice"), NominalKind::Newtype);
        let make = |entries: &[(&str, String)]| {
            ArgumentClasses(
                entries
                    .iter()
                    .map(|(owner, stem)| {
                        (
                            format!("arguments:export:{owner}:select"),
                            (stem.clone(), class_spelling(owner)),
                        )
                    })
                    .collect(),
            )
        };
        let short = "SelectArguments".to_owned();
        let old = make(&[("z", short.clone())]);
        let limit = NATIVE_ASCII_COMPONENT_MAX - "Shapes$$Builder.class".len();
        let all = make(&[
            ("z", short.clone()),
            ("alpha", short.clone()),
            ("beta", short),
            ("fit", "X".repeat(limit)),
            ("long", "Y".repeat(limit + 1)),
        ]);
        let allocate = |nominals, prior: &JavaNominalNames, arguments: &ArgumentClasses| {
            JavaNominalNames::from_inventory_with_support(
                nominals,
                &prior.allocations(),
                false,
                arguments,
            )
        };
        let initial = allocate(BTreeSet::new(), &JavaNominalNames::default(), &old);
        let replayed = allocate(BTreeSet::from([module.clone()]), &initial, &all);
        assert_eq!(
            replayed.support("arguments:export:z:select"),
            "SelectArguments"
        );
        assert_eq!(replayed.paths[&module][0], "SelectArguments_");
        for owner in ["alpha", "beta"] {
            assert_eq!(
                replayed.support(&format!("arguments:export:{owner}:select")),
                format!("{}SelectArguments", class_spelling(owner))
            );
        }
        assert_eq!(
            replayed.support("arguments:export:fit:select"),
            "X".repeat(limit)
        );
        let bounded = replayed.support("arguments:export:long:select");
        assert!(
            bounded.starts_with("Arguments")
                && native_ascii_component_fits(&format!("Shapes${bounded}$Builder.class"))
        );
        let early = allocate(
            BTreeSet::from([module.clone()]),
            &JavaNominalNames::default(),
            &ArgumentClasses::default(),
        );
        let later = allocate(BTreeSet::from([module.clone()]), &early, &old);
        assert_eq!(later.paths[&module][0], "SelectArguments");
        assert_eq!(
            later.support("arguments:export:z:select"),
            "ZSelectArguments"
        );
    }

    #[test]
    fn reserve_literal_siblings_before_escaping_enclosing_names() {
        let item = |module, leaf| (name(module, leaf), NominalKind::Newtype);
        let a = item("shapes", "First");
        let b = item("shapes_", "Second");
        let c = item("api", "Shapes");
        let d = item("api", "Shapes_");
        let all = BTreeSet::from([a.clone(), b.clone(), c.clone(), d.clone()]);
        let plan = JavaNominalNames::from_inventory(all.clone(), &BTreeMap::new());
        let spelling = |plan: &JavaNominalNames, key| plan.paths[&key].join(".");
        assert_eq!(spelling(&plan, b.clone()), "Shapes_.Second");
        assert_eq!(spelling(&plan, a.clone()), "Shapes__.First");
        assert_eq!(spelling(&plan, d.clone()), "Api.Shapes_");
        assert_eq!(spelling(&plan, c.clone()), "Api.Shapes__");

        let sealed = JavaNominalNames::from_inventory(
            BTreeSet::from([a.clone(), c.clone()]),
            &BTreeMap::new(),
        );
        let literals = JavaNominalNames::from_inventory(
            BTreeSet::from([b.clone(), d.clone()]),
            &BTreeMap::new(),
        );
        let preserved = JavaNominalNames::from_inventory(all.clone(), &literals.allocations());
        assert_eq!(preserved.paths, plan.paths);
        let replayed = JavaNominalNames::from_inventory(all, &sealed.allocations());
        assert_eq!(spelling(&replayed, a), "Shapes_.First");
        assert_eq!(spelling(&replayed, b), "Shapes__.Second");
        assert_eq!(spelling(&replayed, c), "Api.Shapes_");
        assert_eq!(spelling(&replayed, d), "Api.Shapes__");
    }

    #[test]
    fn literal_namespace_siblings_precede_support_name_escapes() {
        let claim = |name: &str| namespace_claim("", name);
        let claims = ["shapes", "shapes_", "app", "app_"].map(claim);
        let check = |history: &[PublicNameDelta], direct: &str, escaped: &str| {
            for order in [claims.to_vec(), claims.iter().rev().cloned().collect()] {
                let classes = namespace_classes("App", order.into_iter(), history).unwrap();
                for (source, preferred) in [("shapes", "Shapes"), ("app", "App")] {
                    let class =
                        |suffix: &str| classes[&format!("java-namespace:{source}{suffix}")].name();
                    assert_eq!(class("_"), format!("{preferred}{direct}"));
                    assert_eq!(class(""), format!("{preferred}{escaped}"));
                }
            }
        };
        let seal = |sources: [&str; 2]| PublicNameDelta {
            generation: 1,
            added: sources.map(claim).to_vec(),
            removed: Vec::new(),
        };
        check(&[], "_", "__");
        check(&[seal(["shapes_", "app_"])], "_", "__");
        check(&[seal(["shapes", "app"])], "__", "_");
    }

    #[test]
    fn complete_components_select_fallback_only_when_needed() {
        let root = ["Package".to_owned()];
        let at = NamespaceClass::place("Package", &root, "A".repeat(241), "at");
        assert_eq!(format!("Package${}.class", at.name()).len(), 255);
        assert!(!at.detached);
        let over = NamespaceClass::place("Package", &root, "A".repeat(242), "over");
        assert!(over.detached);
        assert!(over.reference(&[]).starts_with("Package.Module"));
        let mut files = BTreeSet::new();
        over.register(&mut files).unwrap();
        let collision =
            NamespaceClass::place("Package", &root, over.name().to_lowercase(), "other");
        assert!(collision.register(&mut files).is_err());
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
