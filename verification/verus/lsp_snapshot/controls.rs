//! Exercise the production editor guards directly with independent native cases.
use super::{Subject, fingerprint, method};
use crate::{Result, once, split, unique};
use std::{fs, process::Command};

pub(super) fn run(subject: &Subject, state: &str, snapshot: &str, worker: &str) -> Result {
    let rev = Command::new("git")
        .current_dir(&subject.dir)
        .args(["rev-parse", "HEAD"])
        .output()?;
    if !rev.status.success() {
        return Err("cannot identify production revision".into());
    }
    println!(
        "Production revision: {}",
        String::from_utf8(rev.stdout)?.trim()
    );
    println!("Whole state.rs SHA256: {}", fingerprint(state));
    println!("Whole snapshot.rs SHA256: {}", fingerprint(snapshot));
    retained_sources(subject, state, snapshot)?;
    scheduling(subject, worker, snapshot)
}

fn retained_sources(subject: &Subject, state: &str, snapshot: &str) -> Result {
    let work = &subject.work;
    fs::write(
        work.join("snapshot.rs"),
        format!(
            "{snapshot}{}",
            "\n// Supplies exactly assigned IDs without linking the worker allocator.\nimpl SnapshotId {\n    pub(crate) fn from_pilot(id: u64) -> Self { Self(id) }\n}\n"
        ),
    )?;
    fs::write(
        work.join("harness.rs"),
        subject.template("native_harness.rs")?,
    )?;
    let extract = |name: &str| method(state, name, "(?:pub )?");
    let owner = format!(
        "use super::*;\nimpl OpenDocument {{\n{}\n{}\n}}\nimpl StoredAnalysis {{\n{}\n{}\n{}\n{}\n}}\nimpl ServerState {{\n{}\n{}\n",
        extract("version")?,
        extract("text")?,
        extract("snapshot")?,
        extract("analysis")?,
        extract("declared_root")?,
        extract("manifest_path")?,
        extract("document")?,
        extract("entry_covers_uri")?
    );
    let original = once(
        extract("entry_sources_are_current")?,
        "    fn ",
        "    pub(super) fn ",
    )?;
    let (first, _) = split(
        &original,
        "            && entry.snapshot.versions().iter().all(",
    )?;
    let site = "            && open_sources.iter().all(";
    let (second, rest) = split(&original, site)?;
    if first.len() >= second.len() {
        return Err("source checks out of order".into());
    }
    for (name, entry) in [
        ("original", original.clone()),
        (
            "lost_package_boundary",
            once(&original, "root.starts_with(owner)", "true")?,
        ),
        ("missing_open_to_saved", format!("{second}    }}")),
        ("missing_saved_to_open", format!("{first}{site}{rest}")),
    ] {
        fs::write(work.join("owner.rs"), format!("{owner}{entry}\n}}\n"))?;
        run_native(
            subject,
            name,
            "harness.rs",
            &["retained metadata disagrees with the source-authority cases"],
        )?;
    }
    Ok(())
}

fn scheduling(subject: &Subject, worker: &str, snapshot: &str) -> Result {
    let block = |start: &str| -> Result<_> {
        Ok(unique(worker, &format!(r"(?ms)^{start}.*?^\}}"))?
            .get(0)
            .unwrap()
            .as_str())
    };
    let scheduler = format!(
        "use std::path::PathBuf;\nuse super::*;\n\n#[derive(Debug, Clone, PartialEq, Eq)]\n{}\n\n#[derive(Clone)]\n{}\n\n{}\n\n{}\n\n{}",
        block(r"pub struct FocusedAnalysis \{")?,
        block(r"struct CancellationEntry \{")?,
        block(r"impl CancellationEntry \{")?,
        block(r"fn requests_substitute\(")?,
        subject.template("scheduling_harness.rs")?
    );
    fs::write(
        subject.work.join("cancel.rs"),
        subject.source("lsp/cancel.rs")?,
    )?;
    fs::write(
        subject.work.join("control.rs"),
        r#"#![allow(dead_code)]
extern crate self as lsp_types;
pub type Uri = u8;
mod cancel;
mod schedule;
mod snapshot;
use cancel::CancellationToken;
use snapshot::{Snapshot, SnapshotIdGen};
fn main() { schedule::check(); }
"#,
    )?;
    let check = |name: &str, scheduler: &str, snapshot: &str| {
        fs::write(subject.work.join("snapshot.rs"), snapshot)?;
        fs::write(subject.work.join("schedule.rs"), scheduler)?;
        run_native(
            subject,
            name,
            "control.rs",
            &["foreground lease disagrees", "substitution disagrees"],
        )
    };
    check("original", &scheduler, snapshot)?;
    for (name, old, new) in [
        (
            "ignored_root",
            "&& self.package_root == request.package_root",
            "",
        ),
        ("ignored_focus", "&& self.focus == request.focus", ""),
        ("canceled_work", "!self.token.is_cancelled()", "true"),
        (
            "cross_root_replacement",
            "left.package_root == right.package_root && ",
            "",
        ),
    ] {
        check(name, &once(&scheduler, old, new)?, snapshot)?;
    }
    let mutant = once(
        snapshot,
        "&& self.editor_revision == other.editor_revision",
        "",
    )?;
    check("ignored_generation", &scheduler, &mutant)
}

fn run_native(subject: &Subject, name: &str, src: &str, reasons: &[&str]) -> Result {
    let path = subject
        .work
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new("rustc");
    if src == "harness.rs" {
        cmd.arg("-Awarnings");
    }
    if !cmd
        .current_dir(&subject.work)
        .args(["--edition", "2024", src, "-o"])
        .arg(&path)
        .status()?
        .success()
    {
        return Err(format!("could not compile {src} for {name}").into());
    }
    let out = Command::new(path).output()?;
    let errors = String::from_utf8(out.stderr)?;
    let ok = if name == "original" {
        out.status.success()
    } else {
        out.status.code() == Some(101) && reasons.iter().any(|r| errors.contains(r))
    };
    if !ok {
        return Err(format!(
            "{src} {name}: unexpected control result ({})\n{errors}",
            out.status
        )
        .into());
    }
    Ok(())
}
