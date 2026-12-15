//! Check the reference modules covered by the golden dependency contract.
//! Re-rooted dependencies can have the same basename as a reference module.
use super::{Verdict, git_files, git_path, report};
use std::{collections::BTreeMap, fs, io, path::Path};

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
        let reference = root.join(&library).join(name);
        match fs::read(&reference) {
            Ok(data) => {
                modules.insert(name, data);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(format!("{}: {e}", reference.display())),
        }
    }
    if modules.is_empty() {
        return Err(format!("no reference modules in {}", library.display()));
    }

    let mut errors = vec![];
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
        let path = root.join(&name);
        if row.starts_with(b"120000 ") {
            if link_to_macros(&path, &libraries.macros)
                .map_err(|e| format!("{}: {e}", name.display()))?
            {
                errors.push(format!("link into the macro library: {}", name.display()));
            }
        } else if let Some(reference) = name
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| modules.get(n))
        {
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
    }
    if !errors.is_empty() {
        errors.push("Declare a path dependency on macros and import the re-rooted module.".into());
    }
    report(
        format!("checked references to {} macro modules", modules.len()),
        errors,
    )
}
