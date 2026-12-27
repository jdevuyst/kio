//! Shared semantic identities for generated host-facing names.
//!
//! Backends render these identities using their host language's identifier
//! rules. Readable components retain source word boundaries through casing;
//! exact frames preserve affixes, paths, and semantic roles separately.

use std::collections::{BTreeMap, BTreeSet};

/// Source words for a host-supplied literal conversion, before target casing.
pub(crate) fn role_adapter_suffix(direction: super::skin::FfiDir) -> &'static str {
    match direction {
        super::skin::FfiDir::In => "to_kio",
        super::skin::FfiDir::Out => "from_kio",
    }
}

/// Allocate one fixed set of names in priority order. Each preferred spelling
/// gets a chance before a displaced name tries an owner prefix or suffix.
pub(crate) fn lexical_names<T>(
    entries: &[(T, String)],
    mut blocked: BTreeSet<String>,
    unavailable: impl Fn(&str) -> bool,
    owner: impl Fn(&T) -> Vec<String>,
) -> Vec<String> {
    let preferred = entries
        .iter()
        .map(|(_, leaf)| !unavailable(leaf) && blocked.insert(leaf.clone()))
        .collect::<Vec<_>>();
    entries
        .iter()
        .zip(preferred)
        .map(|((entry, leaf), available)| {
            if available {
                return leaf.clone();
            }
            let mut candidate = leaf.clone();
            for component in owner(entry).iter().rev() {
                candidate.insert_str(0, component);
                if !unavailable(&candidate) && blocked.insert(candidate.clone()) {
                    return candidate;
                }
            }
            loop {
                candidate.push('_');
                if !unavailable(&candidate) && blocked.insert(candidate.clone()) {
                    return candidate;
                }
            }
        })
        .collect()
}

/// A potential source or generated name in one actual target namespace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PublicNameClaim {
    pub id: String,
    pub scope: String,
    pub preferred: String,
    pub is_module: bool,
    /// Source priority for a new assignment. A parameter can gain or lose
    /// its source label without changing its slot or an existing allocation.
    pub is_source: bool,
    /// Native equivalence keys forbidden for this claim in this epoch.
    pub forbidden_keys: BTreeSet<String>,
}

/// A sealed generation's changes to actual claims and their native legality.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PublicNameDelta {
    pub generation: u32,
    pub added: Vec<PublicNameClaim>,
    pub removed: Vec<String>,
}

/// Group native name changes from independent parts of a facade by sealed
/// generation. Within a generation, preserve each input stream's ordering.
#[cfg(feature = "cli")]
pub(crate) fn group_name_deltas(
    deltas: impl IntoIterator<Item = PublicNameDelta>,
) -> BTreeMap<u32, PublicNameDelta> {
    let mut generations = BTreeMap::<u32, PublicNameDelta>::new();
    for delta in deltas {
        match generations.entry(delta.generation) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(delta);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().added.extend(delta.added);
                entry.get_mut().removed.extend(delta.removed);
            }
        }
    }
    generations
}

/// Accumulate actual claims at sealed boundaries, preserving unique-source
/// withdrawal/reintroduction episodes supplied by the target.
#[derive(Default)]
pub(crate) struct PublicNameHistory {
    previous: BTreeMap<String, PublicNameClaim>,
    deltas: Vec<PublicNameDelta>,
}

impl PublicNameHistory {
    pub(crate) fn record(
        &mut self,
        generation: u32,
        current: BTreeMap<String, PublicNameClaim>,
        renewed: &BTreeSet<String>,
    ) {
        let added = current
            .iter()
            .filter(|(id, claim)| renewed.contains(*id) || self.previous.get(*id) != Some(*claim))
            .map(|(_, claim)| claim.clone())
            .collect();
        let removed = self
            .previous
            .keys()
            .filter(|id| renewed.contains(*id) || !current.contains_key(*id))
            .cloned()
            .collect();
        self.previous = current;
        self.deltas.push(PublicNameDelta {
            generation,
            added,
            removed,
        });
    }

    pub(crate) fn finish(self) -> Vec<PublicNameDelta> {
        self.deltas
    }
}

/// Allocate surviving claims, replaying only families with a possible
/// preferred-name collision. A target's family must contain every preferred
/// name and fallback which can collide with another member of that family.
/// Targets provide their native equivalence and a legal, bounded-or-exhaustible
/// candidate sequence. Historic claims include names which were later removed.
pub(crate) fn allocate_public_names(
    current: &[PublicNameClaim],
    history: &[PublicNameDelta],
    reserved: &BTreeMap<String, BTreeSet<String>>,
    family: impl Fn(&str) -> String,
    key: impl Fn(&str) -> String,
    fallback: impl Fn(&str, usize) -> Option<String>,
) -> Result<BTreeMap<String, String>, String> {
    allocate_public_names_by_claim(
        current,
        history,
        reserved,
        family,
        key,
        |claim, index| fallback(&claim.preferred, index),
        |_, _| true,
    )
}

/// Allocate names which can be shared by declarations with disjoint native
/// applicability. The predicate compares the two declaration identities
/// and must stay fixed for surviving owners, including across label changes.
pub(crate) fn allocate_public_names_by_claim(
    current: &[PublicNameClaim],
    history: &[PublicNameDelta],
    reserved: &BTreeMap<String, BTreeSet<String>>,
    family: impl Fn(&str) -> String,
    key: impl Fn(&str) -> String,
    fallback: impl Fn(&PublicNameClaim, usize) -> Option<String>,
    overlaps: impl Fn(&PublicNameClaim, &PublicNameClaim) -> bool,
) -> Result<BTreeMap<String, String>, String> {
    type Group = (String, String);
    let mut candidates = BTreeMap::<Group, BTreeMap<String, PublicNameClaim>>::new();
    let mut groups_by_id = BTreeMap::<String, Group>::new();
    let mut constrained = BTreeSet::<Group>::new();
    let claims = history.iter().flat_map(|delta| &delta.added).chain(current);
    // A contextual helper can change its preferred spelling when a parameter
    // is renamed. Its recorded assignment can still compete in the old
    // family. Replay that native scope together, including after withdrawal.
    let mut unsplit = BTreeSet::new();
    if !history.is_empty() {
        let mut preferences = BTreeMap::new();
        for claim in claims.clone() {
            if preferences
                .insert(&claim.id, &claim.preferred)
                .is_some_and(|old| old != &claim.preferred)
            {
                unsplit.insert(&claim.scope);
            }
        }
    }
    for claim in claims {
        let replay_scope = unsplit.contains(&claim.scope);
        let group = (
            claim.scope.clone(),
            if replay_scope {
                String::new()
            } else {
                family(&claim.preferred)
            },
        );
        if groups_by_id
            .insert(claim.id.clone(), group.clone())
            .is_some_and(|old| old != group)
        {
            return Err(format!(
                "public name claim `{}` changed its scope",
                claim.id
            ));
        }
        if replay_scope || !claim.forbidden_keys.is_empty() {
            constrained.insert(group.clone());
        }
        let previous = candidates
            .entry(group)
            .or_default()
            .insert(claim.id.clone(), claim.clone());
        if previous.is_some_and(|previous| {
            previous.id != claim.id
                || previous.scope != claim.scope
                || previous.is_module != claim.is_module
        }) {
            return Err(format!(
                "public name claim `{}` changed its identity",
                claim.id
            ));
        }
    }
    let mut competing = constrained;
    for (group, claims) in &candidates {
        let mut seen = BTreeMap::<String, Vec<&PublicNameClaim>>::new();
        let reserved_keys = reserved.get(&group.0);
        if claims.values().any(|claim| {
            let candidate = key(&claim.preferred);
            if reserved_keys.is_some_and(|keys| keys.contains(&candidate)) {
                return true;
            }
            let earlier = seen.entry(candidate).or_default();
            if earlier.iter().any(|other| overlaps(claim, other)) {
                return true;
            }
            earlier.push(claim);
            false
        }) {
            competing.insert(group.clone());
        }
    }
    let current_groups = current
        .iter()
        .map(|claim| &groups_by_id[&claim.id])
        .collect::<BTreeSet<_>>();
    competing.retain(|group| current_groups.contains(group));
    let mut active = BTreeMap::<Group, BTreeMap<String, PublicNameClaim>>::new();
    let mut allocated = BTreeMap::<Group, BTreeMap<String, String>>::new();
    let mut previous_generation = None;
    for delta in history {
        if previous_generation.is_some_and(|previous| delta.generation <= previous) {
            return Err("public name history is not in generation order".to_owned());
        }
        previous_generation = Some(delta.generation);
        let mut touched = BTreeSet::new();
        for id in &delta.removed {
            if let Some(group) = groups_by_id
                .get(id)
                .filter(|group| competing.contains(*group))
            {
                active.entry(group.clone()).or_default().remove(id);
                if let Some(names) = allocated.get_mut(group) {
                    names.remove(id);
                }
                touched.insert(group.clone());
            }
        }
        for claim in &delta.added {
            let group = &groups_by_id[&claim.id];
            if competing.contains(group) {
                active
                    .entry(group.clone())
                    .or_default()
                    .insert(claim.id.clone(), claim.clone());
                touched.insert(group.clone());
            }
        }
        for group in touched {
            let reserved_keys = reserved.get(&group.0).cloned().unwrap_or_default();
            allocate_generation(
                &active[&group],
                allocated.entry(group.clone()).or_default(),
                &reserved_keys,
                &key,
                &fallback,
                &overlaps,
            )?;
        }
    }
    let mut final_active = BTreeMap::<Group, BTreeMap<String, PublicNameClaim>>::new();
    let mut result = BTreeMap::new();
    for claim in current {
        let group = &groups_by_id[&claim.id];
        if competing.contains(group) {
            if final_active
                .entry(group.clone())
                .or_default()
                .insert(claim.id.clone(), claim.clone())
                .is_some()
            {
                return Err(format!("duplicate live public name claim `{}`", claim.id));
            }
        } else if result
            .insert(claim.id.clone(), claim.preferred.clone())
            .is_some()
        {
            return Err(format!("duplicate live public name claim `{}`", claim.id));
        }
    }
    for (group, claims) in final_active {
        let reserved_keys = reserved.get(&group.0).cloned().unwrap_or_default();
        let names = allocated.entry(group).or_default();
        allocate_generation(&claims, names, &reserved_keys, &key, &fallback, &overlaps)?;
        result.extend(std::mem::take(names));
    }
    Ok(result)
}

fn allocate_generation(
    active: &BTreeMap<String, PublicNameClaim>,
    allocated: &mut BTreeMap<String, String>,
    reserved: &BTreeSet<String>,
    key: &impl Fn(&str) -> String,
    fallback: &impl Fn(&PublicNameClaim, usize) -> Option<String>,
    overlaps: &impl Fn(&PublicNameClaim, &PublicNameClaim) -> bool,
) -> Result<(), String> {
    let exhausted = allocate_public_name_epoch_overlapping(
        active, allocated, reserved, key, fallback, overlaps,
    );
    match exhausted.first() {
        Some(id) => Err(format!("no legal public name remains for `{id}`")),
        None => Ok(()),
    }
}

/// Assign names within a native scope, preserving surviving allocations.
/// Return identities whose native constraints exhausted their candidates.
pub(crate) fn allocate_public_name_epoch(
    active: &BTreeMap<String, PublicNameClaim>,
    allocated: &mut BTreeMap<String, String>,
    reserved: &BTreeSet<String>,
    key: &impl Fn(&str) -> String,
    fallback: impl Fn(&PublicNameClaim, usize) -> Option<String>,
) -> Vec<String> {
    allocate_public_name_epoch_overlapping(active, allocated, reserved, key, fallback, &|_, _| true)
}

fn allocate_public_name_epoch_overlapping<'a>(
    active: &'a BTreeMap<String, PublicNameClaim>,
    allocated: &mut BTreeMap<String, String>,
    reserved: &BTreeSet<String>,
    key: &impl Fn(&str) -> String,
    fallback: impl Fn(&PublicNameClaim, usize) -> Option<String>,
    overlaps: &impl Fn(&PublicNameClaim, &PublicNameClaim) -> bool,
) -> Vec<String> {
    allocated.retain(|id, name| {
        active
            .get(id)
            .is_some_and(|claim| !claim.forbidden_keys.contains(&key(name)))
    });
    let mut owners = BTreeMap::<String, Vec<&PublicNameClaim>>::new();
    for (id, spelling) in allocated.iter() {
        owners.entry(key(spelling)).or_default().push(&active[id]);
    }
    let mut reserve = |claim: &'a PublicNameClaim, spelling: &str| {
        let k = key(spelling);
        if reserved.contains(&k) || claim.forbidden_keys.contains(&k) {
            return false;
        }
        let existing = owners.entry(k).or_default();
        if existing.iter().any(|other| overlaps(claim, other)) {
            return false;
        }
        existing.push(claim);
        true
    };
    let mut incoming: Vec<_> = active
        .values()
        .filter(|claim| !allocated.contains_key(&claim.id))
        .collect();
    incoming.sort_by(|a, b| {
        b.is_module
            .cmp(&a.is_module)
            .then(b.is_source.cmp(&a.is_source))
            .then(a.id.cmp(&b.id))
    });
    let mut losers = Vec::new();
    for claim in incoming {
        if reserve(claim, &claim.preferred) {
            allocated.insert(claim.id.clone(), claim.preferred.clone());
        } else {
            losers.push(claim);
        }
    }
    let mut exhausted = Vec::new();
    for claim in losers {
        let mut candidates = (0..=usize::MAX).map_while(|index| fallback(claim, index));
        if let Some(candidate) = candidates.find(|candidate| reserve(claim, candidate)) {
            allocated.insert(claim.id.clone(), candidate);
        } else {
            exhausted.push(claim.id.clone());
        }
    }
    exhausted
}

/// Render one Kio component with recoverable word boundaries. Leading and
/// trailing underscores retain their count and side; internal separators are
/// recovered from the uppercase initials they introduce.
pub(crate) fn host_name_core(source: &str) -> String {
    let leading = source.len() - source.trim_start_matches('_').len();
    let body = source.trim_matches('_');
    if body.is_empty() {
        return source.to_owned();
    }
    let trailing = source.len() - source.trim_end_matches('_').len();
    let mut rendered = String::with_capacity(source.len());
    rendered.extend(std::iter::repeat_n('_', leading));
    for (index, word) in body.split('_').enumerate() {
        if index == 0 {
            rendered.push_str(word);
        } else {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                rendered.push(first.to_ascii_uppercase());
                rendered.push_str(chars.as_str());
            }
        }
    }
    rendered.extend(std::iter::repeat_n('_', trailing));
    rendered
}

/// Case each component before exact path encoding; neither separators nor
/// semantic identity bytes are interpreted as source word boundaries.
pub(crate) fn encode_host_identity(source: &str) -> String {
    encode_source_identity(
        &source
            .split('/')
            .map(host_name_core)
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Join source components for a public declaration or prepared boundary site.
///
/// Word casing is reversible for validated Kio identifiers. Escape each
/// component before inserting `__`, so source affixes cannot become path
/// separators. The caller supplies a fixed role and knows how many trailing
/// components belong to its declaration (for example, a type and member).
/// Neither unrelated declarations nor a registration order affect the result.
pub(crate) fn readable_public_identity<'a>(
    components: impl IntoIterator<Item = &'a str>,
) -> String {
    components
        .into_iter()
        .map(encode_host_identity)
        .collect::<Vec<_>>()
        .join("__")
}

/// One namespace edge in a generated package facade.
///
/// Kio keeps module, type, and value names in distinct namespaces. Host
/// languages frequently do not, so the role must remain part of the generated
/// selector instead of being discarded while a flat tree is assembled.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum FacadeSelector {
    Module(String),
    Type(String),
}

impl FacadeSelector {
    pub(crate) fn source(&self) -> &str {
        match self {
            Self::Module(source) | Self::Type(source) => source,
        }
    }

    /// The exact host-facing selector before target-language escaping.
    ///
    /// A root module uses its readable component. Nested module and type edges
    /// use disjoint reserved classes. Encoding the full source component
    /// prevents source underscores from colliding with generated separators.
    pub(crate) fn facade_name(&self, root: bool) -> String {
        match self {
            Self::Module(source) if root => host_name_core(source),
            Self::Module(source) => {
                format!("KioModule_{}", encode_host_identity(source))
            }
            Self::Type(source) => format!("KioType_{}", encode_host_identity(source)),
        }
    }
}

/// Encode a Kio identifier or canonical module path without losing source
/// separators.
pub(crate) fn encode_source_identity(source: &str) -> String {
    let mut encoded = String::with_capacity(source.len());
    for byte in source.bytes() {
        match byte {
            b'_' => encoded.push_str("_u"),
            b'/' => encoded.push_str("_s"),
            _ => encoded.push(char::from(byte)),
        }
    }
    encoded
}

/// Readable declaration identity for a role-adapter method.
///
/// Unmarked source components can be joined without losing their
/// boundaries. Validated module names start lowercase, keeping this spelling
/// disjoint from the exact `M<count>_…` frame. Components that need escaping
/// use that exact fallback instead. This choice is per identity and therefore
/// cannot change when another declaration is added.
pub(crate) fn readable_role_adapter_identity(
    module_segments: &[String],
    name: &str,
) -> Option<String> {
    let components = module_segments
        .iter()
        .map(|component| host_name_core(component))
        .chain(std::iter::once(host_name_core(name)))
        .collect::<Vec<_>>();
    if module_segments.is_empty()
        || components.iter().any(|component| {
            component.is_empty() || !component.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
    {
        return None;
    }
    Some(components.join("_"))
}

/// Exact public key for one module's host-record namespace.
///
/// Slash-only paths join readable components with `_`. A source
/// underscore selects a disjoint exact class so `foo/bar` and `foo_bar` can
/// coexist.
pub(crate) fn host_module_key(module_path: &str) -> String {
    if !module_path.contains('_') {
        module_path
            .split('/')
            .map(host_name_core)
            .collect::<Vec<_>>()
            .join("_")
    } else {
        format!("KioModule_{}", encode_host_identity(module_path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(id: &str, preferred: &str) -> PublicNameClaim {
        PublicNameClaim {
            id: id.to_owned(),
            scope: "api".to_owned(),
            preferred: preferred.to_owned(),
            is_module: false,
            is_source: true,
            forbidden_keys: BTreeSet::new(),
        }
    }

    fn allocate(
        current: &[PublicNameClaim],
        history: &[PublicNameDelta],
        reserved: &BTreeMap<String, BTreeSet<String>>,
    ) -> BTreeMap<String, String> {
        allocate_public_names(
            current,
            history,
            reserved,
            |name| name.trim_end_matches('_').to_owned(),
            str::to_owned,
            |name, index| Some(format!("{name}{}", "_".repeat(index + 1))),
        )
        .expect("the test's fallback candidates are legal")
    }

    #[test]
    fn sealed_prefixes_keep_their_owners_across_later_collisions() {
        // Exercise the fast path and its transition to history replay. The
        // oracle uses the actual prior interface, never a predicted suffix.
        let candidates = ["read", "read_", "read__", "write"];
        for mut choices in 0..candidates.len().pow(4) {
            let claims: Vec<_> = ["z", "y", "b", "a"]
                .into_iter()
                .map(|id| {
                    let preferred = candidates[choices % candidates.len()];
                    choices /= candidates.len();
                    claim(id, preferred)
                })
                .collect();
            for mask in 0..8 {
                let mut history = vec![];
                let mut start = 0;
                let mut recorded = BTreeMap::new();
                for end in 1..=claims.len() {
                    if end != claims.len() && mask & (1 << (end - 1)) == 0 {
                        continue;
                    }
                    let additions = &claims[start..end];
                    let current = &claims[..end];
                    let names = allocate(current, &history, &BTreeMap::new());
                    for (id, spelling) in &recorded {
                        assert_eq!(names.get(id), Some(spelling));
                    }
                    let mut lookup = BTreeMap::new();
                    for owner in current {
                        let spelling = &names[&owner.id];
                        assert!(lookup.insert(spelling, &owner.id).is_none());
                    }
                    history.push(PublicNameDelta {
                        generation: end as u32,
                        added: additions.to_vec(),
                        removed: vec![],
                    });
                    let reordered: Vec<_> = current.iter().rev().cloned().collect();
                    let replay = allocate(&reordered, &history, &BTreeMap::new());
                    for owner in current {
                        assert_eq!(lookup[&replay[&owner.id]], &owner.id);
                    }
                    recorded = names;
                    start = end;
                }
            }
        }
    }

    #[test]
    fn history_keeps_a_fallback_after_the_earlier_claim_is_removed() {
        let first = claim("api.return_", "return_");
        let suffix = claim("api.return__", "return__");
        let later = claim("api.return", "return_");
        let history = [
            PublicNameDelta {
                generation: 1,
                added: vec![first.clone(), suffix.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 2,
                added: vec![later.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 3,
                added: vec![],
                removed: vec![first.id],
            },
        ];
        let names = allocate(&[later, suffix], &history, &BTreeMap::new());
        assert_eq!(names["api.return"], "return___");
        assert_eq!(names["api.return__"], "return__");
    }

    #[test]
    fn same_generation_reserves_other_preferred_names_before_fallbacks() {
        let names = allocate(
            &[
                claim("api.return", "return_"),
                claim("api.return_", "return_"),
                claim("api.return__", "return__"),
            ],
            &[],
            &BTreeMap::new(),
        );
        assert_eq!(names["api.return"], "return_");
        assert_eq!(names["api.return_"], "return___");
        assert_eq!(names["api.return__"], "return__");
    }

    #[test]
    fn same_generation_source_module_precedes_value() {
        let value = claim("a.value", "name");
        let mut module = claim("z.module", "name");
        module.is_module = true;
        let names = allocate(&[value, module], &[], &BTreeMap::new());
        assert_eq!(names["z.module"], "name");
        assert_eq!(names["a.value"], "name_");
    }

    #[test]
    fn source_precedes_synthetic_only_within_the_same_episode() {
        let source = claim("z.source", "name");
        let mut synthetic = claim("a.synthetic", "name");
        synthetic.is_source = false;

        let same = allocate(&[synthetic.clone(), source.clone()], &[], &BTreeMap::new());
        assert_eq!(same["z.source"], "name");
        assert_eq!(same["a.synthetic"], "name_");

        let mut history = vec![
            PublicNameDelta {
                generation: 1,
                added: vec![synthetic.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 2,
                added: vec![source.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 3,
                added: vec![],
                removed: vec![synthetic.id.clone()],
            },
        ];
        assert_eq!(
            allocate(std::slice::from_ref(&source), &history, &BTreeMap::new())["z.source"],
            "name_"
        );
        history.push(PublicNameDelta {
            generation: 4,
            added: vec![],
            removed: vec![source.id.clone()],
        });
        history.push(PublicNameDelta {
            generation: 5,
            added: vec![source.clone()],
            removed: vec![],
        });
        assert_eq!(
            allocate(&[source], &history, &BTreeMap::new())["z.source"],
            "name"
        );
    }

    #[test]
    fn readded_claim_starts_a_new_allocation_episode() {
        let first = claim("api.return_", "return_");
        let suffix = claim("api.return__", "return__");
        let later = claim("api.return", "return_");
        let history = [
            PublicNameDelta {
                generation: 1,
                added: vec![first.clone(), suffix.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 2,
                added: vec![later.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 3,
                added: vec![],
                removed: vec![first.id],
            },
            PublicNameDelta {
                generation: 4,
                added: vec![],
                removed: vec![later.id.clone()],
            },
            PublicNameDelta {
                generation: 5,
                added: vec![later.clone()],
                removed: vec![],
            },
        ];
        let names = allocate(&[later, suffix], &history, &BTreeMap::new());
        assert_eq!(names["api.return"], "return_");
        assert_eq!(names["api.return__"], "return__");
    }

    #[test]
    fn readded_in_same_generation_gets_a_fresh_spelling() {
        let first = claim("api.return_", "return_");
        let later = claim("api.return", "return_");
        let history = [
            PublicNameDelta {
                generation: 1,
                added: vec![first.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 2,
                added: vec![later.clone()],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 3,
                added: vec![later.clone()],
                removed: vec![first.id, later.id.clone()],
            },
        ];
        let names = allocate(&[later], &history, &BTreeMap::new());
        assert_eq!(names["api.return"], "return_");
    }

    #[test]
    fn changed_preferences_preserve_legal_assignments_until_withdrawal() {
        let old = claim("input", "KeepFirst");
        let renamed = claim("input", "KeepPair");
        let rival = claim("rival", "KeepFirst");
        let history = [PublicNameDelta {
            generation: 1,
            added: vec![old.clone()],
            removed: vec![],
        }];
        let names = allocate(
            &[renamed.clone(), rival.clone()],
            &history,
            &BTreeMap::new(),
        );
        assert_eq!(names["input"], "KeepFirst");
        assert_eq!(names["rival"], "KeepFirst_");

        let mut blocked = renamed.clone();
        blocked.forbidden_keys.insert(old.preferred.clone());
        let names = allocate(&[blocked, rival.clone()], &history, &BTreeMap::new());
        assert_eq!(names["input"], "KeepPair");
        assert_eq!(names["rival"], "KeepFirst");

        let renewed = [
            history[0].clone(),
            PublicNameDelta {
                generation: 2,
                added: vec![renamed.clone(), rival.clone()],
                removed: vec![old.id.clone()],
            },
        ];
        let names = allocate(&[renamed, rival], &renewed, &BTreeMap::new());
        assert_eq!(names["input"], "KeepPair");
        assert_eq!(names["rival"], "KeepFirst");
    }

    #[test]
    fn changed_preferences_replay_even_without_a_competitor() {
        let first = claim("input", "KeepFirst");
        let history = [PublicNameDelta {
            generation: 1,
            added: vec![first],
            removed: vec![],
        }];
        for next in ["KeepFirst_", "KeepPair"] {
            let names = allocate(&[claim("input", next)], &history, &BTreeMap::new());
            assert_eq!(names["input"], "KeepFirst");
        }
    }

    #[test]
    fn legality_changes_displace_only_the_now_illegal_claim() {
        let mut first = claim("api.get_class", "getClass");
        let sibling = claim("api.get_class_", "getClass_");
        let mut recorder = PublicNameHistory::default();
        recorder.record(
            1,
            BTreeMap::from([(first.id.clone(), first.clone())]),
            &BTreeSet::new(),
        );
        recorder.record(
            2,
            BTreeMap::from([
                (first.id.clone(), first.clone()),
                (sibling.id.clone(), sibling.clone()),
            ]),
            &BTreeSet::new(),
        );
        first.forbidden_keys.insert("getClass".to_owned());
        recorder.record(
            3,
            BTreeMap::from([
                (first.id.clone(), first.clone()),
                (sibling.id.clone(), sibling.clone()),
            ]),
            &BTreeSet::new(),
        );
        let history = recorder.finish();
        assert_eq!(
            allocate(
                &[claim("api.get_class", "getClass")],
                &history[..1],
                &BTreeMap::new()
            )["api.get_class"],
            "getClass"
        );
        let second = allocate(
            &[claim("api.get_class", "getClass"), sibling.clone()],
            &history[..2],
            &BTreeMap::new(),
        );
        assert_eq!(second["api.get_class"], "getClass");
        assert_eq!(second["api.get_class_"], "getClass_");
        let final_names = allocate(&[first, sibling], &history, &BTreeMap::new());
        assert_eq!(final_names["api.get_class"], "getClass__");
        assert_eq!(final_names["api.get_class_"], "getClass_");
    }

    #[test]
    fn conditional_members_share_names_only_for_disjoint_receiver_types() {
        let left = claim("OnlyLeft", "field");
        let right = claim("OnlyRight", "field");
        let either = claim("Either", "field");
        let later_right = claim("LaterRight", "field");
        let same_epoch = PublicNameDelta {
            generation: 1,
            added: vec![left.clone(), right.clone()],
            removed: Vec::new(),
        };
        let new_common_member = PublicNameDelta {
            generation: 2,
            added: vec![either.clone()],
            removed: Vec::new(),
        };
        // Only the second owner of "field" competes with LaterRight.
        // The common member has since taken the first fallback.
        let later = PublicNameDelta {
            generation: 3,
            added: vec![later_right.clone()],
            removed: Vec::new(),
        };
        let names = allocate_public_names_by_claim(
            &[left, right, either, later_right],
            &[same_epoch, new_common_member, later],
            &BTreeMap::new(),
            |_| "field".to_owned(),
            str::to_owned,
            |claim, index| Some(format!("{}{}", claim.preferred, "_".repeat(index + 1))),
            |a, b| {
                a.id == "Either"
                    || b.id == "Either"
                    || a.id.ends_with("Right") == b.id.ends_with("Right")
            },
        )
        .unwrap();
        assert_eq!(names["OnlyLeft"], "field");
        assert_eq!(names["OnlyRight"], "field");
        assert_eq!(names["Either"], "field_");
        assert_eq!(names["LaterRight"], "field__");
    }

    #[test]
    fn native_scope_reports_only_the_claims_that_cannot_fit() {
        let active = [
            claim("first", "Pa"),
            claim("second", "Pa"),
            claim("third", "Pa"),
            claim("other", "P_"),
        ]
        .into_iter()
        .map(|claim| (claim.id.clone(), claim))
        .collect();
        let mut names = BTreeMap::from([("first".to_owned(), "Pa".to_owned())]);
        let exhausted = allocate_public_name_epoch(
            &active,
            &mut names,
            &BTreeSet::new(),
            &str::to_owned,
            |claim, index| match (claim.id.as_str(), index) {
                (_, 0) => Some("P_".to_owned()),
                ("second", 1) => Some("P2".to_owned()),
                _ => None,
            },
        );
        assert_eq!(exhausted, ["third"]);
        assert_eq!(names["first"], "Pa");
        assert_eq!(names["second"], "P2");
        assert_eq!(names["other"], "P_");
        assert!(!names.contains_key("third"));
    }

    #[test]
    fn fixed_names_participate_in_candidate_and_fallback_collisions() {
        let reserved = BTreeMap::from([(
            "api".to_owned(),
            BTreeSet::from(["foo".to_owned(), "foo_".to_owned()]),
        )]);
        let names = allocate(&[claim("api.foo", "foo")], &[], &reserved);
        assert_eq!(names["api.foo"], "foo__");
    }

    #[test]
    fn readable_public_components_preserve_paths_affixes_and_word_boundaries() {
        assert_eq!(
            readable_public_identity(["api", "Pair", "un_pair"]),
            "api__Pair__unPair"
        );
        let examples = [
            vec!["a", "b", "Thing"],
            vec!["a_b", "Thing"],
            vec!["a_", "b", "Thing"],
            vec!["a", "_b", "Thing"],
            vec!["a", "b_", "Thing"],
            vec!["a", "b", "_Thing"],
            vec!["a", "b", "Thing_"],
        ];
        let names = examples
            .iter()
            .map(|components| readable_public_identity(components.iter().copied()))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(names.len(), examples.len());
        assert_eq!(
            readable_public_identity(["_api", "Box__"]),
            "_uapi__Box_u_u"
        );
        assert!(names.iter().all(|name| !name.contains("_Result")));
    }

    #[test]
    fn public_word_casing_retains_affixes_and_has_a_unique_inverse() {
        for (source, rendered) in [
            ("foo123_bar4", "foo123Bar4"),
            ("Foo123_bar4", "Foo123Bar4"),
            ("_foo_bar__", "_fooBar__"),
            ("_Foo_bar__", "_FooBar__"),
        ] {
            assert_eq!(host_name_core(source), rendered);
        }
        for number in 0usize..5usize.pow(7) {
            let mut remainder = number;
            let mut source = String::new();
            for _ in 0..7 {
                source.push(char::from(b"ab01_"[remainder % 5]));
                remainder /= 5;
            }
            if !crate::naming::is_value_name(&source) {
                continue;
            }
            let rendered = host_name_core(&source);
            let mut recovered = String::new();
            for ch in rendered.chars() {
                if ch.is_ascii_uppercase() {
                    recovered.push('_');
                    recovered.push(ch.to_ascii_lowercase());
                } else {
                    recovered.push(ch);
                }
            }
            assert_eq!(recovered, source);
        }
        assert_ne!(encode_host_identity("a_/b"), encode_host_identity("a/_b"));
        assert_ne!(
            encode_host_identity("foo/bar"),
            encode_host_identity("foo_bar")
        );
    }

    #[test]
    fn cosmetic_word_casing_is_total_without_duplicating_affixes() {
        for (source, rendered) in [
            ("", ""),
            ("_", "_"),
            ("___", "___"),
            ("word_éclair", "wordéclair"),
            ("__éclair_", "__éclair_"),
        ] {
            assert_eq!(host_name_core(source), rendered);
        }
    }

    #[test]
    fn host_module_keys_distinguish_source_underscores_from_slashes() {
        assert_eq!(host_module_key("foo/bar"), "foo_bar");
        assert_eq!(host_module_key("foo_bar"), "KioModule_fooBar");
        assert_ne!(host_module_key("foo/bar"), host_module_key("foo_bar"));
    }

    #[test]
    fn facade_roles_have_disjoint_exact_selectors() {
        let module = FacadeSelector::Module("child".to_owned());
        let ty = FacadeSelector::Type("child".to_owned());
        assert_eq!(module.facade_name(false), "KioModule_child");
        assert_eq!(ty.facade_name(false), "KioType_child");
        assert_ne!(module.facade_name(false), ty.facade_name(false));
    }

    #[test]
    fn marked_type_selector_preserves_its_exact_source_identity() {
        let ordinary = FacadeSelector::Type("Box".to_owned()).facade_name(false);
        let marked = FacadeSelector::Type("_Box".to_owned()).facade_name(false);
        assert_eq!(ordinary, "KioType_Box");
        assert_eq!(marked, "KioType__uBox");
        assert_ne!(ordinary, marked);
    }

    #[test]
    fn role_adapter_identity_uses_readable_and_exact_classes() {
        assert_eq!(
            readable_role_adapter_identity(&["api".to_owned()], "Count").as_deref(),
            Some("api_Count")
        );
        assert_eq!(
            readable_role_adapter_identity(&["foo_bar".to_owned()], "Count"),
            Some("fooBar_Count".to_owned())
        );
        assert_eq!(
            readable_role_adapter_identity(&["api_".to_owned()], "Count"),
            None
        );
        assert_eq!(
            readable_role_adapter_identity(
                &["m1".to_owned(), "c3".to_owned(), "api_n3".to_owned()],
                "Box",
            )
            .as_deref(),
            Some("m1_c3_apiN3_Box")
        );
    }
}
