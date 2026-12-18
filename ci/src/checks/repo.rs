//! Repository checks use the same input boundaries as their CI jobs.
pub(super) mod blog;
pub(super) mod dependencies;
pub(super) mod dynamic;
pub(super) mod manifests;
pub(super) mod references;
pub(super) mod stability;
pub(super) mod tools;
use super::Verdict;
use crate::git::path as git_path;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn git_files(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_ls(root, "ls-files", args)
}

fn git_ls(root: &Path, subcommand: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args([subcommand, "-z"])
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git {subcommand}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {subcommand} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    Ok(output.stdout)
}

pub(super) fn paths(root: &Path, args: &[&str]) -> Result<Vec<PathBuf>, String> {
    git_paths(root, "ls-files", args)
}

fn git_paths(root: &Path, subcommand: &str, args: &[&str]) -> Result<Vec<PathBuf>, String> {
    git_ls(root, subcommand, args)?
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(git_path)
        .collect()
}

fn report(summary: String, errors: Vec<String>) -> Verdict {
    if errors.is_empty() {
        Ok(summary)
    } else {
        Err(errors.join("\n"))
    }
}

pub(super) fn emissions(root: &Path) -> Verdict {
    let corpus = std::env::var_os("KIO_EMISSIONS_CORPUS_ROOT")
        .filter(|s| !s.is_empty())
        .map_or_else(|| root.join("test-data/emissions"), PathBuf::from);
    stability::check_backend_pages(root)?;
    let cases = crate::corpus::emissions::inventory(&corpus)?;
    let total = cases.values().map(Vec::len).sum::<usize>();
    Ok(format!(
        "checked {total} emission cases for {} backends",
        cases.len()
    ))
}

pub(super) fn instructions(root: &Path) -> Verdict {
    // Reserve 8 KiB for global instructions and framing.
    const LIMIT: u64 = 24 * 1024;
    let mut sizes = BTreeMap::<PathBuf, u64>::new();
    for path in paths(
        root,
        &[
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            ":(glob)**/AGENTS.md",
            ":(glob)**/AGENTS.override.md",
        ],
    )? {
        let meta = match root.join(&path).metadata() {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        // Removing an override must leave enough room for the ordinary file.
        let size = sizes.entry(path.parent().unwrap().to_owned()).or_default();
        *size = (*size).max(meta.len());
    }
    let mut largest = 0;
    let mut errors = Vec::new();
    for dir in sizes.keys() {
        let total = dir
            .ancestors()
            .filter_map(|ancestor| sizes.get(ancestor).copied())
            .filter(|&size| size > 0)
            .reduce(|sum, len| sum + 2 + len)
            .unwrap_or(0);
        largest = largest.max(total);
        if total > LIMIT {
            let dir = if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            };
            errors.push(format!(
                "{}: instruction chain uses {total} bytes (limit {LIMIT})",
                dir.display()
            ));
        }
    }
    report(
        format!("Largest repository instruction chain: {largest} bytes (limit {LIMIT})"),
        errors,
    )
}

fn decimal(value: &str) -> Option<&str> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest = value.trim_start_matches('0');
    Some(if rest.is_empty() { "0" } else { rest })
}

pub(super) fn buckets(root: &Path) -> Verdict {
    let files = paths(
        root,
        &[
            "--cached",
            "--",
            ":(glob)test-data/goldens/**/expected.exit",
        ],
    )?;
    if files.is_empty() {
        return Err("no tracked golden exit codes".into());
    }
    let mut errors = Vec::new();
    for file in &files {
        let bucket = file
            .strip_prefix("test-data/goldens")
            .ok()
            .and_then(|p| p.iter().next())
            .and_then(|p| p.to_str())
            .ok_or_else(|| format!("invalid bucket for {}", file.display()))?;
        let prefix = bucket.split(|c: char| !c.is_ascii_digit()).next().unwrap();
        if prefix.is_empty() {
            errors.push(format!(
                "{}: bucket {bucket:?} has no NN exit-code prefix",
                file.display()
            ));
            continue;
        }
        // This tier checks the exit code of each executed program.
        if bucket == crate::corpus::RUNTIME_EXIT {
            continue;
        }
        let text =
            fs::read_to_string(root.join(file)).map_err(|e| format!("{}: {e}", file.display()))?;
        let value: String = text
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if decimal(prefix) != decimal(&value) {
            errors.push(format!(
                "{}: expected.exit={value} but bucket prefix is {prefix}",
                file.display()
            ));
        }
    }
    report(format!("checked {} golden exit codes", files.len()), errors)
}

fn header(text: &str, name: &str) -> Vec<String> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return vec!["missing opening ---".into()];
    }
    let mut fields = BTreeMap::<&str, Vec<&str>>::new();
    for line in lines {
        if line == "---" {
            let mut errors = Vec::new();
            for field in ["name", "description", "allowed-tools"] {
                match fields.get(field).map(Vec::as_slice) {
                    None => errors.push(format!("missing required field: {field}")),
                    Some([""]) => errors.push(format!("empty field: {field}")),
                    Some([value]) if field == "name" && *value != name => {
                        errors.push(format!("name {value:?} does not match directory {name:?}"))
                    }
                    Some([_]) => {}
                    Some(_) => errors.push(format!("repeated field: {field}")),
                }
            }
            return errors;
        }
        if let Some((key, value)) = line.split_once(':') {
            fields.entry(key).or_default().push(value.trim_start());
        }
    }
    vec!["missing closing ---".into()]
}

pub(super) fn skills(root: &Path) -> Verdict {
    let base = root.join("ai/skills");
    let mut errors = Vec::new();
    let mut count = 0;
    let entries = fs::read_dir(&base)
        .map_err(|e| format!("no skill files readable under {}: {e}", base.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let path = entry.path().join("SKILL.md");
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        count += 1;
        for reason in header(&text, &entry.file_name().to_string_lossy()) {
            errors.push(format!("{}: {reason}", path.display()));
        }
    }
    if count == 0 {
        return Err("no skill files under ai/skills".into());
    }
    errors.sort();
    report(format!("checked {count} skill headers"), errors)
}
