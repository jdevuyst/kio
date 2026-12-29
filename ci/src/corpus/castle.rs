//! Castles and POCs are direct children of their corpus. Check every directory,
//! including those that the generic expected.exit scan could not find.
use super::{Entry, Index, Mode, Stderr, metadata, read};
use std::{fs, io, path::Path};

impl Index {
    fn validate_flat_layout(&self) -> Result<(), String> {
        require_file(&self.root.join("README.md"))?;
        for item in fs::read_dir(&self.root).map_err(|e| e.to_string())? {
            let dir = item.map_err(|e| e.to_string())?.path();
            if metadata(&dir)?.is_some_and(|m| m.is_dir()) && !self.contains(&dir) {
                return Err(format!(
                    "{}: missing a regular expected.exit file",
                    dir.display()
                ));
            }
        }
        Ok(())
    }

    pub fn validate_poc(&self, entries: &[Entry<'_>]) -> Result<(), String> {
        self.validate_flat_layout()?;
        for entry in entries {
            let case = entry.dir;
            if entry.name.contains('/')
                || entry.case.mode != Mode::HostScript
                || entry.case.known_failing
                || entry.case.cache_rerun
            {
                return Err(format!(
                    "poc/{}: expected a successful run.sh case",
                    entry.name
                ));
            }
            if !matches!(read(&case.join("expected.exit"))?.as_str(), "0" | "0\n") {
                return Err(format!("poc/{}: expected.exit must contain 0", entry.name));
            }
            require_file(&case.join("expected.stdout"))?;
            Stderr::load(case)?;
            entry.root_package()?;
        }
        Ok(())
    }

    pub fn validate_castles(&self, entries: &[Entry<'_>]) -> Result<(), String> {
        self.validate_flat_layout()?;
        for entry in entries {
            validate(entry).map_err(|e| format!("castles/{}: {e}", entry.name))?;
        }
        Ok(())
    }
}

fn require_file(file: &Path) -> Result<(), String> {
    if metadata(file)?.is_some_and(|m| m.is_file()) {
        Ok(())
    } else {
        Err(format!("missing {}", file.display()))
    }
}

fn validate(entry: &Entry<'_>) -> Result<(), String> {
    if entry.name.contains('/') {
        return Err("nested case directory".into());
    }
    if entry.case.mode != Mode::Arguments || entry.case.known_failing {
        return Err("expected a successful run.args case".into());
    }
    let dir = entry.dir;
    if read(&dir.join("expected.exit"))?.trim() != "0" {
        return Err("expected.exit must contain 0".into());
    }
    require_file(&dir.join("README.md"))?;
    require_file(&dir.join("expected.stdout"))?;
    Stderr::load(dir)?;
    let fixture = metadata(&dir.join("input.stdin"))?.is_some_and(|m| m.is_file());
    let reader = reads_stdin(&dir.join("workdir")).map_err(|e| e.to_string())?;
    match (reader, fixture) {
        (true, false) => Err("declares read_ascii_line() but has no input.stdin fixture".into()),
        (false, true) => Err("has input.stdin but no read_ascii_line() in its own modules".into()),
        _ => Ok(()),
    }
}

// Match a complete reader name followed by an opening parenthesis.
// Match the contribution workflow. A quoted "//" belongs to the string,
// so a call later on the same line still counts.
pub(super) fn mentions_reader(source: &str) -> io::Result<bool> {
    if !source.contains("read_ascii_line") {
        return Ok(false);
    }
    static TOKENS: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(r#""(?:\\.|[^"\\])*"|//[^\n]*|[a-zA-Z0-9_]+|\S"#).unwrap()
    });
    let mut reader = false;
    for token in TOKENS.find_iter(source) {
        let word = token.map_err(io::Error::other)?.as_str();
        if word.starts_with("//") {
            continue;
        }
        if reader && word == "(" {
            return Ok(true);
        }
        reader = word == "read_ascii_line";
    }
    Ok(false)
}

fn reads_stdin(work: &Path) -> io::Result<bool> {
    let src = work.join("src");
    if !src.try_exists()? {
        return Ok(false);
    }
    let mut pending = vec![src];
    while let Some(dir) = pending.pop() {
        if super::has_package(&dir)? {
            continue;
        }
        for item in fs::read_dir(dir)? {
            let item = item?;
            let kind = item.file_type()?;
            let path = item.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && super::is_module_file(&path) {
                let source = fs::read_to_string(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
                if mentions_reader(&source)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
