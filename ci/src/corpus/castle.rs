//! Castles and POCs are direct children of their corpus. Check every directory,
//! including those that the generic expected.exit scan could not find.
use super::{Entry, Index, Mode, Stderr, metadata, read};
use std::{collections::BTreeSet, fs, io, path::Path};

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
    if !metadata(&dir.join("input.stdin"))?.is_some_and(|m| m.is_file())
        && reads_stdin(&dir.join("workdir")).map_err(|e| e.to_string())?
    {
        return Err("declares read_ascii_line() but has no input.stdin fixture".into());
    }
    Ok(())
}

// Match the corpus convention on the consumer's own source lines.
// A dependency can declare the reader even if its consumer never uses it.
pub(super) fn reads_line(line: &str) -> bool {
    line.split("read_ascii_line")
        .skip(1)
        .any(|tail| tail.trim_ascii_start().starts_with('('))
}

fn reads_stdin(work: &Path) -> io::Result<bool> {
    let mut dependencies = BTreeSet::new();
    for item in fs::read_dir(work)? {
        let item = item?;
        if item.file_type()?.is_file()
            && let Some(name) = item
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".dep.kio"))
        {
            dependencies.insert(work.join(name));
        }
    }
    let mut pending = vec![work.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let kind = item.file_type()?;
            let path = item.path();
            if kind.is_dir() && item.file_name() != "out" && !dependencies.contains(&path) {
                pending.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|e| e == "kio") {
                let source = fs::read_to_string(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
                if source.lines().any(reads_line) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
