//! Observe host programs produced by the compiler under test.
mod admission;
mod body;
mod branches;
mod packets;
mod projections;
mod readers;

use super::{Compilers, Coverage, Workspace};
use crate::{Result, read, split, unique};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) fn observations(
    w: &Workspace<'_>,
    bins: &Compilers<'_>,
    checked: &mut Coverage,
) -> Result {
    comparisons!(checked, "hosts", (w, bins), branches, projections)
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>, checked: &mut Coverage) -> Result {
    comparisons!(checked, "hosts", (w, bins), admission, packets, body)
}

fn success(cmd: &mut Command) -> Result<String> {
    let out = cmd.output()?;
    let log = String::from_utf8(out.stdout)?;
    if !out.status.success() {
        return Err(format!(
            "{cmd:?} exited with {}\n{log}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(log)
}

fn parse_hosts(rows: &str) -> Result<Vec<String>> {
    let mut keys = BTreeSet::new();
    let mut hosts = BTreeSet::new();
    for row in rows.lines() {
        let fields = row.split('\t').collect::<Vec<_>>();
        let &[host, baseline, runtime] = fields.as_slice() else {
            return Err(format!("bad compiler baseline {row:?}").into());
        };
        if host.is_empty()
            || baseline.is_empty()
            || runtime.is_empty()
            || !keys.insert((host, baseline))
        {
            return Err(format!("incomplete or duplicate compiler baseline {row:?}").into());
        }
        hosts.insert(host.to_string());
    }
    if hosts.is_empty() {
        return Err("empty compiler backend inventory".into());
    }
    Ok(hosts.into_iter().collect())
}

fn proof_hosts(bin: &Path) -> Result<Vec<String>> {
    parse_hosts(&success(Command::new(bin).args(["debug", "baselines"]))?)
}

fn targets(hosts: &[String]) -> String {
    hosts
        .iter()
        .map(|name| format!("target {name} {{ out \"out/{name}\"; }};"))
        .collect::<Vec<_>>()
        .join(" ")
}

// Only the Python host runs Python code. The driver supplies the program and
// compares observations with the same plan used for JS and TS.
fn python(w: &Workspace<'_>, mode: &str, text: &str) -> Result<Value> {
    let mut child = Command::new("python3")
        .args(["-I", "-B"])
        .arg(w.suite.join("KioSurface/python_host.py"))
        .arg(mode)
        .current_dir(w.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(text.as_bytes());
    let result = child.wait_with_output()?;
    if !result.status.success() {
        return Err(format!("Python {mode}: {}", String::from_utf8_lossy(&result.stderr)).into());
    }
    written?;
    Ok(serde_json::from_slice(&result.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_inventory_distinguishes_hosts_from_baselines() {
        let rows = "js\tfirst\ta\njs\tsecond\tb\nrust\tfirst\tc\n";
        assert_eq!(parse_hosts(rows).unwrap(), ["js", "rust"]);
        for invalid in ["", "js", "js\tv", "js\t\tengine", "js\tv\t"] {
            assert!(parse_hosts(invalid).is_err(), "{invalid:?}");
        }
        assert!(parse_hosts(&format!("{rows}js\tfirst\td")).is_err());
    }
}
