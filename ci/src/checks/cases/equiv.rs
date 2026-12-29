//! A check-only invocation cannot discharge a reachable law. Keep the
//! search byte-based so unrelated malformed files retain their verdict.
use crate::corpus::{self, Entry, Mode};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn declaration(line: &[u8]) -> bool {
    let line = line.trim_ascii_start();
    line.strip_prefix(b"equiv").is_some_and(|tail| {
        tail.first()
            .is_none_or(|c| c.is_ascii_whitespace() || matches!(c, b'(' | b'{'))
    })
}

pub(super) fn required(entry: &Entry<'_>) -> io::Result<Vec<PathBuf>> {
    let case = &entry.case;
    if case.prime || case.known_failing || matches!(case.status, 2 | 10..=16 | 20 | 30) {
        return Ok(Vec::new());
    }
    // A script may stage templates from anywhere in the case. A plain
    // check can see only the package rooted in its working directory.
    let work = entry.dir.join("workdir");
    let package = case.mode == Mode::CheckOnly && corpus::has_package(&work)?;
    if package {
        sources(&work, Some(&work))
    } else {
        sources(entry.dir, None)
    }
}

pub(super) fn loader_sources(work: &Path) -> io::Result<Vec<PathBuf>> {
    // Only the interpreter's own modules identify the staged package.
    sources(&work.join("src"), Some(work))
}

fn sources(root: &Path, package: Option<&Path>) -> io::Result<Vec<PathBuf>> {
    let mut pending = vec![root.to_path_buf()];
    let mut laws = Vec::new();
    while let Some(dir) = pending.pop() {
        for file in fs::read_dir(dir)? {
            let file = file?;
            let name = file.file_name();
            let ty = file.file_type()?;
            let path = file.path();
            if ty.is_dir() {
                if (name == "out" || name == ".kio-cache") && corpus::module_path(&path)?.is_none()
                {
                    continue;
                }
                if !corpus::is_dependency_archive(&path)? {
                    pending.push(path);
                }
            } else if ty.is_file()
                && corpus::is_module_file(&path)
                && fs::read(&path)?.split(|&c| c == b'\n').any(declaration)
                && (package.is_none()
                    || corpus::module_path(&path)?.map(|(owner, _)| owner) == package)
            {
                laws.push(path);
            }
        }
    }
    laws.sort();
    Ok(laws)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn law_header_must_start_a_line_and_end_on_a_token_boundary() {
        for header in [
            b"equiv".as_slice(),
            b"  equiv (",
            b"\tequiv{",
            b"equiv(",
            b"equiv\tlaw",
        ] {
            assert!(declaration(header));
        }
        for other in [
            b"equivalent".as_slice(),
            b"// equiv {",
            b"equiv_name",
            b"fn equiv",
        ] {
            assert!(!declaration(other));
        }
    }
}
