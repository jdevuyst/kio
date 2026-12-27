//! Compare observations from the compiler binaries with the model.
mod aliases;
mod annotations;
mod equiv;
mod headers;
mod loops;
mod macros;
mod nominal;
mod ordinary;
mod prime;
mod splice;
mod visibility;

use super::Workspace;
use crate::{Result, once, read, split, unique};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const PACKAGE: &str =
    "pkg probe;\nbuild { target kio-prime { out \"out/prime/\" } }\nbridge { api }\n";
const BUILD: &[&str] = &["build", "kio-prime", "--no-cache"];
const CHECK: &[&str] = &["check", "--no-cache"];
const TEST: &[&str] = &["test", "--no-cache"];
const PASS: &str = "1/1 equiv block passed";
const FAIL: &str = "fail equiv `same_result`";

pub(super) struct Compilers<'a> {
    pub full: &'a Path,
    pub prime: &'a Path,
}

pub(super) fn observe(
    bin: &Path,
    cwd: &Path,
    args: &[&str],
    status: i32,
    expected: &str,
    diagnostic: &[&str],
) -> Result<String> {
    let output = Command::new(bin).current_dir(cwd).args(args).output()?;
    let log = String::from_utf8(output.stdout)?.replace("\r\n", "\n")
        + &String::from_utf8(output.stderr)?.replace("\r\n", "\n");
    let matches = if diagnostic.is_empty() {
        true
    } else {
        let header = fancy_regex::Regex::new(r"^.*:\d+:\d+: error\[[a-z][a-z0-9-]*\]: ")?;
        log.lines().any(|line| {
            header.is_match(line).unwrap_or(false) && diagnostic.iter().all(|d| line.contains(d))
        })
    };
    if output.status.code() != Some(status) || !log.contains(expected) || !matches {
        return Err(format!(
            "{}: {} {args:?} expected {status}, {expected:?} and {diagnostic:?}, got {}\n{log}",
            cwd.display(),
            bin.display(),
            output.status
        )
        .into());
    }
    Ok(log)
}

fn program(w: &Workspace<'_>, name: &str, source: &str) -> Result<PathBuf> {
    let case = w.build.join(name);
    fs::create_dir(&case)?;
    fs::create_dir(case.join("src"))?;
    fs::write(case.join("probe.pkg.kio"), PACKAGE)?;
    fs::write(case.join("src/api.kio"), source)?;
    Ok(case)
}

fn rows<const N: usize>(w: &Workspace<'_>, name: &str) -> Result<Vec<[String; N]>> {
    let t = read(w.table(name))?;
    if t.is_empty() {
        return Err(format!("{name}: empty witness table").into());
    }
    t.lines()
        .map(|line| {
            line.split('\t')
                .map(str::to_owned)
                .collect::<Vec<_>>()
                .try_into()
                .map_err(|_| format!("{name}: expected {N} columns in {line:?}").into())
        })
        .collect()
}

fn sample_names<'a>(
    rows: impl Iterator<Item = &'a str>,
    cases: impl Iterator<Item = &'a str>,
) -> Result {
    if rows.eq(cases) {
        Ok(())
    } else {
        Err("model and compiler sample lists differ".into())
    }
}

fn witness(actual: &str) -> Result<String> {
    Ok(split(actual, "pub fn witness")?
        .1
        .split_whitespace()
        .collect())
}

impl Compilers<'_> {
    fn residual(&self, case: &Path, source: &str, status: i32, expected: &str) -> Result {
        fs::write(case.join("src/api.kio"), source)?;
        observe(self.full, case, TEST, status, expected, &[])?;
        Ok(())
    }
    fn specialize(
        &self,
        emitted: &Path,
        actual: &str,
        result: &str,
        term: &str,
        name: &str,
    ) -> Result {
        let predicted = format!("{actual}\nfn predicted() -> {result} {{ {term} }}\n");
        fs::write(emitted.join("src/api.kio"), &predicted)?;
        observe(self.prime, emitted, CHECK, 0, "", &[])?;
        self.residual(
            emitted,
            &format!("{predicted}\nequiv {name}() {{ witness(); predicted() }}\n"),
            0,
            PASS,
        )
    }
}

pub(super) fn check(
    w: &Workspace<'_>,
    bins: &Compilers<'_>,
    checked: &mut super::Coverage,
) -> Result {
    comparisons!(
        checked,
        "frontends",
        (w, bins),
        macros,
        ordinary,
        visibility,
        annotations,
        loops,
        headers,
        equiv,
        splice,
        aliases,
        nominal,
        prime
    )
}
