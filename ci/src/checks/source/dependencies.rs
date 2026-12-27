//! Regenerate local packages in dependency order, then compare every
//! declared tree, including roots which no longer exist after the fetch.
use super::fetch;
use kio_ci_scheduler::Work;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(in crate::checks) fn dependency_trees(package: &Path, name: &str) -> [PathBuf; 2] {
    ["deps/orig", "deps/remapped"].map(|root| package.join(root).join(name))
}

pub(super) struct Trees {
    roots: BTreeSet<PathBuf>,
    pub(super) packages: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
}

impl Trees {
    pub(super) fn discover(root: &Path) -> io::Result<Self> {
        let mut roots = BTreeSet::new();
        let mut packages = BTreeMap::new();
        let mut pending = vec![root.to_owned()];
        while let Some(dir) = pending.pop() {
            for item in fs::read_dir(&dir)? {
                let item = item?;
                let kind = item.file_type()?;
                if kind.is_dir() {
                    pending.push(item.path());
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let name = item.file_name();
                let Some(local) = name.to_str().and_then(|s| s.strip_suffix(".dep.kio")) else {
                    continue;
                };
                if local.is_empty() || matches!(local, "." | "..") {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("invalid dependency name {name:?}"),
                    ));
                }
                roots.extend(dependency_trees(&dir, local));
                include(&mut packages, &item.path())?;
            }
        }
        Ok(Self { roots, packages })
    }
}

pub(in crate::checks) fn local_path(line: &str) -> Option<&str> {
    let path = line.trim().strip_prefix("path")?.trim_start();
    let path = path
        .strip_suffix(';')
        .unwrap_or(path)
        .trim_end()
        .strip_prefix('"')?
        .strip_suffix('"')?;
    (!path.is_empty() && !path.contains('"')).then_some(path)
}

pub(super) fn include(
    packages: &mut BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    file: &Path,
) -> io::Result<()> {
    let dir = file.parent().expect("dependency inside package");
    let edges = packages.entry(dir.canonicalize()?).or_default();
    for source in fs::read_to_string(file)?.lines().filter_map(local_path) {
        let source = dir.join(source);
        if source.try_exists()? && source.is_file() {
            edges.insert(source.parent().expect("package path").canonicalize()?);
        }
    }
    Ok(())
}

pub(super) fn order(
    mut pending: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
) -> Result<Vec<PathBuf>, String> {
    let mut ordered = Vec::new();
    while !pending.is_empty() {
        let ready = pending
            .iter()
            .filter(|(_, edges)| edges.iter().all(|p| !pending.contains_key(p)))
            .map(|(dir, _)| dir.clone())
            .collect::<Vec<_>>();
        if ready.is_empty() {
            let paths = pending
                .keys()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>();
            return Err(format!(
                "dependency cycle among materialized packages: {}",
                paths.join(", ")
            ));
        }
        for dir in ready {
            pending.remove(&dir);
            ordered.push(dir);
        }
    }
    Ok(ordered)
}

pub(super) fn check(work: &Work, compiler: &Path, dir: &Path) -> Result<(), String> {
    let trees = Trees::discover(dir)
        .map_err(|e| format!("dependency discovery in {}: {e}", dir.display()))?;
    if trees.roots.is_empty() {
        return Ok(());
    }
    for package in order(trees.packages)? {
        fetch(work, compiler, &package)?;
    }
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args(["--literal-pathspecs", "status", "--porcelain", "--"]);
    for root in trees.roots {
        cmd.arg(root.strip_prefix(dir).expect("tree under workdir"));
    }
    let status = work.output(cmd)?;
    if !status.status.success() {
        return Err(format!(
            "cannot compare dependency trees with Git ({}): {}",
            status.status,
            String::from_utf8_lossy(&status.stderr)
        ));
    }
    if !status.stdout.is_empty() {
        return Err(format!(
            "committed dependency trees differ after kio dep fetch:\n{}",
            String::from_utf8_lossy(&status.stdout)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_dependency_trees_are_compared_even_if_one_disappears() {
        let directory = crate::checks::artifact::Stage(
            crate::scratch::new_directory(&std::env::temp_dir(), "kio-deps-").unwrap(),
        );
        let root = &directory.0;
        fs::write(root.join("shop.pkg.kio"), "pkg shop;\n").unwrap();
        fs::write(
            root.join("money.dep.kio"),
            "dep money;\nsource { path \"../money.pkg.kio\"; }\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("deps/orig/money")).unwrap();
        let trees = Trees::discover(root).unwrap();
        assert_eq!(
            trees.roots,
            BTreeSet::from([
                root.join("deps/orig/money"),
                root.join("deps/remapped/money")
            ])
        );
    }

    #[test]
    fn dependencies_before_consumers_and_cycles_before_writes() {
        assert_eq!(
            local_path(" path \"../source/package.pkg.kio\"; "),
            Some("../source/package.pkg.kio")
        );
        assert_eq!(local_path("path \"a b\""), Some("a b"));
        assert_eq!(local_path("other_path \"wrong\";"), None);
        let chain = BTreeMap::from([
            (PathBuf::from("a"), BTreeSet::from(["m".into()])),
            (PathBuf::from("m"), BTreeSet::from(["z".into()])),
            (PathBuf::from("z"), BTreeSet::from(["external".into()])),
        ]);
        assert_eq!(
            order(chain.clone()).unwrap(),
            ["z", "m", "a"].map(PathBuf::from)
        );
        let mut cycle = chain;
        cycle.get_mut(Path::new("z")).unwrap().insert("m".into());
        assert!(order(cycle).unwrap_err().contains("cycle"));
    }
}
