//! Select case bodies within a cohort. Keep the complete cohort for
//! independently required compiler checks, even when bodies are sampled.
use super::{Case, Index, Routing};
use crate::sample::draw;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::Path,
};

#[derive(Debug, Clone, Copy)]
pub enum Coverage<'a> {
    All,
    Named(&'a BTreeSet<String>),
    /// Run this set of bodies, retaining source checks for the rest.
    Manifest(&'a BTreeSet<String>),
    Sample {
        per_bucket: NonZeroUsize,
        seed: &'a str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    Selected,
    RequiredFailure,
    Omitted,
}

#[derive(Debug)]
pub struct Entry<'a> {
    pub dir: &'a Path,
    pub name: String,
    pub case: Case,
    pub body: Body,
}

impl Entry<'_> {
    /// A host program can return the same status as a compiler diagnostic.
    pub(crate) fn compiler_failure(&self) -> Option<u8> {
        (self.case.status != 0 && self.bucket() != super::RUNTIME_EXIT).then_some(self.case.status)
    }

    /// Flat corpora share a single bucket. Deeper names are grouped
    /// under their first component, including nested case directories.
    pub fn bucket(&self) -> &str {
        self.name.split_once('/').map_or("", |(first, _)| first)
    }
}

impl Index {
    pub fn has_case(&self, name: &str) -> bool {
        self.contains(&self.root.join(name))
    }

    pub fn select(
        &self,
        routing: Routing,
        coverage: Coverage<'_>,
        mut include: impl FnMut(&Path) -> bool,
    ) -> Result<Vec<Entry<'_>>, String> {
        let mut entries = Vec::new();
        let mut pending = match coverage {
            Coverage::Named(names) | Coverage::Manifest(names) if names.is_empty() => {
                return Err("empty case set".into());
            }
            Coverage::Named(names) | Coverage::Manifest(names) => {
                names.iter().map(String::as_str).collect::<BTreeSet<_>>()
            }
            Coverage::Sample { seed: "", .. } => {
                return Err("a case sample needs a nonempty seed".into());
            }
            _ => BTreeSet::new(),
        };
        for dir in self.paths().filter(|dir| include(dir)) {
            let path = dir.strip_prefix(&self.root).expect("discovered under root");
            let relative = path
                .to_str()
                .ok_or_else(|| format!("non-UTF-8 case path: {}", dir.display()))?;
            let name = relative.replace(std::path::MAIN_SEPARATOR, "/");
            if name.is_empty() || name.contains(['\t', '\r', '\n']) {
                return Err(format!("invalid relative case name: {}", dir.display()));
            }
            let case = self.inspect(dir, routing)?;
            let body = match coverage {
                Coverage::All => Body::Selected,
                Coverage::Named(_) | Coverage::Manifest(_) if pending.remove(name.as_str()) => {
                    Body::Selected
                }
                _ if case.known_failing => Body::RequiredFailure,
                _ => Body::Omitted,
            };
            entries.push(Entry {
                dir,
                name,
                case,
                body,
            });
        }
        if let Some(name) = pending.first() {
            return Err(format!("case outside the selected cohort: {name}"));
        }
        if entries.is_empty() {
            return Err(format!("no matching cases under {}", self.root.display()));
        }
        if let Coverage::Sample { per_bucket, seed } = coverage {
            sample(&mut entries, per_bucket, seed);
        }
        Ok(entries)
    }
}

fn sample(entries: &mut [Entry<'_>], cap: NonZeroUsize, seed: &str) {
    let mut buckets = BTreeMap::<_, Vec<_>>::new();
    for (index, entry) in entries.iter().enumerate() {
        let score = draw(0, ["case", seed, &entry.name].into_iter());
        // Index order is canonical name order, so it also breaks ties.
        buckets
            .entry(entry.bucket())
            .or_default()
            .push((score, index));
    }
    let mut selected = Vec::new();
    for mut ranks in buckets.into_values() {
        ranks.sort_unstable();
        selected.extend(ranks.into_iter().take(cap.get()).map(|(_, i)| i));
    }
    for i in selected {
        entries[i].body = Body::Selected;
    }
}
