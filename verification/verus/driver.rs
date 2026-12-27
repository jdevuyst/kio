//! Match each production projection with its proof and negative controls.
#[path = "either-tail-capture/check.rs"]
mod either_tail_capture;
#[path = "lsp_snapshot/check.rs"]
mod lsp_snapshot;
#[path = "macro-batch/check.rs"]
mod macro_batch;
#[path = "package-warning-cache/check.rs"]
mod package_warning_cache;
#[path = "public-identity/check.rs"]
mod public_identity;
#[path = "repl/check.rs"]
mod repl;
#[path = "rust-callbacks/check.rs"]
mod rust_callbacks;
#[path = "structural-fuel/check.rs"]
mod structural_fuel;
#[path = "typed-dependencies/check.rs"]
mod typed_dependencies;

use crate::{Result, read, unique};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

type Check = fn(&Subject) -> Result;
const CHECKS: &[(&str, Check)] = &[
    ("either-tail-capture", either_tail_capture::check),
    ("lsp_snapshot", lsp_snapshot::check),
    ("macro-batch", macro_batch::check),
    ("package-warning-cache", package_warning_cache::check),
    ("public-identity", public_identity::check),
    ("repl", repl::check),
    ("rust-callbacks", rust_callbacks::check),
    ("structural-fuel", structural_fuel::check),
    ("typed-dependencies", typed_dependencies::check),
];

fn inventory(suite: &Path) -> Result {
    let mut found = Vec::new();
    for item in fs::read_dir(suite)? {
        let item = item?;
        if !item.file_type()?.is_dir() || item.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if !item.path().join("check.rs").is_file() {
            return Err(format!("missing proof driver in {}", item.path().display()).into());
        }
        found.push(
            item.file_name()
                .into_string()
                .map_err(|_| "invalid proof subject name")?,
        );
    }
    found.sort();
    let registered = CHECKS.iter().map(|&(name, _)| name).collect::<Vec<_>>();
    if found.is_empty() || found != registered {
        return Err(format!(
            "Verus subjects on disk {found:?} must match registered checks {registered:?}"
        )
        .into());
    }
    Ok(())
}

fn verifier(suite: &Path) -> Result<PathBuf> {
    let tool = env::var_os("VERUS").unwrap_or_else(|| "verus".into());
    let expected = read(suite.join("verus-version"))?;
    let version = Command::new(&tool).arg("--version").output()?;
    let report = String::from_utf8(version.stdout)?;
    let actual = report
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Version:").map(str::trim))
        .collect::<Vec<_>>();
    if !version.status.success() || actual != [expected.trim()] {
        return Err(format!("expected Verus {}, got {report}", expected.trim()).into());
    }
    Ok(PathBuf::from(tool))
}

pub(super) fn run(root: &Path, names: &[String]) -> Result {
    let suite = root.join("verification/verus");
    inventory(&suite)?;
    let selected = |name: &str| names.is_empty() || names.iter().any(|input| input == name);
    for name in names {
        if !CHECKS.iter().any(|(key, _)| key == name) {
            return Err(format!("unknown Verus subject {name:?}").into());
        }
    }
    let verus = verifier(&suite)?;
    for &(name, check) in CHECKS {
        if selected(name) {
            let work = tempfile::Builder::new().prefix("kio-verus-").tempdir()?;
            let subject = Subject {
                verus: verus.clone(),
                source: root.join("kio-rs/src"),
                dir: suite.join(name),
                work: work.path().to_owned(),
            };
            check(&subject).map_err(|e| format!("{name}: {e}"))?;
            println!("{name}: verified");
        }
    }
    Ok(())
}

struct Subject {
    verus: PathBuf,
    source: PathBuf,
    dir: PathBuf,
    work: PathBuf,
}

const LIB: &[&str] = &["--edition", "2024", "--crate-type=lib"];

enum Expect<'a> {
    Verified(usize),
    Rejected(&'a [&'a str]),
    InRoutine(&'a str, &'a [&'a str]),
}

/// A mutant can fail to verify for unrelated reasons. Attribute the actual
/// diagnostic to the intended routine in the generated proof.
fn failure_in(source: &str, report: &str, signature: &str, reasons: &[&str]) -> Result<bool> {
    let pattern = format!(r"(?ms)^( *){}\(.*?^\1\}}", fancy_regex::escape(signature));
    let function = unique(source, &pattern)?.get(0).unwrap();
    let first = source[..function.start()].lines().count() + 1;
    let last = source[..function.end()].lines().count();
    let mut lines = report.lines();
    while let Some(line) = lines.next() {
        let Some(reason) = line.strip_prefix("error: ") else {
            continue;
        };
        if !reasons.contains(&reason) {
            continue;
        }
        let Some(site) = lines
            .next()
            .and_then(|l| l.trim_start().strip_prefix("--> "))
        else {
            continue;
        };
        if let Some(line) = site.rsplit(':').nth(1).and_then(|n| n.parse().ok())
            && (first..=last).contains(&line)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn matches_reason(report: &str, reason: &str) -> bool {
    if reason.starts_with("error: ") || reason.starts_with("verification results:: ") {
        report.lines().any(|l| l == reason)
    } else if reason.ends_with("not satisfied") || reason == "assertion failed" {
        report
            .lines()
            .filter_map(|line| line.strip_prefix("error: "))
            .any(|s| s.contains(reason))
    } else {
        report.contains(reason)
    }
}

impl Subject {
    fn source(&self, input: &str) -> Result<String> {
        read(self.source.join(input))
    }

    fn template(&self, name: &str) -> Result<String> {
        read(self.dir.join(name))
    }

    fn verify(&self, name: &str, text: &str, flags: &[&str], expected: Expect<'_>) -> Result {
        let path = self.work.join(format!("{name}.rs"));
        fs::write(&path, text)?;
        let out = Command::new(&self.verus).args(flags).arg(&path).output()?;
        let report = format!(
            "{}\n{}",
            String::from_utf8(out.stdout)?,
            String::from_utf8(out.stderr)?
        );
        let valid = match expected {
            Expect::Verified(count) => {
                out.status.success()
                    && report.lines().any(|line| {
                        line == format!("verification results:: {count} verified, 0 errors")
                    })
            }
            Expect::Rejected(reasons) => {
                out.status.code() == Some(1)
                    && !reasons.is_empty()
                    && reasons.iter().all(|reason| matches_reason(&report, reason))
            }
            Expect::InRoutine(signature, reasons) => {
                out.status.code() == Some(1) && failure_in(text, &report, signature, reasons)?
            }
        };
        if !valid || report.contains("resource limit (rlimit) exceeded") {
            return Err(
                format!("{name}: unexpected Verus result ({})\n{report}", out.status).into(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_must_be_in_the_intended_routine() {
        let source = "fn one() {\n}\n    fn two() {\n        assert(false);\n    }\n";
        let report = "error: assertion failed\n  --> a.rs:4:9";
        let assertion = &["assertion failed"];
        assert!(failure_in(source, report, "fn two", assertion).unwrap());
        assert!(!failure_in(source, report, "fn one", assertion).unwrap());
        assert!(!failure_in(source, report, "fn two", &["postcondition not satisfied"]).unwrap());
        assert!(!matches_reason(
            "1 | error: assertion failed",
            "error: assertion failed"
        ));
    }

    #[test]
    fn every_subject_has_a_driver_and_registration() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        assert!(inventory(path).is_err());
        for &(name, _) in CHECKS {
            fs::create_dir(path.join(name)).unwrap();
            fs::write(path.join(name).join("check.rs"), "").unwrap();
        }
        inventory(path).unwrap();
        let extra = path.join("extra");
        fs::create_dir(&extra).unwrap();
        assert!(inventory(path).is_err());
        fs::write(extra.join("check.rs"), "").unwrap();
        assert!(inventory(path).is_err());
    }
}
