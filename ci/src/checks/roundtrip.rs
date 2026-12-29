//! Compare two cold compilations of a successful package. Keep the
//! comparison separate from the build consumed by the host program.
use super::warnings::{Invocation, Unit};
use super::{artifact::Stage, cases::Run, host::Build, source};
use kio_ci_scheduler::Work;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Output,
};

const DIRECT: &str = "__kio_roundtrip_target";
const PRIME: &str = "__kio_roundtrip_prime";

// A normal host build proves that the selected target works. A script
// can build a different package or deliberately reject the original.
pub(super) enum Comparison {
    Required(String),
    IfBuildable { package: String, status: u8 },
}

pub(super) enum ResultKind {
    Compared,
    Skipped(&'static str),
}

pub(super) fn check(
    work: &Work,
    run: &Run,
    source_dir: &Path,
    build: &Build,
    comparison: &Comparison,
    warnings: &Unit,
    check_declarations: bool,
) -> Result<ResultKind, String> {
    let (package, expected) = match comparison {
        Comparison::Required(name) => (name, None),
        Comparison::IfBuildable { package, status } => (package, Some(*status)),
    };
    let stage = Stage::create(
        &run.fixtures,
        source_dir,
        &run.scratch.work(),
        &format!("roundtrip-{}", build.target),
        build.ordinal,
    )?;
    let manifest = stage.0.join(format!("{package}.pkg.kio"));
    let mut prepare = source::command(&run.compiler, &stage.0);
    prepare
        .args(["debug", "kio-prime-roundtrip-package"])
        .arg(&manifest)
        .arg(build.target);
    let prepared = work.compiler_output(prepare)?;
    if expected == Some(11) && prepared.status.code() == Some(11) {
        return Ok(ResultKind::Skipped(
            "skip Kio′ comparison (expected manifest parse error)",
        ));
    }
    let prepared = success(prepared, "preparing Kio′ manifest")?;
    if prepared.stdout.is_empty() {
        if expected.is_some() {
            return Ok(ResultKind::Skipped(
                "skip Kio′ comparison (no matching target)",
            ));
        }
        return Err(format!(
            "no round-trip target for successful {} build",
            build.target
        ));
    }
    fs::write(&manifest, prepared.stdout).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let direct = stage.0.join(DIRECT);
    let emitted = stage.0.join(PRIME);
    for dir in [&direct, &emitted] {
        vacant(dir)?;
    }
    let compile = |targets: &[&str]| {
        let mut cmd = source::command(&run.compiler, &stage.0);
        cmd.args(["--no-cache", "build"])
            .args(targets)
            .args(["--package", package]);
        warnings.compile(work, run, cmd, Invocation::Direct(build.target))
    };
    // A failed combined build is a regression if the original host
    // target works independently. Never accept partial output as proof.
    let mut combined_failure = None;
    if expected.is_none_or(|status| status == 0) {
        let combined = compile(&[DIRECT, PRIME])?;
        if expected.is_none() || !matches!(combined.status.code(), Some(10..=16 | 20 | 30 | 40)) {
            success(combined, "combined direct and Kio′ build")?;
        } else {
            for dir in [&direct, &emitted] {
                if dir.try_exists().map_err(|e| e.to_string())? {
                    fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
            }
            combined_failure = Some(combined);
        }
    }
    if expected.is_some_and(|status| status != 0) || combined_failure.is_some() {
        let result = compile(&[DIRECT])?;
        if matches!(result.status.code(), Some(10..=16 | 20 | 30 | 40)) {
            return Ok(ResultKind::Skipped(
                "skip Kio′ comparison (direct build rejected)",
            ));
        }
        success(result, "direct build")?;
        if let Some(failure) = combined_failure {
            success(
                failure,
                "combined build failed after direct target succeeded",
            )?;
        }
        success(compile(&[PRIME])?, "emitting Kio′")?;
    }
    if check_declarations
        && let Some(declarations) = super::artifact::comparison_declarations(
            work,
            &run.compiler,
            &stage.0,
            DIRECT,
            build.target,
            build.baseline().expect("compiled comparison").name,
        )?
    {
        build.declarations(work, &stage.0, &declarations)?;
    }
    let tree = inventory(&direct)?;
    for (file, kind) in inventory(&emitted)? {
        if kind == Kind::File && is_module(&file) {
            let path = emitted.join(&file);
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            kio_prime_check::parse_module(&text)
                .map_err(|e| format!("invalid emitted Kio′ module {}: {e}", file.display()))?;
        }
    }
    let recompiled = emitted.join(DIRECT);
    vacant(&recompiled)?;
    let mut cmd = source::command(run.prime(), &emitted);
    cmd.args(["--no-cache", "build"]);
    for warning in [
        "unused-binding",
        "unused-import",
        "unused-private-declaration",
        "unused-scoped-declaration",
    ] {
        cmd.args(["--ignore-warning", warning]);
    }
    cmd.args([DIRECT, "--package", package]);
    success(
        warnings.compile(work, run, cmd, Invocation::Emitted(build.target))?,
        "kio-prime build",
    )?;
    let mut other = inventory(&recompiled)?;
    for (path, kind) in tree {
        if other.remove(&path) != Some(kind) {
            return Err(format!(
                "missing or different kind of Kio′ output: {}",
                path.display()
            ));
        }
        if kind == Kind::File
            && !identical(&direct.join(&path), &recompiled.join(&path))
                .map_err(|e| format!("comparing {}: {e}", path.display()))?
        {
            return Err(format!("Kio′ output differs at {}", path.display()));
        }
    }
    if let Some(path) = other.keys().next() {
        return Err(format!("extra Kio′ output at {}", path.display()));
    }
    Ok(ResultKind::Compared)
}

fn success(result: Output, step: &str) -> Result<Output, String> {
    if result.status.success() {
        Ok(result)
    } else {
        Err(format!(
            "{step} failed ({})\n{}{}",
            result.status,
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        ))
    }
}

fn vacant(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(_) => Err(format!("pre-existing round-trip path {}", path.display())),
    }
}

fn is_module(path: &Path) -> bool {
    !path.starts_with("out") && crate::corpus::is_module_file(path)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    File,
    Directory,
}

fn inventory(root: &Path) -> Result<BTreeMap<PathBuf, Kind>, String> {
    fn scan(root: &Path) -> io::Result<BTreeMap<PathBuf, Kind>> {
        if !root.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("expected directory, found file or link"));
        }
        let mut entries = BTreeMap::new();
        let mut pending = vec![PathBuf::new()];
        while let Some(dir) = pending.pop() {
            for item in fs::read_dir(root.join(dir.as_path()))? {
                let item = item?;
                let path = dir.join(item.file_name());
                let kind = item.file_type()?;
                if kind.is_dir() {
                    pending.push(path.clone());
                    entries.insert(path, Kind::Directory);
                } else if kind.is_file() {
                    entries.insert(path, Kind::File);
                } else {
                    return Err(io::Error::other(format!(
                        "unexpected link or special file at {}",
                        path.display()
                    )));
                }
            }
        }
        Ok(entries)
    }
    scan(root).map_err(|e| format!("cannot inspect {}: {e}", root.display()))
}

fn identical(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left = fs::File::open(left)?;
    let mut right = fs::File::open(right)?;
    let mut a = [0; 16384];
    let mut b = [0; 16384];
    loop {
        let size = left.read(&mut a)?;
        if size == 0 {
            return Ok(right.read(&mut b)? == 0);
        }
        if let Err(error) = right.read_exact(&mut b[..size]) {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                return Ok(false);
            }
            return Err(error);
        }
        if a[..size] != b[..size] {
            return Ok(false);
        }
    }
}
