//! Source discovery for checks that inspect files individually.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Prime,
    Format,
}

pub(super) fn collect(dir: &Path, purpose: Purpose) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    discover(dir, dir, purpose, &mut Vec::new(), &mut files)
        .map_err(|e| format!("cannot discover sources in {}: {e}", dir.display()))?;
    files.sort();
    Ok(files)
}

fn discover(
    root: &Path,
    dir: &Path,
    purpose: Purpose,
    ancestors: &mut Vec<PathBuf>,
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let target = dir.canonicalize()?;
    if ancestors.contains(&target) {
        return Err(io::Error::other(format!(
            "directory cycle at {}",
            dir.display()
        )));
    }
    ancestors.push(target);
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        if dir == root && name == "out" {
            continue;
        }
        let path = item.path();
        let metadata = fs::metadata(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        if metadata.is_dir() {
            if matches!(purpose, Purpose::Format)
                && (name == "target" || name == "out" || name.as_encoded_bytes().starts_with(b"."))
            {
                continue;
            }
            discover(root, &path, purpose, ancestors, files)?;
        } else if metadata.is_file()
            && name.as_encoded_bytes().ends_with(b".kio")
            && (matches!(purpose, Purpose::Format)
                || !name.as_encoded_bytes().ends_with(b".pkg.kio"))
        {
            files.push(path);
        }
    }
    ancestors.pop();
    Ok(())
}
