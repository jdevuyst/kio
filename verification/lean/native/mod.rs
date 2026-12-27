//! Compile only the production operations under comparison. The surrounding
//! harness supplies a small domain and checks observations against Lean.
mod backend;
mod branches;
mod comparison;
mod evaluation;
mod fuel;
mod nominal;
mod packets;
mod solver;

use super::Workspace;
use crate::{Result, between, read, split};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
};

fn section<'a>(s: &'a str, from: &str, to: &str) -> Result<&'a str> {
    let start = split(s, from)?.0.len();
    let end = start + from.len() + between(s, from, to)?.len();
    Ok(&s[start..end])
}

fn range<'a>(s: &'a str, from: &str, to: &str) -> Result<&'a str> {
    split(s, to)?;
    section(s, from, to)
}

pub(super) fn definition(s: &str, tag: &str) -> Result<String> {
    Ok(format!("{}\n}}\n", section(s, tag, "\n}")?))
}

pub(super) fn method(s: &str, tag: &str) -> Result<String> {
    Ok(format!(
        "{}\n    }}\n",
        section(s, &format!("    {tag}"), "\n    }")?
    ))
}

fn definitions(s: &str, tags: &[&str]) -> Result<String> {
    tags.iter().map(|tag| definition(s, tag)).collect()
}

fn methods(s: &str, tags: &[&str]) -> Result<String> {
    tags.iter().map(|tag| method(s, tag)).collect()
}

fn constant(s: &str, start: &str) -> Result<String> {
    let mut matches = s.lines().filter(|line| line.starts_with(start));
    match (matches.next(), matches.next()) {
        (Some(line), None) => Ok(format!("{line}\n")),
        _ => Err(format!("expected one constant starting with {start:?}").into()),
    }
}

impl Workspace<'_> {
    pub(super) fn source(&self, path: &str) -> Result<String> {
        read(self.root.join("kio-rs/src").join(path))
    }

    pub(super) fn harness(&self, name: &str) -> Result<String> {
        let path = std::path::Path::new("KioSurface").join(name);
        let text = read(self.suite.join(&path))?;
        self.inputs.borrow_mut().insert(path);
        Ok(text)
    }

    fn compile(
        &self,
        name: &str,
        driver: &str,
        files: &[(&str, &str)],
        flags: &[&str],
    ) -> Result<Command> {
        let folder = self.build.join(format!("native-{name}"));
        fs::create_dir(&folder)?;
        for (file, body) in files {
            fs::write(folder.join(file), body)?;
        }
        fs::copy(self.suite.join(driver), folder.join("main.rs"))?;
        let bin = folder.join(format!("{name}{}", env::consts::EXE_SUFFIX));
        let status = Command::new("rustc")
            .args(["--edition=2024", "-Adead_code"])
            .args(flags)
            .args(["main.rs", "-o"])
            .arg(&bin)
            .current_dir(&folder)
            .status()?;
        if !status.success() {
            return Err(format!("compiling {name}: {status}").into());
        }
        self.inputs.borrow_mut().insert(driver.into());
        let mut cmd = Command::new(bin);
        cmd.current_dir(&folder).stdin(Stdio::null());
        Ok(cmd)
    }

    fn compare(
        &self,
        name: &str,
        table: &str,
        include: &str,
        code: &str,
        flags: &[&str],
    ) -> Result {
        let mut cmd = self.compile(
            name,
            &format!("KioSurface/{name}.rs"),
            &[(include, code)],
            flags,
        )?;
        if !table.is_empty() {
            cmd.stdin(fs::File::open(self.table(table))?);
        }
        run(name, &mut cmd)
    }

    pub(super) fn table(&self, name: &str) -> PathBuf {
        let table = format!("{name}.tsv");
        self.inputs.borrow_mut().insert(table.clone().into());
        self.build.join(table)
    }
}

fn run(name: &str, command: &mut Command) -> Result {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("native comparison {name}: {status}").into());
    }
    println!("{name}: production comparison passed");
    Ok(())
}

const SURFACE: &[&str] = &["--cfg", r#"feature="surface""#];

pub(super) fn observations(w: &Workspace<'_>, checked: &mut super::Coverage) -> Result {
    comparisons!(checked, "native", (w), branches)
}

pub(super) fn check(w: &Workspace<'_>, checked: &mut super::Coverage) -> Result {
    comparisons!(
        checked,
        "native",
        (w),
        solver,
        packets,
        fuel,
        nominal,
        comparison,
        backend,
        evaluation
    )
}
