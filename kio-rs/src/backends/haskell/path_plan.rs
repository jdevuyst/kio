//! Allocate exact Haskell module files within a package.

use crate::backends::public_names::{PublicNameClaim, PublicNameDelta, allocate_public_names};
use std::collections::{BTreeMap, BTreeSet};

/// Stable IDs are semantic identities, never module spellings. The caller
/// frames the exact owner/site identity and role when creating each ID.
#[derive(Clone, Debug)]
pub(super) struct ModuleClaim {
    pub id: String,
    pub preferred: String,
    /// True for a source module; generated module roles are false.
    pub source_module: bool,
    /// Whether the module path participates in the host-facing identity.
    pub public_identity: bool,
}

const MODULE_FILE_SUFFIXES: &[&str] = &[
    ".hs",
    ".hs-boot",
    ".lhs-boot",
    ".hi",
    ".o",
    ".o.tmp",
    ".dyn_hi",
    ".dyn_o",
    ".dyn_o.tmp",
    ".p_hi",
    ".p_o",
    ".hie",
];

fn module_filename_overhead() -> usize {
    MODULE_FILE_SUFFIXES
        .iter()
        .map(|suffix| suffix.len())
        .max()
        .expect("module suffixes")
}

fn module_leaf_fits(name: &str) -> bool {
    let leaf = name.rsplit('.').next().unwrap_or(name);
    MODULE_FILE_SUFFIXES.iter().all(|suffix| {
        crate::backends::skin::native_ascii_component_fits(&format!("{leaf}{suffix}"))
    })
}

/// Conservative collision index for the actual native file namespace. The
/// input may include potential historical claims; only affected identities
/// require semantic history projection.
pub(super) struct CandidateIndex {
    wide_directories: BTreeSet<String>,
    pub(super) affected: BTreeSet<String>,
}

impl CandidateIndex {
    pub(super) fn new<'a>(claims: impl IntoIterator<Item = &'a PublicNameClaim>) -> Self {
        let claims: Vec<_> = claims.into_iter().collect();
        let mut by_directory = BTreeMap::<String, BTreeMap<String, String>>::new();
        for claim in &claims {
            let (directory, leaf) = claim
                .preferred
                .rsplit_once('.')
                .unwrap_or(("", &claim.preferred));
            by_directory
                .entry(directory.to_ascii_lowercase())
                .or_default()
                .insert(claim.id.clone(), leaf.to_ascii_lowercase());
        }
        let mut wide_directories = BTreeSet::new();
        for (directory, candidates) in &by_directory {
            if candidates.values().any(|leaf| {
                leaf.len()
                    .checked_add(module_filename_overhead())
                    .and_then(|n| n.checked_add(candidates.len()))
                    .is_none_or(|n| n > crate::backends::skin::NATIVE_ASCII_COMPONENT_MAX)
            }) {
                wide_directories.insert(directory.clone());
            }
        }
        let mut index = Self {
            wide_directories,
            affected: BTreeSet::new(),
        };
        let mut families = BTreeMap::<String, BTreeMap<String, String>>::new();
        for claim in claims {
            families
                .entry(index.family(&claim.preferred))
                .or_default()
                .insert(claim.id.clone(), claim.preferred.to_ascii_lowercase());
        }
        for candidates in families.values() {
            let mut seen = BTreeSet::new();
            if candidates
                .values()
                .any(|name| !module_leaf_fits(name) || !seen.insert(name))
            {
                index.affected.extend(candidates.keys().cloned());
            }
        }
        index
    }

    fn family(&self, name: &str) -> String {
        let (directory, _) = name.rsplit_once('.').unwrap_or(("", name));
        let directory = directory.to_ascii_lowercase();
        if self.wide_directories.contains(&directory) {
            format!("directory:{directory}")
        } else {
            format!("prime:{}", name.trim_end_matches('\'').to_ascii_lowercase())
        }
    }
}

pub(super) struct ModulePlan {
    names: BTreeMap<String, String>,
}

impl ModulePlan {
    /// `current` contains precisely emitted files, including private support
    /// files: a directory prefix alone is not a module-file claim. `history`
    /// must contain exact eligible claims rather than projected ghost owners.
    pub(super) fn new(
        current: Vec<ModuleClaim>,
        history: &[PublicNameDelta],
    ) -> Result<Self, String> {
        let (public, private): (Vec<_>, Vec<_>) =
            current.into_iter().partition(|claim| claim.public_identity);
        let convert = |claim: ModuleClaim| PublicNameClaim {
            id: claim.id,
            scope: String::new(),
            preferred: claim.preferred,
            is_module: claim.source_module,
            is_source: claim.source_module,
            forbidden_keys: std::collections::BTreeSet::new(),
        };
        let public: Vec<_> = public.into_iter().map(convert).collect();
        let private: Vec<_> = private.into_iter().map(convert).collect();
        for claim in public.iter().chain(&private) {
            let mut segments = claim.preferred.split('.').peekable();
            while let Some(segment) = segments.next() {
                if segments.peek().is_some()
                    && !crate::backends::skin::native_ascii_component_fits(segment)
                {
                    return Err(format!(
                        "Haskell module directory component is too long in `{}`",
                        claim.preferred
                    ));
                }
            }
            if claim.id == identity("root", "") && !module_leaf_fits(&claim.preferred) {
                return Err(format!(
                    "configured Haskell namespace filename is too long: `{}`",
                    claim.preferred
                ));
            }
        }
        let unavailable: BTreeSet<_> = history
            .iter()
            .flat_map(|delta| &delta.added)
            .chain(&public)
            .chain(&private)
            .filter(|claim| !module_leaf_fits(&claim.preferred))
            .map(|claim| claim.preferred.to_ascii_lowercase())
            .collect();
        // Include removed candidates when deciding whether a shortened
        // fallback can collide with another module in the same directory.
        let index = CandidateIndex::new(
            history
                .iter()
                .flat_map(|delta| &delta.added)
                .chain(&public)
                .chain(&private),
        );
        let family = |name: &str| index.family(name);
        let key = |name: &str| name.to_ascii_lowercase();
        let fallback = |name: &str, index: usize| {
            let count = index.checked_add(1)?;
            let (directory, leaf) = name.rsplit_once('.').unwrap_or(("", name));
            let limit = crate::backends::skin::NATIVE_ASCII_COMPONENT_MAX
                .checked_sub(module_filename_overhead())?;
            let candidate_leaf =
                crate::backends::skin::bounded_stem_ordinal(leaf, limit, '\'', count)?;
            if !module_leaf_fits(&candidate_leaf) {
                return None;
            }
            Some(if directory.is_empty() {
                candidate_leaf
            } else {
                format!("{directory}.{candidate_leaf}")
            })
        };
        let public_reserved = BTreeMap::from([(String::new(), unavailable.clone())]);
        let mut names =
            allocate_public_names(&public, history, &public_reserved, family, key, fallback)?;
        debug_assert!(public.iter().all(|claim| {
            index.affected.contains(&claim.id) || names.get(&claim.id) == Some(&claim.preferred)
        }));
        let mut occupied = unavailable;
        occupied.extend(names.values().map(|name| key(name)));
        let reserved = BTreeMap::from([(String::new(), occupied)]);
        let private_names = allocate_public_names(&private, &[], &reserved, family, key, fallback)?;
        for (id, name) in private_names {
            if names.insert(id.clone(), name).is_some() {
                return Err(format!(
                    "duplicate public and private module identity `{id}`"
                ));
            }
        }
        Ok(Self { names })
    }

    pub(super) fn module(&self, id: &str) -> &str {
        self.names
            .get(id)
            .expect("every emitted module has a planned identity")
    }

    pub(super) fn lookup(&self, id: &str) -> Option<&str> {
        self.names.get(id).map(String::as_str)
    }
}

/// Avoid concatenation ambiguities between semantic roles and owner paths.
pub(super) fn identity(role: &str, exact_owner_or_site: &str) -> String {
    format!(
        "{}:{role}{}:{exact_owner_or_site}",
        role.len(),
        exact_owner_or_site.len()
    )
}

/// Frame each source component and the exact semantic owner category. The
/// site role is not recoverable from a rendered dotted module name.
pub(super) fn view_identity(
    site: &crate::backends::boundary_facade::BoundaryFacadeSiteId,
) -> String {
    use crate::backends::boundary_facade::BoundaryFacadeSiteOwner;
    fn part(out: &mut String, value: &str) {
        out.push_str(&format!("{}:{value}", value.len()));
    }
    let mut key = String::from("view:");
    for segment in site.module_segments() {
        part(&mut key, segment);
    }
    key.push('|');
    match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name } => {
            key.push('h');
            part(&mut key, name);
        }
        BoundaryFacadeSiteOwner::ExportedFunction { name } => {
            key.push('f');
            part(&mut key, name);
        }
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member } => {
            key.push('c');
            part(&mut key, newtype);
            part(&mut key, member);
        }
        BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
            key.push('p');
            part(&mut key, newtype);
            part(&mut key, member);
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(id: &str, preferred: &str, source_module: bool) -> ModuleClaim {
        ModuleClaim {
            id: id.to_owned(),
            preferred: preferred.to_owned(),
            source_module,
            public_identity: true,
        }
    }

    #[test]
    fn candidate_index_selects_only_competing_file_families() {
        let mut candidates = (0..1000)
            .map(|n| PublicNameClaim {
                id: format!("other-{n}"),
                scope: String::new(),
                preferred: format!("Example.Other{n}"),
                is_module: true,
                is_source: true,
                forbidden_keys: std::collections::BTreeSet::new(),
            })
            .collect::<Vec<_>>();
        candidates.push(PublicNameClaim {
            id: "old-source".into(),
            scope: String::new(),
            preferred: "Example.View.Foo".into(),
            is_module: true,
            is_source: true,
            forbidden_keys: std::collections::BTreeSet::new(),
        });
        candidates.push(PublicNameClaim {
            id: "view".into(),
            scope: String::new(),
            preferred: "Example.View.Foo".into(),
            is_module: false,
            is_source: false,
            forbidden_keys: std::collections::BTreeSet::new(),
        });
        let index = CandidateIndex::new(&candidates);
        assert_eq!(
            index.affected,
            BTreeSet::from(["old-source".into(), "view".into()])
        );
    }

    #[test]
    fn actual_module_collisions_preserve_source_priority_and_history() {
        let path = "Example.Interface.Views.Exports.Api.Foo";
        let source = PublicNameClaim {
            id: "source".into(),
            scope: String::new(),
            preferred: path.into(),
            is_module: true,
            is_source: true,
            forbidden_keys: std::collections::BTreeSet::new(),
        };
        let view = PublicNameClaim {
            id: "view".into(),
            scope: String::new(),
            preferred: path.into(),
            is_module: false,
            is_source: false,
            forbidden_keys: std::collections::BTreeSet::new(),
        };
        let same = ModulePlan::new(
            vec![claim("source", path, true), claim("view", path, false)],
            &[],
        )
        .unwrap();
        assert_eq!(same.module("source"), path);
        assert_eq!(same.module("view"), format!("{path}'"));
        let history = [
            PublicNameDelta {
                generation: 1,
                added: vec![source],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 2,
                added: vec![view],
                removed: vec![],
            },
            PublicNameDelta {
                generation: 3,
                added: vec![],
                removed: vec!["source".into()],
            },
        ];
        let retained = ModulePlan::new(vec![claim("view", path, false)], &history).unwrap();
        assert_eq!(retained.module("view"), format!("{path}'"));
    }

    #[test]
    fn private_files_never_take_a_public_module_spelling() {
        let path = "Example.Interface.Views.Api.Foo";
        let mut private = claim("a-private", path, false);
        private.public_identity = false;
        let public = claim("z-public", path, false);
        let plan = ModulePlan::new(vec![private, public], &[]).unwrap();
        assert_eq!(plan.module("z-public"), path);
        assert_eq!(plan.module("a-private"), format!("{path}'"));
    }

    #[test]
    fn overlong_preferred_leaf_and_short_fallback_competitor_are_allocated() {
        let leaf = format!("K'_{}", "a".repeat(250));
        let path = format!("Example.{leaf}");
        let short = format!("Example.{}'1", &leaf[..243]);
        let candidates = [
            PublicNameClaim {
                id: "source".into(),
                scope: String::new(),
                preferred: path.clone(),
                is_module: true,
                is_source: true,
                forbidden_keys: std::collections::BTreeSet::new(),
            },
            PublicNameClaim {
                id: "other".into(),
                scope: String::new(),
                preferred: short.clone(),
                is_module: false,
                is_source: false,
                forbidden_keys: std::collections::BTreeSet::new(),
            },
        ];
        let index = CandidateIndex::new(&candidates);
        assert_eq!(
            index.affected,
            BTreeSet::from(["other".into(), "source".into()])
        );
        let plan = ModulePlan::new(
            vec![claim("source", &path, true), claim("other", &short, false)],
            &[],
        )
        .unwrap();
        assert_eq!(plan.module("other"), short);
        assert_eq!(plan.module("source"), format!("Example.{}'2", &leaf[..243]));
    }

    #[test]
    fn exhausted_prime_suffix_uses_a_legal_shorter_file_component() {
        let leaf = format!(
            "A{}",
            "a".repeat(crate::backends::skin::NATIVE_ASCII_COMPONENT_MAX - 11)
        );
        let path = format!("Example.{leaf}");
        let plan = ModulePlan::new(
            vec![claim("source", &path, true), claim("view", &path, false)],
            &[],
        )
        .unwrap();
        let chosen = plan.module("view");
        assert!(chosen.ends_with("'1"));
        let component = chosen.rsplit('.').next().unwrap();
        assert!(crate::backends::skin::native_ascii_component_fits(
            &format!("{component}.dyn_hi")
        ));
    }
}
