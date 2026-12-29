//! Validate the complete contribution tree before reading case controls
//! or narrowing the request to a single reviewed example.
use super::{Index, Mode, Stderr, read};
use std::{fs, path::Path};

const CONTROLS: &[&str] = &[
    "README.md",
    "run.args",
    "run.sh",
    "run.test-only",
    "expected.stdout",
    "expected.exit",
    "expected.stderr",
    "expected.stderr.ignore",
    "expected.stderr.grep",
    "expected.warnings.json",
    "input.stdin",
    "IS_KIO_PRIME",
    "KNOWN_FAILING",
];

fn valid(name: &str) -> bool {
    let Some((owner, issue)) = name.rsplit_once('-') else {
        return false;
    };
    !owner.is_empty()
        && !owner.starts_with('-')
        && owner
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !issue.is_empty()
        && issue.bytes().all(|b| b.is_ascii_digit())
}

fn files(dir: &Path) -> Result<Vec<fs::DirEntry>, String> {
    let mut list = fs::read_dir(dir)
        .and_then(|entries| entries.collect::<Result<Vec<_>, _>>())
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    list.sort_by_key(|e| e.file_name());
    Ok(list)
}

fn regular(path: &Path) -> Result<fs::Metadata, String> {
    let meta = path
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("expected a regular file at {}", path.display()));
    }
    Ok(meta)
}

fn validate(dir: &Path) -> Result<(), String> {
    for file in files(dir)? {
        let ty = file.file_type().map_err(|e| e.to_string())?;
        let name = file.file_name();
        if ty.is_dir() && name == "workdir" {
            continue;
        }
        if !ty.is_file() || !name.to_str().is_some_and(|n| CONTROLS.contains(&n)) {
            return Err(format!("unexpected entry {}", file.path().display()));
        }
        if matches!(name.to_str(), Some("KNOWN_FAILING" | "run.test-only"))
            && regular(&file.path())?.len() != 0
        {
            return Err(format!("{} must be an empty marker", name.display()));
        }
    }
    for control in ["README.md", "expected.exit", "expected.stdout"] {
        regular(&dir.join(control))?;
    }
    if read(&dir.join("expected.exit"))?.trim() != "0" {
        return Err("expected.exit must contain exactly 0".into());
    }
    let mode = Mode::read(dir)?;
    Stderr::load(dir)?;
    let library = mode == Mode::TestOnly;
    if library && dir.join("input.stdin").exists() {
        return Err("a library does not run a program and cannot use input.stdin".into());
    }
    if library && super::prime_marker(dir)? {
        return Err("a contributed library needs equiv laws, unavailable with IS_KIO_PRIME".into());
    }
    let workdir = dir.join("workdir");
    let src = workdir.join("src");
    let output = workdir.join("out");
    let mut pending = vec![workdir.clone()];
    let mut package = false;
    let mut law = false;
    while let Some(current) = pending.pop() {
        let generated = current.starts_with(&output);
        for entry in files(&current)? {
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            let path = entry.path();
            if ty.is_dir() {
                pending.push(path);
                continue;
            }
            if ty.is_file() && entry.file_name().as_encoded_bytes().ends_with(b".dep.kio") {
                return Err(format!(
                    "contributions must be self-contained: {}",
                    path.display()
                ));
            }
            if generated {
                continue;
            }
            if !ty.is_file() || path.extension().is_none_or(|e| e != "kio") {
                return Err(format!(
                    "expected a regular .kio source at {}",
                    path.display()
                ));
            }
            let name = entry.file_name();
            package |= current == workdir && name.as_encoded_bytes().ends_with(b".pkg.kio");
            if !current.starts_with(&src)
                || !super::is_module_file(&path)
                || super::module_path(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?
                    .is_none_or(|(owner, _)| owner != workdir)
            {
                continue;
            }
            let source = read(&path)?;
            if !library
                && !dir.join("input.stdin").is_file()
                && super::castle::mentions_reader(&source)
                    .map_err(|e| format!("{}: {e}", path.display()))?
            {
                return Err("declares read_ascii_line() but has no input.stdin fixture".into());
            }
            for line in source.lines() {
                law |= line
                    .trim_start()
                    .strip_prefix("equiv")
                    .is_some_and(|rest| rest.starts_with(char::is_whitespace));
            }
        }
    }
    if !package {
        return Err("no package file at the top of workdir/".into());
    }
    if library && !law {
        return Err("a library requires an equiv law".into());
    }
    Ok(())
}

impl Index {
    pub fn validate_contributions(&self) -> Result<(), String> {
        regular(&self.root.join("README.md"))?;
        for entry in files(&self.root)? {
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_symlink() {
                return Err(format!("contribution symlink: {}", entry.path().display()));
            }
            if !ty.is_dir() {
                continue;
            }
            let dir = entry.path();
            if !entry.file_name().to_str().is_some_and(valid) {
                return Err(format!(
                    "{}: expected <github-username>-<issue-number>, lowercase",
                    dir.display()
                ));
            }
            validate(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        if let Some(dir) = self
            .paths()
            .find(|p| p.parent() != Some(self.root.as_path()))
        {
            return Err(format!("unexpected case root {}", dir.display()));
        }
        Ok(())
    }
}
