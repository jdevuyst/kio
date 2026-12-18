//! The spec and host guide must publish the same status. The working
//! tree and the committed history are separate checks.
mod history;
mod objects;
use super::{Verdict, report};
use std::{collections::BTreeSet, fs, path::Path};

const SPECS: &str = "specs/backends";
const GUIDES: &str = "docs/hosts";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Field {
    #[default]
    Absent,
    Invalid,
    Evolving,
    Stable,
}

fn field(page: &str) -> Field {
    match page.lines().nth(2) {
        Some("**Host API stability:** `evolving`") => Field::Evolving,
        Some("**Host API stability:** `stable`") => Field::Stable,
        _ => Field::Invalid,
    }
}

fn backend(name: &str) -> Option<&str> {
    name.strip_suffix(".md")
        .filter(|id| *id != "README" && !id.starts_with('.') && !id.contains('/'))
}

fn roster(root: &Path, dir: &str) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for file in fs::read_dir(root.join(dir)).map_err(|e| format!("{dir}: {e}"))? {
        let file = file.map_err(|e| e.to_string())?;
        if file.path().is_file()
            && let Some(name) = backend(&file.file_name().to_string_lossy())
        {
            names.insert(name.to_owned());
        }
    }
    Ok(names)
}

pub(super) fn check_backend_pages(root: &Path) -> Result<(), String> {
    let mut pages = roster(root, SPECS)?;
    for host in crate::toolchain::CATALOG.hosts() {
        if !pages.remove(host.name) {
            return Err(format!(
                "emissions roster entry has no backend spec: {}",
                host.name
            ));
        }
    }
    if let Some(id) = pages.first() {
        return Err(format!("backend spec has no emissions roster entry: {id}"));
    }
    Ok(())
}

fn current(root: &Path, file: &str) -> Verdict {
    let page = fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
    if page.matches("Host API stability:").count() != 1 {
        return Err(format!(
            "{file}: expected exactly one Host API stability field"
        ));
    }
    match field(&page) {
        Field::Stable => Ok("stable".into()),
        Field::Evolving => Ok("evolving".into()),
        _ => Err(format!(
            "{file}: line 3 must be exactly **Host API stability:** `evolving` or **Host API stability:** `stable`"
        )),
    }
}

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let specs = roster(root, SPECS)?;
    let guides = roster(root, GUIDES)?;
    let mut errors = Vec::new();
    if specs.is_empty() {
        errors.push(format!("no host backend pages found under {SPECS}"));
    }
    for id in specs.union(&guides) {
        let spec = format!("{SPECS}/{id}.md");
        let guide = format!("{GUIDES}/{id}.md");
        if matches!(id.as_str(), "prime" | "kio-prime" | "kio_prime") {
            errors.push(format!(
                "{id} is a Kio-prime phase target, not a host backend"
            ));
        }
        if !guides.contains(id) {
            errors.push(format!("{spec} has no matching {guide}"));
        } else if !specs.contains(id) {
            errors.push(format!("{guide} has no matching {spec}"));
        } else {
            match (current(root, &spec), current(root, &guide)) {
                (Err(e), _) | (_, Err(e)) => errors.push(e),
                (Ok(a), Ok(b)) if a != b => {
                    errors.push(format!("{spec} says {a} but {guide} says {b}"))
                }
                _ => (),
            }
        }
    }
    if let Err(e) = history::check(root) {
        errors.push(e);
    }
    report(
        format!(
            "verified API stability and history for {} host backends",
            specs.len()
        ),
        errors,
    )
}
