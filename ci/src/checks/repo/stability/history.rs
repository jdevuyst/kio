//! Walk all parents in topological order. Each stable backend carries the
//! set of independent promotions that still protect it on this branch.
use super::{Field, GUIDES, SPECS, backend, objects};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
    rc::Rc,
};

// The first addition of this historical path marks the start of enforcement.
const INTRODUCTION: &str = "ci/checks/repo-lint/backend-api-stability.sh";
const TRAILER: &str = "Host-API-Stability-Transition:";

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("git {args:?}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("git {args:?}: {e}"))
}

#[derive(Default, PartialEq, Eq)]
struct Pair {
    spec: (String, Field),
    guide: (String, Field),
}

impl Pair {
    fn status(&self) -> Option<Field> {
        (self.spec.1 == self.guide.1).then_some(self.spec.1)
    }
}

type Tree = BTreeMap<String, Pair>;

fn snapshot(root: &Path, hash: &str, pages: &mut objects::Pages) -> Result<Tree, String> {
    let mut tree = Tree::new();
    let rows = git(root, &["ls-tree", "-rz", hash, "--", SPECS, GUIDES])?;
    for row in rows.split_terminator('\0') {
        let (header, path) = row.split_once('\t').ok_or("missing Git path")?;
        let Some((dir, file)) = path.rsplit_once('/') else {
            continue;
        };
        if !matches!(dir, SPECS | GUIDES) {
            continue;
        }
        let Some(id) = backend(file) else { continue };
        let oid = header
            .split_whitespace()
            .last()
            .ok_or("missing Git object ID")?;
        let pair = tree.entry(id.to_owned()).or_default();
        let page = if dir == SPECS {
            &mut pair.spec
        } else {
            &mut pair.guide
        };
        *page = (oid.to_owned(), pages.read(oid)?);
    }
    Ok(tree)
}

#[derive(Default)]
struct Revision<'a> {
    policy: bool,
    tree: Rc<Tree>,
    promotions: BTreeMap<String, BTreeSet<&'a str>>,
}

impl Revision<'_> {
    fn status(&self, id: &str) -> Option<Field> {
        self.tree.get(id).map_or(Some(Field::Absent), Pair::status)
    }
}

type Parents<'tree, 'log> = [(&'log str, &'tree Revision<'log>)];

fn inherited(
    root: &Path,
    parents: &Parents<'_, '_>,
    source: &Revision<'_>,
    id: &str,
    old: Field,
    new: Field,
) -> Result<bool, String> {
    for &(hash, other) in parents {
        if !other.policy {
            continue;
        }
        let candidate = other.status(id);
        if candidate != Some(new)
            && !(old == Field::Stable && new == Field::Absent && candidate == Some(Field::Evolving))
        {
            continue;
        }
        if old == Field::Stable && new != Field::Stable {
            // A stale branch without a promotion cannot retire its guarantee.
            let Some(origins) = source.promotions.get(id) else {
                continue;
            };
            let mut covers = true;
            for origin in origins {
                let status = Command::new("git")
                    .current_dir(root)
                    .args(["merge-base", "--is-ancestor", origin, hash])
                    .status()
                    .map_err(|e| e.to_string())?;
                match status.code() {
                    Some(0) => (),
                    Some(1) => {
                        covers = false;
                        break;
                    }
                    _ => return Err(format!("cannot verify ancestry of {origin} and {hash}")),
                }
            }
            if !covers {
                continue;
            }
        }
        return Ok(true);
    }
    Ok(false)
}

fn transition(old: Field, new: Field, rollout: bool) -> Result<Option<&'static str>, &'static str> {
    use Field::*;
    match (old, new) {
        (Absent | Evolving, Absent | Evolving) | (Stable, Stable) => Ok(None),
        (Invalid, Evolving) if rollout => Ok(None),
        (Evolving, Stable) => Ok(Some("evolving -> stable")),
        (Stable, Evolving) => Ok(Some("stable -> evolving")),
        (Stable, Absent) => {
            Err("a stable backend cannot be removed before a published demotion to evolving")
        }
        (Absent | Invalid, Stable) => {
            Err("a Host API stability field must be introduced as evolving")
        }
        (Absent, Invalid) | (Invalid, Evolving) => {
            Err("the Host API stability field must be present when backend pages are introduced")
        }
        (_, Invalid) => {
            Err("an existing backend page lost or malformed its Host API stability field")
        }
        (Invalid, Absent) => Err("cannot remove a backend with an invalid stability field"),
    }
}

fn validate(
    root: &Path,
    hash: &str,
    rollout: bool,
    current: &Revision<'_>,
    parents: &Parents<'_, '_>,
    messages: &str,
) -> Result<(), String> {
    let mut expected = BTreeSet::new();
    let empty = Revision::default();
    for parent in parents
        .iter()
        .map(|(_, rev)| *rev)
        .chain(parents.is_empty().then_some(&empty))
    {
        let ids = parent
            .tree
            .keys()
            .chain(current.tree.keys())
            .collect::<BTreeSet<_>>();
        for id in ids {
            if parent.tree.get(id) == current.tree.get(id) {
                continue;
            }
            let old = parent.status(id).ok_or_else(|| {
                format!("{hash} ({id}): parent spec/guide stability fields disagree")
            })?;
            let new = current.status(id).ok_or_else(|| {
                format!("{hash} ({id}): spec/guide stability fields must change together")
            })?;
            if old != new
                && new != Field::Invalid
                && inherited(root, parents, parent, id, old, new)?
            {
                continue;
            }
            if let Some(change) =
                transition(old, new, rollout).map_err(|e| format!("{hash} ({id}): {e}"))?
            {
                expected.insert(format!("{id} {change}"));
            }
        }
    }
    let mut actual: Vec<_> = messages
        .lines()
        .filter_map(|line| line.strip_prefix(TRAILER))
        .map(str::trim_start)
        .filter(|s| !s.is_empty())
        .collect();
    actual.sort();
    if !actual
        .iter()
        .copied()
        .eq(expected.iter().map(String::as_str))
    {
        return Err(format!(
            "{hash}: transition trailers do not match the paired field changes (expected {expected:?}, found {actual:?})"
        ));
    }
    Ok(())
}

fn revision<'a>(hash: &'a str, tree: Rc<Tree>, parents: &Parents<'_, 'a>) -> Revision<'a> {
    let mut promotions = BTreeMap::new();
    for id in tree
        .iter()
        .filter(|(_, pair)| pair.status() == Some(Field::Stable))
        .map(|(id, _)| id)
    {
        let mut origins: BTreeSet<_> = parents
            .iter()
            .filter_map(|(_, p)| p.promotions.get(id))
            .flatten()
            .copied()
            .collect();
        if origins.is_empty() {
            origins.insert(hash);
        }
        promotions.insert(id.to_owned(), origins);
    }
    Revision {
        policy: true,
        tree,
        promotions,
    }
}

pub(super) fn check(root: &Path) -> Result<(), String> {
    if git(root, &["rev-parse", "--is-shallow-repository"])?.trim() != "false" {
        return Err(
            "complete Git history is required to verify status introductions and transitions"
                .into(),
        );
    }
    // The first addition of the original policy check identifies the only
    // commit allowed to retrofit fields on pre-existing pairs.
    let additions = git(
        root,
        &[
            "log",
            "-m",
            "--full-history",
            "--no-renames",
            "--reverse",
            "--diff-filter=A",
            "--format=%H",
            "--",
            INTRODUCTION,
        ],
    )?;
    let rollout = additions
        .lines()
        .next()
        .ok_or("cannot identify the initial Host API stability policy rollout")?;
    let boundary = format!("{rollout}^@");
    let changes = git(
        root,
        &[
            "log",
            "-m",
            "--full-history",
            "--no-renames",
            "--format=%H",
            "HEAD",
            "--not",
            &boundary,
            "--",
            SPECS,
            GUIDES,
        ],
    )?;
    let touched = changes.lines().collect::<BTreeSet<_>>();
    let log = git(
        root,
        &[
            "-c",
            "trailer.separators=:",
            "log",
            "-z",
            "--topo-order",
            "--reverse",
            "--format=%H %P%n%(trailers:only,unfold)",
            "HEAD",
            "--not",
            &boundary,
        ],
    )?;
    let mut seen = BTreeMap::new();
    objects::inspect(root, |pages| {
        for record in log.split_terminator('\0') {
            let (ids, trailers) = record.split_once('\n').ok_or("malformed Git history")?;
            let mut ids = ids.split_ascii_whitespace();
            let hash = ids.next().ok_or("missing Git commit")?;
            let ids = ids.collect::<Vec<_>>();
            for &id in &ids {
                if let std::collections::btree_map::Entry::Vacant(slot) = seen.entry(id) {
                    // A parent outside the walk predates the rollout.
                    slot.insert(Revision {
                        tree: Rc::new(snapshot(root, id, pages)?),
                        ..Revision::default()
                    });
                }
            }
            let parents = ids.iter().map(|&id| (id, &seen[id])).collect::<Vec<_>>();
            let tree = match parents.as_slice() {
                [(_, p)] if !touched.contains(hash) => Rc::clone(&p.tree),
                _ => Rc::new(snapshot(root, hash, pages)?),
            };
            let current = revision(hash, tree, &parents);
            validate(root, hash, hash == rollout, &current, &parents, trailers)?;
            seen.insert(hash, current);
        }
        if !seen.contains_key(rollout) {
            return Err("missing rollout commit in Git history".into());
        }
        Ok(())
    })
}
