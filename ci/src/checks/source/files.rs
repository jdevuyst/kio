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
        if crate::corpus::is_dependency_archive(&path)? {
            continue;
        }
        let metadata = fs::metadata(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        if metadata.is_dir() {
            if matches!(purpose, Purpose::Format) && crate::corpus::skip_source_directory(&path)? {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_keeps_output_names_inside_package_sources() {
        let directory = crate::checks::artifact::Stage(
            crate::scratch::new_directory(&std::env::temp_dir(), "kio-source-paths-").unwrap(),
        );
        let root = &directory.0;
        let inputs = [
            "demo.pkg.kio",
            "deps/remapped/library/out/main.kio",
            "library.dep.kio",
            "src/deps/orig/laws.kio",
            "src/out/main.kio",
            "src/target/main.kio",
        ];
        for path in inputs.into_iter().chain([
            "deps/orig/library/out/main.kio",
            "out/generated.kio",
            "target/generated.kio",
        ]) {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        assert_eq!(
            collect(root, Purpose::Format).unwrap(),
            inputs.map(|name| root.join(name))
        );
    }
}
