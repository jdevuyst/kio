//! Require evidence from this build for every proof, comparison and axiom report.
use super::{Result, Workspace};
use crate::{edits, read};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const FOUNDATIONS: &[&str] = &["propext", "Quot.sound", "Classical.choice"];

fn assumptions(text: &str) -> Result {
    if text.is_empty() {
        return Err("empty axiom review".into());
    }
    let re = fancy_regex::Regex::new(
        r"^'.+' (?:does not depend on any axioms|depends on axioms: \[([^\[\]]+)\])$",
    )?;
    for (index, row) in text.lines().enumerate() {
        let caps = re
            .captures(row)?
            .ok_or_else(|| format!("line {}: invalid axiom report {row:?}", index + 1))?;
        if let Some(list) = caps.get(1) {
            for name in list.as_str().split(", ") {
                if !FOUNDATIONS.contains(&name) {
                    return Err(
                        format!("line {}: unexpected axiom {name:?} in {row}", index + 1).into(),
                    );
                }
            }
        }
    }
    Ok(())
}

fn require_tables(inputs: &BTreeSet<PathBuf>) -> Result {
    for &(_, _, outputs) in super::DRIVERS {
        for &file in outputs {
            if file.ends_with(".tsv") && !inputs.contains(Path::new(file)) {
                return Err(format!("no compiler comparison for {file}").into());
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Coverage {
    completed: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct Library {
    imports: Vec<String>,
    drivers: Vec<String>,
}

impl Coverage {
    pub(super) fn record(&mut self, path: impl AsRef<Path>) -> Result {
        let path = path.as_ref();
        if !self.completed.insert(path.to_owned()) {
            return Err(format!("repeated check {}", path.display()).into());
        }
        Ok(())
    }

    fn collect(&self, w: &Workspace<'_>, model_only: bool) -> Result<Library> {
        let mut library = Library::default();
        let mut skipped = Vec::new();
        let inputs = w.inputs.borrow();
        let mut dirs = vec![PathBuf::new()];
        while let Some(relative) = dirs.pop() {
            for entry in fs::read_dir(w.suite.join(&relative))? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| "non-UTF8 proof input")?;
                let src = relative.join(&name);
                if entry.file_type()?.is_dir() {
                    if !name.starts_with('.') {
                        dirs.push(src);
                    }
                    continue;
                }
                let done = self.completed.contains(&src);
                if name.ends_with("axioms.expected") && done {
                    assumptions(&read(entry.path())?)
                        .map_err(|err| format!("{}: {err}", src.display()))?;
                    continue;
                }
                if name.ends_with(".lean") {
                    let object = src.with_extension("olean");
                    let module = src
                        .with_extension("")
                        .to_string_lossy()
                        .replace('\\', "/")
                        .replace('/', ".");
                    if done && w.build.join("drivers").join(&object).is_file() {
                        library.drivers.push(module);
                        continue;
                    }
                    if !done && w.objects().join(&object).is_file() {
                        library.imports.push(module);
                        continue;
                    }
                } else if name.ends_with(".rs")
                    && (src.starts_with("mutations") || src == Path::new("pattern.rs"))
                {
                    if done {
                        continue;
                    }
                } else if name.ends_with(".rs")
                    && (src.starts_with("KioSurface") || src.starts_with("KioPrime"))
                {
                    if model_only || inputs.contains(&src) {
                        continue;
                    }
                } else if !name.ends_with("axioms.expected") {
                    let driver = name.ends_with(".rs")
                        && (src == Path::new("inventory/controls.rs")
                            || name.starts_with("check_")
                            || (name != "mod.rs"
                                && !src.starts_with("hosts/readers")
                                && ["native", "frontends", "hosts"]
                                    .iter()
                                    .any(|d| src.starts_with(d))));
                    if !driver || done || model_only {
                        continue;
                    }
                }
                skipped.push(src.to_string_lossy().replace('\\', "/"));
            }
        }
        if !skipped.is_empty() {
            skipped.sort();
            return Err(format!(
                "Lean inputs not checked by the proof suite:\n{}",
                skipped.join("\n")
            )
            .into());
        }
        library.drivers.sort();
        library.imports.sort();
        Ok(library)
    }

    pub(super) fn verify(&self, w: &Workspace<'_>, lean: &Path, model_only: bool) -> Result {
        let library = self.collect(w, model_only)?;
        if !model_only {
            require_tables(&w.inputs.borrow())?;
        }
        if library.imports.is_empty() || library.drivers.is_empty() {
            return Err("missing Lean library or proof drivers".into());
        }
        // Each driver has its own main. Unload its imports before opening the next.
        for (modules, drivers) in std::iter::once((library.imports.as_slice(), &[][..])).chain(
            library
                .drivers
                .iter()
                .map(|d| (&[][..], std::slice::from_ref(d))),
        ) {
            let result = inspect(w, lean, modules, drivers)?;
            print!("{}", String::from_utf8_lossy(&result.stdout));
            if !result.status.success() {
                return Err(format!(
                    "assumption review failed ({}): {}",
                    result.status,
                    String::from_utf8_lossy(&result.stderr)
                )
                .into());
            }
        }
        Ok(())
    }
}

fn names(items: &[impl AsRef<str>]) -> String {
    let quoted = items
        .iter()
        .map(|item| format!("`«{}»", item.as_ref().replace('.', "».«")))
        .collect::<Vec<_>>();
    format!("[{}]", quoted.join(", "))
}

fn inspect(
    w: &Workspace<'_>,
    lean: &Path,
    modules: &[String],
    drivers: &[String],
) -> Result<Output> {
    let imports = modules
        .iter()
        .map(|m| format!("import {m}"))
        .collect::<Vec<_>>()
        .join("\n");
    let template = read(w.suite.join("assumptions.lean.in"))?;
    let program = edits(
        &template,
        &[
            ("-- IMPORTS", &imports),
            ("-- MODULES", &names(modules)),
            ("-- DRIVERS", &names(drivers)),
            ("-- FOUNDATIONS", &names(FOUNDATIONS)),
        ],
    )?;
    let path = w.build.join("Assumptions.lean");
    fs::write(&path, program)?;
    Ok(Command::new(lean)
        .current_dir(w.build)
        .env("LEAN_PATH", w.objects())
        .arg("-DwarningAsError=true")
        .arg(path)
        .output()?)
}

mod controls;
pub(super) use controls::check;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_table_needs_its_own_comparison() {
        let all: BTreeSet<_> = super::super::DRIVERS
            .iter()
            .flat_map(|&(_, _, outputs)| outputs.iter())
            .filter(|file| file.ends_with(".tsv"))
            .map(PathBuf::from)
            .collect();
        assert!(!all.is_empty());
        require_tables(&all).unwrap();
        for missing in &all {
            let mut partial = all.clone();
            partial.remove(missing);
            assert_eq!(
                require_tables(&partial).unwrap_err().to_string(),
                format!("no compiler comparison for {}", missing.display())
            );
        }
    }

    #[test]
    fn reports_reject_unapproved_or_omitted_assumptions() {
        assumptions("'k' does not depend on any axioms\n'k2' depends on axioms: [propext, Classical.choice, Quot.sound]\n").unwrap();
        for report in [
            "",
            "'k' depends on axioms: []",
            "'k' depends on axioms: [sorryAx]",
            "'k' depends on axioms: [propext, sorryAx]",
            "'k' depends on axioms: ",
        ] {
            assert!(assumptions(report).is_err(), "{report}");
        }
    }
}
