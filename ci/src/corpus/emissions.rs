//! Validate every emissions bucket before selecting cases. A passing
//! artifact-shape assertion cannot stand in for a public host client.
use super::{Stderr, metadata, package::target, read};
use crate::toolchain::CATALOG;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub(crate) type Inventory = BTreeMap<&'static str, Vec<PathBuf>>;

fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files = entries
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    files.sort();
    Ok(files)
}

fn name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("invalid name: {}", path.display()))
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn roster(specs: &Path) -> Result<(), String> {
    let mut expected = BTreeSet::new();
    for host in CATALOG.0 {
        if !expected.insert(host.name) {
            return Err(format!("duplicate emissions roster entry: {}", host.name));
        }
    }
    for file in files(specs)? {
        if let Some(id) = name(&file)?.strip_suffix(".md")
            && file.is_file()
            && id != "README"
            && !expected.remove(id)
        {
            return Err(format!("backend spec has no emissions roster entry: {id}"));
        }
    }
    if let Some(id) = expected.first() {
        return Err(format!("emissions roster entry has no backend spec: {id}"));
    }
    Ok(())
}

pub(crate) fn inventory(root: &Path, specs: &Path) -> Result<Inventory, String> {
    roster(specs)?;
    if !directory(root) {
        return Err(format!(
            "missing emissions corpus directory: {}",
            root.display()
        ));
    }
    for entry in files(root)? {
        let id = name(&entry)?;
        if id != "README.md" && CATALOG.get(id).is_none() {
            return Err(format!("unknown corpus-root entry: {id}"));
        }
    }
    let mut inventory = Inventory::new();
    for host in CATALOG.0 {
        let id = host.name;
        let bucket = root.join(id);
        if !directory(&bucket) {
            return Err(format!("missing backend bucket: {id}"));
        }
        let cases = files(&bucket)?;
        if cases.is_empty() {
            return Err(format!("{id} must contain at least one emissions case"));
        }
        let mut client = false;
        for case in &cases {
            let leaf = name(case)?;
            if !leaf
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                return Err(format!("{id}/{leaf} is not a conventional case name"));
            }
            if !directory(case) {
                return Err(format!("{id}/{leaf} must be a real case directory"));
            }
            let kind = validate(case, id).map_err(|e| format!("{id}/{leaf}: {e}"))?;
            client |= kind == Subject::HostInterface;
        }
        if !client {
            return Err(format!(
                "{id} must contain at least one HOST_INTERFACE case"
            ));
        }
        inventory.insert(id, cases);
    }
    Ok(inventory)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Subject {
    HostInterface,
    ArtifactShape,
}

fn subject(case: &Path) -> Result<Subject, String> {
    let mut kind = None;
    for (file, subject) in [
        ("HOST_INTERFACE", Subject::HostInterface),
        ("ARTIFACT_SHAPE", Subject::ArtifactShape),
    ] {
        let path = case.join(file);
        if let Some(meta) = metadata(&path)? {
            if !meta.is_file() || meta.len() != 0 {
                return Err(format!("{file} must be an empty regular file"));
            }
            if kind.replace(subject).is_some() {
                return Err(
                    "expected exactly one empty HOST_INTERFACE or ARTIFACT_SHAPE marker".into(),
                );
            }
        }
    }
    let host = case.join("host");
    match kind {
        Some(Subject::HostInterface) if !directory(&host) => {
            Err("HOST_INTERFACE must contain host/".into())
        }
        Some(Subject::ArtifactShape) if host.exists() => {
            Err("ARTIFACT_SHAPE must not contain host/".into())
        }
        Some(kind) => Ok(kind),
        None => Err("expected exactly one empty HOST_INTERFACE or ARTIFACT_SHAPE marker".into()),
    }
}

fn validate(case: &Path, id: &str) -> Result<Subject, String> {
    let work = case.join("workdir");
    let mut pending = vec![case.to_owned()];
    let mut roots = vec![];
    let mut nested = vec![];
    while let Some(dir) = pending.pop() {
        for path in files(&dir)? {
            let kind = path
                .symlink_metadata()
                .map_err(|e| format!("{}: {e}", path.display()))?
                .file_type();
            if kind.is_symlink() {
                return Err("must not contain symlinks".into());
            }
            if kind.is_dir() {
                if path.file_name().is_some_and(|n| n == "out") {
                    return Err("must not contain an out/ tree".into());
                }
                pending.push(path);
            } else if kind.is_file()
                && dir.starts_with(&work)
                && path.as_os_str().as_encoded_bytes().ends_with(b".pkg.kio")
            {
                if dir == work {
                    roots.push(path)
                } else {
                    nested.push(path)
                }
            }
        }
    }
    let kind = subject(case)?;
    let run = case.join("run.sh");
    if !matches!(super::Mode::read(case), Ok(super::Mode::HostScript)) {
        return Err("must use run.sh only".into());
    }
    if case.join("KNOWN_FAILING").exists() {
        return Err("must not carry KNOWN_FAILING".into());
    }
    if !case.join("expected.stdout").is_file() {
        return Err("missing expected.stdout".into());
    }
    if !fs::read_to_string(case.join("expected.exit")).is_ok_and(|s| s.trim() == "0") {
        return Err("expected.exit must contain exactly 0".into());
    }
    Stderr::load(case)
        .map_err(|e| format!("expected exactly one expected.stderr policy file: {e}"))?;
    let [root] = roots.as_slice() else {
        return Err("expected exactly one root workdir/*.pkg.kio".into());
    };
    let build = manifest(&read(root)?, id).map_err(|e| format!("root manifest {e}"))?;
    if build == Build::All && kind != Subject::HostInterface {
        return Err("only HOST_INTERFACE can compare multiple targets".into());
    }
    script(&read(&run)?, build)?;
    for path in nested {
        if kind != Subject::HostInterface {
            return Err("nested manifests are allowed only for HOST_INTERFACE".into());
        }
        let nested_build = manifest(&read(&path)?, id)
            .map_err(|e| format!("nested manifest {} {e}", path.display()))?;
        if nested_build != Build::Bucket {
            return Err(format!(
                "nested manifest {} must have one target",
                path.display()
            ));
        }
    }
    Ok(kind)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Build {
    Bucket,
    All,
}

// Emissions require a target named after the backend, even in a comparison. The compiler
// checks the options and separation of output directories when building.
fn target_name(pair: &str) -> Result<String, String> {
    let (_, literal) = pair
        .split_once(',')
        .ok_or("expected a named target header")?;
    let mut labels = serde_json::Deserializer::from_str(literal).into_iter::<String>();
    let label = labels
        .next()
        .and_then(Result::ok)
        .ok_or("expected a quoted target name")?;
    if !literal[labels.byte_offset()..]
        .trim_start()
        .strip_prefix(')')
        .is_some_and(|s| s.trim_start().starts_with('{'))
    {
        return Err("expected a named target header".into());
    }
    Ok(label)
}

fn manifest(source: &str, id: &str) -> Result<Build, String> {
    let mut names = BTreeSet::new();
    for header in source.lines().filter_map(target) {
        if header.backend != id {
            return Err(format!("target must be {id} (found {})", header.backend));
        }
        let name = match header.named {
            Some(pair) => target_name(pair)?,
            None => id.to_owned(),
        };
        if !names.insert(name) {
            return Err("duplicate target name".into());
        }
    }
    if !names.contains(id) {
        return Err("one target name must match the backend".into());
    }
    Ok(if names.len() == 1 {
        Build::Bucket
    } else {
        Build::All
    })
}

fn script(text: &str, build: Build) -> Result<(), String> {
    if text.contains("KIO_RUNNER") {
        return Err("must not use a KIO runner".into());
    }
    if text
        .lines()
        .any(|line| line.split_ascii_whitespace().next() == Some("trap"))
    {
        return Err("leave cleanup to the runner".into());
    }
    let cd = if text.lines().any(|line| line == "scratch=$PWD") {
        r#"cd "$scratch/workdir""#
    } else if text.lines().any(|line| line == "scratch=$PWD/workdir") {
        r#"cd "$scratch""#
    } else {
        return Err("must use the runner's private copy".into());
    };
    if !text.lines().any(|line| line.trim_start() == cd) {
        return Err("must directly enter the copied workdir".into());
    }
    let (command, requirement) = match build {
        Build::Bucket => (
            r#""${KIO_BIN:?}" build "${KIO_TARGET:?}""#,
            "must directly build KIO_TARGET with KIO_BIN",
        ),
        Build::All => (
            r#""${KIO_BIN:?}" build"#,
            "must build all targets with KIO_BIN",
        ),
    };
    if !text.lines().any(|line| line.trim_start() == command) {
        return Err(requirement.into());
    }
    Ok(())
}
