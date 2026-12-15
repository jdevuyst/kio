//! A check-only invocation cannot discharge a reachable law. Keep the
//! search byte-based so unrelated malformed files retain their verdict.
use crate::corpus::Entry;
use std::{fs, io, path::PathBuf};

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
    let mut pending = vec![entry.dir.to_path_buf()];
    let mut laws = Vec::new();
    while let Some(dir) = pending.pop() {
        for file in fs::read_dir(dir)? {
            let file = file?;
            let name = file.file_name();
            if name == "out" || name == ".kio-cache" {
                continue;
            }
            let ty = file.file_type()?;
            if ty.is_dir() {
                pending.push(file.path());
            } else if ty.is_file()
                && name.as_encoded_bytes().ends_with(b".kio")
                && fs::read(file.path())?
                    .split(|&c| c == b'\n')
                    .any(declaration)
            {
                laws.push(file.path());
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
