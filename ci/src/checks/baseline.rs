//! A baseline check binds one reviewed public host program to its own
//! verified endpoints. It cannot supply tools to an arbitrary case.
use super::{execute, options::Options, select};
use crate::plan::{Endpoints, witness};
use std::path::Path;

pub(super) fn list(root: &Path) -> Result<(), String> {
    let entries = witness::catalog(root)?;
    super::write_lines(
        std::io::stdout().lock(),
        entries
            .iter()
            .map(|entry| format!("baseline/{}/{}", entry.host.name, entry.generation.name)),
    )
    .map(drop)
}

pub(super) fn check(root: &Path, path: &str, preview: bool) -> Result<i32, String> {
    let invalid = || format!("invalid baseline path {path:?}. See kio-ci test list baseline");
    let mut parts = path.split('/');
    let (Some("baseline"), Some(host), Some(generation)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid());
    };
    let endpoints = match (parts.next(), parts.next()) {
        (None | Some("both"), None) => Endpoints::Both,
        (Some("lower"), None) => Endpoints::Lower,
        (Some("upper"), None) => Endpoints::Upper,
        _ => return Err(invalid()),
    };
    let witness = witness::catalog(root)?
        .into_iter()
        .find(|w| w.host.name == host && w.generation.name == generation)
        .ok_or_else(invalid)?;
    let case = format!("emissions/{host}/{}", witness.case);
    let dir = root.join("test-data").join(&case);
    for name in ["HOST_INTERFACE", "run.sh"] {
        if !dir.join(name).symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(format!("{case} requires a regular {name}"));
        }
    }
    let rows = witness.pins(endpoints).into_iter().map(|pin| {
        format!(
            "{path}  {case}  environment={}  driver={}",
            pin.id, witness.driver
        )
    });
    super::write_lines(std::io::stdout().lock(), rows)?;
    if preview {
        return Ok(0);
    }
    let mut options = Options::for_witness(witness, endpoints);
    let (plan, scope) = select(root, &mut options, vec![&case], false)?;
    execute(root, &plan, &options, &[path.to_owned()], Some(scope), None)
}
