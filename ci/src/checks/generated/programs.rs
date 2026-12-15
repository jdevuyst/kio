//! Keep the generated inputs alive until their last scheduled check. Run
//! the marker assertion on the untouched source, once per program.
use super::{Batch, Options};
use crate::checks::source;
use crate::{
    checks::selection::Cases,
    corpus::{Coverage, Entry, Index, Mode, Routing},
    scratch::Scratch,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(in crate::checks) struct Programs {
    pub batch: Batch,
    scratch: Scratch,
    index: Index,
}

impl Programs {
    pub fn prepare(
        root: &Path,
        cases: &Cases,
        options: &mut Options<'_>,
        preview: bool,
    ) -> Result<Option<Arc<Self>>, String> {
        let batch = Batch::resolve(options, 200)?;
        if preview {
            println!("generative-tests\t{}", batch.description());
            if let Cases::Named(names) = cases {
                for name in names {
                    println!("generative-tests/{name}\tselected after generation");
                }
            }
            return Ok(None);
        }
        eprintln!("generative-tests: {}", batch.description());
        let scratch = Scratch::create(root)?;
        let path = batch.generate(root, &scratch, false)?;
        let index = Index::scan(&path).map_err(|e| format!("generated programs: {e}"))?;
        inventory(index.paths(), batch.count)?;
        Ok(Some(Arc::new(Self {
            batch,
            scratch,
            index,
        })))
    }

    pub fn root(&self) -> PathBuf {
        self.scratch.work().join("programs")
    }

    pub fn select(&self, cases: &Cases) -> Result<Vec<Entry<'_>>, String> {
        let coverage = match cases {
            Cases::Group => Coverage::All,
            Cases::Named(names) => Coverage::Named(names),
        };
        let mut entries = self
            .index
            .select(Routing::AllowFrontend, coverage, |_| true)?;
        entries.retain(|e| e.body != crate::corpus::Body::Omitted);
        for entry in &entries {
            match (entry.case.mode, entry.case.status) {
                (Mode::CheckOnly, 11..=15) | (Mode::Arguments | Mode::Observation, 0) => {}
                (mode, status) => {
                    return Err(format!(
                        "{}: unexpected generated {mode:?} with status {status}",
                        entry.name
                    ));
                }
            }
            source::prime::generated(&entry.dir.join("workdir"))
                .map_err(|e| format!("generative-tests/{}: {e}", entry.name))?;
        }
        if entries.is_empty() {
            return Err("no generated cases selected".into());
        }
        eprintln!("generative-tests: {} Kio′ markers checked", entries.len());
        Ok(entries)
    }
}

fn inventory<'a>(paths: impl Iterator<Item = &'a Path>, count: usize) -> Result<(), String> {
    let mut found = BTreeSet::new();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("invalid generated case path")?;
        if !found.insert(name) {
            return Err(format!("duplicate generated program {name}"));
        }
    }
    for i in 0..count {
        let name = format!("prog_{i:06}");
        if !found.remove(name.as_str()) {
            return Err(format!("missing generated program {name}"));
        }
    }
    if let Some(name) = found.first() {
        return Err(format!("unexpected generated program {name}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_every_requested_program_in_exactly_one_bucket() {
        let a = Path::new("00_success/prog_000000");
        let b = Path::new("11_bad/prog_000001");
        let duplicate = Path::new("00_success/prog_000001");
        inventory([b, a].into_iter(), 2).unwrap();
        assert!(
            inventory([a].into_iter(), 2)
                .unwrap_err()
                .contains("missing")
        );
        assert!(
            inventory([b, duplicate].into_iter(), 2)
                .unwrap_err()
                .contains("duplicate")
        );
        assert!(
            inventory([b, a].into_iter(), 1)
                .unwrap_err()
                .contains("unexpected")
        );
    }
}
