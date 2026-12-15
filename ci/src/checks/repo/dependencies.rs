//! Check tracked dependency trees from one immutable Git snapshot.
//! The source check separately regenerates and compares their contents.
use super::{Verdict, git_paths, report};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn exempt(root: &Path, dir: &Path) -> bool {
    let marker = "SKIP_DEP_MATERIALIZED";
    root.join(dir).join(marker).is_file()
        || dir
            .ancestors()
            .filter(|p| p.file_name().is_some_and(|n| n == "workdir"))
            .last()
            .and_then(Path::parent)
            .is_some_and(|case| root.join(case).join(marker).is_file())
}

fn snapshot(root: &Path) -> Result<Vec<PathBuf>, String> {
    git_paths(
        root,
        "ls-tree",
        &["-r", "--name-only", "HEAD", "--", "test-data/"],
    )
}

pub(in crate::checks) fn committed_manifests(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut manifests = Vec::new();
    let scope = root
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join("test-data");
    for path in snapshot(root)? {
        if path.as_os_str().as_encoded_bytes().ends_with(b".dep.kio")
            && !exempt(root, path.parent().expect("path inside test-data"))
        {
            let file = root.join(path);
            let metadata = file
                .symlink_metadata()
                .map_err(|e| format!("{}: {e}", file.display()))?;
            if !metadata.is_file()
                || !file
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .starts_with(&scope)
            {
                return Err(format!(
                    "invalid committed dependency path {}",
                    file.display()
                ));
            }
            manifests.push(file);
        }
    }
    Ok(manifests)
}

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let files = snapshot(root)?;
    let tracked: BTreeSet<_> = files.iter().map(|f| f.as_path()).collect();
    let dirs: BTreeSet<_> = tracked
        .iter()
        .filter(|file| file.as_os_str().as_encoded_bytes().ends_with(b".dep.kio"))
        .filter_map(|file| file.parent())
        .collect();
    let mut errors = Vec::new();
    for dir in &dirs {
        let base = root.join(dir);
        let skip = exempt(root, dir);
        let ignore = dir.join(".gitignore");
        let rules = if tracked.contains(ignore.as_path()) {
            fs::read_to_string(root.join(&ignore))
                .map_err(|e| format!("{}: {e}", ignore.display()))?
        } else {
            String::new()
        };
        let entries = fs::read_dir(&base).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let name = entry.map_err(|e| e.to_string())?.file_name();
            let Some(local) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".dep.kio"))
                .filter(|s| !s.starts_with('.'))
            else {
                continue;
            };
            if rules.lines().any(|s| s.strip_suffix('/') == Some(local)) {
                errors.push(format!(
                    "{} still ignores the materialized tree {local}/",
                    ignore.display()
                ));
            }
            if !skip {
                let tree = dir.join(local);
                // Path ordering compares whole components. The first path
                // strictly after the directory must be one of its children.
                use std::ops::Bound::{Excluded, Unbounded};
                if !tracked
                    .range::<Path, _>((Excluded(tree.as_path()), Unbounded))
                    .next()
                    .is_some_and(|p| p.starts_with(&tree))
                {
                    errors.push(format!(
                        "no committed materialized tree under {}/",
                        tree.display()
                    ));
                }
            }
        }
    }
    errors.sort();
    report(
        format!("checked {} dependency-bearing directories", dirs.len()),
        errors,
    )
}
