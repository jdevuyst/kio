//! Check the reference modules covered by the golden dependency contract.
//! Re-rooted dependencies can have the same basename as a reference module.
use super::{Verdict, git_files, git_path, report};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

const MODULES: &[&str] = &[
    "macro_util.kio",
    "algebraic_macros.kio",
    "spine_macros.kio",
    "match.kio",
    "derive.kio",
];

fn link_to_macros(path: &Path, library: &str) -> io::Result<bool> {
    // With core.symlinks=false Git writes the link target as file contents.
    // Read that file only for a link recorded in the index.
    let bytes = if path.symlink_metadata()?.is_symlink() {
        fs::read_link(path)?.into_os_string().into_encoded_bytes()
    } else {
        fs::read(path)?
    };
    let directory = library.rsplit('/').next().expect("POC directory name");
    let parts = bytes.split(|&b| b == b'/' || b == b'\\');
    let mut previous = false;
    for part in parts.filter(|s| !s.is_empty() && *s != b".") {
        if previous && part == b"workdir" {
            return Ok(true);
        }
        previous = part == directory.as_bytes();
    }
    Ok(false)
}

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let libraries = crate::poc::Libraries::read(root)?;
    let library = Path::new(&libraries.macros).join("workdir");
    let mut modules = BTreeMap::new();
    for &name in MODULES {
        let reference = root.join(&library).join("src").join(name);
        let data = fs::read(&reference).map_err(|e| format!("{}: {e}", reference.display()))?;
        modules.insert(name, data);
    }

    // Only declared dependencies of tracked packages carry original copies.
    // The materialization check compares those trees against a fresh fetch.
    let mut packages = BTreeSet::new();
    let mut archives = BTreeMap::new();
    let mut candidates = Vec::new();
    let index = git_files(root, &["--stage", "--", "test-data"])?;
    for row in index.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let tab = row
            .iter()
            .position(|b| *b == b'\t')
            .ok_or("invalid git ls-files --stage record")?;
        let name = git_path(&row[tab + 1..])?;
        if name.starts_with(&library) || name.starts_with(&libraries.loader) {
            continue;
        }
        let link = row.starts_with(b"120000 ");
        if link {
            candidates.push((name, None));
            continue;
        }
        let Some(file) = name.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let dir = name.parent().expect("entry under test-data");
        if file.ends_with(".pkg.kio") {
            packages.insert(dir.to_owned());
        } else if let Some(local) = file.strip_suffix(".dep.kio")
            && !local.is_empty()
            && !local.starts_with('.')
        {
            let [original, _] = crate::checks::source::dependency_trees(dir, local);
            archives.insert(original, dir.to_owned());
        } else if let Some(reference) = modules.get(file) {
            candidates.push((name, Some(reference)));
        }
    }
    archives.retain(|_, owner| packages.contains(owner));
    let mut errors = vec![];
    for (name, reference) in candidates {
        let path = root.join(&name);
        let Some(reference) = reference else {
            if link_to_macros(&path, &libraries.macros)
                .map_err(|e| format!("{}: {e}", name.display()))?
            {
                errors.push(format!("link into the macro library: {}", name.display()));
            }
            continue;
        };
        if name.ancestors().any(|dir| archives.contains_key(dir)) {
            continue;
        }
        let meta = path
            .symlink_metadata()
            .map_err(|e| format!("{}: {e}", name.display()))?;
        if meta.is_file()
            && meta.len() == reference.len() as u64
            && fs::read(&path).map_err(|e| format!("{}: {e}", name.display()))? == *reference
        {
            errors.push(format!("byte-identical macro copy: {}", name.display()));
        }
    }
    if !errors.is_empty() {
        errors.push("Declare a path dependency on macros and import the re-rooted module.".into());
    }
    report(
        format!("checked references to {} macro modules", modules.len()),
        errors,
    )
}
